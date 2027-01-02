//! Platform-independent audio output policy and telemetry port (ADR-0025).
//!
//! Operating-system-specific sink selection, mixer rules, error recovery, and
//! live downstream latency monitoring are inverted via [`AudioOutputDriver`]
//! and implemented under `platforms/<os>/crates/wavora-platform-<os>`.

use gstreamer as gst;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Safety cap for OS-reported hardware sink latency (1 s).
pub const MAX_REPORTED_SINK_LATENCY_NS: u64 = 1_000_000_000;

/// Psychoacoustic causal sweet spot (ITU-R BT.1359): aiming for mathematical
/// 0 ms leaves zero margin against downstream jitter and pushes visuals into
/// the jarring visual-before-audio ("抢拍") zone. Targeting ~35 ms after sound
/// onset keeps visual reaction dead-center in human causal fusion (ADR-0014).
pub const PSYCHOACOUSTIC_SWEET_SPOT_NS: u64 = 35_000_000;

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
    /// Resolves the transport profile from OS audio sink metadata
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
    /// milliseconds added on top of the OS-reported graph latency.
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
    /// Applied latency reported by the OS audio graph.
    pub system_ms: u32,
    /// Protocol/codec-specific unreported DSP headroom.
    pub headroom_ms: u32,
    /// Psychoacoustic causal sweet-spot bias.
    pub sweet_spot_ms: u32,
    /// Total automatic latency subtracted from the raw stream clock.
    pub total_ms: u32,
}

/// Shared live hardware output latency state updated asynchronously by a
/// platform monitor and read lock-free on the playback clock path.
#[derive(Clone, Default)]
pub struct SharedOutputLatency {
    pub(crate) sink_latency_ns: Arc<AtomicU64>,
    snapshot: Arc<Mutex<Option<OutputLatencySnapshot>>>,
}

impl SharedOutputLatency {
    /// Stores a freshly observed latency reading and returns whether the
    /// user-visible snapshot changed.
    #[must_use]
    pub fn store(&self, latency_ns: u64, snapshot: OutputLatencySnapshot) -> bool {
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

    /// Returns the most recently published latency breakdown, if any.
    #[must_use]
    pub fn snapshot(&self) -> Option<OutputLatencySnapshot> {
        *self
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) type WakeupSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

/// Handle passed to an [`AudioOutputDriver`]'s background latency monitor so it
/// can wake the host UI loop when route/latency metadata changes.
#[derive(Clone)]
pub struct AudioLatencyWakeup {
    slot: WakeupSlot,
}

impl AudioLatencyWakeup {
    #[cfg_attr(any(test, feature = "test-audio"), allow(dead_code))]
    pub(crate) fn new(slot: WakeupSlot) -> Self {
        Self { slot }
    }

    /// Notifies the registered host wakeup callback, if any.
    pub fn wake(&self) {
        if let Some(cb) = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            cb();
        }
    }
}

/// RAII guard for a background OS output-latency monitor. Dropping the guard
/// must stop the monitor cleanly without blocking the UI thread.
pub trait OutputLatencyMonitor: Send + Sync {}

/// Platform-specific audio output policy and telemetry port (DIP).
pub trait AudioOutputDriver: Send + Sync {
    /// Ordered list of `GStreamer` audio sink factory names to try for live output.
    fn sink_candidates(&self) -> Vec<&'static str>;

    /// Applies platform-specific properties to a newly created music playback sink.
    fn configure_playback_sink(&self, _sink: &gst::Element) {}

    /// Applies platform-specific properties to a newly created short UI feedback sink.
    fn configure_feedback_sink(&self, _sink: &gst::Element) {}

    /// Whether `factory_name` belongs to a shared OS mixer that can safely mix
    /// concurrent UI feedback streams alongside active music playback.
    fn is_shared_mixer_sink(&self, _factory_name: &str) -> bool {
        false
    }

    /// Whether a `gst::ResourceError` originating from the active playback sink
    /// should trigger automatic output endpoint reopen recovery.
    fn reopen_on_output_error(&self) -> bool {
        false
    }

    /// Whether `sink` requires out-of-band downstream latency probing via
    /// [`Self::probe_output_latency`].
    fn supports_latency_probe(&self, _sink: &gst::Element) -> bool {
        false
    }

    /// Performs a synchronous point-in-time probe of downstream hardware output
    /// latency for `pid` (always invoked on a background thread).
    fn probe_output_latency(&self, _pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
        None
    }

    /// Starts an optional event-driven background latency monitor.
    fn spawn_latency_monitor(
        &self,
        _output_latency: SharedOutputLatency,
        _wakeup: AudioLatencyWakeup,
    ) -> Option<Box<dyn OutputLatencyMonitor>> {
        None
    }
}

/// Platform-neutral fallback driver used by headless tests and targets without
/// a dedicated platform crate.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAudioOutputDriver;

impl AudioOutputDriver for DefaultAudioOutputDriver {
    fn sink_candidates(&self) -> Vec<&'static str> {
        vec!["autoaudiosink"]
    }
}
