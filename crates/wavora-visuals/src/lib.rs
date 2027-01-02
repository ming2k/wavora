//! Audio-reactive GPU visual engine rendered with Optics GFX (ADR-0010 / ADR-0016).

#[allow(unsafe_code)]
mod target;
pub mod vfx;

use optics_gfx::Device;
use std::ffi::c_void;
use std::sync::{Arc, RwLock};
use wavora_audio_analysis::AudioFeatures;

/// Default signature accent RGB for the built-in `Chroma Wave` stage and system
/// palette when no external VFX pack overrides it.
pub const DEFAULT_STAGE_ACCENT: [u8; 3] = [174, 111, 255];

/// Default secondary RGB for the built-in `Chroma Wave` stage.
pub const DEFAULT_STAGE_SECONDARY: [u8; 3] = [72, 218, 255];

/// Limit the envelope response to 33 ms during a stall so a late frame
/// cannot push every meter to its peak. Motion uses elapsed time.
const MAX_ENVELOPE_DT: f32 = 1.0 / 30.0;

/// Maximum stage-clock seconds between present-relevant refreshes while
/// playing. Bounds the pixel error a cadence-capped host may accumulate by
/// skipping presents during quiet stretches of ambient motion to ~half a
/// second of slow backdrop drift — below what a viewer tracks as "frozen".
const REFRESH_MIN_INTERVAL: f32 = 0.5;

/// Envelope delta treated as "pixels changed": one LSB of an 8-bit channel.
/// Deltas at or below this vanish in the quantized output, so presenting a
/// frame that only moved this much would waste the entire present.
const FEATURE_EPSILON: f32 = 1.0 / 255.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StageViewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl StageViewport {
    pub(crate) fn is_visible(self) -> bool {
        self.width >= 80.0 && self.height >= 80.0
    }
}

/// Animated, normalized values used by the compact audio metric bars.
///
/// The order is loudness, pitch, spectral centroid, and onset. Keeping the
/// snapshot value-only lets the UI render it without taking ownership of the
/// animation clock or duplicating the feature mapping.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioMetricSnapshot {
    pub levels: [f32; 4],
    pub pulses: [f32; 4],
}

#[derive(Debug, Clone, Copy, Default)]
struct BallisticMetric {
    level: f32,
    fall_velocity: f32,
    pulse: f32,
}

impl BallisticMetric {
    fn update(&mut self, target: f32, impulse: f32, gravity: f32, pulse_decay: f32, dt: f32) {
        let target = target.clamp(0.0, 1.0);
        let rise = (target - self.level).max(0.0);
        if target >= self.level {
            self.level = target;
            self.fall_velocity = 0.0;
        } else {
            let fall_distance = self.fall_velocity.mul_add(dt, 0.5 * gravity * dt * dt);
            self.fall_velocity += gravity * dt;
            self.level = (self.level - fall_distance).max(target);
            if (self.level - target).abs() <= f32::EPSILON {
                self.fall_velocity = 0.0;
            }
        }
        let decayed = self.pulse * (-pulse_decay * dt).exp();
        self.pulse = decayed.max((impulse + rise * 0.9).clamp(0.0, 1.0));
    }

    fn is_settled(self) -> bool {
        const EPSILON: f32 = 0.001;
        self.level <= EPSILON && self.fall_velocity <= EPSILON && self.pulse <= EPSILON
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct AudioMetricMotion {
    metrics: [BallisticMetric; 4],
    last_pitch: f32,
    last_centroid: f32,
}

impl AudioMetricMotion {
    fn update(&mut self, measured: &AudioFeatures, dt: f32) {
        let loudness = ((measured.loudness_db + 54.0) / 48.0)
            .clamp(0.0, 1.0)
            .max((measured.energy * 1.12).clamp(0.0, 1.0));
        let pitch = if measured.pitch_hz > 20.0 && measured.pitch_confidence > 0.05 {
            let normalized = ((measured.pitch_hz / 55.0).log2() / 5.5).clamp(0.0, 1.0);
            normalized * (0.35 + 0.65 * measured.pitch_confidence.clamp(0.0, 1.0))
        } else {
            0.0
        };
        let centroid = if measured.spectral_centroid_hz > 20.0 {
            ((measured.spectral_centroid_hz / 180.0).log2() / 6.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let onset = measured.onset.clamp(0.0, 1.0);
        let pitch_jump = (pitch - self.last_pitch).abs();
        let centroid_jump = (centroid - self.last_centroid).abs();
        self.last_pitch = pitch;
        self.last_centroid = centroid;

        self.metrics[0].update(loudness, (onset * 0.55).clamp(0.0, 1.0), 4.8, 10.0, dt);
        self.metrics[1].update(
            pitch,
            (pitch_jump * 1.45 + onset * 0.25).clamp(0.0, 1.0),
            6.2,
            12.0,
            dt,
        );
        self.metrics[2].update(
            centroid,
            (centroid_jump * 1.35 + measured.spectral_flux * 0.35).clamp(0.0, 1.0),
            5.8,
            11.0,
            dt,
        );
        self.metrics[3].update(onset, onset, 11.5, 16.0, dt);
    }

    fn snapshot(&self) -> AudioMetricSnapshot {
        AudioMetricSnapshot {
            levels: self.metrics.map(|metric| metric.level),
            pulses: self.metrics.map(|metric| metric.pulse),
        }
    }

    fn is_settled(&self) -> bool {
        self.metrics
            .iter()
            .copied()
            .all(BallisticMetric::is_settled)
    }
}

/// Shared stage clock, viewport geometry, audio envelopes, and present-gating
/// state bridged from `wavora-app` to the Optics GFX renderer.
#[derive(Debug, Clone)]
pub struct VisualState {
    pub width: f32,
    pub height: f32,
    /// Monotonic `f64` stage clock (never wrapped) shared with GPU shaders.
    pub elapsed: f64,
    /// Clamped frame delta (`0.0..=0.1` s) applied on the most recent
    /// [`VisualState::update`].
    pub last_dt: f32,
    pub position_ratio: f32,
    pub playing: bool,
    pub features: AudioFeatures,
    pub(crate) viewport: Option<StageViewport>,
    metric_motion: AudioMetricMotion,
    content_changed: bool,
    drift_since_change: f32,
}

impl Default for VisualState {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
            elapsed: 0.0,
            last_dt: 1.0 / 60.0,
            position_ratio: 0.0,
            playing: false,
            features: AudioFeatures::default(),
            viewport: None,
            metric_motion: AudioMetricMotion::default(),
            content_changed: true,
            drift_since_change: REFRESH_MIN_INTERVAL,
        }
    }
}

impl VisualState {
    /// Advances animation clock, audio envelopes, and present-relevance state.
    pub fn update(
        &mut self,
        dt: f32,
        width: f32,
        height: f32,
        playing: bool,
        position_ratio: f32,
        measured: AudioFeatures,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let previous_width = self.width;
        let previous_height = self.height;
        let previous_playing = self.playing;
        let previous_features = self.features;
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.last_dt = dt;
        self.elapsed += f64::from(dt);
        self.position_ratio = position_ratio.clamp(0.0, 1.0);
        self.playing = playing;

        let measured = if playing {
            measured
        } else {
            AudioFeatures::default()
        };
        let perceptual_dt = dt.min(MAX_ENVELOPE_DT);
        self.metric_motion.update(&measured, perceptual_dt);
        smooth_features(&mut self.features, &measured, perceptual_dt);

        let mut changed = false;
        #[allow(clippy::float_cmp)]
        let geometry_moved = previous_width != self.width || previous_height != self.height;
        changed |= geometry_moved || previous_playing != self.playing;

        let envelope_moved = |before: f32, after: f32| (after - before).abs() > FEATURE_EPSILON;
        changed |= envelope_moved(previous_features.energy, self.features.energy)
            || envelope_moved(previous_features.rms, self.features.rms)
            || envelope_moved(previous_features.peak, self.features.peak);
        for (band_before, band_after) in previous_features
            .spectrum
            .iter()
            .zip(self.features.spectrum.iter())
        {
            changed |= envelope_moved(*band_before, *band_after);
        }

        self.drift_since_change += dt;
        if self.drift_since_change >= REFRESH_MIN_INTERVAL {
            changed = true;
        }
        if changed {
            self.drift_since_change = 0.0;
        }

        self.content_changed = changed;
    }

    /// Returns the current UI meter animation without exposing mutable motion
    /// state to the chrome layer.
    #[must_use]
    pub fn audio_metric_snapshot(&self) -> AudioMetricSnapshot {
        self.metric_motion.snapshot()
    }

    pub fn set_stage_viewport(&mut self, viewport: Option<(f32, f32, f32, f32)>) {
        let next = viewport.map(|(x, y, width, height)| StageViewport {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        });
        if next != self.viewport {
            self.viewport = next;
            self.content_changed = true;
            self.drift_since_change = 0.0;
        }
    }

    /// Whether a stage viewport is currently attached (the Visual Stage is
    /// on screen).
    #[must_use]
    pub fn has_stage_viewport(&self) -> bool {
        self.viewport.is_some()
    }

    /// Whether host-owned motion still needs an active-rate follow-up frame.
    #[must_use]
    pub fn needs_animation_frame(&self) -> bool {
        self.playing || !features_are_settled(&self.features) || !self.metric_motion.is_settled()
    }

    /// Whether the stage *content* just changed on this tick.
    #[must_use]
    pub fn content_changed(&self) -> bool {
        self.content_changed
    }
}

pub type SharedVisualState = Arc<RwLock<VisualState>>;

#[must_use]
pub fn shared_state() -> SharedVisualState {
    Arc::new(RwLock::new(VisualState::default()))
}

/// Device-backed GPU VFX stage renderer cached by the application's paint loop.
pub struct VisualRenderer {
    vfx: vfx::VfxManager,
    cached_stage: Option<optics_gfx::DisplayList>,
    stage_revision: u64,
    cached_scene: Option<optics_gfx::DisplayList>,
    scene_revision: u64,
    last_stage_size: Option<(u32, u32)>,
    stage_radii: [f32; 4],
    last_artwork_revision: Option<u64>,
    last_vfx_revision: u64,
    stage_content: Option<(Option<u64>, bool)>,
    has_painted: bool,
    last_geometry: Option<(f32, f32)>,
}

impl Default for VisualRenderer {
    fn default() -> Self {
        Self::new(vfx::VfxPaths::discover())
    }
}

impl VisualRenderer {
    /// Construct a renderer with explicit pack, cache and state directories
    /// using the no-op fallback GPU backend.
    #[must_use]
    pub fn new(paths: vfx::VfxPaths) -> Self {
        Self::with_backend(paths, Box::new(vfx::UnsupportedVfxBackend))
    }

    /// Construct a renderer with explicit directories and an injected platform
    /// [`vfx::VfxGpuBackend`].
    #[must_use]
    pub fn with_backend(paths: vfx::VfxPaths, backend: Box<dyn vfx::VfxGpuBackend>) -> Self {
        Self {
            vfx: vfx::VfxManager::with_backend(paths, backend),
            cached_stage: None,
            stage_revision: 0,
            cached_scene: None,
            scene_revision: 0,
            last_stage_size: None,
            stage_radii: [0.0; 4],
            last_artwork_revision: None,
            last_vfx_revision: 0,
            stage_content: None,
            has_painted: false,
            last_geometry: None,
        }
    }

    /// Clip the image itself. A rounded Optics viewport uses a separate
    /// layer which can disappear when its bounds extend below the window.
    pub fn set_stage_radii(&mut self, radii: [f32; 4]) {
        if self.stage_radii.map(f32::to_bits) != radii.map(f32::to_bits) {
            self.stage_radii = radii;
            self.cached_stage = None;
            self.cached_scene = None;
        }
    }

    /// A document can be replaced without changing the track or playhead.
    pub fn sync_stage_content(&mut self, generation: Option<u64>, playing: bool) {
        let next = Some((generation, playing));
        if self.stage_content != next {
            self.stage_content = next;
            self.cached_stage = None;
            self.cached_scene = None;
        }
        self.vfx.poll_reload();
    }

    /// Revision of the final, presentable image, including async text uploads.
    #[must_use]
    pub const fn stage_revision(&self) -> u64 {
        self.stage_revision
    }

    fn can_reuse(&self, size: (f32, f32), artwork: Option<u64>) -> bool {
        self.cached_stage.is_some()
            && self.last_vfx_revision == self.vfx.state_revision()
            && self.vfx.load_failure().is_none()
            && !self.vfx.has_pending_lyric_raster()
            && !self.vfx.needs_interaction_redraw()
            && self.last_stage_size == Some((size.0.to_bits(), size.1.to_bits()))
            && self.last_artwork_revision == artwork
    }

    /// Only a completed, post-processed scene may replace native UI capture.
    #[must_use]
    pub fn can_reuse_overlay(&self, size: (f32, f32), artwork: Option<u64>) -> bool {
        self.cached_scene.is_some() && self.can_reuse(size, artwork)
    }

    #[must_use]
    pub fn cached_stage(&self) -> Option<(&optics_gfx::DisplayList, u64)> {
        self.cached_stage
            .as_ref()
            .map(|list| (list, self.stage_revision))
    }

    /// Immutable access to the GPU VFX pack manager (ADR-0010).
    #[must_use]
    pub fn vfx(&self) -> &vfx::VfxManager {
        &self.vfx
    }

    /// Mutable access to the GPU VFX pack manager (ADR-0010).
    pub fn vfx_mut(&mut self) -> &mut vfx::VfxManager {
        &mut self.vfx
    }

    /// Drops every device-backed resource (GPU pipelines, cached display lists).
    pub fn release(&mut self) {
        self.vfx.release();
        self.cached_stage = None;
        self.cached_scene = None;
        self.last_stage_size = None;
        self.last_artwork_revision = None;
        self.last_vfx_revision = 0;
        self.has_painted = false;
        self.last_geometry = None;
    }

    /// Whether the visuals would draw anything different from the frame
    /// already on screen.
    #[must_use]
    pub fn needs_frame(&mut self, state: &SharedVisualState) -> bool {
        let Ok(snapshot) = state.read() else {
            return false;
        };
        let animating = snapshot.needs_animation_frame();
        let geometry = self.last_geometry != Some((snapshot.width, snapshot.height));
        let never_painted = !self.has_painted;
        animating || geometry || never_painted
    }

    /// Marks the next painted frame.
    pub fn note_painted(&mut self) {
        self.has_painted = true;
    }

    /// Clears any cached stage display list when leaving the Visual Stage.
    pub fn clear_stage(&mut self) {
        if self.last_stage_size.is_some() {
            self.vfx.release_targets();
        }
        self.cached_stage = None;
        self.cached_scene = None;
        self.last_stage_size = None;
        self.last_vfx_revision = 0;
    }

    /// Records the full Visual Stage via the GPU VFX pipeline (built-in
    /// `Chroma Wave` or an external pack) with live [`AudioFeatures`] and
    /// semantic TTML lyric frames.
    ///
    /// Returns `None` when the GPU device is unavailable or shader compilation /
    /// dispatch fails so the UI can present an explicit status state.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_record_stage_with_vfx(
        &mut self,
        device: Option<&Device>,
        state: &SharedVisualState,
        artwork: Option<(*mut c_void, u64)>,
        force_redraw: bool,
        features: &AudioFeatures,
        track_pos_sec: f32,
        is_playing: bool,
        lyrics: Option<&vfx::VfxLyricFrame>,
    ) -> Option<(&optics_gfx::DisplayList, u64)> {
        let device = device?;
        let Ok(snapshot) = state.read() else {
            return None;
        };
        let viewport = snapshot.viewport.filter(|v| v.is_visible())?;
        let elapsed = snapshot.elapsed;
        let dt = if snapshot.last_dt > 0.0 {
            snapshot.last_dt.clamp(0.0001, 0.1)
        } else {
            1.0 / 60.0
        };
        let vw = viewport.width;
        let vh = viewport.height;
        drop(snapshot);

        let size_key = (vw.to_bits(), vh.to_bits());
        let art_revision = artwork.map(|(_, revision)| revision);
        self.vfx.poll_reload();
        if !force_redraw && self.cached_scene.is_none() && self.can_reuse((vw, vh), art_revision) {
            return self.cached_stage();
        }
        self.cached_scene = None;

        let accent_srgb = self.vfx.active_accent().unwrap_or(DEFAULT_STAGE_ACCENT);
        let secondary_srgb = self
            .vfx
            .active_secondary()
            .unwrap_or(DEFAULT_STAGE_SECONDARY);

        if let Some(raw_img) = self.vfx.render_active_pack(
            device,
            (vw, vh),
            elapsed,
            dt,
            track_pos_sec,
            is_playing,
            features,
            accent_srgb,
            secondary_srgb,
            artwork.map(|(ptr, _)| ptr),
            lyrics,
        ) && let Ok(encoder) = optics_gfx::Encoder::new()
        {
            crate::target::draw_raw_image(&encoder, raw_img, vw, vh, self.stage_radii);
            if let Ok(list) = encoder.finish() {
                self.cached_stage = Some(list);
                self.stage_revision = self.stage_revision.wrapping_add(1).max(1);
                self.last_stage_size = Some(size_key);
                self.last_artwork_revision = art_revision;
                self.last_vfx_revision = self.vfx.state_revision();
                self.has_painted = true;
                self.last_geometry = Some((vw, vh));
                return self.cached_stage.as_ref().map(|l| (l, self.stage_revision));
            }
        }

        self.cached_stage = None;
        self.cached_scene = None;
        self.last_vfx_revision = self.vfx.state_revision();
        None
    }

    /// Renders only the scene passes (Pass 1 `Backdrop`/`Stage` + optional
    /// Pass 2 `Lyrics`) into a `DisplayList`, leaving Pass 3 (`Overlay`) to run
    /// after the host UI composites native lyrics & cover art into an offscreen
    /// capture image via [`Self::apply_stage_overlay_to_capture`].
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_record_stage_scene_with_vfx(
        &mut self,
        device: Option<&Device>,
        state: &SharedVisualState,
        artwork: Option<(*mut c_void, u64)>,
        features: &AudioFeatures,
        track_pos_sec: f32,
        is_playing: bool,
        lyrics: Option<&vfx::VfxLyricFrame>,
    ) -> Option<(&optics_gfx::DisplayList, u64)> {
        let device = device?;
        let Ok(snapshot) = state.read() else {
            return None;
        };
        let viewport = snapshot.viewport.filter(|v| v.is_visible())?;
        let elapsed = snapshot.elapsed;
        let dt = if snapshot.last_dt > 0.0 {
            snapshot.last_dt.clamp(0.0001, 0.1)
        } else {
            1.0 / 60.0
        };
        let vw = viewport.width;
        let vh = viewport.height;
        drop(snapshot);

        let accent_srgb = self.vfx.active_accent().unwrap_or(DEFAULT_STAGE_ACCENT);
        let secondary_srgb = self
            .vfx
            .active_secondary()
            .unwrap_or(DEFAULT_STAGE_SECONDARY);

        // Invalidate the old composite even if capture or the post pass fails.
        self.cached_stage = None;
        if let Some(raw_img) = self.vfx.render_scene_pack(
            device,
            (vw, vh),
            elapsed,
            dt,
            track_pos_sec,
            is_playing,
            features,
            accent_srgb,
            secondary_srgb,
            artwork.map(|(ptr, _)| ptr),
            lyrics,
        ) && let Ok(encoder) = optics_gfx::Encoder::new()
        {
            crate::target::draw_raw_image(&encoder, raw_img, vw, vh, self.stage_radii);
            if let Ok(list) = encoder.finish() {
                self.cached_scene = Some(list);
                self.scene_revision = self.scene_revision.wrapping_add(1).max(1);
                self.last_stage_size = Some((vw.to_bits(), vh.to_bits()));
                self.last_artwork_revision = artwork.map(|(_, revision)| revision);
                self.has_painted = true;
                self.last_geometry = Some((vw, vh));
                return self.cached_scene.as_ref().map(|l| (l, self.scene_revision));
            }
        }

        self.cached_scene = None;
        None
    }

    /// Borrows the most recently recorded Pass 1+2 scene `DisplayList` without
    /// re-dispatching GPU compute work.
    #[must_use]
    pub fn cached_stage_scene(&self) -> Option<(&optics_gfx::DisplayList, u64)> {
        self.cached_scene
            .as_ref()
            .map(|list| (list, self.scene_revision))
    }

    /// Runs Pass 3 (`Overlay`) over an offscreen full-scene capture image
    /// (`optics_gfx_image*`) at physical display resolution and records the
    /// resulting post-processed frame into a logical-size `DisplayList`.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_stage_overlay_to_capture(
        &mut self,
        device: Option<&Device>,
        logical_size: (f32, f32),
        phys_size: (u32, u32),
        display_scale: f32,
        capture_image: *mut c_void,
        artwork: Option<(*mut c_void, u64)>,
    ) -> Option<(&optics_gfx::DisplayList, u64)> {
        let device = device?;
        if capture_image.is_null() {
            return None;
        }
        let raw_img = self.vfx.render_overlay_over_image(
            device,
            phys_size,
            display_scale,
            capture_image.cast::<optics_gfx::sys::optics_gfx_image>(),
            artwork.map(|(ptr, _)| ptr),
        )?;
        let encoder = optics_gfx::Encoder::new().ok()?;
        crate::target::draw_raw_image(
            &encoder,
            raw_img,
            logical_size.0,
            logical_size.1,
            self.stage_radii,
        );
        let list = encoder.finish().ok()?;
        self.cached_stage = Some(list);
        self.last_vfx_revision = self.vfx.state_revision();
        self.stage_revision = self.stage_revision.wrapping_add(1).max(1);
        self.cached_stage.as_ref().map(|l| (l, self.stage_revision))
    }
}

fn smooth_features(visible: &mut AudioFeatures, target: &AudioFeatures, dt: f32) {
    visible.energy = envelope(visible.energy, target.energy, 14.0, 4.0, dt);
    visible.rms = envelope(visible.rms, target.rms, 14.0, 4.0, dt);
    visible.peak = envelope(visible.peak, target.peak, 18.0, 5.0, dt);
    visible.loudness_db = envelope(visible.loudness_db, target.loudness_db, 10.0, 3.0, dt);
    visible.bass = envelope(visible.bass, target.bass, 16.0, 4.0, dt);
    visible.mid = envelope(visible.mid, target.mid, 12.0, 3.5, dt);
    visible.treble = envelope(visible.treble, target.treble, 18.0, 5.0, dt);
    visible.spectral_centroid_hz = envelope(
        visible.spectral_centroid_hz,
        target.spectral_centroid_hz,
        8.0,
        3.0,
        dt,
    );
    visible.dominant_frequency_hz = envelope(
        visible.dominant_frequency_hz,
        target.dominant_frequency_hz,
        10.0,
        4.0,
        dt,
    );
    visible.pitch_hz = envelope(visible.pitch_hz, target.pitch_hz, 9.0, 3.0, dt);
    visible.pitch_confidence = envelope(
        visible.pitch_confidence,
        target.pitch_confidence,
        12.0,
        4.0,
        dt,
    );
    visible.spectral_flux = envelope(visible.spectral_flux, target.spectral_flux, 20.0, 6.0, dt);
    visible.onset = envelope(visible.onset, target.onset, 32.0, 7.0, dt);
    for (visible, target) in visible.spectrum.iter_mut().zip(target.spectrum) {
        *visible = envelope(*visible, target, 18.0, 4.5, dt);
    }
}

fn envelope(current: f32, target: f32, attack: f32, release: f32, dt: f32) -> f32 {
    let speed = if target > current { attack } else { release };
    let blend = 1.0 - (-speed * dt).exp();
    current + (target - current) * blend
}

fn features_are_settled(features: &AudioFeatures) -> bool {
    const LEVEL_EPSILON: f32 = 0.000_5;
    const FREQUENCY_EPSILON_HZ: f32 = 0.5;
    const LOUDNESS_EPSILON_DB: f32 = 0.05;

    (features.loudness_db + 120.0).abs() < LOUDNESS_EPSILON_DB
        && [
            features.energy,
            features.rms,
            features.peak,
            features.bass,
            features.mid,
            features.treble,
            features.pitch_confidence,
            features.spectral_flux,
            features.onset,
        ]
        .into_iter()
        .all(|value| value.abs() < LEVEL_EPSILON)
        && [
            features.spectral_centroid_hz,
            features.dominant_frequency_hz,
            features.pitch_hz,
        ]
        .into_iter()
        .all(|value| value.abs() < FREQUENCY_EPSILON_HZ)
        && features
            .spectrum
            .iter()
            .all(|value| value.abs() < LEVEL_EPSILON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_state_settles_to_idle_and_stops_requesting_frames() {
        let mut state = VisualState::default();
        let active = AudioFeatures {
            energy: 0.9,
            rms: 0.7,
            peak: 0.95,
            loudness_db: -8.0,
            bass: 0.85,
            onset: 0.9,
            pitch_hz: 440.0,
            pitch_confidence: 0.9,
            spectral_centroid_hz: 1_500.0,
            ..AudioFeatures::default()
        };
        state.update(1.0 / 60.0, 1280.0, 800.0, true, 0.25, active);
        assert!(state.needs_animation_frame());

        for _ in 0..300 {
            state.update(
                1.0 / 30.0,
                1280.0,
                800.0,
                false,
                0.25,
                AudioFeatures::default(),
            );
        }
        assert!(!state.needs_animation_frame());
    }

    #[test]
    fn quiet_playing_stretch_skips_presents_until_refresh_interval() {
        let mut state = VisualState::default();
        state.update(
            1.0 / 60.0,
            1280.0,
            800.0,
            true,
            0.0,
            AudioFeatures::default(),
        );
        assert!(state.content_changed());

        state.update(
            1.0 / 60.0,
            1280.0,
            800.0,
            true,
            0.0,
            AudioFeatures::default(),
        );
        assert!(!state.content_changed());

        let mut refreshed = false;
        for _ in 0..40 {
            state.update(
                1.0 / 60.0,
                1280.0,
                800.0,
                true,
                0.0,
                AudioFeatures::default(),
            );
            if state.content_changed() {
                refreshed = true;
                break;
            }
        }
        assert!(refreshed, "bounded drift refresh must fire within 0.5s");
    }

    #[test]
    fn viewport_toggle_flags_content_changed() {
        let mut state = VisualState::default();
        state.update(
            1.0 / 60.0,
            1280.0,
            800.0,
            false,
            0.0,
            AudioFeatures::default(),
        );
        state.update(
            1.0 / 60.0,
            1280.0,
            800.0,
            false,
            0.0,
            AudioFeatures::default(),
        );
        assert!(!state.content_changed());

        state.set_stage_viewport(Some((0.0, 0.0, 1280.0, 800.0)));
        assert!(state.has_stage_viewport());
        assert!(state.content_changed());
    }

    #[test]
    fn builtin_chroma_wave_params_round_trip_through_vfx_manager() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut mgr = vfx::VfxManager::new(vfx::VfxPaths::isolated(dir.path()));
        assert_eq!(mgr.params()[0], vfx::BUILTIN_DEFAULT_PARAMS[0]);
        assert_eq!(mgr.params()[1], vfx::BUILTIN_DEFAULT_PARAMS[1]);

        mgr.set_param(0, 0.25);
        mgr.set_param(1, 1.55);
        assert!((mgr.params()[0] - 0.25).abs() < f32::EPSILON);
        assert!((mgr.params()[1] - 1.55).abs() < f32::EPSILON);

        let exported = mgr.export_config();
        let mut mgr2 = vfx::VfxManager::new(vfx::VfxPaths::isolated(dir.path()));
        mgr2.apply_config(&exported);
        assert!((mgr2.params()[0] - 0.25).abs() < f32::EPSILON);
        assert!((mgr2.params()[1] - 1.55).abs() < f32::EPSILON);
    }
}
