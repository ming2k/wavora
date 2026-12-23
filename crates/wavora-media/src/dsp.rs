//! Real-time, pure Safe Rust audio DSP chain for Wavora.
//!
//! Operates in-place on interleaved `f32` PCM buffers between [`crate::TimeStretcher`]
//! and [`wavora_audio_analysis::Analyzer`] / `GStreamer` `appsrc`.
//!
//! Signal flow:
//! `Preamp` -> `15-Band Biquad Graphic EQ (f64 DF-II Transposed)` -> `Mid/Side Stereo Width` -> `Soft-Knee Limiter`
//!
//! All parameter changes are smoothly slewed in small control blocks so
//! dragging sliders or toggling bypass never introduces audible clicks or
//! unstable filter poles.

use std::f64::consts::{LN_2, TAU};
use wavora_domain::{
    AudioEffects, DEFAULT_STEREO_WIDTH, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES, EQ_BAND_OCTAVES,
    EqualizerSettings,
};

/// Number of interleaved frames processed per parameter-smoothing update
/// (~1.45 ms at 44.1 kHz).
const CONTROL_BLOCK_FRAMES: usize = 64;

/// Exponential smoothing time constant in seconds for click-free parameter changes.
const SMOOTHING_TAU_SECS: f64 = 0.015;

/// Threshold below which a smoothed parameter snaps to its target.
const SNAP_EPSILON: f64 = 1e-3;

/// Gain threshold (dB) below which a biquad band is treated as unity bypass.
const UNITY_GAIN_DB: f64 = 1e-3;

/// Soft-knee limiter onset threshold (~`-0.92 dBFS`). Signals below this
/// amplitude pass through bit-transparently.
const LIMITER_THRESHOLD: f32 = 0.90;

/// Maximum ceiling for the soft-knee limiter.
const LIMITER_CEILING: f32 = 0.999;

/// Normalized second-order IIR biquad coefficients (`a0 = 1`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    bypass: bool,
}

impl BiquadCoeffs {
    const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
        bypass: true,
    };

    /// Computes RBJ Audio EQ Cookbook coefficients for band `index`.
    fn for_band(index: usize, sample_rate: f64, gain_db: f64) -> Self {
        if gain_db.abs() < UNITY_GAIN_DB || !gain_db.is_finite() {
            return Self::IDENTITY;
        }
        let freq = f64::from(EQ_BAND_FREQUENCIES[index]);
        // Guard against instability near or above Nyquist (e.g. 16 kHz on 22.05 kHz files).
        if !sample_rate.is_finite() || sample_rate <= 0.0 || freq >= sample_rate * 0.49 {
            return Self::IDENTITY;
        }

        let w0 = TAU * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let a = 10.0_f64.powf(gain_db / 40.0);

        // RBJ octave bandwidth compensation. Limit warping near Nyquist
        // so a final narrow high band cannot turn into a broadband boost.
        let warp = (w0 / sin_w0).min(3.0);
        let alpha = sin_w0 * (LN_2 * 0.5 * f64::from(EQ_BAND_OCTAVES) * warp).sinh();
        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        Self::normalize(b0, b1, b2, a0, a1, a2)
    }

    fn normalize(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        if !a0.is_finite() || a0.abs() < 1e-12 {
            return Self::IDENTITY;
        }
        let inv = 1.0 / a0;
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
            bypass: false,
        }
    }

    /// Evaluates the exact magnitude response `|H(e^{jω})|` at `freq_hz`.
    fn magnitude_at(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        if self.bypass {
            return 1.0;
        }
        let w = TAU * freq_hz / sample_rate;
        let cos1 = w.cos();
        let sin1 = w.sin();
        let cos2 = (2.0 * w).cos();
        let sin2 = (2.0 * w).sin();

        let num_re = self.b0 + self.b1 * cos1 + self.b2 * cos2;
        let num_im = -self.b1 * sin1 - self.b2 * sin2;
        let den_re = 1.0 + self.a1 * cos1 + self.a2 * cos2;
        let den_im = -self.a1 * sin1 - self.a2 * sin2;

        let num_sq = num_re * num_re + num_im * num_im;
        let den_sq = (den_re * den_re + den_im * den_im).max(1e-24);
        (num_sq / den_sq).sqrt()
    }
}

/// Per-channel Direct Form II Transposed delay state.
#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn tick(&mut self, x: f64, c: &BiquadCoeffs) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    /// Flushes subnormal (denormal) delay values to zero to prevent x86/ARM
    /// floating-point microcode stalls during silent passages.
    #[inline]
    fn flush_denormals(&mut self) {
        const DENORMAL_FLOOR: f64 = 1e-24;
        if self.z1.abs() < DENORMAL_FLOOR {
            self.z1 = 0.0;
        }
        if self.z2.abs() < DENORMAL_FLOOR {
            self.z2 = 0.0;
        }
    }
}

/// Stateful real-time audio effects processor for interleaved `f32` PCM streams.
pub struct DspChain {
    sample_rate: f64,
    channels: usize,
    target: AudioEffects,
    // Smoothed effective parameters (neutral when `target.enabled == false`).
    current_preamp_db: f64,
    current_bands_db: [f64; EQ_BAND_COUNT],
    current_stereo_width: f64,
    // Cached biquad coefficients and per-channel states (`[band][channel]`).
    coeffs: [BiquadCoeffs; EQ_BAND_COUNT],
    states: Vec<[BiquadState; EQ_BAND_COUNT]>,
    // Precomputed per-control-block exponential smoothing factor.
    block_alpha: f64,
    settled_bypass: bool,
}

impl DspChain {
    /// Creates a new DSP chain for `sample_rate` Hz and `channels` interleaved
    /// channels, initialized to `initial_effects` without ramp-in lag.
    #[must_use]
    pub fn new(sample_rate: u32, channels: usize, initial_effects: AudioEffects) -> Self {
        let channels = channels.max(1);
        let sr = f64::from(sample_rate.max(8_000));
        let target = initial_effects.normalized();
        let (preamp_db, bands_db, stereo_width) = effective_targets(&target);

        let mut coeffs = [BiquadCoeffs::IDENTITY; EQ_BAND_COUNT];
        for (i, coeff) in coeffs.iter_mut().enumerate() {
            *coeff = BiquadCoeffs::for_band(i, sr, bands_db[i]);
        }

        #[allow(clippy::cast_precision_loss)]
        let block_secs = (CONTROL_BLOCK_FRAMES as f64) / sr;
        let block_alpha = 1.0 - (-block_secs / SMOOTHING_TAU_SECS).exp();

        let settled_bypass = target.is_bypassed();

        Self {
            sample_rate: sr,
            channels,
            target,
            current_preamp_db: preamp_db,
            current_bands_db: bands_db,
            current_stereo_width: stereo_width,
            coeffs,
            states: vec![[BiquadState::default(); EQ_BAND_COUNT]; channels],
            block_alpha,
            settled_bypass,
        }
    }

    /// Updates target audio effects parameters. Changes are smoothly slewed
    /// during subsequent [`Self::process`] calls.
    pub fn set_effects(&mut self, effects: AudioEffects) {
        self.target = effects.normalized();
        if !self.target.is_bypassed() {
            self.settled_bypass = false;
        }
    }

    /// Clears all internal filter delay lines (called on seek or stream reset).
    pub fn reset(&mut self) {
        for channel_states in &mut self.states {
            for state in channel_states.iter_mut() {
                *state = BiquadState::default();
            }
        }
        let (preamp_db, bands_db, stereo_width) = effective_targets(&self.target);
        self.current_preamp_db = preamp_db;
        self.current_bands_db = bands_db;
        self.current_stereo_width = stereo_width;
        for (i, coeff) in self.coeffs.iter_mut().enumerate() {
            *coeff = BiquadCoeffs::for_band(i, self.sample_rate, self.current_bands_db[i]);
        }
        self.settled_bypass = self.target.is_bypassed();
    }

    /// Processes an interleaved `f32` PCM buffer in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        if samples.is_empty() || self.settled_bypass {
            return;
        }
        let channels = self.channels;
        let block_samples = CONTROL_BLOCK_FRAMES.saturating_mul(channels);
        let mut offset = 0;

        while offset < samples.len() {
            let end = (offset + block_samples).min(samples.len());
            let complete_len = (end - offset) - ((end - offset) % channels);
            if complete_len == 0 {
                break;
            }
            let block = &mut samples[offset..offset + complete_len];

            self.advance_smoothing();
            if self.settled_bypass {
                break;
            }

            self.process_block(block);
            offset += complete_len;
        }
    }

    /// Computes the composite equalizer magnitude response in dB at `freq_hz`
    /// (including preamp), useful for UI response curves and verification.
    #[must_use]
    pub fn magnitude_response_db(freq_hz: f32, sample_rate: u32, eq: &EqualizerSettings) -> f32 {
        Self::response_db(sample_rate, eq)(freq_hz)
    }

    /// Prepare the filter bank once for a complete response plot or sweep.
    pub fn response_db(sample_rate: u32, eq: &EqualizerSettings) -> impl Fn(f32) -> f32 + use<> {
        let sr = f64::from(sample_rate.max(8_000));
        let filters: [_; EQ_BAND_COUNT] =
            std::array::from_fn(|i| BiquadCoeffs::for_band(i, sr, f64::from(eq.bands_db[i])));
        let preamp = eq.preamp_db;
        move |freq_hz| {
            let mag = filters
                .iter()
                .map(|filter| filter.magnitude_at(f64::from(freq_hz), sr))
                .product::<f64>();
            #[allow(clippy::cast_possible_truncation)]
            {
                preamp + (20.0 * mag.max(1e-12).log10()) as f32
            }
        }
    }

    fn advance_smoothing(&mut self) {
        let (target_preamp, target_bands, target_width) = effective_targets(&self.target);
        let alpha = self.block_alpha;

        self.current_preamp_db = slew(self.current_preamp_db, target_preamp, alpha);
        self.current_stereo_width = slew(self.current_stereo_width, target_width, alpha);

        for i in 0..EQ_BAND_COUNT {
            let prev = self.current_bands_db[i];
            let next = slew(prev, target_bands[i], alpha);
            if (next - prev).abs() > 1e-6 {
                self.current_bands_db[i] = next;
                self.coeffs[i] = BiquadCoeffs::for_band(i, self.sample_rate, next);
            }
        }

        if self.target.is_bypassed()
            && self.current_preamp_db.abs() < SNAP_EPSILON
            && (self.current_stereo_width - f64::from(DEFAULT_STEREO_WIDTH)).abs() < SNAP_EPSILON
            && self.current_bands_db.iter().all(|g| g.abs() < SNAP_EPSILON)
        {
            // Fully settled to neutral: clear delay lines and engage zero-cost bypass.
            self.current_preamp_db = 0.0;
            self.current_stereo_width = f64::from(DEFAULT_STEREO_WIDTH);
            self.current_bands_db = [0.0; EQ_BAND_COUNT];
            self.coeffs = [BiquadCoeffs::IDENTITY; EQ_BAND_COUNT];
            for channel_states in &mut self.states {
                for state in channel_states.iter_mut() {
                    *state = BiquadState::default();
                }
            }
            self.settled_bypass = true;
        }
    }

    fn process_block(&mut self, block: &mut [f32]) {
        let channels = self.channels;
        let preamp_lin = if self.current_preamp_db.abs() < UNITY_GAIN_DB {
            1.0_f64
        } else {
            10.0_f64.powf(self.current_preamp_db / 20.0)
        };
        let apply_preamp = (preamp_lin - 1.0).abs() > 1e-6;
        let any_eq_active = self.coeffs.iter().any(|c| !c.bypass);
        let apply_width = channels == 2
            && (self.current_stereo_width - f64::from(DEFAULT_STEREO_WIDTH)).abs() > 1e-4;
        let width = self.current_stereo_width;
        let apply_limiter = self.target.limiter;

        for frame in block.chunks_exact_mut(channels) {
            // 1. Preamp + 15-band biquad EQ per channel.
            if apply_preamp || any_eq_active {
                for (ch, sample) in frame.iter_mut().enumerate() {
                    let mut x = f64::from(*sample);
                    if apply_preamp {
                        x *= preamp_lin;
                    }
                    if any_eq_active {
                        let ch_states = &mut self.states[ch];
                        for band in 0..EQ_BAND_COUNT {
                            let c = &self.coeffs[band];
                            if !c.bypass {
                                x = ch_states[band].tick(x, c);
                            }
                        }
                    }
                    #[allow(clippy::cast_possible_truncation)]
                    {
                        *sample = x as f32;
                    }
                }
            }

            // 2. Mid/Side stereo width (2-channel stereo only).
            if apply_width {
                let left = f64::from(frame[0]);
                let right = f64::from(frame[1]);
                let mid = f64::midpoint(left, right);
                let side = 0.5 * (left - right) * width;
                #[allow(clippy::cast_possible_truncation)]
                {
                    frame[0] = (mid + side) as f32;
                    frame[1] = (mid - side) as f32;
                }
            }

            // 3. Transparent soft-knee peak limiter.
            if apply_limiter {
                for sample in frame.iter_mut() {
                    *sample = soft_limit(*sample);
                }
            }
        }

        if any_eq_active {
            for channel_states in &mut self.states {
                for state in channel_states.iter_mut() {
                    state.flush_denormals();
                }
            }
        }
    }
}

fn effective_targets(effects: &AudioEffects) -> (f64, [f64; EQ_BAND_COUNT], f64) {
    if !effects.enabled {
        return (0.0, [0.0; EQ_BAND_COUNT], f64::from(DEFAULT_STEREO_WIDTH));
    }
    let mut bands = [0.0; EQ_BAND_COUNT];
    for (dst, &src) in bands.iter_mut().zip(&effects.equalizer.bands_db) {
        *dst = f64::from(src);
    }
    (
        f64::from(effects.equalizer.preamp_db),
        bands,
        f64::from(effects.stereo_width),
    )
}

#[inline]
fn slew(current: f64, target: f64, alpha: f64) -> f64 {
    let diff = target - current;
    if diff.abs() <= SNAP_EPSILON {
        target
    } else {
        current + diff * alpha
    }
}

#[inline]
fn soft_limit(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    let abs = sample.abs();
    if abs <= LIMITER_THRESHOLD {
        return sample;
    }
    let headroom = LIMITER_CEILING - LIMITER_THRESHOLD;
    let compressed = LIMITER_THRESHOLD + headroom * ((abs - LIMITER_THRESHOLD) / headroom).tanh();
    compressed.copysign(sample)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU as F32_TAU;

    fn sine_buffer(sample_rate: u32, freq_hz: f32, frames: usize, amp: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            #[allow(clippy::cast_precision_loss)]
            let s = amp * (F32_TAU * freq_hz * (i as f32) / (sample_rate as f32)).sin();
            out.push(s);
            out.push(s);
        }
        out
    }

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let sum_sq: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        {
            (sum_sq / samples.len() as f64).sqrt() as f32
        }
    }

    #[test]
    fn bypass_is_bit_transparent() {
        let mut dsp = DspChain::new(48_000, 2, AudioEffects::default());
        let original = sine_buffer(48_000, 1_000.0, 2_048, 0.5);
        let mut processed = original.clone();
        dsp.process(&mut processed);
        assert_eq!(processed, original);
    }

    #[test]
    fn centers_track_gain_and_unavailable_bands_bypass() {
        for sr in [8_000, 22_050, 32_000, 44_100, 48_000, 96_000, 192_000] {
            for (band, hz) in EQ_BAND_FREQUENCIES.into_iter().enumerate() {
                for gain in [-12.0, 12.0] {
                    let mut eq = EqualizerSettings::default();
                    eq.set_band(band, gain);
                    let actual = DspChain::magnitude_response_db(hz, sr, &eq);
                    let expected = if f64::from(hz) >= f64::from(sr) * 0.49 {
                        0.0
                    } else {
                        gain
                    };
                    assert!(
                        (actual - expected).abs() < 0.01,
                        "{hz} Hz at {sr}: {actual}"
                    );
                }
            }
        }
    }

    #[test]
    fn builtins_allow_headroom_for_filter_overlap() {
        for preset in wavora_domain::EqualizerPreset::BUILTIN {
            let eq = EqualizerSettings::from_preset(preset);
            for sr in [8_000, 22_050, 32_000, 44_100, 48_000, 96_000, 192_000] {
                let response = DspChain::response_db(sr, &eq);
                for step in 0..=600_u16 {
                    let hz = 20.0 * (f32::from(step) / 60.0).exp2();
                    if f64::from(hz) >= f64::from(sr) * 0.5 {
                        break;
                    }
                    let gain = response(hz);
                    assert!(gain <= 0.01, "{preset:?} at {sr}: {gain} dB at {hz} Hz");
                }
            }
        }
    }

    #[test]
    fn peaking_band_boosts_target_frequency_accurately() {
        let mut fx = AudioEffects {
            enabled: true,
            limiter: false,
            ..AudioEffects::default()
        };
        // Band 8 is 1_000 Hz.
        fx.equalizer.set_band(8, 6.0);
        let mut dsp = DspChain::new(48_000, 2, fx);

        let mut buf_1k = sine_buffer(48_000, 1_000.0, 4_096, 0.25);
        let in_rms = rms(&buf_1k[2_048..]);
        dsp.process(&mut buf_1k);
        let out_rms = rms(&buf_1k[2_048..]);
        let gain_db = 20.0 * (out_rms / in_rms).log10();
        assert!(
            (gain_db - 6.0).abs() < 0.3,
            "expected ~+6.0 dB at 1 kHz, got {gain_db:.2} dB"
        );

        // Far-away band (62.5 Hz) should remain near 0 dB.
        dsp.reset();
        let mut buf_low = sine_buffer(48_000, 62.5, 4_096, 0.25);
        let low_in = rms(&buf_low[2_048..]);
        dsp.process(&mut buf_low);
        let low_out = rms(&buf_low[2_048..]);
        let low_db = 20.0 * (low_out / low_in).log10();
        assert!(
            low_db.abs() < 0.3,
            "expected ~0 dB at 62.5 Hz, got {low_db:.2} dB"
        );
    }

    #[test]
    fn peaking_band_cuts_target_frequency_accurately() {
        let mut fx = AudioEffects {
            enabled: true,
            limiter: false,
            ..AudioEffects::default()
        };
        // Band 5 is 250 Hz.
        fx.equalizer.set_band(5, -6.0);
        let mut dsp = DspChain::new(48_000, 2, fx);

        let mut buf = sine_buffer(48_000, 250.0, 8_192, 0.25);
        let in_rms = rms(&buf[4_096..]);
        dsp.process(&mut buf);
        let out_rms = rms(&buf[4_096..]);
        let gain_db = 20.0 * (out_rms / in_rms).log10();
        assert!(
            (gain_db + 6.0).abs() < 0.35,
            "expected ~-6.0 dB at 250 Hz, got {gain_db:.2} dB"
        );
    }

    #[test]
    fn low_sample_rate_guards_nyquist_without_nan() {
        let mut fx = AudioEffects {
            enabled: true,
            ..AudioEffects::default()
        };
        fx.equalizer.set_band(EQ_BAND_COUNT - 1, 12.0); // 16 kHz > 11.025 kHz Nyquist
        let mut dsp = DspChain::new(22_050, 2, fx);
        let mut buf = sine_buffer(22_050, 440.0, 1_024, 0.3);
        dsp.process(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn stereo_width_zero_collapses_to_mono_and_two_doubles_side() {
        let mut fx = AudioEffects {
            enabled: true,
            stereo_width: 0.0,
            limiter: false,
            ..AudioEffects::default()
        };
        let mut dsp = DspChain::new(48_000, 2, fx);
        let mut buf = vec![0.6_f32, -0.2, 0.8, 0.2];
        dsp.process(&mut buf);
        assert!((buf[0] - 0.2).abs() < 1e-5);
        assert!((buf[1] - 0.2).abs() < 1e-5);
        assert!((buf[2] - 0.5).abs() < 1e-5);
        assert!((buf[3] - 0.5).abs() < 1e-5);

        fx.stereo_width = 2.0;
        let mut dsp_wide = DspChain::new(48_000, 2, fx);
        let mut buf_wide = vec![0.4_f32, 0.0]; // mid = 0.2, side = 0.2 -> width 2 => side = 0.4 => L=0.6, R=-0.2
        dsp_wide.process(&mut buf_wide);
        assert!((buf_wide[0] - 0.6).abs() < 1e-5);
        assert!((buf_wide[1] - (-0.2)).abs() < 1e-5);
    }

    #[test]
    fn soft_limiter_preserves_sub_threshold_and_bounds_hot_peaks() {
        assert_eq!(soft_limit(0.5), 0.5);
        assert_eq!(soft_limit(-0.89), -0.89);
        assert!(soft_limit(4.0) < 1.0);
        assert!(soft_limit(4.0) > LIMITER_THRESHOLD);
        assert!(soft_limit(-4.0) > -1.0);
        assert!(soft_limit(-4.0) < -LIMITER_THRESHOLD);
        assert_eq!(soft_limit(f32::NAN), 0.0);
    }

    #[test]
    fn live_toggle_and_parameter_changes_stay_finite_and_smooth() {
        let mut dsp = DspChain::new(48_000, 2, AudioEffects::default());
        let mut buf = sine_buffer(48_000, 440.0, 2_048, 0.25);

        let mut fx = AudioEffects {
            enabled: true,
            ..AudioEffects::default()
        };
        fx.equalizer.set_band(8, 9.0);
        fx.equalizer.set_preamp(3.0);
        dsp.set_effects(fx);
        dsp.process(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() < 1.0));

        // Now bypass smoothly back to neutral.
        fx.enabled = false;
        dsp.set_effects(fx);
        for _ in 0..10 {
            let mut chunk = sine_buffer(48_000, 440.0, 1_024, 0.25);
            dsp.process(&mut chunk);
            assert!(chunk.iter().all(|s| s.is_finite()));
        }
        assert!(dsp.settled_bypass);
    }

    #[test]
    fn magnitude_response_matches_band_gain() {
        let mut eq = EqualizerSettings::default();
        eq.set_band(8, 6.0);
        let resp = DspChain::magnitude_response_db(1_000.0, 48_000, &eq);
        assert!((resp - 6.0).abs() < 0.15, "got {resp:.2} dB");
    }

    #[test]
    fn silence_after_impulse_flushes_subnormal_filter_states() {
        let mut fx = AudioEffects {
            enabled: true,
            ..AudioEffects::default()
        };
        fx.equalizer.set_band(0, 9.0);
        fx.equalizer.set_band(8, 6.0);
        let mut dsp = DspChain::new(48_000, 2, fx);

        // Excite filters with an impulse, then feed extended silence.
        let mut impulse = vec![0.0_f32; 256];
        impulse[0] = 0.8;
        impulse[1] = 0.8;
        dsp.process(&mut impulse);

        let mut silence = vec![0.0_f32; 48_000 * 2];
        dsp.process(&mut silence);

        for ch_states in &dsp.states {
            for st in ch_states {
                assert!(
                    st.z1 == 0.0 || st.z1.abs() >= 1e-24,
                    "subnormal z1 leaked: {}",
                    st.z1
                );
                assert!(
                    st.z2 == 0.0 || st.z2.abs() >= 1e-24,
                    "subnormal z2 leaked: {}",
                    st.z2
                );
            }
        }
    }
}
