//! Windows `GStreamer` audio output driver (`WASAPI2` / `WASAPI` / `DirectSound`)
//! and bundled playback-plugin runtime probe (ADR-0024, ADR-0025).

use gstreamer as gst;
use gstreamer::prelude::*;
use wavora_media::AudioOutputDriver;

/// Explicit Windows endpoint factories. An automatic sink can silently fall
/// back to a fake device when no audio endpoint is available.
pub const WINDOWS_AUDIO_SINKS: &[&str] = &["wasapi2sink", "wasapisink", "directsoundsink"];

/// Windows audio output strategy preferring shared-mode WASAPI with automatic
/// endpoint reopen recovery on `ResourceError`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsAudioOutputDriver;

impl AudioOutputDriver for WindowsAudioOutputDriver {
    fn sink_candidates(&self) -> Vec<&'static str> {
        WINDOWS_AUDIO_SINKS.to_vec()
    }

    fn configure_playback_sink(&self, sink: &gst::Element) {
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
    }

    fn configure_feedback_sink(&self, sink: &gst::Element) {
        self.configure_playback_sink(sink);
    }

    fn is_shared_mixer_sink(&self, factory_name: &str) -> bool {
        matches!(factory_name, "wasapi2sink" | "wasapisink")
    }

    fn reopen_on_output_error(&self) -> bool {
        true
    }
}

/// Probe the same Windows plugin set used for playback without opening a device.
///
/// # Errors
/// Returns a diagnostic on missing factories, negotiation failures, or timeout.
#[cfg(windows)]
pub fn check_windows_runtime() -> Result<(), String> {
    gst::init().map_err(|err| err.to_string())?;
    for &factory in WINDOWS_AUDIO_SINKS.iter().chain(["appsrc"].iter()) {
        gst::ElementFactory::make(factory)
            .build()
            .map_err(|e| format!("{factory}: {e}"))?;
    }
    let pipeline = gst::parse::launch(
        "audiotestsrc wave=silence num-buffers=8 ! audioconvert ! audioresample ! volume ! fakesink",
    )
    .map_err(|err| err.to_string())?;
    let bus = pipeline.bus().ok_or("no playback bus")?;
    let result = match pipeline.set_state(gst::State::Playing) {
        Err(e) => Err(e.to_string()),
        Ok(_) => match bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[gst::MessageType::Error, gst::MessageType::Eos],
        ) {
            Some(message) => match message.view() {
                gst::MessageView::Eos(_) => Ok(()),
                gst::MessageView::Error(error) => Err(error.error().to_string()),
                _ => Err("unexpected bus message".into()),
            },
            None => Err("timeout waiting for test audio".into()),
        },
    };
    pipeline
        .set_state(gst::State::Null)
        .map_err(|e| e.to_string())?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_output_prefers_shared_wasapi_and_never_fakes_playback() {
        let driver = WindowsAudioOutputDriver;
        assert_eq!(
            driver.sink_candidates(),
            ["wasapi2sink", "wasapisink", "directsoundsink"]
        );
        assert!(driver.is_shared_mixer_sink("wasapi2sink"));
        assert!(driver.is_shared_mixer_sink("wasapisink"));
        assert!(!driver.is_shared_mixer_sink("autoaudiosink"));
        assert!(!driver.is_shared_mixer_sink("alsasink"));
        assert!(driver.reopen_on_output_error());
    }
}
