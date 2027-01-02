//! Host↔Shader ABI v1: `VfxUniforms`, `VfxPushConstants`, audio texture
//! packing, and TTML semantic lyric frame snapshots (ADR-0010).

use crate::vfx::conditioning::condition_spectrum_for_vfx;
use crate::vfx::manifest::MAX_VFX_PARAMS;
use wavora_audio_analysis::{AudioFeatures, SPECTRUM_BANDS};

/// Number of `vec4<f32>` rows packed into the uniform texture (`16 * 4 = 64` floats).
pub const VFX_UNIFORM_VEC4_COUNT: usize = 16;

/// Push-constant `flags` bit indicating `backdrop_handle` holds a valid prior pass.
pub const VFX_FLAG_HAS_BACKDROP: u32 = 1 << 0;

/// Push-constant `flags` bit indicating `track_info_handle` holds a resident track metadata texture.
pub const VFX_FLAG_HAS_TRACK_INFO: u32 = 1 << 1;

/// Maximum pointer travel in logical pixels between press and release to count as a clean click.
pub const VFX_CLICK_DRAG_THRESHOLD_PX: f32 = 8.0;

/// Duration (seconds) after a click during which the host keeps requesting animation
/// frames even while playback is paused so card-flip / spring shaders settle smoothly.
pub const VFX_CLICK_SETTLE_SEC: f32 = 1.5;

/// Sentinel `click_age_sec` before any click has occurred (far past any transition curve).
pub const VFX_CLICK_INITIAL_AGE_SEC: f32 = 999.0;

/// Width in pixels of the lossless `RGBA8_UNORM` uniform texture (one `f32` per
/// pixel, bit-packed as 4 little-endian bytes).
pub const VFX_UNIFORM_TEX_WIDTH: u32 = (VFX_UNIFORM_VEC4_COUNT * 4) as u32;

/// Dimensions of the Shadertoy-compatible `iAudio` texture (`32 x 2`, row 0 =
/// logarithmic spectrum, row 1 = waveform).
pub const VFX_AUDIO_TEX_WIDTH: u32 = SPECTRUM_BANDS as u32;
pub const VFX_AUDIO_TEX_HEIGHT: u32 = 2;

/// Complete Host↔Shader uniform payload (ADR-0010 §4, extended by ADR-0027).
///
/// Stored as 16 `vec4<f32>` slots and uploaded losslessly as exact IEEE-754
/// `f32` bits in a `64 x 1` `RGBA8_UNORM` texture so both `.wgsl` and `.spv`
/// shaders read full-precision floats through Optics's existing bindless
/// sampled-image heap without extra descriptor sets. Rows `0..14` stay
/// bit-identical to ABI v1.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VfxUniforms {
    /// `(width_px, height_px, aspect_ratio, render_scale)`
    pub i_resolution: [f32; 4],
    /// `(elapsed_sec, dt_sec, float(frame_index), track_pos_sec)`
    pub i_time: [f32; 4],
    /// `(energy_01, loudness_norm_01, rms, peak)`
    pub i_loudness: [f32; 4],
    /// `(energy_smooth, loudness_smooth, onset_01, spectral_flux)`
    pub i_loudness_smooth: [f32; 4],
    /// `(bass, mid, treble, dominant_freq_norm_01)`
    pub i_bands: [f32; 4],
    /// `(pitch_hz, pitch_midi_norm_01, pitch_confidence_01, centroid_norm_01)`
    pub i_pitch: [f32; 4],
    /// Active theme/cover primary accent `(r, g, b, 1.0)` in linear RGB.
    pub i_accent: [f32; 4],
    /// Active theme/cover secondary accent `(r, g, b, 1.0)` in linear RGB.
    pub i_secondary: [f32; 4],
    /// `(current_progress_01, current_age_sec, prev_age_sec, next_eta_sec)`
    pub i_lyric_timing: [f32; 4],
    /// `(has_prev, has_current, has_next, transition_alpha_01)`
    pub i_lyric_flags: [f32; 4],
    /// `(prev_aspect, current_aspect, next_aspect, is_playing_01)`
    pub i_lyric_aspect: [f32; 4],
    /// User-tuned parameter sliders `0..3`.
    pub i_params0: [f32; 4],
    /// User-tuned parameter sliders `4..7`.
    pub i_params1: [f32; 4],
    /// Interactive pointer state: `(norm_x, norm_y, is_hover_01, is_down_01)`.
    pub i_pointer: [f32; 4],
    /// Interactive click state: `(click_norm_x, click_norm_y, click_count, click_age_sec)`.
    pub i_pointer_click: [f32; 4],
    /// Active slot durations and speed:
    /// `(prev_duration_sec, current_duration_sec, next_duration_sec, playback_speed)`.
    pub i_lyric_durations: [f32; 4],
}

impl Default for VfxUniforms {
    fn default() -> Self {
        Self {
            i_resolution: [1.0, 1.0, 1.0, 1.0],
            i_time: [0.0; 4],
            i_loudness: [0.0; 4],
            i_loudness_smooth: [0.0; 4],
            i_bands: [0.0; 4],
            i_pitch: [0.0; 4],
            i_accent: [0.44, 0.96, 0.85, 1.0],
            i_secondary: [0.42, 0.58, 1.0, 1.0],
            i_lyric_timing: [0.0; 4],
            i_lyric_flags: [0.0, 0.0, 0.0, 1.0],
            i_lyric_aspect: [1.0, 1.0, 1.0, 0.0],
            i_params0: [0.0; 4],
            i_params1: [0.0; 4],
            i_pointer: [0.5, 0.5, 0.0, 0.0],
            i_pointer_click: [0.5, 0.5, 0.0, VFX_CLICK_INITIAL_AGE_SEC],
            i_lyric_durations: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

impl VfxUniforms {
    /// Packs all 64 `f32` uniform values as exact little-endian bytes for upload
    /// into the `64 x 1` `RGBA8_UNORM` uniform texture.
    #[must_use]
    pub fn to_rgba8_bytes(&self) -> [u8; VFX_UNIFORM_VEC4_COUNT * 16] {
        let rows: [[f32; 4]; VFX_UNIFORM_VEC4_COUNT] = [
            self.i_resolution,
            self.i_time,
            self.i_loudness,
            self.i_loudness_smooth,
            self.i_bands,
            self.i_pitch,
            self.i_accent,
            self.i_secondary,
            self.i_lyric_timing,
            self.i_lyric_flags,
            self.i_lyric_aspect,
            self.i_params0,
            self.i_params1,
            self.i_pointer,
            self.i_pointer_click,
            self.i_lyric_durations,
        ];
        let mut out = [0_u8; VFX_UNIFORM_VEC4_COUNT * 16];
        let mut cursor = 0;
        for row in rows {
            for val in row {
                let bytes = val.to_le_bytes();
                out[cursor..cursor + 4].copy_from_slice(&bytes);
                cursor += 4;
            }
        }
        out
    }

    /// Sets the 8 user parameter sliders.
    pub fn set_params(&mut self, params: &[f32; MAX_VFX_PARAMS]) {
        self.i_params0.copy_from_slice(&params[0..4]);
        self.i_params1.copy_from_slice(&params[4..8]);
    }
}

/// Number of `u32` words per persistent GPU particle (`16 * 4 = 64` bytes:
/// `pos_age`, `vel_life`, `color`, `extra`).
pub const VFX_PARTICLE_STRIDE_WORDS: u32 = 16;

/// Channels stored per pixel in the HDR particle atomic accumulation buffer (`RGB`).
pub const VFX_ACCUM_CHANNELS: u32 = 3;

/// Default persistent GPU particle pool size when `[particles]` omits `count`.
pub const VFX_PARTICLE_DEFAULT_COUNT: u32 = 16_384;

/// Minimum allowed `[particles].count`.
pub const VFX_PARTICLE_MIN_COUNT: u32 = 1024;

/// Maximum allowed `[particles].count` (bounded VRAM & compute budget).
pub const VFX_PARTICLE_MAX_COUNT: u32 = 65_536;

/// Push constants sent to every VFX compute dispatch (must fit inside Optics's
/// guaranteed `OPTICS_GFX_SHADER_PUSH_CONSTANT_BYTES` budget from
/// `<optics/gfx/shader_abi.h>`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VfxPushConstants {
    pub out_handle: u32,
    pub sampler_handle: u32,
    pub uniforms_handle: u32,
    pub audio_handle: u32,
    pub cover_handle: u32,
    pub prev_frame_handle: u32,
    pub backdrop_handle: u32,
    pub lyric_prev_handle: u32,
    pub lyric_curr_handle: u32,
    pub lyric_next_handle: u32,
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    /// Bindless `@group(0) @binding(3)` handle for persistent particle state (`u32::MAX` if unused).
    pub particle_buf_handle: u32,
    /// Bindless `@group(0) @binding(3)` handle for HDR RGB particle accumulator (`u32::MAX` if unused).
    pub accum_buf_handle: u32,
    /// Active particle pool count (`0` when no particle shader is bound).
    pub particle_count: u32,
    /// Monotonic generation counter incremented whenever lyric cues rotate.
    pub lyric_cue_gen: u32,
    /// Bindless `@group(0) @binding(0)` sampled handle for the rasterized track
    /// metadata texture (`R` = title, `G` = artist, `B` = album, `A` = coverage).
    pub track_info_handle: u32,
    /// Per-pass scale factor exposed as `i_resolution().w` (`render_scale` on
    /// Pass 1, `display_scale` on `HiDPI` Pass 2/3) so multi-pass WGSL packs
    /// share a single `uniforms_image` upload per frame without CPU-GPU stalls.
    pub pass_scale: f32,
}

impl VfxPushConstants {
    pub const BYTE_SIZE: u32 = 76;
}

const _: () =
    assert!(std::mem::size_of::<VfxPushConstants>() == VfxPushConstants::BYTE_SIZE as usize);
const _: () = assert!(
    std::mem::size_of::<VfxPushConstants>()
        <= optics_gfx::sys::OPTICS_GFX_SHADER_PUSH_CONSTANT_BYTES as usize
);
const _: () = assert!(std::mem::size_of::<VfxUniforms>() == VFX_UNIFORM_VEC4_COUNT * 16);

/// Maps `loudness_db` (`-60..=0 dBFS`) linearly into `0.0..=1.0`.
#[must_use]
pub fn normalize_loudness_db(loudness_db: f32) -> f32 {
    if !loudness_db.is_finite() {
        return 0.0;
    }
    ((loudness_db + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Maps a fundamental frequency in Hz logarithmically across human musical
/// pitch range (`C2 = 65.41 Hz` to `C7 = 2093.0 Hz`, 5 octaves) into `0.0..=1.0`.
#[must_use]
pub fn normalize_pitch_hz(pitch_hz: f32) -> f32 {
    const MIN_HZ: f32 = 65.406_39; // C2
    const OCTAVES: f32 = 5.0; // C2..C7
    if !pitch_hz.is_finite() || pitch_hz <= 20.0 {
        return 0.0;
    }
    ((pitch_hz / MIN_HZ).log2() / OCTAVES).clamp(0.0, 1.0)
}

/// Maps spectral centroid / dominant frequency (`120 Hz..12 kHz`) logarithmically
/// into `0.0..=1.0`.
#[must_use]
pub fn normalize_frequency_hz(freq_hz: f32) -> f32 {
    const MIN_HZ: f32 = 120.0;
    const MAX_HZ: f32 = 12_000.0;
    if !freq_hz.is_finite() || freq_hz <= 20.0 {
        return 0.0;
    }
    let span = (MAX_HZ / MIN_HZ).log2();
    ((freq_hz / MIN_HZ).log2() / span).clamp(0.0, 1.0)
}

/// Converts an sRGB `[u8; 3]` theme color into linear `[f32; 4]`.
#[must_use]
pub fn srgb_to_linear_vec4(rgb: [u8; 3]) -> [f32; 4] {
    fn channel(c: u8) -> f32 {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    [channel(rgb[0]), channel(rgb[1]), channel(rgb[2]), 1.0]
}

/// Packs an already-conditioned 32-band spectrum and band energies into the
/// `32 x 2` `RGBA8_UNORM` `iAudio` texture (row 0 = spectrum, row 1 = waveform).
#[must_use]
pub fn pack_conditioned_audio_texture(
    conditioned_spectrum: &[f32; SPECTRUM_BANDS],
    bass: f32,
    mid: f32,
    treble: f32,
    phase: f64,
) -> [u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize] {
    let mut bytes = [0_u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize];
    for (i, &mag) in conditioned_spectrum.iter().enumerate() {
        let v = (mag.clamp(0.0, 1.0) * 255.0).round() as u8;
        let idx = i * 4;
        bytes[idx] = v;
        bytes[idx + 1] = v;
        bytes[idx + 2] = v;
        bytes[idx + 3] = 255;

        // Row 1: smooth audio-reactive waveform derived from band energy & phase.
        // Reduce each harmonic's angle modulo TAU in f64 after scaling so
        // non-integer rates (5.2, 8.7) stay continuous across all time scales.
        let t = (i as f64) / (SPECTRUM_BANDS as f64);
        let a1 = (t * std::f64::consts::TAU * 2.0 + phase * 3.0).rem_euclid(std::f64::consts::TAU);
        let a2 = (t * std::f64::consts::TAU * 5.0 - phase * 5.2).rem_euclid(std::f64::consts::TAU);
        let a3 = (t * std::f64::consts::TAU * 11.0 + phase * 8.7).rem_euclid(std::f64::consts::TAU);
        let wave = 0.5
            + 0.28 * bass * (a1.sin() as f32)
            + 0.16 * mid * (a2.sin() as f32)
            + 0.10 * treble * (a3.cos() as f32);
        let w = (wave.clamp(0.0, 1.0) * 255.0).round() as u8;
        let row1 = (SPECTRUM_BANDS + i) * 4;
        bytes[row1] = w;
        bytes[row1 + 1] = w;
        bytes[row1 + 2] = w;
        bytes[row1 + 3] = 255;
    }
    bytes
}

/// Packs a smoothed 32-band spectrum (applying default VFX conditioning) and
/// band energies into the `32 x 2` `RGBA8_UNORM` `iAudio` texture.
#[must_use]
pub fn pack_smoothed_audio_texture(
    spectrum: &[f32; SPECTRUM_BANDS],
    bass: f32,
    mid: f32,
    treble: f32,
    phase: f64,
) -> [u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize] {
    let conditioned = condition_spectrum_for_vfx(spectrum);
    pack_conditioned_audio_texture(&conditioned, bass, mid, treble, phase)
}

/// Packs `AudioFeatures` into a `32 x 2` `RGBA8_UNORM` image buffer (Shadertoy
/// `iAudio` convention: row 0 = FFT spectrum, row 1 = synthetic/phase waveform).
#[must_use]
pub fn pack_audio_texture(
    features: &AudioFeatures,
    phase: f64,
) -> [u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize] {
    pack_smoothed_audio_texture(
        &features.spectrum,
        features.bass,
        features.mid,
        features.treble,
        phase,
    )
}

/// One timed syllable/word segment within a lyric cue for semantic rasterization.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxLyricSegment {
    pub text: String,
    /// Normalized start time within the parent cue (`0.0..=1.0`).
    pub start_norm: f32,
    /// Normalized end time within the parent cue (`0.0..=1.0`).
    pub end_norm: f32,
}

/// Host-supplied timed lyric snapshot for one cue slot (`Prev`, `Current`, or
/// `Next`).
#[derive(Debug, Clone, PartialEq)]
pub struct VfxLyricCue {
    /// Stable monotonic cue identity (hash or `(track_id, cue_index)`) used to
    /// skip re-rasterization when the cue has not changed.
    pub key: u64,
    pub text: String,
    pub translation: Option<String>,
    /// Optional word/syllable segments from W3C TTML (`LyricSegment`).
    pub segments: Vec<VfxLyricSegment>,
    /// `0.0` = lead vocal, `1.0` = backing vocal.
    pub role: f32,
}

/// Complete lyric state passed from the host to the VFX stage each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxLyricFrame {
    pub prev: Option<std::sync::Arc<VfxLyricCue>>,
    pub current: Option<std::sync::Arc<VfxLyricCue>>,
    pub next: Option<std::sync::Arc<VfxLyricCue>>,
    /// Additional upcoming cues strictly after `next` prefetched off-thread so
    /// rapid cue bursts never stall on CPU shaping (ADR-0027 `INV-SYNC-08`).
    pub lookahead: Vec<std::sync::Arc<VfxLyricCue>>,
    /// Active cue normalized progress (`0.0..=1.0`).
    pub current_progress: f32,
    /// Seconds elapsed since the active cue started.
    pub current_age_sec: f32,
    /// Seconds elapsed since `prev` cue deactivated (drives particle dispersion).
    pub prev_age_sec: f32,
    /// Seconds until `next` cue starts.
    pub next_eta_sec: f32,
    /// Active slot duration (seconds) of `prev`, `current`, and `next`.
    pub prev_duration_sec: f32,
    pub current_duration_sec: f32,
    pub next_duration_sec: f32,
    /// Live playback speed multiplier (`0.5..=2.0`) for wall-clock adaptation.
    pub playback_speed: f32,
}

impl Default for VfxLyricFrame {
    fn default() -> Self {
        Self {
            prev: None,
            current: None,
            next: None,
            lookahead: Vec::new(),
            current_progress: 0.0,
            current_age_sec: 0.0,
            prev_age_sec: 0.0,
            next_eta_sec: 0.0,
            prev_duration_sec: 0.0,
            current_duration_sec: 0.0,
            next_duration_sec: 0.0,
            playback_speed: 1.0,
        }
    }
}

/// Host-supplied per-frame pointer sample relative to the active VFX viewport.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct VfxPointerInput {
    /// Normalized pointer X in `[0.0, 1.0]` across the VFX viewport (`0.0` = left).
    pub norm_x: f32,
    /// Normalized pointer Y in `[0.0, 1.0]` across the VFX viewport (`0.0` = top).
    pub norm_y: f32,
    /// Whether the pointer is inside the VFX viewport and not occluded by UI chrome.
    pub is_hover: bool,
    /// Whether the primary pointer button is currently held down on the VFX viewport.
    pub is_down: bool,
    /// Rising-edge primary button press on this frame.
    pub pressed: bool,
    /// Falling-edge primary button release on this frame.
    pub released: bool,
    /// Viewport-local logical pixel position (used to distinguish clean clicks from drags).
    pub local_px: (f32, f32),
}

/// Stateful host-side tracker that converts raw [`VfxPointerInput`] frames into
/// `i_pointer` / `i_pointer_click` uniforms with drag-safe click detection and
/// paused-mode settle tracking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VfxPointerTracker {
    norm_x: f32,
    norm_y: f32,
    is_hover: bool,
    is_down: bool,
    press_origin_px: Option<(f32, f32)>,
    click_norm_x: f32,
    click_norm_y: f32,
    click_count: u32,
    click_age_sec: f32,
    dirty: bool,
}

impl Default for VfxPointerTracker {
    fn default() -> Self {
        Self {
            norm_x: 0.5,
            norm_y: 0.5,
            is_hover: false,
            is_down: false,
            press_origin_px: None,
            click_norm_x: 0.5,
            click_norm_y: 0.5,
            click_count: 0,
            click_age_sec: VFX_CLICK_INITIAL_AGE_SEC,
            dirty: false,
        }
    }
}

impl VfxPointerTracker {
    /// Updates pointer position, hover/down flags, and clean click detection.
    pub fn update(&mut self, input: VfxPointerInput) {
        let next_hover = input.is_hover;
        let next_x = if next_hover && input.norm_x.is_finite() {
            input.norm_x.clamp(0.0, 1.0)
        } else {
            self.norm_x
        };
        let next_y = if next_hover && input.norm_y.is_finite() {
            input.norm_y.clamp(0.0, 1.0)
        } else {
            self.norm_y
        };
        let next_down = next_hover && input.is_down;

        if input.pressed {
            if next_hover {
                self.press_origin_px = Some(input.local_px);
            } else {
                self.press_origin_px = None;
            }
        }

        let mut clicked = false;
        if input.released {
            if let Some((ox, oy)) = self.press_origin_px.take()
                && next_hover
            {
                let dx = input.local_px.0 - ox;
                let dy = input.local_px.1 - oy;
                if dx.hypot(dy) <= VFX_CLICK_DRAG_THRESHOLD_PX {
                    self.click_norm_x = next_x;
                    self.click_norm_y = next_y;
                    self.click_count = self.click_count.wrapping_add(1);
                    self.click_age_sec = 0.0;
                    clicked = true;
                }
            }
        } else if !input.is_down {
            self.press_origin_px = None;
        }

        let moved = (next_x - self.norm_x).abs() > 1e-4 || (next_y - self.norm_y).abs() > 1e-4;
        if moved || next_hover != self.is_hover || next_down != self.is_down || clicked {
            self.dirty = true;
        }

        self.norm_x = next_x;
        self.norm_y = next_y;
        self.is_hover = next_hover;
        self.is_down = next_down;
    }

    /// Advances `click_age_sec` by `dt_sec` when a click has occurred.
    pub fn advance(&mut self, dt_sec: f32) {
        if self.click_count > 0 && dt_sec.is_finite() && dt_sec > 0.0 {
            self.click_age_sec = (self.click_age_sec + dt_sec).min(VFX_CLICK_INITIAL_AGE_SEC);
        }
    }

    /// Resets click counter and age (e.g., when switching VFX packs so cards
    /// start front-side up).
    pub fn reset_clicks(&mut self) {
        self.press_origin_px = None;
        self.click_norm_x = 0.5;
        self.click_norm_y = 0.5;
        self.click_count = 0;
        self.click_age_sec = VFX_CLICK_INITIAL_AGE_SEC;
        self.dirty = true;
    }

    /// Returns `true` when pointer state changed since the last render or a
    /// recent click transition is still settling.
    #[must_use]
    pub fn needs_redraw(&self) -> bool {
        self.dirty || self.is_settling()
    }

    /// Returns `true` while a recent click transition is within the settle window.
    #[must_use]
    pub fn is_settling(&self) -> bool {
        self.click_count > 0 && self.click_age_sec < VFX_CLICK_SETTLE_SEC
    }

    /// Clears the one-shot pointer dirty flag after dispatching a frame.
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// Returns `i_pointer = [norm_x, norm_y, is_hover, is_down]`.
    #[must_use]
    pub const fn pointer_vec4(&self) -> [f32; 4] {
        [
            self.norm_x,
            self.norm_y,
            if self.is_hover { 1.0 } else { 0.0 },
            if self.is_down { 1.0 } else { 0.0 },
        ]
    }

    /// Returns `i_pointer_click = [click_norm_x, click_norm_y, click_count, click_age_sec]`.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub const fn click_vec4(&self) -> [f32; 4] {
        [
            self.click_norm_x,
            self.click_norm_y,
            self.click_count as f32,
            self.click_age_sec,
        ]
    }
}

/// Host-supplied track metadata snapshot for off-thread semantic rasterization
/// (`sample_track_info(uv)` in shaders: `R` = title, `G` = artist, `B` = album,
/// `A` = combined coverage).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfxTrackMeta {
    /// Stable content key used to skip redundant rasterization and VRAM upload.
    pub key: u64,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
}

impl VfxTrackMeta {
    /// Builds a [`VfxTrackMeta`] with a deterministic `blake3`-derived key.
    #[must_use]
    pub fn new(title: impl Into<String>, artist: impl Into<String>, album: Option<String>) -> Self {
        let title = title.into();
        let artist = artist.into();
        let album = album.filter(|a| !a.trim().is_empty());
        let mut hasher = blake3::Hasher::new();
        hasher.update(title.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(artist.as_bytes());
        hasher.update(b"\x1f");
        if let Some(a) = &album {
            hasher.update(a.as_bytes());
        }
        let hash = hasher.finalize();
        let mut key_bytes = [0_u8; 8];
        key_bytes.copy_from_slice(&hash.as_bytes()[..8]);
        let key = u64::from_le_bytes(key_bytes).max(1);
        Self {
            key,
            title,
            artist,
            album,
        }
    }
}
