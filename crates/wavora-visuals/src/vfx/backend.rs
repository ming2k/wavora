//! Platform-independent GPU VFX compute backend port (ADR-0025).
//!
//! Concrete backends (such as Linux Optics Vulkan bindless compute and Windows
//! Optics D3D12 storage kernels) live under `platforms/<os>/crates/` and are
//! injected into [`crate::vfx::VfxManager`] via [`VfxGpuBackend`].

use crate::vfx::abi::{VfxLyricFrame, VfxTrackMeta};
use crate::vfx::compiler::{CompiledVfxShader, prepare_vfx_particle_shader, prepare_vfx_shader};
use crate::vfx::conditioning::ConditionedAudio;
use crate::vfx::lyrics_raster::AsyncLyricRasterizer;
use crate::vfx::manager::VfxFailureStage;
use crate::vfx::manifest::{MAX_VFX_PARAMS, VfxPack, VfxShaderAsset};
use optics_gfx::{Device, sys};
use std::ffi::c_void;
use std::path::Path;
use std::time::SystemTime;
use wavora_audio_analysis::AudioFeatures;

/// Built-in `Chroma Wave` internal pack identifier shared across GPU backends.
pub const BUILTIN_CHROMA_WAVE_ID: &str = "__builtin_chroma_wave";

/// Single-source-of-truth WGSL source for the built-in `Chroma Wave` stage.
pub const BUILTIN_CHROMA_WAVE_WGSL: &str =
    include_str!("../../../../assets/shaders/builtin_chroma_wave.wgsl");

/// Static capabilities advertised by a [`VfxGpuBackend`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VfxBackendCapabilities {
    /// Whether the backend can render the built-in `Chroma Wave` shader on GPU.
    pub builtin_gpu: bool,
    /// Whether the backend supports external `.wvfx` packs (bindless ABI v1).
    pub external_packs: bool,
    /// Whether the backend supports Pass 3 full-scene post-process overlays.
    pub multipass_overlay: bool,
}

/// Prepared SPIR-V shader bundle for a unified multi-pass VFX pack.
pub struct CompiledPackShaders {
    pub main: CompiledVfxShader,
    pub buffer_a: Option<CompiledVfxShader>,
    pub lyrics: Option<CompiledVfxShader>,
    pub overlay: Option<CompiledVfxShader>,
    pub particles: Option<(CompiledVfxShader, u32)>,
    pub per_pass_uniform_upload: bool,
}

/// Compiles or ABI-validates every shader stage declared by `pack`.
///
/// # Errors
/// Returns a human-readable diagnostic when reading, compiling, or validating
/// any declared stage fails.
pub fn compile_pack_shaders(
    pack: &VfxPack,
    cache_dir: Option<&Path>,
) -> Result<CompiledPackShaders, String> {
    let entry_asset = pack.read_entry_asset()?;
    let main = prepare_vfx_shader(&entry_asset, cache_dir)?;
    let mut per_pass_uniform_upload = false;

    let buffer_a = match pack.read_buffer_a_asset()? {
        Some(asset) => Some(prepare_vfx_shader(&asset, cache_dir)?),
        None => None,
    };
    let lyrics = match pack.read_lyrics_pass_asset()? {
        Some(asset) => {
            per_pass_uniform_upload |= matches!(asset, VfxShaderAsset::Spirv(_));
            Some(prepare_vfx_shader(&asset, cache_dir)?)
        }
        None => None,
    };
    let overlay = match pack.read_overlay_pass_asset()? {
        Some(asset) => {
            per_pass_uniform_upload |= matches!(asset, VfxShaderAsset::Spirv(_));
            Some(prepare_vfx_shader(&asset, cache_dir)?)
        }
        None => None,
    };
    let particles = match pack.read_particles_asset()? {
        Some((asset, count)) => {
            per_pass_uniform_upload |= matches!(asset, VfxShaderAsset::Spirv(_));
            Some((prepare_vfx_particle_shader(&asset, cache_dir)?, count))
        }
        None => None,
    };

    Ok(CompiledPackShaders {
        main,
        buffer_a,
        lyrics,
        overlay,
        particles,
        per_pass_uniform_upload,
    })
}

/// Selects whether [`VfxGpuBackend::render_scene`] runs Pass 3 (`Overlay`)
/// inline or stages it for [`VfxGpuBackend::render_overlay`] over a UI capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfxRenderPass {
    /// Run Pass 1, Pass 2, and (if active) Pass 3 in one submission.
    FullFrame,
    /// Run Pass 1 and Pass 2 only; defer Pass 3 overlay to [`VfxGpuBackend::render_overlay`].
    SceneOnly,
}

/// Per-frame prepared scene inputs passed from [`crate::vfx::VfxManager`] to
/// the active [`VfxGpuBackend`].
pub struct VfxFrameInput<'a> {
    pub device: &'a Device,
    pub cache_dir: &'a Path,
    pub active_pack: Option<&'a VfxPack>,
    pub viewport_size: (f32, f32),
    pub render_scale: f32,
    pub display_scale: f32,
    pub elapsed_sec: f64,
    pub shader_time_sec: f32,
    pub dt_sec: f32,
    pub track_pos_sec: f32,
    pub frame_index: u64,
    pub is_playing: bool,
    pub timeline_jumped: bool,
    pub features: &'a AudioFeatures,
    pub conditioned: &'a ConditionedAudio,
    pub params: &'a [f32; MAX_VFX_PARAMS],
    pub accent_srgb: [u8; 3],
    pub secondary_srgb: [u8; 3],
    pub pointer_vec4: [f32; 4],
    pub pointer_click_vec4: [f32; 4],
    pub cover_image: Option<*mut c_void>,
    pub lyrics: Option<&'a VfxLyricFrame>,
    pub uses_lyrics: bool,
    pub lyric_cue_gen: u32,
    pub track_meta: Option<&'a VfxTrackMeta>,
    pub fonts: &'a wavora_fonts::Resolved,
    pub lyric_raster: &'a mut Option<AsyncLyricRasterizer>,
    pub pass: VfxRenderPass,
}

/// Result of executing one scene render step on a [`VfxGpuBackend`].
pub struct VfxFrameOutput {
    /// Raw Optics image ready to record into a display list.
    pub image: *mut sys::optics_gfx_image,
    /// Whether this call completed the full frame (`true`) or staged Pass 3
    /// overlay uniforms for a follow-up [`VfxGpuBackend::render_overlay`] (`false`).
    pub frame_complete: bool,
}

/// Platform-specific GPU VFX compute backend (DIP port).
pub trait VfxGpuBackend {
    /// Static capabilities supported by this backend.
    fn capabilities(&self) -> VfxBackendCapabilities;

    /// Whether GPU rendering is active for `active_pack_id` (`None` = built-in).
    fn has_active_gpu(&self, active_pack_id: Option<&str>) -> bool {
        let caps = self.capabilities();
        if active_pack_id.is_some() {
            caps.external_packs
        } else {
            caps.builtin_gpu
        }
    }

    /// Starts optional off-thread preparation (e.g., WGSL → SPIR-V compile).
    fn start_warmup(&mut self, _active_pack: Option<&VfxPack>, _cache_dir: &Path) {}

    /// Cancels any in-flight warmup work.
    fn cancel_warmup(&mut self) {}

    /// Finishes warmup on the GPU device thread after Frame 1.
    ///
    /// Returns `Ok(Some(stamp))` when a pack pipeline was installed during warmup,
    /// `Ok(None)` when nothing was ready yet, or `Err((stage, msg))` on failure.
    ///
    /// # Errors
    /// Returns `(stage, message)` when GPU pipeline creation fails.
    fn finish_warmup(
        &mut self,
        _device: &Device,
        _active_pack: Option<&VfxPack>,
    ) -> Result<Option<Option<SystemTime>>, (VfxFailureStage, String)> {
        Ok(None)
    }

    /// Whether `active_pack_id` (`None` = built-in) currently has resident GPU
    /// pipelines installed on this backend.
    fn is_installed(&self, _active_pack_id: Option<&str>) -> bool {
        false
    }

    /// Compiles and installs GPU pipelines for `active_pack` (`None` = built-in).
    ///
    /// # Errors
    /// Returns `(stage, message)` if shader compilation or pipeline creation fails.
    fn install(
        &mut self,
        _device: &Device,
        _active_pack: Option<&VfxPack>,
        _cache_dir: &Path,
    ) -> Result<(), (VfxFailureStage, String)> {
        Ok(())
    }

    /// Clears compiled external pack pipelines when switching packs or falling back.
    fn clear_pack_pipelines(&mut self) {}

    /// Invalidates cached GPU glyph and track-metadata textures after font changes.
    fn invalidate_text(&mut self) {}

    /// Drops viewport-sized intermediate targets while retaining compiled pipelines.
    fn release_targets(&mut self) {}

    /// Releases every GPU resource before Optics destroys the device.
    fn release(&mut self) {}

    /// Whether [`Self::render_scene`] staged an overlay pass awaiting
    /// [`Self::render_overlay`].
    fn has_pending_overlay(&self) -> bool {
        false
    }

    /// Renders Pass 1+2 (and Pass 3 if `input.include_overlay` is `true`).
    ///
    /// # Errors
    /// Returns `(stage, message)` when GPU setup or dispatch fails.
    fn render_scene(
        &mut self,
        _input: &mut VfxFrameInput<'_>,
    ) -> Result<Option<VfxFrameOutput>, (VfxFailureStage, String)> {
        Ok(None)
    }

    /// Renders Pass 3 (`Overlay`) over an offscreen full-scene capture image.
    ///
    /// # Errors
    /// Returns `(stage, message)` when GPU overlay dispatch fails.
    fn render_overlay(
        &mut self,
        _device: &Device,
        _phys_size: (u32, u32),
        _display_scale: f32,
        _backdrop_image: *mut sys::optics_gfx_image,
        _cover_image: Option<*mut c_void>,
        _lyric_cue_gen: u32,
    ) -> Result<Option<*mut sys::optics_gfx_image>, (VfxFailureStage, String)> {
        Ok(None)
    }
}

/// Default no-op backend used by headless tests and platforms without a GPU
/// compute backend implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedVfxBackend;

impl VfxGpuBackend for UnsupportedVfxBackend {
    fn capabilities(&self) -> VfxBackendCapabilities {
        VfxBackendCapabilities::default()
    }
}
