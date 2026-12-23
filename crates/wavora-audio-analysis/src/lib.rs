//! Realtime, playback-independent PCM feature extraction.
//!
//! The analyser deliberately has no dependency on the decoder, the audio
//! output backend, or the visual renderer. One feature frame is produced for
//! every interleaved PCM buffer and can be consumed by any visual frontend.

/// Number of logarithmic frequency bands exposed to visual engines.
pub const SPECTRUM_BANDS: usize = 32;

// Keep the central 32 measurements in the established visual-engine order.
const LOW: usize = 4;
const HIGH: usize = 2;
pub const ANALYZER_BANDS: usize = LOW + SPECTRUM_BANDS + HIGH;
/// Center frequencies in Hz, in the same order as [`AudioFeatures::analyzer_levels`].
pub const ANALYZER_FREQUENCIES: [f32; ANALYZER_BANDS] = [
    20.0, 25.0, 31.5, 39.5, 45.0, 55.0, 68.0, 84.0, 103.0, 127.0, 157.0, 193.0, 238.0, 293.0,
    361.0, 445.0, 548.0, 675.0, 832.0, 1_025.0, 1_263.0, 1_556.0, 1_917.0, 2_362.0, 2_910.0,
    3_585.0, 4_417.0, 5_441.0, 6_704.0, 8_258.0, 10_172.0, 11_800.0, 13_100.0, 14_200.0, 15_100.0,
    16_000.0, 17_800.0, 20_000.0,
];

/// A compact description of the sound in one PCM window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioFeatures {
    /// PCM rate in Hz, or zero before the first analysis window.
    pub sample_rate: u32,
    /// Log-normalized root-mean-square amplitude, in the range `0..=1`.
    pub energy: f32,
    /// Linear root-mean-square amplitude before perceptual normalization.
    pub rms: f32,
    /// Maximum absolute sample amplitude in this window.
    pub peak: f32,
    /// Window loudness in dBFS. Silence is clamped to `-120 dBFS`.
    pub loudness_db: f32,
    /// Aggregate low-frequency energy (roughly 45–193 Hz).
    pub bass: f32,
    /// Aggregate mid-frequency energy (roughly 238 Hz–2.4 kHz).
    pub mid: f32,
    /// Aggregate high-frequency energy (roughly 2.9–16 kHz).
    pub treble: f32,
    /// Spectral centre of mass, in hertz.
    pub spectral_centroid_hz: f32,
    /// Strongest sampled spectral frequency, in hertz.
    pub dominant_frequency_hz: f32,
    /// Fundamental-frequency estimate from normalized autocorrelation.
    pub pitch_hz: f32,
    /// Confidence of `pitch_hz`, in the range `0..=1`.
    pub pitch_confidence: f32,
    /// Positive spectral change from the preceding window.
    pub spectral_flux: f32,
    /// Short transient/beat strength, in the range `0..=1`.
    pub onset: f32,
    /// Logarithmic spectrum from 45 Hz to 16 kHz.
    pub spectrum: [f32; SPECTRUM_BANDS],
    /// Measurements below and above the visual spectrum, respectively.
    pub sub_bass: [f32; LOW],
    pub upper_treble: [f32; HIGH],
}

impl AudioFeatures {
    /// All measured bins in [`ANALYZER_FREQUENCIES`] order.
    #[must_use]
    pub fn analyzer_levels(&self) -> [f32; ANALYZER_BANDS] {
        let mut levels = [0.0; ANALYZER_BANDS];
        levels[..LOW].copy_from_slice(&self.sub_bass);
        levels[LOW..LOW + SPECTRUM_BANDS].copy_from_slice(&self.spectrum);
        levels[LOW + SPECTRUM_BANDS..].copy_from_slice(&self.upper_treble);
        levels
    }
}

impl Default for AudioFeatures {
    fn default() -> Self {
        Self {
            sample_rate: 0,
            energy: 0.0,
            rms: 0.0,
            peak: 0.0,
            loudness_db: -120.0,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            spectral_centroid_hz: 0.0,
            dominant_frequency_hz: 0.0,
            pitch_hz: 0.0,
            pitch_confidence: 0.0,
            spectral_flux: 0.0,
            onset: 0.0,
            spectrum: [0.0; SPECTRUM_BANDS],
            sub_bass: [0.0; LOW],
            upper_treble: [0.0; HIGH],
        }
    }
}

/// Configurable DSP thresholds and perceptual scaling for [`Analyzer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerConfig {
    /// Lower dBFS floor mapped to `0.0` energy / spectrum magnitude (default `-78.0`).
    pub db_floor: f32,
    /// Dynamic range in dB mapped to `0.0..=1.0` (default `60.0`).
    pub db_range: f32,
    /// Adaptive spectral-flux threshold multiplier for onset detection (default `1.7`).
    pub onset_flux_multiplier: f32,
    /// Minimum adaptive spectral-flux floor for onset detection (default `0.006`).
    pub onset_flux_floor: f32,
    /// Minimum linear RMS required before running pitch estimation (default `0.008`).
    pub pitch_rms_gate: f32,
    /// Minimum `McLeod` NSDF peak required to report a pitch (default `0.32`).
    pub pitch_nsdf_floor: f32,
    /// Ratio of `global_max` used to select the first key maximum as fundamental (default `0.82`).
    pub pitch_fundamental_ratio: f32,
}

impl Default for AnalyzerConfig {
    fn default() -> Self {
        Self {
            db_floor: -78.0,
            db_range: 60.0,
            onset_flux_multiplier: 1.7,
            onset_flux_floor: 0.006,
            pitch_rms_gate: 0.008,
            pitch_nsdf_floor: 0.32,
            pitch_fundamental_ratio: 0.82,
        }
    }
}

impl AnalyzerConfig {
    /// Returns a sanitized copy with all fields finite and clamped to safe DSP bounds.
    #[must_use]
    pub fn normalized(self) -> Self {
        let d = Self::default();
        let fin = |v: f32, fb: f32| if v.is_finite() { v } else { fb };
        Self {
            db_floor: fin(self.db_floor, d.db_floor).clamp(-120.0, -12.0),
            db_range: fin(self.db_range, d.db_range).clamp(12.0, 120.0),
            onset_flux_multiplier: fin(self.onset_flux_multiplier, d.onset_flux_multiplier)
                .clamp(0.5, 6.0),
            onset_flux_floor: fin(self.onset_flux_floor, d.onset_flux_floor).clamp(0.0005, 0.2),
            pitch_rms_gate: fin(self.pitch_rms_gate, d.pitch_rms_gate).clamp(0.0005, 0.2),
            pitch_nsdf_floor: fin(self.pitch_nsdf_floor, d.pitch_nsdf_floor).clamp(0.1, 0.85),
            pitch_fundamental_ratio: fin(self.pitch_fundamental_ratio, d.pitch_fundamental_ratio)
                .clamp(0.5, 0.99),
        }
    }
}

/// Stateful realtime analyser used by the audio worker.
#[derive(Debug, Clone)]
pub struct Analyzer {
    sample_rate: u32,
    channels: usize,
    config: AnalyzerConfig,
    goertzel_coeffs: [f32; ANALYZER_BANDS],
    hann_window: Vec<f32>,
    channel_energy: Vec<f32>,
    mono: Vec<f32>,
    windowed: Vec<f32>,
    pitch_decimated: Vec<f32>,
    pitch_nsdf: Vec<f32>,
    pitch_key_maxima: Vec<(usize, f32)>,
    previous_spectrum: [f32; SPECTRUM_BANDS],
    flux_average: f32,
    previous_bass: f32,
    previous_energy: f32,
}

impl Analyzer {
    /// Creates an analyser for interleaved PCM with default DSP thresholds.
    #[must_use]
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        Self::with_config(sample_rate, channels, AnalyzerConfig::default())
    }

    /// Creates an analyser for interleaved PCM with an explicit [`AnalyzerConfig`].
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn with_config(sample_rate: u32, channels: usize, config: AnalyzerConfig) -> Self {
        let sr = sample_rate as f32;
        let channels = channels.max(1);
        let mut goertzel_coeffs = [0.0_f32; ANALYZER_BANDS];
        if sr.is_finite() && sr > 0.0 {
            let nyquist = sr * 0.5;
            for (coeff, frequency) in goertzel_coeffs.iter_mut().zip(ANALYZER_FREQUENCIES) {
                if frequency < nyquist * 0.98 {
                    let omega = std::f32::consts::TAU * frequency / sr;
                    *coeff = 2.0 * omega.cos();
                }
            }
        }
        Self {
            sample_rate,
            channels,
            config: config.normalized(),
            goertzel_coeffs,
            hann_window: Vec::new(),
            channel_energy: vec![0.0_f32; channels],
            mono: Vec::new(),
            windowed: Vec::new(),
            pitch_decimated: Vec::new(),
            pitch_nsdf: Vec::new(),
            pitch_key_maxima: Vec::new(),
            previous_spectrum: [0.0; SPECTRUM_BANDS],
            flux_average: 0.02,
            previous_bass: 0.0,
            previous_energy: 0.0,
        }
    }

    /// Returns the active [`AnalyzerConfig`].
    #[must_use]
    pub const fn config(&self) -> AnalyzerConfig {
        self.config
    }

    /// Updates the analyser's DSP configuration without reallocating buffers.
    pub fn set_config(&mut self, config: AnalyzerConfig) {
        self.config = config.normalized();
    }

    /// Clears history used by transient detection, for example after seeking.
    pub fn reset(&mut self) {
        self.previous_spectrum = [0.0; SPECTRUM_BANDS];
        self.flux_average = 0.02;
        self.previous_bass = 0.0;
        self.previous_energy = 0.0;
    }

    /// Analyses one interleaved `f32` PCM buffer.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn analyze(&mut self, samples: &[f32]) -> AudioFeatures {
        if self.sample_rate == 0 {
            return AudioFeatures::default();
        }
        strongest_channel_into(
            samples,
            self.channels,
            &mut self.channel_energy,
            &mut self.mono,
        );
        if self.mono.is_empty() {
            return AudioFeatures::default();
        }

        let mut finite_count = 0_usize;
        let mut square_sum = 0.0_f32;
        let mut peak = 0.0_f32;
        for sample in samples.iter().copied().filter(|sample| sample.is_finite()) {
            finite_count += 1;
            square_sum += sample * sample;
            peak = peak.max(sample.abs());
        }
        if finite_count == 0 {
            return AudioFeatures::default();
        }
        let mean_square = square_sum / finite_count as f32;
        let rms = mean_square.sqrt();
        let loudness_db = if rms <= 0.000_001 {
            -120.0
        } else {
            (20.0 * rms.log10()).max(-120.0)
        };
        let energy = normalize_db(loudness_db, self.config.db_floor, self.config.db_range);
        if self.hann_window.len() != self.mono.len() {
            build_hann_window(self.mono.len(), &mut self.hann_window);
        }
        let levels = goertzel_spectrum(
            &self.mono,
            &self.hann_window,
            &self.goertzel_coeffs,
            self.sample_rate as f32,
            self.config,
            &mut self.windowed,
        );
        let spectrum = std::array::from_fn(|i| levels[LOW + i]);
        let bass = band_average(&spectrum, 0, 8);
        let mid = band_average(&spectrum, 8, 21);
        let treble = band_average(&spectrum, 21, SPECTRUM_BANDS);

        let mut spectral_weight = 0.0;
        let mut spectral_total = 0.0;
        let mut dominant_index = 0;
        let mut dominant_value = 0.0;
        let mut flux = 0.0;
        for (index, (&magnitude, &previous)) in
            spectrum.iter().zip(&self.previous_spectrum).enumerate()
        {
            spectral_weight += ANALYZER_FREQUENCIES[LOW + index] * magnitude;
            spectral_total += magnitude;
            if magnitude > dominant_value {
                dominant_value = magnitude;
                dominant_index = index;
            }
            flux += (magnitude - previous).max(0.0);
        }
        flux /= SPECTRUM_BANDS as f32;
        let spectral_centroid_hz = if spectral_total > f32::EPSILON {
            spectral_weight / spectral_total
        } else {
            0.0
        };
        let dominant_frequency_hz = if dominant_value > 0.015 {
            ANALYZER_FREQUENCIES[LOW + dominant_index]
        } else {
            0.0
        };
        let (pitch_hz, pitch_confidence) = estimate_pitch(
            &self.mono,
            self.sample_rate as f32,
            rms,
            self.config,
            &mut self.pitch_decimated,
            &mut self.pitch_nsdf,
            &mut self.pitch_key_maxima,
        );

        let bass_rise = (bass - self.previous_bass).max(0.0);
        let energy_rise = (energy - self.previous_energy).max(0.0);
        let adaptive_threshold = self.flux_average.mul_add(
            self.config.onset_flux_multiplier,
            self.config.onset_flux_floor,
        );
        let flux_drive = ((flux - adaptive_threshold) / adaptive_threshold.max(0.01)).max(0.0);
        let onset =
            (flux_drive * 0.56 + bass_rise * 1.65 + energy * bass_rise * 0.7 + energy_rise * 0.78)
                .clamp(0.0, 1.0);

        self.previous_spectrum = spectrum;
        self.previous_bass = bass;
        self.previous_energy = energy;
        self.flux_average += (flux - self.flux_average)
            * if flux > self.flux_average {
                0.08
            } else {
                0.025
            };

        AudioFeatures {
            sample_rate: self.sample_rate,
            energy,
            rms,
            peak,
            loudness_db,
            bass,
            mid,
            treble,
            spectral_centroid_hz,
            dominant_frequency_hz,
            pitch_hz,
            pitch_confidence,
            spectral_flux: flux,
            onset,
            spectrum,
            sub_bass: std::array::from_fn(|i| levels[i]),
            upper_treble: std::array::from_fn(|i| levels[LOW + SPECTRUM_BANDS + i]),
        }
    }
}

fn strongest_channel_into(
    samples: &[f32],
    channels: usize,
    channel_energy: &mut Vec<f32>,
    mono: &mut Vec<f32>,
) {
    let channels = channels.max(1);
    channel_energy.resize(channels, 0.0);
    channel_energy.fill(0.0);
    for frame in samples.chunks_exact(channels) {
        for (energy, sample) in channel_energy.iter_mut().zip(frame) {
            if sample.is_finite() {
                *energy += sample * sample;
            }
        }
    }
    let selected = channel_energy
        .iter()
        .enumerate()
        .max_by(|left, right| left.1.total_cmp(right.1))
        .map_or(0, |(index, _)| index);
    mono.clear();
    mono.extend(samples.chunks_exact(channels).map(|frame| {
        let sample = frame[selected];
        if sample.is_finite() { sample } else { 0.0 }
    }));
}

#[allow(clippy::cast_precision_loss)]
fn build_hann_window(len: usize, out: &mut Vec<f32>) {
    out.clear();
    out.reserve(len);
    if len <= 1 {
        out.resize(len, 1.0);
        return;
    }
    let denom = (len - 1) as f32;
    for index in 0..len {
        out.push(0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / denom).cos());
    }
}

#[allow(clippy::cast_precision_loss)]
fn goertzel_spectrum(
    samples: &[f32],
    hann_window: &[f32],
    goertzel_coeffs: &[f32; ANALYZER_BANDS],
    sample_rate: f32,
    config: AnalyzerConfig,
    windowed: &mut Vec<f32>,
) -> [f32; ANALYZER_BANDS] {
    let mut bands = [0.0; ANALYZER_BANDS];
    let frame_count = samples.len() as f32;
    let nyquist = sample_rate * 0.5;
    windowed.clear();
    windowed.extend(
        samples
            .iter()
            .zip(hann_window)
            .map(|(&sample, &window)| sample * window),
    );
    for ((band, frequency), &coefficient) in bands
        .iter_mut()
        .zip(ANALYZER_FREQUENCIES)
        .zip(goertzel_coeffs)
    {
        if frequency >= nyquist * 0.98 {
            continue;
        }
        let mut previous = 0.0_f32;
        let mut before_previous = 0.0_f32;
        for &sample in windowed.iter() {
            let current = coefficient.mul_add(previous, sample) - before_previous;
            before_previous = previous;
            previous = current;
        }
        let power = previous.mul_add(
            previous,
            before_previous * before_previous - coefficient * previous * before_previous,
        );
        let magnitude = power.max(0.0).sqrt() * 2.0 / frame_count;
        *band = normalize_db(
            20.0 * magnitude.max(0.000_001).log10(),
            config.db_floor,
            config.db_range,
        );
    }
    bands
}

fn normalize_db(decibels: f32, db_floor: f32, db_range: f32) -> f32 {
    // Typical mastered music sits at −45…−25 dBFS per band; the default
    // (−78 dB floor, 60 dB range) puts typical material in the upper half
    // and lets peaks hit ~1.0.
    ((decibels - db_floor) / db_range.max(1.0)).clamp(0.0, 1.0)
}

#[allow(clippy::cast_precision_loss)]
fn band_average(spectrum: &[f32; SPECTRUM_BANDS], start: usize, end: usize) -> f32 {
    let slice = &spectrum[start..end];
    slice.iter().sum::<f32>() / slice.len() as f32
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn estimate_pitch(
    samples: &[f32],
    sample_rate: f32,
    rms: f32,
    config: AnalyzerConfig,
    decimated: &mut Vec<f32>,
    nsdf: &mut Vec<f32>,
    key_maxima: &mut Vec<(usize, f32)>,
) -> (f32, f32) {
    if rms < config.pitch_rms_gate || samples.len() < 96 {
        return (0.0, 0.0);
    }
    // Boxcar anti-aliased decimation to ~12 kHz suppresses high-frequency
    // cymbal/overtone aliasing while keeping full C2..C7 (50..2,093 Hz) range.
    let stride = (sample_rate / 12_000.0).ceil().max(1.0) as usize;
    let sample_count = samples.len() / stride;
    if sample_count < 32 {
        return (0.0, 0.0);
    }
    let pitch_sample_rate = sample_rate / stride as f32;
    let min_lag = (pitch_sample_rate / 2_093.0).floor().max(2.0) as usize;
    let max_lag = ((pitch_sample_rate / 50.0).ceil() as usize).min(sample_count / 2);
    if min_lag + 1 >= max_lag {
        return (0.0, 0.0);
    }

    decimated.clear();
    decimated.reserve(sample_count);
    let inv_stride = 1.0 / stride as f32;
    let mut sum = 0.0_f32;
    for chunk in samples.chunks_exact(stride) {
        let avg = chunk.iter().copied().sum::<f32>() * inv_stride;
        decimated.push(avg);
        sum += avg;
    }
    let mean = sum / decimated.len() as f32;
    for sample in decimated.iter_mut() {
        *sample -= mean;
    }

    // McLeod Pitch Method (NSDF): 2 * r(lag) / m(lag) in [-1, 1].
    // Evaluate [lag_start..=lag_end] with 1-sample padding on both sides for
    // local-peak detection and 3-point parabolic sub-sample interpolation.
    let lag_start = min_lag.saturating_sub(1);
    let lag_end = (max_lag + 1).min(sample_count.saturating_sub(2));
    let span = lag_end.saturating_sub(lag_start) + 1;
    nsdf.clear();
    nsdf.resize(span, 0.0);

    for lag in lag_start..=lag_end {
        let mut cross = 0.0_f32;
        let mut energy = 0.0_f32;
        let limit = sample_count - lag;
        for index in 0..limit {
            let left = decimated[index];
            let right = decimated[index + lag];
            cross = left.mul_add(right, cross);
            energy = left.mul_add(left, right.mul_add(right, energy));
        }
        nsdf[lag - lag_start] = if energy > 1e-6 {
            (2.0 * cross / energy).clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }

    // Collect McLeod key maxima (highest peak inside each positive lobe).
    key_maxima.clear();
    let mut in_positive_lobe = false;
    let mut lobe_best_lag = 0_usize;
    let mut lobe_best_val = 0.0_f32;
    for lag in min_lag..=max_lag {
        let idx = lag - lag_start;
        let val = nsdf[idx];
        if val > 0.0 {
            let is_local_peak = val >= nsdf[idx - 1] && val >= nsdf[idx + 1];
            if is_local_peak && (!in_positive_lobe || val > lobe_best_val) {
                in_positive_lobe = true;
                lobe_best_lag = lag;
                lobe_best_val = val;
            }
        } else if in_positive_lobe {
            key_maxima.push((lobe_best_lag, lobe_best_val));
            in_positive_lobe = false;
            lobe_best_val = 0.0;
        }
    }
    if in_positive_lobe {
        key_maxima.push((lobe_best_lag, lobe_best_val));
    }

    let global_max = key_maxima
        .iter()
        .map(|&(_, val)| val)
        .fold(0.0_f32, f32::max);
    if global_max <= config.pitch_nsdf_floor {
        return (0.0, 0.0);
    }

    // First key maximum clearing McLeod's fundamental ratio selects the true
    // fundamental rather than a 2x/3x subharmonic.
    let threshold = global_max * config.pitch_fundamental_ratio;
    let Some(&(best_lag, best_val)) = key_maxima.iter().find(|&&(_, val)| val >= threshold) else {
        return (0.0, 0.0);
    };

    // 3-point parabolic interpolation for sub-sample frequency precision.
    let idx = best_lag - lag_start;
    let y0 = nsdf[idx - 1];
    let y1 = best_val;
    let y2 = nsdf[idx + 1];
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-6 {
        (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let refined_lag = (best_lag as f32 + shift).max(1.0);
    let refined_peak = (y1 - 0.25 * (y0 - y2) * shift).clamp(0.0, 1.0);
    let conf_span = (0.94 - config.pitch_nsdf_floor).max(0.05);
    let confidence = ((refined_peak - config.pitch_nsdf_floor) / conf_span).clamp(0.0, 1.0);
    if confidence <= 0.0 {
        (0.0, 0.0)
    } else {
        (pitch_sample_rate / refined_lag, confidence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_spectrum_covers_the_deck_and_preserves_visual_bins() {
        for (sr, tone, index) in [
            (48_000_u16, 25.0, 1),
            (48_000, 17_800.0, ANALYZER_BANDS - 2),
            (22_050, 445.0, LOW + 11),
        ] {
            let samples: Vec<_> = (0..16_384_u16)
                .map(|i| (std::f32::consts::TAU * tone * f32::from(i) / f32::from(sr)).sin() * 0.2)
                .collect();
            let features = Analyzer::new(u32::from(sr), 1).analyze(&samples);
            let bins = features.analyzer_levels();
            assert_eq!(features.sample_rate, u32::from(sr));
            assert!(bins[index] > 0.65);
            assert_eq!(&bins[LOW..LOW + SPECTRUM_BANDS], &features.spectrum);
            if sr == 22_050 {
                assert!(features.upper_treble.iter().all(|&v| v == 0.0));
            }
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn extracts_frequency_pitch_and_loudness() {
        const SAMPLE_RATE: u32 = 48_000;
        let samples = (0..4_096)
            .map(|index| {
                (std::f32::consts::TAU * 440.0 * index as f32 / SAMPLE_RATE as f32).sin() * 0.5
            })
            .collect::<Vec<_>>();
        let mut analyzer = Analyzer::new(SAMPLE_RATE, 1);
        let features = analyzer.analyze(&samples);

        assert!(features.energy > 0.7);
        assert!((-12.0..=-6.0).contains(&features.loudness_db));
        assert!((400.0..=500.0).contains(&features.dominant_frequency_hz));
        assert!(
            (430.0..=450.0).contains(&features.pitch_hz),
            "features: {features:?}"
        );
        assert!(features.pitch_confidence > 0.8);
        assert!(features.mid > features.bass);
    }

    #[test]
    fn silence_has_no_false_pitch_or_onset() {
        let mut analyzer = Analyzer::new(48_000, 2);
        let features = analyzer.analyze(&vec![0.0; 4_096]);
        assert_eq!(
            features,
            AudioFeatures {
                sample_rate: 48_000,
                ..AudioFeatures::default()
            }
        );
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn stereo_antiphase_does_not_cancel_visual_features() {
        const SAMPLE_RATE: u32 = 48_000;
        let samples = (0..2_048)
            .flat_map(|index| {
                let sample =
                    (std::f32::consts::TAU * 220.0 * index as f32 / SAMPLE_RATE as f32).sin() * 0.4;
                [sample, -sample]
            })
            .collect::<Vec<_>>();
        let features = Analyzer::new(SAMPLE_RATE, 2).analyze(&samples);
        assert!(features.energy > 0.6);
        assert!(
            (210.0..=230.0).contains(&features.pitch_hz),
            "features: {features:?}"
        );
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn detects_a_transient_after_silence() {
        let mut analyzer = Analyzer::new(8_000, 1);
        let _ = analyzer.analyze(&vec![0.0; 2_048]);
        let impulse = (0..2_048)
            .map(|index| {
                if index < 64 {
                    0.9 - index as f32 / 80.0
                } else {
                    0.0
                }
            })
            .collect::<Vec<_>>();
        let features = analyzer.analyze(&impulse);
        assert!(features.onset > 0.25, "features: {features:?}");
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn nsdf_tracks_high_pitch_with_parabolic_precision_under_hf_noise() {
        const SAMPLE_RATE: u32 = 48_000;
        // C6 (1046.5 Hz) fundamental + 2nd harmonic + 14 kHz aliasing-prone overtone.
        let samples = (0..4_096)
            .map(|index| {
                let t = index as f32 / SAMPLE_RATE as f32;
                0.45 * (std::f32::consts::TAU * 1_046.5 * t).sin()
                    + 0.20 * (std::f32::consts::TAU * 2_093.0 * t).sin()
                    + 0.18 * (std::f32::consts::TAU * 14_000.0 * t).sin()
            })
            .collect::<Vec<_>>();
        let features = Analyzer::new(SAMPLE_RATE, 1).analyze(&samples);
        assert!(
            (1_035.0..=1_058.0).contains(&features.pitch_hz),
            "expected accurate ~1046.5 Hz pitch, got {} (conf {})",
            features.pitch_hz,
            features.pitch_confidence
        );
        assert!(features.pitch_confidence > 0.7);
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn analyzer_config_controls_db_scaling_and_clamps_invalid_values() {
        const SAMPLE_RATE: u32 = 48_000;
        let samples = (0..2_048)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.05)
            .collect::<Vec<_>>();
        let wide = Analyzer::with_config(
            SAMPLE_RATE,
            1,
            AnalyzerConfig {
                db_floor: -90.0,
                db_range: 60.0,
                ..AnalyzerConfig::default()
            },
        )
        .analyze(&samples);
        let narrow = Analyzer::with_config(
            SAMPLE_RATE,
            1,
            AnalyzerConfig {
                db_floor: -40.0,
                db_range: 40.0,
                ..AnalyzerConfig::default()
            },
        )
        .analyze(&samples);
        assert!(
            wide.energy > narrow.energy + 0.3,
            "wider dB floor should raise normalized energy: wide={} narrow={}",
            wide.energy,
            narrow.energy
        );

        let sanitized = AnalyzerConfig {
            db_floor: f32::NAN,
            db_range: -5.0,
            onset_flux_multiplier: f32::INFINITY,
            ..AnalyzerConfig::default()
        }
        .normalized();
        assert_eq!(sanitized.db_floor, AnalyzerConfig::default().db_floor);
        assert_eq!(sanitized.db_range, 12.0);
        assert_eq!(
            sanitized.onset_flux_multiplier,
            AnalyzerConfig::default().onset_flux_multiplier
        );
    }
}
