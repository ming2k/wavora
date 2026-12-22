//! Windowed-sinc varispeed resampler (`TimeStretchMode::Tape`).
//!
//! Couples playback speed and pitch like analog tape / vinyl:
//! - Zero time-stretching artifacts, zero phasiness, 100% transient fidelity.
//! - 8-tap Lanczos-4 (`a = 4`) polyphase interpolation table (256 fractional
//!   phases, L1-cache resident at 8 KiB) normalized to exact unity DC gain.
//! - Automatic 2nd-order Butterworth anti-aliasing lowpass when `speed > 1.05`
//!   to prevent high-frequency foldover distortion.

use std::f32::consts::PI;
use std::f64::consts::{FRAC_1_SQRT_2, TAU as F64_TAU};

const TAPS: usize = 8;
const HALF_TAPS: usize = TAPS / 2;
const PHASES: usize = 256;
/// Control block size (output frames) for speed-slew updates.
const SLEW_BLOCK_FRAMES: usize = 64;

pub(super) struct TapeResampler {
    sample_rate: f64,
    channels: usize,
    /// Precomputed `[phase][tap]` Lanczos-4 kernel normalized per phase.
    table: Vec<[f32; TAPS]>,
    /// Unconsumed interleaved input samples, read from `read_frame`.
    input: Vec<f32>,
    read_frame: usize,
    /// Fractional input frame position relative to `read_frame`.
    cursor: f64,
    /// Optional 2nd-order Butterworth anti-aliasing lowpass for `speed > 1.05`.
    aa_b0: f64,
    aa_b1: f64,
    aa_b2: f64,
    aa_a1: f64,
    aa_a2: f64,
    aa_active: bool,
    aa_last_speed: f32,
    aa_z1: Vec<f64>,
    aa_z2: Vec<f64>,
}

impl TapeResampler {
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let mut table = Vec::with_capacity(PHASES);
        let a = HALF_TAPS as f32;
        for p in 0..PHASES {
            let frac = (p as f32) / (PHASES as f32);
            let mut kernel = [0.0_f32; TAPS];
            let mut sum = 0.0_f32;
            for (t, slot) in kernel.iter_mut().enumerate() {
                // Sample offset relative to fractional position `frac`:
                // taps cover `[-(HALF_TAPS-1) ..= HALF_TAPS]`.
                let x = (t as f32 - (HALF_TAPS as f32 - 1.0)) - frac;
                let w = lanczos(x, a);
                *slot = w;
                sum += w;
            }
            if sum.abs() > 1e-6 {
                let inv = 1.0 / sum;
                for slot in &mut kernel {
                    *slot *= inv;
                }
            }
            table.push(kernel);
        }

        Self {
            sample_rate: f64::from(sample_rate.max(8_000)),
            channels,
            table,
            input: Vec::with_capacity(2_048 * channels),
            read_frame: 0,
            cursor: (HALF_TAPS - 1) as f64,
            aa_b0: 1.0,
            aa_b1: 0.0,
            aa_b2: 0.0,
            aa_a1: 0.0,
            aa_a2: 0.0,
            aa_active: false,
            aa_last_speed: 1.0,
            aa_z1: vec![0.0; channels],
            aa_z2: vec![0.0; channels],
        }
    }

    #[allow(clippy::cast_precision_loss)]
    pub(super) fn reset(&mut self) {
        self.input.clear();
        self.read_frame = 0;
        self.cursor = (HALF_TAPS - 1) as f64;
        self.aa_z1.fill(0.0);
        self.aa_z2.fill(0.0);
        self.aa_active = false;
        self.aa_last_speed = 1.0;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(super) fn latency_frames(&self) -> usize {
        self.available_frames()
            .saturating_sub(self.cursor.max(0.0).floor() as usize)
    }

    pub(super) fn available_frames(&self) -> usize {
        (self.input.len() / self.channels).saturating_sub(self.read_frame)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn process_with_slew<F>(
        &mut self,
        input: &[f32],
        output: &mut Vec<f32>,
        mut speed_for_block: F,
    ) where
        F: FnMut(usize) -> f32,
    {
        let ch = self.channels;
        if self.input.is_empty() && !input.is_empty() {
            // Pad leading `(HALF_TAPS - 1)` frames with zeros so tap 0 is valid
            // from the very first input sample without losing frames.
            self.input.resize((HALF_TAPS - 1) * ch, 0.0);
        }

        // Query initial speed and update anti-aliasing filter BEFORE filtering
        // the incoming chunk so the first sped-up buffer is properly band-limited.
        let mut speed = speed_for_block(0);
        self.update_aa_filter(speed);

        let append_start = self.input.len();
        self.input.extend_from_slice(input);
        if self.aa_active {
            for frame in self.input[append_start..].chunks_exact_mut(ch) {
                for (c, sample) in frame.iter_mut().enumerate() {
                    let x = f64::from(*sample);
                    let y = self.aa_b0 * x + self.aa_z1[c];
                    self.aa_z1[c] = self.aa_b1 * x - self.aa_a1 * y + self.aa_z2[c];
                    self.aa_z2[c] = self.aa_b2 * x - self.aa_a2 * y;
                    *sample = y as f32;
                }
            }
        }

        let mut block_frames = 0_usize;

        loop {
            let avail = self.available_frames();
            let int_pos = self.cursor.floor() as usize;
            if int_pos + HALF_TAPS + 1 > avail {
                break;
            }
            if block_frames >= SLEW_BLOCK_FRAMES {
                speed = speed_for_block(block_frames);
                self.update_aa_filter(speed);
                block_frames = 0;
            }

            let frac = (self.cursor - int_pos as f64) as f32;
            let phase = ((frac * PHASES as f32).round() as usize).min(PHASES - 1);
            let kernel = &self.table[phase];
            let base_frame = self.read_frame + int_pos - (HALF_TAPS - 1);

            output.reserve(ch);
            for c in 0..ch {
                let mut acc = 0.0_f32;
                for (t, &w) in kernel.iter().enumerate() {
                    acc += self.input[(base_frame + t) * ch + c] * w;
                }
                output.push(acc);
            }

            self.cursor += f64::from(speed);
            block_frames += 1;

            let next_int = self.cursor.floor() as usize;
            let keep_before = HALF_TAPS - 1;
            if next_int > keep_before {
                let advance = next_int - keep_before;
                self.read_frame += advance;
                self.cursor -= advance as f64;
            }
            if self.read_frame >= 2_048 {
                self.input.drain(..self.read_frame * ch);
                self.read_frame = 0;
            }
        }

        if block_frames > 0 {
            let _ = speed_for_block(block_frames);
        }
    }

    pub(super) fn flush(&mut self, output: &mut Vec<f32>, final_speed: f32) {
        if !self.input.is_empty() {
            let pad = vec![0.0_f32; (HALF_TAPS + 1) * self.channels];
            self.process_with_slew(&pad, output, |_| final_speed);
        }
        self.reset();
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(super) fn drain_for_passthrough(
        &mut self,
        xfade_tail: &mut Vec<f32>,
        passthrough_out: &mut Vec<f32>,
    ) {
        xfade_tail.clear();
        let next_frame = self.read_frame + self.cursor.max(0.0).floor() as usize;
        let next_sample = next_frame.saturating_mul(self.channels);
        if next_sample < self.input.len() {
            passthrough_out.extend_from_slice(&self.input[next_sample..]);
        }
        self.reset();
    }

    fn update_aa_filter(&mut self, speed: f32) {
        if (speed - self.aa_last_speed).abs() < 0.02 {
            return;
        }
        self.aa_last_speed = speed;
        if speed <= 1.05 {
            if self.aa_active {
                self.aa_active = false;
                self.aa_z1.fill(0.0);
                self.aa_z2.fill(0.0);
            }
            return;
        }
        // Place Butterworth cutoff at 0.44 * sr / speed to suppress aliasing.
        let cutoff =
            (0.44 * self.sample_rate / f64::from(speed)).clamp(1_000.0, self.sample_rate * 0.46);
        let w0 = F64_TAU * cutoff / self.sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let inv = 1.0 / a0;
        self.aa_b0 = ((1.0 - cos_w0) * 0.5) * inv;
        self.aa_b1 = (1.0 - cos_w0) * inv;
        self.aa_b2 = self.aa_b0;
        self.aa_a1 = (-2.0 * cos_w0) * inv;
        self.aa_a2 = (1.0 - alpha) * inv;
        self.aa_active = true;
    }
}

#[inline]
fn lanczos(x: f32, a: f32) -> f32 {
    let ax = x.abs();
    if ax < 1e-6 {
        1.0
    } else if ax >= a {
        0.0
    } else {
        let px = PI * x;
        let px_a = px / a;
        (px.sin() / px) * (px_a.sin() / px_a)
    }
}
