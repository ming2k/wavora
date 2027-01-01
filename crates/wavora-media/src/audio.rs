use crate::decoder::FileDecoder;
use crate::dsp::DspChain;
use crate::file_uri_to_path;
use crate::stretcher::{MAX_SPEED, MIN_SPEED, TimeStretcher};
use crossbeam_channel::{Receiver, Sender};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::collections::VecDeque;

#[cfg(all(target_os = "linux", not(any(test, feature = "test-audio"))))]
use std::io::BufReader;
#[cfg(any(test, unix))]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command};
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
use crate::StreamFormat;
pub use diagnostics::PlaybackDiagnostics;
use feedback::{FeedbackCue, FeedbackOutput, Sound};
/// Interleaved PCM headroom queued inside `GStreamer`'s `appsrc` (ADR-0013 `INV-SYNC-02`).
/// 150 ms halves real-time SFX/speed control latency vs. 300 ms while keeping
/// >3× headroom over the 40 ms analysis window.
const APPSRC_BUFFER_MS: u64 = 150;
/// Safety cap for OS/PipeWire-reported hardware sink latency (1 s).
const MAX_REPORTED_SINK_LATENCY_NS: u64 = 1_000_000_000;
/// Psychoacoustic causal sweet spot (ITU-R BT.1359): aiming for mathematical
/// 0 ms leaves zero margin against downstream jitter and pushes visuals into
/// the jarring visual-before-audio ("抢拍") zone. Targeting ~35 ms after sound
/// onset keeps visual reaction dead-center in human causal fusion (ADR-0014).
const PSYCHOACOUSTIC_SWEET_SPOT_NS: u64 = 35_000_000;
const POSITION_INTERVAL: Duration = Duration::from_millis(32);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum time to hold the optimistic seek target while waiting for
/// `GStreamer`'s `AsyncDone` bus message after a flushing seek.
const SEEK_SETTLE_TIMEOUT: Duration = Duration::from_millis(500);

/// Detected audio output transport / Bluetooth codec profile used to apply
/// protocol-specific unreported DSP/codec headroom (ADR-0014 `INV-SYNC-06`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTransportProfile {
    /// Direct wired ALSA / USB DAC / built-in speaker.
    Wired,
    /// HDMI / `DisplayPort` audio output (monitor / TV / AVR frame buffer).
    Hdmi,
    /// Low-latency Bluetooth (`aptX LL`, `FastStream`, `LC3`, `Opus`).
    BluetoothLowLatency,
    /// Standard / HD / Adaptive `aptX` Bluetooth A2DP.
    BluetoothAptx,
    /// Sony `LDAC` high-bitrate Bluetooth A2DP.
    BluetoothLdac,
    /// Classic `SBC` / `SBC-XQ` (or unspecified `BlueZ5` A2DP).
    BluetoothSbc,
    /// `AAC` Bluetooth A2DP (1024-sample frame + headset buffer).
    BluetoothAac,
}

impl OutputTransportProfile {
    /// Resolves the transport profile from `PipeWire` sink metadata
    /// (`device.api`, `api.bluez5.codec`, `node.name`).
    #[must_use]
    pub fn detect(
        device_api: Option<&str>,
        bluez_codec: Option<&str>,
        node_name: Option<&str>,
    ) -> Self {
        let is_bluez = device_api == Some("bluez5")
            || node_name.is_some_and(|n| n.starts_with("bluez_output."));
        if is_bluez {
            let codec = bluez_codec.unwrap_or("").to_ascii_lowercase();
            return match codec.as_str() {
                c if c.contains("aptx_ll")
                    || c.contains("faststream")
                    || c.contains("lc3")
                    || c.contains("opus") =>
                {
                    Self::BluetoothLowLatency
                }
                c if c.contains("aptx") => Self::BluetoothAptx,
                c if c.contains("ldac") => Self::BluetoothLdac,
                c if c.contains("aac") => Self::BluetoothAac,
                _ => Self::BluetoothSbc,
            };
        }
        let lower_name = node_name.unwrap_or("").to_ascii_lowercase();
        if lower_name.contains("hdmi") || lower_name.contains("displayport") {
            Self::Hdmi
        } else {
            Self::Wired
        }
    }

    /// Unreported internal codec / jitter-buffer / ANC DSP latency headroom in
    /// milliseconds added on top of `PipeWire`'s reported graph latency.
    #[must_use]
    pub const fn unreported_headroom_ms(self) -> u32 {
        match self {
            Self::Wired | Self::BluetoothSbc => 0,
            Self::Hdmi => 20,
            Self::BluetoothLowLatency => 35,
            Self::BluetoothAptx => 70,
            Self::BluetoothLdac => 90,
            Self::BluetoothAac => 115,
        }
    }

    /// Short human-readable protocol label for UI diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wired => "Wired / ALSA",
            Self::Hdmi => "HDMI / DP",
            Self::BluetoothLowLatency => "Bluetooth · Low-Latency",
            Self::BluetoothAptx => "Bluetooth · aptX",
            Self::BluetoothLdac => "Bluetooth · LDAC",
            Self::BluetoothSbc => "Bluetooth · SBC",
            Self::BluetoothAac => "Bluetooth · AAC",
        }
    }
}

/// Transparent breakdown of the live automatic audio output latency compensation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputLatencySnapshot {
    pub profile: OutputTransportProfile,
    /// Applied latency from `PipeWire` (`minNs + minQuantum + minRate`).
    pub pipewire_ms: u32,
    /// Protocol/codec-specific unreported DSP headroom.
    pub headroom_ms: u32,
    /// Psychoacoustic causal sweet-spot bias.
    pub sweet_spot_ms: u32,
    /// Total automatic latency subtracted from the raw stream clock.
    pub total_ms: u32,
}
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

type WakeupSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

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

/// Shared live hardware output latency state updated asynchronously by the
/// `PipeWire` monitor and read lock-free on the playback clock path.
#[derive(Clone, Default)]
struct SharedOutputLatency {
    sink_latency_ns: Arc<AtomicU64>,
    snapshot: Arc<Mutex<Option<OutputLatencySnapshot>>>,
}

impl SharedOutputLatency {
    fn store(&self, latency_ns: u64, snapshot: OutputLatencySnapshot) -> bool {
        self.sink_latency_ns.store(
            latency_ns.min(MAX_REPORTED_SINK_LATENCY_NS),
            Ordering::Relaxed,
        );
        let mut guard = self
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = *guard != Some(snapshot);
        *guard = Some(snapshot);
        changed
    }

    fn snapshot(&self) -> Option<OutputLatencySnapshot> {
        *self
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
    monitor_shutdown: Arc<AtomicBool>,
    monitor_child: Arc<Mutex<Option<Child>>>,
    worker: Option<thread::JoinHandle<()>>,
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
        let analysis_enabled = Arc::new(AtomicBool::new(true));
        let worker_analysis = Arc::clone(&analysis_enabled);
        let av_sync_offset_ms = Arc::new(AtomicI32::new(0));
        let worker_av_sync = Arc::clone(&av_sync_offset_ms);
        let output_latency = SharedOutputLatency::default();
        let monitor_shutdown = Arc::new(AtomicBool::new(false));
        let monitor_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let wakeup: WakeupSlot = Arc::new(Mutex::new(None));
        #[cfg(all(target_os = "linux", not(any(test, feature = "test-audio"))))]
        {
            spawn_pipewire_latency_monitor(
                output_latency.clone(),
                Arc::clone(&monitor_shutdown),
                Arc::clone(&monitor_child),
                Arc::clone(&wakeup),
            );
        }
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
                monitor_shutdown,
                monitor_child,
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
        self.monitor_shutdown.store(true, Ordering::Release);
        if let Some(mut child) = self
            .monitor_child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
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

fn audio_worker(
    commands: &Receiver<AudioCommand>,
    events: &Sender<AudioEvent>,
    initial_volume: f32,
    analysis_enabled: &Arc<AtomicBool>,
    av_sync_offset_ms: &Arc<AtomicI32>,
    output_latency: &SharedOutputLatency,
    wakeup: &WakeupSlot,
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
        feedback.update(pending_cue.filter(|_| {
            !wavora_domain::volume_is_muted(volume)
                && (!requested_state.is_active()
                    || (requested_state.is_playing()
                        && playback.as_ref().is_some_and(|p| {
                            p.sink
                                .factory()
                                .is_some_and(|f| shared_output(f.name().as_str()))
                        })))
        }));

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
                        if cfg!(windows)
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
                    let live = active.position_ms(audible_ns);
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
    /// `GstPipeWireSink` inherits directly from `GstBaseSink` (not
    /// `GstAudioBaseSink`): empirically, both `query_position()` and
    /// `GST_QUERY_LATENCY` return 0 ms downstream delay even on Bluetooth A2DP
    /// sinks. We probe `PipeWire`'s live graph latency (`pw-dump`) off-thread
    /// whenever `pipewiresink` enters `Playing` or posts `GST_MESSAGE_LATENCY`
    /// (device hot-switch) and subtract the exact `minNs + minQuantum + minRate`
    /// downstream hardware latency before mapping onto the source timeline.
    is_pipewire_sink: bool,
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
    fn open(
        uri: &str,
        volume: f32,
        initial_speed: f32,
        initial_stretch_mode: TimeStretchMode,
        initial_effects: AudioEffects,
        analysis_enabled: Arc<AtomicBool>,
        output_latency: SharedOutputLatency,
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
        let sink = build_audio_sink()?;
        counters.observe(&sink);
        let is_pipewire_sink = sink.factory().is_some_and(|f| f.name() == "pipewiresink");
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
        let sink_latency_ns = if is_pipewire_sink {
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
            is_pipewire_sink,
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
        if !self.is_pipewire_sink {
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
        let in_flight = Arc::clone(&self.latency_probe_in_flight);
        let pid = std::process::id();
        let spawned = thread::Builder::new()
            .name("wavora-pw-latency".to_owned())
            .spawn(move || {
                if let Some((latency_ns, snapshot)) = query_pipewire_output_latency(pid) {
                    shared_latency.store(latency_ns, snapshot);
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

/// Spawns an event-driven `PipeWire` graph monitor (`pw-dump -m -N`) that
/// sleeps at 0% CPU until an audio output route, stream link, device, codec,
/// or latency changes (e.g. hot-switching between Speakers and Bluetooth while
/// playing, paused, or idle), updating `output_latency` and waking the UI.
#[cfg(all(target_os = "linux", not(any(test, feature = "test-audio"))))]
fn spawn_pipewire_latency_monitor(
    output_latency: SharedOutputLatency,
    shutdown: Arc<AtomicBool>,
    monitor_child: Arc<Mutex<Option<Child>>>,
    wakeup: WakeupSlot,
) {
    use std::io::BufRead;
    use std::process::Stdio;

    let pid = std::process::id();
    let _ = thread::Builder::new()
        .name("wavora-pw-monitor".to_owned())
        .spawn(move || {
            let apply_snapshot = || {
                if shutdown.load(Ordering::Acquire) {
                    return;
                }
                if let Some((latency_ns, snapshot)) = query_pipewire_output_latency(pid) {
                    let changed = output_latency.store(latency_ns, snapshot);
                    if changed
                        && let Some(cb) = wakeup
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .clone()
                    {
                        cb();
                    }
                }
            };

            // Initial synchronous probe so Frame 0 & Settings -> VFX show the
            // active output immediately.
            apply_snapshot();
            if shutdown.load(Ordering::Acquire) {
                return;
            }

            let Ok(mut child) = Command::new("pw-dump")
                .args(["-m", "-N"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return;
            };
            {
                let mut slot = monitor_child
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if shutdown.load(Ordering::Acquire) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                *slot = Some(child);
            }

            let reader = BufReader::new(stdout);
            let mut batch_relevant = false;
            let mut saw_initial_dump = false;
            for line in reader.lines() {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                let Ok(line) = line else {
                    break;
                };
                if line.contains("\"default.audio.sink\"")
                    || line.contains("\"Latency\"")
                    || line.contains("\"api.bluez5.")
                    || line.contains("\"Audio/Sink\"")
                    || line.contains("\"PipeWire:Interface:Link\"")
                {
                    batch_relevant = true;
                }
                if line == "]" {
                    if saw_initial_dump && batch_relevant {
                        apply_snapshot();
                    }
                    saw_initial_dump = true;
                    batch_relevant = false;
                }
            }
        });
}

/// Probes `PipeWire`'s live graph via `pw-dump` to read the exact downstream
/// hardware output latency and transport/codec profile for this process's
/// active playback stream. Returns `None` on non-`PipeWire` systems.
fn query_pipewire_output_latency(pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
    let output = Command::new("pw-dump").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    parse_pipewire_dump_latency(text, pid)
}

/// Parses `pw-dump` JSON and extracts the downstream input latency (in ns) and
/// protocol-aware [`OutputLatencySnapshot`] for `pid`'s active
/// `Stream/Output/Audio` node, falling back to the `Audio/Sink` named by
/// `default.audio.sink` if the stream node is not yet linked.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn parse_pipewire_dump_latency(json: &str, pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
    let objects = serde_json::from_str::<Vec<serde_json::Value>>(json).ok()?;

    // 1. Read global clock rate & quantum + default audio sink name from Metadata.
    let mut clock_rate: f64 = 48_000.0;
    let mut clock_quantum: f64 = 1_024.0;
    let mut default_sink_name: Option<String> = None;
    let mut own_client_ids: Vec<u64> = Vec::new();

    for obj in &objects {
        let obj_type = obj.get("type").and_then(serde_json::Value::as_str);
        if obj_type == Some("PipeWire:Interface:Metadata")
            && let Some(entries) = obj.get("metadata").and_then(serde_json::Value::as_array)
        {
            for entry in entries {
                let key = entry.get("key").and_then(serde_json::Value::as_str);
                let val = entry.get("value");
                match key {
                    Some("clock.rate") => {
                        if let Some(r) = val.and_then(serde_json::Value::as_f64)
                            && r >= 8_000.0
                        {
                            clock_rate = r;
                        }
                    }
                    Some("clock.quantum") => {
                        if let Some(q) = val.and_then(serde_json::Value::as_f64)
                            && q >= 16.0
                        {
                            clock_quantum = q;
                        }
                    }
                    Some("default.audio.sink") => {
                        if let Some(name) = val
                            .and_then(|v| v.get("name"))
                            .and_then(serde_json::Value::as_str)
                        {
                            default_sink_name = Some(name.to_owned());
                        }
                    }
                    _ => {}
                }
            }
        } else if obj_type == Some("PipeWire:Interface:Client")
            && let Some(id) = obj.get("id").and_then(serde_json::Value::as_u64)
            && let Some(proc_pid) = obj
                .pointer("/info/props/application.process.id")
                .and_then(serde_json::Value::as_u64)
            && proc_pid == u64::from(pid)
        {
            own_client_ids.push(id);
        }
    }

    let extract_input_latency_ns = |obj: &serde_json::Value| -> Option<u64> {
        let latencies = obj.pointer("/info/params/Latency")?.as_array()?;
        for entry in latencies {
            if entry.get("direction").and_then(serde_json::Value::as_str) != Some("Input") {
                continue;
            }
            let min_ns = entry
                .get("minNs")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let min_quantum = entry
                .get("minQuantum")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0);
            let min_rate = entry
                .get("minRate")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0);
            let quantum_ns = (min_quantum * clock_quantum / clock_rate * 1e9).round() as u64;
            let rate_ns = (min_rate / clock_rate * 1e9).round() as u64;
            return Some(min_ns.saturating_add(quantum_ns).saturating_add(rate_ns));
        }
        None
    };

    // Find our own active Stream/Output/Audio node (if currently playing).
    let own_stream_node = objects.iter().find(|obj| {
        obj.get("type").and_then(serde_json::Value::as_str) == Some("PipeWire:Interface:Node")
            && obj
                .pointer("/info/props/media.class")
                .and_then(serde_json::Value::as_str)
                == Some("Stream/Output/Audio")
            && obj
                .pointer("/info/props/client.id")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|cid| own_client_ids.contains(&cid))
    });

    // If our stream is explicitly linked to a sink (e.g. routed to Bluetooth in
    // a patchbay while system default is Speakers), resolve the actual linked
    // sink node instead of assuming `default.audio.sink`.
    let linked_sink_node = own_stream_node
        .and_then(|n| n.get("id").and_then(serde_json::Value::as_u64))
        .and_then(|stream_id| {
            objects.iter().find_map(|obj| {
                if obj.get("type").and_then(serde_json::Value::as_str)
                    != Some("PipeWire:Interface:Link")
                {
                    return None;
                }
                let out_node = obj
                    .pointer("/info/output-node-id")
                    .and_then(serde_json::Value::as_u64)?;
                if out_node != stream_id {
                    return None;
                }
                let in_node = obj
                    .pointer("/info/input-node-id")
                    .and_then(serde_json::Value::as_u64)?;
                objects.iter().find(|cand| {
                    cand.get("id").and_then(serde_json::Value::as_u64) == Some(in_node)
                        && cand.get("type").and_then(serde_json::Value::as_str)
                            == Some("PipeWire:Interface:Node")
                })
            })
        });

    let default_sink_node = default_sink_name.as_deref().and_then(|target_name| {
        objects.iter().find(|obj| {
            obj.get("type").and_then(serde_json::Value::as_str) == Some("PipeWire:Interface:Node")
                && obj
                    .pointer("/info/props/node.name")
                    .and_then(serde_json::Value::as_str)
                    == Some(target_name)
        })
    });

    let target_sink_node = linked_sink_node.or(default_sink_node);
    let profile = OutputTransportProfile::detect(
        target_sink_node
            .and_then(|n| n.pointer("/info/props/device.api"))
            .and_then(serde_json::Value::as_str),
        target_sink_node
            .and_then(|n| n.pointer("/info/props/api.bluez5.codec"))
            .and_then(serde_json::Value::as_str),
        target_sink_node
            .and_then(|n| n.pointer("/info/props/node.name"))
            .and_then(serde_json::Value::as_str)
            .or(default_sink_name.as_deref()),
    );

    // Direct output is already in sync. Publish zero even without latency
    // metadata so switching from Bluetooth clears the previous compensation.
    if profile == OutputTransportProfile::Wired
        && (target_sink_node.is_some() || own_stream_node.is_some())
    {
        return Some((
            0,
            OutputLatencySnapshot {
                profile,
                pipewire_ms: 0,
                headroom_ms: 0,
                sweet_spot_ms: 0,
                total_ms: 0,
            },
        ));
    }

    let finish = |pipewire_ns: u64| -> (u64, OutputLatencySnapshot) {
        let headroom_ms = profile.unreported_headroom_ms();
        let dsp_headroom_ns = u64::from(headroom_ms).saturating_mul(1_000_000);
        let raw_total_ns = pipewire_ns
            .saturating_add(dsp_headroom_ns)
            .saturating_add(PSYCHOACOUSTIC_SWEET_SPOT_NS)
            .min(MAX_REPORTED_SINK_LATENCY_NS);
        // Round automatic total cleanly to the 10 ms grid matching the UI trim
        // step (e.g. 221 ms -> 220 ms) so values read crisply without ±1 ms noise.
        let rounded_total_ms = ((raw_total_ns / 1_000_000) + 5) / 10 * 10;
        let total_ns = rounded_total_ms
            .saturating_mul(1_000_000)
            .min(MAX_REPORTED_SINK_LATENCY_NS);
        let snapshot = OutputLatencySnapshot {
            profile,
            pipewire_ms: (pipewire_ns / 1_000_000) as u32,
            headroom_ms,
            sweet_spot_ms: (PSYCHOACOUSTIC_SWEET_SPOT_NS / 1_000_000) as u32,
            total_ms: (total_ns / 1_000_000) as u32,
        };
        (total_ns, snapshot)
    };

    // 2. Prefer our own linked Stream/Output/Audio node (includes full downstream path).
    if let Some(stream_node) = own_stream_node
        && let Some(lat) = extract_input_latency_ns(stream_node)
    {
        return Some(finish(lat));
    }

    // 3. Fallback: read the target Audio/Sink node's input latency + 1 stream quantum.
    if let Some(sink_node) = target_sink_node
        && let Some(sink_lat) = extract_input_latency_ns(sink_node)
    {
        let one_quantum_ns = (clock_quantum / clock_rate * 1e9).round() as u64;
        return Some(finish(sink_lat.saturating_add(one_quantum_ns)));
    }

    None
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

/// Resolves the `PipeWire` client socket path using `libpipewire`'s standard
/// environment precedence (`PIPEWIRE_REMOTE`, `PIPEWIRE_RUNTIME_DIR`,
/// `XDG_RUNTIME_DIR`).
#[cfg(unix)]
#[cfg_attr(feature = "test-audio", allow(dead_code))]
fn resolve_pipewire_socket_path(
    pipewire_remote: Option<&str>,
    pipewire_runtime_dir: Option<&str>,
    xdg_runtime_dir: Option<&str>,
) -> Option<PathBuf> {
    let remote = pipewire_remote
        .filter(|value| !value.is_empty())
        .unwrap_or("pipewire-0");
    let remote_path = Path::new(remote);
    if remote_path.is_absolute() {
        return Some(remote_path.to_path_buf());
    }
    let runtime_dir = pipewire_runtime_dir
        .filter(|value| !value.is_empty())
        .or_else(|| xdg_runtime_dir.filter(|value| !value.is_empty()))?;
    Some(Path::new(runtime_dir).join(remote_path))
}

#[cfg(unix)]
#[cfg_attr(any(test, feature = "test-audio"), allow(dead_code))]
fn pipewire_socket_reachable() -> bool {
    let remote = std::env::var("PIPEWIRE_REMOTE").ok();
    let pw_runtime = std::env::var("PIPEWIRE_RUNTIME_DIR").ok();
    let xdg_runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let Some(path) = resolve_pipewire_socket_path(
        remote.as_deref(),
        pw_runtime.as_deref(),
        xdg_runtime.as_deref(),
    ) else {
        return false;
    };
    std::os::unix::net::UnixStream::connect(path).is_ok()
}

/// Use explicit endpoint factories on Windows. An automatic sink can
/// silently fall back to a fake device when no audio endpoint is available.
#[cfg(any(windows, test))]
pub(crate) const WINDOWS_AUDIO_SINKS: &[&str] = &["wasapi2sink", "wasapisink", "directsoundsink"];

fn shared_output(factory: &str) -> bool {
    matches!(
        factory,
        "pipewiresink" | "pulsesink" | "wasapi2sink" | "wasapisink"
    )
}

#[cfg(not(any(test, feature = "test-audio")))]
fn output_candidates() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        WINDOWS_AUDIO_SINKS
    }
    #[cfg(target_os = "linux")]
    {
        // Construction alone does not prove that PipeWire accepts connections.
        if pipewire_socket_reachable() {
            &["pipewiresink", "pulsesink", "autoaudiosink", "alsasink"]
        } else {
            &["pulsesink", "autoaudiosink", "alsasink"]
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        &["autoaudiosink"]
    }
}

fn build_audio_sink() -> Result<gst::Element, AudioError> {
    #[cfg(any(test, feature = "test-audio"))]
    {
        let sink = make_element("fakesink", "wavora-test-sink")?;
        // Pace playback like a real sink so EOS cannot race ahead of
        // position, seek and analysis events in controller tests.
        sink.set_property("sync", true);
        sink.set_property("async", false);
        Ok(sink)
    }
    #[cfg(not(any(test, feature = "test-audio")))]
    {
        let candidates = output_candidates();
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
        if sink
            .factory()
            .is_some_and(|f| matches!(f.name().as_str(), "wasapi2sink" | "wasapisink"))
        {
            // Both music and feedback must go through the Windows mixer.
            // Keep the default endpoint dynamic and surface device failures.
            sink.set_property("exclusive", false);
            if sink.has_property("continue-on-error") {
                sink.set_property("continue-on-error", false);
            }
        }
        // PulseAudio otherwise buffers 200 ms downstream of our gain element.
        if sink.factory().is_some_and(|f| f.name() == "pulsesink") {
            sink.set_property("buffer-time", 40_000_i64);
            sink.set_property("latency-time", 5_000_i64);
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

    #[test]
    fn windows_output_prefers_shared_wasapi_and_never_fakes_playback() {
        assert_eq!(
            WINDOWS_AUDIO_SINKS,
            ["wasapi2sink", "wasapisink", "directsoundsink"]
        );
        assert!(shared_output("wasapi2sink"));
        assert!(shared_output("wasapisink"));
        assert!(!shared_output("autoaudiosink"));
        assert!(!shared_output("alsasink"));
    }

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
    }

    #[test]
    fn parse_pipewire_dump_extracts_stream_and_default_sink_latency() {
        let dump = r#"[
            {
                "id": 31,
                "type": "PipeWire:Interface:Metadata",
                "metadata": [
                    {"key": "clock.rate", "value": 48000},
                    {"key": "clock.quantum", "value": 1024}
                ]
            },
            {
                "id": 39,
                "type": "PipeWire:Interface:Metadata",
                "metadata": [
                    {"key": "default.audio.sink", "value": {"name": "bluez_output.test"}}
                ]
            },
            {
                "id": 110,
                "type": "PipeWire:Interface:Client",
                "info": {"props": {"application.process.id": 4242}}
            },
            {
                "id": 123,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "props": {"media.class": "Stream/Output/Audio", "client.id": 110},
                    "params": {
                        "Latency": [
                            {"direction": "Input", "minQuantum": 1.0, "minRate": 0, "minNs": 164854166}
                        ]
                    }
                }
            },
            {
                "id": 45,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "props": {
                        "media.class": "Audio/Sink",
                        "node.name": "bluez_output.test",
                        "device.api": "bluez5",
                        "api.bluez5.codec": "sbc"
                    },
                    "params": {
                        "Latency": [
                            {"direction": "Input", "minQuantum": 0.0, "minRate": 0, "minNs": 164854166}
                        ]
                    }
                }
            }
        ]"#;

        // Own PID on BlueZ5 SBC: 164.854 ms + 21.333 ms + 0 ms + 35 ms = 221.187 ms -> rounds cleanly to 220 ms.
        let (own_ns, own_snap) =
            parse_pipewire_dump_latency(dump, 4242).expect("own stream latency");
        assert_eq!(own_snap.profile, OutputTransportProfile::BluetoothSbc);
        assert_eq!(own_ns, 220_000_000);
        assert_eq!(own_snap.total_ms, 220);
        assert_eq!(own_snap.headroom_ms, 0);

        // Unknown PID falls back cleanly to default.audio.sink + 1 quantum + SBC + sweet spot (220 ms).
        let (fallback_ns, _) =
            parse_pipewire_dump_latency(dump, 9999).expect("default sink fallback");
        assert_eq!(fallback_ns, 220_000_000);

        // Bluetooth AAC receives +115 ms headroom (336 ms -> rounds to 340 ms).
        let aac_dump = dump.replace("\"sbc\"", "\"aac\"");
        let (aac_ns, aac_snap) = parse_pipewire_dump_latency(&aac_dump, 4242).expect("aac");
        assert_eq!(aac_snap.profile, OutputTransportProfile::BluetoothAac);
        assert_eq!(aac_ns, 340_000_000);

        // Direct speakers bypass both reported latency and the sweet spot.
        let wired_dump = dump
            .replace("bluez_output.test", "alsa_output.speaker")
            .replace("\"bluez5\"", "\"alsa\"");
        let (wired_ns, wired_snap) =
            parse_pipewire_dump_latency(&wired_dump, 4242).expect("wired stream latency");
        assert_eq!(wired_snap.profile, OutputTransportProfile::Wired);
        assert_eq!(wired_snap.headroom_ms, 0);
        assert_eq!(wired_ns, 0);
        assert_eq!(wired_snap.pipewire_ms, 0);
        assert_eq!(wired_snap.sweet_spot_ms, 0);
        assert_eq!(wired_snap.total_ms, 0);
        assert_eq!(
            parse_pipewire_dump_latency(&wired_dump, 9999),
            Some((0, wired_snap))
        );

        // HDMI output receives +20 ms headroom.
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

        // Explicit PipeWire Link overrides default.audio.sink (e.g. Wavora routed
        // to Bluetooth LDAC while system default is wired Speakers).
        let linked_dump = r#"[
            {"id": 31, "type": "PipeWire:Interface:Metadata", "metadata": [{"key": "clock.rate", "value": 48000}, {"key": "clock.quantum", "value": 1024}]},
            {"id": 39, "type": "PipeWire:Interface:Metadata", "metadata": [{"key": "default.audio.sink", "value": {"name": "alsa_output.speaker"}}]},
            {"id": 110, "type": "PipeWire:Interface:Client", "info": {"props": {"application.process.id": 4242}}},
            {"id": 123, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": 110}, "params": {"Latency": [{"direction": "Input", "minQuantum": 1.0, "minRate": 0, "minNs": 150000000}]}}},
            {"id": 45, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "bluez_output.ldac", "device.api": "bluez5", "api.bluez5.codec": "ldac"}, "params": {"Latency": [{"direction": "Input", "minQuantum": 0.0, "minRate": 0, "minNs": 150000000}]}}},
            {"id": 61, "type": "PipeWire:Interface:Node", "info": {"props": {"media.class": "Audio/Sink", "node.name": "alsa_output.speaker", "device.api": "alsa"}, "params": {"Latency": [{"direction": "Input", "minQuantum": 1.0, "minRate": 0, "minNs": 0}]}}},
            {"id": 200, "type": "PipeWire:Interface:Link", "info": {"output-node-id": 123, "input-node-id": 45}}
        ]"#;
        let (linked_ns, linked_snap) =
            parse_pipewire_dump_latency(linked_dump, 4242).expect("linked sink latency");
        assert_eq!(linked_snap.profile, OutputTransportProfile::BluetoothLdac);
        assert_eq!(linked_snap.headroom_ms, 90);
        // 150 + 21.333 + 90 + 35 = 296.333 ms -> rounds cleanly to 300 ms.
        assert_eq!(linked_ns, 300_000_000);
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

    #[cfg(unix)]
    #[test]
    fn resolve_pipewire_socket_path_follows_libpipewire_precedence() {
        assert_eq!(
            resolve_pipewire_socket_path(None, None, Some("/run/user/1000")),
            Some(PathBuf::from("/run/user/1000/pipewire-0"))
        );
        assert_eq!(
            resolve_pipewire_socket_path(
                Some("pipewire-1"),
                Some("/run/pw"),
                Some("/run/user/1000")
            ),
            Some(PathBuf::from("/run/pw/pipewire-1"))
        );
        assert_eq!(
            resolve_pipewire_socket_path(Some("/tmp/custom-pw"), None, None),
            Some(PathBuf::from("/tmp/custom-pw"))
        );
        assert_eq!(resolve_pipewire_socket_path(None, None, None), None);
    }

    #[cfg(unix)]
    #[test]
    fn pipewire_socket_connect_distinguishes_live_listener_from_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket_path = dir.path().join("pipewire-0");
        assert!(std::os::unix::net::UnixStream::connect(&socket_path).is_err());

        let _listener = std::os::unix::net::UnixListener::bind(&socket_path).expect("bind socket");
        assert!(std::os::unix::net::UnixStream::connect(&socket_path).is_ok());
    }
}
