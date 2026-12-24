//! Bounded, disposable analysis tap. The playback thread shares a reference
//! to the already packed PCM buffer and never waits for spectral analysis.
use super::{AnalysisJob, TimedAnalysis};
use crossbeam_channel::{Receiver, Sender};
use wavora_audio_analysis::Analyzer;

const BLOCKS_PER_SECOND: u32 = 50;

pub(super) fn block_frames(rate: u32) -> usize {
    rate.div_ceil(BLOCKS_PER_SECOND) as usize
}

pub(super) fn run(
    rate: u32,
    channels: usize,
    jobs: &Receiver<AnalysisJob>,
    out: &Sender<TimedAnalysis>,
) {
    let mut tap = Tap::new(rate, channels);
    let mut next = None;
    while let Ok(job) = jobs.recv() {
        let Ok(map) = job.buffer.map_readable() else {
            continue;
        };
        let samples = map.as_chunks::<4>().0;
        // A seek, disabled analysis, or dropped job invalidates FIR history.
        if next != Some((job.generation, job.start_frame)) {
            tap.reset();
        }
        next = Some((
            job.generation,
            job.start_frame + (samples.len() / channels) as u64,
        ));
        tap.input
            .extend(samples.iter().copied().map(f32::from_ne_bytes));
        tap.process();
        if tap.due() {
            let features = tap.analyzer.analyze(&tap.window);
            let _ = out.try_send(TimedAnalysis {
                position_ns: job.position_ns,
                generation: job.generation,
                features,
            });
        }
    }
}

struct Tap {
    analyzer: Analyzer,
    channels: usize,
    factor: usize,
    taps: Vec<f32>,
    input: Vec<f32>,
    window: Vec<f32>,
    hop: usize,
    pending: usize,
}

impl Tap {
    fn new(rate: u32, channels: usize) -> Self {
        // Preserve 44.1/48 kHz families. Only the analysis copy is filtered.
        let factor = rate.div_ceil(48_000).max(1);
        let analysis_rate = rate / factor;
        let hop = block_frames(analysis_rate) * channels;
        let taps = low_pass(factor as usize);
        Self {
            analyzer: Analyzer::new(analysis_rate, channels),
            channels,
            factor: factor as usize,
            taps,
            input: Vec::new(),
            window: Vec::with_capacity(hop * 4),
            hop,
            pending: 0,
        }
    }

    fn reset(&mut self) {
        self.analyzer.reset();
        self.window.clear();
        self.pending = 0;
        self.input.clear();
        self.input
            .resize(self.taps.len().saturating_sub(1) * self.channels, 0.0);
    }

    fn process(&mut self) {
        let before = self.window.len();
        if self.factor == 1 {
            self.window.append(&mut self.input);
        } else {
            let width = self.taps.len() * self.channels;
            let step = self.factor * self.channels;
            let mut start = 0;
            while start + width <= self.input.len() {
                for ch in 0..self.channels {
                    let samples = self.input[start..start + width].chunks_exact(self.channels);
                    self.window.push(
                        samples
                            .zip(&self.taps)
                            .map(|(frame, w)| frame[ch] * w)
                            .sum(),
                    );
                }
                start += step;
            }
            self.input.drain(..start);
        }
        self.pending += self.window.len() - before;
        // At most one feature update per output block, using the newest
        // 40 ms. Bursts from time stretching never create a catch-up backlog.
        self.window
            .drain(..self.window.len().saturating_sub(2 * self.hop));
    }

    fn due(&mut self) -> bool {
        if self.pending < self.hop {
            return false;
        }
        self.pending %= self.hop;
        true
    }
}

/// Normalized symmetric windowed-sinc FIR, with a guard band below Nyquist.
#[allow(clippy::cast_precision_loss)]
fn low_pass(factor: usize) -> Vec<f32> {
    if factor == 1 {
        return Vec::new();
    }
    let half = 16 * factor;
    let cutoff = 0.45 / factor as f32;
    let mut taps: Vec<_> = (0..=2 * half)
        .map(|n| {
            let x = std::f32::consts::PI * (n as f32 - half as f32);
            if n == half {
                2.0 * cutoff
            } else {
                (2.0 * cutoff * x).sin() / x * (0.54 + 0.46 * (x / half as f32).cos())
            }
        })
        .collect();
    let sum = taps.iter().sum::<f32>();
    for w in &mut taps {
        *w /= sum;
    }
    taps
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates_share_a_time_window_and_filter_history_survives_blocks() {
        for rate in [8000, 44100, 48000, 88200, 96000, 176_400, 192_000] {
            let mut tap = Tap::new(rate, 2);
            tap.reset();
            for _ in 0..50 {
                tap.input
                    .extend(std::iter::repeat_n([1.0, -1.0], block_frames(rate)).flatten());
                tap.process();
                assert!(tap.due());
            }
            assert_eq!(tap.window.len(), tap.hop * 2);
            assert!(
                tap.window
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|f| (f[0] - 1.).abs() < 1e-4 && (f[1] + 1.).abs() < 1e-4)
            );
            tap.reset();
            tap.input.resize(block_frames(rate) * 2, 0.0);
            tap.process();
            assert!(tap.window.iter().all(|s| *s == 0.));
        }
    }

    #[test]
    fn rejects_alternating_samples_before_decimation() {
        let mut tap = Tap::new(192_000, 1);
        tap.reset();
        tap.input.extend([1., -1.].into_iter().cycle().take(19200));
        tap.process();
        assert!(tap.window.iter().all(|v| v.abs() < 0.002));
    }
}
