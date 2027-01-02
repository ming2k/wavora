//! Short volume and fader samples. Keep their queues independent of decoded music.
use super::{AudioError, AudioOutputDriver, build_audio_sink, make_element};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SAMPLE_RATE: i32 = 48_000;
const BLOCK_MS: u16 = 5;
const BLOCK_BYTES: usize = SAMPLE_RATE as usize * BLOCK_MS as usize / 1000 * 2;
const KEEP_ALIVE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sound {
    Step,
    Center,
    Volume,
}

impl Sound {
    // Mono, 48 kHz signed 16-bit little-endian. Each clip includes its own decay.
    fn pcm(self) -> &'static [u8] {
        match self {
            Self::Step => include_bytes!("../../assets/feedback/step.s16le"),
            Self::Center => include_bytes!("../../assets/feedback/center.s16le"),
            Self::Volume => include_bytes!("../../assets/feedback/volume.s16le"),
        }
    }

    fn accepts(self, last: Option<(Self, Instant)>, now: Instant) -> bool {
        let Some((previous, at)) = last else {
            return true;
        };
        (self != previous && matches!(self, Self::Center | Self::Volume))
            || now.saturating_duration_since(at) >= Duration::from_millis(60)
    }

    fn scaled(self, gain: f32) -> Vec<u8> {
        let gain = gain.clamp(0.0, 1.0);
        let mut data = self.pcm().to_vec();
        for sample in data.as_chunks_mut::<2>().0 {
            let v = i16::from_le_bytes(*sample);
            #[allow(clippy::cast_possible_truncation)]
            // Unit gain cannot exceed the input PCM range.
            let scaled = (f32::from(v) * gain).round() as i16;
            sample.copy_from_slice(&scaled.to_le_bytes());
        }
        data
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FeedbackCue {
    pub sound: Sound,
    pub gain: f32,
}

#[derive(Default)]
pub(super) struct FeedbackOutput {
    stream: Option<Stream>,
    retry_at: Option<Instant>,
}

impl FeedbackOutput {
    pub fn reset(&mut self) {
        self.stream = None;
    }

    pub fn poll_timeout(&self, playing: bool) -> Duration {
        let idle = Duration::from_millis(if playing { 16 } else { 250 });
        self.stream.as_ref().map_or(idle, |s| {
            idle.min(s.release_at.saturating_duration_since(Instant::now()))
        })
    }

    pub fn update(&mut self, cue: Option<FeedbackCue>, driver: &dyn AudioOutputDriver) {
        if let Err(error) = self.try_update(cue, Instant::now(), driver) {
            eprintln!("[wavora] audio feedback unavailable: {error}");
            self.reset();
            self.retry_at = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    fn try_update(
        &mut self,
        cue: Option<FeedbackCue>,
        now: Instant,
        driver: &dyn AudioOutputDriver,
    ) -> Result<(), AudioError> {
        if let Some(stream) = &self.stream {
            while let Some(msg) = stream.bus.pop() {
                if let gst::MessageView::Error(error) = msg.view() {
                    return Err(AudioError::Output(error.error().to_string()));
                }
            }
            if now >= stream.release_at {
                self.reset();
            }
        }
        let Some(cue) = cue else { return Ok(()) };
        if !cue.gain.is_finite() || cue.gain <= 0.0 || self.retry_at.is_some_and(|t| now < t) {
            return Ok(());
        }
        if self.stream.is_none() {
            self.stream = Some(Stream::new(now, driver)?);
        }
        if let Some(stream) = &mut self.stream {
            stream.play(cue, now);
        }
        Ok(())
    }
}

// Keep the sink clock running between detents. A sparse 14 ms buffer can
// underrun before the device finishes starting, especially on PulseAudio.
#[derive(Default)]
struct Samples {
    clip: Vec<u8>,
    cursor: usize,
}

impl Samples {
    fn read(&mut self, block: &mut [u8]) {
        let remaining = &self.clip[self.cursor..];
        let count = remaining.len().min(block.len());
        block[..count].copy_from_slice(&remaining[..count]);
        block[count..].fill(0);
        self.cursor += count;
    }
}

struct Stream {
    pipeline: gst::Pipeline,
    samples: Arc<Mutex<Samples>>,
    bus: gst::Bus,
    release_at: Instant,
    last: Option<(Sound, Instant)>,
}

impl Stream {
    fn new(now: Instant, driver: &dyn AudioOutputDriver) -> Result<Self, AudioError> {
        let caps = gst::Caps::builder("audio/x-raw")
            .field("format", "S16LE")
            .field("channels", 1_i32)
            .field("rate", SAMPLE_RATE)
            .field("layout", "interleaved")
            .build();
        let source = gst_app::AppSrc::builder()
            .caps(&caps)
            .format(gst::Format::Time)
            .is_live(true)
            .build();
        let samples = Arc::new(Mutex::new(Samples::default()));
        let reader = Arc::clone(&samples);
        let duration = gst::ClockTime::from_mseconds(u64::from(BLOCK_MS));
        let mut pts = gst::ClockTime::ZERO;
        source.set_callbacks(
            gst_app::AppSrcCallbacks::builder()
                .need_data(move |src, _| {
                    let mut block = vec![0; BLOCK_BYTES];
                    // Prime the device with two silent blocks before the first attack.
                    if pts >= duration + duration {
                        reader
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .read(&mut block);
                    }
                    let mut buffer = gst::Buffer::from_mut_slice(block);
                    buffer.make_mut().set_pts(pts);
                    buffer.make_mut().set_duration(duration);
                    pts += duration;
                    let _ = src.push_buffer(buffer);
                })
                .build(),
        );
        let convert = make_element("audioconvert", "feedback-convert")?;
        let resample = make_element("audioresample", "feedback-resample")?;
        let sink = build_audio_sink(driver, true)?;
        if sink.has_property("async") {
            sink.set_property("async", false);
        }
        if sink.has_property("processing-deadline") {
            sink.set_property("processing-deadline", 0_u64);
        }
        let pipeline = gst::Pipeline::with_name("wavora-feedback");
        let chain = [source.upcast_ref(), &convert, &resample, &sink];
        pipeline
            .add_many(chain)
            .map_err(|e| AudioError::Pipeline(e.to_string()))?;
        gst::Element::link_many(chain).map_err(|e| AudioError::Pipeline(e.to_string()))?;
        let bus = pipeline
            .bus()
            .ok_or_else(|| AudioError::Pipeline("missing feedback bus".to_owned()))?;
        let stream = Self {
            pipeline,
            samples,
            bus,
            release_at: now,
            last: None,
        };
        stream
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| AudioError::Output(e.to_string()))?;
        Ok(stream)
    }

    fn play(&mut self, cue: FeedbackCue, now: Instant) {
        // Replace stale samples instead of queueing a backlog during a sweep.
        if !cue.sound.accepts(self.last, now) {
            return;
        }
        let clip = cue.sound.scaled(cue.gain);
        *self
            .samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Samples { clip, cursor: 0 };
        self.last = Some((cue.sound, now));
        self.release_at = now + KEEP_ALIVE;
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_are_short_and_fade_to_silence() {
        for sound in [Sound::Step, Sound::Center, Sound::Volume] {
            let pcm = sound.pcm();
            assert_eq!(pcm.len() % 2, 0);
            assert!(pcm.len() <= 48 * 60 * 2);
            assert_eq!(&pcm[..2], &[0, 0]);
            assert_eq!(&pcm[pcm.len() - 2..], &[0, 0]);
            assert!(sound.scaled(0.0).iter().all(|&b| b == 0));
            assert_eq!(sound.scaled(1.0), pcm);
            let peak = |gain| {
                sound
                    .scaled(gain)
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|s| i16::from_le_bytes(*s).abs())
                    .max()
                    .unwrap()
            };
            assert!(peak(1.0) > 0);
            assert!((peak(0.5) * 2 - peak(1.0)).abs() <= 1);
        }
        assert!(Sound::Step.pcm().len() < Sound::Center.pcm().len());
        assert!(Sound::Center.pcm().len() < Sound::Volume.pcm().len());
    }

    #[test]
    fn fast_sweeps_skip_steps_but_keep_the_center_click() {
        let start = Instant::now();
        let last = Some((Sound::Step, start));
        let next = start + Duration::from_millis(18);
        assert!(!Sound::Step.accepts(last, next));
        assert!(Sound::Center.accepts(last, next));
        assert!(!Sound::Center.accepts(Some((Sound::Center, start)), next));
        assert!(Sound::Step.accepts(last, start + Duration::from_millis(60)));
        assert!(Sound::Volume.accepts(Some((Sound::Step, start)), next));
    }

    #[test]
    fn feedback_reaches_the_sink_and_returns_to_silence_between_cues() {
        gst::init().unwrap();
        let driver = super::super::DefaultAudioOutputDriver;
        let mut stream = Stream::new(Instant::now(), &driver).unwrap();
        let sink = stream.pipeline.by_name("wavora-test-sink").unwrap();
        let pad = sink.static_pad("sink").unwrap();
        let (tx, rx) = crossbeam_channel::bounded(64);
        let _probe = pad
            .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(buffer) = info.buffer() {
                    let data = buffer.map_readable().unwrap();
                    let _ = tx.try_send(data.as_slice().to_vec());
                }
                gst::PadProbeReturn::Ok
            })
            .unwrap();
        let mut now = Instant::now();
        for sound in [Sound::Volume, Sound::Step, Sound::Center] {
            let expected = sound.scaled(0.5);
            stream.play(FeedbackCue { sound, gain: 0.5 }, now);
            now += Duration::from_millis(100);
            let mut actual = Vec::new();
            for _ in 0..64 {
                let block = rx.recv_timeout(Duration::from_secs(2)).unwrap();
                if !actual.is_empty() || block.iter().any(|&v| v != 0) {
                    actual.extend(block);
                }
                if actual.len() >= expected.len() + BLOCK_BYTES {
                    break;
                }
            }
            assert!(actual.starts_with(&expected), "{sound:?}");
            assert!(actual[expected.len()..].iter().all(|&v| v == 0));
        }
    }

    #[test]
    fn reuse_live_sink_then_release_and_recreate_after_idle() {
        gst::init().unwrap();
        let driver = super::super::DefaultAudioOutputDriver;
        let mut output = FeedbackOutput::default();
        let now = Instant::now();
        let cue = Some(FeedbackCue {
            sound: Sound::Volume,
            gain: 0.5,
        });
        output.try_update(cue, now, &driver).unwrap();
        let pipeline = output.stream.as_ref().unwrap().pipeline.clone();
        output
            .try_update(cue, now + Duration::from_millis(100), &driver)
            .unwrap();
        assert_eq!(output.stream.as_ref().unwrap().pipeline, pipeline);
        output
            .try_update(None, now + KEEP_ALIVE + Duration::from_secs(1), &driver)
            .unwrap();
        assert!(output.stream.is_none());
        assert_eq!(pipeline.current_state(), gst::State::Null);
        output
            .try_update(cue, now + KEEP_ALIVE + Duration::from_secs(2), &driver)
            .unwrap();
        assert_ne!(output.stream.unwrap().pipeline, pipeline);
    }
}
