//! Linux Optics Vulkan bindless compute VFX backend (ADR-0010, ADR-0016, ADR-0025).

pub mod gpu;

use gpu::VfxGpuState;
use optics_gfx::{Device, sys};
use std::ffi::c_void;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::SystemTime;
use wavora_visuals::vfx::{
    AsyncLyricRasterizer, BUILTIN_CHROMA_WAVE_ID, BUILTIN_CHROMA_WAVE_WGSL, CompiledPackShaders,
    LYRIC_TEX_HEIGHT, LYRIC_TEX_WIDTH, VfxBackendCapabilities, VfxFailureStage, VfxFrameInput,
    VfxFrameOutput, VfxGpuBackend, VfxLyricCue, VfxPack, VfxRenderPass, VfxUniforms,
    compile_pack_shaders, compile_vfx_wgsl, normalize_frequency_hz, normalize_loudness_db,
    pack_conditioned_audio_texture, srgb_to_linear_vec4,
};

struct PreparedPack {
    stamp: Option<SystemTime>,
    shaders: CompiledPackShaders,
}

fn compile_selection(pack: Option<&VfxPack>, cache: &Path) -> Result<CompiledPackShaders, String> {
    if let Some(pack) = pack {
        return compile_pack_shaders(pack, Some(cache));
    }
    Ok(CompiledPackShaders {
        main: compile_vfx_wgsl(BUILTIN_CHROMA_WAVE_WGSL, Some(cache))?,
        buffer_a: None,
        lyrics: None,
        overlay: None,
        particles: None,
        per_pass_uniform_upload: false,
    })
}

/// Constructs a boxed Linux Vulkan bindless [`VfxGpuBackend`].
#[must_use]
pub fn vfx_backend() -> Box<dyn VfxGpuBackend> {
    Box::new(VulkanVfxBackend::default())
}

/// Optics Vulkan bindless compute backend supporting built-in `Chroma Wave`
/// and full external multi-pass `.wvfx` packs.
#[derive(Default)]
pub struct VulkanVfxBackend {
    gpu: Option<VfxGpuState>,
    warmup: Option<JoinHandle<Option<PreparedPack>>>,
    pending_overlay_uniforms: Option<VfxUniforms>,
}

impl VulkanVfxBackend {
    fn take_warmup(&mut self, active_pack: Option<&VfxPack>) -> Option<PreparedPack> {
        let prepared = self.warmup.take()?.join().ok()??;
        (prepared.stamp == active_pack.and_then(VfxPack::hot_reload_stamp)).then_some(prepared)
    }

    fn install_shaders(
        &mut self,
        device: &Device,
        id: &str,
        compiled: &CompiledPackShaders,
    ) -> Result<(), (VfxFailureStage, String)> {
        if self.gpu.is_none() {
            self.gpu =
                Some(VfxGpuState::new(device).map_err(|err| (VfxFailureStage::GpuPipeline, err))?);
        }
        let gpu = self.gpu.as_mut().ok_or_else(|| {
            (
                VfxFailureStage::GpuPipeline,
                "VFX GPU state unavailable".to_owned(),
            )
        })?;
        gpu.set_pack_pipelines(
            device,
            id,
            &compiled.main.spirv,
            compiled.buffer_a.as_ref().map(|c| c.spirv.as_slice()),
            compiled.lyrics.as_ref().map(|c| c.spirv.as_slice()),
            compiled.overlay.as_ref().map(|c| c.spirv.as_slice()),
            compiled
                .particles
                .as_ref()
                .map(|(c, count)| (c.spirv.as_slice(), *count)),
            compiled.per_pass_uniform_upload,
        )
        .map_err(|err| (VfxFailureStage::GpuPipeline, err))
    }
}

impl VfxGpuBackend for VulkanVfxBackend {
    fn capabilities(&self) -> VfxBackendCapabilities {
        VfxBackendCapabilities {
            builtin_gpu: true,
            external_packs: true,
            multipass_overlay: true,
        }
    }

    fn start_warmup(&mut self, active_pack: Option<&VfxPack>, cache_dir: &Path) {
        if self.warmup.is_some() || self.gpu.is_some() {
            return;
        }
        let pack = active_pack.cloned();
        let cache = cache_dir.to_path_buf();
        self.warmup = std::thread::Builder::new()
            .name("vfx-prepare".into())
            .spawn(move || {
                let stamp = pack.as_ref().and_then(VfxPack::hot_reload_stamp);
                let shaders = compile_selection(pack.as_ref(), &cache).ok()?;
                Some(PreparedPack { stamp, shaders })
            })
            .ok();
    }

    fn cancel_warmup(&mut self) {
        self.warmup = None;
        self.pending_overlay_uniforms = None;
    }

    fn finish_warmup(
        &mut self,
        device: &Device,
        active_pack: Option<&VfxPack>,
    ) -> Result<Option<Option<SystemTime>>, (VfxFailureStage, String)> {
        if !self.warmup.as_ref().is_some_and(JoinHandle::is_finished) {
            return Ok(None);
        }
        let Some(prepared) = self.take_warmup(active_pack) else {
            return Ok(None);
        };
        let id = active_pack.map_or(BUILTIN_CHROMA_WAVE_ID, |p| p.manifest.id.as_str());
        if self.install_shaders(device, id, &prepared.shaders).is_ok() {
            return Ok(Some(prepared.stamp));
        }
        Ok(None)
    }

    fn is_installed(&self, active_pack_id: Option<&str>) -> bool {
        let expected = active_pack_id.unwrap_or(BUILTIN_CHROMA_WAVE_ID);
        self.gpu.as_ref().and_then(VfxGpuState::active_pack_id) == Some(expected)
    }

    fn install(
        &mut self,
        device: &Device,
        active_pack: Option<&VfxPack>,
        cache_dir: &Path,
    ) -> Result<(), (VfxFailureStage, String)> {
        let compiled = match self.take_warmup(active_pack) {
            Some(prepared) => prepared.shaders,
            None => compile_selection(active_pack, cache_dir)
                .map_err(|err| (VfxFailureStage::ShaderCompile, err))?,
        };
        let id = active_pack.map_or(BUILTIN_CHROMA_WAVE_ID, |p| p.manifest.id.as_str());
        self.install_shaders(device, id, &compiled)
    }

    fn clear_pack_pipelines(&mut self) {
        self.pending_overlay_uniforms = None;
        if let Some(gpu) = &mut self.gpu {
            gpu.clear_pack_pipelines();
        }
    }

    fn invalidate_text(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.invalidate_text();
        }
    }

    fn release_targets(&mut self) {
        self.pending_overlay_uniforms = None;
        if let Some(gpu) = &mut self.gpu {
            gpu.reset_targets();
        }
    }

    fn release(&mut self) {
        self.warmup = None;
        self.pending_overlay_uniforms = None;
        self.gpu = None;
    }

    fn has_pending_overlay(&self) -> bool {
        self.pending_overlay_uniforms.is_some()
            && self
                .gpu
                .as_ref()
                .is_some_and(VfxGpuState::has_overlay_pipeline)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn render_scene(
        &mut self,
        input: &mut VfxFrameInput<'_>,
    ) -> Result<Option<VfxFrameOutput>, (VfxFailureStage, String)> {
        let Some(gpu) = self.gpu.as_mut() else {
            return Ok(None);
        };
        if input.timeline_jumped {
            gpu.reset_particles(input.device);
        }

        // Synchronize semantic TTML lyric textures via O(1) GPU slot rotation,
        // in-place image recycling, and bounded multi-cue off-thread lookahead
        // rasterization (ADR-0013 `INV-SYNC-04`, ADR-0027 `INV-SYNC-08`).
        if input.uses_lyrics {
            let desired_keys = input.lyrics.map_or([None; 3], |l| {
                [
                    l.prev.as_ref().map(|c| c.key),
                    l.current.as_ref().map(|c| c.key),
                    l.next.as_ref().map(|c| c.key),
                ]
            });
            let hits = gpu.sync_lyric_slot_keys(desired_keys);

            if let Some(lyric_frame) = input.lyrics {
                let cues = [
                    lyric_frame.prev.as_deref(),
                    lyric_frame.current.as_deref(),
                    lyric_frame.next.as_deref(),
                ];
                let need_any = hits
                    .iter()
                    .zip(cues)
                    .any(|(&hit, cue)| !hit && cue.is_some());
                let lookahead_cues: Vec<&VfxLyricCue> = lyric_frame
                    .lookahead
                    .iter()
                    .map(std::sync::Arc::as_ref)
                    .filter(|cue| !desired_keys.contains(&Some(cue.key)))
                    .collect();
                if need_any
                    || !lookahead_cues.is_empty()
                    || input
                        .lyric_raster
                        .as_ref()
                        .is_some_and(AsyncLyricRasterizer::has_staged_lyrics)
                {
                    let mut active_keys: Vec<u64> = desired_keys.into_iter().flatten().collect();
                    for cue in &lookahead_cues {
                        if !active_keys.contains(&cue.key) {
                            active_keys.push(cue.key);
                        }
                    }
                    let async_raster = input.lyric_raster.get_or_insert_with(|| {
                        AsyncLyricRasterizer::with_fonts(input.fonts.clone())
                    });
                    async_raster.poll_ready();
                    let mut still_missing: Vec<&VfxLyricCue> = Vec::with_capacity(3);
                    // Priority order: current (1) -> next (2) -> prev (0),
                    // followed by non-urgent lookahead cues.
                    for slot in [1, 2, 0] {
                        if !hits[slot]
                            && let Some(cue) = cues[slot]
                        {
                            if let Some(raster) = async_raster.take_ready(cue.key) {
                                let _ = gpu.update_lyric_texture(
                                    input.device,
                                    slot,
                                    Some(cue.key),
                                    (raster.width, raster.height),
                                    Some(&raster.rgba),
                                );
                            } else {
                                still_missing.push(cue);
                            }
                        }
                    }
                    async_raster.sync_window(&still_missing, &lookahead_cues, &active_keys);
                }
            } else if let Some(async_raster) = input.lyric_raster.as_mut()
                && async_raster.has_staged_lyrics()
            {
                async_raster.clear_lyrics();
            }
        } else if let Some(async_raster) = input.lyric_raster.as_mut()
            && async_raster.has_staged_lyrics()
        {
            async_raster.clear_lyrics();
        }

        // Synchronize off-thread track metadata atlas (`sample_track_info(uv)`).
        if let Some(meta) = input.track_meta {
            if !gpu.track_info_matches(Some(meta.key)) {
                let async_raster = input
                    .lyric_raster
                    .get_or_insert_with(|| AsyncLyricRasterizer::with_fonts(input.fonts.clone()));
                async_raster.poll_ready();
                if let Some(raster) = async_raster.take_ready_track_info(meta.key) {
                    let _ = gpu.update_track_info_texture(
                        input.device,
                        Some(meta.key),
                        (raster.width, raster.height),
                        Some(&raster.rgba),
                    );
                } else {
                    async_raster.request_track_info(meta);
                }
            }
        } else {
            if !gpu.track_info_matches(None) {
                let _ = gpu.update_track_info_texture(input.device, None, (0, 0), None);
            }
            if let Some(async_raster) = input.lyric_raster.as_mut()
                && async_raster.has_pending_track_info()
            {
                async_raster.clear_track_info();
            }
        }

        let lyric_resident = [
            gpu.lyric_slot_resident(0),
            gpu.lyric_slot_resident(1),
            gpu.lyric_slot_resident(2),
        ];

        let eff_scale = input.display_scale * input.render_scale;
        let target_w = ((input.viewport_size.0 * eff_scale).round() as u32).clamp(32, 3840);
        let target_h = ((input.viewport_size.1 * eff_scale).round() as u32).clamp(32, 2160);
        let aspect = (target_w as f32) / (target_h.max(1) as f32);

        let lyrics_w =
            ((input.viewport_size.0 * input.display_scale).round() as u32).clamp(32, 3840);
        let lyrics_h =
            ((input.viewport_size.1 * input.display_scale).round() as u32).clamp(32, 2160);
        let lyrics_aspect = (lyrics_w as f32) / (lyrics_h.max(1) as f32);

        let raw_loudness = normalize_loudness_db(input.features.loudness_db);
        let conditioned = input.conditioned;
        let lyric_aspect_val = (LYRIC_TEX_WIDTH as f32) / (LYRIC_TEX_HEIGHT as f32);
        let mut uniforms = VfxUniforms {
            i_resolution: [target_w as f32, target_h as f32, aspect, input.render_scale],
            i_time: [
                input.shader_time_sec,
                input.dt_sec,
                input.frame_index as f32,
                input.track_pos_sec,
            ],
            i_loudness: [
                input.features.energy,
                raw_loudness,
                input.features.rms,
                input.features.peak,
            ],
            i_loudness_smooth: [
                conditioned.energy,
                conditioned.loudness,
                conditioned.onset,
                input.features.spectral_flux,
            ],
            i_bands: [
                conditioned.bass,
                conditioned.mid,
                conditioned.treble,
                normalize_frequency_hz(input.features.dominant_frequency_hz),
            ],
            i_pitch: [
                input.features.pitch_hz,
                conditioned.pitch_norm,
                conditioned.pitch_confidence,
                conditioned.centroid,
            ],
            i_accent: srgb_to_linear_vec4(input.accent_srgb),
            i_secondary: srgb_to_linear_vec4(input.secondary_srgb),
            i_lyric_timing: input.lyrics.map_or([0.0; 4], |l| {
                [
                    l.current_progress.clamp(0.0, 1.0),
                    l.current_age_sec.max(0.0),
                    l.prev_age_sec.max(0.0),
                    l.next_eta_sec.max(0.0),
                ]
            }),
            i_lyric_flags: [
                f32::from(lyric_resident[0]),
                f32::from(lyric_resident[1]),
                f32::from(lyric_resident[2]),
                1.0,
            ],
            i_lyric_aspect: [
                lyric_aspect_val,
                lyric_aspect_val,
                lyric_aspect_val,
                if input.is_playing { 1.0 } else { 0.0 },
            ],
            i_params0: [0.0; 4],
            i_params1: [0.0; 4],
            i_pointer: input.pointer_vec4,
            i_pointer_click: input.pointer_click_vec4,
            i_lyric_durations: input.lyrics.map_or([0.0, 0.0, 0.0, 1.0], |l| {
                [
                    l.prev_duration_sec.max(0.0),
                    l.current_duration_sec.max(0.0),
                    l.next_duration_sec.max(0.0),
                    l.playback_speed.clamp(0.25, 4.0),
                ]
            }),
        };
        uniforms.set_params(input.params);
        let mut lyrics_uniforms = uniforms;
        lyrics_uniforms.i_resolution = [
            lyrics_w as f32,
            lyrics_h as f32,
            lyrics_aspect,
            input.display_scale,
        ];
        let overlay_uniforms = gpu.has_overlay_pipeline().then_some(lyrics_uniforms);

        let audio_rgba = pack_conditioned_audio_texture(
            &conditioned.spectrum,
            conditioned.bass,
            conditioned.mid,
            conditioned.treble,
            input.elapsed_sec,
        );
        let include_overlay = input.pass == VfxRenderPass::FullFrame;
        let result = if include_overlay {
            self.pending_overlay_uniforms = None;
            gpu.render_frame(
                input.device,
                (target_w, target_h),
                (lyrics_w, lyrics_h),
                &uniforms,
                &lyrics_uniforms,
                overlay_uniforms.as_ref(),
                &audio_rgba,
                input.cover_image,
                input.lyric_cue_gen,
            )
        } else {
            self.pending_overlay_uniforms = overlay_uniforms;
            gpu.render_scene_frame(
                input.device,
                (target_w, target_h),
                (lyrics_w, lyrics_h),
                &uniforms,
                &lyrics_uniforms,
                &audio_rgba,
                input.cover_image,
                input.lyric_cue_gen,
            )
        };
        match result {
            Ok(image) => Ok(Some(VfxFrameOutput {
                image,
                frame_complete: include_overlay || self.pending_overlay_uniforms.is_none(),
            })),
            Err(err) => {
                self.pending_overlay_uniforms = None;
                Err((VfxFailureStage::RuntimeDispatch, err))
            }
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn render_overlay(
        &mut self,
        device: &Device,
        phys_size: (u32, u32),
        display_scale: f32,
        backdrop_image: *mut sys::optics_gfx_image,
        cover_image: Option<*mut c_void>,
        lyric_cue_gen: u32,
    ) -> Result<Option<*mut sys::optics_gfx_image>, (VfxFailureStage, String)> {
        let Some(mut ov_u) = self.pending_overlay_uniforms.take() else {
            return Ok(None);
        };
        let target_w = phys_size.0.clamp(32, 4096);
        let target_h = phys_size.1.clamp(32, 4096);
        let aspect = (target_w as f32) / (target_h.max(1) as f32);
        ov_u.i_resolution = [
            target_w as f32,
            target_h as f32,
            aspect,
            display_scale.max(0.5),
        ];

        let Some(gpu) = self.gpu.as_mut() else {
            return Ok(None);
        };
        gpu.render_overlay_pass(
            device,
            target_w,
            target_h,
            &ov_u,
            backdrop_image,
            cover_image,
            lyric_cue_gen,
        )
        .map(Some)
        .map_err(|err| (VfxFailureStage::RuntimeDispatch, err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::time::Duration;
    use wavora_audio_analysis::AudioFeatures;
    use wavora_visuals::vfx::{VfxManager, VfxPaths};

    #[test]
    fn vfx_archive_stays_resident_across_polls_and_reopens_until_retry() {
        let device = match Device::new(true, &[], &[], 0) {
            Ok(device) => device,
            Err(err) => {
                assert!(
                    std::env::var("OPTICS_TEST_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU required: {err:?}"
                );
                return;
            }
        };
        let root = tempfile::tempdir().unwrap();
        let paths = VfxPaths::isolated(root.path());
        fs::create_dir_all(&paths.data_dir).unwrap();
        let path = paths.data_dir.join("probe.wvfx");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        archive.start_file("manifest.toml", opts).unwrap();
        archive
            .write_all(b"schema = 1\nid = \"probe\"\nname = \"Probe\"\nentry = \"main.wgsl\"\n")
            .unwrap();
        archive.start_file("main.wgsl", opts).unwrap();
        archive
            .write_all(b"fn main_image(px: vec2<f32>) -> vec4<f32> { return vec4<f32>(1.0); }")
            .unwrap();
        archive.finish().unwrap();
        let sentinel = paths.state_dir.join("vfx_pending");
        let mut mgr = VfxManager::with_backend(paths, vfx_backend());
        mgr.select_pack(Some("probe")).unwrap();
        mgr.start_warmup();
        let mut warmed = false;
        for _ in 0..500 {
            if mgr.finish_warmup(&device) {
                warmed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(warmed, "warmup did not finish");
        assert!(!sentinel.exists());
        fs::remove_file(path).unwrap();
        let render = |mgr: &mut VfxManager| {
            mgr.render_active_pack(
                &device,
                (128., 128.),
                0.,
                1. / 60.,
                0.,
                false,
                &AudioFeatures::default(),
                wavora_visuals::DEFAULT_STAGE_ACCENT,
                wavora_visuals::DEFAULT_STAGE_SECONDARY,
                None,
                None,
            )
        };
        assert!(render(&mut mgr).is_some());
        assert!(sentinel.exists());
        for _ in 0..4 {
            assert!(render(&mut mgr).is_some());
        }
        assert!(!sentinel.exists());
        mgr.release_targets();
        assert!(render(&mut mgr).is_some());
        mgr.retry_active_pack();
        assert!(render(&mut mgr).is_none());
        assert!(mgr.load_failure().is_some());
    }
}
