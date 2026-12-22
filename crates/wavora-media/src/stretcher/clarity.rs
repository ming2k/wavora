//! Subtle psychoacoustic clarity compensator for sped-up pitch-preserving playback.
//!
//! At 1.25×–2.0× speed, note and syllable durations shrink while reverberant
//! low-mid energy (150–250 Hz) overlaps subsequent onsets, increasing forward
//! and backward temporal masking and causing listening fatigue.
//!
//! This lightweight two-biquad filter (DF-II Transposed in `f64`) stays 100%
//! bypassed at `speed <= 1.05` (or in `Tape` mode) and smoothly scales up to
//! `-1.2 dB @ 200 Hz` (mud relief) and `+1.0 dB @ 3.2 kHz` (articulation) at
//! `2.0×`. The voicing is intentionally conservative so playback sounds
//! naturally clearer rather than noticeably equalized.

use std::f64::consts::TAU;

const ACTIVE_THRESHOLD: f32 = 1.05;
const MUD_FREQ_HZ: f64 = 200.0;
const MUD_Q: f64 = 1.0;
const MUD_MAX_CUT_DB: f64 = -1.2;

const CLARITY_FREQ_HZ: f64 = 3_200.0;
const CLARITY_Q: f64 = 0.9;
const CLARITY_MAX_BOOST_DB: f64 = 1.0;

#[derive(Debug, Clone, Copy)]
struct PeakingCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl PeakingCoeffs {
    const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn peaking(sample_rate: f64, freq_hz: f64, q: f64, gain_db: f64) -> Self {
        if gain_db.abs() < 1e-3 || freq_hz >= sample_rate * 0.48 {
            return Self::IDENTITY;
        }
        let w0 = TAU * freq_hz / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let a = 10.0_f64.powf(gain_db / 40.0);
        let alpha = sin_w0 / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        let inv = 1.0 / a0;
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn tick(&mut self, x: f64, c: &PeakingCoeffs) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

pub(super) struct ClarityCompensator {
    sample_rate: f64,
    channels: usize,
    last_speed: f32,
    active: bool,
    mud: PeakingCoeffs,
    clarity: PeakingCoeffs,
    states: Vec<[BiquadState; 2]>,
}

impl ClarityCompensator {
    pub(super) fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        Self {
            sample_rate: f64::from(sample_rate.max(8_000)),
            channels,
            last_speed: 1.0,
            active: false,
            mud: PeakingCoeffs::IDENTITY,
            clarity: PeakingCoeffs::IDENTITY,
            states: vec![[BiquadState::default(); 2]; channels],
        }
    }

    pub(super) fn reset(&mut self) {
        self.last_speed = 1.0;
        self.active = false;
        self.mud = PeakingCoeffs::IDENTITY;
        self.clarity = PeakingCoeffs::IDENTITY;
        for ch in &mut self.states {
            *ch = [BiquadState::default(); 2];
        }
    }

    pub(super) fn process(&mut self, samples: &mut [f32], speed: f32, enabled: bool) {
        if !enabled || speed <= ACTIVE_THRESHOLD {
            if self.active {
                self.reset();
            }
            return;
        }
        if (speed - self.last_speed).abs() >= 0.015 || !self.active {
            self.last_speed = speed;
            let t =
                f64::from(((speed - ACTIVE_THRESHOLD) / (2.0 - ACTIVE_THRESHOLD)).clamp(0.0, 1.0));
            self.mud =
                PeakingCoeffs::peaking(self.sample_rate, MUD_FREQ_HZ, MUD_Q, MUD_MAX_CUT_DB * t);
            self.clarity = PeakingCoeffs::peaking(
                self.sample_rate,
                CLARITY_FREQ_HZ,
                CLARITY_Q,
                CLARITY_MAX_BOOST_DB * t,
            );
            self.active = true;
        }

        let ch = self.channels;
        for frame in samples.chunks_exact_mut(ch) {
            for (c, sample) in frame.iter_mut().enumerate() {
                let x = f64::from(*sample);
                let y = self.states[c][0].tick(x, &self.mud);
                let z = self.states[c][1].tick(y, &self.clarity);
                #[allow(clippy::cast_possible_truncation)]
                {
                    *sample = z as f32;
                }
            }
        }
    }
}
