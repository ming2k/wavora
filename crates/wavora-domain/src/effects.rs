//! Audio effects and 15-band graphic equalizer domain models.
//!
//! Pure, serialization-friendly value types shared by `wavora-media` (DSP
//! processing), `wavora-app` (state & config persistence), and `wavora-ui`
//! (controls). No audio backend or UI dependencies belong here.

use serde::{Deserialize, Serialize};

/// Fifteen two-thirds-octave bands, with 1 kHz at index eight.
pub const EQ_BAND_COUNT: usize = 15;
pub const EQ_BAND_OCTAVES: f32 = 2.0 / 3.0;

/// Centers in Hz, rounded only to f32 precision. Labels use nominal values.
pub const EQ_BAND_FREQUENCIES: [f32; EQ_BAND_COUNT] = [
    24.803_14, 39.372_833, 62.5, 99.212_56, 157.490_13, 250.0, 396.850_25, 629.960_5, 1_000.0,
    1_587.401, 2_519.842, 4_000.0, 6_349.604, 10_079.368, 16_000.0,
];

pub const EQ_BAND_LABELS: [&str; EQ_BAND_COUNT] = [
    "25", "40", "63", "100", "160", "250", "400", "630", "1k", "1.6k", "2.5k", "4k", "6.3k", "10k",
    "16k",
];

/// Interpolate octave-spaced tone controls in dB. Express offsets in thirds
/// of an octave to keep shared centers exact. Hold the lowest control below
/// 31.25 Hz. Factory profiles and imported curves use the same mapping.
const fn from_octaves(anchors: [f32; 10]) -> [f32; EQ_BAND_COUNT] {
    let mut gains = [0.0; EQ_BAND_COUNT];
    let mut i: usize = 0;
    while i < EQ_BAND_COUNT {
        let thirds = (2 * i).saturating_sub(1);
        let low = thirds / 3;
        let high = thirds.div_ceil(3);
        gains[i] =
            anchors[low] + (anchors[high] - anchors[low]) * [0.0, 1.0, 2.0][thirds % 3] / 3.0;
        i += 1;
    }
    gains
}

fn read_bands<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<[f32; EQ_BAND_COUNT], D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Bands {
        Current([f32; EQ_BAND_COUNT]),
        Octaves([f32; 10]),
    }
    Ok(match Bands::deserialize(deserializer)? {
        Bands::Current(gains) => gains,
        Bands::Octaves(gains) => from_octaves(gains.map(sanitize_gain)),
    })
}

/// Minimum per-band and preamp gain in decibels.
pub const EQ_MIN_GAIN_DB: f32 = -12.0;

/// Maximum per-band and preamp gain in decibels.
pub const EQ_MAX_GAIN_DB: f32 = 12.0;

/// Minimum stereo width multiplier (`0.0` = mono).
pub const MIN_STEREO_WIDTH: f32 = 0.0;

/// Neutral stereo width multiplier (`1.0` = original stereo image).
pub const DEFAULT_STEREO_WIDTH: f32 = 1.0;

/// Maximum stereo width multiplier (`2.0` = widened soundstage).
pub const MAX_STEREO_WIDTH: f32 = 2.0;

const GAIN_EPSILON: f32 = 0.05;
const WIDTH_EPSILON: f32 = 0.005;

/// Built-in equalizer tone profiles plus user-customized curves.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum EqualizerPreset {
    #[default]
    Flat,
    BassBoost,
    Vocal,
    Electronic,
    Acoustic,
    Rock,
    Classical,
    LateNight,
    Custom,
}

impl EqualizerPreset {
    /// All selectable built-in presets in UI display order (excludes `Custom`).
    pub const BUILTIN: [Self; 8] = [
        Self::Flat,
        Self::BassBoost,
        Self::Vocal,
        Self::Electronic,
        Self::Acoustic,
        Self::Rock,
        Self::Classical,
        Self::LateNight,
    ];

    /// Target 15-band gain curve in dB for each built-in preset.
    ///
    /// Curves are voiced conservatively so they remain musical across both
    /// headphones and near-field speakers without excessive phase/headroom cost.
    #[must_use]
    pub const fn gains_db(self) -> [f32; EQ_BAND_COUNT] {
        from_octaves(match self {
            Self::Flat | Self::Custom => [0.0; 10],
            Self::BassBoost => [5.5, 4.5, 3.0, 1.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0],
            Self::Vocal => [-2.0, -1.5, -0.5, 1.5, 3.0, 3.5, 2.5, 1.0, 0.0, -1.0],
            Self::Electronic => [4.5, 3.5, 1.5, -0.5, -1.0, 0.5, 1.5, 2.5, 3.5, 4.0],
            Self::Acoustic => [1.5, 1.0, 0.5, 0.5, 1.0, 1.0, 1.5, 2.0, 2.5, 2.0],
            Self::Rock => [3.5, 2.5, 1.0, -1.0, -1.5, 0.5, 2.0, 3.0, 3.0, 2.5],
            Self::Classical => [2.0, 1.5, 0.5, 0.0, 0.0, 0.0, -0.5, 1.0, 2.0, 2.5],
            Self::LateNight => [-3.5, -2.0, 0.5, 1.5, 2.0, 1.5, 0.5, -1.0, -2.5, -3.5],
        })
    }

    /// Fixed input trim for newly applied profiles. Leave headroom for
    /// overlapping peaks across common playback rates. Saved trims stay intact.
    #[must_use]
    pub const fn recommended_preamp_db(self) -> f32 {
        match self {
            Self::Flat | Self::Custom => 0.0,
            Self::BassBoost => -8.0,
            Self::Vocal => -5.5,
            Self::Electronic => -6.5,
            Self::Acoustic | Self::Classical => -4.0,
            Self::Rock => -5.0,
            Self::LateNight => -3.0,
        }
    }

    /// Matches a band gain array against built-in presets, falling back to
    /// [`Self::Custom`] when no built-in curve matches within tolerance.
    #[must_use]
    pub fn detect(bands_db: &[f32; EQ_BAND_COUNT]) -> Self {
        for preset in Self::BUILTIN {
            let target = preset.gains_db();
            if bands_db
                .iter()
                .zip(target)
                .all(|(actual, expected)| (*actual - expected).abs() <= GAIN_EPSILON)
            {
                return preset;
            }
        }
        Self::Custom
    }
}

/// 15-band graphic equalizer parameters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EqualizerSettings {
    /// Active preset label; stays synchronized with `bands_db`.
    pub preset: EqualizerPreset,
    /// Input gain adjustment before the filter bank, in dB (`-12.0..=12.0`).
    pub preamp_db: f32,
    /// Per-band gain in dB (`-12.0..=12.0`), indexed by [`EQ_BAND_FREQUENCIES`].
    #[serde(deserialize_with = "read_bands")]
    pub bands_db: [f32; EQ_BAND_COUNT],
}

impl Default for EqualizerSettings {
    fn default() -> Self {
        Self {
            preset: EqualizerPreset::Flat,
            preamp_db: 0.0,
            bands_db: [0.0; EQ_BAND_COUNT],
        }
    }
}

impl EqualizerSettings {
    /// Creates settings initialized from a built-in preset.
    #[must_use]
    pub const fn from_preset(preset: EqualizerPreset) -> Self {
        Self {
            preset,
            preamp_db: preset.recommended_preamp_db(),
            bands_db: preset.gains_db(),
        }
    }

    /// Clamps finite gains into `[EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB]`, replaces
    /// non-finite values with `0.0`, and preserves `Custom` without
    /// auto-promoting manual curves to built-in presets.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.preamp_db = sanitize_gain(self.preamp_db);
        for gain in &mut self.bands_db {
            *gain = sanitize_gain(*gain);
        }
        if self.preset != EqualizerPreset::Custom {
            let target = self.preset.gains_db();
            let matches_preset = self
                .bands_db
                .iter()
                .zip(target)
                .all(|(actual, expected)| (*actual - expected).abs() <= GAIN_EPSILON);
            if !matches_preset {
                self.preset = EqualizerPreset::Custom;
            }
        }
        self
    }

    /// Returns `true` when both preamp and all 15 bands are effectively 0 dB.
    #[must_use]
    pub fn is_flat(&self) -> bool {
        self.preamp_db.abs() <= GAIN_EPSILON
            && self.bands_db.iter().all(|gain| gain.abs() <= GAIN_EPSILON)
    }

    /// Applies a preset's curve and recommended preamp gain.
    pub fn apply_preset(&mut self, preset: EqualizerPreset) {
        if preset == EqualizerPreset::Custom {
            self.preset = EqualizerPreset::Custom;
            return;
        }
        self.bands_db = preset.gains_db();
        self.preamp_db = preset.recommended_preamp_db();
        self.preset = preset;
    }

    /// Updates one band gain in dB and marks the curve as custom so manual
    /// fader drags never unexpectedly highlight a built-in preset.
    pub fn set_band(&mut self, band: usize, gain_db: f32) {
        if let Some(slot) = self.bands_db.get_mut(band) {
            *slot = sanitize_gain(gain_db);
            self.preset = EqualizerPreset::Custom;
        }
    }

    /// Updates the preamp gain in dB.
    pub fn set_preamp(&mut self, preamp_db: f32) {
        self.preamp_db = sanitize_gain(preamp_db);
    }
}

/// Top-level real-time audio effects configuration.
///
/// Designed as a composable container so future DSP stages (parametric EQ,
/// crossfeed, `ReplayGain`, dynamics) can be added without breaking existing
/// config files.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioEffects {
    /// Master enable switch. When `false`, the entire DSP chain is bypassed
    /// with bit-transparent passthrough.
    pub enabled: bool,
    /// 15-band graphic equalizer settings.
    pub equalizer: EqualizerSettings,
    /// Mid/Side stereo width multiplier (`0.0` = mono, `1.0` = neutral, `2.0` = wide).
    pub stereo_width: f32,
    /// Transparent soft-knee peak limiter above `-0.9 dBFS` to prevent digital
    /// clipping when EQ bands are boosted.
    pub limiter: bool,
}

impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            enabled: false,
            equalizer: EqualizerSettings::default(),
            stereo_width: DEFAULT_STEREO_WIDTH,
            limiter: true,
        }
    }
}

impl AudioEffects {
    /// Sanitizes and clamps every field into its valid domain range.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.equalizer = self.equalizer.normalized();
        self.stereo_width = if self.stereo_width.is_finite() {
            self.stereo_width.clamp(MIN_STEREO_WIDTH, MAX_STEREO_WIDTH)
        } else {
            DEFAULT_STEREO_WIDTH
        };
        self
    }

    /// Returns `true` when DSP processing will actually alter the signal.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && (!self.equalizer.is_flat() || !self.is_stereo_width_neutral())
    }

    /// Returns `true` when the DSP chain can skip all sample processing.
    #[must_use]
    pub fn is_bypassed(&self) -> bool {
        !self.enabled || (self.equalizer.is_flat() && self.is_stereo_width_neutral())
    }

    /// Returns `true` when stereo width is effectively neutral (`1.0`).
    #[must_use]
    pub fn is_stereo_width_neutral(&self) -> bool {
        (self.stereo_width - DEFAULT_STEREO_WIDTH).abs() <= WIDTH_EPSILON
    }
}

fn sanitize_gain(gain_db: f32) -> f32 {
    if gain_db.is_finite() {
        gain_db.clamp(EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_effects_are_bypassed_and_flat() {
        let fx = AudioEffects::default();
        assert!(!fx.enabled);
        assert!(fx.is_bypassed());
        assert!(!fx.is_active());
        assert!(fx.equalizer.is_flat());
        assert!(fx.is_stereo_width_neutral());
        assert!(fx.limiter);
    }

    #[test]
    fn preset_round_trip_and_custom_detection() {
        let mut eq = EqualizerSettings::default();
        for preset in EqualizerPreset::BUILTIN {
            eq.apply_preset(preset);
            assert_eq!(eq.preset, preset);
            assert_eq!(EqualizerPreset::detect(&eq.bands_db), preset);
        }

        eq.apply_preset(EqualizerPreset::BassBoost);
        eq.set_band(4, 5.0);
        assert_eq!(eq.preset, EqualizerPreset::Custom);
        // Dragging the band back to its original preset value must stay Custom
        // rather than unexpectedly lighting up a built-in preset.
        eq.set_band(4, EqualizerPreset::BassBoost.gains_db()[4]);
        assert_eq!(eq.preset, EqualizerPreset::Custom);
        assert_eq!(eq.normalized().preset, EqualizerPreset::Custom);
    }

    #[test]
    fn normalize_clamps_and_sanitizes_non_finite_values() {
        let fx = AudioEffects {
            enabled: true,
            equalizer: EqualizerSettings {
                preset: EqualizerPreset::Flat,
                preamp_db: f32::NAN,
                bands_db: {
                    let mut gains = [0.0; EQ_BAND_COUNT];
                    gains[..4].copy_from_slice(&[99.0, -99.0, f32::INFINITY, f32::NEG_INFINITY]);
                    gains
                },
            },
            stereo_width: 5.0,
            limiter: true,
        }
        .normalized();

        assert_eq!(fx.equalizer.preamp_db, 0.0);
        assert_eq!(fx.equalizer.bands_db[0], EQ_MAX_GAIN_DB);
        assert_eq!(fx.equalizer.bands_db[1], EQ_MIN_GAIN_DB);
        assert_eq!(fx.equalizer.bands_db[2], 0.0);
        assert_eq!(fx.equalizer.bands_db[3], 0.0);
        assert_eq!(fx.equalizer.preset, EqualizerPreset::Custom);
        assert_eq!(fx.stereo_width, MAX_STEREO_WIDTH);
    }

    #[test]
    fn enabled_flat_with_neutral_width_still_bypasses() {
        let fx = AudioEffects {
            enabled: true,
            ..AudioEffects::default()
        };
        assert!(fx.is_bypassed());
        assert!(!fx.is_active());

        let widened = AudioEffects {
            enabled: true,
            stereo_width: 1.4,
            ..AudioEffects::default()
        };
        assert!(!widened.is_bypassed());
        assert!(widened.is_active());
    }

    #[test]
    fn from_preset_and_set_preamp_behave_consistently() {
        let mut eq = EqualizerSettings::from_preset(EqualizerPreset::Electronic);
        assert_eq!(eq.preset, EqualizerPreset::Electronic);
        assert_eq!(eq.bands_db, EqualizerPreset::Electronic.gains_db());
        assert_eq!(
            eq.preamp_db,
            EqualizerPreset::Electronic.recommended_preamp_db()
        );
        eq.set_preamp(20.0);
        assert_eq!(eq.preamp_db, EQ_MAX_GAIN_DB);
        eq.set_preamp(f32::NAN);
        assert_eq!(eq.preamp_db, 0.0);
    }
}
