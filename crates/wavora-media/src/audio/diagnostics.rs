//! Observations at the output pad, before the system mixer. These are not
//! hardware XRUNs, nor evidence of an exclusive or bit-perfect DAC path.
use super::{Playback, StreamFormat};
use gst::prelude::*;
use gstreamer as gst;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackDiagnostics {
    pub source: StreamFormat,
    pub sink: String,
    pub rate: u32,
    pub channels: u32,
    pub pcm: String,
    pub dropped: Option<u64>,
    pub gaps: u64,
    pub analysis_drops: u64,
}

#[derive(Default)]
pub(super) struct Counters {
    gaps: AtomicU64,
    pub(super) analysis_drops: AtomicU64,
}

impl Counters {
    pub(super) fn observe(self: &Arc<Self>, sink: &gst::Element) {
        let Some(pad) = sink.static_pad("sink") else {
            return;
        };
        let expected = AtomicU64::new(0);
        let counts = Arc::clone(self);
        pad.add_probe(
            gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_DOWNSTREAM,
            move |_, info| {
                if let Some(buffer) = info.buffer()
                    && let (Some(start), Some(duration)) = (buffer.pts(), buffer.duration())
                {
                    let previous = expected.swap(
                        start.nseconds().saturating_add(duration.nseconds()),
                        Ordering::Relaxed,
                    );
                    // Ignore rounding at adjacent PTS boundaries and explicit seeks.
                    if previous != 0 && start.nseconds() > previous.saturating_add(1_000_000) {
                        counts.gaps.fetch_add(1, Ordering::Relaxed);
                    }
                } else if let Some(event) = info.event() {
                    match event.type_() {
                        gst::EventType::Segment => expected.store(0, Ordering::Relaxed),
                        gst::EventType::Gap => {
                            counts.gaps.fetch_add(1, Ordering::Relaxed);
                            expected.store(0, Ordering::Relaxed);
                        }
                        _ => {}
                    }
                }
                gst::PadProbeReturn::Ok
            },
        );
    }
}

impl Playback {
    pub(super) fn diagnostics(&self) -> Option<PlaybackDiagnostics> {
        let caps = self.sink.static_pad("sink")?.current_caps()?;
        let layout = caps.structure(0)?;
        let dropped = self.sink.find_property("stats").and_then(|_| {
            self.sink
                .property::<gst::Structure>("stats")
                .get::<u64>("dropped")
                .ok()
        });
        Some(PlaybackDiagnostics {
            source: self.format,
            sink: self.sink.factory()?.name().to_string(),
            rate: u32::try_from(layout.get::<i32>("rate").ok()?).ok()?,
            channels: u32::try_from(layout.get::<i32>("channels").ok()?).ok()?,
            pcm: layout.get::<String>("format").ok()?,
            dropped,
            gaps: self.counters.gaps.load(Ordering::Relaxed),
            analysis_drops: self.counters.analysis_drops.load(Ordering::Relaxed),
        })
    }
}
