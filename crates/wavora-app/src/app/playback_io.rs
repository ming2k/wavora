//! Playlist selection stays on the UI thread. An ordered worker owns its
//! SQLite connection, loads lyrics without waiting on SQLite write
//! locks, and commits every accepted play in order.
use super::lyrics::CurrentLyrics;
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

type Wake = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;
struct Request {
    serial: u64,
    id: TrackId,
    uri: String,
    duration_ms: u64,
    record: bool,
    report_missing: bool,
}

type History = Result<(Vec<Track>, Vec<MostPlayedTrack>), CatalogError>;
type LyricsResult = Result<Option<CurrentLyrics>, String>;

struct Response {
    serial: u64,
    id: TrackId,
    lyrics: Option<LyricsResult>,
    history: Option<History>,
}

pub(super) struct PlaybackIo {
    requests: Option<mpsc::Sender<Request>>,
    results: mpsc::Receiver<Response>,
    worker: Option<std::thread::JoinHandle<()>>,
    wake: Wake,
    serial: Arc<AtomicU64>,
    hint_for: Option<TrackId>,
}

fn load(catalog: &Catalog, request: &Request) -> LyricsResult {
    let signature = std::cell::OnceCell::new();
    load_lyrics(&request.uri, |doc| {
        let binding = if doc.pcm_signature_binding().is_some() {
            signature
                .get_or_init(|| {
                    catalog
                        .audio_signature(request.id)
                        .map(|bytes| bytes.map(|s| helpers::hex_bytes(&s)))
                        .map_err(|e| e.to_string())
                })
                .as_ref()
                .map_err(Clone::clone)?
                .as_deref()
        } else {
            None
        };
        doc.validate_media_binding(request.duration_ms, binding)
            .map_err(|e| e.to_string())
    })
    .map(|result| {
        result.map(|loaded| {
            for diagnostic in loaded.diagnostics {
                eprintln!("Skipping lyrics candidate: {diagnostic}");
            }
            CurrentLyrics::new(Some(request.id), loaded.content, Some(loaded.origin))
        })
    })
}

impl PlaybackIo {
    pub(super) fn new(mut catalog: Catalog) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Request>();
        let (results_tx, results) = mpsc::channel();
        let wake: Wake = Arc::default();
        let notify = Arc::clone(&wake);
        let serial = Arc::new(AtomicU64::new(0));
        let worker_serial = Arc::clone(&serial);
        let worker = std::thread::Builder::new()
            .name("wavora-history".into())
            .spawn(move || {
                let wake_ui = || {
                    let callback = notify
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                };
                for request in rx {
                    // Load lyrics first (purely read-only under WAL) so
                    // lyric display never stalls behind a SQLite write lock.
                    // Skip lyrics I/O when a newer track selection has already
                    // invalidated this request's serial.
                    let lyrics = (worker_serial.load(Ordering::Acquire) == request.serial)
                        .then(|| load(&catalog, &request));
                    if let Some(lyrics) = lyrics
                        && (request.report_missing || !matches!(lyrics, Ok(None)))
                    {
                        if results_tx
                            .send(Response {
                                serial: request.serial,
                                id: request.id,
                                history: None,
                                lyrics: Some(lyrics),
                            })
                            .is_err()
                        {
                            break;
                        }
                        wake_ui();
                    }
                    if !request.record {
                        continue;
                    }
                    let history = (|| {
                        catalog.record_played(request.id)?;
                        Ok((
                            catalog.recent_tracks(RECENT_TRACK_LIMIT)?,
                            catalog.most_played_tracks(MOST_PLAYED_LIMIT, MOST_PLAYED_MIN_PLAYS)?,
                        ))
                    })();
                    if results_tx
                        .send(Response {
                            serial: request.serial,
                            id: request.id,
                            history: Some(history),
                            lyrics: None,
                        })
                        .is_err()
                    {
                        break;
                    }
                    wake_ui();
                }
            })?;
        Ok(Self {
            requests: Some(tx),
            results,
            worker: Some(worker),
            wake,
            serial,
            hint_for: None,
        })
    }

    pub(super) fn wake_with(&self, callback: impl Fn() + Send + Sync + 'static) {
        *self
            .wake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    pub(super) fn invalidate_lyrics(&mut self) {
        self.serial.fetch_add(1, Ordering::AcqRel);
    }
}

impl Drop for PlaybackIo {
    fn drop(&mut self) {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl App {
    pub(super) fn check_lyrics_on_open(&mut self) {
        if self.lyrics.is_none()
            && let Some(track) = self.current_track()
        {
            // A playback-start request can supersede this read while buffering.
            // Keep the hint tied to the track until its current read completes.
            self.playback_io.hint_for = Some(track.id);
            self.refresh_current_lyrics();
        }
    }

    pub(super) fn request_playback_io(&mut self, record: bool) {
        // Keep a same-track refresh atomic. A selection change must never
        // expose the previous song while the worker is reading the next one.
        self.playback_io.invalidate_lyrics();
        if record
            || self
                .lyrics
                .as_ref()
                .is_some_and(|l| l.track != self.current_track().map(|t| t.id))
        {
            self.replace_lyrics(None);
        }
        let Some(track) = self.current_track() else {
            return;
        };
        let report_missing = self.playback_io.hint_for == Some(track.id);
        let request = Request {
            serial: self.playback_io.serial.load(Ordering::Acquire),
            id: track.id,
            uri: track.uri.clone(),
            duration_ms: track.duration_ms,
            record,
            report_missing: !record || report_missing,
        };
        if !report_missing {
            self.playback_io.hint_for = None;
        }
        if self
            .playback_io
            .requests
            .as_ref()
            .expect("worker live")
            .send(request)
            .is_err()
        {
            self.replace_lyrics(None);
            self.set_toast(
                text(self.language, Key::UpdatePlaybackHistoryFailed).to_owned(),
                true,
            );
        }
    }

    pub(super) fn poll_playback_io(&mut self) {
        while let Ok(response) = self.playback_io.results.try_recv() {
            match response.history {
                Some(Ok((recent, mut most))) => {
                    // Apply order/counts from SQLite but resolve metadata against
                    // the live index in case a scan or favorite edit intervened.
                    self.recent = recent
                        .into_iter()
                        .filter_map(|t| {
                            self.track_index.get(&t.id).map(|&i| self.tracks[i].clone())
                        })
                        .collect();
                    most.retain_mut(|entry| {
                        let Some(&i) = self.track_index.get(&entry.track.id) else {
                            return false;
                        };
                        entry.track = self.tracks[i].clone();
                        true
                    });
                    self.most_played = most;
                    self.transport_changed = true;
                }
                Some(Err(e)) => self.set_toast(
                    format!(
                        "{}: {e}",
                        text(self.language, Key::UpdatePlaybackHistoryFailed)
                    ),
                    true,
                ),
                None => {}
            }
            let Some(lyrics) = response.lyrics else {
                continue;
            };
            if response.serial != self.playback_io.serial.load(Ordering::Acquire)
                || self.current_track().map(|t| t.id) != Some(response.id)
            {
                continue;
            }
            let requested = self.playback_io.hint_for.take() == Some(response.id);
            match lyrics {
                Ok(content) => {
                    if content.is_none() && requested && self.lyrics_sheet_open {
                        self.set_toast(text(self.language, Key::LyricsMissing).to_owned(), false);
                    }
                    self.replace_lyrics(content);
                }
                Err(e) => {
                    self.replace_lyrics(None);
                    self.set_toast(
                        format!("{}: {e}", text(self.language, Key::LyricsLoadFailed)),
                        true,
                    );
                }
            }
        }
    }
}
