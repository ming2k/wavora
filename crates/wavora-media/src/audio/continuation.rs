//! A single speculative decoder, owned by a particular queue reservation.
//! Preparing never opens an output device or advances the application queue.
use super::{AudioEvent, DecodeState, FileDecoder, Playback, StreamFormat};
use crossbeam_channel::{Sender, unbounded};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};

#[derive(Default)]
pub(super) struct Slot {
    epoch: u64,
    ready: Option<FileDecoder>,
}

pub(super) struct Request {
    slot: Weak<Mutex<Slot>>,
    epoch: u64,
    path: PathBuf,
    format: StreamFormat,
}

pub(super) fn loader() -> Sender<Request> {
    let (tx, rx) = unbounded::<Request>();
    let _ = std::thread::Builder::new()
        .name("wavora-preroll".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let request = rx.try_iter().last().unwrap_or(first);
                let Some(slot) = request.slot.upgrade() else {
                    continue;
                };
                let Ok(decoder) = FileDecoder::open(&request.path) else {
                    continue;
                };
                if compatible(decoder.format, request.format)
                    && let Ok(mut guard) = slot.lock()
                    && guard.epoch == request.epoch
                {
                    guard.ready = Some(decoder);
                }
            }
        });
    tx
}

fn compatible(a: StreamFormat, b: StreamFormat) -> bool {
    a.sample_rate == b.sample_rate && a.channels == b.channels && a.mask == b.mask
}

pub(super) struct Boundary {
    epoch: u64,
    stream_ns: u64,
    previous: FileDecoder,
    format: StreamFormat,
}

impl Playback {
    pub(super) fn reserve(&self, loader: &Sender<Request>, epoch: u64, uri: Option<&str>) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = Slot { epoch, ready: None };
        }
        if let Some(path) = uri.and_then(crate::file_uri_to_path) {
            let _ = loader.send(Request {
                slot: Arc::downgrade(&self.slot),
                epoch,
                path,
                format: self.format,
            });
        }
    }

    /// The callback can decode ahead. Publish a transition only once the
    /// audible clock crosses the first sample of the next track.
    pub(super) fn cross_boundary(
        &mut self,
        audible_ns: u64,
        epoch: &mut u64,
    ) -> Option<AudioEvent> {
        let mut map = self.timeline.lock().ok()?;
        if map.boundary.as_ref()?.stream_ns > audible_ns {
            return None;
        }
        let boundary = map.boundary.take()?;
        map.audible_generation = map.audible_generation.wrapping_add(1);
        drop(map);
        let from = std::mem::replace(epoch, boundary.epoch);
        self.format = boundary.format;
        self.duration_ms = boundary.format.duration_ms;
        self.held_position_ms = 0;

        Some(AudioEvent::Continued {
            from,
            epoch: *epoch,
        })
    }
}

impl DecodeState {
    pub(super) fn start_next(&mut self) -> bool {
        if !self.stretcher.is_passthrough() {
            return false;
        }
        let Ok(mut slot) = self.slot.try_lock() else {
            return false;
        };
        let Some(next) = slot.ready.take() else {
            return false;
        };
        let Ok(mut map) = self.timeline.lock() else {
            return false;
        };
        if map.boundary.is_some() {
            return false;
        }
        let format = next.format;
        let previous = std::mem::replace(&mut self.decoder, next);
        let stream_ns =
            self.stream_frame.saturating_mul(1_000_000_000) / u64::from(self.sample_rate);
        map.boundary = Some(Boundary {
            previous,
            format,
            stream_ns,
            epoch: slot.epoch,
        });
        self.source_frame = 0;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// A seek while the next song is buffered still targets the audible song.
    pub(super) fn cancel_boundary(&mut self) {
        if let Ok(mut map) = self.timeline.lock()
            && let Some(boundary) = map.boundary.take()
        {
            self.decoder = boundary.previous;
        }
    }
}
