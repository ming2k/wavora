//! High-level VFX Pack lifecycle manager: XDG discovery, multi-pass
//! Backdrop → Lyrics → Overlay composition, declarative `[presentation]`
//! resolution, hot-reload polling, TTML lyric rasterization, and crash sentinel
//! (ADR-0010, ADR-0011 & ADR-0016).

use crate::vfx::abi::{
    VfxLyricFrame, VfxPointerInput, VfxPointerTracker, VfxTrackMeta, VfxUniforms,
};
#[cfg(target_os = "linux")]
use crate::vfx::abi::{
    normalize_frequency_hz, normalize_loudness_db, pack_conditioned_audio_texture,
    srgb_to_linear_vec4,
};
#[cfg(target_os = "linux")]
use crate::vfx::compiler::compile_vfx_wgsl;
use crate::vfx::compiler::{prepare_vfx_particle_shader, prepare_vfx_shader};
#[cfg(any(target_os = "linux", optics_dxil_kernel))]
use crate::vfx::conditioning::AudioConditioner;
use crate::vfx::conditioning::AudioConditioningConfig;
#[cfg(target_os = "linux")]
use crate::vfx::gpu::VfxGpuState;
use crate::vfx::lyrics_raster::AsyncLyricRasterizer;
#[cfg(target_os = "linux")]
use crate::vfx::lyrics_raster::{LYRIC_TEX_HEIGHT, LYRIC_TEX_WIDTH};
use crate::vfx::manifest::{
    LyricsStyle, MAX_VFX_PARAMS, ResolvedPresentation, VfxConfig, VfxDiagnostic, VfxPack,
    VfxPackOrigin, VfxPackSource, VfxPaths, VfxPresentationSpec, discover_packs,
};
use crate::vfx::sentinel::VfxSentinel;
use optics_gfx::{Device, sys};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};
use wavora_audio_analysis::AudioFeatures;

const HOT_RELOAD_POLL_INTERVAL: Duration = Duration::from_millis(500);
#[cfg(target_os = "linux")]
const BUILTIN_CHROMA_WAVE_ID: &str = "__builtin_chroma_wave";
#[cfg(target_os = "linux")]
const BUILTIN_CHROMA_WAVE_WGSL: &str = include_str!("builtin_chroma_wave.wgsl");

/// Built-in `Chroma Wave` parameter key inside [`VfxConfig::pack_params`].
pub const BUILTIN_PACK_PARAMS_KEY: &str = "__builtin__";
/// Default `[Audio Response, Glow]` parameters for built-in `Chroma Wave`.
pub const BUILTIN_DEFAULT_PARAMS: [f32; 2] = [1.0, 0.85];
/// Minimum slider bound for built-in `Chroma Wave` parameters.
pub const BUILTIN_PARAM_MIN: f32 = 0.2;
/// Maximum slider bound for built-in `Chroma Wave` parameters.
pub const BUILTIN_PARAM_MAX: f32 = 1.6;

/// Lifecycle stage at which a VFX pack failed to load or execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VfxFailureStage {
    /// Quarantined by the crash sentinel after an interrupted activation.
    Quarantined,
    /// Pack ID no longer exists in any discovered directory.
    Missing,
    /// `manifest.toml` failed to read or validate.
    Manifest,
    /// WGSL compilation or SPIR-V ABI validation failed.
    ShaderCompile,
    /// GPU compute pipeline creation failed.
    GpuPipeline,
    /// Per-frame GPU dispatch failed.
    RuntimeDispatch,
}

/// Structured failure record for the active or requested VFX pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfxLoadFailure {
    pub pack_id: String,
    pub pack_name: String,
    pub stage: VfxFailureStage,
    pub message: String,
}

/// Unified, single-source-of-truth loading state for the active VFX pack.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum VfxLoadState {
    /// Active pack (or built-in `Chroma Wave`) is ready to render.
    #[default]
    Ready,
    /// Loading, compilation, or execution failed; rendering is paused until
    /// hot-reload detects a file change, the user retries, or another pack is chosen.
    Failed(VfxLoadFailure),
}

/// Structured startup recovery notice emitted during boot/config application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfxStartupNotice {
    /// A pack crashed during a previous session and was quarantined.
    Quarantined { pack_id: String },
    /// A persisted `active_pack_id` was missing on disk and fell back to default.
    MissingFallback { pack_id: String },
}

/// Result of installing a VFX pack into the user's XDG VFX directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfxInstallOutcome {
    pub pack_id: String,
    pub pack_name: String,
    pub replaced: bool,
}

/// Latch preventing per-frame re-reads/re-compiles of a broken pack until
/// hot-reload observes a file change or the user explicitly retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FailedLatch {
    #[default]
    None,
    Latched(Option<SystemTime>),
}

#[derive(Clone, Copy)]
struct InstalledPack {
    stamp: Option<SystemTime>,
    #[cfg(target_os = "linux")]
    first_dispatch: bool,
}

/// Manages unified external VFX packs (each owning its complete multi-pass GPU
/// pipeline: Pass 1 `entry`, optional `buffer_a` / `[particles]`, optional
/// Pass 2 `HiDPI` `lyrics_pass`, and optional Pass 3 `HiDPI` `overlay_pass`).
pub struct VfxManager {
    paths: VfxPaths,
    packs: Vec<VfxPack>,
    diagnostics: Vec<VfxDiagnostic>,
    sentinel: VfxSentinel,
    startup_notices: Vec<VfxStartupNotice>,
    /// Selected unified VFX pack (`None` = built-in `Chroma Wave`).
    active_pack_id: Option<String>,
    // None means explicit invalidation. An installed archive has no mtime.
    installed: Option<InstalledPack>,
    #[cfg(target_os = "linux")]
    warmup: Option<std::thread::JoinHandle<Option<PreparedPack>>>,
    failed_latch: FailedLatch,
    last_poll: Instant,
    params: [f32; MAX_VFX_PARAMS],
    saved_pack_params: BTreeMap<String, Vec<f32>>,
    render_scale: f32,
    display_scale: f32,
    conditioning: AudioConditioningConfig,
    #[cfg(any(target_os = "linux", optics_dxil_kernel))]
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
    load_state: VfxLoadState,
    failure_seq: u64,
    state_revision: u64,
    #[cfg(target_os = "linux")]
    gpu: Option<VfxGpuState>,
    #[cfg(optics_dxil_kernel)]
    chroma: Option<super::storage::ChromaWave>,
    fonts: wavora_fonts::Resolved,
    lyric_raster: Option<AsyncLyricRasterizer>,
    last_lyric_keys: [Option<u64>; 3],
    #[cfg(target_os = "linux")]
    lyric_cue_gen: u32,
    #[cfg(target_os = "linux")]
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
        let (sentinel, crashed_id) = VfxSentinel::open(&paths.state_dir);
        let (packs, diagnostics) = discover_packs(&paths);
        let mut startup_notices = Vec::new();
        if let Some(pack_id) = crashed_id {
            startup_notices.push(VfxStartupNotice::Quarantined { pack_id });
        }
        let mut params = [0.0; MAX_VFX_PARAMS];
        params[..BUILTIN_DEFAULT_PARAMS.len()].copy_from_slice(&BUILTIN_DEFAULT_PARAMS);
        Self {
            paths,
            packs,
            diagnostics,
            sentinel,
            startup_notices,
            active_pack_id: None,
            installed: None,
            #[cfg(target_os = "linux")]
            warmup: None,
            failed_latch: FailedLatch::None,
            last_poll: Instant::now(),
            params,
            saved_pack_params: BTreeMap::new(),
            render_scale: defaults.render_scale,
            display_scale: 1.0,
            conditioning: defaults.conditioning(),
            #[cfg(any(target_os = "linux", optics_dxil_kernel))]
            conditioner: AudioConditioner::default(),
            frame_index: 0,
            pack_start_elapsed: None,
            pending_overlay_uniforms: None,
            load_state: VfxLoadState::Ready,
            failure_seq: 0,
            state_revision: 1,
            #[cfg(target_os = "linux")]
            gpu: None,
            #[cfg(optics_dxil_kernel)]
            chroma: None,
            fonts: wavora_fonts::Resolved::default(),
            lyric_raster: None,
            last_lyric_keys: [None; 3],
            #[cfg(target_os = "linux")]
            lyric_cue_gen: 0,
            #[cfg(target_os = "linux")]
            last_track_pos_sec: None,
            pointer: VfxPointerTracker::default(),
            track_meta: None,
        }
    }

    /// A new mailbox isolates stale raster results even when cue keys are unchanged.
    pub fn set_fonts(&mut self, fonts: &wavora_fonts::Resolved) {
        fn source(face: Option<&wavora_fonts::Face>) -> Option<&wavora_fonts::Source> {
            face.map(|f| &f.source)
        }
        if source(self.fonts.lyrics.as_ref()) == source(fonts.lyrics.as_ref())
            && source(self.fonts.stage.as_ref()) == source(fonts.stage.as_ref())
            && source(self.fonts.fallback.as_ref()) == source(fonts.fallback.as_ref())
            && self.fonts.lyrics_percent == fonts.lyrics_percent
        {
            return;
        }
        self.fonts = fonts.clone();
        self.lyric_raster = None;
        self.last_lyric_keys = [None; 3];
        #[cfg(target_os = "linux")]
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.invalidate_text();
        }
        self.bump_revision();
    }

    #[cfg(target_os = "linux")]
    fn cancel_warmup(&mut self) {
        self.warmup = None;
    }

    /// Prepare the startup selection without reading shader assets on the UI thread.
    /// A rescan, explicit selection or retry discards the outstanding result.
    #[cfg(target_os = "linux")]
    pub fn start_warmup(&mut self) {
        if self.warmup.is_some() || self.gpu.is_some() || self.failed_latch != FailedLatch::None {
            return;
        }
        let pack = self.active_pack().cloned();
        let cache = self.paths.cache_dir.clone();
        self.warmup = std::thread::Builder::new()
            .name("vfx-prepare".into())
            .spawn(move || {
                let stamp = pack.as_ref().and_then(VfxPack::hot_reload_stamp);
                let shaders = compile_selection(pack.as_ref(), &cache).ok()?;
                Some(PreparedPack { stamp, shaders })
            })
            .ok();
    }

    /// Called after the shell's first frame. GPU creation remains on the device
    /// thread. No simulation, viewport textures or crash sentinel until display.
    #[cfg(target_os = "linux")]
    pub fn finish_warmup(&mut self, device: &Device) {
        if !self
            .warmup
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            return;
        }
        let Some(prepared) = self.take_warmup() else {
            return;
        };
        self.install_prepared(device, &prepared);
    }

    #[cfg(target_os = "linux")]
    fn install_prepared(&mut self, device: &Device, prepared: &PreparedPack) {
        let id = self
            .active_pack_id
            .as_deref()
            .unwrap_or(BUILTIN_CHROMA_WAVE_ID)
            .to_owned();
        if self.install_shaders(device, &id, &prepared.shaders).is_ok() {
            self.installed = Some(InstalledPack {
                stamp: prepared.stamp,
                first_dispatch: true,
            });
        }
    }

    #[cfg(target_os = "linux")]
    fn take_warmup(&mut self) -> Option<PreparedPack> {
        let prepared = self.warmup.take()?.join().ok()??;
        (prepared.stamp == self.active_pack().and_then(VfxPack::hot_reload_stamp))
            .then_some(prepared)
    }

    /// Poll only unpacked developer packs. A frozen stage also calls this
    /// before display-list reuse so edits can invalidate a cached frame.
    pub(crate) fn poll_reload(&mut self) {
        if self.last_poll.elapsed() < HOT_RELOAD_POLL_INTERVAL {
            return;
        }
        self.last_poll = Instant::now();
        let Some(pack) = self.active_pack() else {
            return;
        };
        if !matches!(pack.source, VfxPackSource::Directory(_)) {
            return;
        }
        let previous = match self.failed_latch {
            FailedLatch::Latched(stamp) => stamp,
            FailedLatch::None => {
                let Some(installed) = self.installed else {
                    return;
                };
                installed.stamp
            }
        };
        if previous != pack.hot_reload_stamp() {
            self.retry_active_pack();
        }
    }

    /// Configured XDG & dev VFX directory paths.
    #[must_use]
    pub const fn paths(&self) -> &VfxPaths {
        &self.paths
    }

    /// Re-scans XDG data directories and `WAVORA_VFX_DIR`, invalidating
    /// hot-reload stamps and failure latches so modified packs recompile on
    /// the next frame. Returns `(valid_pack_count, diagnostic_count)`.
    pub fn rescan(&mut self) -> (usize, usize) {
        #[cfg(target_os = "linux")]
        self.cancel_warmup();
        let (packs, diagnostics) = discover_packs(&self.paths);
        self.packs = packs;
        self.diagnostics = diagnostics;
        self.installed = None;
        self.pending_overlay_uniforms = None;
        self.clear_failure();
        if let Some(active_id) = self.active_pack_id.clone() {
            if self.sentinel.is_quarantined(&active_id) {
                let pack_name = self
                    .packs
                    .iter()
                    .find(|p| p.manifest.id == active_id)
                    .map_or_else(|| active_id.clone(), |p| p.manifest.name.clone());
                self.record_failure(
                    active_id.clone(),
                    pack_name,
                    VfxFailureStage::Quarantined,
                    format!(
                        "VFX pack `{active_id}` was quarantined after a previous crash; clear quarantine to retry"
                    ),
                    None,
                );
            } else if !self.packs.iter().any(|p| p.manifest.id == active_id) {
                self.record_failure(
                    active_id.clone(),
                    active_id,
                    VfxFailureStage::Missing,
                    "VFX pack is no longer present on disk".to_owned(),
                    None,
                );
            }
        }
        self.bump_revision();
        (self.packs.len(), self.diagnostics.len())
    }

    /// All discovered valid VFX packs.
    #[must_use]
    pub fn packs(&self) -> &[VfxPack] {
        &self.packs
    }

    /// Non-fatal discovery diagnostics (malformed manifests, invalid archives).
    #[must_use]
    pub fn diagnostics(&self) -> &[VfxDiagnostic] {
        &self.diagnostics
    }

    /// Current unified loading state of the active/requested VFX pack.
    #[must_use]
    pub const fn load_state(&self) -> &VfxLoadState {
        &self.load_state
    }

    /// Active failure details when [`Self::load_state`] is [`VfxLoadState::Failed`].
    #[must_use]
    pub const fn load_failure(&self) -> Option<&VfxLoadFailure> {
        match &self.load_state {
            VfxLoadState::Ready => None,
            VfxLoadState::Failed(failure) => Some(failure),
        }
    }

    /// Monotonic sequence counter incremented whenever a new load failure occurs.
    #[must_use]
    pub const fn failure_seq(&self) -> u64 {
        self.failure_seq
    }

    /// Monotonic revision incremented on any pack selection, tuning, scale,
    /// conditioning, rescan, retry, install, or failure state transition so
    /// cached display lists invalidate immediately even while playback is paused.
    #[must_use]
    pub const fn state_revision(&self) -> u64 {
        self.state_revision
    }

    fn bump_revision(&mut self) {
        self.state_revision = self.state_revision.wrapping_add(1).max(1);
    }

    /// Most recent compiler or runtime error message for the selected pack, if any.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.load_failure().map(|f| f.message.as_str())
    }

    /// Whether `pack_id` is currently quarantined by the crash sentinel.
    #[must_use]
    pub fn is_quarantined(&self, pack_id: &str) -> bool {
        self.sentinel.is_quarantined(pack_id)
    }

    /// All currently quarantined pack IDs.
    #[must_use]
    pub fn quarantined_ids(&self) -> &BTreeSet<String> {
        self.sentinel.quarantined_ids()
    }

    /// Consumes structured startup recovery notices (quarantined or missing packs).
    pub fn take_startup_notices(&mut self) -> Vec<VfxStartupNotice> {
        std::mem::take(&mut self.startup_notices)
    }

    fn clear_failure(&mut self) {
        self.load_state = VfxLoadState::Ready;
        self.failed_latch = FailedLatch::None;
    }

    fn record_failure(
        &mut self,
        pack_id: String,
        pack_name: String,
        stage: VfxFailureStage,
        message: String,
        stamp: Option<SystemTime>,
    ) {
        self.load_state = VfxLoadState::Failed(VfxLoadFailure {
            pack_id,
            pack_name,
            stage,
            message,
        });
        self.failed_latch = FailedLatch::Latched(stamp);
        self.failure_seq = self.failure_seq.wrapping_add(1).max(1);
        self.bump_revision();
    }

    /// External packs require the Vulkan bindless ABI. A single-storage
    /// kernel can independently provide the built-in on D3D12.
    #[must_use]
    pub fn has_active_gpu_vfx(&self) -> bool {
        #[cfg(optics_dxil_kernel)]
        {
            self.chroma.is_some() && self.active_pack_id.is_none()
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            cfg!(target_os = "linux")
        }
    }

    /// The external pack ABI requires Vulkan bindless images and buffers.
    #[must_use]
    pub const fn supports_external_packs() -> bool {
        cfg!(target_os = "linux")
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
        self.has_active_gpu_vfx()
            && self
                .active_pack()
                .is_some_and(|p| p.manifest.overlay_pass.is_some())
    }

    /// Whether [`Self::render_scene_pack`] succeeded and staged conditioned
    /// uniforms for an immediate [`Self::render_overlay_over_image`] pass.
    #[must_use]
    #[cfg(target_os = "linux")]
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
    /// Missing or quarantined packs fall back cleanly to built-in `Chroma Wave`
    /// and queue a structured [`VfxStartupNotice`] without leaving a stuck error.
    pub fn apply_config(&mut self, config: &VfxConfig) {
        self.saved_pack_params = config.pack_params.clone();
        if let Some(pack_id) = config
            .active_pack_id
            .as_deref()
            .filter(|_| Self::supports_external_packs())
        {
            if self.sentinel.is_quarantined(pack_id) {
                let already_noticed = self.startup_notices.iter().any(
                    |n| matches!(n, VfxStartupNotice::Quarantined { pack_id: id } if id == pack_id),
                );
                if !already_noticed {
                    self.startup_notices.push(VfxStartupNotice::Quarantined {
                        pack_id: pack_id.to_owned(),
                    });
                }
                let _ = self.select_pack(None);
            } else if self.packs.iter().any(|p| p.manifest.id == pack_id) {
                let _ = self.select_pack(Some(pack_id));
            } else {
                self.startup_notices
                    .push(VfxStartupNotice::MissingFallback {
                        pack_id: pack_id.to_owned(),
                    });
                let _ = self.select_pack(None);
            }
        } else {
            let _ = self.select_pack(None);
        }
        self.set_render_scale(config.render_scale);
        self.set_conditioning(config.conditioning());
    }

    /// Exports the current user VFX selection and tuning for persistence.
    #[must_use]
    pub fn export_config(&self) -> VfxConfig {
        let mut pack_params = self.saved_pack_params.clone();
        if let Some(pack) = self.active_pack() {
            if !pack.manifest.params.is_empty() {
                pack_params.insert(
                    pack.manifest.id.clone(),
                    self.params[..pack.manifest.params.len()].to_vec(),
                );
            }
        } else {
            pack_params.insert(
                BUILTIN_PACK_PARAMS_KEY.to_owned(),
                self.params[..BUILTIN_DEFAULT_PARAMS.len()].to_vec(),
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

    /// Updates a single parameter slider value for the active pack (or built-in
    /// `Chroma Wave` when no external pack is selected).
    pub fn set_param(&mut self, index: usize, value: f32) {
        if index < MAX_VFX_PARAMS && value.is_finite() {
            let value = if self.active_pack_id.is_none() && index < BUILTIN_DEFAULT_PARAMS.len() {
                value.clamp(BUILTIN_PARAM_MIN, BUILTIN_PARAM_MAX)
            } else {
                value
            };
            if (self.params[index] - value).abs() > f32::EPSILON {
                self.params[index] = value;
                if let Some(pack) = self.active_pack() {
                    let count = pack.manifest.params.len();
                    let id = pack.manifest.id.clone();
                    if count > 0 {
                        self.saved_pack_params
                            .insert(id, self.params[..count].to_vec());
                    }
                } else if index < BUILTIN_DEFAULT_PARAMS.len() {
                    self.saved_pack_params.insert(
                        BUILTIN_PACK_PARAMS_KEY.to_owned(),
                        self.params[..BUILTIN_DEFAULT_PARAMS.len()].to_vec(),
                    );
                }
                self.bump_revision();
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
            let clamped = scale.clamp(0.25, 1.0);
            if (self.render_scale - clamped).abs() > f32::EPSILON {
                self.render_scale = clamped;
                self.bump_revision();
            }
        }
    }

    /// Updates the host display `HiDPI` scale factor (`1.0..=3.0`) so Pass 2
    /// (`Lyrics`) renders at physical display resolution (ADR-0015).
    pub fn set_display_scale(&mut self, scale: f32) {
        if scale.is_finite() {
            let clamped = scale.clamp(1.0, 3.0);
            if (self.display_scale - clamped).abs() > f32::EPSILON {
                self.display_scale = clamped;
                self.bump_revision();
            }
        }
    }

    /// Current perceptual audio conditioning configuration.
    #[must_use]
    pub const fn conditioning(&self) -> AudioConditioningConfig {
        self.conditioning
    }

    /// Updates the perceptual audio conditioning configuration.
    pub fn set_conditioning(&mut self, config: AudioConditioningConfig) {
        let normalized = config.normalized();
        if self.conditioning != normalized {
            self.conditioning = normalized;
            self.bump_revision();
        }
    }

    /// Current audio-envelope smoothing (`0.0` = snappy, `1.0` = fluid).
    #[must_use]
    pub fn smoothing(&self) -> f32 {
        self.conditioning.smoothing
    }

    /// Updates the audio-envelope smoothing (`0.0..=1.0`).
    pub fn set_smoothing(&mut self, value: f32) {
        if value.is_finite() {
            let clamped = value.clamp(0.0, 1.0);
            if (self.conditioning.smoothing - clamped).abs() > f32::EPSILON {
                self.conditioning.smoothing = clamped;
                self.bump_revision();
            }
        }
    }

    /// Selects a unified VFX pack (or `None` to return to built-in `Chroma Wave`).
    ///
    /// # Errors
    /// Returns a diagnostic if the pack is quarantined or missing.
    pub fn select_pack(&mut self, pack_id: Option<&str>) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        self.cancel_warmup();
        self.clear_failure();
        self.pointer.reset_clicks();
        self.pending_overlay_uniforms = None;
        let Some(id) = pack_id else {
            self.active_pack_id = None;
            self.installed = None;
            self.frame_index = 0;
            self.pack_start_elapsed = None;
            self.params = [0.0; MAX_VFX_PARAMS];
            let saved = self.saved_pack_params.get(BUILTIN_PACK_PARAMS_KEY);
            for (idx, &default_val) in BUILTIN_DEFAULT_PARAMS.iter().enumerate() {
                let val = saved
                    .and_then(|v| v.get(idx).copied())
                    .filter(|v| v.is_finite())
                    .unwrap_or(default_val)
                    .clamp(BUILTIN_PARAM_MIN, BUILTIN_PARAM_MAX);
                self.params[idx] = val;
            }
            let defaults = VfxConfig::default();
            self.render_scale = defaults.render_scale;
            self.conditioning = defaults.conditioning();
            #[cfg(target_os = "linux")]
            if let Some(gpu) = &mut self.gpu {
                gpu.clear_pack_pipelines();
            }
            self.sentinel.clear_pending();
            self.bump_revision();
            return Ok(());
        };
        if self.sentinel.is_quarantined(id) {
            let pack_name = self
                .packs
                .iter()
                .find(|p| p.manifest.id == id)
                .map_or_else(|| id.to_owned(), |p| p.manifest.name.clone());
            let msg = format!(
                "VFX pack `{id}` was quarantined after a previous crash; clear quarantine to retry"
            );
            self.active_pack_id = Some(id.to_owned());
            self.installed = None;
            #[cfg(target_os = "linux")]
            if let Some(gpu) = &mut self.gpu {
                gpu.clear_pack_pipelines();
            }
            self.sentinel.clear_pending();
            self.record_failure(
                id.to_owned(),
                pack_name,
                VfxFailureStage::Quarantined,
                msg.clone(),
                None,
            );
            return Err(msg);
        }
        let Some(pack) = self.packs.iter().find(|p| p.manifest.id == id).cloned() else {
            let msg = format!("VFX pack `{id}` not found");
            self.record_failure(
                id.to_owned(),
                id.to_owned(),
                VfxFailureStage::Missing,
                msg.clone(),
                None,
            );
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
        self.installed = None;
        self.frame_index = 0;
        self.pack_start_elapsed = None;
        self.bump_revision();
        Ok(())
    }

    /// Clears the failure latch and forces the active pack to recompile on the
    /// next rendered frame.
    pub fn retry_active_pack(&mut self) {
        #[cfg(target_os = "linux")]
        self.cancel_warmup();
        self.installed = None;
        self.pending_overlay_uniforms = None;
        self.clear_failure();
        self.bump_revision();
    }

    /// Clears quarantine for `pack_id`.
    pub fn clear_quarantine(&mut self, pack_id: &str) {
        self.sentinel.clear_quarantine(pack_id);
        if self
            .load_failure()
            .is_some_and(|f| f.stage == VfxFailureStage::Quarantined && f.pack_id == pack_id)
        {
            self.clear_failure();
            self.bump_revision();
        }
    }

    /// Clears quarantine for `pack_id` and immediately selects it.
    ///
    /// # Errors
    /// Returns a diagnostic if the pack is no longer discovered.
    pub fn clear_quarantine_and_select(&mut self, pack_id: &str) -> Result<(), String> {
        self.sentinel.clear_quarantine(pack_id);
        self.select_pack(Some(pack_id))
    }

    /// Validates, installs, and activates a VFX pack from a `.wvfx`/`.zip`
    /// archive or unpacked directory into `paths.data_dir`.
    ///
    /// All declared shaders (`entry`, `buffer_a`, `lyrics_pass`, `overlay_pass`,
    /// `[particles]`) are compiled or ABI-validated before touching `data_dir`
    /// so broken packs are rejected cleanly before installation.
    ///
    /// # Errors
    /// Returns a human-readable diagnostic if loading, validation, or copying fails.
    pub fn install_pack(&mut self, source_path: &Path) -> Result<VfxInstallOutcome, String> {
        let pack = VfxPack::load_from_path(source_path, VfxPackOrigin::User)?;
        validate_pack_shaders(&pack, Some(&self.paths.cache_dir))?;

        let pack_id = pack.manifest.id.clone();
        let pack_name = pack.manifest.name.clone();
        fs::create_dir_all(&self.paths.data_dir).map_err(|err| {
            format!(
                "failed to create VFX directory {}: {err}",
                self.paths.data_dir.display()
            )
        })?;

        let dest_dir = self.paths.data_dir.join(&pack_id);
        let dest_wvfx = self.paths.data_dir.join(format!("{pack_id}.wvfx"));
        let dest_zip = self.paths.data_dir.join(format!("{pack_id}.zip"));

        let same_path = |target: &Path| {
            fs::canonicalize(source_path)
                .is_ok_and(|src| fs::canonicalize(target).is_ok_and(|dst| src == dst))
        };

        let replaced = dest_dir.exists() || dest_wvfx.exists() || dest_zip.exists();
        let pid = std::process::id();

        match &pack.source {
            VfxPackSource::Archive(_) => {
                if !same_path(&dest_wvfx) {
                    let tmp_wvfx = self
                        .paths
                        .data_dir
                        .join(format!(".tmp-install-{pack_id}-{pid}.wvfx"));
                    let _ = fs::remove_file(&tmp_wvfx);
                    if let Err(err) = fs::copy(source_path, &tmp_wvfx) {
                        let _ = fs::remove_file(&tmp_wvfx);
                        return Err(format!(
                            "failed to stage {} to {}: {err}",
                            source_path.display(),
                            tmp_wvfx.display()
                        ));
                    }
                    if let Err(err) = fs::rename(&tmp_wvfx, &dest_wvfx) {
                        let _ = fs::remove_file(&tmp_wvfx);
                        return Err(format!("failed to install {}: {err}", dest_wvfx.display()));
                    }
                    if dest_dir.exists() {
                        let _ = fs::remove_dir_all(&dest_dir);
                    }
                    if dest_zip.exists() {
                        let _ = fs::remove_file(&dest_zip);
                    }
                }
            }
            VfxPackSource::Directory(_) => {
                if !same_path(&dest_dir) {
                    if let (Ok(src_canon), Ok(dst_canon)) =
                        (fs::canonicalize(source_path), fs::canonicalize(&dest_dir))
                        && (src_canon.starts_with(&dst_canon) || dst_canon.starts_with(&src_canon))
                    {
                        return Err(format!(
                            "cannot install nested VFX directory {} into {}",
                            source_path.display(),
                            dest_dir.display()
                        ));
                    }
                    let tmp_dir = self
                        .paths
                        .data_dir
                        .join(format!(".tmp-install-{pack_id}-{pid}"));
                    let _ = fs::remove_dir_all(&tmp_dir);
                    if let Err(err) = copy_dir_recursive(source_path, &tmp_dir) {
                        let _ = fs::remove_dir_all(&tmp_dir);
                        return Err(err);
                    }
                    let backup_dir = self
                        .paths
                        .data_dir
                        .join(format!(".tmp-backup-{pack_id}-{pid}"));
                    let _ = fs::remove_dir_all(&backup_dir);
                    let had_dest_dir = dest_dir.exists();
                    if had_dest_dir && let Err(err) = fs::rename(&dest_dir, &backup_dir) {
                        let _ = fs::remove_dir_all(&tmp_dir);
                        return Err(format!(
                            "failed to back up existing {}: {err}",
                            dest_dir.display()
                        ));
                    }
                    if let Err(err) = fs::rename(&tmp_dir, &dest_dir) {
                        let _ = fs::remove_dir_all(&tmp_dir);
                        if had_dest_dir {
                            let _ = fs::rename(&backup_dir, &dest_dir);
                        }
                        return Err(format!("failed to install {}: {err}", dest_dir.display()));
                    }
                    if had_dest_dir {
                        let _ = fs::remove_dir_all(&backup_dir);
                    }
                    if dest_wvfx.exists() {
                        let _ = fs::remove_file(&dest_wvfx);
                    }
                    if dest_zip.exists() {
                        let _ = fs::remove_file(&dest_zip);
                    }
                }
            }
        }

        // Installing or updating a pack clears any stale quarantine for its ID.
        self.sentinel.clear_quarantine(&pack_id);
        let _ = self.rescan();
        self.select_pack(Some(&pack_id))?;

        Ok(VfxInstallOutcome {
            pack_id,
            pack_name,
            replaced,
        })
    }

    /// Uninstalls a user-installed VFX pack from `paths.data_dir`.
    ///
    /// # Errors
    /// Returns a diagnostic if the pack does not exist, is not user-installed,
    /// or cannot be removed from disk.
    pub fn uninstall_pack(&mut self, pack_id: &str) -> Result<(), String> {
        let Some(pack) = self
            .packs
            .iter()
            .find(|p| p.manifest.id == pack_id)
            .cloned()
        else {
            return Err(format!("VFX pack `{pack_id}` not found"));
        };
        if !pack.is_uninstallable() {
            return Err(format!(
                "VFX pack `{pack_id}` is not a user-installed pack and cannot be uninstalled"
            ));
        }
        let target = pack.source_path();
        if !target.starts_with(&self.paths.data_dir) {
            return Err(format!(
                "refusing to delete VFX pack outside {}",
                self.paths.data_dir.display()
            ));
        }
        match &pack.source {
            VfxPackSource::Directory(dir) => fs::remove_dir_all(dir)
                .map_err(|err| format!("failed to remove {}: {err}", dir.display()))?,
            VfxPackSource::Archive(file) => fs::remove_file(file)
                .map_err(|err| format!("failed to remove {}: {err}", file.display()))?,
        }
        self.sentinel.clear_quarantine(pack_id);
        self.saved_pack_params.remove(pack_id);
        if self.active_pack_id.as_deref() == Some(pack_id) {
            let _ = self.select_pack(None);
        }
        let _ = self.rescan();
        Ok(())
    }

    /// Updates the interactive pointer state relative to the active VFX viewport.
    pub fn set_pointer_input(&mut self, input: VfxPointerInput) {
        self.pointer.update(input);
    }

    /// Avoid allocating strings and hashing tags until the content changes.
    pub fn sync_track_meta(&mut self, track: Option<(&str, &str, &str)>) {
        // Chroma Wave never samples the metadata atlas.
        let Some((title, artist, album)) = track.filter(|_| self.active_pack_id.is_some()) else {
            self.set_track_meta(None);
            return;
        };
        let album = (!album.trim().is_empty()).then_some(album);
        if self
            .track_meta
            .as_ref()
            .is_some_and(|m| m.title == title && m.artist == artist && m.album.as_deref() == album)
        {
            return;
        }
        self.set_track_meta(Some(VfxTrackMeta::new(
            title,
            artist,
            album.map(str::to_owned),
        )));
    }

    /// Updates the current track metadata snapshot for `sample_track_info(uv)`.
    pub fn set_track_meta(&mut self, meta: Option<VfxTrackMeta>) {
        let same_key = self.track_meta.as_ref().map(|m| m.key) == meta.as_ref().map(|m| m.key);
        if !same_key {
            self.track_meta = meta;
            self.bump_revision();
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

    /// Drop viewport-sized ping-pong images while retaining compiled pipelines.
    pub(crate) fn release_targets(&mut self) {
        self.pending_overlay_uniforms = None;
        #[cfg(target_os = "linux")]
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.reset_targets();
        }
    }

    /// Releases all GPU resources before Optics destroys the device.
    pub fn release(&mut self) {
        #[cfg(target_os = "linux")]
        self.cancel_warmup();
        #[cfg(target_os = "linux")]
        {
            self.gpu = None;
        }
        #[cfg(optics_dxil_kernel)]
        {
            self.chroma = None;
        }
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
    #[cfg(any(target_os = "linux", test, optics_dxil_kernel))]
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
    #[cfg(target_os = "linux")]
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
                self.sentinel.note_frame_submitted();
                Some(raw_img)
            }
            Err(err) => {
                let (pack_id, pack_name, stamp) = self.active_pack().map_or_else(
                    || {
                        (
                            BUILTIN_CHROMA_WAVE_ID.to_owned(),
                            "Chroma Wave".to_owned(),
                            None,
                        )
                    },
                    |p| {
                        (
                            p.manifest.id.clone(),
                            p.manifest.name.clone(),
                            p.hot_reload_stamp(),
                        )
                    },
                );
                self.record_failure(
                    pack_id,
                    pack_name,
                    VfxFailureStage::RuntimeDispatch,
                    err,
                    stamp,
                );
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
    #[cfg(target_os = "linux")]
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

        self.poll_reload();
        if self.failed_latch != FailedLatch::None {
            return None;
        }
        if let Some(pack_id) = self.active_pack_id.as_deref() {
            if self.sentinel.is_quarantined(pack_id) {
                return None;
            }
            let Some(pack) = self.active_pack() else {
                self.record_failure(
                    pack_id.to_owned(),
                    pack_id.to_owned(),
                    VfxFailureStage::Missing,
                    format!("VFX pack `{pack_id}` not found"),
                    None,
                );
                return None;
            };
            if self.installed.is_none()
                || self.gpu.as_ref().and_then(VfxGpuState::active_pack_id) != Some(pack_id)
            {
                // Only clone the manifest on activation, never on a steady frame.
                let mut pack = pack.clone();
                let pack_id = pack_id.to_owned();
                self.last_poll = Instant::now();
                if let Err(err) = pack.reload_manifest() {
                    self.record_failure(
                        pack_id,
                        pack.manifest.name.clone(),
                        VfxFailureStage::Manifest,
                        err,
                        pack.hot_reload_stamp(),
                    );
                    return None;
                }
                if let Some(slot) = self.packs.iter_mut().find(|p| p.manifest.id == pack_id) {
                    *slot = pack.clone();
                }
                if let Err((stage, err)) = self.compile_and_install(device, Some(&pack)) {
                    self.record_failure(
                        pack_id,
                        pack.manifest.name.clone(),
                        stage,
                        err,
                        pack.hot_reload_stamp(),
                    );
                    return None;
                }
                self.installed = Some(InstalledPack {
                    stamp: pack.hot_reload_stamp(),
                    first_dispatch: true,
                });
                self.clear_failure();
            }
            if let Some(active) = &mut self.installed
                && std::mem::take(&mut active.first_dispatch)
                && let Some(id) = self.active_pack_id.as_deref()
            {
                self.sentinel.begin_activation(id);
            }
        } else if self.gpu.as_ref().and_then(VfxGpuState::active_pack_id)
            != Some(BUILTIN_CHROMA_WAVE_ID)
        {
            if let Err((stage, err)) = self.compile_and_install(device, None) {
                self.record_failure(
                    BUILTIN_CHROMA_WAVE_ID.to_owned(),
                    "Chroma Wave".to_owned(),
                    stage,
                    err,
                    None,
                );
                return None;
            }
            self.clear_failure();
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

            if let Some(lyric_frame) = lyrics {
                let cues = [
                    lyric_frame.prev.as_deref(),
                    lyric_frame.current.as_deref(),
                    lyric_frame.next.as_deref(),
                ];
                let need_any = hits
                    .iter()
                    .zip(cues)
                    .any(|(&hit, cue)| !hit && cue.is_some());
                if need_any
                    || self
                        .lyric_raster
                        .as_ref()
                        .is_some_and(AsyncLyricRasterizer::has_pending_lyrics)
                {
                    let active_keys: Vec<u64> = desired_keys.into_iter().flatten().collect();
                    let async_raster = self.lyric_raster.get_or_insert_with(|| {
                        AsyncLyricRasterizer::with_fonts(self.fonts.clone())
                    });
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
            } else if let Some(async_raster) = &mut self.lyric_raster
                && async_raster.has_pending_lyrics()
            {
                async_raster.clear_lyrics();
            }
        } else if let Some(async_raster) = &mut self.lyric_raster
            && async_raster.has_pending_lyrics()
        {
            async_raster.clear_lyrics();
        }

        // Synchronize off-thread track metadata atlas (`sample_track_info(uv)`).
        if let Some(meta) = self.track_meta.as_ref() {
            if !gpu.track_info_matches(Some(meta.key)) {
                let async_raster = self
                    .lyric_raster
                    .get_or_insert_with(|| AsyncLyricRasterizer::with_fonts(self.fonts.clone()));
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
            if let Some(async_raster) = &mut self.lyric_raster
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
                    self.sentinel.note_frame_submitted();
                }
                Some(raw_img)
            }
            Err(err) => {
                self.pending_overlay_uniforms = None;
                let (pack_id, pack_name, stamp) = self.active_pack().map_or_else(
                    || {
                        (
                            BUILTIN_CHROMA_WAVE_ID.to_owned(),
                            "Chroma Wave".to_owned(),
                            None,
                        )
                    },
                    |p| {
                        (
                            p.manifest.id.clone(),
                            p.manifest.name.clone(),
                            p.hot_reload_stamp(),
                        )
                    },
                );
                self.record_failure(
                    pack_id,
                    pack_name,
                    VfxFailureStage::RuntimeDispatch,
                    err,
                    stamp,
                );
                None
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn compile_and_install(
        &mut self,
        device: &Device,
        pack: Option<&VfxPack>,
    ) -> Result<(), (VfxFailureStage, String)> {
        let compiled = match self.take_warmup() {
            Some(prepared) => prepared.shaders,
            None => compile_selection(pack, &self.paths.cache_dir)
                .map_err(|err| (VfxFailureStage::ShaderCompile, err))?,
        };
        let id = pack.map_or(BUILTIN_CHROMA_WAVE_ID, |p| p.manifest.id.as_str());
        self.install_shaders(device, id, &compiled)
    }

    #[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
struct PreparedPack {
    stamp: Option<SystemTime>,
    shaders: CompiledPackShaders,
}

#[cfg(target_os = "linux")]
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

// Non-Vulkan hosts validate all pack shaders on install but never dispatch them.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct CompiledPackShaders {
    main: crate::vfx::compiler::CompiledVfxShader,
    buffer_a: Option<crate::vfx::compiler::CompiledVfxShader>,
    lyrics: Option<crate::vfx::compiler::CompiledVfxShader>,
    overlay: Option<crate::vfx::compiler::CompiledVfxShader>,
    particles: Option<(crate::vfx::compiler::CompiledVfxShader, u32)>,
    per_pass_uniform_upload: bool,
}

fn compile_pack_shaders(
    pack: &VfxPack,
    cache_dir: Option<&Path>,
) -> Result<CompiledPackShaders, String> {
    use crate::vfx::manifest::VfxShaderAsset;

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

fn validate_pack_shaders(pack: &VfxPack, cache_dir: Option<&Path>) -> Result<(), String> {
    compile_pack_shaders(pack, cache_dir).map(|_| ())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|err| format!("failed to create directory {}: {err}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|err| format!("failed to read directory {}: {err}", src.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("failed to read entry in {}: {err}", src.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("failed to inspect {}: {err}", entry.path().display()))?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target).map_err(|err| {
                format!(
                    "failed to copy {} to {}: {err}",
                    entry.path().display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

// Keep pack metadata available on platforms without Vulkan compute.
#[cfg(not(target_os = "linux"))]
impl VfxManager {
    pub fn start_warmup(&mut self) {}

    #[cfg_attr(not(optics_dxil_kernel), allow(unused_variables))]
    pub fn finish_warmup(&mut self, device: &Device) {
        #[cfg(optics_dxil_kernel)]
        self.prepare_chroma(device);
    }

    #[cfg(optics_dxil_kernel)]
    fn prepare_chroma(&mut self, device: &Device) {
        if self.chroma.is_some()
            || self.active_pack_id.is_some()
            || self.failed_latch != FailedLatch::None
        {
            return;
        }
        if !optics_gfx::StorageKernel::supports_dxil(device) {
            return;
        }
        match super::storage::ChromaWave::new(device) {
            Ok(wave) => self.chroma = Some(wave),
            Err(err) => self.record_failure(
                BUILTIN_PACK_PARAMS_KEY.into(),
                "Chroma Wave".into(),
                VfxFailureStage::GpuPipeline,
                err.to_string(),
                None,
            ),
        }
    }

    #[must_use]
    pub fn has_pending_overlay(&self) -> bool {
        false
    }

    pub fn render_overlay_over_image(
        &mut self,
        _device: &Device,
        _phys_size: (u32, u32),
        _display_scale: f32,
        _backdrop_image: *mut sys::optics_gfx_image,
        _cover_image: Option<*mut c_void>,
    ) -> Option<*mut sys::optics_gfx_image> {
        None
    }

    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(optics_dxil_kernel), allow(unused_variables))]
    fn render_pack_internal(
        &mut self,
        device: &Device,
        viewport_size: (f32, f32),
        elapsed_sec: f64,
        dt_sec: f32,
        _track_pos_sec: f32,
        is_playing: bool,
        features: &AudioFeatures,
        _accent_srgb: [u8; 3],
        _secondary_srgb: [u8; 3],
        _cover_image: Option<*mut c_void>,
        _lyrics: Option<&VfxLyricFrame>,
        _include_overlay: bool,
    ) -> Option<*mut sys::optics_gfx_image> {
        #[cfg(optics_dxil_kernel)]
        {
            if self.active_pack_id.is_some() {
                return None;
            }
            self.prepare_chroma(device);
            let time = self.shader_time_sec(elapsed_sec);
            let wave = self.chroma.as_mut()?;
            let audio = self
                .conditioner
                .update(features, is_playing, dt_sec, self.conditioning);
            self.pointer.advance(dt_sec);
            self.pointer.clear_dirty();
            let aspect = viewport_size.0 / viewport_size.1.max(1.0);
            if let Err(err) = wave.render(aspect, time, &audio, &self.params) {
                self.chroma = None;
                self.record_failure(
                    BUILTIN_PACK_PARAMS_KEY.into(),
                    "Chroma Wave".into(),
                    VfxFailureStage::GpuPipeline,
                    err.to_string(),
                    None,
                );
                return None;
            }
            Some(wave.image.as_raw())
        }
        #[cfg(not(optics_dxil_kernel))]
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn unsupported_compute_skips_shader_warmup() {
        let root = tempfile::tempdir().unwrap();
        let mut manager = VfxManager::new(VfxPaths::isolated(root.path()));
        manager.start_warmup();
        assert!(!manager.has_active_gpu_vfx());
        assert!(!manager.has_pending_overlay());
        assert!(manager.load_failure().is_none());
    }

    #[test]
    fn vfx_directory_poll_is_throttled_and_recovers_after_an_edit() {
        let root = tempfile::tempdir().unwrap();
        let paths = VfxPaths::isolated(root.path());
        let dir = paths.data_dir.join("probe");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("manifest.toml"),
            "schema = 1\nid = \"probe\"\nname = \"Probe\"\nentry = \"main.wgsl\"\n",
        )
        .unwrap();
        fs::write(dir.join("main.wgsl"), "invalid").unwrap();
        let mut mgr = VfxManager::new(paths);
        mgr.select_pack(Some("probe")).unwrap();
        let stamp = mgr.active_pack().unwrap().hot_reload_stamp();
        mgr.record_failure(
            "probe".into(),
            "Probe".into(),
            VfxFailureStage::ShaderCompile,
            "invalid".into(),
            stamp,
        );
        mgr.last_poll = Instant::now()
            .checked_sub(HOT_RELOAD_POLL_INTERVAL)
            .unwrap();
        mgr.poll_reload();
        assert!(mgr.load_failure().is_some());
        fs::File::options()
            .write(true)
            .open(dir.join("main.wgsl"))
            .unwrap()
            .set_modified(stamp.unwrap() + Duration::from_secs(10))
            .unwrap();
        mgr.last_poll = Instant::now();
        mgr.poll_reload();
        assert!(mgr.load_failure().is_some());
        mgr.last_poll = mgr.last_poll.checked_sub(HOT_RELOAD_POLL_INTERVAL).unwrap();
        mgr.poll_reload();
        assert!(mgr.load_failure().is_none());
        assert!(mgr.installed.is_none());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn vfx_archive_stays_resident_across_polls_and_reopens_until_retry() {
        use std::io::Write;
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
        let mut mgr = VfxManager::new(paths);
        mgr.select_pack(Some("probe")).unwrap();
        mgr.start_warmup();
        let prepared = mgr.take_warmup().unwrap();
        mgr.install_prepared(&device, &prepared);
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
                crate::DEFAULT_STAGE_ACCENT,
                crate::DEFAULT_STAGE_SECONDARY,
                None,
                None,
            )
        };
        assert!(render(&mut mgr).is_some());
        assert!(sentinel.exists());
        for _ in 0..4 {
            mgr.last_poll = mgr.last_poll.checked_sub(HOT_RELOAD_POLL_INTERVAL).unwrap();
            assert!(render(&mut mgr).is_some());
        }
        assert!(!sentinel.exists());
        mgr.release_targets();
        assert!(render(&mut mgr).is_some());
        mgr.retry_active_pack();
        assert!(render(&mut mgr).is_none());
        assert!(mgr.load_failure().is_some());
    }

    #[test]
    fn vfx_track_metadata_skips_builtin_and_identical_tags() {
        let root = tempfile::tempdir().unwrap();
        let mut mgr = VfxManager::new(VfxPaths::isolated(root.path()));
        let track = Some(("Test", "Artist", ""));
        mgr.sync_track_meta(track);
        assert!(mgr.track_meta_key().is_none());
        mgr.active_pack_id = Some("external".into());
        mgr.sync_track_meta(track);
        let key = mgr.track_meta_key().unwrap();
        let revision = mgr.state_revision();
        mgr.sync_track_meta(track);
        assert_eq!(mgr.state_revision(), revision);
        mgr.sync_track_meta(Some(("Test", "Artist", "Album")));
        assert_ne!(mgr.track_meta_key(), Some(key));
        mgr.sync_track_meta(None);
        assert!(mgr.track_meta_key().is_none());
    }

    #[test]
    fn typography_changes_invalidate_existing_cues_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut manager = VfxManager::new(VfxPaths::isolated(dir.path()));
        manager.last_lyric_keys = [Some(1), Some(2), None];
        let revision = manager.state_revision();
        let mut fonts = wavora_fonts::Resolved::default();
        manager.set_fonts(&fonts);
        assert_eq!(manager.state_revision(), revision);
        fonts.lyrics_percent = 110;
        manager.set_fonts(&fonts);
        assert_eq!(manager.last_lyric_keys, [None; 3]);
        assert_eq!(manager.state_revision(), revision + 1);
        manager.set_fonts(&fonts);
        assert_eq!(manager.state_revision(), revision + 1);
    }
}
