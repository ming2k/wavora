//! Stereo identity phase-locked vocoder with bass-safe transient reset.
//!
//! Designed for polyphonic music playback across 0.5×–2.0× speed:
//! - Sample-rate-normalized power-of-2 FFT (`~42 ms` window) with 75% overlap
//!   and exact COLA `sqrt(Hann)` analysis/synthesis windows (`0.0 dB` unity gain).
//! - Pre-padded 3-hop STFT priming & trailing zero-padded EOS flush so the very
//!   first and very last samples of a stream reconstruct at full 4-window COLA
//!   amplitude with zero fade-in dip and zero truncated ending.
//! - Joint-energy spectral peak detection + Laroche–Dolson vertical identity
//!   phase locking, with per-peak `sin_cos()` caching (zero trig in the
//!   per-channel synthesis loop) and identical per-bin phase rotation across
//!   all channels so stereo IPD stays rock-solid.
//! - Scale-invariant log-compressed high-frequency spectral-flux transient
//!   detector that resets phase above `~300 Hz` while preserving continuous
//!   sub-bass/bass phase below `~300 Hz` to avoid low-end clicks.

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Refractory hops after a transient reset (~32 ms at 48 kHz) so decay tails
/// do not re-trigger resets.
const TRANSIENT_COOLDOWN_HOPS: u8 = 3;
/// Minimum relative log-flux ratio over the running EMA to trigger a phase reset.
const TRANSIENT_FLUX_RATIO: f32 = 2.4;
/// Minimum normalized relative HF flux floor (works for both broadband drums
/// and narrowband piano/pluck attacks across any loudness level).
const TRANSIENT_FLUX_FLOOR: f32 = 0.12;
/// High-frequency cutoff (Hz) above which spectral flux is integrated for
/// percussive onset detection.
const TRANSIENT_MIN_HZ: f32 = 1_500.0;
/// Frequency below which phase stays continuous even during HF transient resets,
/// preventing low-end bass clicks when a hi-hat or snare hits.
const BASS_PROTECT_HZ: f32 = 300.0;

pub(super) struct PhaseVocoder {
    channels: usize,
    fft_size: usize,
    synthesis_hop: usize,
    bins: usize,
    hf_start_bin: usize,
    bass_protect_bin: usize,
    inv_norm: f32,
    window: Vec<f32>,
    r2c: Arc<dyn RealToComplex<f32>>,
    c2r: Arc<dyn ComplexToReal<f32>>,
    r2c_scratch: Vec<Complex<f32>>,
    c2r_scratch: Vec<Complex<f32>>,
    time_buf: Vec<f32>,
    /// Current analysis spectrum per channel (`[ch][bin]`).
    curr_spec: Vec<Vec<Complex<f32>>>,
    /// Previous analysis spectrum per channel (`[ch][bin]`).
    prev_spec: Vec<Vec<Complex<f32>>>,
    /// Working spectrum for synthesis IFFT.
    synth_spec: Vec<Complex<f32>>,
    /// Per-bin joint power (`sum_c |X_c[k]|^2`).
    power: Vec<f32>,
    /// Previous frame's normalized log-magnitude, for scale-invariant flux.
    prev_log_mag: Vec<f32>,
    /// Per-bin shared phase rotation `rot[k]` applied identically to every
    /// channel to preserve stereo IPD.
    rot_prev: Vec<f32>,
    rot_curr: Vec<f32>,
    /// Precomputed unit phasor (`cos(rot_curr[k])`, `sin(rot_curr[k])`), computed
    /// once per spectral peak rather than per bin × per channel.
    phasor_re: Vec<f32>,
    phasor_im: Vec<f32>,
    /// Detected spectral peak bin indices (reused per hop, zero allocation).
    peaks: Vec<usize>,
    /// Unconsumed interleaved input samples, read from `read_frame`.
    input: Vec<f32>,
    read_frame: usize,
    /// Fractional frame offset relative to `read_frame` for the next analysis window.
    cursor: f64,
    prev_abs_frame: Option<u64>,
    consumed_abs_frames: u64,
    /// Interleaved overlap-add accumulation buffer (`fft_size * channels`).
    ola: Vec<f32>,
    /// Number of leading pre-padded warm-up hops still to discard (3 on start).
    warmup_hops: u8,
    primed: bool,
    has_prev: bool,
    flux_ema: f32,
    transient_cooldown: u8,
}

impl PhaseVocoder {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(super) fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let sr = sample_rate.max(8_000);
        // Keep ~42 ms window across 44.1k / 48k / 96k / 192k so frequency
        // resolution and hop cadence stay consistent without O(sr^2) blowup.
        let fft_size: usize = if sr <= 52_000 {
            2_048
        } else if sr <= 104_000 {
            4_096
        } else {
            8_192
        };
        let synthesis_hop = fft_size / 4;
        let bins = fft_size / 2 + 1;
        let hf_start_bin = ((TRANSIENT_MIN_HZ * fft_size as f32 / sr as f32).round() as usize)
            .clamp(1, bins.saturating_sub(2));
        let bass_protect_bin = ((BASS_PROTECT_HZ * fft_size as f32 / sr as f32).round() as usize)
            .clamp(1, hf_start_bin);

        // Analysis * synthesis = Hann(n). With 75% overlap (hop = N/4),
        // sum_{m=0..3} Hann(n + m*N/4) == 2.0 identically.
        let window: Vec<f32> = (0..fft_size)
            .map(|i| {
                let phase = TAU * (i as f32) / (fft_size as f32);
                (0.5 * (1.0 - phase.cos())).max(0.0).sqrt()
            })
            .collect();
        let inv_norm = 1.0 / (2.0 * fft_size as f32);

        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(fft_size);
        let c2r = planner.plan_fft_inverse(fft_size);
        let r2c_scratch = r2c.make_scratch_vec();
        let c2r_scratch = c2r.make_scratch_vec();

        Self {
            channels,
            fft_size,
            synthesis_hop,
            bins,
            hf_start_bin,
            bass_protect_bin,
            inv_norm,
            window,
            r2c,
            c2r,
            r2c_scratch,
            c2r_scratch,
            time_buf: vec![0.0; fft_size],
            curr_spec: vec![vec![Complex::new(0.0, 0.0); bins]; channels],
            prev_spec: vec![vec![Complex::new(0.0, 0.0); bins]; channels],
            synth_spec: vec![Complex::new(0.0, 0.0); bins],
            power: vec![0.0; bins],
            prev_log_mag: vec![0.0; bins],
            rot_prev: vec![0.0; bins],
            rot_curr: vec![0.0; bins],
            phasor_re: vec![1.0; bins],
            phasor_im: vec![0.0; bins],
            peaks: Vec::with_capacity(bins / 4),
            input: Vec::with_capacity(fft_size * channels * 4),
            read_frame: 0,
            cursor: 0.0,
            prev_abs_frame: None,
            consumed_abs_frames: 0,
            ola: vec![0.0; fft_size * channels],
            warmup_hops: 3,
            primed: false,
            has_prev: false,
            flux_ema: 0.05,
            transient_cooldown: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.input.clear();
        self.read_frame = 0;
        self.cursor = 0.0;
        self.prev_abs_frame = None;
        self.consumed_abs_frames = 0;
        self.ola.fill(0.0);
        self.prev_log_mag.fill(0.0);
        self.rot_prev.fill(0.0);
        self.rot_curr.fill(0.0);
        self.phasor_re.fill(1.0);
        self.phasor_im.fill(0.0);
        for spec in &mut self.prev_spec {
            spec.fill(Complex::new(0.0, 0.0));
        }
        self.warmup_hops = 3;
        self.primed = false;
        self.has_prev = false;
        self.flux_ema = 0.05;
        self.transient_cooldown = 0;
    }

    /// Exact source-timeline lookahead buffered inside the vocoder.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(super) fn latency_frames(&self) -> usize {
        if !self.primed {
            return 0;
        }
        let buffered = self.available_frames().saturating_sub(self.cursor_frame());
        // Account for the 3-hop OLA pipeline depth.
        buffered.saturating_add(self.fft_size - self.synthesis_hop)
    }

    pub(super) fn available_frames(&self) -> usize {
        (self.input.len() / self.channels).saturating_sub(self.read_frame)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn cursor_frame(&self) -> usize {
        self.cursor.max(0.0).floor() as usize
    }

    /// Appends interleaved input and synthesizes as many hops as available,
    /// calling `speed_for_hop` before each hop so the outer controller can
    /// slew speed smoothly.
    #[allow(clippy::cast_precision_loss)]
    pub(super) fn process_with_slew<F>(
        &mut self,
        input: &[f32],
        output: &mut Vec<f32>,
        mut speed_for_hop: F,
    ) where
        F: FnMut(usize) -> f32,
    {
        if !self.primed && !input.is_empty() {
            // Prepend 3 hops of zeros so the very first real sample reaches
            // full 4-window COLA overlap when warmup_hops finishes.
            let pad = (self.fft_size - self.synthesis_hop) * self.channels;
            self.input.resize(pad, 0.0);
            self.primed = true;
            self.warmup_hops = 3;
        }
        self.input.extend_from_slice(input);
        self.run_available_hops(output, &mut speed_for_hop);
    }

    /// Synthesizes through all remaining buffered input at EOS by padding
    /// trailing zeros, so the end of the track is never truncated.
    pub(super) fn flush(&mut self, output: &mut Vec<f32>, final_speed: f32) {
        if self.primed {
            // Pad enough zeros to push every remaining real sample through
            // the 4-window overlap-add pipeline.
            let pad_frames = self.fft_size + self.synthesis_hop;
            self.input
                .resize(self.input.len() + pad_frames * self.channels, 0.0);
            self.run_available_hops(output, &mut |_| final_speed);
        }
        self.reset();
    }

    /// Transitions cleanly back to 1.0× passthrough without skipping a single
    /// source sample: emits the remaining overlap tail into `xfade_tail` and
    /// appends the exact unconsumed raw source frames into `passthrough_out`.
    pub(super) fn drain_for_passthrough(
        &mut self,
        xfade_tail: &mut Vec<f32>,
        passthrough_out: &mut Vec<f32>,
    ) {
        if !self.primed {
            self.reset();
            return;
        }
        // The next emitted frame in `ola` aligns with `read_frame + cursor_frame`
        // minus the 3-hop OLA delay (already accounted for by the leading pad).
        let tail_samples = (self.fft_size - self.synthesis_hop) * self.channels;
        xfade_tail.clear();
        xfade_tail.extend_from_slice(&self.ola[..tail_samples]);

        // Unconsumed real source frames start at `read_frame + cursor_frame`.
        let next_source_frame = self.read_frame + self.cursor_frame();
        let next_sample = next_source_frame.saturating_mul(self.channels);
        if next_sample < self.input.len() {
            passthrough_out.extend_from_slice(&self.input[next_sample..]);
        }
        self.reset();
    }

    #[allow(clippy::cast_precision_loss)]
    fn run_available_hops<F>(&mut self, output: &mut Vec<f32>, speed_for_hop: &mut F)
    where
        F: FnMut(usize) -> f32,
    {
        let ch = self.channels;
        let n = self.fft_size;
        let hop = self.synthesis_hop;

        loop {
            let rel_start = self.cursor_frame();
            let avail = self.available_frames();
            if rel_start + n > avail {
                break;
            }

            let speed = if self.warmup_hops > 0 {
                // Keep warmup hops strictly at 1.0 so the leading zero pad
                // aligns identically with frame 0 of the real signal.
                1.0
            } else {
                speed_for_hop(hop)
            };
            let abs_start = self.consumed_abs_frames + (rel_start as u64);
            let frame_off = (self.read_frame + rel_start) * ch;

            self.process_hop(frame_off, abs_start, output);

            self.cursor += (hop as f64) * f64::from(speed);

            let next_rel = self.cursor_frame();
            if next_rel > 0 {
                self.read_frame += next_rel;
                self.consumed_abs_frames += next_rel as u64;
                self.cursor -= next_rel as f64;
            }
            if self.read_frame >= n * 4 {
                self.input.drain(..self.read_frame * ch);
                self.read_frame = 0;
            }
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn process_hop(&mut self, frame_off: usize, abs_start: u64, output: &mut Vec<f32>) {
        let ch = self.channels;
        let n = self.fft_size;
        let hop = self.synthesis_hop;
        let bins = self.bins;

        // 1. Window each channel and run forward real FFT.
        for c in 0..ch {
            for i in 0..n {
                self.time_buf[i] = self.input[frame_off + i * ch + c] * self.window[i];
            }
            let _ = self.r2c.process_with_scratch(
                &mut self.time_buf,
                &mut self.curr_spec[c],
                &mut self.r2c_scratch,
            );
        }

        // 2. Joint power + scale-invariant log-compressed HF spectral flux.
        let mut total_power = 0.0_f32;
        for k in 0..bins {
            let mut p = 0.0_f32;
            for spec in &self.curr_spec {
                let z = spec[k];
                p += z.re * z.re + z.im * z.im;
            }
            self.power[k] = p;
            total_power += p;
        }
        let inv_rms = 1.0 / ((total_power / bins as f32).sqrt() + 1e-6);

        let mut hf_flux = 0.0_f32;
        let mut hf_mag_sum = 0.0_f32;
        for k in 0..bins {
            let log_mag = (1.0 + 10.0 * self.power[k].sqrt() * inv_rms).ln();
            if k >= self.hf_start_bin {
                hf_mag_sum += log_mag;
                if self.has_prev {
                    let diff = log_mag - self.prev_log_mag[k];
                    if diff > 0.0 {
                        hf_flux += diff;
                    }
                }
            }
            self.prev_log_mag[k] = log_mag;
        }
        // Normalize by current HF spectral mass rather than bin count so both
        // broadband hits (snare/cymbal) and narrowband attacks (piano/pluck)
        // trigger reliably at any track loudness.
        hf_flux /= hf_mag_sum.max(1.0);

        let is_transient = if self.has_prev && total_power > 1e-9 {
            let triggered = self.transient_cooldown == 0
                && hf_flux > TRANSIENT_FLUX_FLOOR
                && hf_flux > self.flux_ema * TRANSIENT_FLUX_RATIO;
            self.flux_ema = self.flux_ema * 0.85 + hf_flux * 0.15;
            if triggered {
                self.transient_cooldown = TRANSIENT_COOLDOWN_HOPS;
            } else {
                self.transient_cooldown = self.transient_cooldown.saturating_sub(1);
            }
            triggered
        } else {
            self.flux_ema = hf_flux.max(0.05);
            false
        };

        // 3. Joint stereo identity phase locking with bass-safe transient reset.
        let actual_ana_hop = self
            .prev_abs_frame
            .map_or(hop as f32, |prev| abs_start.saturating_sub(prev) as f32);

        if !self.has_prev || actual_ana_hop < 0.5 {
            self.rot_curr.fill(0.0);
            self.phasor_re.fill(1.0);
            self.phasor_im.fill(0.0);
        } else {
            self.compute_peak_locked_rotations(actual_ana_hop, is_transient);
        }

        // 4. Apply cached per-bin phasor identically to every channel (zero trig
        //    inside this loop), inverse-FFT, window, and overlap-add.
        for c in 0..ch {
            self.synth_spec[0] = Complex::new(self.curr_spec[c][0].re, 0.0);
            self.synth_spec[bins - 1] = Complex::new(self.curr_spec[c][bins - 1].re, 0.0);
            let curr = &self.curr_spec[c];
            for k in 1..(bins - 1) {
                let cos_r = self.phasor_re[k];
                let sin_r = self.phasor_im[k];
                let z = curr[k];
                self.synth_spec[k] = Complex::new(
                    z.re * cos_r - z.im * sin_r,
                    z.re * sin_r + z.im * cos_r,
                );
            }
            let _ = self.c2r.process_with_scratch(
                &mut self.synth_spec,
                &mut self.time_buf,
                &mut self.c2r_scratch,
            );
            let scale = self.inv_norm;
            for i in 0..n {
                self.ola[i * ch + c] += self.time_buf[i] * self.window[i] * scale;
            }
        }

        // 5. Emit `synthesis_hop` completed frames (skipping the 3 leading zero
        //    warm-up hops) and shift OLA buffer.
        let hop_samples = hop * ch;
        if self.warmup_hops > 0 {
            self.warmup_hops -= 1;
        } else {
            output.extend_from_slice(&self.ola[..hop_samples]);
        }
        self.ola.copy_within(hop_samples.., 0);
        let tail_start = self.ola.len() - hop_samples;
        self.ola[tail_start..].fill(0.0);

        // 6. Save state for next hop.
        for c in 0..ch {
            self.prev_spec[c].copy_from_slice(&self.curr_spec[c]);
        }
        self.rot_prev.copy_from_slice(&self.rot_curr);
        self.prev_abs_frame = Some(abs_start);
        self.has_prev = true;
    }

    #[allow(clippy::cast_precision_loss)]
    fn compute_peak_locked_rotations(&mut self, actual_ana_hop: f32, is_transient: bool) {
        let bins = self.bins;
        let ch = self.channels;
        let n_f = self.fft_size as f32;
        let syn_hop_f = self.synthesis_hop as f32;
        let bass_limit = self.bass_protect_bin;

        // Detect spectral local maxima in joint power.
        self.peaks.clear();
        let search_end = if is_transient {
            // On a percussive transient, only propagate continuous phase in the
            // bass region (< ~300 Hz); mid/high bins reset cleanly to analysis phase.
            bass_limit.min(bins - 1)
        } else {
            bins - 1
        };
        for k in 1..search_end {
            let p = self.power[k];
            if p > 1e-12 && p > self.power[k - 1] && p >= self.power[k + 1] {
                self.peaks.push(k);
            }
        }

        // Default all bins to zero rotation (identity phasor = 1 + 0i).
        self.rot_curr.fill(0.0);
        self.phasor_re.fill(1.0);
        self.phasor_im.fill(0.0);

        if self.peaks.is_empty() {
            return;
        }

        let num_peaks = self.peaks.len();
        for idx in 0..num_peaks {
            let p = self.peaks[idx];
            // Energy-weighted inter-frame complex cross-product across all channels.
            let mut cross_re = 0.0_f32;
            let mut cross_im = 0.0_f32;
            for c in 0..ch {
                let curr = self.curr_spec[c][p];
                let prev = self.prev_spec[c][p];
                cross_re += curr.re * prev.re + curr.im * prev.im;
                cross_im += curr.im * prev.re - curr.re * prev.im;
            }
            let dphi = cross_im.atan2(cross_re);
            let expected = TAU * (p as f32) * actual_ana_hop / n_f;
            let dev = wrap_phase(dphi - expected);
            let omega = (expected + dev) / actual_ana_hop;
            let synth_advance = omega * syn_hop_f;
            let peak_rot = wrap_phase(self.rot_prev[p] + synth_advance - dphi);
            let (sin_r, cos_r) = peak_rot.sin_cos();

            // Lock all bins in this peak's region of influence to `peak_rot`.
            let region_start = if idx == 0 {
                1
            } else {
                usize::midpoint(self.peaks[idx - 1], p) + 1
            };
            let region_end = if idx + 1 == num_peaks {
                search_end
            } else {
                (usize::midpoint(p, self.peaks[idx + 1]) + 1).min(search_end)
            };
            self.rot_curr[region_start..region_end].fill(peak_rot);
            self.phasor_re[region_start..region_end].fill(cos_r);
            self.phasor_im[region_start..region_end].fill(sin_r);
        }
    }
}

/// Wraps an angle in radians into `(-PI, PI]`.
#[inline]
fn wrap_phase(mut angle: f32) -> f32 {
    angle = (angle + PI).rem_euclid(TAU) - PI;
    angle
}
