//! Pitch-preserving time-stretcher using Waveform Similarity Overlap-Add (WSOLA).
//!
//! Operates directly on interleaved `f32` PCM frames between Symphonia decoding
//! and the `GStreamer` `appsrc` sink so playback speed changes (0.5×–2.0×) work
//! without external `GStreamer` plugins and without shifting pitch.

/// Minimum supported playback speed multiplier.
pub const MIN_SPEED: f32 = 0.5;
/// Maximum supported playback speed multiplier.
pub const MAX_SPEED: f32 = 2.0;

const WINDOW_MS: f32 = 30.0;
const SEARCH_MS: f32 = 10.0;
const NORMAL_EPSILON: f32 = 1e-3;

/// Stateful WSOLA time-stretcher for interleaved `f32` PCM streams.
pub struct TimeStretcher {
    channels: usize,
    speed: f32,
    window_frames: usize,
    synthesis_hop: usize,
    search_radius: usize,
    hann: Vec<f32>,
    /// Unconsumed interleaved input samples.
    input: Vec<f32>,
    /// Fractional frame offset within `input` for the next nominal analysis frame.
    input_cursor: f64,
    /// Trailing half-window (`synthesis_hop` frames) from the previous synthesis
    /// grain, waiting to overlap-add with the first half of the next grain.
    overlap_tail: Vec<f32>,
    /// Natural continuation frames (`synthesis_hop` frames) following the
    /// previous analysis grain, used as the WSOLA correlation template.
    reference: Vec<f32>,
    has_previous_grain: bool,
}

impl TimeStretcher {
    /// Creates a stretcher configured for `sample_rate` Hz and `channels`
    /// interleaved channels, starting at 1.0× speed.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let rate = sample_rate.max(8_000) as f32;
        // Even window length so 50% overlap Hann sums to exact unity (1.0).
        let raw_window = ((rate * WINDOW_MS / 1_000.0).round() as usize).max(64);
        let window_frames = raw_window + (raw_window % 2);
        let synthesis_hop = window_frames / 2;
        let search_radius = ((rate * SEARCH_MS / 1_000.0).round() as usize).max(16);

        let hann = (0..window_frames)
            .map(|i| {
                let phase = std::f32::consts::TAU * (i as f32) / (window_frames as f32);
                0.5 * (1.0 - phase.cos())
            })
            .collect();

        Self {
            channels,
            speed: 1.0,
            window_frames,
            synthesis_hop,
            search_radius,
            hann,
            input: Vec::new(),
            input_cursor: 0.0,
            overlap_tail: vec![0.0; synthesis_hop * channels],
            reference: vec![0.0; synthesis_hop * channels],
            has_previous_grain: false,
        }
    }

    /// Updates the speed multiplier, clamped to [`MIN_SPEED`]..=[`MAX_SPEED`].
    pub fn set_speed(&mut self, speed: f32) {
        let clamped = speed.clamp(MIN_SPEED, MAX_SPEED);
        if (self.speed - clamped).abs() > 1e-6 {
            self.speed = clamped;
        }
    }

    /// Current speed multiplier.
    #[must_use]
    pub const fn speed(&self) -> f32 {
        self.speed
    }

    /// True when the stretcher is at unity speed with no buffered state.
    #[must_use]
    pub fn is_passthrough(&self) -> bool {
        (self.speed - 1.0).abs() < NORMAL_EPSILON
            && self.input.is_empty()
            && !self.has_previous_grain
    }

    /// Clears all internal buffers (call on seek or stream reset).
    pub fn reset(&mut self) {
        self.input.clear();
        self.input_cursor = 0.0;
        self.overlap_tail.fill(0.0);
        self.reference.fill(0.0);
        self.has_previous_grain = false;
    }

    /// Processes interleaved `input` samples and appends time-stretched
    /// interleaved samples to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        // Fast zero-overhead passthrough when running at 1.0x with clean state.
        if (self.speed - 1.0).abs() < NORMAL_EPSILON
            && self.input.is_empty()
            && !self.has_previous_grain
        {
            output.extend_from_slice(input);
            return;
        }

        self.input.extend_from_slice(input);
        self.synthesize_available(output);

        // If the user returned to 1.0x and we've drained buffered input cleanly,
        // release overlap state so subsequent frames take the passthrough path.
        if (self.speed - 1.0).abs() < NORMAL_EPSILON && self.available_frames() < self.window_frames
        {
            self.flush(output);
        }
    }

    /// Drains any remaining buffered samples at end-of-stream.
    pub fn flush(&mut self, output: &mut Vec<f32>) {
        if self.has_previous_grain {
            output.extend_from_slice(&self.overlap_tail);
            self.overlap_tail.fill(0.0);
            self.has_previous_grain = false;
        }
        let cursor_frame = self.cursor_frame();
        let remaining_start = cursor_frame.saturating_mul(self.channels);
        if remaining_start < self.input.len() {
            output.extend_from_slice(&self.input[remaining_start..]);
        }
        self.input.clear();
        self.input_cursor = 0.0;
        self.reference.fill(0.0);
    }

    fn available_frames(&self) -> usize {
        self.input.len() / self.channels
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn cursor_frame(&self) -> usize {
        self.input_cursor.max(0.0).floor() as usize
    }

    #[allow(clippy::cast_precision_loss)]
    fn synthesize_available(&mut self, output: &mut Vec<f32>) {
        let ch = self.channels;
        let hop = self.synthesis_hop;
        let win = self.window_frames;
        let radius = self.search_radius;
        // Need enough lookahead for the search window + full grain + reference continuation.
        let needed_ahead = win + hop + radius;

        loop {
            let nominal = self.cursor_frame();
            let avail = self.available_frames();
            if nominal + needed_ahead > avail {
                break;
            }

            let best_start = if self.has_previous_grain {
                let min_pos = nominal.saturating_sub(radius);
                let max_pos = (nominal + radius).min(avail.saturating_sub(win + hop));
                self.find_best_offset(min_pos, max_pos)
            } else {
                nominal
            };

            let grain_base = best_start * ch;
            if self.has_previous_grain {
                // Overlap-add first half of new grain with stored tail from previous grain.
                output.reserve(hop * ch);
                for f in 0..hop {
                    let w = self.hann[f];
                    let tail_off = f * ch;
                    let src_off = grain_base + tail_off;
                    for c in 0..ch {
                        output.push(self.overlap_tail[tail_off + c] + self.input[src_off + c] * w);
                    }
                }
            } else {
                // First grain: emit first half directly without fade-in dip.
                output.extend_from_slice(&self.input[grain_base..grain_base + hop * ch]);
                self.has_previous_grain = true;
            }

            // Store windowed second half as the overlap tail for the next grain.
            for f in 0..hop {
                let w = self.hann[hop + f];
                let dst_off = f * ch;
                let src_off = grain_base + (hop + f) * ch;
                for c in 0..ch {
                    self.overlap_tail[dst_off + c] = self.input[src_off + c] * w;
                }
            }

            // Record the natural continuation (the `hop` frames immediately after
            // this grain's first half) as the WSOLA template for the next step.
            let ref_start = (best_start + hop) * ch;
            self.reference
                .copy_from_slice(&self.input[ref_start..ref_start + hop * ch]);

            self.input_cursor += (hop as f64) * f64::from(self.speed);

            // Compact consumed input ahead of the earliest possible next search window.
            let next_nominal = self.cursor_frame();
            let discard_frames = next_nominal.saturating_sub(radius);
            if discard_frames >= win {
                self.input.drain(..discard_frames * ch);
                self.input_cursor -= discard_frames as f64;
            }
        }
    }

    fn find_best_offset(&self, min_pos: usize, max_pos: usize) -> usize {
        let ch = self.channels;
        let hop = self.synthesis_hop;
        // Stride by 2 frames during search to halve correlation cost while
        // keeping sub-0.05ms alignment accuracy at 44.1/48 kHz.
        let step = 2usize;

        let mut best_pos = min_pos;
        let mut best_score = f32::NEG_INFINITY;

        for candidate in min_pos..=max_pos {
            let base = candidate * ch;
            let mut dot = 0.0_f32;
            let mut energy = 1e-9_f32;
            let mut f = 0;
            while f < hop {
                let mut ref_mono = 0.0_f32;
                let mut cand_mono = 0.0_f32;
                let off = f * ch;
                for c in 0..ch {
                    ref_mono += self.reference[off + c];
                    cand_mono += self.input[base + off + c];
                }
                dot += ref_mono * cand_mono;
                energy += cand_mono * cand_mono;
                f += step;
            }
            let score = dot / energy.sqrt();
            if score > best_score {
                best_score = score;
                best_pos = candidate;
            }
        }
        best_pos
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

    #[test]
    fn unity_speed_is_bit_exact_passthrough() {
        let mut s = TimeStretcher::new(48_000, 2);
        let input = sine_stereo(48_000, 440.0, 2048);
        let mut output = Vec::new();
        s.process(&input, &mut output);
        assert!(s.is_passthrough());
        assert_eq!(output, input);
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn speed_scales_output_duration_accurately() {
        let rate = 48_000;
        let frames = rate as usize * 2; // 2 seconds
        let input = sine_stereo(rate, 440.0, frames);

        for speed in [0.5_f32, 0.75, 1.25, 1.5, 2.0] {
            let mut stretcher = TimeStretcher::new(rate, 2);
            stretcher.set_speed(speed);
            let mut output = Vec::new();
            for chunk in input.chunks(2048 * 2) {
                stretcher.process(chunk, &mut output);
            }
            stretcher.flush(&mut output);
            let out_frames = output.len() / 2;
            let expected = (frames as f32) / speed;
            let ratio = (out_frames as f32) / expected;
            assert!(
                (ratio - 1.0).abs() < 0.08,
                "speed {speed}: got {out_frames} frames, expected ~{expected:.0} (ratio {ratio:.3})"
            );
            assert!(
                output.iter().all(|v| v.is_finite() && v.abs() <= 1.2),
                "speed {speed}: output must stay finite and bounded"
            );
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn stretched_sine_preserves_pitch() {
        let rate = 48_000_u32;
        let freq = 440.0_f32;
        let input = sine_stereo(rate, freq, rate as usize);
        let mut stretcher = TimeStretcher::new(rate, 2);
        stretcher.set_speed(1.5);
        let mut output = Vec::new();
        for chunk in input.chunks(1024 * 2) {
            stretcher.process(chunk, &mut output);
        }
        stretcher.flush(&mut output);

        // Estimate fundamental frequency from positive-going zero crossings on the left channel
        // inside the steady-state middle segment.
        let left: Vec<f32> = output.iter().step_by(2).copied().collect();
        let mid_start = left.len() / 4;
        let mid_end = (left.len() * 3) / 4;
        let slice = &left[mid_start..mid_end];
        let crossings = slice
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        let measured_hz = (crossings as f32) * (rate as f32) / (slice.len() as f32);
        assert!(
            (measured_hz - freq).abs() < 15.0,
            "expected pitch near {freq} Hz at 1.5x speed, measured {measured_hz:.1} Hz"
        );
    }

    #[test]
    fn reset_clears_buffered_state() {
        let mut s = TimeStretcher::new(48_000, 2);
        s.set_speed(1.5);
        let input = sine_stereo(48_000, 440.0, 4096);
        let mut output = Vec::new();
        s.process(&input, &mut output);
        s.reset();
        s.set_speed(1.0);
        assert!(s.is_passthrough());
    }
}
