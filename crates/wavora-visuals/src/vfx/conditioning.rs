//! Unified, configurable perceptual audio-to-visual conditioning pipeline.
//!
//! Single source of truth for transforming raw [`AudioFeatures`] from
//! `wavora-audio-analysis` into smooth, visually balanced GPU shader uniforms
//! and textures:
//! - Asymmetric attack/release envelopes for loudness, bands, onset, centroid,
//!   and 32-band spectrum.
//! - Configurable 1/f pink-noise tilt compensation and 3-tap spatial smoothing.
//! - Critically damped [`PitchVisualTracker`] with median glitch rejection,
//!   octave-flip protection, and unvoiced centroid bridging.

use crate::vfx::abi::{normalize_frequency_hz, normalize_loudness_db, normalize_pitch_hz};
use serde::{Deserialize, Serialize};
use wavora_audio_analysis::{AudioFeatures, SPECTRUM_BANDS};

/// Default perceptual audio-envelope smoothing (`0.0` snappy .. `1.0` fluid).
pub const DEFAULT_SMOOTHING: f32 = 0.65;
/// Default 1/f pink-noise spectral tilt compensation slope (`0.0` flat .. `1.5`).
pub const DEFAULT_SPECTRUM_TILT: f32 = 0.65;
/// Default 3-tap spatial spectrum smoothing weight (`0.0` raw .. `0.8` soft).
pub const DEFAULT_SPECTRUM_SPATIAL_SMOOTH: f32 = 0.44;
/// Default transient/onset impulse sensitivity multiplier (`0.2` .. `2.0`).
pub const DEFAULT_ONSET_SENSITIVITY: f32 = 1.0;

/// Configurable parameters for perceptual audio-to-visual conditioning.
///
/// Shared across user persistence (`VfxConfig`), per-pack declarative defaults
/// (`manifest.toml`), and the runtime [`AudioConditioner`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConditioningConfig {
    /// Overall temporal envelope smoothing (`0.0` = snappy beat response,
    /// `1.0` = fluid ambient glide).
    pub smoothing: f32,
    /// High-frequency 1/f spectral tilt compensation (`0.0` = raw spectrum,
    /// `0.65` = balanced pink-noise compensation, up to `1.5`).
    pub spectrum_tilt: f32,
    /// 3-tap spatial smoothing across adjacent spectrum bins (`0.0` = sharp
    /// single-bin spikes, `0.44` = `[0.22, 0.56, 0.22]`, up to `0.8`).
    pub spectrum_spatial_smooth: f32,
    /// Gain multiplier applied to transient onset impulses (`0.2..=2.0`).
    pub onset_sensitivity: f32,
}

impl Default for AudioConditioningConfig {
    fn default() -> Self {
        Self {
            smoothing: DEFAULT_SMOOTHING,
            spectrum_tilt: DEFAULT_SPECTRUM_TILT,
            spectrum_spatial_smooth: DEFAULT_SPECTRUM_SPATIAL_SMOOTH,
            onset_sensitivity: DEFAULT_ONSET_SENSITIVITY,
        }
    }
}

impl AudioConditioningConfig {
    /// Returns a sanitized copy with all fields finite and clamped to valid bounds.
    #[must_use]
    pub fn normalized(self) -> Self {
        let defaults = Self::default();
        Self {
            smoothing: finite_or(self.smoothing, defaults.smoothing).clamp(0.0, 1.0),
            spectrum_tilt: finite_or(self.spectrum_tilt, defaults.spectrum_tilt).clamp(0.0, 1.5),
            spectrum_spatial_smooth: finite_or(
                self.spectrum_spatial_smooth,
                defaults.spectrum_spatial_smooth,
            )
            .clamp(0.0, 0.8),
            onset_sensitivity: finite_or(self.onset_sensitivity, defaults.onset_sensitivity)
                .clamp(0.2, 2.0),
        }
    }
}

/// Optional per-pack overrides declared under `[conditioning]` in `manifest.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VfxConditioningOverrides {
    pub smoothing: Option<f32>,
    pub spectrum_tilt: Option<f32>,
    pub spectrum_spatial_smooth: Option<f32>,
    pub onset_sensitivity: Option<f32>,
}

impl VfxConditioningOverrides {
    /// Resolves these optional overrides on top of `base`.
    #[must_use]
    pub fn apply_to(self, base: AudioConditioningConfig) -> AudioConditioningConfig {
        AudioConditioningConfig {
            smoothing: self.smoothing.unwrap_or(base.smoothing),
            spectrum_tilt: self.spectrum_tilt.unwrap_or(base.spectrum_tilt),
            spectrum_spatial_smooth: self
                .spectrum_spatial_smooth
                .unwrap_or(base.spectrum_spatial_smooth),
            onset_sensitivity: self.onset_sensitivity.unwrap_or(base.onset_sensitivity),
        }
        .normalized()
    }
}

/// Conditioned, visually balanced audio signals produced for one render frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConditionedAudio {
    pub energy: f32,
    pub loudness: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub onset: f32,
    pub pitch_norm: f32,
    pub pitch_confidence: f32,
    pub centroid: f32,
    pub spectrum: [f32; SPECTRUM_BANDS],
}

impl Default for ConditionedAudio {
    fn default() -> Self {
        Self {
            energy: 0.0,
            loudness: 0.0,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            onset: 0.0,
            pitch_norm: 0.35,
            pitch_confidence: 0.0,
            centroid: 0.35,
            spectrum: [0.0; SPECTRUM_BANDS],
        }
    }
}

/// Stateful per-frame audio-to-visual conditioner.
///
/// Replaces scattered envelope smoothing with a single-pass, configurable
/// perceptual conditioning pipeline.
#[derive(Debug, Clone)]
pub struct AudioConditioner {
    smooth_energy: f32,
    smooth_loudness: f32,
    smooth_bass: f32,
    smooth_mid: f32,
    smooth_treble: f32,
    smooth_onset: f32,
    smooth_centroid: f32,
    smooth_pitch_conf: f32,
    smooth_spectrum: [f32; SPECTRUM_BANDS],
    pitch_tracker: PitchVisualTracker,
}

impl Default for AudioConditioner {
    fn default() -> Self {
        Self {
            smooth_energy: 0.0,
            smooth_loudness: 0.0,
            smooth_bass: 0.0,
            smooth_mid: 0.0,
            smooth_treble: 0.0,
            smooth_onset: 0.0,
            smooth_centroid: 0.35,
            smooth_pitch_conf: 0.0,
            smooth_spectrum: [0.0; SPECTRUM_BANDS],
            pitch_tracker: PitchVisualTracker::default(),
        }
    }
}

impl AudioConditioner {
    /// Advances all envelopes and trackers by `dt_sec` and returns the
    /// conditioned audio snapshot for this frame.
    ///
    /// Follows ADR-0013 `INV-SYNC-03`: rhythmic transient **attack** stays
    /// fast and decoupled from `smoothing` so drum hits land on the exact
    /// display frame, while `smoothing` scales **release** decay and melodic
    /// glide for silky visual fluidity.
    #[must_use]
    pub fn update(
        &mut self,
        features: &AudioFeatures,
        is_playing: bool,
        dt_sec: f32,
        config: AudioConditioningConfig,
    ) -> ConditionedAudio {
        let cfg = config.normalized();
        let dt = dt_sec.clamp(0.001, 0.1);
        // 0.0 -> 0.25x snappy, 0.5 -> 0.79x balanced, 1.0 -> 2.5x fluid.
        let release_tau_scale = 0.25 * 10.0_f32.powf(cfg.smoothing);
        let fast_alpha = |tau: f32| 1.0 - (-dt / tau.max(0.002)).exp();
        let scaled_alpha = |tau: f32| 1.0 - (-dt / (tau * release_tau_scale).max(0.005)).exp();
        // Fast unscaled attack for rhythmic sync + smoothing-scaled release for fluidity.
        let rhythmic_env = |cur: f32, target: f32, atk: f32, rel: f32| {
            let k = if target > cur {
                fast_alpha(atk)
            } else {
                scaled_alpha(rel)
            };
            (cur + (target - cur) * k).clamp(0.0, 1.0)
        };
        // Fully scaled envelope for slow timbral/melodic signals (centroid, pitch confidence).
        let melodic_env = |cur: f32, target: f32, atk: f32, rel: f32| {
            let k = if target > cur {
                scaled_alpha(atk)
            } else {
                scaled_alpha(rel)
            };
            (cur + (target - cur) * k).clamp(0.0, 1.0)
        };

        let raw_energy = finite_or(features.energy, 0.0).clamp(0.0, 1.0);
        let raw_loudness = normalize_loudness_db(features.loudness_db);
        let raw_centroid = normalize_frequency_hz(features.spectral_centroid_hz);
        let raw_onset = (finite_or(features.onset, 0.0) * cfg.onset_sensitivity).clamp(0.0, 1.0);

        self.smooth_energy = rhythmic_env(self.smooth_energy, raw_energy, 0.015, 0.24);
        let target_loud = (self.smooth_energy * 0.65 + raw_loudness * 0.35).clamp(0.0, 1.0);
        self.smooth_loudness = rhythmic_env(self.smooth_loudness, target_loud, 0.020, 0.28);
        self.smooth_bass = rhythmic_env(
            self.smooth_bass,
            finite_or(features.bass, 0.0).clamp(0.0, 1.0),
            0.012,
            0.22,
        );
        self.smooth_mid = rhythmic_env(
            self.smooth_mid,
            finite_or(features.mid, 0.0).clamp(0.0, 1.0),
            0.015,
            0.24,
        );
        self.smooth_treble = rhythmic_env(
            self.smooth_treble,
            finite_or(features.treble, 0.0).clamp(0.0, 1.0),
            0.015,
            0.24,
        );
        self.smooth_onset = rhythmic_env(self.smooth_onset, raw_onset, 0.004, 0.16);
        self.smooth_centroid = melodic_env(self.smooth_centroid, raw_centroid, 0.22, 0.35);
        self.smooth_pitch_conf = melodic_env(
            self.smooth_pitch_conf,
            finite_or(features.pitch_confidence, 0.0).clamp(0.0, 1.0),
            0.18,
            0.45,
        );

        let has_audio_signal =
            is_playing && (features.rms > 0.002 || features.spectral_centroid_hz > 20.0);
        let pitch_norm = self.pitch_tracker.update(
            features.pitch_hz,
            features.pitch_confidence,
            self.smooth_pitch_conf,
            self.smooth_centroid,
            has_audio_signal,
            dt,
            release_tau_scale,
        );

        for (slot, &raw) in self.smooth_spectrum.iter_mut().zip(&features.spectrum) {
            *slot = rhythmic_env(*slot, finite_or(raw, 0.0).clamp(0.0, 1.0), 0.012, 0.22);
        }
        let conditioned_spectrum = condition_spectrum(
            &self.smooth_spectrum,
            cfg.spectrum_tilt,
            cfg.spectrum_spatial_smooth,
        );

        ConditionedAudio {
            energy: self.smooth_energy,
            loudness: self.smooth_loudness,
            bass: self.smooth_bass,
            mid: self.smooth_mid,
            treble: self.smooth_treble,
            onset: self.smooth_onset,
            pitch_norm,
            pitch_confidence: self.smooth_pitch_conf,
            centroid: self.smooth_centroid,
            spectrum: conditioned_spectrum,
        }
    }
}

/// Applies configurable perceptual pink-noise tilt compensation and 3-tap
/// spatial smoothing to a 32-band logarithmic spectrum.
///
/// - `tilt`: `0.0` disables tilt compensation; `0.65` (default) gently tames
///   sub-bass dominance while lifting upper-mid and treble presence.
/// - `spatial_smooth`: total neighbor weight in `[0.0, 0.8]` split evenly
///   between left and right bins (`0.44` => `[0.22, 0.56, 0.22]`).
#[must_use]
pub fn condition_spectrum(
    spectrum: &[f32; SPECTRUM_BANDS],
    tilt: f32,
    spatial_smooth: f32,
) -> [f32; SPECTRUM_BANDS] {
    let tilt = finite_or(tilt, DEFAULT_SPECTRUM_TILT).clamp(0.0, 1.5);
    let smooth = finite_or(spatial_smooth, DEFAULT_SPECTRUM_SPATIAL_SMOOTH).clamp(0.0, 0.8);

    let mut tilted = [0.0_f32; SPECTRUM_BANDS];
    let denom = (SPECTRUM_BANDS.saturating_sub(1)).max(1) as f32;
    let base_gain = 1.0 - 0.15 * (tilt / DEFAULT_SPECTRUM_TILT).min(1.0);
    for (i, &mag) in spectrum.iter().enumerate() {
        let t = (i as f32) / denom;
        let gain = base_gain + tilt * t.powf(0.85);
        tilted[i] = (finite_or(mag, 0.0).max(0.0) * gain).clamp(0.0, 1.0);
    }

    if smooth <= f32::EPSILON {
        return tilted;
    }

    let side = smooth * 0.5;
    let center_w = 1.0 - smooth;
    let mut smoothed = [0.0_f32; SPECTRUM_BANDS];
    for i in 0..SPECTRUM_BANDS {
        let left = tilted[i.saturating_sub(1)];
        let center = tilted[i];
        let right = tilted[(i + 1).min(SPECTRUM_BANDS - 1)];
        smoothed[i] = (left * side + center * center_w + right * side).clamp(0.0, 1.0);
    }
    smoothed
}

/// Applies the default perceptual pink-noise tilt compensation and 3-tap
/// spatial smoothing to a 32-band logarithmic spectrum.
#[must_use]
pub fn condition_spectrum_for_vfx(spectrum: &[f32; SPECTRUM_BANDS]) -> [f32; SPECTRUM_BANDS] {
    condition_spectrum(
        spectrum,
        DEFAULT_SPECTRUM_TILT,
        DEFAULT_SPECTRUM_SPATIAL_SMOOTH,
    )
}

/// Critically damped perceptual pitch-to-visual tracker.
///
/// Raw autocorrelation pitch detectors exhibit single-frame octave flips and
/// drop to zero confidence during polyphonic/percussive passages. This tracker:
/// 1. Median-filters voiced pitch candidates over a 5-frame window to reject
///    transient glitches.
/// 2. Guards against low-confidence ±1-octave harmonic flips (`±0.20` in the
///    5-octave normalized pitch domain).
/// 3. Bridges unvoiced/polyphonic passages continuously toward the smoothed
///    spectral centroid so visual hue and vertical tension never stall or snap.
/// 4. Integrates the target through an analytical critically damped 2nd-order
///    spring (`C¹` velocity continuity, zero overshoot).
#[derive(Debug, Clone, Copy)]
pub struct PitchVisualTracker {
    history: [f32; 5],
    history_len: usize,
    history_cursor: usize,
    pitch_anchor: f32,
    value: f32,
    velocity: f32,
}

impl Default for PitchVisualTracker {
    fn default() -> Self {
        Self::new(0.35)
    }
}

impl PitchVisualTracker {
    /// Creates a new tracker resting at `initial` (`0.0..=1.0`).
    #[must_use]
    pub fn new(initial: f32) -> Self {
        let v = initial.clamp(0.0, 1.0);
        Self {
            history: [v; 5],
            history_len: 0,
            history_cursor: 0,
            pitch_anchor: v,
            value: v,
            velocity: 0.0,
        }
    }

    /// Current critically damped melodic pitch value (`0.0..=1.0`).
    #[must_use]
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Advances the tracker by `dt` seconds.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        pitch_hz: f32,
        pitch_confidence: f32,
        smooth_pitch_conf: f32,
        smooth_centroid: f32,
        has_audio_signal: bool,
        dt: f32,
        tau_scale: f32,
    ) -> f32 {
        let dt = dt.clamp(0.001, 0.1);
        let conf = pitch_confidence.clamp(0.0, 1.0);
        if has_audio_signal && conf > 0.25 && pitch_hz.is_finite() && pitch_hz > 20.0 {
            let raw_pitch = normalize_pitch_hz(pitch_hz);
            self.history[self.history_cursor] = raw_pitch;
            self.history_cursor = (self.history_cursor + 1) % self.history.len();
            self.history_len = (self.history_len + 1).min(self.history.len());

            let median = self.median_history();
            let delta = median - self.pitch_anchor;
            // In our 5-octave normalized space (C2..C7), 1 octave == 0.20.
            // Dampen suspected subharmonic/octave flips unless confidence is strong.
            let octave_jump = (delta.abs() - 0.20).abs() < 0.035 && conf < 0.72;
            let guard = if octave_jump { 0.18 } else { 1.0 };
            let anchor_tau = (0.28 * tau_scale).max(0.03);
            let k = (1.0 - (-dt / anchor_tau).exp()) * conf * guard;
            self.pitch_anchor = (self.pitch_anchor + delta * k).clamp(0.0, 1.0);
        }

        // During active playback, continuously bridge voiced pitch anchor with
        // timbral centroid so dense polyphonic or percussive sections glide
        // organically. During pause/silence, hold the last melodic anchor calmly.
        let target = if has_audio_signal {
            let centroid_fallback = (smooth_centroid.clamp(0.0, 1.0) * 0.80 + 0.10).clamp(0.0, 1.0);
            let voiced_weight = (smooth_pitch_conf.clamp(0.0, 1.0) * 1.15).clamp(0.0, 1.0);
            centroid_fallback
                + (self.pitch_anchor - centroid_fallback) * (0.25 + 0.75 * voiced_weight)
        } else {
            self.pitch_anchor
        };

        // Analytical critically damped second-order spring (zero overshoot).
        let smooth_time = (0.42 * tau_scale).max(0.05);
        let omega = 2.0 / smooth_time;
        let x = omega * dt;
        let exp = (-x).exp();
        let diff = self.value - target;
        let temp = (self.velocity + omega * diff) * dt;
        self.velocity = (self.velocity - omega * temp) * exp;
        self.value = (target + (diff + temp) * exp).clamp(0.0, 1.0);
        self.value
    }

    fn median_history(&self) -> f32 {
        let len = self.history_len.max(1);
        let mut buf = [0.0_f32; 5];
        buf[..len].copy_from_slice(&self.history[..len]);
        buf[..len].sort_by(f32::total_cmp);
        buf[len / 2]
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
