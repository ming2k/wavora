//! Probe the same Windows plugin set used for playback without opening a device.
use crate::audio::WINDOWS_AUDIO_SINKS;
use gstreamer::{self as gst, prelude::*};

/// Verify that the runtime can load the packaged audio plugins and push PCM.
///
/// # Errors
/// Returns a diagnostic on missing factories, negotiation failures or timeout.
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
