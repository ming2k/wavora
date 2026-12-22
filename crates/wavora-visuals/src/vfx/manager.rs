//! High-level VFX Pack lifecycle manager: XDG role-tiered discovery, multi-pass
//! Backdrop → Lyrics → Overlay composition, declarative `[presentation]`
//! resolution, hot-reload polling, TTML lyric rasterization, and crash sentinel
//! (ADR-0010 & ADR-0011).

use crate::vfx::abi::{
    VfxLyricFrame, VfxPointerInput, VfxPointerTracker, VfxTrackMeta, VfxUniforms,
    normalize_frequency_hz, normalize_loudness_db, pack_conditioned_audio_texture,
    srgb_to_linear_vec4,
};
use crate::vfx::compiler::{compile_vfx_wgsl, prepare_vfx_particle_shader, prepare_vfx_shader};
use crate::vfx::conditioning::{AudioConditioner, AudioConditioningConfig};
use crate::vfx::gpu::VfxGpuState;
use crate::vfx::lyrics_raster::{AsyncLyricRasterizer, LYRIC_TEX_HEIGHT, LYRIC_TEX_WIDTH};
use crate::vfx::manifest::{
    LyricsStyle, MAX_VFX_PARAMS, ResolvedPresentation, VfxConfig, VfxPack, VfxPaths,
    VfxPresentationSpec, discover_packs,
};
use crate::vfx::sentinel::VfxSentinel;
use optics_gfx::{Device, sys};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::time::{Duration, Instant, SystemTime};
use wavora_audio_analysis::AudioFeatures;

const HOT_RELOAD_POLL_INTERVAL: Duration = Duration::from_millis(500);
const BUILTIN_CHROMA_WAVE_ID: &str = "__builtin_chroma_wave";
const BUILTIN_CHROMA_WAVE_WGSL: &str = include_str!("builtin_chroma_wave.wgsl");

/// Manages unified external VFX packs (each owning its complete multi-pass GPU
/// pipeline: Pass 1 `entry`, optional `buffer_a` / `[particles]`, optional
/// Pass 2 `HiDPI` `lyrics_pass`, and optional Pass 3 `HiDPI` `overlay_pass`).
pub struct VfxManager {
    paths: VfxPaths,
    packs: Vec<VfxPack>,
    diagnostics: Vec<String>,
    sentinel: VfxSentinel,
    last_crashed_id: Option<String>,
    /// Selected unified VFX pack (`None` = built-in `Chroma Wave`).
    active_pack_id: Option<String>,
    active_stamp: Option<SystemTime>,
    last_poll: Instant,
    params: [f32; MAX_VFX_PARAMS],
    saved_pack_params: BTreeMap<String, Vec<f32>>,
    render_scale: f32,
    display_scale: f32,
    conditioning: AudioConditioningConfig,
    conditioner: AudioConditioner,
    frame_index: u64,
    /// `VisualState::elapsed` anchor captured on the first frame after
    /// activating or switching a primary pack so `iTime.x` starts cleanly at
    /// `0.0` in the highest-precision range of `f32` and advances monotonically
    /// with zero wrapping.
    pack_start_elapsed: Option<f64>,
    /// Cached overlay uniforms captured during [`Self::render_scene_pack`] for
    /// immediate consumption by [`Self::render_overlay_over_image`] on the same
    /// frame (full-scene post-processing over native UI lyrics & cover art).
    pending_overlay_uniforms: Option<VfxUniforms>,
    last_error: Option<String>,
    gpu: Option<VfxGpuState>,
    lyric_raster: Option<AsyncLyricRasterizer>,
    last_lyric_keys: [Option<u64>; 3],
    lyric_cue_gen: u32,
    last_track_pos_sec: Option<f32>,
    pointer: VfxPointerTracker,
    track_meta: Option<VfxTrackMeta>,
}

impl Default for VfxManager {
    fn default() -> Self {
        Self::new(VfxPaths::discover())
    }
}

impl VfxManager {
    /// Creates a manager rooted at `paths`, scanning available packs and
    /// checking the crash sentinel for any previously interrupted pack.
    #[must_use]
    pub fn new(paths: VfxPaths) -> Self {
        let defaults = VfxConfig::default();
        let (sentinel, last_crashed_id) = VfxSentinel::open(&paths.state_dir);
        let (packs, diagnostics) = discover_packs(&paths);
        Self {
            paths,
            packs,
            diagnostics,
            sentinel,
            last_crashed_id,
            active_pack_id: None,
            active_stamp: None,
            last_poll: Instant::now(),
            params: [0.0; MAX_VFX_PARAMS],
            saved_pack_params: BTreeMap::new(),
            render_scale: defaults.render_scale,
            display_scale: 1.0,
            conditioning: defaults.conditioning(),
            conditioner: AudioConditioner::default(),
            frame_index: 0,
            pack_start_elapsed: None,
            pending_overlay_uniforms: None,
            last_error: None,
            gpu: None,
            lyric_raster: None,
            last_lyric_keys: [None; 3],
            lyric_cue_gen: 0,
            last_track_pos_sec: None,
            pointer: VfxPointerTracker::default(),
            track_meta: None,
        }
    }

    /// Re-scans XDG data directories and `WAVORA_VFX_DIR`, invalidating
    /// hot-reload stamps so modified packs recompile on the next frame.
    pub fn rescan(&mut self) {
        let (packs, diagnostics) = discover_packs(&self.paths);
        self.packs = packs;
        self.diagnostics = diagnostics;
        self.active_stamp = None;
        self.pending_overlay_uniforms = None;
        self.last_error = None;
    }

    /// All discovered valid VFX packs.
    #[must_use]
    pub fn packs(&self) -> &[VfxPack] {
        &self.packs
    }

    /// Non-fatal discovery diagnostics (malformed manifests, invalid archives).
    #[must_use]
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Most recent compiler or runtime error for the selected pack, if any.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Consumes the pack ID quarantined on startup (if a prior run crashed
    /// while activating it) so the UI can show a notification toast.
    pub fn take_startup_crash_notice(&mut self) -> Option<String> {
        self.last_crashed_id.take()
    }

    /// Whether any external GPU VFX pass (backdrop, stage, or lyrics overlay)
    /// is currently active. Always `true` when rendering on GPU because the
    /// built-in `Chroma Wave` default itself runs on the GPU compute pipeline.
    #[must_use]
    pub fn has_active_gpu_vfx(&self) -> bool {
        true
    }

    /// Currently selected unified VFX pack ID (`None` = built-in `Chroma Wave`).
    #[must_use]
    pub fn active_pack_id(&self) -> Option<&str> {
        self.active_pack_id.as_deref()
    }

    /// Whether the active pack declares a Pass 3 full-scene post-process
    /// foreground overlay (`overlay_pass`).
    #[must_use]
    pub fn has_active_overlay(&self) -> bool {
        self.active_pack()
            .is_some_and(|p| p.manifest.overlay_pass.is_some())
    }

    /// Whether [`Self::render_scene_pack`] succeeded and staged conditioned
    /// uniforms for an immediate [`Self::render_overlay_over_image`] pass.
    #[must_use]
    pub fn has_pending_overlay(&self) -> bool {
        self.pending_overlay_uniforms.is_some()
            && self
                .gpu
                .as_ref()
                .is_some_and(VfxGpuState::has_overlay_pipeline)
    }

    /// Returns the active unified pack metadata if one is selected.
    #[must_use]
    pub fn active_pack(&self) -> Option<&VfxPack> {
        let id = self.active_pack_id.as_deref()?;
        self.packs.iter().find(|p| p.manifest.id == id)
    }

    /// Resolves the active pack's declarative [`ResolvedPresentation`].
    #[must_use]
    pub fn resolved_presentation(&self) -> ResolvedPresentation {
        self.active_pack()
            .map_or_else(VfxPresentationSpec::default, |p| {
                p.manifest.effective_presentation()
            })
            .resolve()
    }

    /// Whether GPU shaders currently own timed lyric rendering.
    #[must_use]
    pub fn active_uses_lyrics(&self) -> bool {
        self.resolved_presentation().lyrics.style == LyricsStyle::Custom
    }

    /// Signature accent RGB declared by the active VFX pack (drives Wavora's
    /// system UI palette and shader `iAccent`), or `None` to use the built-in
    /// theme accent.
    #[must_use]
    pub fn active_accent(&self) -> Option<[u8; 3]> {
        self.active_pack().and_then(|p| p.manifest.accent)
    }

    /// Signature secondary RGB declared by the active VFX pack (`iSecondary`).
    #[must_use]
    pub fn active_secondary(&self) -> Option<[u8; 3]> {
        self.active_pack().and_then(|p| p.manifest.secondary)
    }

    /// Current user-tuned parameter values (`0..8`) for the active pack.
    #[must_use]
    pub fn params(&self) -> &[f32; MAX_VFX_PARAMS] {
        &self.params
    }

    /// Applies a persisted [`VfxConfig`] loaded from `config.json` at startup.
    /// Missing or quarantined packs fall back cleanly without failing boot.
    pub fn apply_config(&mut self, config: &VfxConfig) {
        self.saved_pack_params = config.pack_params.clone();
        let _ = self.select_pack(config.active_pack_id.as_deref());
        self.set_render_scale(config.render_scale);
        self.set_conditioning(config.conditioning());
    }

    /// Exports the current user VFX selection and tuning for persistence.
    #[must_use]
    pub fn export_config(&self) -> VfxConfig {
        let mut pack_params = self.saved_pack_params.clone();
        if let Some(pack) = self.active_pack()
            && !pack.manifest.params.is_empty()
        {
            pack_params.insert(
                pack.manifest.id.clone(),
                self.params[..pack.manifest.params.len()].to_vec(),
            );
        }
        VfxConfig {
            active_pack_id: self.active_pack_id.clone(),
            render_scale: self.render_scale,
            smoothing: self.conditioning.smoothing,
            spectrum_tilt: self.conditioning.spectrum_tilt,
            spectrum_spatial_smooth: self.conditioning.spectrum_spatial_smooth,
            onset_sensitivity: self.conditioning.onset_sensitivity,
            pack_params,
        }
    }

    /// Updates a single parameter slider value for the active pack.
    pub fn set_param(&mut self, index: usize, value: f32) {
        if index < MAX_VFX_PARAMS && value.is_finite() {
            self.params[index] = value;
            if let Some(pack) = self.active_pack() {
                let count = pack.manifest.params.len();
                let id = pack.manifest.id.clone();
                if count > 0 {
                    self.saved_pack_params
                        .insert(id, self.params[..count].to_vec());
                }
            }
        }
    }

    /// Current offscreen render scale (`0.25..=1.0`).
    #[must_use]
    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    /// Updates the offscreen render scale (`0.25..=1.0`).
    pub fn set_render_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.render_scale = scale.clamp(0.25, 1.0);
        }
    }

    /// Updates the host display `HiDPI` scale factor (`1.0..=3.0`) so Pass 2
    /// (`Lyrics`) renders at physical display resolution (ADR-0015).
    pub fn set_display_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            self.display_scale = scale.clamp(1.0, 3.0);
        }
    }

    /// Current perceptual audio conditioning configuration.
    #[must_use]
    pub const fn conditioning(&self) -> AudioConditioningConfig {
        self.conditioning
    }

    /// Updates the perceptual audio conditioning configuration.
    pub fn set_conditioning(&mut self, config: AudioConditioningConfig) {
        self.conditioning = config.normalized();
    }

    /// Current audio-envelope smoothing (`0.0` = snappy, `1.0` = fluid).
    #[must_use]
    pub fn smoothing(&self) -> f32 {
        self.conditioning.smoothing
    }

    /// Updates the audio-envelope smoothing (`0.0..=1.0`).
    pub fn set_smoothing(&mut self, value: f32) {
        if value.is_finite() {
            self.conditioning.smoothing = value.clamp(0.0, 1.0);
        }
    }

    /// Selects a unified VFX pack (or `None` to return to built-in `Chroma Wave`).
    ///
    /// # Errors
    /// Returns a diagnostic if the pack is quarantined or missing.
    pub fn select_pack(&mut self, pack_id: Option<&str>) -> Result<(), String> {
        self.last_error = None;
        self.pointer.reset_clicks();
        self.pending_overlay_uniforms = None;
        let Some(id) = pack_id else {
            self.active_pack_id = None;
            self.active_stamp = None;
            self.frame_index = 0;
            self.pack_start_elapsed = None;
            let defaults = VfxConfig::default();
            self.render_scale = defaults.render_scale;
            self.conditioning = defaults.conditioning();
            if let Some(gpu) = &mut self.gpu {
                gpu.clear_pack_pipelines();
            }
            self.sentinel.clear_pending();
            return Ok(());
        };
        if self.sentinel.is_quarantined(id) {
            let msg = format!(
                "VFX pack `{id}` was quarantined after a previous crash; edit or clear quarantine to retry"
            );
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let Some(pack) = self.packs.iter().find(|p| p.manifest.id == id).cloned() else {
            let msg = format!("VFX pack `{id}` not found");
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        let mut params = pack.manifest.default_param_values();
        if let Some(saved) = self.saved_pack_params.get(&pack.manifest.id) {
            for (idx, (&val, spec)) in saved.iter().zip(&pack.manifest.params).enumerate() {
                if idx < MAX_VFX_PARAMS && val.is_finite() {
                    params[idx] = val.clamp(spec.min, spec.max);
                }
            }
        }
        self.params = params;
        self.render_scale = pack.manifest.default_scale;
        self.conditioning = pack.manifest.effective_conditioning();
        self.active_pack_id = Some(pack.manifest.id.clone());
        self.active_stamp = None;
        self.frame_index = 0;
        self.pack_start_elapsed = None;
        Ok(())
    }

    /// Clears quarantine for `pack_id`.
    pub fn clear_quarantine(&mut self, pack_id: &str) {
        self.sentinel.clear_quarantine(pack_id);
    }

    /// Updates the interactive pointer state relative to the active VFX viewport.
    pub fn set_pointer_input(&mut self, input: VfxPointerInput) {
        self.pointer.update(input);
    }

    /// Updates the current track metadata snapshot for `sample_track_info(uv)`.
    pub fn set_track_meta(&mut self, meta: Option<VfxTrackMeta>) {
        let same_key = self.track_meta.as_ref().map(|m| m.key) == meta.as_ref().map(|m| m.key);
        if !same_key {
            self.track_meta = meta;
        }
    }

    /// Returns the currently staged track metadata key, if any.
    #[must_use]
    pub fn track_meta_key(&self) -> Option<u64> {
        self.track_meta.as_ref().map(|m| m.key)
    }

    /// Whether pointer interaction (movement, hover, press, click, or click
    /// settle transition) requires re-dispatching the VFX shader even when
    /// playback is paused.
    #[must_use]
    pub fn needs_interaction_redraw(&self) -> bool {
        self.pointer.needs_redraw()
    }

    /// Whether any background lyric or track-info rasterization is in flight or
    /// staged for GPU upload, so the host schedules another frame even while paused.
    #[must_use]
    pub fn has_pending_lyric_raster(&self) -> bool {
        self.lyric_raster
            .as_ref()
            .is_some_and(AsyncLyricRasterizer::has_pending)
    }

    /// Whether the VFX runtime needs a follow-up animation frame even while
    /// playback is paused (pending text rasterization or active click settle).
    #[must_use]
    pub fn needs_animation_frame(&self) -> bool {
        self.has_pending_lyric_raster() || self.pointer.is_settling()
    }

    /// Releases all GPU resources before Optics destroys the device.
    pub fn release(&mut self) {
        self.gpu = None;
        if let Some(raster) = &mut self.lyric_raster {
            raster.clear();
        }
        self.pack_start_elapsed = None;
        self.sentinel.clear_pending();
    }

    /// Maps the host's monotonic `f64` stage clock into a pack-local `f32`
    /// shader `iTime.x` starting at `0.0` when the pack activates and advancing
    /// continuously without wrapping.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn shader_time_sec(&mut self, elapsed_sec: f64) -> f32 {
        let start = match self.pack_start_elapsed {
            Some(s) if elapsed_sec >= s => s,
            _ => {
                self.pack_start_elapsed = Some(elapsed_sec);
                elapsed_sec
            }
        };
        (elapsed_sec - start).max(0.0) as f32
    }

    /// Compiles/hot-reloads active VFX pass(es), uploads uniforms, audio
    /// spectrum, and semantic TTML lyric textures, and executes the GPU compute
    /// pipeline(s) (Pass 1 → Pass 2 → Pass 3).
    #[allow(clippy::too_many_arguments)]
    pub fn render_active_pack(
        &mut self,
        device: &Device,
        viewport_size: (f32, f32),
        elapsed_sec: f64,
        dt_sec: f32,
        track_pos_sec: f32,
        is_playing: bool,
        features: &AudioFeatures,
        accent_srgb: [u8; 3],
        secondary_srgb: [u8; 3],
        cover_image: Option<*mut c_void>,
        lyrics: Option<&VfxLyricFrame>,
    ) -> Option<*mut sys::optics_gfx_image> {
        self.render_pack_internal(
            device,
            viewport_size,
            elapsed_sec,
            dt_sec,
            track_pos_sec,
            is_playing,
            features,
            accent_srgb,
            secondary_srgb,
            cover_image,
            lyrics,
            true,
        )
    }

    /// Renders only the scene passes (Pass 1 `Backdrop`/`Stage` + optional
    /// Pass 2 `Lyrics`) while compiling/hot-reloading any active Pass 3
    /// `Overlay` pack and staging its conditioned uniforms for a subsequent
    /// [`Self::render_overlay_over_image`] call over the composited UI capture.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_pack(
        &mut self,
        device: &Device,
        viewport_size: (f32, f32),
        elapsed_sec: f64,
        dt_sec: f32,
        track_pos_sec: f32,
        is_playing: bool,
        features: &AudioFeatures,
        accent_srgb: [u8; 3],
        secondary_srgb: [u8; 3],
        cover_image: Option<*mut c_void>,
        lyrics: Option<&VfxLyricFrame>,
    ) -> Option<*mut sys::optics_gfx_image> {
        self.render_pack_internal(
            device,
            viewport_size,
            elapsed_sec,
            dt_sec,
            track_pos_sec,
            is_playing,
            features,
            accent_srgb,
            secondary_srgb,
            cover_image,
            lyrics,
            false,
        )
    }

    /// Executes Pass 3 (`Overlay`) over an external full-scene capture image
    /// (typically the offscreen `HiDPI` canvas containing Pass 1+2 + native UI
    /// cover art & scrolling lyrics).
    #[allow(clippy::cast_precision_loss)]
    pub fn render_overlay_over_image(
        &mut self,
        device: &Device,
        phys_size: (u32, u32),
        display_scale: f32,
        backdrop_image: *mut sys::optics_gfx_image,
        cover_image: Option<*mut c_void>,
    ) -> Option<*mut sys::optics_gfx_image> {
        let mut ov_u = self.pending_overlay_uniforms.take()?;
        let target_w = phys_size.0.clamp(32, 4096);
        let target_h = phys_size.1.clamp(32, 4096);
        let aspect = (target_w as f32) / (target_h.max(1) as f32);
        ov_u.i_resolution = [
            target_w as f32,
            target_h as f32,
            aspect,
            display_scale.max(0.5),
        ];

        let gpu = self.gpu.as_mut()?;
        match gpu.render_overlay_pass(
            device,
            target_w,
            target_h,
            &ov_u,
            backdrop_image,
            cover_image,
            self.lyric_cue_gen,
        ) {
            Ok(raw_img) => {
                self.frame_index = self.frame_index.wrapping_add(1);
                self.sentinel.note_frame_presented();
                Some(raw_img)
            }
            Err(err) => {
                self.last_error = Some(err);
                None
            }
        }
    }

    #[allow(
        clippy::too_many_arguments,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn render_pack_internal(
        &mut self,
        device: &Device,
        viewport_size: (f32, f32),
        elapsed_sec: f64,
        dt_sec: f32,
        track_pos_sec: f32,
        is_playing: bool,
        features: &AudioFeatures,
        accent_srgb: [u8; 3],
        secondary_srgb: [u8; 3],
        cover_image: Option<*mut c_void>,
        lyrics: Option<&VfxLyricFrame>,
        include_overlay: bool,
    ) -> Option<*mut sys::optics_gfx_image> {
        if !self.has_active_gpu_vfx() {
            return None;
        }

        let poll_due = self.last_poll.elapsed() >= HOT_RELOAD_POLL_INTERVAL;
        if poll_due {
            self.last_poll = Instant::now();
        }

        // 1. Ensure active unified pack (or built-in GPU Chroma Wave) is compiled.
        if let Some(pack_id) = self.active_pack_id.clone() {
            let Some(pack) = self
                .packs
                .iter()
                .find(|p| p.manifest.id == pack_id)
                .cloned()
            else {
                self.last_error = Some(format!("VFX pack `{pack_id}` not found"));
                return None;
            };
            let needs_compile = self.active_stamp.is_none()
                || self.gpu.as_ref().and_then(VfxGpuState::active_pack_id)
                    != Some(pack_id.as_str())
                || (poll_due && pack.hot_reload_stamp() != self.active_stamp);
            if needs_compile {
                let mut pack = pack;
                if let Err(err) = pack.reload_manifest() {
                    self.last_error = Some(err);
                    return None;
                }
                if let Some(slot) = self.packs.iter_mut().find(|p| p.manifest.id == pack_id) {
                    *slot = pack.clone();
                }
                if let Err(err) = self.compile_and_install_pack(device, &pack) {
                    self.last_error = Some(err);
                    return None;
                }
                self.active_stamp = pack.hot_reload_stamp().or(Some(SystemTime::UNIX_EPOCH));
                self.last_error = None;
                self.sentinel.begin_activation(&pack_id);
            }
        } else if self.gpu.as_ref().and_then(VfxGpuState::active_pack_id)
            != Some(BUILTIN_CHROMA_WAVE_ID)
        {
            if let Err(err) = self.compile_and_install_builtin_chroma_wave(device) {
                self.last_error = Some(err);
                return None;
            }
            self.last_error = None;
        }

        let uses_lyrics = self.active_uses_lyrics();
        let shader_time = self.shader_time_sec(elapsed_sec);
        let timeline_jumped = self.last_track_pos_sec.is_some_and(|prev_pos| {
            let delta = track_pos_sec - prev_pos;
            !delta.is_finite() || delta < -0.15 || delta > 1.25
        });
        self.last_track_pos_sec = Some(track_pos_sec);
        let gpu = self.gpu.as_mut()?;
        if timeline_jumped {
            gpu.reset_particles(device);
        }

        // Synchronize semantic TTML lyric textures via O(1) GPU slot rotation
        // and off-thread 1-cue lookahead rasterization (ADR-0013 `INV-SYNC-04`).
        if uses_lyrics {
            let desired_keys = lyrics.map_or([None; 3], |l| {
                [
                    l.prev.as_ref().map(|c| c.key),
                    l.current.as_ref().map(|c| c.key),
                    l.next.as_ref().map(|c| c.key),
                ]
            });
            if desired_keys[0] != self.last_lyric_keys[0]
                || desired_keys[1] != self.last_lyric_keys[1]
            {
                self.lyric_cue_gen = self.lyric_cue_gen.wrapping_add(1).max(1);
                self.last_lyric_keys = desired_keys;
            }
            let hits = gpu.sync_lyric_slot_keys(desired_keys);
            let active_keys: Vec<u64> = desired_keys.into_iter().flatten().collect();
            if let Some(lyric_frame) = lyrics {
                let cues = [
                    lyric_frame.prev.as_ref(),
                    lyric_frame.current.as_ref(),
                    lyric_frame.next.as_ref(),
                ];
                let need_any = hits
                    .iter()
                    .zip(cues)
                    .any(|(&hit, cue)| !hit && cue.is_some());
                if need_any || self.lyric_raster.is_some() {
                    let async_raster = self
                        .lyric_raster
                        .get_or_insert_with(AsyncLyricRasterizer::new);
                    async_raster.poll_ready();
                    let mut still_missing: Vec<&crate::vfx::abi::VfxLyricCue> =
                        Vec::with_capacity(3);
                    // Priority order: current (1) → next (2) → prev (0).
                    for slot in [1, 2, 0] {
                        if !hits[slot]
                            && let Some(cue) = cues[slot]
                        {
                            if let Some(raster) = async_raster.take_ready(cue.key) {
                                let _ = gpu.update_lyric_texture(
                                    device,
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
                    async_raster.sync_requests(&still_missing, &active_keys);
                }
            } else if let Some(async_raster) = &mut self.lyric_raster {
                async_raster.clear_lyrics();
            }
        } else if let Some(async_raster) = &mut self.lyric_raster {
            async_raster.clear_lyrics();
        }

        // Synchronize off-thread track metadata atlas (`sample_track_info(uv)`).
        if let Some(meta) = self.track_meta.as_ref() {
            if !gpu.track_info_matches(Some(meta.key)) {
                let async_raster = self
                    .lyric_raster
                    .get_or_insert_with(AsyncLyricRasterizer::new);
                async_raster.poll_ready();
                if let Some(raster) = async_raster.take_ready_track_info(meta.key) {
                    let _ = gpu.update_track_info_texture(
                        device,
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
                let _ = gpu.update_track_info_texture(device, None, (0, 0), None);
            }
            if let Some(async_raster) = &mut self.lyric_raster {
                async_raster.clear_track_info();
            }
        }

        let lyric_resident = [
            gpu.lyric_slot_resident(0),
            gpu.lyric_slot_resident(1),
            gpu.lyric_slot_resident(2),
        ];

        let eff_scale = self.display_scale * self.render_scale;
        let target_w = ((viewport_size.0 * eff_scale).round() as u32).clamp(32, 3840);
        let target_h = ((viewport_size.1 * eff_scale).round() as u32).clamp(32, 2160);
        let aspect = (target_w as f32) / (target_h.max(1) as f32);

        // Pass 2 (`Lyrics`) always renders at full physical HiDPI resolution
        // decoupled from Pass 1's `render_scale` so typography & particles stay
        // razor-sharp on Retina/HiDPI displays (ADR-0015).
        let lyrics_w = ((viewport_size.0 * self.display_scale).round() as u32).clamp(32, 3840);
        let lyrics_h = ((viewport_size.1 * self.display_scale).round() as u32).clamp(32, 2160);
        let lyrics_aspect = (lyrics_w as f32) / (lyrics_h.max(1) as f32);

        let raw_loudness = normalize_loudness_db(features.loudness_db);
        let conditioned = self
            .conditioner
            .update(features, is_playing, dt_sec, self.conditioning);

        self.pointer.advance(dt_sec);
        let i_pointer = self.pointer.pointer_vec4();
        let i_pointer_click = self.pointer.click_vec4();
        self.pointer.clear_dirty();

        let lyric_aspect_val = (LYRIC_TEX_WIDTH as f32) / (LYRIC_TEX_HEIGHT as f32);
        let mut uniforms = VfxUniforms {
            i_resolution: [target_w as f32, target_h as f32, aspect, self.render_scale],
            i_time: [shader_time, dt_sec, self.frame_index as f32, track_pos_sec],
            i_loudness: [features.energy, raw_loudness, features.rms, features.peak],
            i_loudness_smooth: [
                conditioned.energy,
                conditioned.loudness,
                conditioned.onset,
                features.spectral_flux,
            ],
            i_bands: [
                conditioned.bass,
                conditioned.mid,
                conditioned.treble,
                normalize_frequency_hz(features.dominant_frequency_hz),
            ],
            i_pitch: [
                features.pitch_hz,
                conditioned.pitch_norm,
                conditioned.pitch_confidence,
                conditioned.centroid,
            ],
            i_accent: srgb_to_linear_vec4(accent_srgb),
            i_secondary: srgb_to_linear_vec4(secondary_srgb),
            i_lyric_timing: lyrics.map_or([0.0; 4], |l| {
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
                if is_playing { 1.0 } else { 0.0 },
            ],
            i_params0: [0.0; 4],
            i_params1: [0.0; 4],
            i_pointer,
            i_pointer_click,
        };
        uniforms.set_params(&self.params);
        let mut lyrics_uniforms = uniforms;
        lyrics_uniforms.i_resolution = [
            lyrics_w as f32,
            lyrics_h as f32,
            lyrics_aspect,
            self.display_scale,
        ];
        let overlay_uniforms = gpu.has_overlay_pipeline().then_some(lyrics_uniforms);

        let audio_rgba = pack_conditioned_audio_texture(
            &conditioned.spectrum,
            conditioned.bass,
            conditioned.mid,
            conditioned.treble,
            elapsed_sec,
        );
        let result = if include_overlay {
            self.pending_overlay_uniforms = None;
            gpu.render_frame(
                device,
                (target_w, target_h),
                (lyrics_w, lyrics_h),
                &uniforms,
                &lyrics_uniforms,
                overlay_uniforms.as_ref(),
                &audio_rgba,
                cover_image,
                self.lyric_cue_gen,
            )
        } else {
            self.pending_overlay_uniforms = overlay_uniforms;
            gpu.render_scene_frame(
                device,
                (target_w, target_h),
                (lyrics_w, lyrics_h),
                &uniforms,
                &lyrics_uniforms,
                &audio_rgba,
                cover_image,
                self.lyric_cue_gen,
            )
        };
        match result {
            Ok(raw_img) => {
                if include_overlay || self.pending_overlay_uniforms.is_none() {
                    self.frame_index = self.frame_index.wrapping_add(1);
                    self.sentinel.note_frame_presented();
                }
                Some(raw_img)
            }
            Err(err) => {
                self.pending_overlay_uniforms = None;
                self.last_error = Some(err);
                None
            }
        }
    }

    fn compile_and_install_builtin_chroma_wave(&mut self, device: &Device) -> Result<(), String> {
        let compiled = compile_vfx_wgsl(BUILTIN_CHROMA_WAVE_WGSL, Some(&self.paths.cache_dir))?;
        if self.gpu.is_none() {
            self.gpu = Some(VfxGpuState::new(device)?);
        }
        let gpu = self
            .gpu
            .as_mut()
            .ok_or_else(|| "VFX GPU state unavailable".to_owned())?;
        gpu.set_pack_pipelines(
            device,
            BUILTIN_CHROMA_WAVE_ID,
            &compiled.spirv,
            None,
            None,
            None,
            None,
        )
    }

    fn compile_and_install_pack(&mut self, device: &Device, pack: &VfxPack) -> Result<(), String> {
        let entry_asset = pack.read_entry_asset()?;
        let main_compiled = prepare_vfx_shader(&entry_asset, Some(&self.paths.cache_dir))?;

        let buffer_a_compiled = match pack.read_buffer_a_asset()? {
            Some(asset) => Some(prepare_vfx_shader(&asset, Some(&self.paths.cache_dir))?),
            None => None,
        };
        let lyrics_compiled = match pack.read_lyrics_pass_asset()? {
            Some(asset) => Some(prepare_vfx_shader(&asset, Some(&self.paths.cache_dir))?),
            None => None,
        };
        let overlay_compiled = match pack.read_overlay_pass_asset()? {
            Some(asset) => Some(prepare_vfx_shader(&asset, Some(&self.paths.cache_dir))?),
            None => None,
        };
        let particles_compiled = match pack.read_particles_asset()? {
            Some((asset, count)) => Some((
                prepare_vfx_particle_shader(&asset, Some(&self.paths.cache_dir))?,
                count,
            )),
            None => None,
        };

        if self.gpu.is_none() {
            self.gpu = Some(VfxGpuState::new(device)?);
        }
        let gpu = self
            .gpu
            .as_mut()
            .ok_or_else(|| "VFX GPU state unavailable".to_owned())?;
        gpu.set_pack_pipelines(
            device,
            &pack.manifest.id,
            &main_compiled.spirv,
            buffer_a_compiled.as_ref().map(|c| c.spirv.as_slice()),
            lyrics_compiled.as_ref().map(|c| c.spirv.as_slice()),
            overlay_compiled.as_ref().map(|c| c.spirv.as_slice()),
            particles_compiled
                .as_ref()
                .map(|(c, count)| (c.spirv.as_slice(), *count)),
        )
    }
}
