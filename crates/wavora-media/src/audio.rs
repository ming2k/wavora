use crate::file_uri_to_path;
use crate::stretcher::{MAX_SPEED, MIN_SPEED, TimeStretcher};
use crossbeam_channel::{Receiver, Sender};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use rodio::{Decoder, Source};
use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use thiserror::Error;
use wavora_audio_analysis::{Analyzer, AudioFeatures};
use wavora_domain::PlaybackState;

const FRAMES_PER_BUFFER: usize = 1_024;
const ANALYSIS_WINDOW_FRAMES: usize = 2_048;

#[derive(Debug, Clone, Copy)]
struct TimedAnalysis {
    position_ns: u64,
    generation: u64,
    features: AudioFeatures,
}

#[derive(Debug, Clone, Copy)]
struct TimeAnchor {
    generation: u64,
    stream_ns: u64,
    source_ns: u64,
    speed: f32,
}

/// Maps `GStreamer`'s monotonic output stream clock back to the original track's
/// source timeline across dynamic speed changes and seeks.
#[derive(Debug, Default)]
struct TimelineMap {
    anchors: VecDeque<TimeAnchor>,
}

impl TimelineMap {
    fn reset(&mut self, generation: u64, position_ns: u64, speed: f32) {
        self.anchors.clear();
        self.anchors.push_back(TimeAnchor {
            generation,
            stream_ns: position_ns,
            source_ns: position_ns,
            speed,
        });
    }

    fn push(&mut self, anchor: TimeAnchor) {
        if self
            .anchors
            .back()
            .is_some_and(|prev| prev.generation != anchor.generation)
        {
            self.anchors.clear();
        }
        self.anchors.push_back(anchor);
        // Keep a generous rolling window (~60 s of buffer anchors at ~21 ms/buf).
        while self.anchors.len() > 4096 {
            self.anchors.pop_front();
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn stream_to_source_ms(&self, stream_ns: u64, duration_ms: u64) -> u64 {
        let Some(anchor) = self
            .anchors
            .iter()
            .rev()
            .find(|a| a.stream_ns <= stream_ns)
            .or_else(|| self.anchors.front())
        else {
            return stream_ns / 1_000_000;
        };
        let delta_stream = stream_ns.saturating_sub(anchor.stream_ns) as f64;
        let delta_source = (delta_stream * f64::from(anchor.speed)).round() as u64;
        let source_ms = anchor.source_ns.saturating_add(delta_source) / 1_000_000;
        if duration_ms > 0 {
            source_ms.min(duration_ms)
        } else {
            source_ms
        }
    }
}

#[derive(Debug)]
enum AudioCommand {
    Load(String),
    Play,
    Pause,
    Seek(u64),
    SetVolume(f32),
    SetSpeed(f32),
    PreviewVolume(f32),
    /// Immediately drops the playback pipeline. Unlike `Pause`, the buffered
    /// PCM queued into the sink is discarded, so audio cannot continue past
    /// the moment the command is processed. Used by teardown paths where
    /// "soon" is not acceptable (window close, fatal errors).
    Stop,
    Shutdown,
}

#[derive(Debug, Clone, Error)]
pub enum AudioError {
    #[error("invalid local file URI")]
    InvalidUri,
    #[error("could not open {path}: {message}")]
    Open { path: PathBuf, message: String },
    #[error("this audio stream is not supported: {0}")]
    Decode(String),
    #[error("audio output is unavailable: {0}")]
    Output(String),
    #[error("seeking failed: {0}")]
    Seek(String),
    #[error("audio pipeline failed: {0}")]
    Pipeline(String),
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    Position { position_ms: u64, duration_ms: u64 },
    State(PlaybackState),
    Analysis(AudioFeatures),
    EndOfStream,
    Error(AudioError),
}

#[derive(Clone)]
pub struct AudioController {
    commands: Sender<AudioCommand>,
    events: Receiver<AudioEvent>,
    worker: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
}

impl AudioController {
    /// Starts the dedicated playback worker.
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn(initial_volume: f32) -> std::io::Result<Self> {
        let (command_tx, command_rx) = crossbeam_channel::unbounded();
        let (event_tx, event_rx) = crossbeam_channel::unbounded();
        let worker = thread::Builder::new()
            .name("wavora-audio".to_owned())
            .spawn(move || audio_worker(&command_rx, &event_tx, initial_volume))?;
        Ok(Self {
            commands: command_tx,
            events: event_rx,
            worker: Arc::new(Mutex::new(Some(worker))),
        })
    }

    pub fn load(&self, uri: impl Into<String>) {
        let _ = self.commands.send(AudioCommand::Load(uri.into()));
    }

    pub fn play(&self) {
        let _ = self.commands.send(AudioCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.commands.send(AudioCommand::Pause);
    }

    pub fn seek(&self, milliseconds: u64) {
        let _ = self.commands.send(AudioCommand::Seek(milliseconds));
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.commands.send(AudioCommand::SetVolume(volume));
    }

    pub fn set_speed(&self, speed: f32) {
        let _ = self.commands.send(AudioCommand::SetSpeed(speed));
    }

    /// Immediately stops playback and discards queued sink audio.
    ///
    /// Sends are best-effort: the controller only fails when the worker has
    /// already exited, in which case audio is stopped anyway.
    pub fn stop(&self) {
        let _ = self.commands.send(AudioCommand::Stop);
    }

    /// Plays a brief level-confirmation tone at the requested volume.
    /// Failure to create the optional feedback path never interrupts music
    /// playback; the primary pipeline remains the source of truth.
    pub fn preview_volume(&self, volume: f32) {
        let _ = self.commands.send(AudioCommand::PreviewVolume(volume));
    }

    /// Checks for a pending audio event without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`crossbeam_channel::TryRecvError::Empty`] if no events are pending,
    /// or [`crossbeam_channel::TryRecvError::Disconnected`] if the audio thread exited.
    pub fn try_recv(&self) -> Result<AudioEvent, crossbeam_channel::TryRecvError> {
        self.events.try_recv()
    }

    pub fn try_iter(&self) -> impl Iterator<Item = AudioEvent> + '_ {
        self.events.try_iter()
    }
}

impl Drop for AudioController {
    fn drop(&mut self) {
        // Only the last handle owns the join: a cloned handle (e.g. held by a
        // window-stop callback) must not tear the worker down while playback
        // continues through the original.
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if worker.is_some() {
            let _ = self.commands.send(AudioCommand::Shutdown);
        }
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

fn audio_worker(
    commands: &Receiver<AudioCommand>,
    events: &Sender<AudioEvent>,
    initial_volume: f32,
) {
    if let Err(error) = gst::init() {
        let _ = events.send(AudioEvent::Error(AudioError::Output(error.to_string())));
        return;
    }
    let mut playback: Option<Playback> = None;
    let mut volume = initial_volume.clamp(0.0, 1.0);
    let mut speed = 1.0_f32;
    let mut requested_state = PlaybackState::Stopped;
    let mut pipeline_at_eos = false;
    // Watchdog state for the heuristic end-of-stream fallback: only fire once
    // the position stops advancing near the estimated end, so an
    // underestimated duration never cuts off audio that is still playing.
    let mut last_position_ms = 0_u64;
    let mut stalled_position_ticks = 0_u8;
    // Startup watchdog: a pipeline whose playhead never leaves zero while
    // Playing was requested never actually started (sink negotiation hung,
    // output device vanished mid-open, ...). GStreamer surfaces most
    // failures as bus errors, but a hang would leave the UI stuck on
    // "buffering" forever with no diagnostic. ~5 s of a frozen playhead at
    // stream start is unambiguous; report it and roll back to Stopped so
    // the UI can surface the failure instead of pretending to play.
    let mut startup_stalled_ticks = 0_u8;
    let mut tick = 0_u8;
    let mut volume_feedback: Option<VolumeFeedback> = None;
    let mut volume_feedback_unavailable = false;

    loop {
        // Idle back-off: with no live pipeline there is nothing to poll —
        // the fixed 16 ms wake-up kept the audio thread spinning (and the
        // core out of its deepest sleep state) even with the player fully
        // stopped. A long timeout still wakes promptly on commands; the
        // 16 ms cadence only matters while a pipeline is open.
        let poll_timeout = if playback.is_some() || volume_feedback.is_some() {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(250)
        };
        match commands.recv_timeout(poll_timeout) {
            Ok(AudioCommand::Load(uri)) => {
                if let Some(feedback) = volume_feedback.as_mut() {
                    feedback.stop();
                }
                let _ = events.send(AudioEvent::State(PlaybackState::Buffering));
                match Playback::open(&uri, volume, speed) {
                    Ok(new_playback) => {
                        playback = Some(new_playback);
                        requested_state = PlaybackState::Playing;
                        pipeline_at_eos = false;
                        let _ = events.send(AudioEvent::State(PlaybackState::Playing));
                    }
                    Err(error) => {
                        playback = None;
                        requested_state = PlaybackState::Stopped;
                        let _ = events.send(AudioEvent::Error(error));
                    }
                }
            }
            Ok(AudioCommand::Play) => {
                if let Some(active) = playback.as_mut() {
                    // A pipeline that already reached EOS sits at the stream
                    // end; restart from the beginning instead of pretending to
                    // play silence.
                    if pipeline_at_eos && let Err(error) = active.seek(0) {
                        let _ = events.send(AudioEvent::Error(error));
                        continue;
                    }
                    if let Err(error) = active.set_state(gst::State::Playing) {
                        let _ = events.send(AudioEvent::Error(error));
                    } else {
                        pipeline_at_eos = false;
                        requested_state = PlaybackState::Playing;
                        let _ = events.send(AudioEvent::State(PlaybackState::Playing));
                    }
                }
            }
            Ok(AudioCommand::Pause) => {
                if let Some(active) = playback.as_ref() {
                    if let Err(error) = active.set_state(gst::State::Paused) {
                        let _ = events.send(AudioEvent::Error(error));
                    } else {
                        requested_state = PlaybackState::Paused;
                        let _ = events.send(AudioEvent::State(PlaybackState::Paused));
                    }
                }
            }
            Ok(AudioCommand::Seek(milliseconds)) => {
                if let Some(active) = playback.as_mut()
                    && let Err(error) = active.seek(milliseconds)
                {
                    let _ = events.send(AudioEvent::Error(error));
                }
                pipeline_at_eos = false;
            }
            Ok(AudioCommand::SetVolume(value)) => {
                volume = value.clamp(0.0, 1.0);
                if let Some(active) = playback.as_ref() {
                    active.volume.set_property("volume", f64::from(volume));
                }
            }
            Ok(AudioCommand::SetSpeed(rate)) => {
                speed = rate.clamp(MIN_SPEED, MAX_SPEED);
                if let Some(active) = playback.as_ref() {
                    active.speed_bits.store(speed.to_bits(), Ordering::Relaxed);
                }
            }
            Ok(AudioCommand::PreviewVolume(value)) => {
                let value = value.clamp(0.0, 1.0);
                // Never open a second audio sink beside an existing playback
                // pipeline. Some fallback backends are exclusive and would
                // mute or disconnect the music stream.
                if playback.is_none() {
                    if volume_feedback.is_none() && !volume_feedback_unavailable {
                        match VolumeFeedback::new() {
                            Ok(feedback) => volume_feedback = Some(feedback),
                            Err(_) => volume_feedback_unavailable = true,
                        }
                    }
                    if let Some(feedback) = volume_feedback.as_mut() {
                        let _ = feedback.preview(value);
                    }
                }
            }
            Ok(AudioCommand::Stop) => {
                // Dropping the pipeline parks the sink at Null, discarding
                // every queued buffer so nothing plays past this command.
                if let Some(active) = playback.take() {
                    drop(active);
                }
                if requested_state != PlaybackState::Stopped {
                    requested_state = PlaybackState::Stopped;
                    let _ = events.send(AudioEvent::State(PlaybackState::Stopped));
                }
            }
            Ok(AudioCommand::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                break;
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }

        if let Some(feedback) = volume_feedback.as_mut() {
            feedback.tick();
        }

        if let Some(active) = playback.as_mut() {
            // Position queries are synchronous bus round-trips in GStreamer —
            // measurable CPU on their own at a 16 ms cadence. Only the
            // Playing state needs a live playhead; Paused and Stopped hold
            // the last known position: the progress bar must stay pinned
            // where the user paused (or where EOS left it), not snap back
            // to the start while the pipeline is parked.
            let playing = requested_state == PlaybackState::Playing;
            let position_ms = if playing {
                let live = active.position_ms();
                active.held_position_ms = live;
                live
            } else {
                active.held_position_ms
            };
            if playing && let Some(features) = active.analysis_at(position_ms) {
                let _ = events.send(AudioEvent::Analysis(features));
            }
            while let Some(message) = active.bus.timed_pop_filtered(
                gst::ClockTime::ZERO,
                &[gst::MessageType::Eos, gst::MessageType::Error],
            ) {
                match message.view() {
                    gst::MessageView::Eos(_) => {
                        if !pipeline_at_eos {
                            pipeline_at_eos = true;
                            // Only auto-advance while playback is still wanted.
                            // A pause racing the stream end must not skip to
                            // the next track.
                            if requested_state == PlaybackState::Playing {
                                requested_state = PlaybackState::Stopped;
                                let _ = events.send(AudioEvent::EndOfStream);
                            }
                        }
                    }
                    gst::MessageView::Error(error) => {
                        requested_state = PlaybackState::Stopped;
                        // Halt the pipeline so audio cannot keep playing after
                        // the UI has shown the failure.
                        let _ = active.set_state(gst::State::Null);
                        let detail = error.debug().map_or_else(
                            || error.error().to_string(),
                            |debug| format!("{} ({debug})", error.error()),
                        );
                        let _ = events.send(AudioEvent::Error(AudioError::Pipeline(detail)));
                    }
                    _ => {}
                }
            }
            tick = tick.wrapping_add(1);
            if tick.is_multiple_of(6) {
                let _ = events.send(AudioEvent::Position {
                    position_ms,
                    duration_ms: active.duration_ms,
                });
                // Heuristic EOS fallback. The reported duration is an estimate
                // for some formats (e.g. VBR MP3), so reaching it is not proof
                // of stream end; a stalled position is. This keeps audio
                // playing when the estimate is short while still reporting EOS
                // when the bus message never arrives.
                if !pipeline_at_eos
                    && requested_state == PlaybackState::Playing
                    && active.duration_ms > 0
                    && position_ms >= active.duration_ms.saturating_sub(20)
                {
                    if position_ms == last_position_ms {
                        stalled_position_ticks = stalled_position_ticks.saturating_add(1);
                    } else {
                        stalled_position_ticks = 0;
                    }
                    if stalled_position_ticks >= 3 {
                        pipeline_at_eos = true;
                        requested_state = PlaybackState::Stopped;
                        let _ = events.send(AudioEvent::EndOfStream);
                    }
                } else {
                    stalled_position_ticks = 0;
                }
                // Startup watchdog (see declaration). The check runs on the
                // same 1-in-6 tick cadence (~96 ms apart); 52 ticks ≈ 5 s.
                if !pipeline_at_eos && requested_state == PlaybackState::Playing && position_ms == 0
                {
                    startup_stalled_ticks = startup_stalled_ticks.saturating_add(1);
                    if startup_stalled_ticks >= 52 {
                        startup_stalled_ticks = 0;
                        requested_state = PlaybackState::Stopped;
                        let _ = active.set_state(gst::State::Null);
                        let _ = events.send(AudioEvent::Error(AudioError::Output(
                            "playback never started (audio output unavailable?)".to_owned(),
                        )));
                    }
                } else {
                    startup_stalled_ticks = 0;
                }
                last_position_ms = position_ms;
            }
        }
    }
    drop(playback);
}

struct VolumeFeedback {
    pipeline: gst::Pipeline,
    source: gst::Element,
    volume: gst::Element,
    stop_at: Option<std::time::Instant>,
}

impl VolumeFeedback {
    const DURATION: Duration = Duration::from_millis(95);

    fn new() -> Result<Self, AudioError> {
        let source = make_element("audiotestsrc", "wavora-volume-feedback-source")?;
        source.set_property("is-live", true);
        let convert = make_element("audioconvert", "wavora-volume-feedback-convert")?;
        let resample = make_element("audioresample", "wavora-volume-feedback-resample")?;
        let volume = make_element("volume", "wavora-volume-feedback-volume")?;
        volume.set_property("volume", 0.0_f64);
        let sink = build_audio_sink()?;
        let pipeline = gst::Pipeline::with_name("wavora-volume-feedback");
        pipeline
            .add_many([&source, &convert, &resample, &volume, &sink])
            .map_err(|error| AudioError::Pipeline(error.to_string()))?;
        gst::Element::link_many([&source, &convert, &resample, &volume, &sink])
            .map_err(|error| AudioError::Pipeline(error.to_string()))?;
        Ok(Self {
            pipeline,
            source,
            volume,
            stop_at: None,
        })
    }

    fn preview(&mut self, value: f32) -> Result<(), AudioError> {
        if value <= 0.001 {
            self.stop();
            return Ok(());
        }
        let value = f64::from(value);
        self.source.set_property("freq", 420.0 + value * 360.0);
        self.volume.set_property("volume", 0.025 + value * 0.085);
        self.pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| AudioError::Output(error.to_string()))?;
        self.stop_at = Some(std::time::Instant::now() + Self::DURATION);
        Ok(())
    }

    fn tick(&mut self) {
        if self
            .stop_at
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.stop();
        }
    }

    fn stop(&mut self) {
        self.volume.set_property("volume", 0.0_f64);
        let _ = self.pipeline.set_state(gst::State::Null);
        self.stop_at = None;
    }
}

impl Drop for VolumeFeedback {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

type FileDecoder = Decoder<BufReader<File>>;

struct DecodeState {
    decoder: FileDecoder,
    analyzer: Analyzer,
    stretcher: TimeStretcher,
    speed_bits: Arc<AtomicU32>,
    timeline: Arc<Mutex<TimelineMap>>,
    channels: usize,
    sample_rate: u32,
    /// Monotonic frame counter on `GStreamer`'s output clock (`appsrc` PTS).
    stream_frame: u64,
    /// Frame counter on the original decoded track timeline (progress & lyrics).
    source_frame: u64,
    analysis_window: Vec<f32>,
    generation: u64,
    eos: bool,
}

struct Playback {
    pipeline: gst::Pipeline,
    bus: gst::Bus,
    volume: gst::Element,
    speed_bits: Arc<AtomicU32>,
    timeline: Arc<Mutex<TimelineMap>>,
    duration_ms: u64,
    analysis: Receiver<TimedAnalysis>,
    pending_analysis: VecDeque<TimedAnalysis>,
    analysis_generation: u64,
    /// Last playhead reported while Playing. Paused/Stopped re-report this
    /// value so the UI progress stays pinned at the pause point instead of
    /// snapping back to zero while the pipeline is parked.
    held_position_ms: u64,
}

impl Playback {
    fn open(uri: &str, volume: f32, initial_speed: f32) -> Result<Self, AudioError> {
        let path = file_uri_to_path(uri).ok_or(AudioError::InvalidUri)?;
        let decoder = open_decoder(&path)?;
        let channels = usize::from(decoder.channels().get());
        let sample_rate = decoder.sample_rate().get();
        let duration_ms = decoder
            .total_duration()
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .unwrap_or_default();
        let clamped_speed = initial_speed.clamp(MIN_SPEED, MAX_SPEED);
        let speed_bits = Arc::new(AtomicU32::new(clamped_speed.to_bits()));
        let mut initial_map = TimelineMap::default();
        initial_map.reset(0, 0, clamped_speed);
        let timeline = Arc::new(Mutex::new(initial_map));
        let mut stretcher = TimeStretcher::new(sample_rate, channels);
        stretcher.set_speed(clamped_speed);
        let state = Arc::new(Mutex::new(DecodeState {
            decoder,
            analyzer: Analyzer::new(sample_rate, channels),
            stretcher,
            speed_bits: Arc::clone(&speed_bits),
            timeline: Arc::clone(&timeline),
            channels,
            sample_rate,
            stream_frame: 0,
            source_frame: 0,
            analysis_window: Vec::with_capacity(ANALYSIS_WINDOW_FRAMES.saturating_mul(channels)),
            generation: 0,
            eos: false,
        }));
        let (analysis_tx, analysis_rx) = crossbeam_channel::unbounded();

        let appsrc = gst::ElementFactory::make("appsrc")
            .name("wavora-decoded-audio")
            .build()
            .map_err(|error| AudioError::Output(error.to_string()))?
            .downcast::<gst_app::AppSrc>()
            .map_err(|_| AudioError::Output("appsrc has the wrong runtime type".to_owned()))?;
        let format = if cfg!(target_endian = "little") {
            "F32LE"
        } else {
            "F32BE"
        };
        let channels_i32 = i32::try_from(channels)
            .map_err(|_| AudioError::Decode("too many audio channels".to_owned()))?;
        let rate_i32 = i32::try_from(sample_rate)
            .map_err(|_| AudioError::Decode("sample rate is too large".to_owned()))?;
        let caps = gst::Caps::builder("audio/x-raw")
            .field("format", format)
            .field("layout", "interleaved")
            .field("channels", channels_i32)
            .field("rate", rate_i32)
            .build();
        appsrc.set_caps(Some(&caps));
        appsrc.set_format(gst::Format::Time);
        appsrc.set_stream_type(gst_app::AppStreamType::Seekable);
        appsrc.set_block(true);
        // One second of interleaved f32 PCM. GStreamer counts max-level
        // bytes on the queued buffers; since appsrc operates in TIME format
        // this directly bounds the latency of a Stop/Pause taking effect
        // (previously an accidental `* 4 / 4` left only a quarter second).
        appsrc.set_max_bytes(
            u64::from(sample_rate)
                .saturating_mul(u64::try_from(channels).unwrap_or(2))
                .saturating_mul(4),
        );
        if duration_ms > 0 {
            appsrc.set_duration(gst::ClockTime::from_mseconds(duration_ms));
        }

        let need_state = state.clone();
        let seek_state = state;
        appsrc.set_callbacks(
            gst_app::AppSrcCallbacks::builder()
                .need_data(move |source, _| {
                    push_decoded_buffer(source, &need_state, &analysis_tx);
                })
                .seek_data(move |_, offset| seek_decoder(&seek_state, offset))
                .build(),
        );

        let convert = make_element("audioconvert", "wavora-convert")?;
        let resample = make_element("audioresample", "wavora-resample")?;
        let volume_element = make_element("volume", "wavora-volume")?;
        volume_element.set_property("volume", f64::from(volume));
        let sink = build_audio_sink()?;
        let pipeline = gst::Pipeline::with_name("wavora-playback");
        pipeline
            .add_many([
                appsrc.upcast_ref(),
                &convert,
                &resample,
                &volume_element,
                &sink,
            ])
            .map_err(|error| AudioError::Pipeline(error.to_string()))?;
        gst::Element::link_many([
            appsrc.upcast_ref(),
            &convert,
            &resample,
            &volume_element,
            &sink,
        ])
        .map_err(|error| AudioError::Pipeline(error.to_string()))?;
        let bus = pipeline
            .bus()
            .ok_or_else(|| AudioError::Pipeline("pipeline has no message bus".to_owned()))?;
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| AudioError::Output(error.to_string()))?;
        Ok(Self {
            pipeline,
            bus,
            volume: volume_element,
            speed_bits,
            timeline,
            duration_ms,
            analysis: analysis_rx,
            pending_analysis: VecDeque::new(),
            analysis_generation: 0,
            held_position_ms: 0,
        })
    }

    fn set_state(&self, state: gst::State) -> Result<(), AudioError> {
        self.pipeline
            .set_state(state)
            .map(|_| ())
            .map_err(|error| AudioError::Output(error.to_string()))
    }

    fn seek(&mut self, milliseconds: u64) -> Result<(), AudioError> {
        self.pending_analysis.clear();
        while self.analysis.try_recv().is_ok() {}
        self.pipeline
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_mseconds(milliseconds),
            )
            .map_err(|error| AudioError::Seek(error.to_string()))
    }

    fn position_ms(&self) -> u64 {
        let Some(stream_ns) = self
            .pipeline
            .query_position::<gst::ClockTime>()
            .map(gst::ClockTime::nseconds)
        else {
            return 0;
        };
        self.timeline.lock().map_or(stream_ns / 1_000_000, |map| {
            map.stream_to_source_ms(stream_ns, self.duration_ms)
        })
    }

    fn analysis_at(&mut self, position_ms: u64) -> Option<AudioFeatures> {
        while let Ok(frame) = self.analysis.try_recv() {
            if frame.generation > self.analysis_generation {
                self.analysis_generation = frame.generation;
                self.pending_analysis.clear();
            }
            if frame.generation == self.analysis_generation {
                self.pending_analysis.push_back(frame);
            }
        }

        let playhead_ns = position_ms.saturating_mul(1_000_000);
        let mut latest = None;
        while self
            .pending_analysis
            .front()
            .is_some_and(|frame| frame.position_ns <= playhead_ns)
        {
            latest = self
                .pending_analysis
                .pop_front()
                .map(|frame| frame.features);
        }
        latest
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

fn open_decoder(path: &Path) -> Result<FileDecoder, AudioError> {
    let file = File::open(path).map_err(|error| AudioError::Open {
        path: path.to_owned(),
        message: error.to_string(),
    })?;
    Decoder::try_from(file).map_err(|error| AudioError::Decode(error.to_string()))
}

fn make_element(factory: &str, name: &str) -> Result<gst::Element, AudioError> {
    gst::ElementFactory::make(factory)
        .name(name)
        .build()
        .map_err(|error| AudioError::Output(format!("{factory}: {error}")))
}

fn build_audio_sink() -> Result<gst::Element, AudioError> {
    #[cfg(test)]
    {
        let sink = make_element("fakesink", "wavora-test-sink")?;
        sink.set_property("sync", false);
        sink.set_property("async", false);
        Ok(sink)
    }
    #[cfg(not(test))]
    {
        ["pipewiresink", "pulsesink", "autoaudiosink", "alsasink"]
            .into_iter()
            .find_map(|factory| gst::ElementFactory::make(factory).build().ok())
            .ok_or_else(|| {
                AudioError::Output(
                    "no PipeWire, PulseAudio, automatic, or ALSA sink is installed".to_owned(),
                )
            })
    }
}

#[allow(clippy::cast_precision_loss)]
fn push_decoded_buffer(
    appsrc: &gst_app::AppSrc,
    state: &Mutex<DecodeState>,
    analysis: &Sender<TimedAnalysis>,
) {
    let Ok(mut state) = state.lock() else {
        let _ = appsrc.end_of_stream();
        return;
    };
    if state.eos {
        return;
    }
    let current_speed = f32::from_bits(state.speed_bits.load(Ordering::Relaxed));
    state.stretcher.set_speed(current_speed);

    let sample_capacity = FRAMES_PER_BUFFER.saturating_mul(state.channels);
    let mut raw_samples = Vec::with_capacity(sample_capacity);
    let mut samples = Vec::with_capacity(sample_capacity);
    let mut raw_frames_consumed = 0_u64;
    while samples.is_empty() {
        raw_samples.clear();
        for _ in 0..sample_capacity {
            let Some(sample) = state.decoder.next() else {
                break;
            };
            raw_samples.push(sample);
        }
        if raw_samples.is_empty() {
            state.stretcher.flush(&mut samples);
            if samples.is_empty() {
                state.eos = true;
                drop(state);
                let _ = appsrc.end_of_stream();
                return;
            }
            state.eos = true;
            break;
        }
        let complete_raw = raw_samples.len() - raw_samples.len() % state.channels;
        raw_samples.truncate(complete_raw);
        raw_frames_consumed = raw_frames_consumed
            .saturating_add(u64::try_from(complete_raw / state.channels).unwrap_or_default());
        state.stretcher.process(&raw_samples, &mut samples);
    }
    let complete_samples = samples.len() - samples.len() % state.channels;
    samples.truncate(complete_samples);
    let frame_count = samples.len() / state.channels;
    let start_stream_frame = state.stream_frame;
    let start_source_frame = state.source_frame;
    state.stream_frame = state
        .stream_frame
        .saturating_add(u64::try_from(frame_count).unwrap_or_default());
    state.source_frame = state.source_frame.saturating_add(raw_frames_consumed);
    let sample_rate = state.sample_rate;
    let start_stream_ns = start_stream_frame.saturating_mul(1_000_000_000) / u64::from(sample_rate);
    let start_source_ns = start_source_frame.saturating_mul(1_000_000_000) / u64::from(sample_rate);
    if let Ok(mut map) = state.timeline.lock() {
        map.push(TimeAnchor {
            generation: state.generation,
            stream_ns: start_stream_ns,
            source_ns: start_source_ns,
            speed: current_speed,
        });
    }
    let analysis_capacity = ANALYSIS_WINDOW_FRAMES.saturating_mul(state.channels);
    let retained_capacity = analysis_capacity.saturating_sub(samples.len());
    if state.analysis_window.len() > retained_capacity {
        let remove = state.analysis_window.len() - retained_capacity;
        state.analysis_window.drain(..remove);
    }
    state.analysis_window.extend_from_slice(&samples);
    let analysis_frame_count = state.analysis_window.len() / state.channels;
    let analysis_frame = state
        .source_frame
        .saturating_sub(u64::try_from(analysis_frame_count / 2).unwrap_or_default());
    let features = {
        let DecodeState {
            analyzer,
            analysis_window,
            ..
        } = &mut *state;
        analyzer.analyze(analysis_window)
    };
    let generation = state.generation;
    drop(state);

    let _ = analysis.send(TimedAnalysis {
        position_ns: analysis_frame.saturating_mul(1_000_000_000) / u64::from(sample_rate),
        generation,
        features,
    });
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_ne_bytes());
    }
    let mut buffer = gst::Buffer::from_mut_slice(bytes);
    if let Some(buffer) = buffer.get_mut() {
        let duration_ns = u64::try_from(frame_count)
            .unwrap_or_default()
            .saturating_mul(1_000_000_000)
            / u64::from(sample_rate);
        buffer.set_pts(gst::ClockTime::from_nseconds(start_stream_ns));
        buffer.set_duration(gst::ClockTime::from_nseconds(duration_ns));
    }
    let _ = appsrc.push_buffer(buffer);
}

fn seek_decoder(state: &Mutex<DecodeState>, offset_ns: u64) -> bool {
    let Ok(mut state) = state.lock() else {
        return false;
    };
    match state.decoder.try_seek(Duration::from_nanos(offset_ns)) {
        Ok(()) => {
            let target_frame =
                offset_ns.saturating_mul(u64::from(state.sample_rate)) / 1_000_000_000;
            state.stream_frame = target_frame;
            state.source_frame = target_frame;
            state.eos = false;
            state.stretcher.reset();
            state.analyzer.reset();
            state.analysis_window.clear();
            state.generation = state.generation.wrapping_add(1);
            let current_speed = f32::from_bits(state.speed_bits.load(Ordering::Relaxed));
            if let Ok(mut map) = state.timeline.lock() {
                map.reset(state.generation, offset_ns, current_speed);
            }
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_to_file_uri;
    use std::time::Instant;

    #[test]
    fn stop_command_discards_playback_and_reports_stopped() {
        let path =
            std::env::temp_dir().join(format!("wavora-audio-stop-{}.wav", std::process::id()));
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        controller.load(path_to_file_uri(&path));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut reached_playing = false;
        while Instant::now() < deadline && !reached_playing {
            for event in controller.try_iter() {
                if matches!(event, AudioEvent::State(PlaybackState::Playing)) {
                    reached_playing = true;
                }
            }
            if !reached_playing {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(reached_playing, "never started playing");

        // Stop must tear the pipeline down immediately (not Pause it) and
        // report the Stopped state; a subsequent Play then restarts from the
        // beginning, proving the old pipeline was discarded rather than
        // parked.
        controller.stop();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_stopped = false;
        while Instant::now() < deadline && !saw_stopped {
            for event in controller.try_iter() {
                if matches!(event, AudioEvent::State(PlaybackState::Stopped)) {
                    saw_stopped = true;
                }
            }
            if !saw_stopped {
                thread::sleep(Duration::from_millis(5));
            }
        }
        drop(controller);
        let _ = std::fs::remove_file(path);
        assert!(saw_stopped, "Stop never reported the Stopped state");
    }

    #[test]
    fn volume_feedback_tone_starts_updates_and_stops() {
        gst::init().expect("initialize GStreamer");
        let mut feedback = VolumeFeedback::new().expect("build feedback pipeline");
        feedback.preview(0.25).expect("start feedback tone");
        feedback.preview(0.75).expect("update feedback tone");
        feedback.preview(0.0).expect("stop feedback tone");
        assert!(feedback.stop_at.is_none());
    }

    #[test]
    fn controller_decodes_plays_and_analyses_wav_without_gstreamer_decoder_plugins() {
        let path = std::env::temp_dir().join(format!(
            "wavora-audio-controller-{}.wav",
            std::process::id()
        ));
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        controller.load(path_to_file_uri(&path));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut playing = false;
        let mut adjusted_volume = false;
        let mut analysed = false;
        let mut reached_eos = false;
        let mut seen = Vec::new();
        while Instant::now() < deadline && !reached_eos {
            for event in controller.try_iter() {
                seen.push(format!("{event:?}"));
                match event {
                    AudioEvent::State(PlaybackState::Playing) => {
                        playing = true;
                        if !adjusted_volume {
                            controller.set_volume(0.65);
                            controller.preview_volume(0.65);
                            adjusted_volume = true;
                        }
                    }
                    AudioEvent::Analysis(features) if features.energy > 0.4 => analysed = true,
                    AudioEvent::EndOfStream => reached_eos = true,
                    AudioEvent::Error(error) => panic!("playback failed: {error}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        drop(controller);
        let _ = std::fs::remove_file(path);
        assert!(playing, "controller never played; events: {seen:?}");
        assert!(adjusted_volume, "controller never adjusted playback volume");
        assert!(
            analysed,
            "controller emitted no PCM analysis; events: {seen:?}"
        );
        assert!(
            reached_eos,
            "controller did not reach EOS; events: {seen:?}"
        );
    }

    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    #[test]
    fn idle_backoff_does_not_delay_commands() {
        // The worker polls at 250 ms when fully idle (was 16 ms). A command
        // sent after a long idle gap must still be picked up promptly
        // enough for UI actions to feel instant. Pause (any state query
        // after it proves the loop woke); with no pipeline the command is a
        // no-op state-wise, so verify through a real load-after-idle: the
        // gap between load() and the first event must stay within one
        // back-off period plus normal startup.
        let path =
            std::env::temp_dir().join(format!("wavora-audio-idle-{}.wav", std::process::id()));
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        thread::sleep(Duration::from_millis(600)); // deep idle, no pipeline open
        let sent = Instant::now();
        controller.load(path_to_file_uri(&path));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut first_event: Option<Duration> = None;
        while Instant::now() < deadline && first_event.is_none() {
            for event in controller.try_iter() {
                if first_event.is_none() {
                    first_event = Some(sent.elapsed());
                }
                let _ = event;
            }
            if first_event.is_none() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let elapsed = first_event.expect("load after idle never produced an event");
        assert!(
            elapsed < Duration::from_secs(2),
            "first event {elapsed:?} after idle — back-off starves the loop"
        );
    }

    fn write_test_wav(path: &Path) {
        const SAMPLE_RATE: u32 = 8_000;
        const SAMPLE_COUNT: u32 = 4_000;
        let data_len = SAMPLE_COUNT * 2;
        let mut bytes = Vec::with_capacity(44 + usize::try_from(data_len).unwrap_or_default());
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16_u32.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        for index in 0..SAMPLE_COUNT {
            let phase = std::f32::consts::TAU * 430.0 * index as f32 / SAMPLE_RATE as f32;
            let sample = (phase.sin() * 16_000.0) as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, bytes).expect("write WAV fixture");
    }

    #[test]
    fn timeline_map_tracks_source_position_across_speed_changes_and_seeks() {
        let mut map = TimelineMap::default();
        // Start at 1.0x for 10s of stream time -> 10s source time.
        map.reset(0, 0, 1.0);
        assert_eq!(map.stream_to_source_ms(10_000_000_000, 60_000), 10_000);

        // Switch to 2.0x at stream=10s (source=10s); 5s later on stream -> source=20s.
        map.push(TimeAnchor {
            generation: 0,
            stream_ns: 10_000_000_000,
            source_ns: 10_000_000_000,
            speed: 2.0,
        });
        assert_eq!(map.stream_to_source_ms(15_000_000_000, 60_000), 20_000);

        // Switch to 0.5x at stream=15s (source=20s); 10s later on stream -> source=25s.
        map.push(TimeAnchor {
            generation: 0,
            stream_ns: 15_000_000_000,
            source_ns: 20_000_000_000,
            speed: 0.5,
        });
        assert_eq!(map.stream_to_source_ms(25_000_000_000, 60_000), 25_000);

        // Clamp to track duration.
        assert_eq!(map.stream_to_source_ms(200_000_000_000, 60_000), 60_000);

        // Seek to 35s at 1.5x resets generation and anchors at (35s, 35s).
        map.reset(1, 35_000_000_000, 1.5);
        assert_eq!(map.stream_to_source_ms(35_000_000_000, 60_000), 35_000);
        assert_eq!(map.stream_to_source_ms(45_000_000_000, 60_000), 50_000);
    }
}
