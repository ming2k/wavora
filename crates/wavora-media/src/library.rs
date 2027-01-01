use crate::artwork::{ArtworkData, ArtworkDiskCache, artwork_from_revision, sidecar_artwork};
use crate::decoder::FileDecoder;
use crate::path_to_file_uri;
use crossbeam_channel::{Receiver, Sender};
use rusty_chromaprint::{Configuration, Fingerprinter, match_fingerprints};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::thread;
use symphonia::core::meta::{MetadataRevision, StandardTagKey, Tag, Value};
use symphonia::core::probe::{Hint, ProbeResult};
use walkdir::WalkDir;
use wavora_domain::{Track, TrackId};

/// File extensions Wavora accepts as audio input, lowercase, sorted.
///
/// Single source of truth for three downstream surfaces that must never
/// disagree: the scanner filter, the packaging MIME registration, and the
/// user-facing format documentation. Add or remove an entry here first;
/// `tests/packaging_sync.rs` and `scripts/check-packaging-sync.sh` fail
/// the build when any other surface drifts from this list.
pub const SUPPORTED_AUDIO_EXTENSIONS: &[&str] =
    &["aac", "flac", "m4a", "mp3", "oga", "ogg", "opus", "wav"];

/// Shared-desktop MIME types matching [`SUPPORTED_AUDIO_EXTENSIONS`], used
/// for packaging registration. Derived by hand-mapping each extension; the
/// mapping itself is asserted against the extension list by
/// `tests/packaging_sync.rs` so a new extension cannot ship without a MIME
/// type (and vice versa).
pub const SUPPORTED_AUDIO_MIME_TYPES: &[&str] = &[
    "audio/aac",
    "audio/flac",
    "audio/mp4",
    "audio/mpeg",
    "audio/ogg",
    "audio/opus",
    "audio/wav",
    "audio/x-m4a",
];

/// MIME types one file extension may be associated with: the IANA
/// registered type first, then legacy aliases desktop environments still
/// emit for the same files (for example `audio/x-m4a` for `.m4a`).
#[must_use]
pub fn mime_types_for_extension(extension: &str) -> &'static [&'static str] {
    match extension.to_ascii_lowercase().as_str() {
        "aac" => &["audio/aac"],
        "flac" => &["audio/flac"],
        "m4a" => &["audio/mp4", "audio/x-m4a"],
        "mp3" => &["audio/mpeg"],
        "opus" => &["audio/opus", "audio/ogg"],
        "oga" | "ogg" => &["audio/ogg"],
        "wav" => &["audio/wav"],
        _ => &[],
    }
}

/// The canonical (IANA-registered) MIME type for an extension, if any.
#[must_use]
pub fn mime_type_for_extension(extension: &str) -> Option<&'static str> {
    mime_types_for_extension(extension).first().copied()
}
/// How much decoded PCM feeds the signature and fingerprint. The fuzzy
/// matcher needs at least `MIN_FUZZY_MATCH_SECONDS` of comparable audio at
/// 0.8 coverage to reconnect a moved file, so 30s leaves real headroom
/// while cutting decode and FFT work per cold-scanned file by 3× versus
/// the previous 90s window (cold scans are the one workload that saturates
/// every core at startup — see the scan-priority notes below).
const SIGNATURE_SECONDS: u64 = 30;
const ACOUSTIC_FINGERPRINT_ALGORITHM: u32 = 1;
const FINGERPRINT_FRAMES_PER_CHUNK: usize = 4_096;
const MIN_FUZZY_MATCH_SECONDS: f32 = 20.0;
const MIN_FUZZY_MATCH_COVERAGE: f32 = 0.8;
const MAX_FUZZY_MATCH_SCORE: f64 = 6.0;

/// A versioned Chromaprint fingerprint used only for conservative fallback
/// reconciliation after exact identity evidence fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcousticFingerprint {
    algorithm: u32,
    items: Vec<u32>,
}

impl AcousticFingerprint {
    #[must_use]
    pub fn from_parts(algorithm: u32, items: Vec<u32>) -> Self {
        Self { algorithm, items }
    }

    fn current(items: Vec<u32>) -> Self {
        Self::from_parts(ACOUSTIC_FINGERPRINT_ALGORITHM, items)
    }

    #[must_use]
    pub const fn algorithm(&self) -> u32 {
        self.algorithm
    }

    #[must_use]
    pub fn items(&self) -> &[u32] {
        &self.items
    }
}

/// Returns whether two version-compatible fingerprints contain one strong,
/// nearly full-length alignment.
#[must_use]
pub fn acoustic_fingerprints_match(
    left: &AcousticFingerprint,
    right: &AcousticFingerprint,
) -> bool {
    if left.algorithm != right.algorithm || left.algorithm != ACOUSTIC_FINGERPRINT_ALGORITHM {
        return false;
    }
    let configuration = Configuration::preset_test2();
    let comparable_items =
        u16::try_from(left.items.len().min(right.items.len())).unwrap_or(u16::MAX);
    let comparable_seconds = configuration.item_duration_in_seconds() * f32::from(comparable_items);
    if comparable_seconds < MIN_FUZZY_MATCH_SECONDS {
        return false;
    }
    let required_seconds = comparable_seconds * MIN_FUZZY_MATCH_COVERAGE;
    match_fingerprints(&left.items, &right.items, &configuration).is_ok_and(|segments| {
        segments.iter().any(|segment| {
            segment.score <= MAX_FUZZY_MATCH_SCORE
                && segment.duration(&configuration) >= required_seconds
        })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    pub device: Option<u64>,
    pub inode: Option<u64>,
    pub size_bytes: u64,
    pub modified_ns: i64,
}

#[derive(Debug, Clone)]
pub struct ScannedTrack {
    pub track: Track,
    pub path: PathBuf,
    pub file: FileIdentity,
    /// A tag-independent digest of the first decoded PCM window.
    ///
    /// It is intentionally an identity-reconciliation hint rather than the
    /// persisted track ID. Exact matches survive metadata edits and moves;
    /// fuzzy matching is a separate fallback and never becomes the ID.
    pub audio_signature: [u8; 32],
    /// A similarity-tolerant fingerprint used only after exact matching fails
    /// and only against missing catalog records.
    pub acoustic_fingerprint: AcousticFingerprint,
}

/// Bump when tag extraction or embedded artwork projection changes.
pub const METADATA_INDEX_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct CachedAudioEvidence {
    pub metadata_version: u32,
    pub path: PathBuf,
    pub file: FileIdentity,
    pub audio_signature: [u8; 32],
    /// `None` marks a row created before acoustic fingerprints were added; the
    /// next scan recomputes and backfills both forms of audio evidence.
    pub acoustic_fingerprint: Option<AcousticFingerprint>,
}

impl CachedAudioEvidence {
    /// Whether this entry's derived metadata or acoustic fingerprint is behind
    /// the current indexer versions and needs a background refresh.
    #[must_use]
    pub fn needs_index_refresh(&self) -> bool {
        self.metadata_version != METADATA_INDEX_VERSION
            || self
                .acoustic_fingerprint
                .as_ref()
                .is_none_or(|f| f.algorithm != ACOUSTIC_FINGERPRINT_ALGORITHM)
    }
}

/// Path-keyed audio-evidence cache with an identity index.
///
/// Reconnecting a moved file needs a lookup by `(device, inode)` — the path
/// changed but the file did not. Scanning that fallback linearly over every
/// cached value turns a cold scan into O(N²) identity comparisons under the
/// cache lock (and serializes the parallel scanners on it), so the moved-file
/// fallback keeps its own index here. Hardlinks share an identity, so the
/// index maps an identity to every path holding it; each candidate still
/// re-verifies size/mtime before use, exactly like the old linear scan.
#[derive(Debug, Default)]
struct AudioEvidenceCache {
    by_path: HashMap<PathBuf, CachedAudioEvidence>,
    by_identity: HashMap<(u64, u64), Vec<PathBuf>>,
}

impl AudioEvidenceCache {
    fn replace(&mut self, entries: HashMap<PathBuf, CachedAudioEvidence>) {
        self.by_identity.clear();
        self.by_path = entries;
        for (path, entry) in &self.by_path {
            if let Some(key) = identity_key(&entry.file) {
                self.by_identity.entry(key).or_default().push(path.clone());
            }
        }
    }

    fn insert(&mut self, entry: CachedAudioEvidence) {
        if let Some(previous) = self.by_path.get(&entry.path)
            && let Some(key) = identity_key(&previous.file)
            && let Some(paths) = self.by_identity.get_mut(&key)
        {
            paths.retain(|path| path != &entry.path);
            if paths.is_empty() {
                self.by_identity.remove(&key);
            }
        }
        if let Some(key) = identity_key(&entry.file) {
            self.by_identity
                .entry(key)
                .or_default()
                .push(entry.path.clone());
        }
        self.by_path.insert(entry.path.clone(), entry);
    }

    fn remove_path(&mut self, path: &Path) {
        if let Some(removed) = self.by_path.remove(path)
            && let Some(key) = identity_key(&removed.file)
            && let Some(paths) = self.by_identity.get_mut(&key)
        {
            paths.retain(|candidate| candidate != path);
            if paths.is_empty() {
                self.by_identity.remove(&key);
            }
        }
    }

    fn remove_dir_prefix(&mut self, dir: &Path) {
        let to_remove: Vec<PathBuf> = self
            .by_path
            .keys()
            .filter(|path| path.starts_with(dir))
            .cloned()
            .collect();
        for path in to_remove {
            self.remove_path(&path);
        }
    }

    /// Exact path hit (with matching size/mtime), else the moved-file
    /// fallback through the identity index.
    fn lookup_evidence(&self, path: &Path, identity: FileIdentity) -> EvidenceLookup {
        if let Some(cached) = self.by_path.get(path)
            && matches_identity(cached, identity)
            && let Some(fingerprint) = cached
                .acoustic_fingerprint
                .as_ref()
                .filter(|f| f.algorithm == ACOUSTIC_FINGERPRINT_ALGORITHM)
        {
            if cached.metadata_version != METADATA_INDEX_VERSION {
                return EvidenceLookup::RefreshMetadata {
                    audio_signature: cached.audio_signature,
                    acoustic_fingerprint: fingerprint.clone(),
                };
            }
            return EvidenceLookup::ExactUnchanged(cached.audio_signature, fingerprint.clone());
        }
        let Some(key) = identity_key_of(identity) else {
            return EvidenceLookup::Miss;
        };
        if let Some(candidates) = self.by_identity.get(&key) {
            for candidate in candidates {
                if let Some(cached) = self.by_path.get(candidate)
                    && matches_identity(cached, identity)
                    && let Some(fingerprint) = cached
                        .acoustic_fingerprint
                        .as_ref()
                        .filter(|f| f.algorithm == ACOUSTIC_FINGERPRINT_ALGORITHM)
                {
                    return EvidenceLookup::RefreshMetadata {
                        audio_signature: cached.audio_signature,
                        acoustic_fingerprint: fingerprint.clone(),
                    };
                }
            }
        }
        EvidenceLookup::Miss
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EvidenceLookup {
    ExactUnchanged([u8; 32], AcousticFingerprint),
    RefreshMetadata {
        audio_signature: [u8; 32],
        acoustic_fingerprint: AcousticFingerprint,
    },
    Miss,
}

fn identity_key(file: &FileIdentity) -> Option<(u64, u64)> {
    Some((file.device?, file.inode?))
}

fn identity_key_of(identity: FileIdentity) -> Option<(u64, u64)> {
    identity_key(&identity)
}

fn matches_identity(cached: &CachedAudioEvidence, identity: FileIdentity) -> bool {
    cached.file.size_bytes == identity.size_bytes && cached.file.modified_ns == identity.modified_ns
}

#[derive(Debug)]
pub(crate) enum LibraryCommand {
    Scan(PathBuf),
    Selection {
        paths: Vec<PathBuf>,
        enqueue: bool,
    },
    ReconcileLooseTracks {
        uris: Vec<String>,
        roots: Vec<PathBuf>,
    },
    RefreshTracks(Vec<PathBuf>),
    WatchDelta {
        scan: Vec<PathBuf>,
        removed_files: Vec<PathBuf>,
        removed_dirs: Vec<PathBuf>,
    },
    SetAudioEvidenceCache(HashMap<PathBuf, CachedAudioEvidence>),
    SetArtworkCacheDir(PathBuf),
    ClearArtworkCache,
    FinishIndexRebuild,
    PruneArtworkCache {
        active_hashes: HashSet<[u8; 32]>,
        expected_generation: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum LibraryEvent {
    ScanStarted(crate::ScanScope),
    SelectionStarted,
    /// A one-shot selection, in argument order, after all its observations.
    SelectionFinished {
        uris: Vec<String>,
        enqueue: bool,
    },
    LooseReconcileStarted,
    LooseTracksReconciled {
        missing: HashSet<String>,
        discovered: usize,
        rejected: usize,
    },
    /// A targeted background refresh of stale catalog rows started (triggered
    /// automatically after an index version upgrade or an interrupted rebuild).
    IndexRefreshStarted {
        total: usize,
    },
    /// Targeted background refresh finished without tombstoning unavailable
    /// files or discovering un-imported paths.
    IndexRefreshFinished {
        refreshed: usize,
        skipped: usize,
    },
    /// FIFO barrier signalling that every scan/refresh command queued as part
    /// of an index rebuild or automatic backfill has completed.
    IndexRebuildCompleted,
    Track(Box<ScannedTrack>),
    /// A file whose cached audio evidence still matches; decoding it again
    /// would not change the catalog, so only its scan presence is reported.
    TrackUnchanged {
        uri: String,
    },
    /// A watched file was removed from disk.
    TrackRemoved {
        uri: String,
    },
    /// A watched directory disappeared (deleted or moved out of the watched
    /// root); any catalog track whose URI starts with `uri_prefix` (always
    /// ending in `/`) is no longer present.
    DirectoryRemoved {
        uri_prefix: String,
    },
    ScanFinished {
        scope: crate::ScanScope,
        discovered: usize,
        rejected: usize,
    },
    /// One background filesystem-watcher batch finished scanning.
    ///
    /// Unlike `ScanStarted`/`ScanFinished`, a watcher batch is incremental and
    /// does not open a catalog reconciliation session, tombstone unrelated
    /// rows, register new watch roots, or surface transient decode errors as
    /// error toasts.
    WatchBatchFinished {
        updated: usize,
    },
    Error(String),
}

pub(crate) type LibraryWakeupSlot = Arc<std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

#[derive(Clone)]
pub(crate) struct LibraryEventSink {
    tx: Sender<LibraryEvent>,
    wakeup: LibraryWakeupSlot,
}

impl LibraryEventSink {
    pub(crate) fn send(
        &self,
        event: LibraryEvent,
    ) -> Result<(), crossbeam_channel::SendError<LibraryEvent>> {
        let res = self.tx.send(event);
        if res.is_ok()
            && let Some(cb) = self
                .wakeup
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        {
            cb();
        }
        res
    }
}

pub struct LibraryScanner {
    commands: Sender<LibraryCommand>,
    events: Receiver<LibraryEvent>,
    wakeup: LibraryWakeupSlot,
    shutdown: Arc<AtomicBool>,
    scan_generation: Arc<AtomicU64>,
    worker: Option<thread::JoinHandle<()>>,
    watcher: Option<crate::watcher::LibraryWatcher>,
}

impl LibraryScanner {
    /// Starts the dedicated filesystem and metadata worker.
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn() -> std::io::Result<Self> {
        let (command_tx, command_rx) = crossbeam_channel::unbounded();
        let (event_tx, event_rx) = crossbeam_channel::unbounded();
        let wakeup: LibraryWakeupSlot = Arc::new(std::sync::Mutex::new(None));
        let shutdown = Arc::new(AtomicBool::new(false));
        let scan_generation = Arc::new(AtomicU64::new(0));
        let worker_shutdown = shutdown.clone();
        let worker_generation = scan_generation.clone();
        let worker_sink = LibraryEventSink {
            tx: event_tx,
            wakeup: Arc::clone(&wakeup),
        };
        let worker = thread::Builder::new()
            .name("wavora-library".to_owned())
            .spawn(move || {
                library_worker(
                    &command_rx,
                    &worker_sink,
                    &worker_shutdown,
                    &worker_generation,
                );
            })?;
        let watcher =
            crate::watcher::LibraryWatcher::spawn(command_tx.clone(), scan_generation.clone()).ok();
        Ok(Self {
            commands: command_tx,
            events: event_rx,
            wakeup,
            shutdown,
            scan_generation,
            worker: Some(worker),
            watcher,
        })
    }

    /// Registers a thread-safe callback invoked whenever the library scanner
    /// or filesystem watcher publishes a [`LibraryEvent`].
    pub fn set_wakeup_callback<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self
            .wakeup
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    /// Import a selection without watching its directories or reconciling absences.
    pub fn scan_selection(&self, paths: Vec<PathBuf>, enqueue: bool) {
        self.scan_generation.fetch_add(1, Ordering::AcqRel);
        let _ = self
            .commands
            .send(LibraryCommand::Selection { paths, enqueue });
    }

    pub fn scan(&self, path: impl Into<PathBuf>) {
        self.scan_generation.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(LibraryCommand::Scan(path.into()));
    }

    /// Reconciles loose (out-of-root) catalog tracks in a single batched pass
    /// on the library worker: existing files are re-checked against the audio
    /// evidence cache (re-decoding only if modified) and confirmed-missing
    /// files are reported for removal while offline volumes are left untouched.
    pub fn reconcile_loose_tracks(&self, uris: Vec<String>, roots: Vec<PathBuf>) {
        self.scan_generation.fetch_add(1, Ordering::AcqRel);
        let _ = self
            .commands
            .send(LibraryCommand::ReconcileLooseTracks { uris, roots });
    }

    /// Re-probes a targeted list of existing catalog paths whose derived
    /// metadata or acoustic fingerprint is behind the current index version,
    /// without walking directories or tombstoning offline files.
    pub fn refresh_tracks(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.scan_generation.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(LibraryCommand::RefreshTracks(paths));
    }

    pub fn set_audio_evidence_cache(&self, cache: HashMap<PathBuf, CachedAudioEvidence>) {
        let _ = self
            .commands
            .send(LibraryCommand::SetAudioEvidenceCache(cache));
    }

    pub fn set_artwork_cache_dir(&self, dir: impl Into<PathBuf>) {
        let _ = self
            .commands
            .send(LibraryCommand::SetArtworkCacheDir(dir.into()));
    }

    /// Clears derived artwork thumbnails on disk in FIFO order ahead of
    /// subsequent scan commands.
    pub fn clear_artwork_cache(&self) {
        self.scan_generation.fetch_add(1, Ordering::AcqRel);
        let _ = self.commands.send(LibraryCommand::ClearArtworkCache);
    }

    /// Posts a FIFO completion barrier after the commands of an index rebuild
    /// or automatic stale-row backfill.
    pub fn finish_index_rebuild(&self) {
        let _ = self.commands.send(LibraryCommand::FinishIndexRebuild);
    }

    pub fn prune_artwork_cache(&self, active_hashes: HashSet<[u8; 32]>) {
        let expected_generation = self.scan_generation.load(Ordering::Acquire);
        let _ = self.commands.send(LibraryCommand::PruneArtworkCache {
            active_hashes,
            expected_generation,
        });
    }

    pub fn watch(&self, path: impl Into<PathBuf>) {
        if let Some(watcher) = &self.watcher {
            watcher.watch(path);
        }
    }

    pub fn unwatch(&self, path: impl Into<PathBuf>) {
        if let Some(watcher) = &self.watcher {
            watcher.unwatch(path);
        }
    }

    /// Checks for a pending library event without blocking.
    ///
    /// # Errors
    ///
    /// Returns [`crossbeam_channel::TryRecvError::Empty`] if no events are pending,
    /// or [`crossbeam_channel::TryRecvError::Disconnected`] if the scanner thread exited.
    pub fn try_recv(&self) -> Result<LibraryEvent, crossbeam_channel::TryRecvError> {
        self.events.try_recv()
    }

    pub fn try_iter(&self) -> impl Iterator<Item = LibraryEvent> + '_ {
        self.events.try_iter()
    }
}

impl Drop for LibraryScanner {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.commands.send(LibraryCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Upper bound on cached `(path, FileIdentity)` entries for silently-rejected
/// watched files so pathological temp-file churn cannot grow memory unboundedly.
const MAX_REJECTED_WATCHED: usize = 4096;

fn library_worker(
    commands: &Receiver<LibraryCommand>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
    scan_generation: &AtomicU64,
) {
    let audio_evidence_cache = Mutex::new(AudioEvidenceCache::default());
    let mut rejected_watched: HashMap<PathBuf, FileIdentity> = HashMap::new();
    let mut artwork_cache: Option<ArtworkDiskCache> = None;
    while !shutdown.load(Ordering::Acquire) {
        let Ok(command) = commands.recv() else {
            break;
        };
        match command {
            LibraryCommand::ReconcileLooseTracks { uris, roots } => {
                let _ = events.send(LibraryEvent::LooseReconcileStarted);
                let mut missing = HashSet::new();
                let mut existing = Vec::new();
                for uri in uris {
                    if shutdown.load(Ordering::Acquire) {
                        return;
                    }
                    let Some(path) = crate::file_uri_to_path(&uri) else {
                        continue;
                    };
                    match confirmed_missing(&path, &roots) {
                        Some(true) => {
                            audio_evidence_cache
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .remove_path(&path);
                            rejected_watched.remove(&path);
                            missing.insert(uri);
                        }
                        Some(false) => {
                            rejected_watched.remove(&path);
                            existing.push(path);
                        }
                        None => {}
                    }
                }
                let (discovered, rejected) = scan_paths_parallel(
                    &existing,
                    &audio_evidence_cache,
                    artwork_cache.as_ref(),
                    events,
                    shutdown,
                );
                let _ = events.send(LibraryEvent::LooseTracksReconciled {
                    missing,
                    discovered,
                    rejected,
                });
            }
            LibraryCommand::RefreshTracks(paths) => {
                for path in &paths {
                    rejected_watched.remove(path);
                }
                let _ = events.send(LibraryEvent::IndexRefreshStarted { total: paths.len() });
                let (refreshed, skipped) = scan_paths_parallel(
                    &paths,
                    &audio_evidence_cache,
                    artwork_cache.as_ref(),
                    events,
                    shutdown,
                );
                let _ = events.send(LibraryEvent::IndexRefreshFinished { refreshed, skipped });
            }
            LibraryCommand::Selection { paths, enqueue } => {
                let _ = events.send(LibraryEvent::SelectionStarted);
                let paths = selection_files(paths, shutdown);
                let accepted: Vec<_> = paths.iter().map(|_| AtomicBool::new(false)).collect();
                scan_batch(
                    &paths,
                    &audio_evidence_cache,
                    artwork_cache.as_ref(),
                    events,
                    shutdown,
                    |index| accepted[index].store(true, Ordering::Relaxed),
                );
                let uris = paths
                    .iter()
                    .zip(accepted)
                    .filter(|(_, ok)| ok.load(Ordering::Relaxed))
                    .map(|(path, _)| path_to_file_uri(path))
                    .collect();
                let _ = events.send(LibraryEvent::SelectionFinished { uris, enqueue });
            }
            LibraryCommand::Scan(root) => {
                // Manual / startup scan starts fresh with respect to previously
                // rejected watched files so genuinely broken files are still
                // reported in the user-requested scan summary.
                rejected_watched.clear();
                let scope = crate::ScanScope::single(root.clone());
                let _ = events.send(LibraryEvent::ScanStarted(scope.clone()));
                let (discovered, rejected) = scan_root(
                    &root,
                    &audio_evidence_cache,
                    artwork_cache.as_ref(),
                    events,
                    shutdown,
                );
                let _ = events.send(LibraryEvent::ScanFinished {
                    scope,
                    discovered,
                    rejected,
                });
            }
            LibraryCommand::WatchDelta {
                scan,
                removed_files,
                removed_dirs,
            } => {
                // Scan new/modified paths BEFORE evicting removed paths so an
                // in-tree rename (`old.flac` -> `new.flac`) still hits the
                // moved-file `(device, inode)` cache without a redundant decode.
                let updated = if scan.is_empty() {
                    0
                } else {
                    scan_watched_batch(
                        scan,
                        &audio_evidence_cache,
                        &mut rejected_watched,
                        artwork_cache.as_ref(),
                        events,
                        shutdown,
                    )
                };
                if !removed_files.is_empty() || !removed_dirs.is_empty() {
                    let mut cache = audio_evidence_cache
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    for path in removed_files {
                        cache.remove_path(&path);
                        rejected_watched.remove(&path);
                        let uri = path_to_file_uri(&path);
                        let _ = events.send(LibraryEvent::TrackRemoved { uri });
                    }
                    for dir in removed_dirs {
                        cache.remove_dir_prefix(&dir);
                        rejected_watched.retain(|path, _| !path.starts_with(&dir));
                        let mut uri_prefix = path_to_file_uri(&dir);
                        if !uri_prefix.ends_with('/') {
                            uri_prefix.push('/');
                        }
                        let _ = events.send(LibraryEvent::DirectoryRemoved { uri_prefix });
                    }
                }
                if rejected_watched.len() > MAX_REJECTED_WATCHED {
                    rejected_watched.clear();
                }
                if updated > 0 {
                    let _ = events.send(LibraryEvent::WatchBatchFinished { updated });
                }
            }
            LibraryCommand::SetAudioEvidenceCache(cache) => {
                audio_evidence_cache
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace(cache);
            }
            LibraryCommand::SetArtworkCacheDir(dir) => {
                let cache = ArtworkDiskCache::new(dir);
                let _ = cache.ensure_format_version();
                artwork_cache = Some(cache);
            }
            LibraryCommand::ClearArtworkCache => {
                if let Some(cache) = artwork_cache.as_ref() {
                    let _ = cache.clear();
                }
            }
            LibraryCommand::FinishIndexRebuild => {
                let _ = events.send(LibraryEvent::IndexRebuildCompleted);
            }
            LibraryCommand::PruneArtworkCache {
                active_hashes,
                expected_generation,
            } => {
                // Skip pruning if a newer scan was queued after this prune was
                // requested; otherwise newly cached thumbnails from that scan
                // could be deleted before the UI commits them to the catalog.
                if scan_generation.load(Ordering::Acquire) == expected_generation
                    && let Some(cache) = artwork_cache.as_ref()
                {
                    let _ = cache.prune_unreferenced(&active_hashes);
                }
            }
            LibraryCommand::Shutdown => break,
        }
    }
}

/// Cap on scan workers. Scanning is a pure background job: capping it at
/// half the cores (4 on the common 8-core desktop) leaves the compositor,
/// audio, and the UI thread uncontended even while a large cold scan runs.
const MAX_SCAN_WORKERS: usize = 4;
/// Lower bound when the machine reports fewer logical CPUs than the cap —
/// parallel decoding still helps on 2-core machines, but never drops to 1.
const MAX_SCAN_WORKERS_FLOOR: usize = 2;

/// Drops the calling scan worker to background CPU and I/O priority.
///
/// `nice(10)` on POSIX plus `IOPRIO_CLASS_IDLE` on Linux. Both are
/// best-effort: the helpers return `Result`, and failure (non-POSIX
/// platform, restricted environment) is silently ignored — a scan that
/// runs at normal priority is correct, merely less polite.
#[allow(unsafe_code)]
pub fn demote_scan_thread() {
    #[cfg(unix)]
    {
        // SAFETY: libc::nice only touches the calling thread's scheduling
        // priority (on Linux with NPTL each thread has its own nice value).
        unsafe {
            libc::nice(10);
        }
        // Best-effort I/O idle; the raw ioprio syscall is
        // IOPRIO_PRIO_VALUE(IOPRIO_CLASS_IDLE=3, level 0) = (3 << 13) | 0.
        // SAFETY: syscall() with these arguments only affects the calling
        // thread's I/O scheduling class.
        let _ = unsafe { libc::syscall(libc::SYS_ioprio_set, 3_i64, 0_i64, 0_i64) };
    }
    #[cfg(not(unix))]
    {
        // Windows/macOS have no per-thread nice; the worker cap already
        // bounds contention there.
    }
}

/// Only treat `NotFound` as deletion when the containing library is online.
/// For individual imports the immediate parent is our only known anchor.
fn confirmed_missing(path: &Path, roots: &[PathBuf]) -> Option<bool> {
    match path.symlink_metadata() {
        Ok(_) => Some(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let anchor = roots
                .iter()
                .filter(|root| path.starts_with(root) && path != *root)
                .max_by_key(|root| root.components().count())
                .map(PathBuf::as_path)
                .or_else(|| path.parent())?;
            anchor.read_dir().ok()?;
            Some(true)
        }
        Err(_) => None,
    }
}

fn scan_root(
    root: &Path,
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    artwork_cache: Option<&ArtworkDiskCache>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
) -> (usize, usize) {
    if root.is_file() {
        return match scan_path(
            root.to_owned(),
            audio_evidence_cache,
            artwork_cache,
            events,
            shutdown,
        ) {
            ScanResult::Added => (1, 0),
            ScanResult::Rejected => (0, 1),
            ScanResult::Ignored => (0, 0),
        };
    }
    if !root.is_dir() {
        let _ = events.send(LibraryEvent::Error(format!(
            "music location does not exist: {}",
            root.display()
        )));
        return (0, 0);
    }

    let mut paths = Vec::new();
    for entry in WalkDir::new(root).follow_links(false) {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        // A partial walk cannot establish absence. Abort the catalog session
        // before reporting completion so unreadable subtrees stay available.
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let _ = events.send(LibraryEvent::Error(error.to_string()));
                return (0, 0);
            }
        };
        if !entry.file_type().is_file() || !is_supported_audio(entry.path()) {
            continue;
        }
        paths.push(entry.into_path());
    }
    scan_paths_parallel(
        &paths,
        audio_evidence_cache,
        artwork_cache,
        events,
        shutdown,
    )
}

/// Scans a batch of filesystem-watcher candidates without opening a full scan
/// session. Zero-byte files and previously rejected files whose `(size, mtime)`
/// has not changed are skipped; newly rejected files are recorded in
/// `rejected_watched` and silently absorbed until their on-disk bytes change
/// or a manual scan runs.
fn scan_watched_batch(
    paths: Vec<PathBuf>,
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    rejected_watched: &mut HashMap<PathBuf, FileIdentity>,
    artwork_cache: Option<&ArtworkDiskCache>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
) -> usize {
    let mut seen = HashSet::with_capacity(paths.len());
    let mut candidates: Vec<(PathBuf, FileIdentity)> = Vec::with_capacity(paths.len());
    for path in paths {
        if shutdown.load(Ordering::Acquire) {
            return 0;
        }
        if !is_supported_audio(&path) {
            continue;
        }
        let canonical = path.canonicalize().unwrap_or(path);
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let Ok(metadata) = canonical.metadata() else {
            rejected_watched.remove(&canonical);
            continue;
        };
        if !metadata.is_file() || metadata.len() == 0 {
            continue;
        }
        let identity = file_identity(&metadata);
        if rejected_watched.get(&canonical).is_some_and(|prev| {
            prev.size_bytes == identity.size_bytes && prev.modified_ns == identity.modified_ns
        }) {
            continue;
        }
        candidates.push((canonical, identity));
    }

    if candidates.is_empty() {
        return 0;
    }

    let outcomes: Vec<(PathBuf, FileIdentity, ScanResult)> = if candidates.len() == 1 {
        let Some((canonical, identity)) = candidates.into_iter().next() else {
            return 0;
        };
        let result = scan_path(
            canonical.clone(),
            audio_evidence_cache,
            artwork_cache,
            events,
            shutdown,
        );
        vec![(canonical, identity, result)]
    } else {
        let workers = thread::available_parallelism()
            .map_or(1, NonZeroUsize::get)
            .clamp(MAX_SCAN_WORKERS_FLOOR, MAX_SCAN_WORKERS)
            .min(candidates.len());
        let next = AtomicUsize::new(0);
        let collected = Mutex::new(Vec::with_capacity(candidates.len()));
        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    demote_scan_thread();
                    while !shutdown.load(Ordering::Acquire) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((canonical, identity)) = candidates.get(index) else {
                            break;
                        };
                        let result = scan_path(
                            canonical.clone(),
                            audio_evidence_cache,
                            artwork_cache,
                            events,
                            shutdown,
                        );
                        collected
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((canonical.clone(), *identity, result));
                    }
                });
            }
        });
        collected
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    };

    let mut updated = 0;
    for (canonical, identity, result) in outcomes {
        match result {
            ScanResult::Added => {
                rejected_watched.remove(&canonical);
                updated += 1;
            }
            ScanResult::Ignored => {
                rejected_watched.remove(&canonical);
            }
            ScanResult::Rejected => {
                rejected_watched.insert(canonical, identity);
            }
        }
    }
    updated
}

/// Fans cold scans over a few worker threads; decoding the first PCM window
/// of every file is CPU-bound and dominates directory scans. Events interleave
/// arbitrarily, which is fine because every one of them is self-contained.
///
/// The workers run niced and I/O-idle: a cold scan of a large library is
/// minutes of full-core FFT work, and at default priority it starves the
/// compositor (cursor stutter across the whole desktop) plus the UI thread
/// on smaller machines. Background priority keeps the scan throughput-bound
/// while keeping interactive latency untouched.
// Preserve Explorer/CLI order. Sort within each directory, never follow
// nested symlinks, and only inspect each canonical file once per request.
fn selection_files(roots: Vec<PathBuf>, shutdown: &AtomicBool) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for root in roots {
        let Ok(root) = root.canonicalize() else {
            continue;
        };
        for entry in WalkDir::new(root).sort_by_file_name() {
            if shutdown.load(Ordering::Acquire) {
                return Vec::new();
            }
            let Ok(entry) = entry else { continue };
            if entry.file_type().is_file() && is_supported_audio(entry.path()) {
                let path = entry.into_path();
                if seen.insert(path.clone()) {
                    files.push(path);
                }
            }
        }
    }
    files
}

fn scan_paths_parallel(
    paths: &[PathBuf],
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    artwork_cache: Option<&ArtworkDiskCache>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
) -> (usize, usize) {
    scan_batch(
        paths,
        audio_evidence_cache,
        artwork_cache,
        events,
        shutdown,
        |_| {},
    )
}

fn scan_batch(
    paths: &[PathBuf],
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    artwork_cache: Option<&ArtworkDiskCache>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
    accepted: impl Fn(usize) + Sync,
) -> (usize, usize) {
    if paths.is_empty() {
        return (0, 0);
    }
    let workers = thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .clamp(MAX_SCAN_WORKERS_FLOOR, MAX_SCAN_WORKERS)
        .min(paths.len());
    let next = AtomicUsize::new(0);
    let discovered = AtomicUsize::new(0);
    let rejected = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                demote_scan_thread();
                while !shutdown.load(Ordering::Acquire) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = paths.get(index) else {
                        break;
                    };
                    match scan_path(
                        path.clone(),
                        audio_evidence_cache,
                        artwork_cache,
                        events,
                        shutdown,
                    ) {
                        ScanResult::Added => {
                            accepted(index);
                            discovered.fetch_add(1, Ordering::Relaxed);
                        }
                        ScanResult::Rejected => {
                            rejected.fetch_add(1, Ordering::Relaxed);
                        }
                        ScanResult::Ignored => accepted(index),
                    }
                }
            });
        }
    });
    (
        discovered.load(Ordering::Relaxed),
        rejected.load(Ordering::Relaxed),
    )
}

enum ScanResult {
    Added,
    Rejected,
    Ignored,
}

fn scan_path(
    path: PathBuf,
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    artwork_cache: Option<&ArtworkDiskCache>,
    events: &LibraryEventSink,
    shutdown: &AtomicBool,
) -> ScanResult {
    if shutdown.load(Ordering::Acquire) || !is_supported_audio(&path) {
        return ScanResult::Ignored;
    }
    let canonical = path.canonicalize().unwrap_or(path);
    let Ok(metadata) = canonical.metadata() else {
        return ScanResult::Rejected;
    };
    let identity = file_identity(&metadata);
    let uri = path_to_file_uri(&canonical);
    let evidence_lookup = {
        let cache = audio_evidence_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.lookup_evidence(&canonical, identity)
    };
    let cached = match evidence_lookup {
        EvidenceLookup::ExactUnchanged(..) => {
            // Truly unchanged on-disk evidence: decoding and re-reading tags would
            // reproduce the catalog row, so the scan only reports its presence.
            if !shutdown.load(Ordering::Acquire) {
                let _ = events.send(LibraryEvent::TrackUnchanged { uri });
            }
            return ScanResult::Ignored;
        }
        EvidenceLookup::RefreshMetadata {
            audio_signature,
            acoustic_fingerprint,
        } => Some((audio_signature, acoustic_fingerprint)),
        EvidenceLookup::Miss => None,
    };
    // Renames and metadata upgrades can both reuse the decoded evidence.
    let Some(mut probed) = probe_file(&canonical) else {
        return ScanResult::Rejected;
    };
    let Some(stream) = probed.format.default_track() else {
        return ScanResult::Rejected;
    };
    let mut track = Track::from_path(TrackId::new(), uri, &canonical);
    crate::decoder::codec_name(stream.codec_params.codec).clone_into(&mut track.codec);
    track.duration_ms = crate::decoder::probed_duration_ms(probed.format.as_ref()).unwrap_or(0);
    let tags = read_metadata(&mut probed, &canonical);
    apply_probed_metadata(&tags, &mut track);
    let (audio_signature, acoustic_fingerprint) = if let Some(evidence) = cached {
        evidence
    } else {
        let Ok(mut decoder) = FileDecoder::from_probe(probed, Some(identity.size_bytes)) else {
            return ScanResult::Rejected;
        };
        let Ok(evidence) = decoded_audio_evidence(&mut decoder) else {
            return ScanResult::Rejected;
        };
        evidence
    };
    track.artwork_hash = cache_artwork(tags.artwork.as_ref(), artwork_cache);
    audio_evidence_cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: canonical.clone(),
            file: identity,
            audio_signature,
            acoustic_fingerprint: Some(acoustic_fingerprint.clone()),
        });
    let scanned = ScannedTrack {
        track,
        path: canonical,
        file: identity,
        audio_signature,
        acoustic_fingerprint,
    };
    if shutdown.load(Ordering::Acquire) {
        return ScanResult::Ignored;
    }
    if events.send(LibraryEvent::Track(Box::new(scanned))).is_ok() {
        ScanResult::Added
    } else {
        ScanResult::Ignored
    }
}

fn cache_artwork(
    artwork: Option<&ArtworkData>,
    artwork_cache: Option<&ArtworkDiskCache>,
) -> Option<[u8; 32]> {
    let artwork = artwork?;
    match artwork_cache {
        Some(cache) => cache.ensure_cached(&artwork.bytes),
        None => Some(crate::artwork_hash(&artwork.bytes)),
    }
}

/// Matches an observed file against cached evidence. An exact path hit wins;
/// otherwise the identity index reconnects a moved file through its device
/// and inode (see `AudioEvidenceCache` for why the fallback must not scan
/// linearly).
#[cfg(test)]
fn cached_audio_evidence(
    cache: &AudioEvidenceCache,
    path: &Path,
    identity: FileIdentity,
) -> Option<([u8; 32], AcousticFingerprint)> {
    match cache.lookup_evidence(path, identity) {
        EvidenceLookup::ExactUnchanged(sig, fp)
        | EvidenceLookup::RefreshMetadata {
            audio_signature: sig,
            acoustic_fingerprint: fp,
        } => Some((sig, fp)),
        EvidenceLookup::Miss => None,
    }
}

#[derive(Default)]
struct ProbedMetadata {
    embedded: EmbeddedMetadata,
    artwork: Option<ArtworkData>,
}

fn probe_file(path: &Path) -> Option<ProbeResult> {
    let file = File::open(path).ok()?;
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    crate::decoder::probe(Box::new(file), &hint).ok()
}

fn read_metadata(probed: &mut ProbeResult, path: &Path) -> ProbedMetadata {
    let mut out = ProbedMetadata::default();
    let mut absorb = |revision: &MetadataRevision| {
        out.embedded.absorb(revision);
        if out.artwork.is_none() {
            out.artwork = artwork_from_revision(revision);
        }
    };
    if let Some(mut metadata) = probed.metadata.get()
        && let Some(revision) = metadata.skip_to_latest()
    {
        absorb(revision);
    }
    if let Some(revision) = probed.format.metadata().skip_to_latest() {
        absorb(revision);
    }
    if out.artwork.is_none() {
        out.artwork = sidecar_artwork(path);
    }
    out
}

fn apply_probed_metadata(probed: &ProbedMetadata, track: &mut Track) {
    if let Some(title) = probed.embedded.title.as_ref() {
        track.title.clone_from(title);
    }
    if let Some(artist) = probed.embedded.artist.as_ref() {
        track.artist.clone_from(artist);
    }
    if let Some(album) = probed.embedded.album.as_ref() {
        track.album.clone_from(album);
    }
}

#[cfg(test)]
fn apply_embedded_metadata(path: &Path, track: &mut Track) {
    let probed = read_metadata(&mut probe_file(path).unwrap(), path);
    apply_probed_metadata(&probed, track);
}

#[derive(Default)]
struct EmbeddedMetadata {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
}

impl EmbeddedMetadata {
    fn absorb(&mut self, revision: &MetadataRevision) {
        for tag in revision.tags() {
            let Some(value) = metadata_tag_text(tag) else {
                continue;
            };
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if self.title.is_none() => {
                    self.title = Some(value);
                }
                Some(StandardTagKey::Artist) if self.artist.is_none() => {
                    self.artist = Some(value);
                }
                Some(StandardTagKey::Album) if self.album.is_none() => {
                    self.album = Some(value);
                }
                _ => self.absorb_fallback_key(&tag.key, value),
            }
        }
    }

    fn absorb_fallback_key(&mut self, key: &str, value: String) {
        match key.trim().to_ascii_lowercase().as_str() {
            "title" | "inam" if self.title.is_none() => self.title = Some(value),
            "artist" | "iart" if self.artist.is_none() => self.artist = Some(value),
            "album" | "iprd" if self.album.is_none() => self.album = Some(value),
            _ => {}
        }
    }
}

fn metadata_tag_text(tag: &Tag) -> Option<String> {
    match &tag.value {
        Value::String(value) => non_empty_tag(value),
        Value::Binary(_)
        | Value::Boolean(_)
        | Value::Flag
        | Value::Float(_)
        | Value::SignedInt(_)
        | Value::UnsignedInt(_) => None,
    }
}

fn non_empty_tag(value: &str) -> Option<String> {
    let value =
        value.trim_matches(|character: char| character.is_whitespace() || character == '\0');
    (!value.is_empty()).then(|| value.to_owned())
}

fn decoded_audio_evidence(
    decoder: &mut FileDecoder,
) -> Result<([u8; 32], AcousticFingerprint), crate::AudioError> {
    let sample_rate = decoder.format.sample_rate;
    let channels = decoder.format.channels;
    let sample_limit = u64::from(sample_rate)
        .saturating_mul(u64::from(channels))
        .saturating_mul(SIGNATURE_SECONDS);
    let mut hasher = blake3::Hasher::new();
    hasher.update(wavora_domain::PCM_SIGNATURE_ALGORITHM.as_bytes());
    hasher.update(&sample_rate.to_le_bytes());
    hasher.update(&channels.to_le_bytes());
    let configuration = Configuration::preset_test2();
    let mut fingerprinter = Fingerprinter::new(&configuration);
    let fingerprinting = fingerprinter
        .start(sample_rate, u32::from(channels))
        .is_ok();
    let chunk_samples = FINGERPRINT_FRAMES_PER_CHUNK.saturating_mul(usize::from(channels));
    let mut fingerprint_buffer = Vec::with_capacity(chunk_samples);
    let mut samples = Vec::with_capacity(chunk_samples);
    let mut left = usize::try_from(sample_limit).unwrap_or(usize::MAX);
    while left > 0 {
        decoder.read_into(&mut samples, chunk_samples.min(left))?;
        if samples.is_empty() {
            break;
        }
        left -= samples.len();
        for &sample in &samples {
            hasher.update(&sample.to_bits().to_le_bytes());
        }
        if fingerprinting {
            fingerprint_buffer.clear();
            fingerprint_buffer.extend(samples.iter().copied().map(pcm_i16));
            fingerprinter.consume(&fingerprint_buffer);
        }
    }
    let fingerprint = if fingerprinting {
        fingerprinter.finish();
        fingerprinter.fingerprint().to_vec()
    } else {
        Vec::new()
    };
    Ok((
        *hasher.finalize().as_bytes(),
        AcousticFingerprint::current(fingerprint),
    ))
}

#[allow(clippy::cast_possible_truncation)]
fn pcm_i16(sample: f32) -> i16 {
    let scaled = sample.clamp(-1.0, 1.0) * f32::from(i16::MAX);
    scaled.round() as i16
}

pub(crate) fn file_identity(metadata: &std::fs::Metadata) -> FileIdentity {
    let modified_ns = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok())
        .unwrap_or_default();
    let (device, inode) = unix_file_identity(metadata);
    FileIdentity {
        device,
        inode,
        size_bytes: metadata.len(),
        modified_ns,
    }
}

#[cfg(unix)]
fn unix_file_identity(metadata: &std::fs::Metadata) -> (Option<u64>, Option<u64>) {
    use std::os::unix::fs::MetadataExt;
    (Some(metadata.dev()), Some(metadata.ino()))
}

#[cfg(not(unix))]
fn unix_file_identity(_metadata: &std::fs::Metadata) -> (Option<u64>, Option<u64>) {
    (None, None)
}

#[must_use]
pub fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            SUPPORTED_AUDIO_EXTENSIONS
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_distinguishes_missing_tracks_from_offline_locations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Music");
        let file = root.join("Album/song.flac");
        let roots = std::slice::from_ref(&root);
        assert_eq!(confirmed_missing(&file, roots), None);
        std::fs::create_dir(&root).unwrap();
        assert_eq!(confirmed_missing(&file, roots), Some(true));
        assert_eq!(confirmed_missing(&file, &[]), None);
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        assert_eq!(confirmed_missing(&file, &[]), Some(true));
        std::fs::write(&file, b"keep").unwrap();
        assert_eq!(confirmed_missing(&file, roots), Some(false));
    }

    #[test]
    fn recognizes_supported_extensions_case_insensitively() {
        assert!(is_supported_audio(Path::new("track.FLAC")));
        assert!(!is_supported_audio(Path::new("cover.png")));
        assert!(is_supported_audio(Path::new("supported.opus")));
    }

    #[test]
    fn supported_extension_table_is_sorted_and_deduplicated() {
        // Downstream guards rely on exact set equality; sorted, duplicate-
        // free input keeps the in-repo table honest and diffs reviewable.
        let mut sorted = SUPPORTED_AUDIO_EXTENSIONS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(SUPPORTED_AUDIO_EXTENSIONS, sorted.as_slice());
    }

    #[test]
    fn supported_mime_table_is_sorted_and_deduplicated() {
        let mut sorted = SUPPORTED_AUDIO_MIME_TYPES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(SUPPORTED_AUDIO_MIME_TYPES, sorted.as_slice());
    }

    #[test]
    fn canonical_mime_is_first_in_each_mapping() {
        for extension in SUPPORTED_AUDIO_EXTENSIONS {
            let mimes = mime_types_for_extension(extension);
            assert_eq!(
                mimes.first().copied(),
                mime_type_for_extension(extension),
                "canonical MIME for {extension} must lead its alias list"
            );
        }
    }

    #[test]
    fn extensions_without_mime_mapping_are_rejected_by_the_scanner() {
        // `mp4` container files are video-first; Wavora only claims audio.
        assert!(!is_supported_audio(Path::new("video.mp4")));
    }

    #[test]
    fn fuzzy_matching_requires_version_coverage_and_a_strong_alignment() {
        let mut state = 17_u32;
        let source = (0..800)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state
            })
            .collect::<Vec<_>>();
        let transcoded = source
            .iter()
            .enumerate()
            .map(|(index, item)| item ^ u32::from(index.is_multiple_of(3)))
            .collect::<Vec<_>>();
        let original = AcousticFingerprint::from_parts(1, source.clone());
        let similar = AcousticFingerprint::from_parts(1, transcoded);
        let short = AcousticFingerprint::from_parts(1, source[..100].to_vec());
        let wrong_version = AcousticFingerprint::from_parts(2, source);

        assert!(acoustic_fingerprints_match(&original, &similar));
        assert!(!acoustic_fingerprints_match(&original, &short));
        assert!(!acoustic_fingerprints_match(&original, &wrong_version));
    }

    #[test]
    fn decoded_fingerprints_tolerate_amplitude_changes() {
        let mut original_decoder =
            FileDecoder::from_source(Box::new(std::io::Cursor::new(synthetic_wav(12_000))))
                .expect("original decoder");
        let mut normalized_decoder =
            FileDecoder::from_source(Box::new(std::io::Cursor::new(synthetic_wav(8_000))))
                .expect("normalized decoder");

        let (original_signature, original_fingerprint) =
            decoded_audio_evidence(&mut original_decoder).unwrap();
        let (normalized_signature, normalized_fingerprint) =
            decoded_audio_evidence(&mut normalized_decoder).unwrap();

        assert_ne!(original_signature, normalized_signature);
        assert_ne!(original_fingerprint.items(), [] as [u32; 0]);
        assert!(acoustic_fingerprints_match(
            &original_fingerprint,
            &normalized_fingerprint
        ));
    }

    #[test]
    fn reuses_signature_only_for_an_unchanged_file_observation() {
        let identity = FileIdentity {
            device: Some(1),
            inode: Some(2),
            size_bytes: 3,
            modified_ns: 4,
        };
        let entry = CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/old.flac"),
            file: identity,
            audio_signature: [5; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        };
        let mut cache = AudioEvidenceCache::default();
        cache.insert(entry);

        // An exact path hit reuses the evidence without touching the disk.
        assert_eq!(
            cached_audio_evidence(&cache, Path::new("/music/old.flac"), identity),
            Some(([5; 32], AcousticFingerprint::from_parts(1, vec![7; 200])))
        );
        assert!(matches!(
            cache.lookup_evidence(Path::new("/music/old.flac"), identity),
            EvidenceLookup::ExactUnchanged(..)
        ));
        let path = Path::new("/music/old.flac");
        cache.by_path.get_mut(path).unwrap().metadata_version = 0;
        assert!(matches!(cache.lookup_evidence(path,identity),
            EvidenceLookup::RefreshMetadata { audio_signature, .. } if audio_signature == [5;32]));
        cache.by_path.get_mut(path).unwrap().metadata_version = METADATA_INDEX_VERSION;
        // A moved file reconnects through its device and inode.
        assert_eq!(
            cached_audio_evidence(&cache, Path::new("/music/renamed.flac"), identity),
            Some(([5; 32], AcousticFingerprint::from_parts(1, vec![7; 200])))
        );
        assert!(matches!(
            cache.lookup_evidence(Path::new("/music/renamed.flac"), identity),
            EvidenceLookup::RefreshMetadata { .. }
        ));
        assert_eq!(
            cached_audio_evidence(
                &cache,
                Path::new("/music/old.flac"),
                FileIdentity {
                    modified_ns: 6,
                    ..identity
                }
            ),
            None
        );

        let mut legacy_cache = AudioEvidenceCache::default();
        legacy_cache.insert(CachedAudioEvidence {
            acoustic_fingerprint: None,
            ..cache
                .by_path
                .get(&PathBuf::from("/music/old.flac"))
                .cloned()
                .expect("cached entry")
        });
        assert_eq!(
            cached_audio_evidence(&legacy_cache, Path::new("/music/old.flac"), identity),
            None
        );
        let mut stale_cache = AudioEvidenceCache::default();
        stale_cache.insert(CachedAudioEvidence {
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(2, vec![7; 200])),
            ..cache
                .by_path
                .get(&PathBuf::from("/music/old.flac"))
                .cloned()
                .expect("cached entry")
        });
        assert_eq!(
            cached_audio_evidence(&stale_cache, Path::new("/music/old.flac"), identity),
            None
        );
    }

    /// The identity index must behave exactly like the linear scan it
    /// replaced: same-identity entries with different size/mtime (a rebuilt
    /// file reusing an inode) must not reconnect, while several paths sharing
    /// one identity (hardlinks) must all stay reachable.
    #[test]
    fn identity_index_matches_hardlinks_and_rejects_stale_identities() {
        let identity = FileIdentity {
            device: Some(9),
            inode: Some(77),
            size_bytes: 42,
            modified_ns: 1234,
        };
        let mut cache = AudioEvidenceCache::default();
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/a.flac"),
            file: identity,
            audio_signature: [1; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        // Same identity, second path: a hardlink twin.
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/b.flac"),
            file: identity,
            audio_signature: [1; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        assert!(cached_audio_evidence(&cache, Path::new("/music/a.flac"), identity).is_some());
        assert!(cached_audio_evidence(&cache, Path::new("/music/b.flac"), identity).is_some());
        assert!(
            cached_audio_evidence(&cache, Path::new("/music/hardlink-twin.flac"), identity)
                .is_some()
        );
        // The inode was reused by a different file: size changed, so no
        // reconnect even though the identity key hits.
        let rebuilt = FileIdentity {
            size_bytes: 43,
            ..identity
        };
        assert!(cached_audio_evidence(&cache, Path::new("/music/a.flac"), rebuilt).is_none());
        assert!(
            cached_audio_evidence(&cache, Path::new("/music/elsewhere.flac"), rebuilt).is_none()
        );
        // Replacing a path's entry drops the stale identity mapping: the old
        // inode no longer reconnects a moved file.
        let moved = FileIdentity {
            device: Some(9),
            inode: Some(78),
            size_bytes: 42,
            modified_ns: 1234,
        };
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/a.flac"),
            file: moved,
            audio_signature: [2; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        assert!(cached_audio_evidence(&cache, Path::new("/music/moved.flac"), moved).is_some());
        // a.flac's old identity (9,77) is still held by its hardlink twin
        // b.flac, so it remains reachable — the replace only drops index
        // entries nobody else holds.
        assert!(cached_audio_evidence(&cache, Path::new("/moved-again.flac"), identity).is_some());
        // Move b.flac off the shared identity too; now (9,77) has no holder
        // and must no longer reconnect anything.
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/b.flac"),
            file: moved,
            audio_signature: [2; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        assert!(cached_audio_evidence(&cache, Path::new("/music/gone.flac"), identity).is_none());
        // Identities without device/inode (exotic filesystems) never enter
        // the index; exact path hits still work.
        let rootless = FileIdentity {
            device: None,
            inode: None,
            size_bytes: 42,
            modified_ns: 1234,
        };
        let mut rootless_cache = AudioEvidenceCache::default();
        rootless_cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/nfs.flac"),
            file: rootless,
            audio_signature: [3; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        assert!(
            cached_audio_evidence(&rootless_cache, Path::new("/music/nfs.flac"), rootless)
                .is_some()
        );
        assert!(
            cached_audio_evidence(&rootless_cache, Path::new("/music/nfs2.flac"), rootless)
                .is_none()
        );
    }

    #[test]
    fn maps_standardized_metadata_fields() {
        let mut builder = symphonia::core::meta::MetadataBuilder::new();
        builder
            .add_tag(Tag::new(
                Some(StandardTagKey::TrackTitle),
                "",
                Value::from("  Title  "),
            ))
            .add_tag(Tag::new(
                Some(StandardTagKey::Artist),
                "",
                Value::from("Artist"),
            ))
            .add_tag(Tag::new(
                Some(StandardTagKey::Album),
                "",
                Value::from("Album"),
            ));
        let mut metadata = EmbeddedMetadata::default();
        metadata.absorb(&builder.metadata());

        assert_eq!(metadata.title.as_deref(), Some("Title"));
        assert_eq!(metadata.artist.as_deref(), Some("Artist"));
        assert_eq!(metadata.album.as_deref(), Some("Album"));
    }

    #[test]
    fn scan_preserves_codec_and_evidence_across_renames() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let sink = LibraryEventSink {
            tx,
            wakeup: Arc::default(),
        };
        let cache = Mutex::new(AudioEvidenceCache::default());
        let scan = |path: &Path| {
            scan_path(
                path.to_owned(),
                &cache,
                None,
                &sink,
                &AtomicBool::new(false),
            );
            let LibraryEvent::Track(track) = rx.try_recv().unwrap() else {
                panic!("expected a full track observation");
            };
            track
        };
        for (ext, codec) in [("opus", "Opus"), ("m4a", "ALAC")] {
            let name = format!("silence.{ext}");
            let path = dir.path().join(&name);
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name);
            std::fs::copy(fixture, &path).unwrap();
            let original = scan(&path);
            let renamed = dir.path().join(format!("renamed.{ext}"));
            std::fs::rename(path, &renamed).unwrap();
            let moved = scan(&renamed);
            for item in [&original, &moved] {
                assert_eq!(item.track.codec, codec);
                assert_eq!(item.track.duration_ms, 250);
            }
            assert_ne!(original.track.uri, moved.track.uri);
            assert_eq!(original.audio_signature, moved.audio_signature);
            assert_eq!(original.acoustic_fingerprint, moved.acoustic_fingerprint);
        }
    }

    #[test]
    fn reads_riff_info_metadata_with_symphonia() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let path = root.join("fallback.wav");
        std::fs::write(&path, tagged_wav()).expect("tagged wav");
        let mut track = Track::from_path(TrackId::new(), path_to_file_uri(&path), &path);

        apply_embedded_metadata(&path, &mut track);

        assert_eq!(track.title, "Symphonia title");
        assert_eq!(track.artist, "Symphonia artist");
        assert_eq!(track.album, "Symphonia album");
    }

    fn tagged_wav() -> Vec<u8> {
        let mut body = b"WAVE".to_vec();
        let mut format = Vec::new();
        format.extend_from_slice(&1_u16.to_le_bytes());
        format.extend_from_slice(&1_u16.to_le_bytes());
        format.extend_from_slice(&8_000_u32.to_le_bytes());
        format.extend_from_slice(&16_000_u32.to_le_bytes());
        format.extend_from_slice(&2_u16.to_le_bytes());
        format.extend_from_slice(&16_u16.to_le_bytes());
        append_riff_chunk(&mut body, *b"fmt ", &format);

        let mut info = b"INFO".to_vec();
        append_riff_chunk(&mut info, *b"INAM", b"Symphonia title\0");
        append_riff_chunk(&mut info, *b"IART", b"Symphonia artist\0");
        append_riff_chunk(&mut info, *b"IPRD", b"Symphonia album\0");
        append_riff_chunk(&mut body, *b"LIST", &info);
        append_riff_chunk(&mut body, *b"data", &[0; 16]);

        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&u32::try_from(body.len()).unwrap_or(u32::MAX).to_le_bytes());
        wav.extend_from_slice(&body);
        wav
    }

    fn synthetic_wav(amplitude: i16) -> Vec<u8> {
        const SAMPLE_RATE: u32 = 8_000;
        const SECONDS: usize = 30;
        const PERIODS: [usize; 8] = [31, 29, 25, 23, 21, 19, 17, 15];
        let sample_count = usize::try_from(SAMPLE_RATE).expect("sample rate") * SECONDS;
        let mut data = Vec::with_capacity(sample_count * 2);
        for index in 0..sample_count {
            let second = index / usize::try_from(SAMPLE_RATE).expect("sample rate");
            let period = PERIODS[second % PERIODS.len()];
            let primary = if index % period < period / 2 {
                amplitude
            } else {
                -amplitude
            };
            let secondary_period = period + 11;
            let secondary = if index % secondary_period < secondary_period / 2 {
                amplitude / 3
            } else {
                -amplitude / 3
            };
            data.extend_from_slice(&primary.saturating_add(secondary).to_le_bytes());
        }

        let mut body = b"WAVE".to_vec();
        let mut format = Vec::new();
        format.extend_from_slice(&1_u16.to_le_bytes());
        format.extend_from_slice(&1_u16.to_le_bytes());
        format.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        format.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
        format.extend_from_slice(&2_u16.to_le_bytes());
        format.extend_from_slice(&16_u16.to_le_bytes());
        append_riff_chunk(&mut body, *b"fmt ", &format);
        append_riff_chunk(&mut body, *b"data", &data);

        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&u32::try_from(body.len()).unwrap_or(u32::MAX).to_le_bytes());
        wav.extend_from_slice(&body);
        wav
    }

    fn append_riff_chunk(output: &mut Vec<u8>, id: [u8; 4], data: &[u8]) {
        output.extend_from_slice(&id);
        output.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_le_bytes());
        output.extend_from_slice(data);
        if !data.len().is_multiple_of(2) {
            output.push(0);
        }
    }

    #[test]
    fn scanner_populates_deduplicated_cas_cache_and_guards_prune_generation() {
        use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
        use std::io::Cursor;
        use std::time::{Duration, Instant};

        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let album_dir = root.join("album");
        let cache_dir = root.join("artwork-cache");
        std::fs::create_dir_all(&album_dir).expect("create album dir");

        let wav = synthetic_wav(4_000);
        std::fs::write(album_dir.join("01.wav"), &wav).expect("write track 1");
        std::fs::write(album_dir.join("02.wav"), &wav).expect("write track 2");

        let mut cover_png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([10, 20, 30])))
            .write_to(&mut cover_png, ImageFormat::Png)
            .expect("encode cover");
        let cover_bytes = cover_png.into_inner();
        let expected_hash = crate::artwork_hash(&cover_bytes);
        std::fs::write(album_dir.join("cover.png"), &cover_bytes).expect("write cover");

        let scanner = LibraryScanner::spawn().expect("spawn scanner");
        scanner.set_artwork_cache_dir(&cache_dir);
        scanner.scan(&album_dir);

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut tracks = Vec::new();
        loop {
            match scanner.try_recv() {
                Ok(LibraryEvent::Track(item)) => tracks.push(item),
                Ok(LibraryEvent::ScanFinished { .. }) => break,
                Ok(_) => {}
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "scan timed out");
                    thread::sleep(Duration::from_millis(10));
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    panic!("scanner disconnected");
                }
            }
        }

        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].track.artwork_hash, Some(expected_hash));
        assert_eq!(tracks[1].track.artwork_hash, Some(expected_hash));
        let cache = ArtworkDiskCache::new(&cache_dir);
        assert!(cache.contains(&expected_hash));

        // Seed an orphan file and verify pruning removes it when no scan races.
        let mut orphan_png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 32, Rgb([90, 80, 70])))
            .write_to(&mut orphan_png, ImageFormat::Png)
            .expect("encode orphan");
        let orphan_hash = cache
            .ensure_cached(orphan_png.get_ref())
            .expect("cache orphan");
        assert!(cache.contains(&orphan_hash));

        scanner.prune_artwork_cache(HashSet::from([expected_hash]));
        let prune_deadline = Instant::now() + Duration::from_secs(5);
        while cache.contains(&orphan_hash) {
            assert!(Instant::now() < prune_deadline, "prune did not run");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(cache.contains(&expected_hash));

        drop(scanner);
    }

    #[test]
    fn watched_batch_silently_absorbs_corrupt_files_dedups_and_recovers_when_completed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("downloading.wav");
        let empty = dir.path().join("placeholder.wav");
        std::fs::write(&empty, []).expect("write empty");
        std::fs::write(&path, b"not a valid wav header yet").expect("write partial");

        let (tx, rx) = crossbeam_channel::unbounded();
        let sink = LibraryEventSink {
            tx,
            wakeup: Arc::new(std::sync::Mutex::new(None)),
        };
        let cache = Mutex::new(AudioEvidenceCache::default());
        let mut rejected_watched = HashMap::new();
        let shutdown = AtomicBool::new(false);

        // First watched batch: partial file is rejected silently; 0-byte file skipped.
        let updated = scan_watched_batch(
            vec![path.clone(), empty],
            &cache,
            &mut rejected_watched,
            None,
            &sink,
            &shutdown,
        );
        assert_eq!(updated, 0);
        assert!(rx.try_recv().is_err(), "no events should be emitted");
        let canonical = path.canonicalize().expect("canonicalize");
        assert!(
            rejected_watched.contains_key(&canonical),
            "rejected watched file should be cached for dedup"
        );

        // Second watched batch with unchanged file: deduped without emitting events.
        let updated = scan_watched_batch(
            vec![path.clone()],
            &cache,
            &mut rejected_watched,
            None,
            &sink,
            &shutdown,
        );
        assert_eq!(updated, 0);
        assert!(rx.try_recv().is_err());

        // Download finishes with valid audio bytes (size changes) -> recovers cleanly.
        let wav = synthetic_wav(4_000);
        std::fs::write(&path, &wav).expect("write complete wav");
        let updated = scan_watched_batch(
            vec![path],
            &cache,
            &mut rejected_watched,
            None,
            &sink,
            &shutdown,
        );
        assert_eq!(updated, 1);
        assert!(
            !rejected_watched.contains_key(&canonical),
            "recovered file must be cleared from rejected cache"
        );
        assert!(matches!(rx.try_recv(), Ok(LibraryEvent::Track(_))));
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(test)]
mod hot_scan_tests {
    use super::*;

    /// Reproduces the production chain: catalog rows → evidence cache →
    /// scan lookup. A row whose identity matches the observed file must be
    /// a cache hit (no re-decode). If this fails while scanning still
    /// re-decodes, the bug is outside the cache.
    #[test]
    fn catalog_identity_round_trips_into_a_cache_hit() {
        let observed = FileIdentity {
            device: Some(53),
            inode: Some(68_053),
            size_bytes: 2_416_491,
            modified_ns: 1_787_457_625_623_365_026,
        };
        let mut cache = AudioEvidenceCache::default();
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/tmp/wv3/lib/track1.flac"),
            file: observed,
            audio_signature: [7; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![5; 200])),
        });
        let hit = cached_audio_evidence(&cache, Path::new("/tmp/wv3/lib/track1.flac"), observed);
        assert!(
            hit.is_some(),
            "identical identity must hit the cache — scanning would re-decode"
        );

        cache.remove_path(Path::new("/tmp/wv3/lib/track1.flac"));
        assert!(
            cached_audio_evidence(&cache, Path::new("/tmp/wv3/lib/track1.flac"), observed)
                .is_none(),
            "evicted path must also be removed from identity index"
        );

        // Dir prefix eviction removes nested tracks without touching sibling folders.
        let sibling_id = FileIdentity {
            device: Some(53),
            inode: Some(68_054),
            size_bytes: 1_000,
            modified_ns: 200,
        };
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/Album/01.flac"),
            file: observed,
            audio_signature: [7; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![5; 200])),
        });
        cache.insert(CachedAudioEvidence {
            metadata_version: METADATA_INDEX_VERSION,
            path: PathBuf::from("/music/Album2/01.flac"),
            file: sibling_id,
            audio_signature: [8; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![6; 200])),
        });
        cache.remove_dir_prefix(Path::new("/music/Album"));
        assert!(
            cached_audio_evidence(&cache, Path::new("/music/Album/01.flac"), observed).is_none()
        );
        assert!(
            cached_audio_evidence(&cache, Path::new("/music/Album2/01.flac"), sibling_id).is_some()
        );
    }
}
