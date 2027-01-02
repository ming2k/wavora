use crate::decoder::FileDecoder;
use crate::dsp::DspChain;
use crate::file_uri_to_path;
use crate::stretcher::{MAX_SPEED, MIN_SPEED, TimeStretcher};
use crossbeam_channel::{Receiver, Sender};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;
use wavora_audio_analysis::AudioFeatures;
use wavora_domain::{AudioEffects, PlaybackState, TimeStretchMode};

mod analysis;
mod continuation;
mod diagnostics;
mod feedback;
mod output;
use crate::StreamFormat;
pub use diagnostics::PlaybackDiagnostics;
use feedback::{FeedbackCue, FeedbackOutput, Sound};
use output::WakeupSlot;
pub use output::{
    AudioLatencyWakeup, AudioOutputDriver, DefaultAudioOutputDriver, MAX_REPORTED_SINK_LATENCY_NS,
    OutputLatencyMonitor, OutputLatencySnapshot, OutputTransportProfile,
    PSYCHOACOUSTIC_SWEET_SPOT_NS, SharedOutputLatency,
};
/// Interleaved PCM headroom queued inside `GStreamer`'s `appsrc` (ADR-0013 `INV-SYNC-02`).
/// 150 ms halves real-time SFX/speed control latency vs. 300 ms while keeping
/// >3× headroom over the 40 ms analysis window.
const APPSRC_BUFFER_MS: u64 = 150;
const POSITION_INTERVAL: Duration = Duration::from_millis(32);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time to hold the optimistic seek target while waiting for
/// `GStreamer`'s `AsyncDone` bus message after a flushing seek.
const SEEK_SETTLE_TIMEOUT: Duration = Duration::from_millis(500);
/// Lock-free-on-read container for propagating [`AudioEffects`] updates from
/// the audio worker thread to the `GStreamer` `appsrc` decode callback.
struct SharedEffects {
    version: AtomicU64,
    value: Mutex<AudioEffects>,
}

impl SharedEffects {
    fn new(initial: AudioEffects) -> Self {
        Self {
            version: AtomicU64::new(0),
            value: Mutex::new(initial.normalized()),
        }
    }

    fn store(&self, effects: AudioEffects) {
        let mut guard = self
            .value
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = effects.normalized();
        drop(guard);
        self.version.fetch_add(1, Ordering::Release);
    }

    fn sync_if_changed(&self, seen_version: &mut u64) -> Option<AudioEffects> {
        let current = self.version.load(Ordering::Acquire);
        if current == *seen_version {
            return None;
        }
        *seen_version = current;
        let guard = self
            .value
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(*guard)
    }
}

#[derive(Debug, Clone, Copy)]
struct TimedAnalysis {
    position_ns: u64,
    generation: u64,
    features: AudioFeatures,
}

struct AnalysisJob {
    buffer: gst::Buffer,
    start_frame: u64,
    position_ns: u64,
    generation: u64,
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
#[derive(Default)]
struct TimelineMap {
    boundary: Option<continuation::Boundary>,
    exhausted: bool,
    audible_generation: u64,
    anchors: VecDeque<TimeAnchor>,
}

impl TimelineMap {
    fn reset(&mut self, generation: u64, position_ns: u64, speed: f32) {
        self.anchors.clear();
        self.audible_generation = generation;
        self.exhausted = false;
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
            .is_some_and(|prev| prev.generation != anchor.generation && self.boundary.is_none())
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
    Prepare {
        from: u64,
        epoch: u64,
        uri: Option<String>,
    },
    Load {
        uri: String,
        epoch: u64,
    },
    Play,
    Pause,
    Seek {
        position_ms: u64,
        epoch: u64,
    },
    SetVolume(f32),
    SetSpeed(f32),
    SetStretchMode(TimeStretchMode),
    SetEffects(AudioEffects),
    Preview(FeedbackCue),
    /// Immediately drops the playback pipeline. Unlike `Pause`, the buffered
    /// PCM queued into the sink is discarded, so audio cannot continue past
    /// the moment the command is processed. Used by teardown paths where
    /// "soon" is not acceptable (window close, fatal errors).
    Stop {
        epoch: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, Error)]
pub enum AudioError {
    #[error("invalid local file URI")]
    InvalidUri,
    #[error("could not open {path}: {message}")]
    Open {
        path: PathBuf,
        message: String,
        missing: bool,
    },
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
    Diagnostics {
        epoch: u64,
        snapshot: PlaybackDiagnostics,
    },
    /// The next decoder has already taken over the same PCM output stream.
    Continued {
        from: u64,
        epoch: u64,
    },
    Position {
        position_ms: u64,
        duration_ms: u64,
        epoch: u64,
    },
    State {
        epoch: u64,
        state: PlaybackState,
    },
    Analysis {
        epoch: u64,
        features: AudioFeatures,
    },
    EndOfStream {
        epoch: u64,
    },
    Error {
        epoch: u64,
        error: AudioError,
    },
}

fn emit_event(events: &Sender<AudioEvent>, wakeup: &WakeupSlot, event: AudioEvent) {
    if events.send(event).is_ok()
        && let Some(cb) = wakeup
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    {
        cb();
    }
}

#[derive(Clone)]
pub struct AudioController {
    commands: Sender<AudioCommand>,
    events: Receiver<AudioEvent>,
    timeline_epoch: Arc<AtomicU64>,
    analysis_enabled: Arc<AtomicBool>,
    av_sync_offset_ms: Arc<AtomicI32>,
    output_latency: SharedOutputLatency,
    wakeup: WakeupSlot,
    _lifetime: Arc<WorkerLifetime>,
}

struct WorkerLifetime {
    commands: Sender<AudioCommand>,
    latency_monitor: Option<Box<dyn OutputLatencyMonitor>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl AudioController {
    /// Starts the dedicated playback worker with the default fallback output driver.
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn(initial_volume: f32) -> std::io::Result<Self> {
        Self::spawn_with_driver(initial_volume, Arc::new(DefaultAudioOutputDriver))
    }

    /// Starts the dedicated playback worker using an injected platform [`AudioOutputDriver`].
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn_with_driver(
        initial_volume: f32,
        driver: Arc<dyn AudioOutputDriver>,
    ) -> std::io::Result<Self> {
        let (command_tx, command_rx) = crossbeam_channel::unbounded();
        let (event_tx, event_rx) = crossbeam_channel::unbounded();
        let analysis_enabled = Arc::new(AtomicBool::new(true));
        let worker_analysis = Arc::clone(&analysis_enabled);
        let av_sync_offset_ms = Arc::new(AtomicI32::new(0));
        let worker_av_sync = Arc::clone(&av_sync_offset_ms);
        let output_latency = SharedOutputLatency::default();
        let wakeup: WakeupSlot = Arc::new(Mutex::new(None));
        #[cfg(not(any(test, feature = "test-audio")))]
        let latency_monitor = driver.spawn_latency_monitor(
            output_latency.clone(),
            AudioLatencyWakeup::new(Arc::clone(&wakeup)),
        );
        #[cfg(any(test, feature = "test-audio"))]
        let latency_monitor: Option<Box<dyn OutputLatencyMonitor>> = None;
        let worker_output_latency = output_latency.clone();
        let worker_wakeup = Arc::clone(&wakeup);
        let worker = thread::Builder::new()
            .name("wavora-audio".to_owned())
            .spawn(move || {
                audio_worker(
                    &command_rx,
                    &event_tx,
                    initial_volume,
                    &worker_analysis,
                    &worker_av_sync,
                    &worker_output_latency,
                    &worker_wakeup,
                    &driver,
                );
            })?;
        Ok(Self {
            commands: command_tx.clone(),
            events: event_rx,
            timeline_epoch: Arc::new(AtomicU64::new(0)),
            analysis_enabled,
            av_sync_offset_ms,
            output_latency,
            wakeup,
            _lifetime: Arc::new(WorkerLifetime {
                commands: command_tx,
                latency_monitor,
                worker: Some(worker),
            }),
        })
    }

    /// Updates the signed A/V sync offset (ms) applied when popping lookahead
    /// [`AudioFeatures`] for VFX (ADR-0014 `INV-SYNC-06`). Lock-free and
    /// effective immediately on the next audio worker tick.
    pub fn set_av_sync_offset_ms(&self, offset_ms: i32) {
        self.av_sync_offset_ms
            .store(offset_ms.clamp(-400, 600), Ordering::Relaxed);
    }

    /// Returns the latest live automatic audio output latency snapshot
    /// detected from `PipeWire` (transport/codec profile + auto-compensated ms).
    #[must_use]
    pub fn output_latency_snapshot(&self) -> Option<OutputLatencySnapshot> {
        self.output_latency.snapshot()
    }

    /// Enables or disables realtime spectrum/pitch analysis on the decode
    /// thread. Off-stage views disable analysis to avoid running Goertzel +
    /// autocorrelation DSP when no visualizer is visible.
    pub fn set_analysis_enabled(&self, enabled: bool) {
        self.analysis_enabled.store(enabled, Ordering::Relaxed);
    }

    /// Returns whether realtime audio analysis is currently enabled.
    #[must_use]
    pub fn is_analysis_enabled(&self) -> bool {
        self.analysis_enabled.load(Ordering::Relaxed)
    }

    /// Registers a thread-safe callback invoked whenever the audio worker
    /// publishes an [`AudioEvent`], so the UI event loop can wake from idle
    /// quiescence on demand without 60 Hz spin-polling.
    pub fn set_wakeup_callback<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self
            .wakeup
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    fn next_timeline_epoch(&self) -> u64 {
        self.timeline_epoch.fetch_add(1, Ordering::Relaxed) + 1
    }

    #[must_use]
    pub fn load(&self, uri: impl Into<String>) -> u64 {
        let epoch = self.next_timeline_epoch();
        let _ = self.commands.send(AudioCommand::Load {
            uri: uri.into(),
            epoch,
        });
        epoch
    }

    /// Reserve a new timeline identity without changing the audible track.
    #[must_use]
    pub fn prepare_next(&self, from: u64, uri: Option<String>) -> u64 {
        let epoch = self.next_timeline_epoch();
        let _ = self
            .commands
            .send(AudioCommand::Prepare { from, epoch, uri });
        epoch
    }

    pub fn play(&self) {
        let _ = self.commands.send(AudioCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.commands.send(AudioCommand::Pause);
    }

    #[must_use]
    pub fn seek(&self, milliseconds: u64) -> u64 {
        let epoch = self.next_timeline_epoch();
        let _ = self.commands.send(AudioCommand::Seek {
            position_ms: milliseconds,
            epoch,
        });
        epoch
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.commands.send(AudioCommand::SetVolume(volume));
    }

    pub fn set_speed(&self, speed: f32) {
        let _ = self.commands.send(AudioCommand::SetSpeed(speed));
    }

    pub fn set_stretch_mode(&self, mode: TimeStretchMode) {
        let _ = self.commands.send(AudioCommand::SetStretchMode(mode));
    }

    pub fn set_effects(&self, effects: AudioEffects) {
        let _ = self.commands.send(AudioCommand::SetEffects(effects));
    }

    /// Immediately stops playback and discards queued sink audio.
    ///
    /// Sends are best-effort: the controller only fails when the worker has
    /// already exited, in which case audio is stopped anyway.
    /// Returns a generation newer than all discarded audio events.
    #[must_use]
    pub fn stop(&self) -> u64 {
        let epoch = self.next_timeline_epoch();
        let _ = self.commands.send(AudioCommand::Stop { epoch });
        epoch
    }

    pub fn preview_volume(&self, volume: f32) {
        self.preview(Sound::Volume, volume);
    }

    pub fn preview_fader(&self, centered: bool, volume: f32) {
        self.preview(if centered { Sound::Center } else { Sound::Step }, volume);
    }

    fn preview(&self, sound: Sound, gain: f32) {
        let _ = self
            .commands
            .send(AudioCommand::Preview(FeedbackCue { sound, gain }));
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

// Only the final controller handle shuts the workers down.
impl Drop for WorkerLifetime {
    fn drop(&mut self) {
        drop(self.latency_monitor.take());
        let _ = self.commands.send(AudioCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Drains all currently queued commands starting with `first`, coalescing
/// consecutive `Seek` commands so rapid timeline scrubbing triggers only the
/// latest flushing seek while preserving exact order around other commands.
fn coalesce_commands(first: AudioCommand, commands: &Receiver<AudioCommand>) -> Vec<AudioCommand> {
    let mut batch = vec![first];
    while let Ok(next) = commands.try_recv() {
        if matches!(next, AudioCommand::Seek { .. })
            && matches!(batch.last(), Some(AudioCommand::Seek { .. }))
        {
            *batch.last_mut().expect("non-empty batch") = next;
        } else {
            batch.push(next);
        }
    }
    batch
}

/// Commands wake the worker independently of the sink clock. Count elapsed
/// time only within a single uninterrupted playback segment.
#[derive(Default)]
struct PositionMonitor {
    last_report: Option<Instant>,
    zero_since: Option<Instant>,
}

impl PositionMonitor {
    fn resume(&mut self, previous: PlaybackState) {
        // Repeated Play commands must not postpone a genuine output failure.
        if !previous.is_playing() {
            *self = Self::default();
        }
    }

    fn report_due(&mut self, now: Instant) -> bool {
        if self
            .last_report
            .is_some_and(|t| now.duration_since(t) < POSITION_INTERVAL)
        {
            return false;
        }
        self.last_report = Some(now);
        true
    }

    fn startup_timed_out(&mut self, now: Instant, position_ms: u64) -> bool {
        if position_ms != 0 {
            self.zero_since = None;
            return false;
        }
        now.duration_since(*self.zero_since.get_or_insert(now)) >= STARTUP_TIMEOUT
    }
}

#[allow(clippy::too_many_arguments)]
fn audio_worker(
    commands: &Receiver<AudioCommand>,
    events: &Sender<AudioEvent>,
    initial_volume: f32,
    analysis_enabled: &Arc<AtomicBool>,
    av_sync_offset_ms: &Arc<AtomicI32>,
    output_latency: &SharedOutputLatency,
    wakeup: &WakeupSlot,
    driver: &Arc<dyn AudioOutputDriver>,
) {
    if let Err(error) = gst::init() {
        emit_event(
            events,
            wakeup,
            AudioEvent::Error {
                epoch: 0,
                error: AudioError::Output(error.to_string()),
            },
        );
        return;
    }
    let loader = continuation::loader();
    let mut playback: Option<Playback> = None;
    let mut volume = initial_volume.clamp(0.0, 1.0);
    let mut speed = 1.0_f32;
    let mut stretch_mode = TimeStretchMode::default();
    let mut effects = AudioEffects::default();
    let mut requested_state = PlaybackState::Stopped;
    let mut pipeline_at_eos = false;
    let mut timeline_epoch = 0_u64;
    // Watch the output only after actual decoder exhaustion.
    let mut last_position_ms = 0_u64;
    let mut stalled_since = None;
    let mut position_monitor = PositionMonitor::default();
    let mut last_diagnostics: Option<Instant> = None;
    let mut feedback = FeedbackOutput::default();

    loop {
        // Wake for the cue deadline even when the music pipeline is idle.
        let active_playback = playback.is_some() && requested_state.is_active();
        let poll_timeout = feedback.poll_timeout(active_playback);
        let batch = match commands.recv_timeout(poll_timeout) {
            Ok(first) => coalesce_commands(first, commands),
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => Vec::new(),
        };

        // A fast drag can queue multiple SetVolume/Preview or SetEffects/Preview
        // pairs. Commit all state changes, then audition just the latest value.
        let mut pending_cue = None;
        let mut shutdown_requested = false;
        for command in batch {
            match command {
                AudioCommand::Prepare { from, epoch, uri } => {
                    if from == timeline_epoch
                        && let Some(active) = &playback
                    {
                        active.reserve(&loader, epoch, uri.as_deref());
                    }
                }
                AudioCommand::Load { uri, epoch } => {
                    pending_cue = None;
                    last_diagnostics = None;
                    timeline_epoch = epoch;
                    last_position_ms = 0;
                    stalled_since = None;
                    position_monitor = PositionMonitor::default();
                    feedback.reset();
                    emit_event(
                        events,
                        wakeup,
                        AudioEvent::State {
                            epoch: timeline_epoch,
                            state: PlaybackState::Buffering,
                        },
                    );
                    match Playback::open(
                        &uri,
                        volume,
                        speed,
                        stretch_mode,
                        effects,
                        Arc::clone(analysis_enabled),
                        output_latency.clone(),
                        Arc::clone(driver),
                    ) {
                        Ok(new_playback) => {
                            playback = Some(new_playback);
                            requested_state = PlaybackState::Playing;
                            pipeline_at_eos = false;
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::State {
                                    epoch: timeline_epoch,
                                    state: PlaybackState::Playing,
                                },
                            );
                        }
                        Err(error) => {
                            playback = None;
                            requested_state = PlaybackState::Stopped;
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::Error {
                                    epoch: timeline_epoch,
                                    error,
                                },
                            );
                        }
                    }
                }
                AudioCommand::Play => {
                    pending_cue = None;
                    if let Some(active) = playback.as_mut() {
                        // A pipeline that already reached EOS sits at the stream
                        // end; restart from the beginning instead of pretending to
                        // play silence.
                        if pipeline_at_eos && let Err(error) = active.seek(0) {
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::Error {
                                    epoch: timeline_epoch,
                                    error,
                                },
                            );
                            continue;
                        }
                        feedback.reset();
                        if let Err(error) = active.set_state(gst::State::Playing) {
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::Error {
                                    epoch: timeline_epoch,
                                    error,
                                },
                            );
                        } else {
                            position_monitor.resume(requested_state);
                            pipeline_at_eos = false;
                            requested_state = PlaybackState::Playing;
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::State {
                                    epoch: timeline_epoch,
                                    state: PlaybackState::Playing,
                                },
                            );
                        }
                    }
                }
                AudioCommand::Pause => {
                    stalled_since = None;
                    if let Some(active) = playback.as_ref() {
                        if let Err(error) = active.set_state(gst::State::Paused) {
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::Error {
                                    epoch: timeline_epoch,
                                    error,
                                },
                            );
                        } else {
                            requested_state = PlaybackState::Paused;
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::State {
                                    epoch: timeline_epoch,
                                    state: PlaybackState::Paused,
                                },
                            );
                        }
                    }
                }
                AudioCommand::Seek { position_ms, epoch } => {
                    last_diagnostics = None;
                    timeline_epoch = epoch;
                    stalled_since = None;
                    position_monitor = PositionMonitor::default();
                    if let Some(active) = playback.as_mut() {
                        match active.seek(position_ms) {
                            Ok(()) => {
                                // A flushing seek can supersede EOS before the app
                                // consumes it. The sink is still in Playing, but the
                                // worker had stopped polling and forwarding EOS.
                                if pipeline_at_eos && requested_state == PlaybackState::Stopped {
                                    requested_state = PlaybackState::Playing;
                                }
                                pipeline_at_eos = false;
                                last_position_ms = active.held_position_ms;
                            }
                            Err(error) => {
                                emit_event(
                                    events,
                                    wakeup,
                                    AudioEvent::Error {
                                        epoch: timeline_epoch,
                                        error,
                                    },
                                );
                            }
                        }
                    }
                }
                AudioCommand::SetVolume(value) => {
                    pending_cue = None;
                    volume = value.clamp(0.0, 1.0);
                    if wavora_domain::volume_is_muted(volume) {
                        feedback.reset();
                    }
                    if let Some(active) = playback.as_ref() {
                        active.volume.set_property("volume", f64::from(volume));
                    }
                }
                AudioCommand::SetSpeed(rate) => {
                    speed = rate.clamp(MIN_SPEED, MAX_SPEED);
                    if let Some(active) = playback.as_ref() {
                        active.speed_bits.store(speed.to_bits(), Ordering::Relaxed);
                    }
                }
                AudioCommand::SetStretchMode(mode) => {
                    stretch_mode = mode;
                    if let Some(active) = playback.as_ref() {
                        active.stretch_mode.store(mode.to_u8(), Ordering::Relaxed);
                    }
                }
                AudioCommand::SetEffects(next_effects) => {
                    pending_cue = None;
                    effects = next_effects.normalized();
                    if let Some(active) = playback.as_ref() {
                        active.shared_effects.store(effects);
                    }
                }
                AudioCommand::Preview(cue) => pending_cue = Some(cue),
                AudioCommand::Stop { epoch } => {
                    timeline_epoch = epoch;
                    pending_cue = None;
                    feedback.reset();
                    // Dropping the pipeline parks the sink at Null, discarding
                    // every queued buffer so nothing plays past this command.
                    if let Some(active) = playback.take() {
                        drop(active);
                    }
                    if requested_state != PlaybackState::Stopped {
                        requested_state = PlaybackState::Stopped;
                        emit_event(
                            events,
                            wakeup,
                            AudioEvent::State {
                                epoch: timeline_epoch,
                                state: PlaybackState::Stopped,
                            },
                        );
                    }
                }
                AudioCommand::Shutdown => {
                    shutdown_requested = true;
                    break;
                }
            }
        }
        if shutdown_requested {
            break;
        }

        // Only a known shared mixer can safely accept another stream during
        // playback. An automatic sink may resolve to an exclusive ALSA device.
        feedback.update(
            pending_cue.filter(|_| {
                !wavora_domain::volume_is_muted(volume)
                    && (!requested_state.is_active()
                        || (requested_state.is_playing()
                            && playback.as_ref().is_some_and(|p| {
                                p.sink
                                    .factory()
                                    .is_some_and(|f| driver.is_shared_mixer_sink(f.name().as_str()))
                            })))
            }),
            driver.as_ref(),
        );

        if let Some(active) = playback.as_mut() {
            // Drain bus messages before querying position so AsyncDone clears
            // `seek_in_flight` and Eos/Error take effect immediately.
            // A zero timeout on timed_pop_filtered can expire before it
            // inspects queued messages. Pop without waiting and filter here.
            while let Some(message) = active.bus.pop() {
                match message.view() {
                    gst::MessageView::AsyncDone(_) => {
                        active.seek_in_flight = None;
                    }
                    gst::MessageView::Latency(_) => {
                        active.refresh_sink_latency();
                    }
                    gst::MessageView::StateChanged(sc)
                        if sc
                            .src()
                            .is_some_and(|s| s == active.pipeline.upcast_ref::<gst::Object>())
                            && sc.current() == gst::State::Playing =>
                    {
                        active.refresh_sink_latency();
                    }
                    gst::MessageView::Eos(_) => {
                        if requested_state == PlaybackState::Playing
                            && let Some(event) =
                                active.cross_boundary(u64::MAX, &mut timeline_epoch)
                        {
                            emit_event(events, wakeup, event);
                        }
                        if !pipeline_at_eos {
                            pipeline_at_eos = true;
                            // Only auto-advance while playback is still wanted.
                            // A pause racing the stream end must not skip to
                            // the next track.
                            if requested_state == PlaybackState::Playing {
                                requested_state = PlaybackState::Stopped;
                                emit_event(
                                    events,
                                    wakeup,
                                    AudioEvent::EndOfStream {
                                        epoch: timeline_epoch,
                                    },
                                );
                            }
                        }
                    }
                    gst::MessageView::ClockLost(_) if requested_state == PlaybackState::Playing => {
                        // GStreamer only selects a replacement output clock when
                        // crossing PAUSED -> PLAYING. Never resume a user pause.
                        if let Err(error) = active.reselect_clock() {
                            requested_state = PlaybackState::Stopped;
                            let _ = active.set_state(gst::State::Null);
                            emit_event(
                                events,
                                wakeup,
                                AudioEvent::Error {
                                    epoch: timeline_epoch,
                                    error,
                                },
                            );
                            break;
                        }
                    }
                    gst::MessageView::Error(error) => {
                        let output_failed = error.src().is_some_and(|source| {
                            source == active.sink.upcast_ref::<gst::Object>()
                                || source.has_as_ancestor(&active.sink)
                        });
                        if driver.reopen_on_output_error()
                            && output_failed
                            && error.error().is::<gst::ResourceError>()
                            && requested_state == PlaybackState::Playing
                            && active.reopen_output()
                        {
                            feedback.reset();
                            position_monitor = PositionMonitor::default();
                            stalled_since = None;
                            last_diagnostics = None;
                            break;
                        }
                        requested_state = PlaybackState::Stopped;
                        // Halt the pipeline so audio cannot keep playing after
                        // the UI has shown the failure.
                        let _ = active.set_state(gst::State::Null);
                        let detail = error.debug().map_or_else(
                            || error.error().to_string(),
                            |debug| format!("{} ({debug})", error.error()),
                        );
                        emit_event(
                            events,
                            wakeup,
                            AudioEvent::Error {
                                epoch: timeline_epoch,
                                error: if output_failed {
                                    AudioError::Output(detail)
                                } else {
                                    AudioError::Pipeline(detail)
                                },
                            },
                        );
                    }
                    _ => {}
                }
            }

            if active
                .seek_in_flight
                .is_some_and(|pending| pending.started_at.elapsed() >= SEEK_SETTLE_TIMEOUT)
            {
                active.seek_in_flight = None;
            }

            // While a flushing seek is still prerolling, GStreamer's
            // `query_position()` can momentarily return `None` (or pre-seek
            // data). Keep the UI anchored at its optimistic target until
            // `AsyncDone` confirms the new segment is live.
            if active.seek_in_flight.is_some() {
                continue;
            }

            // Position queries are synchronous bus round-trips in GStreamer —
            // measurable CPU on their own at a 16 ms cadence. Only the
            // Playing state needs a live playhead; Paused and Stopped hold
            // the last known position: the progress bar must stay pinned
            // where the user paused (or where EOS left it), not snap back
            // to the start while the pipeline is parked.
            let playing = requested_state == PlaybackState::Playing;
            let position_ms = if playing {
                if let Some(audible_ns) = active.audible_position_ns() {
                    if let Some(event) = active.cross_boundary(audible_ns, &mut timeline_epoch) {
                        stalled_since = None;
                        position_monitor = PositionMonitor::default();
                        last_diagnostics = None;
                        last_position_ms = 0;
                        emit_event(events, wakeup, event);
                    }
                    let live = monotonic_audible_ms(
                        active.position_ms(audible_ns),
                        active.held_position_ms,
                    );
                    active.held_position_ms = live;
                    live
                } else {
                    active.held_position_ms
                }
            } else {
                active.held_position_ms
            };
            if playing
                && last_diagnostics.is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                && let Some(snapshot) = active.diagnostics()
            {
                last_diagnostics = Some(Instant::now());
                emit_event(
                    events,
                    wakeup,
                    AudioEvent::Diagnostics {
                        epoch: timeline_epoch,
                        snapshot,
                    },
                );
            }
            let av_sync_ms = av_sync_offset_ms.load(Ordering::Relaxed);
            if playing && let Some(features) = active.analysis_at(position_ms, av_sync_ms) {
                emit_event(
                    events,
                    wakeup,
                    AudioEvent::Analysis {
                        epoch: timeline_epoch,
                        features,
                    },
                );
            }
            let now = Instant::now();
            if (playing || position_ms != last_position_ms) && position_monitor.report_due(now) {
                emit_event(
                    events,
                    wakeup,
                    AudioEvent::Position {
                        position_ms,
                        duration_ms: active.duration_ms,
                        epoch: timeline_epoch,
                    },
                );
                // A clamped or estimated duration cannot prove EOF. Only
                // recover a missing bus event after the decoder ran dry.
                if playing
                    && !pipeline_at_eos
                    && active
                        .timeline
                        .lock()
                        .is_ok_and(|map| map.exhausted && map.boundary.is_none())
                {
                    if position_ms == last_position_ms {
                        stalled_since.get_or_insert_with(Instant::now);
                    } else {
                        stalled_since = None;
                    }
                    if stalled_since.is_some_and(|t| {
                        t.elapsed()
                            >= Duration::from_millis(300).max(Duration::from_nanos(
                                active.sink_latency_ns.load(Ordering::Relaxed),
                            ))
                    }) {
                        pipeline_at_eos = true;
                        requested_state = PlaybackState::Stopped;
                        emit_event(
                            events,
                            wakeup,
                            AudioEvent::EndOfStream {
                                epoch: timeline_epoch,
                            },
                        );
                    }
                } else {
                    stalled_since = None;
                }
                if !pipeline_at_eos
                    && playing
                    && position_monitor.startup_timed_out(now, position_ms)
                {
                    requested_state = PlaybackState::Stopped;
                    let _ = active.set_state(gst::State::Null);
                    emit_event(
                        events,
                        wakeup,
                        AudioEvent::Error {
                            epoch: timeline_epoch,
                            error: AudioError::Output(
                                "playback never started (audio output unavailable?)".to_owned(),
                            ),
                        },
                    );
                }
                last_position_ms = position_ms;
            }
        }
    }
    drop(playback);
}

struct DecodeState {
    counters: Arc<diagnostics::Counters>,
    slot: Arc<Mutex<continuation::Slot>>,
    decoder: FileDecoder,
    analysis_enabled: Arc<AtomicBool>,
    stretcher: TimeStretcher,
    dsp: DspChain,
    shared_effects: Arc<SharedEffects>,
    effects_version: u64,
    speed_bits: Arc<AtomicU32>,
    stretch_mode: Arc<AtomicU8>,
    timeline: Arc<Mutex<TimelineMap>>,
    channels: usize,
    sample_rate: u32,
    /// Monotonic frame counter on `GStreamer`'s output clock (`appsrc` PTS).
    stream_frame: u64,
    /// Frame counter on the original decoded track timeline (progress & lyrics).
    source_frame: u64,
    sample_capacity: usize,
    raw_scratch: Vec<f32>,
    out_scratch: Vec<f32>,
    generation: u64,
    eos: bool,
}

#[derive(Debug, Clone, Copy)]
struct PendingSeek {
    started_at: Instant,
}

struct Playback {
    counters: Arc<diagnostics::Counters>,
    sink: gst::Element,
    slot: Arc<Mutex<continuation::Slot>>,
    format: StreamFormat,
    pipeline: gst::Pipeline,
    appsrc: gst_app::AppSrc,
    /// Whether the active platform driver probes out-of-band downstream
    /// hardware latency for this sink whenever it enters `Playing` or posts
    /// `GST_MESSAGE_LATENCY`.
    supports_latency_probe: bool,
    driver: Arc<dyn AudioOutputDriver>,
    sink_latency_ns: Arc<AtomicU64>,
    output_latency: SharedOutputLatency,
    latency_probe_in_flight: Arc<AtomicBool>,
    bus: gst::Bus,
    volume: gst::Element,
    speed_bits: Arc<AtomicU32>,
    stretch_mode: Arc<AtomicU8>,
    shared_effects: Arc<SharedEffects>,
    timeline: Arc<Mutex<TimelineMap>>,
    duration_ms: u64,
    analysis: Receiver<TimedAnalysis>,
    analysis_worker: Option<thread::JoinHandle<()>>,
    pending_analysis: VecDeque<TimedAnalysis>,

    /// Last playhead reported while Playing. Paused/Stopped re-report this
    /// value so the UI progress stays pinned at the pause point instead of
    /// snapping back to zero while the pipeline is parked.
    held_position_ms: u64,
    /// Throttle device reopen attempts during endpoint removal.
    last_reopen: Option<Instant>,
    /// Active flushing seek awaiting `GStreamer`'s `AsyncDone` preroll message.
    seek_in_flight: Option<PendingSeek>,
}

// Symphonia uses WAVE order. GStreamer inserts LFE2 before the side
// speakers. Height layouts also require PCM reordering and are unsupported.
fn gst_channel_mask(mask: u32) -> Result<u64, AudioError> {
    if mask & !0x7ff != 0 {
        return Err(AudioError::Decode("unsupported speaker positions".into()));
    }
    Ok(u64::from((mask & 0x1ff) | ((mask & 0x600) << 1)))
}

impl Playback {
    #[allow(clippy::too_many_arguments)]
    fn open(
        uri: &str,
        volume: f32,
        initial_speed: f32,
        initial_stretch_mode: TimeStretchMode,
        initial_effects: AudioEffects,
        analysis_enabled: Arc<AtomicBool>,
        output_latency: SharedOutputLatency,
        driver: Arc<dyn AudioOutputDriver>,
    ) -> Result<Self, AudioError> {
        let path = file_uri_to_path(uri).ok_or(AudioError::InvalidUri)?;
        let decoder = FileDecoder::open(&path)?;
        let format_info = decoder.format;
        let channels = usize::from(format_info.channels);
        let sample_rate = format_info.sample_rate;
        let duration_ms = format_info.duration_ms;
        let clamped_speed = initial_speed.clamp(MIN_SPEED, MAX_SPEED);
        let speed_bits = Arc::new(AtomicU32::new(clamped_speed.to_bits()));
        let stretch_mode = Arc::new(AtomicU8::new(initial_stretch_mode.to_u8()));
        let shared_effects = Arc::new(SharedEffects::new(initial_effects));
        let mut initial_map = TimelineMap::default();
        initial_map.reset(0, 0, clamped_speed);
        let timeline = Arc::new(Mutex::new(initial_map));
        let mut stretcher = TimeStretcher::with_mode(sample_rate, channels, initial_stretch_mode);
        stretcher.set_speed(clamped_speed);
        let dsp = DspChain::new(sample_rate, channels, initial_effects);
        let sample_cap = analysis::block_frames(sample_rate).saturating_mul(channels);
        let counters = Arc::new(diagnostics::Counters::default());
        let slot = Arc::new(Mutex::new(continuation::Slot::default()));
        let state = Arc::new(Mutex::new(DecodeState {
            counters: Arc::clone(&counters),
            slot: Arc::clone(&slot),
            decoder,
            analysis_enabled,
            stretcher,
            dsp,
            shared_effects: Arc::clone(&shared_effects),
            effects_version: 0,
            speed_bits: Arc::clone(&speed_bits),
            stretch_mode: Arc::clone(&stretch_mode),
            timeline: Arc::clone(&timeline),
            channels,
            sample_rate,
            stream_frame: 0,
            source_frame: 0,
            sample_capacity: sample_cap,
            raw_scratch: Vec::with_capacity(sample_cap),
            out_scratch: Vec::with_capacity(sample_cap),
            generation: 0,
            eos: false,
        }));
        let (analysis_tx, analysis_rx) = crossbeam_channel::bounded(32);
        // Dedicated best-effort analysis worker: audio pushes snapshots via
        // non-blocking `try_send` so Goertzel/NSDF DSP can never stall audio.
        let (analysis_job_tx, analysis_job_rx) = crossbeam_channel::bounded::<AnalysisJob>(2);
        let analysis_worker = thread::Builder::new()
            .name("wavora-analysis".to_owned())
            .spawn(move || analysis::run(sample_rate, channels, &analysis_job_rx, &analysis_tx))
            .ok();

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
        let mut caps = gst::Caps::builder("audio/x-raw")
            .field("format", format)
            .field("layout", "interleaved")
            .field("channels", channels_i32)
            .field("rate", rate_i32)
            .build();
        if channels > 2 {
            caps.make_mut().set(
                "channel-mask",
                gst::Bitmask::new(gst_channel_mask(format_info.mask)?),
            );
        }
        appsrc.set_caps(Some(&caps));
        appsrc.set_format(gst::Format::Time);
        appsrc.set_stream_type(gst_app::AppStreamType::Seekable);
        appsrc.set_block(true);
        // ~150 ms of interleaved f32 PCM (ADR-0013 `INV-SYNC-02`): snappy for
        // real-time EQ, stereo-width, speed, and Pause/Stop changes while
        // preserving >3× headroom for lookahead audio analysis.
        let bytes_per_sec = u64::from(sample_rate)
            .saturating_mul(u64::try_from(channels).unwrap_or(2))
            .saturating_mul(4);
        appsrc.set_max_bytes(bytes_per_sec * APPSRC_BUFFER_MS / 1_000);
        // appsrc carries a continuous stream. Per-track durations belong
        // to the source timeline and must not clip the following track.

        let need_state = state.clone();
        let seek_state = state;
        appsrc.set_callbacks(
            gst_app::AppSrcCallbacks::builder()
                .need_data(move |source, _| {
                    push_decoded_buffer(source, &need_state, &analysis_job_tx);
                })
                .seek_data(move |_, offset| seek_decoder(&seek_state, offset))
                .build(),
        );

        let convert = make_element("audioconvert", "wavora-convert")?;
        let resample = make_element("audioresample", "wavora-resample")?;
        let volume_element = make_element("volume", "wavora-volume")?;
        volume_element.set_property("volume", f64::from(volume));
        let sink = build_audio_sink(driver.as_ref(), false)?;
        counters.observe(&sink);
        let supports_latency_probe = driver.supports_latency_probe(&sink);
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
        if let Err(error) = pipeline.set_state(gst::State::Playing) {
            let _ = pipeline.set_state(gst::State::Null);
            return Err(AudioError::Output(error.to_string()));
        }
        let sink_latency_ns = if supports_latency_probe {
            Arc::clone(&output_latency.sink_latency_ns)
        } else {
            Arc::new(AtomicU64::new(0))
        };
        Ok(Self {
            counters,
            sink,
            slot,
            format: format_info,
            pipeline,
            appsrc,
            supports_latency_probe,
            driver,
            sink_latency_ns,
            output_latency,
            latency_probe_in_flight: Arc::new(AtomicBool::new(false)),
            bus,
            volume: volume_element,
            speed_bits,
            stretch_mode,
            shared_effects,
            timeline,
            duration_ms,
            analysis: analysis_rx,
            analysis_worker,
            pending_analysis: VecDeque::new(),

            held_position_ms: 0,
            last_reopen: None,
            seek_in_flight: None,
        })
    }

    fn set_state(&self, state: gst::State) -> Result<(), AudioError> {
        self.pipeline
            .set_state(state)
            .map(|_| ())
            .map_err(|error| AudioError::Output(error.to_string()))
    }

    fn reselect_clock(&self) -> Result<(), AudioError> {
        self.set_state(gst::State::Paused)?;
        self.set_state(gst::State::Playing)
    }

    /// A lost Windows endpoint may have a new default device already.
    /// Release the old endpoint and seek the same decoder back to the audible
    /// position before playing. A failed attempt stops and reports the error.
    fn reopen_output(&mut self) -> bool {
        if self.held_position_ms == 0
            || self.seek_in_flight.is_some()
            || self
                .last_reopen
                .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return false;
        }
        self.last_reopen = Some(Instant::now());
        self.set_state(gst::State::Null).is_ok()
            && self.set_state(gst::State::Paused).is_ok()
            && self.seek(self.held_position_ms).is_ok()
            && self.set_state(gst::State::Playing).is_ok()
    }

    fn seek(&mut self, milliseconds: u64) -> Result<(), AudioError> {
        self.pending_analysis.clear();
        while self.analysis.try_recv().is_ok() {}
        self.pipeline
            .seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::from_mseconds(milliseconds),
            )
            .map_err(|error| AudioError::Seek(error.to_string()))?;
        let clamped = if self.duration_ms > 0 {
            milliseconds.min(self.duration_ms)
        } else {
            milliseconds
        };
        self.held_position_ms = clamped;
        self.seek_in_flight = Some(PendingSeek {
            started_at: Instant::now(),
        });
        Ok(())
    }

    fn refresh_sink_latency(&mut self) {
        let _ = self.pipeline.recalculate_latency();
        if !self.supports_latency_probe {
            return;
        }
        if self
            .latency_probe_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        let shared_latency = self.output_latency.clone();
        let driver = Arc::clone(&self.driver);
        let in_flight = Arc::clone(&self.latency_probe_in_flight);
        let pid = std::process::id();
        let spawned = thread::Builder::new()
            .name("wavora-audio-latency".to_owned())
            .spawn(move || {
                if let Some((latency_ns, snapshot)) = driver.probe_output_latency(pid) {
                    let _ = shared_latency.store(latency_ns, snapshot);
                }
                in_flight.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            self.latency_probe_in_flight.store(false, Ordering::Release);
        }
    }

    fn audible_position_ns(&self) -> Option<u64> {
        let raw_stream_ns = self
            .pipeline
            .query_position::<gst::ClockTime>()
            .map(gst::ClockTime::nseconds)?;
        let sink_latency = self.sink_latency_ns.load(Ordering::Relaxed);
        Some(audible_stream_ns(raw_stream_ns, sink_latency))
    }

    fn position_ms(&self, audible_ns: u64) -> u64 {
        self.timeline.lock().map_or(audible_ns / 1_000_000, |map| {
            map.stream_to_source_ms(audible_ns, self.duration_ms)
        })
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn analysis_at(&mut self, position_ms: u64, av_sync_offset_ms: i32) -> Option<AudioFeatures> {
        const MAX_PENDING_ANALYSIS_FRAMES: usize = 128;
        let generation = self.timeline.lock().ok()?.audible_generation;
        while let Ok(frame) = self.analysis.try_recv() {
            self.pending_analysis.push_back(frame);
            while self.pending_analysis.len() > MAX_PENDING_ANALYSIS_FRAMES {
                self.pending_analysis.pop_front();
            }
        }
        while self
            .pending_analysis
            .front()
            .is_some_and(|frame| frame.generation < generation)
        {
            self.pending_analysis.pop_front();
        }
        let speed =
            f32::from_bits(self.speed_bits.load(Ordering::Relaxed)).clamp(MIN_SPEED, MAX_SPEED);
        // Strictly causal by default (0 ms speculative lead): visuals must never
        // precede audible sound, as human perception (ITU-R BT.1359) strongly
        // rejects visual-before-audio causality violations. Positive
        // `av_sync_offset_ms` delays visuals further for Bluetooth/wireless sinks;
        // negative values let users explicitly advance visuals if desired.
        let net_lead_ns =
            (-i64::from(av_sync_offset_ms).saturating_mul(1_000_000)) as f64 * f64::from(speed);
        pop_analysis_for_playhead(
            &mut self.pending_analysis,
            generation,
            position_ms,
            net_lead_ns.round() as i64,
        )
    }
}

fn audible_stream_ns(raw_stream_ns: u64, sink_latency_ns: u64) -> u64 {
    raw_stream_ns.saturating_sub(sink_latency_ns)
}

/// Clamps live audible playhead reporting to be monotonically non-decreasing
/// within a single playback epoch so mid-stream increases in `sink_latency_ns`
/// (e.g. asynchronous `PipeWire` / Bluetooth probe completion) pause advancement
/// cleanly instead of jumping backward (ADR-0027 `INV-SYNC-07`).
fn monotonic_audible_ms(live_ms: u64, held_ms: u64) -> u64 {
    live_ms.max(held_ms)
}

fn pop_analysis_for_playhead(
    pending: &mut VecDeque<TimedAnalysis>,
    generation: u64,
    position_ms: u64,
    net_lead_ns: i64,
) -> Option<AudioFeatures> {
    let target_ns = position_ms
        .saturating_mul(1_000_000)
        .saturating_add_signed(net_lead_ns);
    let mut latest = None;
    while pending
        .front()
        .is_some_and(|frame| frame.generation == generation && frame.position_ns <= target_ns)
    {
        latest = pending.pop_front().map(|frame| frame.features);
    }
    latest
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
        // Clear appsrc callbacks so the captured `analysis_job_tx` sender is
        // dropped before joining `analysis_worker`, guaranteeing an immediate
        // disconnect wakeup with zero deadlock risk.
        self.appsrc
            .set_callbacks(gst_app::AppSrcCallbacks::builder().build());
        if let Some(worker) = self.analysis_worker.take() {
            let (_, dummy_rx) = crossbeam_channel::bounded(0);
            self.analysis = dummy_rx;
            let _ = worker.join();
        }
    }
}

fn make_element(factory: &str, name: &str) -> Result<gst::Element, AudioError> {
    gst::ElementFactory::make(factory)
        .name(name)
        .build()
        .map_err(|error| AudioError::Output(format!("{factory}: {error}")))
}

fn build_audio_sink(
    driver: &dyn AudioOutputDriver,
    for_feedback: bool,
) -> Result<gst::Element, AudioError> {
    #[cfg(any(test, feature = "test-audio"))]
    {
        let _ = (driver, for_feedback);
        let sink = make_element("fakesink", "wavora-test-sink")?;
        // Pace playback like a real sink so EOS cannot race ahead of
        // position, seek and analysis events in controller tests.
        sink.set_property("sync", true);
        sink.set_property("async", false);
        Ok(sink)
    }
    #[cfg(not(any(test, feature = "test-audio")))]
    {
        let candidates = driver.sink_candidates();
        let sink = candidates
            .iter()
            .copied()
            .find_map(|factory| gst::ElementFactory::make(factory).build().ok())
            .ok_or_else(|| {
                AudioError::Output(format!(
                    "no usable audio sink installed (tried {})",
                    candidates.join(", ")
                ))
            })?;
        if for_feedback {
            driver.configure_feedback_sink(&sink);
        } else {
            driver.configure_playback_sink(&sink);
        }
        Ok(sink)
    }
}

#[allow(clippy::cast_precision_loss)]
fn push_decoded_buffer(
    appsrc: &gst_app::AppSrc,
    state: &Mutex<DecodeState>,
    analysis_jobs: &Sender<AnalysisJob>,
) {
    let Ok(mut state) = state.lock() else {
        let _ = appsrc.end_of_stream();
        return;
    };
    if state.eos {
        return;
    }
    let current_speed = f32::from_bits(state.speed_bits.load(Ordering::Relaxed));
    let current_mode = TimeStretchMode::from_u8(state.stretch_mode.load(Ordering::Relaxed));
    state.stretcher.set_mode(current_mode);
    state.stretcher.set_speed(current_speed);
    {
        let DecodeState {
            shared_effects,
            effects_version,
            dsp,
            ..
        } = &mut *state;
        if let Some(updated_effects) = shared_effects.sync_if_changed(effects_version) {
            dsp.set_effects(updated_effects);
        }
    }

    let sample_capacity = state.sample_capacity;
    let mut raw_samples = std::mem::take(&mut state.raw_scratch);
    let mut samples = std::mem::take(&mut state.out_scratch);
    samples.clear();
    let mut raw_frames_consumed = 0_u64;
    while samples.is_empty() {
        if let Err(error) = state.decoder.read_into(&mut raw_samples, sample_capacity) {
            state.eos = true;
            drop(state);
            gst::element_error!(appsrc, gst::StreamError::Decode, ("{error}"));
            return;
        }
        if raw_samples.is_empty() {
            if state.start_next() {
                continue;
            }
            if let Ok(mut map) = state.timeline.lock() {
                map.exhausted = true;
            }
            state.stretcher.flush(&mut samples);
            if samples.is_empty() {
                state.eos = true;
                state.raw_scratch = raw_samples;
                state.out_scratch = samples;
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
    state.dsp.process(&mut samples);
    let frame_count = samples.len() / state.channels;
    let start_stream_frame = state.stream_frame;
    let latency_frames = u64::try_from(state.stretcher.latency_frames()).unwrap_or_default();
    let emitted_source_frame = state.source_frame.saturating_sub(latency_frames);
    state.stream_frame = state
        .stream_frame
        .saturating_add(u64::try_from(frame_count).unwrap_or_default());
    state.source_frame = state.source_frame.saturating_add(raw_frames_consumed);
    let sample_rate = state.sample_rate;
    let start_stream_ns = start_stream_frame.saturating_mul(1_000_000_000) / u64::from(sample_rate);
    let start_source_ns =
        emitted_source_frame.saturating_mul(1_000_000_000) / u64::from(sample_rate);
    let effective_speed = state.stretcher.effective_speed();
    if let Ok(mut map) = state.timeline.lock() {
        map.push(TimeAnchor {
            generation: state.generation,
            stream_ns: start_stream_ns,
            source_ns: start_source_ns,
            speed: effective_speed,
        });
    }
    // Write PCM directly into a GStreamer buffer without an intermediate Vec<u8>.
    let byte_len = samples.len().saturating_mul(4);
    let Ok(mut buffer) = gst::Buffer::with_size(byte_len) else {
        state.raw_scratch = raw_samples;
        state.out_scratch = samples;
        drop(state);
        return;
    };
    if let Some(buf_mut) = buffer.get_mut() {
        if let Ok(mut map) = buf_mut.map_writable() {
            let dst = map.as_mut_slice();
            for (dst_chunk, &sample) in dst.as_chunks_mut::<4>().0.iter_mut().zip(&samples) {
                *dst_chunk = sample.to_ne_bytes();
            }
        }
        let duration_ns = u64::try_from(frame_count)
            .unwrap_or_default()
            .saturating_mul(1_000_000_000)
            / u64::from(sample_rate);
        buf_mut.set_pts(gst::ClockTime::from_nseconds(start_stream_ns));
        buf_mut.set_duration(gst::ClockTime::from_nseconds(duration_ns));
    }
    let analysis_job = state
        .analysis_enabled
        .load(Ordering::Relaxed)
        .then(|| AnalysisJob {
            buffer: buffer.clone(),
            start_frame: start_stream_frame,
            position_ns: state
                .source_frame
                .saturating_sub(latency_frames)
                .saturating_mul(1_000_000_000)
                / u64::from(sample_rate),
            generation: state.generation,
        });
    if let Some(job) = analysis_job
        && analysis_jobs.try_send(job).is_err()
    {
        state
            .counters
            .analysis_drops
            .fetch_add(1, Ordering::Relaxed);
    }
    let final_buffer = state.eos;
    state.raw_scratch = raw_samples;
    state.out_scratch = samples;
    drop(state);

    // A non-empty stretcher tail is the last buffer. Queue EOS behind it
    // because subsequent need-data callbacks return immediately at EOF.
    if appsrc.push_buffer(buffer).is_ok() && final_buffer {
        let _ = appsrc.end_of_stream();
    }
}

fn seek_decoder(state: &Mutex<DecodeState>, offset_ns: u64) -> bool {
    let Ok(mut state) = state.lock() else {
        return false;
    };
    // The initial appsrc seek must preserve the decoder's primed packet.
    if offset_ns == 0 && state.stream_frame == 0 && !state.eos {
        return true;
    }
    state.cancel_boundary();
    match state.decoder.try_seek(Duration::from_nanos(offset_ns)) {
        Ok(()) => {
            let target_frame =
                offset_ns.saturating_mul(u64::from(state.sample_rate)) / 1_000_000_000;
            state.stream_frame = target_frame;
            state.source_frame = target_frame;
            state.eos = false;
            state.stretcher.reset();
            state.dsp.reset();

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
    use std::path::Path;

    #[test]
    fn reopening_an_output_preserves_the_playhead_and_limits_retries() {
        gst::init().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reopen.wav");
        write_test_wav_samples(&path, 32_000);
        let mut playback = Playback::open(
            &path_to_file_uri(&path),
            0.0,
            1.0,
            TimeStretchMode::default(),
            AudioEffects::default(),
            Arc::new(AtomicBool::new(false)),
            SharedOutputLatency::default(),
            Arc::new(DefaultAudioOutputDriver),
        )
        .unwrap();
        assert!(
            !playback.reopen_output(),
            "do not retry missing outputs on startup"
        );
        playback.reselect_clock().unwrap();
        playback.held_position_ms = 1_200;
        assert!(playback.reopen_output());
        assert_eq!(playback.held_position_ms, 1_200);
        assert!(playback.seek_in_flight.is_some());
        playback.seek_in_flight = None;
        assert!(
            !playback.reopen_output(),
            "do not loop on an unplugged device"
        );
    }

    #[test]
    fn command_bursts_cannot_accelerate_position_reports_or_startup_timeout() {
        let mut monitor = PositionMonitor::default();
        let start = Instant::now();
        assert!(monitor.report_due(start));
        for ms in 0..5000 {
            let now = start + Duration::from_millis(ms);
            assert_eq!(monitor.report_due(now), ms != 0 && ms % 32 == 0);
            assert!(!monitor.startup_timed_out(now, 0));
        }
        assert!(monitor.startup_timed_out(start + STARTUP_TIMEOUT, 0));
    }

    #[test]
    fn progress_or_a_new_segment_clears_startup_timeout() {
        let mut monitor = PositionMonitor::default();
        let start = Instant::now();
        assert!(!monitor.startup_timed_out(start, 0));
        assert!(!monitor.startup_timed_out(start + STARTUP_TIMEOUT, 1));
        assert!(!monitor.startup_timed_out(start + STARTUP_TIMEOUT, 0));
        monitor.resume(PlaybackState::Playing);
        assert!(monitor.startup_timed_out(start + STARTUP_TIMEOUT * 2, 0));
        monitor.resume(PlaybackState::Paused);
        assert!(!monitor.startup_timed_out(start + STARTUP_TIMEOUT * 3, 0));
    }

    fn wait_for_state(controller: &AudioController, expected: PlaybackState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Ok(event) = controller.events.recv_deadline(deadline) {
            match event {
                AudioEvent::State { state, .. } if state == expected => return,
                AudioEvent::Error { error, .. } => panic!("playback failed: {error}"),
                _ => {}
            }
        }
        panic!("never reached {expected:?}");
    }

    #[test]
    fn stop_command_discards_playback_and_reports_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stop.wav");
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        let _ = controller.load(path_to_file_uri(&path));
        wait_for_state(&controller, PlaybackState::Playing);
        let _ = controller.stop();
        wait_for_state(&controller, PlaybackState::Stopped);
    }

    #[test]
    fn controller_decodes_plays_and_analyses_wav_without_gstreamer_decoder_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("controller.wav");
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        let _ = controller.load(path_to_file_uri(&path));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut playing = false;
        let mut adjusted_volume = false;
        let mut analysed = false;
        let mut reached_eos = false;
        let mut seen = Vec::new();
        while let Ok(event) = controller.events.recv_deadline(deadline) {
            seen.push(format!("{event:?}"));
            match event {
                AudioEvent::State {
                    state: PlaybackState::Playing,
                    ..
                } => {
                    playing = true;
                    if !adjusted_volume {
                        controller.set_volume(0.65);
                        controller.preview_volume(0.65);
                        adjusted_volume = true;
                    }
                }
                AudioEvent::Analysis { features, .. } if features.energy > 0.4 => {
                    analysed = true;
                }
                AudioEvent::EndOfStream { .. } => {
                    reached_eos = true;
                    break;
                }
                AudioEvent::Error { error, .. } => panic!("playback failed: {error}"),
                _ => {}
            }
        }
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

    #[test]
    fn idle_backoff_does_not_delay_commands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("idle.wav");
        write_test_wav(&path);
        let controller = AudioController::spawn(0.0).expect("start audio controller");
        thread::sleep(Duration::from_millis(600)); // deep idle, no pipeline open
        let _ = controller.load(path_to_file_uri(&path));
        let event = controller
            .events
            .recv_timeout(Duration::from_secs(2))
            .expect("load after idle never produced an event");
        assert!(
            matches!(
                event,
                AudioEvent::State {
                    state: PlaybackState::Buffering,
                    ..
                }
            ),
            "{event:?}"
        );
    }

    fn write_test_wav(path: &Path) {
        write_test_wav_samples(path, 4_000);
    }

    fn write_test_wav_samples(path: &Path, sample_count: u32) {
        const SAMPLE_RATE: u32 = 8_000;
        let data_len = sample_count * 2;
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
        for index in 0..sample_count {
            let phase = std::f32::consts::TAU * 430.0 * index as f32 / SAMPLE_RATE as f32;
            let sample = (phase.sin() * 16_000.0) as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, bytes).expect("write WAV fixture");
    }

    #[test]
    fn speaker_masks_preserve_rear_and_side_positions() {
        assert_eq!(super::gst_channel_mask(0x3f).unwrap(), 0x3f);
        assert_eq!(super::gst_channel_mask(0x60f).unwrap(), 0xc0f);
        assert_eq!(super::gst_channel_mask(0x63f).unwrap(), 0xc3f);
        assert!(super::gst_channel_mask(0x800).is_err());
    }

    #[test]
    fn continuous_output_obeys_the_latest_reservation_and_preserves_the_clock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("continuous.wav");
        write_test_wav_samples(&path, 6400);
        let uri = path_to_file_uri(&path);
        let controller = AudioController::spawn(0.).unwrap();
        drop(controller.clone());
        let first = controller.load(&uri);
        let stale = controller.prepare_next(first, Some(uri.clone()));
        let next = controller.prepare_next(first, Some(uri));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut crossed = false;
        let mut saw_position = false;
        let mut reported = false;
        loop {
            let event = controller
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("timed out waiting for queue handoff");
            match event {
                AudioEvent::Continued { from, epoch } => {
                    assert!(!crossed);
                    assert_eq!((from, epoch), (first, next));
                    assert_ne!(epoch, stale);
                    crossed = true;
                }
                AudioEvent::Position {
                    epoch, position_ms, ..
                } if crossed => {
                    assert_eq!(epoch, next);
                    if !saw_position {
                        assert!(position_ms < 400);
                    }
                    saw_position = true;
                }
                AudioEvent::Diagnostics { epoch, snapshot } if epoch == next => {
                    assert_eq!(snapshot.gaps, 0);
                    assert_eq!(snapshot.source.sample_rate, 8000);
                    reported = true;
                }
                AudioEvent::EndOfStream { epoch } => {
                    assert!(crossed && saw_position && reported);
                    assert_eq!(epoch, next);
                    break;
                }
                AudioEvent::Error { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    }

    #[test]
    fn seek_superseding_eos_keeps_the_new_epoch_live() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("race.wav");
        write_test_wav(&path);
        let controller = AudioController::spawn(0.).unwrap();
        let first = controller.load(path_to_file_uri(&path));
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut sought = None;
        loop {
            match controller
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("EOS after seek")
            {
                AudioEvent::EndOfStream { epoch } if sought.is_none() => {
                    assert_eq!(epoch, first);
                    sought = Some(controller.seek(200));
                }
                AudioEvent::EndOfStream { epoch } => {
                    assert_eq!(Some(epoch), sought);
                    break;
                }
                AudioEvent::Error { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    }

    #[test]
    fn cancelled_preroll_cannot_advance_playback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cancel.wav");
        write_test_wav(&path);
        let controller = AudioController::spawn(0.).unwrap();
        let uri = path_to_file_uri(&path);
        let first = controller.load(&uri);
        let _ = controller.prepare_next(first, Some(uri));
        let _ = controller.prepare_next(first, None);
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            match controller
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("EOS")
            {
                AudioEvent::Continued { .. } => panic!("stale reservation"),
                AudioEvent::EndOfStream { epoch } => {
                    assert_eq!(epoch, first);
                    break;
                }
                AudioEvent::Error { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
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

    #[test]
    fn controller_applies_audio_effects_before_analysis() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("eq-test.wav");
        write_test_wav(&path);

        // First play flat to measure baseline loudness.
        let measure_max_rms = |effects: AudioEffects| -> f32 {
            let controller = AudioController::spawn(0.0).expect("start audio controller");
            controller.set_effects(effects);
            let _ = controller.load(path_to_file_uri(&path));
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut max_rms = 0.0_f32;
            let mut reached_eos = false;
            while Instant::now() < deadline && !reached_eos {
                for event in controller.try_iter() {
                    match event {
                        AudioEvent::Analysis { features, .. } => {
                            max_rms = max_rms.max(features.rms);
                        }
                        AudioEvent::EndOfStream { .. } => reached_eos = true,
                        AudioEvent::Error { error, .. } => panic!("playback failed: {error}"),
                        _ => {}
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
            drop(controller);
            assert!(reached_eos, "did not reach EOS");
            max_rms
        };

        let flat_rms = measure_max_rms(AudioEffects::default());
        let mut cut = AudioEffects {
            enabled: true,
            ..AudioEffects::default()
        };
        cut.equalizer.set_preamp(-12.0);
        let cut_rms = measure_max_rms(cut);

        assert!(flat_rms > 0.1, "expected audible flat RMS, got {flat_rms}");
        assert!(
            cut_rms < flat_rms * 0.5,
            "expected -12 dB preamp to attenuate analyzed RMS (flat={flat_rms}, cut={cut_rms})"
        );
    }

    #[test]
    fn pipeline_posts_eos_after_stretcher_tail() {
        gst::init().expect("initialize GStreamer");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("tail.wav");
        write_test_wav(&path);

        // Observe the bus directly so the controller's position watchdog
        // cannot mask a missing EOS from appsrc.
        for speed in [1.0, 0.75, 1.5] {
            for mode in TimeStretchMode::ALL {
                let playback = Playback::open(
                    &path_to_file_uri(&path),
                    0.0,
                    speed,
                    mode,
                    AudioEffects::default(),
                    Arc::new(AtomicBool::new(false)),
                    SharedOutputLatency::default(),
                    Arc::new(DefaultAudioOutputDriver),
                )
                .expect("open playback");
                let message = playback.bus.timed_pop_filtered(
                    gst::ClockTime::from_seconds(2),
                    &[gst::MessageType::Eos, gst::MessageType::Error],
                );
                assert!(
                    message
                        .as_ref()
                        .is_some_and(|msg| msg.type_() == gst::MessageType::Eos),
                    "expected EOS in {mode:?} at {speed}x, got {message:?}"
                );
            }
        }
    }

    #[test]
    fn controller_plays_to_eos_across_speeds_and_stretch_modes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("stretch-e2e.wav");
        write_test_wav(&path);

        for mode in TimeStretchMode::ALL {
            let controller = AudioController::spawn(0.0).expect("start audio controller");
            controller.set_stretch_mode(mode);
            controller.set_speed(1.5);
            let _ = controller.load(path_to_file_uri(&path));

            let deadline = Instant::now() + Duration::from_secs(5);
            let mut reached_eos = false;
            while Instant::now() < deadline && !reached_eos {
                for event in controller.try_iter() {
                    match event {
                        AudioEvent::EndOfStream { .. } => reached_eos = true,
                        AudioEvent::Error { error, .. } => {
                            panic!("mode {mode:?} playback failed: {error}");
                        }
                        _ => {}
                    }
                }
                if !reached_eos {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            drop(controller);
            assert!(reached_eos, "mode {mode:?} did not reach EOS at 1.5x");
        }
    }

    #[test]
    fn analysis_pop_enforces_causality_and_applies_av_sync_offset() {
        let mut pending = VecDeque::new();
        let make = |ms: u64, energy: f32| TimedAnalysis {
            position_ns: ms * 1_000_000,
            generation: 0,
            features: AudioFeatures {
                energy,
                ..AudioFeatures::default()
            },
        };
        pending.push_back(make(100, 0.2));
        pending.push_back(make(130, 0.8));
        pending.push_back(make(160, 0.5));

        // Strictly causal (0 ms offset): at playhead 100 ms, only frames <= 100 ms pop;
        // future transients (130 ms, 160 ms) never fire before audible sound.
        let popped = pop_analysis_for_playhead(&mut pending, 0, 100, 0)
            .expect("should pop causal frame at 100 ms");
        assert!((popped.energy - 0.2).abs() < 1e-6);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending.front().unwrap().position_ns, 130_000_000);

        // Positive Bluetooth offset (+150 ms) delays the pop target: at playhead
        // 200 ms, target = 200 - 150 = 50 ms -> holds 130 ms and 160 ms.
        assert!(pop_analysis_for_playhead(&mut pending, 0, 200, -150_000_000).is_none());
        // Once playhead reaches 310 ms (target = 160 ms), both 130 ms and 160 ms pop.
        let delayed = pop_analysis_for_playhead(&mut pending, 0, 310, -150_000_000)
            .expect("should pop once Bluetooth delay elapses");
        assert!((delayed.energy - 0.5).abs() < 1e-6);

        // PipeWire downstream sink latency subtraction clamps cleanly at 0 during
        // initial fill and shifts stream time accurately once running.
        assert_eq!(audible_stream_ns(100_000_000, 186_000_000), 0);
        assert_eq!(audible_stream_ns(500_000_000, 186_000_000), 314_000_000);

        // Intra-epoch monotonic clamp holds high-water mark if sink latency
        // rises mid-playback (e.g., async Bluetooth latency probe landing after
        // initial playback started), then resumes smoothly once caught up.
        assert_eq!(monotonic_audible_ms(80, 0), 80);
        assert_eq!(monotonic_audible_ms(0, 80), 80);
        assert_eq!(monotonic_audible_ms(60, 80), 80);
        assert_eq!(monotonic_audible_ms(95, 80), 95);
    }

    #[test]
    fn transport_profile_headroom_matches_detected_protocols() {
        assert_eq!(
            OutputTransportProfile::detect(Some("alsa"), None, Some("alsa_output.pci.HDMI1"))
                .unreported_headroom_ms(),
            20
        );
        assert_eq!(
            OutputTransportProfile::detect(Some("bluez5"), Some("ldac"), None)
                .unreported_headroom_ms(),
            90
        );
        assert_eq!(
            OutputTransportProfile::detect(Some("bluez5"), Some("aptx_ll"), None)
                .unreported_headroom_ms(),
            35
        );
    }

    #[test]
    fn coalesce_commands_collapses_consecutive_seeks_and_preserves_order() {
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(AudioCommand::Seek {
            position_ms: 10_000,
            epoch: 1,
        })
        .expect("send");
        tx.send(AudioCommand::Seek {
            position_ms: 20_000,
            epoch: 2,
        })
        .expect("send");
        tx.send(AudioCommand::Seek {
            position_ms: 30_000,
            epoch: 3,
        })
        .expect("send");
        tx.send(AudioCommand::Pause).expect("send");
        tx.send(AudioCommand::Seek {
            position_ms: 40_000,
            epoch: 4,
        })
        .expect("send");
        tx.send(AudioCommand::Seek {
            position_ms: 50_000,
            epoch: 5,
        })
        .expect("send");

        let first = rx.recv().expect("first");
        let batch = coalesce_commands(first, &rx);
        assert_eq!(batch.len(), 3);
        assert!(matches!(
            batch[0],
            AudioCommand::Seek {
                position_ms: 30_000,
                epoch: 3
            }
        ));
        assert!(matches!(batch[1], AudioCommand::Pause));
        assert!(matches!(
            batch[2],
            AudioCommand::Seek {
                position_ms: 50_000,
                epoch: 5
            }
        ));
    }

    #[test]
    fn flac_44100_playback_advances_after_forward_and_backward_seeks() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/seek-44100.flac");
        let controller = AudioController::spawn(0.0).unwrap();
        let _ = controller.load(path_to_file_uri(&path));
        wait_for_state(&controller, PlaybackState::Playing);

        for target in [39_000, 106_000, 37_000] {
            let epoch = controller.seek(target);
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut previous = target;
            loop {
                match controller
                    .events
                    .recv_deadline(deadline)
                    .expect("FLAC playback stalled")
                {
                    AudioEvent::Position {
                        position_ms,
                        epoch: current,
                        ..
                    } if current == epoch => {
                        assert!(
                            position_ms >= previous,
                            "seek {target}: {previous} -> {position_ms}"
                        );
                        assert!(
                            position_ms < target + 3_000,
                            "stale position {position_ms} after seek {target}"
                        );
                        if position_ms >= target + 250 {
                            break;
                        }
                        previous = position_ms;
                    }
                    AudioEvent::Error { error, .. } => panic!("seek {target}: {error}"),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn seek_while_playing_reports_new_epoch_without_flashing_zero() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("seek-regression.wav");
        // 2.0 seconds at 8 kHz so playback stays comfortably active across the seek.
        write_test_wav_samples(&path, 16_000);

        let controller = AudioController::spawn(0.0).expect("start audio controller");
        let load_epoch = controller.load(path_to_file_uri(&path));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut started = false;
        while Instant::now() < deadline && !started {
            for event in controller.try_iter() {
                if let AudioEvent::Position {
                    position_ms, epoch, ..
                } = event
                    && epoch == load_epoch
                    && position_ms > 0
                {
                    started = true;
                }
            }
            if !started {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(started, "playback never advanced past 0 ms");

        let target_ms = 1_000;
        let seek_epoch = controller.seek(target_ms);
        assert!(seek_epoch > load_epoch);

        let seek_deadline = Instant::now() + Duration::from_secs(3);
        let mut post_seek_positions = Vec::new();
        while Instant::now() < seek_deadline && post_seek_positions.len() < 3 {
            for event in controller.try_iter() {
                match event {
                    AudioEvent::Position {
                        position_ms, epoch, ..
                    } if epoch == seek_epoch => {
                        post_seek_positions.push(position_ms);
                    }
                    AudioEvent::Error { error, .. } => panic!("unexpected audio error: {error}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        drop(controller);

        assert!(
            !post_seek_positions.is_empty(),
            "never received a post-seek position event at epoch {seek_epoch}"
        );
        for pos in &post_seek_positions {
            assert!(
                *pos >= target_ms.saturating_sub(50),
                "post-seek position flashed backwards or to zero: got {pos} ms (target {target_ms} ms), all={post_seek_positions:?}"
            );
        }
    }

    #[test]
    fn seek_while_paused_pins_position_to_target_and_resumes_from_there() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("paused-seek.wav");
        write_test_wav_samples(&path, 16_000);

        let controller = AudioController::spawn(0.0).expect("start audio controller");
        let load_epoch = controller.load(path_to_file_uri(&path));

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut started = false;
        while Instant::now() < deadline && !started {
            for event in controller.try_iter() {
                if let AudioEvent::Position {
                    position_ms, epoch, ..
                } = event
                    && epoch == load_epoch
                    && position_ms > 0
                {
                    started = true;
                }
            }
            if !started {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(started, "playback never advanced past 0 ms");

        controller.pause();
        let pause_deadline = Instant::now() + Duration::from_secs(2);
        let mut paused = false;
        while Instant::now() < pause_deadline && !paused {
            for event in controller.try_iter() {
                if matches!(
                    event,
                    AudioEvent::State {
                        state: PlaybackState::Paused,
                        ..
                    }
                ) {
                    paused = true;
                }
            }
            if !paused {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(paused, "playback never entered Paused state");

        let target_ms = 1_100;
        let seek_epoch = controller.seek(target_ms);
        thread::sleep(Duration::from_millis(80));
        controller.play();

        let resume_deadline = Instant::now() + Duration::from_secs(3);
        let mut resumed_positions = Vec::new();
        while Instant::now() < resume_deadline && resumed_positions.len() < 3 {
            for event in controller.try_iter() {
                match event {
                    AudioEvent::Position {
                        position_ms, epoch, ..
                    } if epoch == seek_epoch => {
                        resumed_positions.push(position_ms);
                    }
                    AudioEvent::Error { error, .. } => panic!("unexpected audio error: {error}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        drop(controller);

        assert!(
            !resumed_positions.is_empty(),
            "never received post-resume position at epoch {seek_epoch}"
        );
        for pos in &resumed_positions {
            assert!(
                *pos >= target_ms.saturating_sub(50),
                "paused seek snapped back to pre-pause position: got {pos} ms (target {target_ms} ms), all={resumed_positions:?}"
            );
        }
    }
}
