//! Audio-reactive visual engines rendered with Optics GFX.
//!
//! Subject effects share a feature contract and transition model, but each has
//! its own visual model. Adding an effect does not require touching playback,
//! application state, or the UI toolkit.

mod fallback_2d;
mod material;
mod scene;
#[allow(unsafe_code)]
mod target;
pub mod vfx;

#[cfg(test)]
use crate::fallback_2d::{
    draw_app_backdrop, draw_backdrop, draw_drifting_stars, draw_stage, hsl_to_rgb,
    light_audio_drive, light_source_radius, paint_scene,
};
use crate::fallback_2d::{draw_stage_with_material, paint_scene_with_materials};
use crate::material::MaterialTextureCache;
pub use crate::material::set_material_wakeup_callback;
#[cfg(test)]
use crate::material::{
    MaterialAnchor, MaterialTextureKey, generate_material_texture, material_texture_dimensions,
};
pub use crate::scene::{
    AmbientLayer, DEFAULT_VISUAL_THEME, LightAudioResponse, LightFalloff, LightMaterial,
    LightMaterialKind, LightPalette, LightSource, LightSourceShape, MAX_LIGHT_SOURCES,
    SUBJECT_EFFECTS, SubjectLayer, VisualPreset, VisualStage, VisualTheme, VisualTuning,
    visual_themes,
};
#[cfg(test)]
use crate::target::PaintTarget;
use optics_gfx::Device;
use std::ffi::c_void;
use std::sync::{Arc, RwLock};
use wavora_audio_analysis::AudioFeatures;
#[cfg(test)]
use wavora_audio_analysis::SPECTRUM_BANDS;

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
            // A ballistic release starts gently, then accelerates until it
            // meets the live signal. A new upward sample immediately catches
            // the bar and resets the fall, like a peak meter with gravity.
            let fall_distance = self.fall_velocity.mul_add(dt, 0.5 * gravity * dt * dt);
            self.fall_velocity += gravity * dt;
            self.level = (self.level - fall_distance).max(target);
            if self.level <= target + f32::EPSILON {
                self.fall_velocity = 0.0;
            }
        }
        self.pulse = (self.pulse * (-pulse_decay * dt).exp())
            .max(impulse)
            .max(rise * 2.4)
            .clamp(0.0, 1.0);
    }

    fn is_settled(self) -> bool {
        self.level < 0.000_5 && self.pulse < 0.002 && self.fall_velocity < 0.002
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct AudioMetricMotion {
    metrics: [BallisticMetric; 4],
}

impl AudioMetricMotion {
    fn update(&mut self, features: &AudioFeatures, dt: f32) {
        let targets = normalized_audio_metrics(features);
        let onset = features.onset.clamp(0.0, 1.0);
        let impulses = [onset * 0.34, onset * 0.10, onset * 0.16, onset];
        // Transients should clear quickly; frequency-bearing values stay
        // readable long enough for the eye to track them.
        let gravity = [3.0, 1.7, 2.1, 6.2];
        let pulse_decay = [6.8, 5.2, 5.8, 9.5];
        for (index, metric) in self.metrics.iter_mut().enumerate() {
            metric.update(
                targets[index],
                impulses[index],
                gravity[index],
                pulse_decay[index],
                dt,
            );
        }
    }

    fn snapshot(self) -> AudioMetricSnapshot {
        AudioMetricSnapshot {
            levels: self.metrics.map(|metric| metric.level),
            pulses: self.metrics.map(|metric| metric.pulse),
        }
    }

    fn is_settled(self) -> bool {
        self.metrics.into_iter().all(BallisticMetric::is_settled)
    }
}

fn normalized_audio_metrics(features: &AudioFeatures) -> [f32; 4] {
    let loudness = if features.loudness_db.is_finite() {
        ((features.loudness_db.clamp(-60.0, 0.0) + 60.0) / 60.0).powf(0.82)
    } else {
        0.0
    };
    let pitch = if features.pitch_confidence > 0.2 {
        normalize_log_frequency(features.pitch_hz, 65.406_39, 2_093.0)
    } else {
        0.0
    };
    let centroid = normalize_log_frequency(features.spectral_centroid_hz, 45.0, 16_000.0);
    let onset = features.onset.clamp(0.0, 1.0).sqrt();
    [loudness, pitch, centroid, onset]
}

fn normalize_log_frequency(value: f32, minimum: f32, maximum: f32) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    ((value.clamp(minimum, maximum) / minimum).ln() / (maximum / minimum).ln()).clamp(0.0, 1.0)
}

/// Render-thread snapshot. Audio fields are smoothed here rather than in the
/// decoder so every visual backend observes the same attack/release behavior.
#[derive(Debug, Clone)]
pub struct VisualState {
    pub width: f32,
    pub height: f32,
    /// Monotonically increasing, continuous animation clock in seconds.
    ///
    /// Stored as `f64` and never wrapped: GPU shaders (Aurora, Nebula, fBm
    /// advection, particle drift, etc.) and non-integer trigonometric consumers
    /// require a strictly continuous time axis with no periodic jumps. `f64`
    /// retains sub-nanosecond precision even after decades at 60 fps, so each
    /// consumer can either pass `elapsed as f32` to GPU `iTime.x` or reduce
    /// `(elapsed * rate + phase).rem_euclid(TAU)` in `f64` after scaling.
    pub elapsed: f64,
    /// Clamped frame delta (`0.0..=0.1` s) applied on the most recent
    /// [`VisualState::update`]. Shared with the GPU VFX pipeline so `iTime.x`
    /// (`elapsed`), `iTime.y` (`dt`), and audio smoothing envelopes all derive
    /// from the single authoritative stage clock.
    pub last_dt: f32,
    pub position_ratio: f32,
    pub playing: bool,
    pub features: AudioFeatures,
    pub subject_enabled: bool,
    pub preset: usize,
    pub tuning: VisualTuning,
    pub(crate) ambient: Arc<AmbientLayer>,
    pub(crate) artwork: Option<usize>,
    pub(crate) viewport: Option<StageViewport>,
    pub(crate) transition: f32,
    metric_motion: AudioMetricMotion,
    /// Set by [`VisualState::update`] when this tick changed pixels enough
    /// to matter: measured features above the per-field noise floor, a
    /// preset crossfade step, a resize/playing flip, or the bounded-drift
    /// refresh. Consumers read it via [`VisualState::content_changed`] and
    /// must treat it as one-shot: every `update` overwrites it.
    content_changed: bool,
    /// Seconds of stage clock advanced since the last present-relevant
    /// change; forces a refresh at [`REFRESH_MIN_INTERVAL`] so skipped
    /// presents cannot accumulate unbounded ambient-motion error.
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
            subject_enabled: true,
            preset: 0,
            tuning: VisualTuning::default(),
            ambient: Arc::new(AmbientLayer::default()),
            artwork: None,
            viewport: None,
            transition: 0.0,
            metric_motion: AudioMetricMotion::default(),
            content_changed: true,
            drift_since_change: REFRESH_MIN_INTERVAL, // first frame presents
        }
    }
}

impl VisualState {
    /// Advances animation, transitions, and feature envelopes.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        dt: f32,
        width: f32,
        height: f32,
        playing: bool,
        position_ratio: f32,
        measured: AudioFeatures,
        stage: &VisualStage,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let previous_transition = self.transition;
        let previous_width = self.width;
        let previous_height = self.height;
        let previous_subject_enabled = self.subject_enabled;
        let previous_playing = self.playing;
        let previous_features = self.features;
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.subject_enabled = stage.subject.enabled;
        self.tuning = stage.subject.tuning.normalized();
        if self.ambient.as_ref() != &stage.ambient {
            self.ambient = Arc::new(stage.ambient.clone().normalized());
        }
        // Advance the continuous f64 motion clock monotonically without
        // wrapping: wrapping at TAU causes visible discontinuities for every
        // non-integer frequency multiplier and linear advection/noise shader.
        self.last_dt = dt;
        self.elapsed += f64::from(dt) * f64::from(self.tuning.motion);
        self.position_ratio = position_ratio.clamp(0.0, 1.0);
        self.playing = playing;
        let preset = stage.subject.effect % SUBJECT_EFFECTS.len();
        if preset != self.preset {
            self.preset = preset;
            self.transition = 1.0;
        }
        self.transition = (self.transition - dt * 1.45).max(0.0);

        let measured = if playing {
            measured
        } else {
            AudioFeatures::default()
        };
        // Perceptual smoothing and meter ballistics run at the nominal stage
        // cadence even when this tick arrived late (see MAX_ENVELOPE_DT).
        let perceptual_dt = dt.min(MAX_ENVELOPE_DT);
        self.metric_motion.update(&measured, perceptual_dt);
        let mut target = measured;
        apply_intensity(&mut target, self.tuning.intensity);
        smooth_features(&mut self.features, &target, perceptual_dt);

        // ---- Present-relevance tracking -----------------------------------
        // One-shot flag: did *this* tick change pixels enough to warrant a
        // present? Read once per stage tick by the host; the next `update`
        // overwrites it.
        let mut changed = false;

        // Exact-change signals. A resize, preset crossfade step, or
        // playing/paused flip must always present even if the audio
        // envelopes sit below every threshold. Width/height compare exactly
        // on purpose: both mirror window dimensions which only move in
        // device-pixel steps (update writes `max(1.0)` of the incoming raw),
        // so bitwise inequality is the correct predicate, not a tolerance.
        #[allow(clippy::float_cmp)]
        let geometry_moved = previous_width != self.width || previous_height != self.height;
        changed |= geometry_moved
            || previous_subject_enabled != self.subject_enabled
            || previous_playing != self.playing
            || previous_transition > 0.0
            || self.transition > 0.0;

        // Feature envelopes above the visual noise floor (one 8-bit LSB).
        // While the stage is quiet (breakdowns, silence gaps) these stay
        // false — that is what lets a cadence-capped host skip presenting
        // otherwise-static frames.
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

        // Bounded-skip safety net: ambient motion keeps advancing `elapsed`
        // even when no audio signal fires, so skipping hosts would
        // otherwise accumulate unbounded pixel error across long quiet
        // stretches (slow exponential tails included). Force a refresh at
        // least twice per second, capping the worst-case deviation at half
        // a second of ambient motion — imperceptible for a backdrop wash,
        // and every such refresh re-syncs the presented truth exactly.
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
            // A viewport change re-routes the scene between the shell and
            // the stage rect (entering, leaving, or moving the Visual
            // Stage), so the presented frame is immediately stale. Flag it
            // so the host repaints instead of keeping the old pixels.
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
    ///
    /// While playing, frames continue indefinitely so the stage clock advances
    /// and envelopes track the audio. Whether any *given* frame changes pixels
    /// is decided separately by the host cadence cap (`App::tick`); see the
    /// project ADR on present throttling. After playback stops, frames
    /// continue only until the visible envelopes have settled, allowing Iris
    /// to return to its low-power idle cadence. Ambient drift is deliberately
    /// excluded: while paused the scene freezes instead of animating unseen
    /// light sources at full rate forever.
    #[must_use]
    pub fn needs_animation_frame(&self) -> bool {
        self.playing
            || self.transition > 0.0
            || !features_are_settled(&self.features)
            || !self.metric_motion.is_settled()
    }

    /// Whether the stage *content* just changed on this tick.
    ///
    /// Set by [`VisualState::update`] whenever the call advanced scene state
    /// far enough to alter pixels — measured features above the visual
    /// noise floor, a preset transition step, or subject geometry driven by
    /// feature levels. Quiet stretches while playing (breakdowns, silence)
    /// leave this false: the backdrop compositing is unchanged even though
    /// the clock advances, so hosts may skip presenting those frames under
    /// [`crate`]-level cadence caps.
    #[must_use]
    pub fn content_changed(&self) -> bool {
        self.content_changed
    }
}

pub type SharedVisualState = Arc<RwLock<VisualState>>;

#[must_use]
pub fn shared_state(stage: &VisualStage) -> SharedVisualState {
    Arc::new(RwLock::new(VisualState {
        subject_enabled: stage.subject.enabled,
        preset: stage.subject.effect % SUBJECT_EFFECTS.len(),
        tuning: stage.subject.tuning.normalized(),
        ambient: Arc::new(stage.ambient.clone().normalized()),
        ..VisualState::default()
    }))
}

/// Device-backed renderer state cached by the application's paint closure.
///
/// Iris clears each frame before the paint callback, so the scene is redrawn
/// every frame; what *is* cached is everything expensive that does not
/// change per frame: material field textures (generated on a worker thread)
/// and their device-backed uploads.
#[derive(Default)]
pub struct VisualRenderer {
    stage_material: MaterialTextureCache,
    vfx: vfx::VfxManager,
    cached_stage: Option<optics_gfx::DisplayList>,
    stage_revision: u64,
    cached_scene: Option<optics_gfx::DisplayList>,
    scene_revision: u64,
    last_stage_size: Option<(u32, u32)>,
    last_artwork_revision: Option<u64>,
    last_material_revision: u64,
    last_vfx_revision: u64,
    has_painted: bool,
    last_geometry: Option<(f32, f32)>,
}

impl VisualRenderer {
    /// Immutable access to the external GPU VFX pack manager (ADR-0010).
    #[must_use]
    pub fn vfx(&self) -> &vfx::VfxManager {
        &self.vfx
    }

    /// Mutable access to the external GPU VFX pack manager (ADR-0010).
    pub fn vfx_mut(&mut self) -> &mut vfx::VfxManager {
        &mut self.vfx
    }

    /// Drops every device-backed resource (material textures, cached display
    /// lists) and cancels in-flight generation jobs.
    ///
    /// Optics calls the host's stop callback before it destroys the device,
    /// which is the one deterministic point where device-derived resources
    /// can be released in a defined order (see optics ADR-0045).
    pub fn release(&mut self) {
        self.vfx.release();
        self.cached_stage = None;
        self.cached_scene = None;
        self.last_stage_size = None;
        self.last_artwork_revision = None;
        self.last_material_revision = 0;
        self.last_vfx_revision = 0;
        self.stage_material.clear();
        self.has_painted = false;
        self.last_geometry = None;
    }

    /// Whether the visuals would draw anything different from the frame
    /// already on screen.
    ///
    /// Iris clears each frame before the paint callback, so a host paint
    /// callback can never skip painting entirely; this probe exists for
    /// frame *scheduling* decisions (see [`Self::paint`]) and for tests.
    ///
    /// A frame is worth scheduling exactly when motion is in flight:
    /// playback is running, a preset transition or feature envelope is
    /// settling, the geometry changed, or material regeneration is pending.
    #[must_use]
    pub fn needs_frame(&mut self, state: &SharedVisualState) -> bool {
        let Ok(snapshot) = state.read() else {
            return false;
        };
        let animating = snapshot.needs_animation_frame();
        let geometry = self.last_geometry != Some((snapshot.width, snapshot.height));
        let never_painted = !self.has_painted;
        // A material field regenerating on the worker thread needs frames
        // until its pixels are uploaded, even when the scene itself is
        // static (e.g. tweaking a paused stage's palette).
        let material_pending = self.stage_material.generating.is_some()
            || self.stage_material.pending_upload.is_some();
        animating || geometry || never_painted || material_pending
    }

    /// Marks the next painted frame. Call after `paint` so consecutive
    /// `needs_frame` probes reflect reality.
    pub fn note_painted(&mut self) {
        self.has_painted = true;
    }
    /// Prepares GPU material textures on the UI build thread.
    pub fn prepare(&mut self, device: &Device, state: &SharedVisualState) {
        let Ok(snapshot) = state.read() else {
            return;
        };
        let preset = SUBJECT_EFFECTS[snapshot.preset % SUBJECT_EFFECTS.len()];
        if let Some(viewport) = snapshot.viewport.filter(|viewport| viewport.is_visible()) {
            self.stage_material.prepare(
                device.as_raw().cast(),
                &snapshot.ambient,
                preset,
                viewport.width,
                viewport.height,
            );
        } else {
            self.stage_material.clear();
            self.cached_stage = None;
            self.cached_scene = None;
            self.last_stage_size = None;
        }
    }

    /// Clears any cached stage display list and material when leaving the
    /// Visual Stage.
    pub fn clear_stage(&mut self) {
        self.stage_material.clear();
        self.cached_stage = None;
        self.cached_scene = None;
        self.last_stage_size = None;
        self.last_vfx_revision = 0;
    }

    /// Prepares GPU material textures (when `device` is available) and returns
    /// the cached immutable [`optics_gfx::DisplayList`] and revision for the
    /// Visual Stage viewport (Optics ADR-0181) in one step, re-recording only
    /// when stage pixels, viewport size, artwork, or material texture changed.
    pub fn prepare_and_record_stage(
        &mut self,
        device: Option<&Device>,
        state: &SharedVisualState,
        artwork: Option<(*mut c_void, u64)>,
        force_redraw: bool,
    ) -> Option<(&optics_gfx::DisplayList, u64)> {
        self.prepare_and_record_stage_with_vfx(
            device,
            state,
            artwork,
            force_redraw,
            &AudioFeatures::default(),
            0.0,
            false,
            None,
        )
    }

    /// Extended stage recording path supporting external GPU VFX packs
    /// (ADR-0010) with live [`AudioFeatures`] and semantic TTML lyric frames.
    /// Returns `None` when the GPU device is unavailable or shader compilation /
    /// dispatch fails so the UI can present an explicit status state instead of
    /// silently falling back to the legacy 2D renderer.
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
        let snapshot_tuning_intensity = snapshot.tuning.intensity;
        let snapshot_tuning_glow = snapshot.tuning.glow;
        let preset = SUBJECT_EFFECTS[snapshot.preset % SUBJECT_EFFECTS.len()];
        let vw = viewport.width;
        let vh = viewport.height;
        drop(snapshot);

        let size_key = (vw.to_bits(), vh.to_bits());
        let art_revision = artwork.map(|(_, revision)| revision);
        let vfx_revision = self.vfx.state_revision();
        let needs_dispatch = self.cached_stage.is_none()
            || force_redraw
            || self.last_vfx_revision != vfx_revision
            || self.vfx.load_failure().is_some()
            || self.vfx.has_pending_lyric_raster()
            || self.vfx.needs_interaction_redraw()
            || self.last_stage_size != Some(size_key)
            || self.last_artwork_revision != art_revision;
        if !needs_dispatch {
            return self.cached_stage.as_ref().map(|l| (l, self.stage_revision));
        }

        let accent_srgb = self.vfx.active_accent().unwrap_or(preset.accent);
        let secondary_srgb = self.vfx.active_secondary().unwrap_or(preset.secondary);
        if self.vfx.active_pack_id().is_none() {
            // Feed the built-in Response & Glow sliders into Chroma Wave's iParams0.
            self.vfx.set_param(0, snapshot_tuning_intensity);
            self.vfx.set_param(1, snapshot_tuning_glow);
        }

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
            crate::target::draw_raw_image(&encoder, raw_img, 0.0, 0.0, vw, vh);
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
        let snapshot_tuning_intensity = snapshot.tuning.intensity;
        let snapshot_tuning_glow = snapshot.tuning.glow;
        let preset = SUBJECT_EFFECTS[snapshot.preset % SUBJECT_EFFECTS.len()];
        let vw = viewport.width;
        let vh = viewport.height;
        drop(snapshot);

        let accent_srgb = self.vfx.active_accent().unwrap_or(preset.accent);
        let secondary_srgb = self.vfx.active_secondary().unwrap_or(preset.secondary);
        if self.vfx.active_pack_id().is_none() {
            self.vfx.set_param(0, snapshot_tuning_intensity);
            self.vfx.set_param(1, snapshot_tuning_glow);
        }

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
            crate::target::draw_raw_image(&encoder, raw_img, 0.0, 0.0, vw, vh);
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
    /// re-dispatching GPU compute work (used as an instant fallback if Pass 3
    /// overlay dispatch fails).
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
        crate::target::draw_raw_image(&encoder, raw_img, 0.0, 0.0, logical_size.0, logical_size.1);
        let list = encoder.finish().ok()?;
        self.cached_stage = Some(list);
        self.stage_revision = self.stage_revision.wrapping_add(1).max(1);
        self.cached_stage.as_ref().map(|l| (l, self.stage_revision))
    }

    /// Returns the cached immutable [`optics_gfx::DisplayList`] and revision
    /// for the Visual Stage viewport (Optics ADR-0181), re-recording only when
    /// stage pixels, viewport size, artwork, or material texture changed.
    ///
    /// Off-stage pages receive `None` with zero cloning and zero GPU work;
    /// off-tick frames on the stage reuse the cached display list with the
    /// same revision so Optics reports zero viewport damage.
    pub fn record_stage(
        &mut self,
        state: &SharedVisualState,
        artwork: Option<(*mut c_void, u64)>,
        force_redraw: bool,
    ) -> Option<(&optics_gfx::DisplayList, u64)> {
        let snapshot = state.read().ok()?;
        let viewport = snapshot.viewport.filter(|viewport| viewport.is_visible())?;
        let size_key = (viewport.width.to_bits(), viewport.height.to_bits());
        let art_ptr = artwork.map(|(image, _)| image as usize);
        let art_revision = artwork.map(|(_, revision)| revision);
        let material_revision = self.stage_material.revision;

        let needs_record = self.cached_stage.is_none()
            || force_redraw
            || self.last_stage_size != Some(size_key)
            || self.last_artwork_revision != art_revision
            || self.last_material_revision != material_revision;

        if needs_record {
            let mut local = snapshot.clone();
            drop(snapshot);
            local.width = viewport.width;
            local.height = viewport.height;
            local.viewport = None;
            local.artwork = art_ptr;
            let preset = SUBJECT_EFFECTS[local.preset % SUBJECT_EFFECTS.len()];
            if let Ok(mut encoder) = optics_gfx::Encoder::new() {
                draw_stage_with_material(
                    &mut encoder,
                    &local,
                    preset,
                    self.stage_material.image.as_ref(),
                );
                if let Ok(list) = encoder.finish() {
                    self.cached_stage = Some(list);
                    self.stage_revision = self.stage_revision.wrapping_add(1).max(1);
                    self.last_stage_size = Some(size_key);
                    self.last_artwork_revision = art_revision;
                    self.last_material_revision = material_revision;
                    self.has_painted = true;
                    self.last_geometry = Some((viewport.width, viewport.height));
                }
            }
        }
        self.cached_stage
            .as_ref()
            .map(|list| (list, self.stage_revision))
    }

    pub fn paint(
        &mut self,
        encoder: &mut optics_gfx::Encoder,
        scale: f32,
        state: &SharedVisualState,
        artwork: Option<*mut c_void>,
    ) {
        let mut snapshot = state
            .read()
            .map_or_else(|_| VisualState::default(), |state| state.clone());
        snapshot.artwork = artwork.map(|image| image as usize);

        let scale = scale.max(1.0);
        let geometry = (snapshot.width, snapshot.height);
        encoder.save();
        encoder.scale(scale, scale);
        paint_scene_with_materials(encoder, &snapshot, self.stage_material.image.as_ref());
        self.has_painted = true;
        self.last_geometry = Some(geometry);
        encoder.restore();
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

fn apply_intensity(features: &mut AudioFeatures, intensity: f32) {
    let scale = |value: &mut f32| *value = (*value * intensity).clamp(0.0, 1.0);
    scale(&mut features.energy);
    scale(&mut features.rms);
    scale(&mut features.peak);
    scale(&mut features.bass);
    scale(&mut features.mid);
    scale(&mut features.treble);
    scale(&mut features.spectral_flux);
    scale(&mut features.onset);
    for band in &mut features.spectrum {
        scale(band);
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
    use optics_gfx::{Canvas, CanvasPassOptions, rgba};
    use std::collections::HashSet;

    #[test]
    fn themes_are_coherent_and_default_is_violet() {
        let themes = visual_themes();
        assert_eq!(
            themes.len(),
            1,
            "only the single minimal built-in default ships in-tree"
        );
        let default = &themes[DEFAULT_VISUAL_THEME];
        assert_eq!(default.effect % SUBJECT_EFFECTS.len(), 0);
        assert_eq!(default.preset().accent, [174, 111, 255]);
        let normalized = default.ambient.clone().normalized();
        assert!(normalized.sources.len() <= MAX_LIGHT_SOURCES);
        assert_eq!(VisualStage::theme_index_for_effect(0), DEFAULT_VISUAL_THEME);
    }

    #[test]
    fn apply_theme_expands_the_whole_scene() {
        let mut stage = VisualStage::default();
        stage.apply_theme(DEFAULT_VISUAL_THEME);
        assert_eq!(stage.subject.effect, 0);
        assert!(stage.subject.enabled);
        assert!(
            stage.ambient.enabled && !stage.ambient.sources.is_empty(),
            "the bundled ambience arrives with the default theme"
        );
    }

    fn render_test_cpu(
        width: u32,
        height: u32,
        draw: impl FnOnce(&mut dyn PaintTarget),
    ) -> (usize, Vec<u8>) {
        let mut canvas = Canvas::new_cpu(width, height, 1.0).expect("CPU canvas");
        let session = canvas
            .begin_session(
                (),
                CanvasPassOptions {
                    clear: Some(rgba(0, 0, 0, 255)),
                    ..Default::default()
                },
            )
            .expect("begin frame");
        let mut cmds = &*session;
        draw(&mut cmds);
        session.end().expect("end frame");
        let (_, _, stride, pixels) = canvas.read_pixels().expect("CPU pixels");
        (stride as usize, pixels)
    }

    #[test]
    fn starfield_animates_and_stays_deterministic_at_fixed_clock() {
        fn frame(elapsed: f64) -> Vec<u8> {
            render_test_cpu(160, 100, |canvas| {
                draw_drifting_stars(
                    canvas,
                    &VisualState {
                        width: 160.0,
                        height: 100.0,
                        elapsed,
                        ..VisualState::default()
                    },
                    SUBJECT_EFFECTS[0],
                );
            })
            .1
        }

        let still = frame(2.0);
        let moved = frame(9.5);
        assert_ne!(still, moved, "stars drift with the stage clock");
        assert_eq!(frame(2.0), still, "the field is a pure function of time");
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn every_preset_renders_a_distinct_frame() {
        let mut hashes = HashSet::new();
        for preset in 0..SUBJECT_EFFECTS.len() {
            let mut spectrum = [0.0; SPECTRUM_BANDS];
            for (index, band) in spectrum.iter_mut().enumerate() {
                *band = 0.15 + (index % 7) as f32 * 0.09;
            }
            let mut state = VisualState {
                width: 320.0,
                height: 180.0,
                elapsed: 3.75,
                position_ratio: 0.42,
                playing: true,
                features: AudioFeatures {
                    energy: 0.64,
                    rms: 0.22,
                    peak: 0.72,
                    loudness_db: -13.2,
                    bass: 0.71,
                    mid: 0.48,
                    treble: 0.37,
                    spectral_centroid_hz: 3_400.0,
                    dominant_frequency_hz: 445.0,
                    pitch_hz: 440.0,
                    pitch_confidence: 0.92,
                    spectral_flux: 0.14,
                    onset: 0.58,
                    spectrum,
                    ..AudioFeatures::default()
                },
                preset,
                transition: 0.0,
                ..VisualState::default()
            };
            state.set_stage_viewport(Some((0.0, 0.0, 320.0, 180.0)));
            let (_, pixels) = render_test_cpu(320, 180, |canvas| {
                paint_scene(canvas, &state);
            });
            let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            });
            assert!(
                hashes.insert(hash),
                "preset {preset} duplicated another frame"
            );
        }
    }

    #[test]
    fn full_screen_shell_is_identical_for_every_preset() {
        // The viewport-less window (every non-Visuals page) is one static
        // gradient: the active preset must not leak its halo, lobes, or
        // starfield tint into the shell. This test is the inverted form of
        // the old assertion — distinctness is now the *bug*.
        fn hash_of(preset: usize) -> u64 {
            let (_, pixels) = render_test_cpu(160, 100, |canvas| {
                paint_scene(
                    canvas,
                    &VisualState {
                        width: 160.0,
                        height: 100.0,
                        elapsed: 2.25,
                        preset,
                        ..VisualState::default()
                    },
                );
            });
            pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        }

        let reference = hash_of(0);
        for preset in 0..SUBJECT_EFFECTS.len() {
            assert_eq!(
                reference,
                hash_of(preset),
                "preset {preset} leaked effects into the full-screen shell"
            );
        }
    }

    #[test]
    fn window_without_a_stage_viewport_renders_only_the_static_shell() {
        // Regression: the viewport-less path (every non-Visuals page) once
        // routed the *stage* renderer across the whole window, leaking the
        // subject's halo and the theme's ambient lobes into app pages.
        // It must render the static shell and nothing else, whatever the
        // theme, clock, or audio energy say.
        fn render(state: &VisualState) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                let local = state.clone();
                paint_scene_with_materials(canvas, &local, None);
            })
            .1
        }

        let base = VisualState {
            width: 240.0,
            height: 140.0,
            features: AudioFeatures {
                energy: 0.7,
                onset: 0.5,
                ..AudioFeatures::default()
            },
            preset: 3,
            ..VisualState::default()
        };
        let with_stage = {
            let mut state = base.clone();
            state.set_stage_viewport(Some((20.0, 20.0, 160.0, 90.0)));
            state
        };
        // Sanity: with a viewport the stage visibly renders (show leaks in).
        assert_ne!(render(&base), render(&with_stage));

        // The viewport-less window is the static shell: time-invariant and
        // feature-invariant across every preset.
        let reference = render(&base);
        assert_eq!(reference, render(&base));
        let mut later = base.clone();
        later.elapsed = base.elapsed + 41.0;
        assert_eq!(reference, render(&later), "the shell must not move");
        let mut loud = base.clone();
        loud.features.energy = 1.0;
        loud.features.onset = 1.0;
        assert_eq!(reference, render(&loud), "the shell must not react");
        for preset in 0..SUBJECT_EFFECTS.len() {
            let mut themed = base.clone();
            themed.preset = preset;
            assert_eq!(
                reference,
                render(&themed),
                "preset {preset} leaked effects into the shell"
            );
        }
    }

    #[test]
    fn shell_behind_the_stage_is_static_and_without_effects() {
        fn render(state: &VisualState, shell: bool) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
                if shell {
                    draw_app_backdrop(canvas, state, preset);
                } else {
                    draw_backdrop(canvas, state, preset);
                }
            })
            .1
        }

        let state = VisualState {
            width: 240.0,
            height: 140.0,
            features: AudioFeatures {
                energy: 0.72,
                ..AudioFeatures::default()
            },
            preset: 2,
            ..VisualState::default()
        };

        // The stage carries the show (starfield + ambience); the shell is a
        // static night gradient and carries none of it.
        assert_ne!(render(&state, true), render(&state, false));

        // The shell is also time-invariant: no starfield drift, no motion.
        let mut later = state.clone();
        later.elapsed = state.elapsed + 37.0;
        assert_eq!(render(&state, true), render(&later, true));

        // And feature-invariant: audio cannot move the shell either.
        let mut loud = state.clone();
        loud.features.energy = 1.0;
        loud.features.onset = 1.0;
        assert_eq!(render(&state, true), render(&loud, true));
    }

    #[test]
    fn stage_rendering_is_clipped_to_its_owned_viewport() {
        const WIDTH: u16 = 160;
        const HEIGHT: u16 = 100;
        const SCALE: u16 = 2;
        const VIEWPORT: (u16, u16, u16, u16) = (32, 10, 96, 80);

        fn render(state: &VisualState, shell_only: bool) -> (usize, Vec<u8>) {
            render_test_cpu(
                u32::from(WIDTH) * u32::from(SCALE),
                u32::from(HEIGHT) * u32::from(SCALE),
                |canvas| {
                    canvas.scale(f32::from(SCALE), f32::from(SCALE));
                    if shell_only {
                        let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
                        draw_app_backdrop(canvas, state, preset);
                    } else {
                        paint_scene(canvas, state);
                    }
                },
            )
        }

        let shell = VisualState {
            width: f32::from(WIDTH),
            height: f32::from(HEIGHT),
            elapsed: 2.5,
            preset: 3,
            ..VisualState::default()
        };
        let mut staged = shell.clone();
        staged.set_stage_viewport(Some((
            f32::from(VIEWPORT.0),
            f32::from(VIEWPORT.1),
            f32::from(VIEWPORT.2),
            f32::from(VIEWPORT.3),
        )));

        let (shell_stride, shell_pixels) = render(&shell, true);
        let (staged_stride, staged_pixels) = render(&staged, false);
        assert_eq!(shell_stride, staged_stride);

        let mut changed_inside = false;
        for y in 0..HEIGHT * SCALE {
            for x in 0..WIDTH * SCALE {
                let offset = usize::from(y) * shell_stride + usize::from(x) * 4;
                let shell_pixel = &shell_pixels[offset..offset + 4];
                let staged_pixel = &staged_pixels[offset..offset + 4];
                let inside = x >= VIEWPORT.0 * SCALE
                    && x < (VIEWPORT.0 + VIEWPORT.2) * SCALE
                    && y >= VIEWPORT.1 * SCALE
                    && y < (VIEWPORT.1 + VIEWPORT.3) * SCALE;
                if inside {
                    changed_inside |= shell_pixel != staged_pixel;
                } else {
                    assert_eq!(shell_pixel, staged_pixel, "stage leaked at ({x}, {y})");
                }
            }
        }
        assert!(changed_inside, "stage did not render inside its viewport");
    }

    #[test]
    fn full_screen_background_matches_an_equal_sized_stage() {
        fn render(state: &VisualState) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                paint_scene(canvas, state);
            })
            .1
        }

        let full_screen = VisualState {
            width: 240.0,
            height: 140.0,
            elapsed: 3.4,
            features: AudioFeatures {
                energy: 0.62,
                peak: 0.74,
                loudness_db: -12.0,
                bass: 0.70,
                mid: 0.52,
                treble: 0.44,
                spectral_centroid_hz: 3_800.0,
                dominant_frequency_hz: 440.0,
                pitch_hz: 440.0,
                pitch_confidence: 0.94,
                spectral_flux: 0.20,
                onset: 0.46,
                spectrum: [0.38; SPECTRUM_BANDS],
                ..AudioFeatures::default()
            },
            preset: 3,
            transition: 0.35,
            ..VisualState::default()
        };
        let mut staged = full_screen.clone();
        staged.set_stage_viewport(Some((0.0, 0.0, 240.0, 140.0)));

        // The shell no longer mirrors the stage: attaching a viewport of
        // the same size still routes the show through the stage path, so
        // the two must differ (starfield, subject halo, light lobes all
        // live stage-side now).
        assert_ne!(render(&full_screen), render(&staged));
        // And the shell half stays the static gradient, not a mix.
        let quiet = VisualState {
            features: AudioFeatures::default(),
            transition: 0.0,
            ..full_screen.clone()
        };
        assert_eq!(render(&full_screen), render(&quiet));
    }

    #[test]
    fn ambient_radius_keeps_its_horizontal_spread_across_common_aspect_ratios() {
        let stage_radius = light_source_radius(790.0, 1_150.0, 0.48);
        let window_radius = light_source_radius(1_792.0, 1_440.0, 0.48);
        assert!((stage_radius / 790.0 - 0.48).abs() < f32::EPSILON);
        assert!((window_radius / 1_792.0 - 0.48).abs() < f32::EPSILON);

        let ultrawide_radius = light_source_radius(2_560.0, 1_080.0, 0.48);
        assert!((ultrawide_radius - 1_080.0 * 1.7 * 0.48).abs() < f32::EPSILON);
    }

    #[test]
    fn ambient_normalization_preserves_off_window_sources_and_caps_cost() {
        let mut source = LightSource {
            x: -1.25,
            y: 1.4,
            radius: f32::INFINITY,
            aspect: 12.0,
            rotation: f32::NEG_INFINITY,
            intensity: 9.0,
            hue: -0.2,
            saturation: 4.0,
            drift: 0.8,
            audio_intensity: 8.0,
            audio_scale: -4.0,
            ..LightSource::default()
        };
        let mut ambient = AmbientLayer {
            sources: vec![source.clone(); MAX_LIGHT_SOURCES + 2],
            ..AmbientLayer::default()
        }
        .normalized();

        assert_eq!(ambient.sources.len(), MAX_LIGHT_SOURCES);
        source = ambient.sources.remove(0);
        assert!((source.x + 1.25).abs() < f32::EPSILON);
        assert!((source.y - 1.4).abs() < f32::EPSILON);
        assert!((source.radius - LightSource::default().radius).abs() < f32::EPSILON);
        assert!((source.aspect - 4.0).abs() < f32::EPSILON);
        assert!((source.rotation - LightSource::default().rotation).abs() < f32::EPSILON);
        assert!((source.intensity - 2.0).abs() < f32::EPSILON);
        assert!((source.hue - 0.8).abs() < f32::EPSILON);
        assert!((source.saturation - 1.0).abs() < f32::EPSILON);
        assert!((source.drift - 0.18).abs() < f32::EPSILON);
        assert!((source.audio_intensity - 1.5).abs() < f32::EPSILON);
        assert!(source.audio_scale.abs() < f32::EPSILON);
    }

    #[test]
    fn ambient_audio_response_is_per_source_and_bounded() {
        let features = AudioFeatures {
            energy: 0.62,
            bass: 0.81,
            mid: 0.47,
            treble: 1.4,
            onset: f32::NAN,
            ..AudioFeatures::default()
        };

        assert!(light_audio_drive(&features, LightAudioResponse::None).abs() < f32::EPSILON);
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Energy) - 0.62).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Bass) - 0.81).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Mid) - 0.47).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Treble) - 1.0).abs() < f32::EPSILON
        );
        assert!(light_audio_drive(&features, LightAudioResponse::Onset).abs() < f32::EPSILON);
    }

    #[test]
    fn off_window_light_source_contributes_only_its_visible_tail() {
        fn render(ambient: AmbientLayer) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    ambient: Arc::new(ambient),
                    ..VisualState::default()
                };
                draw_backdrop(canvas, &state, SUBJECT_EFFECTS[0]);
            })
            .1
        }

        let dark = render(AmbientLayer {
            sources: Vec::new(),
            ..AmbientLayer::default()
        });
        let lit = render(AmbientLayer {
            sources: vec![LightSource {
                x: -0.18,
                y: 0.5,
                radius: 0.55,
                intensity: 1.5,
                palette: LightPalette::Custom,
                hue: 0.55,
                ..LightSource::default()
            }],
            ..AmbientLayer::default()
        });

        assert_ne!(dark, lit);
    }

    #[test]
    fn ambient_shapes_and_rotation_produce_distinct_footprints() {
        fn render(shape: LightSourceShape, rotation: f32) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    ambient: Arc::new(AmbientLayer {
                        sources: vec![LightSource {
                            x: 0.5,
                            y: 0.5,
                            radius: 0.22,
                            shape,
                            aspect: 2.8,
                            rotation,
                            intensity: 1.6,
                            palette: LightPalette::Custom,
                            hue: 0.58,
                            audio_response: LightAudioResponse::None,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                draw_backdrop(canvas, &state, SUBJECT_EFFECTS[0]);
            })
            .1
        }

        let circle = render(LightSourceShape::Circle, 0.0);
        let oval = render(LightSourceShape::Oval, 0.0);
        let vertical_oval = render(LightSourceShape::Oval, 0.25);
        let beam = render(LightSourceShape::Beam, 0.0);

        assert_ne!(circle, oval);
        assert_ne!(oval, vertical_oval);
        assert_ne!(oval, beam);
    }

    #[test]
    fn disabled_subject_leaves_custom_ambient_independent_of_subject_effect() {
        fn render(accent: [u8; 3]) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    preset: 0,
                    subject_enabled: false,
                    ambient: Arc::new(AmbientLayer {
                        sources: vec![LightSource {
                            palette: LightPalette::Custom,
                            hue: 0.12,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                let preset = VisualPreset {
                    accent,
                    ..SUBJECT_EFFECTS[0]
                };
                draw_stage(canvas, &state, preset);
            })
            .1
        }

        assert_eq!(render([174, 111, 255]), render([244, 210, 138]));
    }

    #[test]
    fn subject_and_ambient_layers_can_be_disabled_independently() {
        fn render(subject_enabled: bool, light_enabled: bool) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    elapsed: 2.6,
                    subject_enabled,
                    preset: 0,
                    features: AudioFeatures {
                        energy: 0.72,
                        bass: 0.63,
                        mid: 0.48,
                        treble: 0.57,
                        spectrum: [0.44; SPECTRUM_BANDS],
                        ..AudioFeatures::default()
                    },
                    ambient: Arc::new(AmbientLayer {
                        enabled: light_enabled,
                        sources: vec![LightSource {
                            palette: LightPalette::Custom,
                            hue: 0.15,
                            audio_response: LightAudioResponse::None,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                draw_stage(canvas, &state, SUBJECT_EFFECTS[state.preset]);
            })
            .1
        }

        let base = render(false, false);
        let subject_only = render(true, false);
        let ambient_only = render(false, true);
        let both = render(true, true);

        assert_ne!(base, subject_only);
        assert_ne!(base, ambient_only);
        assert_ne!(subject_only, ambient_only);
        assert_ne!(both, subject_only);
        assert_ne!(both, ambient_only);
    }

    #[test]
    fn hsl_conversion_has_stable_primary_colours() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), [255, 0, 0]);
        assert_eq!(hsl_to_rgb(1.0 / 3.0, 1.0, 0.5), [0, 255, 0]);
        assert_eq!(hsl_to_rgb(2.0 / 3.0, 1.0, 0.5), [0, 0, 255]);
    }

    fn material_key(kind: LightMaterialKind) -> MaterialTextureKey {
        MaterialTextureKey {
            width: 96,
            height: 64,
            field: LightMaterial {
                kind,
                ..LightMaterial::default()
            },
            anchors: AmbientLayer::default()
                .sources
                .iter()
                .map(MaterialAnchor::from)
                .collect(),
            preset_accent: SUBJECT_EFFECTS[0].accent,
            preset_secondary: SUBJECT_EFFECTS[0].secondary,
        }
    }

    #[test]
    fn material_textures_are_bounded_deterministic_and_premultiplied() {
        assert_eq!(material_texture_dimensions(2_560.0, 1_080.0), (512, 224));
        assert_eq!(material_texture_dimensions(800.0, 1_200.0), (341, 512));

        let watercolor_key = material_key(LightMaterialKind::Watercolor);
        let caustics_key = material_key(LightMaterialKind::Caustics);
        let aurora_key = material_key(LightMaterialKind::Aurora);
        let nebula_key = material_key(LightMaterialKind::Nebula);
        let watercolor = generate_material_texture(&watercolor_key);
        let repeated = generate_material_texture(&watercolor_key);
        let caustics = generate_material_texture(&caustics_key);
        let aurora = generate_material_texture(&aurora_key);
        let nebula = generate_material_texture(&nebula_key);

        assert_eq!(watercolor, repeated);
        assert_ne!(watercolor, caustics);
        assert_ne!(caustics, aurora);
        assert_ne!(aurora, nebula);
        for material in [&watercolor, &caustics, &aurora, &nebula] {
            let pixels = material.as_chunks::<4>().0;
            assert!(pixels.iter().any(|pixel| pixel[3] > 0));
            for pixel in pixels {
                assert!(pixel[0] <= pixel[3]);
                assert!(pixel[1] <= pixel[3]);
                assert!(pixel[2] <= pixel[3]);
            }
        }
    }

    #[test]
    fn material_configuration_changes_regenerate_the_field() {
        let first = material_key(LightMaterialKind::Watercolor);
        let mut changed_seed = first.clone();
        changed_seed.field.seed ^= 0xFFFF_0000;
        let mut moved_source = first.clone();
        moved_source.anchors[0].x = -0.4;

        assert_ne!(
            generate_material_texture(&first),
            generate_material_texture(&changed_seed)
        );
        assert_ne!(
            generate_material_texture(&first),
            generate_material_texture(&moved_source)
        );
    }

    #[test]
    fn material_settings_are_normalized_to_safe_ranges() {
        let normalized = LightMaterial {
            intensity: 9.0,
            scale: 0.0,
            motion: f32::INFINITY,
            hue: -0.25,
            saturation: 3.0,
            ..LightMaterial::default()
        }
        .normalized();
        assert!((normalized.intensity - 1.5).abs() < f32::EPSILON);
        assert!((normalized.scale - 0.45).abs() < f32::EPSILON);
        assert!((normalized.motion - LightMaterial::default().motion).abs() < f32::EPSILON);
        assert!((normalized.hue - 0.75).abs() < f32::EPSILON);
        assert!((normalized.saturation - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn feature_smoothing_has_fast_attack_and_slower_release() {
        let mut visible = AudioFeatures::default();
        let loud = AudioFeatures {
            energy: 1.0,
            bass: 1.0,
            ..AudioFeatures::default()
        };
        smooth_features(&mut visible, &loud, 1.0 / 60.0);
        let attacked = visible.energy;
        smooth_features(&mut visible, &AudioFeatures::default(), 1.0 / 60.0);
        assert!(attacked > 0.15);
        assert!(visible.energy > attacked * 0.85);
    }

    /// The motion clock must stay well-conditioned after marathon sessions.
    /// An unwrapped f32 accumulator at 60 fps loses its per-frame delta to
    /// Continuous `f64` clock must remain strictly monotonic and well-conditioned
    /// over multi-week 60 fps sessions without ever wrapping or losing frame-step
    /// resolution.
    #[test]
    fn elapsed_clock_stays_conditioned_over_long_sessions() {
        let default_stage = VisualStage::default();
        let mut state = VisualState::default();
        let frame = 1.0_f32 / 60.0;
        let total_frames = 60 * 60 * 24 * 30;
        // 30 simulated days of 60 fps frames — far beyond any real session.
        for _ in 0..total_frames {
            state.update(
                frame,
                1280.0,
                800.0,
                true,
                0.5,
                AudioFeatures::default(),
                &default_stage,
            );
        }
        let ulp = state.elapsed.next_up() - state.elapsed;
        let frame_step = f64::from(frame) * f64::from(state.tuning.motion);
        assert!(
            frame_step > ulp * 1_000_000.0,
            "clock quantized: step={frame_step} ulp={ulp} elapsed={}",
            state.elapsed
        );
        let expected_sec = f64::from(frame) * f64::from(total_frames);
        assert!(
            (state.elapsed - expected_sec).abs() < 1.0,
            "clock drifted or wrapped: elapsed={} expected≈{expected_sec}",
            state.elapsed
        );
    }

    #[test]
    fn elapsed_clock_is_continuous_across_tau_boundary() {
        let default_stage = VisualStage::default();
        let mut state = VisualState::default();
        let dt = 1.0_f32 / 60.0;
        let mut prev = state.elapsed;
        // Run for 20 seconds (spanning >3 TAU cycles) and verify strict
        // monotonic continuity on every single frame.
        for _ in 0..(60 * 20) {
            state.update(
                dt,
                1280.0,
                800.0,
                true,
                0.5,
                AudioFeatures::default(),
                &default_stage,
            );
            assert!(
                (state.last_dt - dt).abs() < f32::EPSILON,
                "last_dt should mirror the authoritative tick dt"
            );
            let step = state.elapsed - prev;
            assert!(
                (step - f64::from(dt)).abs() < 1e-6,
                "discontinuity detected: prev={prev} next={} step={step}",
                state.elapsed
            );
            prev = state.elapsed;
        }
        assert!(state.elapsed > 19.9);
    }

    #[test]
    fn animation_frames_stop_only_after_motion_settles() {
        let mut state = VisualState::default();
        assert!(!state.needs_animation_frame());

        state.playing = true;
        assert!(state.needs_animation_frame());

        state.playing = false;
        state.features.energy = 0.02;
        assert!(state.needs_animation_frame());

        state.features = AudioFeatures::default();
        state.transition = 0.25;
        assert!(state.needs_animation_frame());

        state.transition = 0.0;
        assert!(!state.needs_animation_frame());

        // Ambient drift alone must not keep rendering alive while paused;
        // it only rides along while playback already demands frames.
        state.ambient = Arc::new(AmbientLayer {
            sources: vec![LightSource {
                drift: 0.02,
                ..LightSource::default()
            }],
            ..AmbientLayer::default()
        });
        assert!(!state.needs_animation_frame());

        state.ambient = Arc::new(AmbientLayer {
            field: LightMaterial {
                kind: LightMaterialKind::Caustics,
                motion: 0.4,
                ..LightMaterial::default()
            },
            sources: Vec::new(),
            ..AmbientLayer::default()
        });
        assert!(!state.needs_animation_frame());

        state.playing = true;
        assert!(state.needs_animation_frame());
    }

    #[test]
    fn exponential_envelope_is_frame_rate_independent() {
        let mut at_30_fps = 0.0;
        let mut at_60_fps = 0.0;
        for _ in 0..30 {
            at_30_fps = envelope(at_30_fps, 1.0, 8.0, 3.0, 1.0 / 30.0);
        }
        for _ in 0..60 {
            at_60_fps = envelope(at_60_fps, 1.0, 8.0, 3.0, 1.0 / 60.0);
        }
        assert!((at_30_fps - at_60_fps).abs() < 0.000_01);
    }

    #[test]
    fn tuning_is_normalized_to_safe_rendering_ranges() {
        let tuning = VisualTuning {
            intensity: 9.0,
            motion: -2.0,
            depth: 3.0,
            glow: 0.0,
        }
        .normalized();
        assert!((tuning.intensity - 1.75).abs() < f32::EPSILON);
        assert!((tuning.motion - 0.35).abs() < f32::EPSILON);
        assert!((tuning.depth - 1.50).abs() < f32::EPSILON);
        assert!((tuning.glow - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn metric_ranges_match_the_feature_contract() {
        let metrics = normalized_audio_metrics(&AudioFeatures {
            loudness_db: -30.0,
            pitch_hz: 2_093.0,
            pitch_confidence: 0.9,
            spectral_centroid_hz: 45.0,
            onset: 0.25,
            ..AudioFeatures::default()
        });
        assert!((0.5..0.6).contains(&metrics[0]));
        assert!((metrics[1] - 1.0).abs() < f32::EPSILON);
        assert!(metrics[2].abs() < f32::EPSILON);
        assert!((metrics[3] - 0.5).abs() < f32::EPSILON);

        let uncertain_pitch = normalized_audio_metrics(&AudioFeatures {
            pitch_hz: 440.0,
            pitch_confidence: 0.2,
            ..AudioFeatures::default()
        });
        assert!(uncertain_pitch[1].abs() < f32::EPSILON);
    }

    #[test]
    fn metric_release_accelerates_under_gravity() {
        let mut metric = BallisticMetric::default();
        metric.update(1.0, 0.0, 3.0, 6.0, 1.0 / 60.0);
        metric.update(0.0, 0.0, 3.0, 6.0, 0.05);
        let first_drop = 1.0 - metric.level;
        let before_second_drop = metric.level;
        metric.update(0.0, 0.0, 3.0, 6.0, 0.05);
        let second_drop = before_second_drop - metric.level;
        assert!(second_drop > first_drop);
    }

    /// Stage ticks with quiet features must not claim pixel changes: this is
    /// what lets a cadence-capped host skip presenting in-between frames.
    #[test]
    fn quiet_playing_stage_reports_unchanged_content() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        // First update: the playing flip (false → true) is an exact change.
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            owned.content_changed(),
            "playing flip on first tick must flag a change"
        );
        // Steady state: identical quiet inputs, nothing exact changes and
        // the drift counter sits two ticks below its refresh deadline.
        owned.drift_since_change = REFRESH_MIN_INTERVAL - 2.0 * (1.0 / 30.0);
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            !owned.content_changed(),
            "quiet steady-state tick reported a change"
        );
    }

    /// Audible feature movement above the noise floor must flag content
    /// changes so hosts present those stage ticks.
    #[test]
    fn loud_feature_movement_reports_content_change() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let loud = AudioFeatures {
            energy: 0.9,
            rms: 0.4,
            peak: 0.95,
            onset: 0.8,
            ..AudioFeatures::default()
        };
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, loud, &stage_config);
        // Nudge the target well past FEATURE_EPSILON and let the smoothed
        // envelope cross the threshold.
        let louder = AudioFeatures {
            energy: 1.0,
            rms: 0.5,
            peak: 1.0,
            onset: 0.9,
            ..loud
        };
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, louder, &stage_config);
        assert!(
            owned.content_changed(),
            "loud envelope movement did not flag content change"
        );
    }

    /// The bounded-drift safety net must force periodic refreshes even when
    /// every audio signal stays silent, capping skipped-present error.
    #[test]
    fn drift_safety_net_forces_periodic_refresh() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        // Park just under the refresh interval, then step across it.
        owned.drift_since_change = REFRESH_MIN_INTERVAL - 2.0 * (1.0 / 30.0);
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            !owned.content_changed(),
            "pre-deadline tick flagged a change"
        );
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            owned.content_changed(),
            "safety net failed to force a refresh at the deadline"
        );
        assert!(
            owned.drift_since_change.abs() < f32::EPSILON,
            "counter not reset"
        );
    }

    /// Resizes and play/pause flips are exact-change signals: they must
    /// present immediately regardless of envelope thresholds.
    #[test]
    fn resize_and_playback_flips_always_flag_changes() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        owned.update(
            1.0 / 30.0,
            1280.0,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        owned.drift_since_change = 0.0;
        owned.update(
            1.0 / 30.0,
            1280.5,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        assert!(owned.content_changed(), "resize did not flag a change");
        owned.drift_since_change = 0.0;
        owned.update(1.0 / 30.0, 1280.5, 800.0, true, 0.0, silence, &stage_config);
        assert!(owned.content_changed(), "play flip did not flag a change");
        owned.drift_since_change = REFRESH_MIN_INTERVAL;
        owned.update(
            1.0 / 30.0,
            1280.5,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        assert!(owned.content_changed(), "pause flip did not flag a change");
    }
}
