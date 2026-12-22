//! Multi-engine real-time playback speed processor for Wavora.
//!
//! Operates directly on interleaved `f32` PCM frames between decoding and
//! [`crate::DspChain`] / `GStreamer` `appsrc` with pure Safe Rust (`unsafe_code = "deny"`).
//!
//! Supported acoustic engines ([`TimeStretchMode`]):
//! - [`TimeStretchMode::Music`] (default): stereo identity phase-locked vocoder
//!   with high-frequency spectral-flux transient phase reset (`realfft`, O(N log N)).
//! - [`TimeStretchMode::Speech`]: coarse-to-fine pyramid WSOLA (O(1) with respect
//!   to sample rate, low-latency, formant-preserving).
//! - [`TimeStretchMode::Tape`]: 8-tap Lanczos-4 polyphase varispeed resampler
//!   with anti-aliasing lowpass (zero time-stretching artifacts).
//!
//! Perceptual polish:
//! - Smooth exponential speed ramping (~85 ms time constant) eliminates abrupt
//!   tempo jolts when stepping between speed presets.
//! - Raised-cosine crossfade when entering/leaving 1.0× bit-exact passthrough
//!   or switching stretch engines eliminates clicks and level dips.
//! - Subtle psychoacoustic clarity compensation above 1.05× counteracts
//!   temporal masking in `Music` and `Speech` modes.

mod clarity;
mod phase_vocoder;
mod tape;
mod wsola;

use self::clarity::ClarityCompensator;
use self::phase_vocoder::PhaseVocoder;
use self::tape::TapeResampler;
use self::wsola::PyramidWsola;
use std::f32::consts::PI;
use wavora_domain::TimeStretchMode;

/// Minimum supported playback speed multiplier.
pub const MIN_SPEED: f32 = 0.5;
/// Maximum supported playback speed multiplier.
pub const MAX_SPEED: f32 = 2.0;

const NORMAL_EPSILON: f32 = 1e-3;
const SPEED_SLEW_TAU_SECS: f64 = 0.085;
const CROSSFADE_MS: f32 = 16.0;

enum Engine {
    Music(Box<PhaseVocoder>),
    Speech(Box<PyramidWsola>),
    Tape(Box<TapeResampler>),
}

impl Engine {
    fn new(mode: TimeStretchMode, sample_rate: u32, channels: usize) -> Self {
        match mode {
            TimeStretchMode::Music => {
                Self::Music(Box::new(PhaseVocoder::new(sample_rate, channels)))
            }
            TimeStretchMode::Speech => {
                Self::Speech(Box::new(PyramidWsola::new(sample_rate, channels)))
            }
            TimeStretchMode::Tape => {
                Self::Tape(Box::new(TapeResampler::new(sample_rate, channels)))
            }
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Music(e) => e.reset(),
            Self::Speech(e) => e.reset(),
            Self::Tape(e) => e.reset(),
        }
    }

    fn latency_frames(&self) -> usize {
        match self {
            Self::Music(e) => e.latency_frames(),
            Self::Speech(e) => e.latency_frames(),
            Self::Tape(e) => e.latency_frames(),
        }
    }

    fn process_with_slew<F>(&mut self, input: &[f32], output: &mut Vec<f32>, speed_for_hop: F)
    where
        F: FnMut(usize) -> f32,
    {
        match self {
            Self::Music(e) => e.process_with_slew(input, output, speed_for_hop),
            Self::Speech(e) => e.process_with_slew(input, output, speed_for_hop),
            Self::Tape(e) => e.process_with_slew(input, output, speed_for_hop),
        }
    }

    fn flush(&mut self, output: &mut Vec<f32>, final_speed: f32) {
        match self {
            Self::Music(e) => e.flush(output, final_speed),
            Self::Speech(e) => e.flush(output, final_speed),
            Self::Tape(e) => e.flush(output, final_speed),
        }
    }

    fn drain_for_passthrough(&mut self, xfade_tail: &mut Vec<f32>, passthrough_out: &mut Vec<f32>) {
        match self {
            Self::Music(e) => e.drain_for_passthrough(xfade_tail, passthrough_out),
            Self::Speech(e) => e.drain_for_passthrough(xfade_tail, passthrough_out),
            Self::Tape(e) => e.drain_for_passthrough(xfade_tail, passthrough_out),
        }
    }
}

/// Stateful multi-engine time-stretcher for interleaved `f32` PCM streams.
pub struct TimeStretcher {
    sample_rate: u32,
    channels: usize,
    mode: TimeStretchMode,
    target_speed: f32,
    current_speed: f32,
    active: bool,
    engine: Engine,
    clarity: ClarityCompensator,
    crossfade_frames: usize,
    /// Fading-out tail captured during unity-passthrough or mode transitions.
    xfade_tail: Vec<f32>,
    xfade_pos: usize,
}

impl TimeStretcher {
    /// Creates a stretcher configured for `sample_rate` Hz and `channels`
    /// interleaved channels, starting at `1.0×` in [`TimeStretchMode::Music`].
    #[must_use]
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        Self::with_mode(sample_rate, channels, TimeStretchMode::Music)
    }

    /// Creates a stretcher with an explicit initial [`TimeStretchMode`].
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn with_mode(sample_rate: u32, channels: usize, mode: TimeStretchMode) -> Self {
        let channels = channels.max(1);
        let sr = sample_rate.max(8_000);
        let crossfade_frames = ((sr as f32 * CROSSFADE_MS / 1_000.0).round() as usize).max(32);
        Self {
            sample_rate: sr,
            channels,
            mode,
            target_speed: 1.0,
            current_speed: 1.0,
            active: false,
            engine: Engine::new(mode, sr, channels),
            clarity: ClarityCompensator::new(sr, channels),
            crossfade_frames,
            xfade_tail: Vec::new(),
            xfade_pos: 0,
        }
    }

    /// Updates the target speed multiplier, clamped to [`MIN_SPEED`]..=[`MAX_SPEED`].
    pub fn set_speed(&mut self, speed: f32) {
        let clamped = if speed.is_finite() {
            speed.clamp(MIN_SPEED, MAX_SPEED)
        } else {
            1.0
        };
        if (self.target_speed - clamped).abs() > 1e-6 {
            self.target_speed = clamped;
            if !self.active && (clamped - 1.0).abs() >= NORMAL_EPSILON {
                self.active = true;
                self.current_speed = 1.0;
            }
        }
    }

    /// Switches the acoustic stretching engine. If actively stretching,
    /// captures a short fade-out tail so the transition is click-free.
    pub fn set_mode(&mut self, mode: TimeStretchMode) {
        if self.mode == mode {
            return;
        }
        if self.active {
            let mut tail = Vec::new();
            let mut remainder = Vec::new();
            self.engine.drain_for_passthrough(&mut tail, &mut remainder);
            drop(remainder);
            self.capture_crossfade_tail(&tail);
        }
        self.mode = mode;
        self.engine = Engine::new(mode, self.sample_rate, self.channels);
        self.clarity.reset();
    }

    /// Target speed multiplier.
    #[must_use]
    pub const fn speed(&self) -> f32 {
        self.target_speed
    }

    /// Current smoothly-slewed effective speed multiplier.
    #[must_use]
    pub const fn effective_speed(&self) -> f32 {
        self.current_speed
    }

    /// Active stretching mode.
    #[must_use]
    pub const fn mode(&self) -> TimeStretchMode {
        self.mode
    }

    /// True when running at `1.0×` bit-exact passthrough with no buffered state.
    #[must_use]
    pub fn is_passthrough(&self) -> bool {
        !self.active
            && (self.target_speed - 1.0).abs() < NORMAL_EPSILON
            && self.xfade_tail.is_empty()
    }

    /// Source-timeline frames currently buffered inside the active engine.
    /// Used by the audio worker to keep progress, lyrics, and visual analysis
    /// aligned with heard audio.
    #[must_use]
    pub fn latency_frames(&self) -> usize {
        if self.active {
            self.engine.latency_frames()
        } else {
            0
        }
    }

    /// Clears all internal buffers (call on seek or stream reset).
    pub fn reset(&mut self) {
        self.engine.reset();
        self.clarity.reset();
        self.xfade_tail.clear();
        self.xfade_pos = 0;
        self.current_speed = self.target_speed;
        self.active = (self.target_speed - 1.0).abs() >= NORMAL_EPSILON;
    }

    /// Processes interleaved `input` samples and appends time-stretched
    /// interleaved samples to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }

        // Fast zero-overhead bit-exact passthrough at steady 1.0x.
        if !self.active && (self.target_speed - 1.0).abs() < NORMAL_EPSILON {
            let out_start = output.len();
            output.extend_from_slice(input);
            self.apply_crossfade_if_pending(&mut output[out_start..]);
            return;
        }

        let out_start = output.len();
        let sr = f64::from(self.sample_rate);
        let target = self.target_speed;
        let mut cur = self.current_speed;

        self.engine.process_with_slew(input, output, |hop_frames| {
            if hop_frames > 0 && (cur - target).abs() > 1e-4 {
                #[allow(clippy::cast_precision_loss)]
                let dt = (hop_frames as f64) / sr;
                let alpha = 1.0 - (-dt / SPEED_SLEW_TAU_SECS).exp();
                #[allow(clippy::cast_possible_truncation)]
                {
                    cur += ((f64::from(target) - f64::from(cur)) * alpha) as f32;
                }
                if (cur - target).abs() < NORMAL_EPSILON {
                    cur = target;
                }
            } else {
                cur = target;
            }
            cur
        });
        self.current_speed = cur;

        let clarity_enabled = self.mode != TimeStretchMode::Tape;
        self.clarity.process(
            &mut output[out_start..],
            self.current_speed,
            clarity_enabled,
        );
        self.apply_crossfade_if_pending(&mut output[out_start..]);

        // If the user returned to 1.0x and the speed ramp has settled, drain
        // the exact remaining buffered input into `output` with a smooth
        // raised-cosine crossfade so zero source samples are skipped.
        if (self.target_speed - 1.0).abs() < NORMAL_EPSILON
            && (self.current_speed - 1.0).abs() < NORMAL_EPSILON
        {
            let mut tail = Vec::new();
            let passthrough_start = output.len();
            self.engine.drain_for_passthrough(&mut tail, output);
            self.capture_crossfade_tail(&tail);
            self.apply_crossfade_if_pending(&mut output[passthrough_start..]);
            self.clarity.reset();
            self.active = false;
        }
    }

    /// Drains any remaining buffered samples at end-of-stream.
    pub fn flush(&mut self, output: &mut Vec<f32>) {
        if self.active {
            let out_start = output.len();
            self.engine.flush(output, self.current_speed);
            let clarity_enabled = self.mode != TimeStretchMode::Tape;
            self.clarity.process(
                &mut output[out_start..],
                self.current_speed,
                clarity_enabled,
            );
            self.apply_crossfade_if_pending(&mut output[out_start..]);
        }
        self.clarity.reset();
        self.xfade_tail.clear();
        self.xfade_pos = 0;
        self.active = false;
    }

    fn capture_crossfade_tail(&mut self, tail: &[f32]) {
        let max_samples = self.crossfade_frames * self.channels;
        let len = tail.len().min(max_samples);
        let complete = len - (len % self.channels);
        self.xfade_tail.clear();
        if complete > 0 {
            self.xfade_tail.extend_from_slice(&tail[..complete]);
            self.xfade_pos = 0;
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn apply_crossfade_if_pending(&mut self, output_slice: &mut [f32]) {
        if self.xfade_tail.is_empty() || output_slice.is_empty() {
            return;
        }
        let ch = self.channels;
        let total_frames = self.xfade_tail.len() / ch;
        let out_frames = output_slice.len() / ch;
        let remaining = total_frames.saturating_sub(self.xfade_pos);
        let n = remaining.min(out_frames);

        for i in 0..n {
            let frame_idx = self.xfade_pos + i;
            let t = (frame_idx as f32) / (total_frames.max(1) as f32);
            // Raised-cosine crossfade: smooth energy transition, zero click.
            let fade_in = 0.5 * (1.0 - (PI * t).cos());
            let fade_out = 1.0 - fade_in;
            let out_off = i * ch;
            let tail_off = frame_idx * ch;
            for c in 0..ch {
                output_slice[out_off + c] =
                    self.xfade_tail[tail_off + c] * fade_out + output_slice[out_off + c] * fade_in;
            }
        }
        self.xfade_pos += n;
        if self.xfade_pos >= total_frames {
            self.xfade_tail.clear();
            self.xfade_pos = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::cast_precision_loss)]
    fn sine_stereo(sample_rate: u32, freq_hz: f32, frames: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = (i as f32) / (sample_rate as f32);
            let s = (std::f32::consts::TAU * freq_hz * t).sin() * 0.5;
            out.push(s);
            out.push(s * 0.8);
        }
        out
    }

    #[allow(clippy::cast_precision_loss)]
    fn measure_zero_crossing_hz(interleaved: &[f32], sample_rate: u32) -> f32 {
        let left: Vec<f32> = interleaved.iter().step_by(2).copied().collect();
        let mid_start = left.len() / 4;
        let mid_end = (left.len() * 3) / 4;
        let slice = &left[mid_start..mid_end];
        let crossings = slice
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        (crossings as f32) * (sample_rate as f32) / (slice.len() as f32)
    }

    #[test]
    fn unity_speed_is_bit_exact_passthrough() {
        for mode in TimeStretchMode::ALL {
            let mut s = TimeStretcher::with_mode(48_000, 2, mode);
            let input = sine_stereo(48_000, 440.0, 2048);
            let mut output = Vec::new();
            s.process(&input, &mut output);
            assert!(s.is_passthrough(), "mode {mode:?} should be passthrough");
            assert_eq!(output, input, "mode {mode:?} must be bit-exact at 1.0x");
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn all_modes_scale_output_duration_accurately() {
        let rate = 48_000;
        let frames = rate as usize * 2; // 2 seconds
        let input = sine_stereo(rate, 440.0, frames);

        for mode in TimeStretchMode::ALL {
            for speed in [0.5_f32, 0.75, 1.25, 1.5, 2.0] {
                let mut stretcher = TimeStretcher::with_mode(rate, 2, mode);
                stretcher.set_speed(speed);
                let mut output = Vec::new();
                for chunk in input.chunks(1024 * 2) {
                    stretcher.process(chunk, &mut output);
                }
                stretcher.flush(&mut output);
                let out_frames = output.len() / 2;
                let expected = (frames as f32) / speed;
                let ratio = (out_frames as f32) / expected;
                assert!(
                    (ratio - 1.0).abs() < 0.12,
                    "mode {mode:?} speed {speed}: got {out_frames} frames, expected ~{expected:.0} (ratio {ratio:.3})"
                );
                assert!(
                    output.iter().all(|v| v.is_finite() && v.abs() <= 1.3),
                    "mode {mode:?} speed {speed}: output must stay finite and bounded"
                );
            }
        }
    }

    #[test]
    fn music_and_speech_preserve_pitch_while_tape_shifts_pitch() {
        let rate = 48_000_u32;
        let freq = 440.0_f32;
        let input = sine_stereo(rate, freq, rate as usize * 2);

        for mode in [TimeStretchMode::Music, TimeStretchMode::Speech] {
            let mut stretcher = TimeStretcher::with_mode(rate, 2, mode);
            stretcher.set_speed(1.5);
            let mut output = Vec::new();
            for chunk in input.chunks(1024 * 2) {
                stretcher.process(chunk, &mut output);
            }
            stretcher.flush(&mut output);
            let measured_hz = measure_zero_crossing_hz(&output, rate);
            assert!(
                (measured_hz - freq).abs() < 15.0,
                "mode {mode:?}: expected pitch near {freq} Hz at 1.5x, measured {measured_hz:.1} Hz"
            );
        }

        // Tape mode couples pitch and speed: 1.5x of 440 Hz -> ~660 Hz.
        let mut tape = TimeStretcher::with_mode(rate, 2, TimeStretchMode::Tape);
        tape.set_speed(1.5);
        let mut tape_out = Vec::new();
        for chunk in input.chunks(1024 * 2) {
            tape.process(chunk, &mut tape_out);
        }
        tape.flush(&mut tape_out);
        let tape_hz = measure_zero_crossing_hz(&tape_out, rate);
        assert!(
            (tape_hz - 660.0).abs() < 20.0,
            "Tape mode: expected pitch near 660 Hz at 1.5x, measured {tape_hz:.1} Hz"
        );
    }

    #[test]
    fn music_vocoder_preserves_stereo_channel_ratio() {
        let rate = 48_000_u32;
        let input = sine_stereo(rate, 523.25, rate as usize);
        let mut stretcher = TimeStretcher::with_mode(rate, 2, TimeStretchMode::Music);
        stretcher.set_speed(1.25);
        let mut output = Vec::new();
        for chunk in input.chunks(1024 * 2) {
            stretcher.process(chunk, &mut output);
        }
        stretcher.flush(&mut output);

        let mid_start = output.len() / 4;
        let mid_end = (output.len() * 3) / 4;
        let mut l_sq = 0.0_f64;
        let mut r_sq = 0.0_f64;
        for frame in output[mid_start..mid_end].as_chunks::<2>().0 {
            l_sq += f64::from(frame[0]) * f64::from(frame[0]);
            r_sq += f64::from(frame[1]) * f64::from(frame[1]);
        }
        let ratio = (r_sq / l_sq.max(1e-12)).sqrt();
        assert!(
            (ratio - 0.8).abs() < 0.05,
            "expected R/L amplitude ratio ~0.80, got {ratio:.3}"
        );
    }

    #[test]
    fn high_sample_rate_192khz_stays_fast_and_finite() {
        let rate = 192_000_u32;
        let input = sine_stereo(rate, 440.0, rate as usize / 2); // 0.5s @ 192kHz
        for mode in TimeStretchMode::ALL {
            let mut stretcher = TimeStretcher::with_mode(rate, 2, mode);
            stretcher.set_speed(1.5);
            let mut output = Vec::new();
            for chunk in input.chunks(2048 * 2) {
                stretcher.process(chunk, &mut output);
            }
            stretcher.flush(&mut output);
            assert!(
                !output.is_empty(),
                "mode {mode:?} produced empty 192kHz output"
            );
            assert!(
                output.iter().all(|v| v.is_finite()),
                "mode {mode:?} produced non-finite samples at 192kHz"
            );
        }
    }

    #[test]
    fn reset_and_mode_switch_stay_clean() {
        let mut s = TimeStretcher::with_mode(48_000, 2, TimeStretchMode::Music);
        s.set_speed(1.5);
        let input = sine_stereo(48_000, 440.0, 8192);
        let mut output = Vec::new();
        s.process(&input, &mut output);
        s.set_mode(TimeStretchMode::Speech);
        s.process(&input, &mut output);
        s.set_mode(TimeStretchMode::Tape);
        s.process(&input, &mut output);
        assert!(output.iter().all(|v| v.is_finite()));

        s.set_speed(1.0);
        s.reset();
        assert!(s.is_passthrough());
    }

    #[test]
    fn unity_return_crossfades_cleanly_back_to_passthrough() {
        let rate = 48_000_u32;
        let input = sine_stereo(rate, 440.0, rate as usize);
        for mode in TimeStretchMode::ALL {
            let mut s = TimeStretcher::with_mode(rate, 2, mode);
            let mut output = Vec::new();
            // Start at 1.0x passthrough, ramp to 1.5x, then ramp back to 1.0x.
            let chunks: Vec<&[f32]> = input.chunks(1024 * 2).collect();
            for (idx, chunk) in chunks.iter().enumerate() {
                if idx == 4 {
                    s.set_speed(1.5);
                } else if idx == 16 {
                    s.set_speed(1.0);
                }
                s.process(chunk, &mut output);
            }
            assert!(
                s.is_passthrough(),
                "mode {mode:?} should settle back into bit-exact passthrough at 1.0x"
            );
            assert!(
                output.iter().all(|v| v.is_finite() && v.abs() <= 1.2),
                "mode {mode:?} produced out-of-range sample during speed transition"
            );
            // Verify no severe sample-to-sample click on the left channel.
            let left: Vec<f32> = output.iter().step_by(2).copied().collect();
            let max_step = left
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0_f32, f32::max);
            assert!(
                max_step < 0.35,
                "mode {mode:?} had audible click discontinuity (max delta {max_step:.3})"
            );
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn rms_loudness_stays_consistent_across_speeds_and_modes() {
        let rate = 48_000_u32;
        let input = sine_stereo(rate, 440.0, rate as usize * 2);
        let in_rms = (input
            .iter()
            .map(|&v| f64::from(v) * f64::from(v))
            .sum::<f64>()
            / input.len() as f64)
            .sqrt();

        for mode in TimeStretchMode::ALL {
            for speed in [0.5_f32, 0.75, 1.25, 1.5, 2.0] {
                let mut s = TimeStretcher::with_mode(rate, 2, mode);
                s.set_speed(speed);
                let mut output = Vec::new();
                for chunk in input.chunks(1024 * 2) {
                    s.process(chunk, &mut output);
                }
                s.flush(&mut output);
                // Measure steady-state middle half.
                let mid = &output[output.len() / 4..(output.len() * 3) / 4];
                let out_rms = (mid
                    .iter()
                    .map(|&v| f64::from(v) * f64::from(v))
                    .sum::<f64>()
                    / mid.len().max(1) as f64)
                    .sqrt();
                let diff_db = 20.0 * (out_rms / in_rms.max(1e-12)).log10();
                assert!(
                    diff_db.abs() < 2.0,
                    "mode {mode:?} speed {speed}: RMS drift {diff_db:.2} dB exceeds ±2.0 dB"
                );
            }
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn music_vocoder_handles_percussive_transients_over_continuous_bass() {
        let rate = 48_000_u32;
        let frames = rate as usize;
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = (i as f32) / (rate as f32);
            let bass = (std::f32::consts::TAU * 80.0 * t).sin() * 0.35;
            // Inject a sharp 4 kHz percussive burst at t = 0.5s (~5 ms decay).
            let burst_t = t - 0.5;
            let transient = if (0.0..0.015).contains(&burst_t) {
                (std::f32::consts::TAU * 4_000.0 * burst_t).sin() * (-burst_t / 0.003).exp() * 0.45
            } else {
                0.0
            };
            let s = bass + transient;
            input.push(s);
            input.push(s);
        }

        for speed in [0.75_f32, 1.5] {
            let mut s = TimeStretcher::with_mode(rate, 2, TimeStretchMode::Music);
            s.set_speed(speed);
            let mut output = Vec::new();
            for chunk in input.chunks(1024 * 2) {
                s.process(chunk, &mut output);
            }
            s.flush(&mut output);
            assert!(
                output.iter().all(|v| v.is_finite() && v.abs() <= 1.25),
                "speed {speed}: transient + bass output must stay finite and bounded"
            );
            let peak = output.iter().fold(0.0_f32, |acc, &v| acc.max(v.abs()));
            assert!(
                peak > 0.42,
                "speed {speed}: transient peak should clearly exceed the 0.35 bass floor (got {peak:.3})"
            );
        }
    }
}
