//! Scan observations and playback share discovery, binding and cache policy.
//! The scanner never waits for tag reads or cache writes.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use wavora_library::{CatalogReader, LyricsCache, LyricsSource};
use wavora_media::{LoadedLyrics, lyrics_source_key};

fn resolve(
    cache: Option<&LyricsCache>,
    id: TrackId,
    uri: &str,
    duration_ms: u64,
    signature: Option<[u8; 32]>,
    warm_only: bool,
) -> Result<Option<LoadedLyrics>, String> {
    let observation = cache.zip(signature.as_ref()).and_then(|(cache, sig)| {
        lyrics_source_key(uri, duration_ms, sig).map(|key| (cache, sig, key))
    });
    let binding = signature.as_ref().map(|s| helpers::hex_bytes(s));
    let validate = |doc: &LyricsDocument| {
        doc.validate_media_binding(duration_ms, binding.as_deref())
            .map_err(|e| e.to_string())
    };
    if let Some((cache, _, key)) = observation {
        if warm_only {
            if cache.contains(id, &key) {
                return Ok(None);
            }
        } else if let Some(hit) = cache.lookup(id, &key)
            && hit
                .as_ref()
                .and_then(|l| l.content.timeline())
                .is_none_or(|doc| validate(doc).is_ok())
        {
            return Ok(hit);
        }
    } else if warm_only {
        return Err("No stable observation".into());
    }
    let loaded = load_lyrics(uri, validate)?;
    if let Some((cache, sig, key)) = observation {
        // Persistence is optional. A busy or full disk cannot suppress lyrics.
        let stored = cache.store(id, &key, uri, duration_ms, sig, loaded.as_ref());
        if warm_only && !stored.map_err(|e| e.to_string())? {
            return Err("Observation not cached".into());
        }
    }
    Ok(loaded)
}

pub(super) fn playback(
    cache: Option<&LyricsCache>,
    catalog: &Catalog,
    id: TrackId,
    uri: &str,
    duration_ms: u64,
) -> Result<Option<LoadedLyrics>, String> {
    let signature = catalog.audio_signature(id).ok().flatten();
    resolve(cache, id, uri, duration_ms, signature, false)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LyricsRebuild {
    #[default]
    Idle,
    Queued,
    Running {
        checked: usize,
    },
    Finished {
        checked: usize,
        skipped: usize,
    },
    Failed,
}

impl LyricsRebuild {
    #[must_use]
    pub const fn busy(self) -> bool {
        matches!(self, Self::Queued | Self::Running { .. })
    }
}

// Coalesce overlapping scans. Never hold a UI-facing lock across disk I/O.
#[derive(Default)]
struct Pending {
    uris: Mutex<HashSet<String>>,
    stop: AtomicBool,
    rebuild: Mutex<LyricsRebuild>,
    dirty: AtomicBool,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Pending {
    fn publish(&self, status: LyricsRebuild) {
        *self
            .rebuild
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
        self.dirty.store(true, Ordering::Release);
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn status(&self) -> LyricsRebuild {
        *self
            .rebuild
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sweep(&self, reader: &CatalogReader, cache: &LyricsCache) -> Result<(), CatalogError> {
        let mut after = None;
        let mut checked = 0;
        let mut skipped = 0;
        let mut last_update = Instant::now();
        self.publish(LyricsRebuild::Running { checked });
        loop {
            let page = reader.lyrics_sources_after(after)?;
            if page.is_empty() {
                break;
            }
            for source in page {
                if self.stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                after = Some(source.id);
                skipped += usize::from(!warm(cache, &source));
                checked += 1;
                if last_update.elapsed() >= Duration::from_millis(200) {
                    self.publish(LyricsRebuild::Running { checked });
                    last_update = Instant::now();
                }
            }
        }
        cache.finish_rebuild()?;
        self.publish(LyricsRebuild::Finished { checked, skipped });
        Ok(())
    }

    fn run(&self, reader: &CatalogReader, cache: &mut LyricsCache) {
        // An interrupted explicit rebuild resumes even in manual scan mode.
        // Reuse already committed rows instead of clearing them a second time.
        let mut resume = cache.rebuild_pending().unwrap_or_else(|error| {
            eprintln!("Could not check for an interrupted lyrics rebuild: {error}");
            self.publish(LyricsRebuild::Failed);
            false
        });
        if !resume {
            let _ = cache.prune(reader, || {
                self.stop.load(Ordering::Acquire) || self.status().busy()
            });
        }
        let mut batch = HashSet::<String>::new().into_iter();
        while !self.stop.load(Ordering::Acquire) {
            if resume || self.status() == LyricsRebuild::Queued {
                let reset = if resume && self.status() != LyricsRebuild::Queued {
                    Ok(())
                } else {
                    cache.begin_rebuild()
                };
                resume = false;
                if let Err(e) = reset.and_then(|()| self.sweep(reader, cache)) {
                    eprintln!("Lyrics rebuild failed: {e}");
                    self.publish(LyricsRebuild::Failed);
                }
                continue;
            }
            if let Some(uri) = batch.next() {
                if let Ok(Some(source)) = reader.lyrics_source(&uri) {
                    warm(cache, &source);
                }
                continue;
            }
            batch = std::mem::take(
                &mut *self
                    .uris
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            )
            .into_iter();
            if batch.len() == 0 {
                std::thread::park();
            }
        }
    }
}

fn warm(cache: &LyricsCache, source: &LyricsSource) -> bool {
    resolve(
        Some(cache),
        source.id,
        &source.uri,
        source.duration_ms,
        Some(source.signature),
        true,
    )
    .is_ok()
}

pub(super) struct LyricsIndex {
    pending: Arc<Pending>,
    worker: Option<std::thread::JoinHandle<()>>,
    displayed: LyricsRebuild,
    pub(super) changed: bool,
}

impl LyricsIndex {
    pub(super) fn spawn(reader: CatalogReader, dir: PathBuf) -> io::Result<Self> {
        let pending = Arc::new(Pending::default());
        let work = Arc::clone(&pending);
        let worker = std::thread::Builder::new()
            .name("wavora-lyrics-index".into())
            .spawn(move || {
                wavora_media::demote_scan_thread();
                match LyricsCache::open(&dir) {
                    Ok(mut cache) => work.run(&reader, &mut cache),
                    Err(e) => {
                        eprintln!("Lyrics index disabled: {e}");
                        work.publish(LyricsRebuild::Failed);
                    }
                }
            })?;
        Ok(Self {
            pending,
            worker: Some(worker),
            displayed: LyricsRebuild::Idle,
            changed: false,
        })
    }

    pub(super) fn wake_with(&self, callback: impl Fn() + Send + Sync + 'static) {
        *self
            .pending
            .wake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    pub(super) fn enqueue(&self, uris: impl IntoIterator<Item = String>) {
        if let Some(worker) = &self.worker
            && !worker.is_finished()
        {
            self.pending
                .uris
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(uris);
            worker.thread().unpark();
        }
    }
}

impl Drop for LyricsIndex {
    fn drop(&mut self) {
        self.pending.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl App {
    #[must_use]
    pub const fn lyrics_rebuild_status(&self) -> LyricsRebuild {
        self.lyrics_index.displayed
    }

    pub fn rebuild_lyrics_index(&mut self) {
        let index = &mut self.lyrics_index;
        if index.displayed.busy() {
            return;
        }
        let Some(worker) = index.worker.as_ref().filter(|worker| !worker.is_finished()) else {
            self.set_toast(
                text(self.language, Key::LyricsRebuildFailed).to_owned(),
                true,
            );
            return;
        };
        {
            let mut status = index
                .pending
                .rebuild
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if status.busy() {
                return;
            }
            *status = LyricsRebuild::Queued;
            index.displayed = *status;
        }
        worker.thread().unpark();
        self.request_animation_frame();
    }

    pub(super) fn poll_lyrics_rebuild(&mut self) {
        let index = &mut self.lyrics_index;
        index.changed = false;
        if !index.pending.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let status = index.pending.status();
        if index.displayed == status {
            return;
        }
        index.displayed = status;
        index.changed =
            self.view == View::Settings && self.settings_category == SettingsCategory::Library;
        if matches!(status, LyricsRebuild::Finished { .. }) {
            self.refresh_current_lyrics();
        }
    }
}
