//! Linux `GStreamer` audio output driver (`PipeWire` / `PulseAudio` / `ALSA`)
//! and event-driven `pw-dump` output latency monitor (ADR-0014, ADR-0025).

use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::PathBuf;
use wavora_media::{
    AudioLatencyWakeup, AudioOutputDriver, MAX_REPORTED_SINK_LATENCY_NS, OutputLatencyMonitor,
    OutputLatencySnapshot, OutputTransportProfile, PSYCHOACOUSTIC_SWEET_SPOT_NS,
    SharedOutputLatency,
};

/// Linux audio output strategy preferring live `PipeWire`, falling back to
/// `PulseAudio`, `autoaudiosink`, and `ALSA`.
#[derive(Debug, Default, Clone, Copy)]
pub struct LinuxAudioOutputDriver;

impl AudioOutputDriver for LinuxAudioOutputDriver {
    fn sink_candidates(&self) -> Vec<&'static str> {
        // Construction alone does not prove that PipeWire accepts connections.
        if pipewire_socket_reachable() {
            vec!["pipewiresink", "pulsesink", "autoaudiosink", "alsasink"]
        } else {
            vec!["pulsesink", "autoaudiosink", "alsasink"]
        }
    }

    fn configure_playback_sink(&self, sink: &gst::Element) {
        // PulseAudio otherwise buffers 200 ms downstream of our gain element.
        if sink.factory().is_some_and(|f| f.name() == "pulsesink") {
            sink.set_property("buffer-time", 40_000_i64);
            sink.set_property("latency-time", 5_000_i64);
        }
    }

    fn configure_feedback_sink(&self, sink: &gst::Element) {
        self.configure_playback_sink(sink);
        if sink.factory().is_some_and(|f| f.name() == "pipewiresink") {
            let props = gst::Structure::builder("props")
                .field("node.latency", "128/48000")
                .build();
            sink.set_property("stream-properties", props);
        }
    }

    fn is_shared_mixer_sink(&self, factory_name: &str) -> bool {
        matches!(factory_name, "pipewiresink" | "pulsesink")
    }

    fn supports_latency_probe(&self, sink: &gst::Element) -> bool {
        // `GstPipeWireSink` inherits directly from `GstBaseSink` (not
        // `GstAudioBaseSink`): empirically both `query_position()` and
        // `GST_QUERY_LATENCY` report 0 ms downstream delay on Bluetooth A2DP.
        sink.factory().is_some_and(|f| f.name() == "pipewiresink")
    }

    fn probe_output_latency(&self, pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
        query_pipewire_output_latency(pid)
    }

    fn spawn_latency_monitor(
        &self,
        output_latency: SharedOutputLatency,
        wakeup: AudioLatencyWakeup,
    ) -> Option<Box<dyn OutputLatencyMonitor>> {
        #[cfg(target_os = "linux")]
        {
            Some(Box::new(PipeWireLatencyMonitor::spawn(
                output_latency,
                wakeup,
            )))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (output_latency, wakeup);
            None
        }
    }
}

#[cfg(target_os = "linux")]
struct PipeWireLatencyMonitor {
    shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    child: std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>,
}

#[cfg(target_os = "linux")]
impl OutputLatencyMonitor for PipeWireLatencyMonitor {}

#[cfg(target_os = "linux")]
impl Drop for PipeWireLatencyMonitor {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(mut child) = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
impl PipeWireLatencyMonitor {
    /// Spawns an event-driven `PipeWire` graph monitor (`pw-dump -m -N`) that
    /// sleeps at 0% CPU until an audio output route, stream link, device, codec,
    /// or latency changes, updating `output_latency` and waking the UI.
    fn spawn(output_latency: SharedOutputLatency, wakeup: AudioLatencyWakeup) -> Self {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};

        let shutdown = Arc::new(AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<std::process::Child>>> = Arc::new(Mutex::new(None));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_child = Arc::clone(&child_slot);
        let pid = std::process::id();

        let _ = std::thread::Builder::new()
            .name("wavora-pw-monitor".to_owned())
            .spawn(move || {
                let apply_snapshot = || {
                    if thread_shutdown.load(Ordering::Acquire) {
                        return;
                    }
                    if let Some((latency_ns, snapshot)) = query_pipewire_output_latency(pid)
                        && output_latency.store(latency_ns, snapshot)
                    {
                        wakeup.wake();
                    }
                };

                // Initial synchronous probe so Frame 0 & Settings -> VFX show
                // the active output immediately.
                apply_snapshot();
                if thread_shutdown.load(Ordering::Acquire) {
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
                    let mut slot = thread_child
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if thread_shutdown.load(Ordering::Acquire) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    *slot = Some(child);
                }

                let reader = std::io::BufReader::new(stdout);
                let mut batch_relevant = false;
                let mut saw_initial_dump = false;
                for line in reader.lines() {
                    if thread_shutdown.load(Ordering::Acquire) {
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

        Self {
            shutdown,
            child: child_slot,
        }
    }
}

/// Resolves the `PipeWire` client socket path using `libpipewire`'s standard
/// environment precedence (`PIPEWIRE_REMOTE`, `PIPEWIRE_RUNTIME_DIR`,
/// `XDG_RUNTIME_DIR`).
#[must_use]
pub fn resolve_pipewire_socket_path(
    pipewire_remote: Option<&str>,
    pipewire_runtime_dir: Option<&str>,
    xdg_runtime_dir: Option<&str>,
) -> Option<PathBuf> {
    let remote = pipewire_remote
        .filter(|value| !value.is_empty())
        .unwrap_or("pipewire-0");
    // PipeWire socket names follow Linux path rules even when the workspace
    // is tested on another host. A drive prefix has no special meaning here.
    if remote.starts_with('/') {
        return Some(PathBuf::from(remote));
    }
    let runtime_dir = pipewire_runtime_dir
        .filter(|value| !value.is_empty())
        .or_else(|| xdg_runtime_dir.filter(|value| !value.is_empty()))?;
    let base = runtime_dir.strip_suffix('/').unwrap_or(runtime_dir);
    Some(PathBuf::from(format!("{base}/{remote}")))
}

fn pipewire_socket_reachable() -> bool {
    #[cfg(unix)]
    {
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
    #[cfg(not(unix))]
    {
        false
    }
}

/// Probes `PipeWire`'s live graph via `pw-dump` to read the exact downstream
/// hardware output latency and transport/codec profile for `pid`'s active
/// playback stream.
#[must_use]
pub fn query_pipewire_output_latency(pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
    let output = std::process::Command::new("pw-dump").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    parse_pipewire_dump_latency(text, pid)
}

/// Parses `pw-dump` JSON and extracts the downstream input latency (in ns) and
/// protocol-aware [`OutputLatencySnapshot`] for `pid`'s active
/// `Stream/Output/Audio` node, falling back to `default.audio.sink` if the
/// stream node is not yet linked.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn parse_pipewire_dump_latency(json: &str, pid: u32) -> Option<(u64, OutputLatencySnapshot)> {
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

    if profile == OutputTransportProfile::Wired
        && (target_sink_node.is_some() || own_stream_node.is_some())
    {
        return Some((
            0,
            OutputLatencySnapshot {
                profile,
                system_ms: 0,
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
        let rounded_total_ms = ((raw_total_ns / 1_000_000) + 5) / 10 * 10;
        let total_ns = rounded_total_ms
            .saturating_mul(1_000_000)
            .min(MAX_REPORTED_SINK_LATENCY_NS);
        let snapshot = OutputLatencySnapshot {
            profile,
            system_ms: (pipewire_ns / 1_000_000) as u32,
            headroom_ms,
            sweet_spot_ms: (PSYCHOACOUSTIC_SWEET_SPOT_NS / 1_000_000) as u32,
            total_ms: (total_ns / 1_000_000) as u32,
        };
        (total_ns, snapshot)
    };

    if let Some(stream_node) = own_stream_node
        && let Some(lat) = extract_input_latency_ns(stream_node)
    {
        return Some(finish(lat));
    }

    if let Some(sink_node) = target_sink_node
        && let Some(sink_lat) = extract_input_latency_ns(sink_node)
    {
        let one_quantum_ns = (clock_quantum / clock_rate * 1e9).round() as u64;
        return Some(finish(sink_lat.saturating_add(one_quantum_ns)));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_driver_marks_only_shared_mixers() {
        let driver = LinuxAudioOutputDriver;
        assert!(driver.is_shared_mixer_sink("pipewiresink"));
        assert!(driver.is_shared_mixer_sink("pulsesink"));
        assert!(!driver.is_shared_mixer_sink("autoaudiosink"));
        assert!(!driver.is_shared_mixer_sink("alsasink"));
        assert!(!driver.reopen_on_output_error());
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

        let (own_ns, own_snap) =
            parse_pipewire_dump_latency(dump, 4242).expect("own stream latency");
        assert_eq!(own_snap.profile, OutputTransportProfile::BluetoothSbc);
        assert_eq!(own_ns, 220_000_000);
        assert_eq!(own_snap.total_ms, 220);
        assert_eq!(own_snap.headroom_ms, 0);

        let (fallback_ns, _) =
            parse_pipewire_dump_latency(dump, 9999).expect("default sink fallback");
        assert_eq!(fallback_ns, 220_000_000);

        let aac_dump = dump.replace("\"sbc\"", "\"aac\"");
        let (aac_ns, aac_snap) = parse_pipewire_dump_latency(&aac_dump, 4242).expect("aac");
        assert_eq!(aac_snap.profile, OutputTransportProfile::BluetoothAac);
        assert_eq!(aac_ns, 340_000_000);

        let wired_dump = dump
            .replace("bluez_output.test", "alsa_output.speaker")
            .replace("\"bluez5\"", "\"alsa\"");
        let (wired_ns, wired_snap) =
            parse_pipewire_dump_latency(&wired_dump, 4242).expect("wired stream latency");
        assert_eq!(wired_snap.profile, OutputTransportProfile::Wired);
        assert_eq!(wired_snap.headroom_ms, 0);
        assert_eq!(wired_ns, 0);
        assert_eq!(wired_snap.system_ms, 0);
        assert_eq!(wired_snap.sweet_spot_ms, 0);
        assert_eq!(wired_snap.total_ms, 0);
        assert_eq!(
            parse_pipewire_dump_latency(&wired_dump, 9999),
            Some((0, wired_snap))
        );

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
        assert_eq!(linked_ns, 300_000_000);
    }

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
        assert_eq!(
            resolve_pipewire_socket_path(Some("C:remote"), Some("/run/pw/"), None)
                .as_deref()
                .and_then(std::path::Path::to_str),
            Some("/run/pw/C:remote")
        );
        assert_eq!(
            resolve_pipewire_socket_path(Some(""), Some(""), Some("/")),
            Some(PathBuf::from("/pipewire-0"))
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
