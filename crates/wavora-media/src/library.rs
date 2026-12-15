use crate::path_to_file_uri;
use crossbeam_channel::{Receiver, Sender};
use rodio::{Decoder, Source};
use rusty_chromaprint::{Configuration, Fingerprinter, match_fingerprints};
use std::collections::HashMap;
use std::fs::File;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey, Tag, Value};
use symphonia::core::probe::Hint;
use walkdir::WalkDir;
use wavora_domain::{Track, TrackId};

/// File extensions Wavora accepts as audio input, lowercase, sorted.
///
/// Single source of truth for three downstream surfaces that must never
/// disagree: the scanner filter, the packaging MIME registration, and the
/// user-facing format documentation. Add or remove an entry here first;
/// `tests/packaging_sync.rs` and `scripts/check-packaging-sync.sh` fail
/// the build when any other surface drifts from this list.
pub const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &["aac", "flac", "m4a", "mp3", "oga", "ogg", "wav"];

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
    pub artwork: Option<wavora_domain::ArtworkThumbnail>,
}

#[derive(Debug, Clone)]
pub struct CachedAudioEvidence {
    pub path: PathBuf,
    pub file: FileIdentity,
    pub audio_signature: [u8; 32],
    /// `None` marks a row created before acoustic fingerprints were added; the
    /// next scan recomputes and backfills both forms of audio evidence.
    pub acoustic_fingerprint: Option<AcousticFingerprint>,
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
                    return EvidenceLookup::Moved {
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
    Moved {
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
    SetAudioEvidenceCache(HashMap<PathBuf, CachedAudioEvidence>),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum LibraryEvent {
    ScanStarted(crate::ScanScope),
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
    ScanFinished {
        scope: crate::ScanScope,
        discovered: usize,
        rejected: usize,
    },
    Error(String),
}

pub struct LibraryScanner {
    commands: Sender<LibraryCommand>,
    events: Receiver<LibraryEvent>,
    shutdown: Arc<AtomicBool>,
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
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();
        let worker_event_tx = event_tx.clone();
        let worker = thread::Builder::new()
            .name("wavora-library".to_owned())
            .spawn(move || library_worker(&command_rx, &worker_event_tx, &worker_shutdown))?;
        let watcher = crate::watcher::LibraryWatcher::spawn(command_tx.clone(), event_tx).ok();
        Ok(Self {
            commands: command_tx,
            events: event_rx,
            shutdown,
            worker: Some(worker),
            watcher,
        })
    }

    pub fn scan(&self, path: impl Into<PathBuf>) {
        let _ = self.commands.send(LibraryCommand::Scan(path.into()));
    }

    pub fn set_audio_evidence_cache(&self, cache: HashMap<PathBuf, CachedAudioEvidence>) {
        let _ = self
            .commands
            .send(LibraryCommand::SetAudioEvidenceCache(cache));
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

fn library_worker(
    commands: &Receiver<LibraryCommand>,
    events: &Sender<LibraryEvent>,
    shutdown: &AtomicBool,
) {
    let audio_evidence_cache = Mutex::new(AudioEvidenceCache::default());
    while !shutdown.load(Ordering::Acquire) {
        let Ok(command) = commands.recv() else {
            break;
        };
        match command {
            LibraryCommand::Scan(root) => {
                let scope = crate::ScanScope::single(root.clone());
                let _ = events.send(LibraryEvent::ScanStarted(scope.clone()));
                let (discovered, rejected) =
                    scan_root(&root, &audio_evidence_cache, events, shutdown);
                let _ = events.send(LibraryEvent::ScanFinished {
                    scope,
                    discovered,
                    rejected,
                });
            }
            LibraryCommand::SetAudioEvidenceCache(cache) => {
                audio_evidence_cache
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace(cache);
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
fn demote_scan_thread() {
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

fn scan_root(
    root: &Path,
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    events: &Sender<LibraryEvent>,
    shutdown: &AtomicBool,
) -> (usize, usize) {
    if root.is_file() {
        return match scan_path(root.to_owned(), audio_evidence_cache, events, shutdown) {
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
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_file() || !is_supported_audio(entry.path()) {
            continue;
        }
        paths.push(entry.into_path());
    }
    scan_paths_parallel(&paths, audio_evidence_cache, events, shutdown)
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
fn scan_paths_parallel(
    paths: &[PathBuf],
    audio_evidence_cache: &Mutex<AudioEvidenceCache>,
    events: &Sender<LibraryEvent>,
    shutdown: &AtomicBool,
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
                    match scan_path(path.clone(), audio_evidence_cache, events, shutdown) {
                        ScanResult::Added => {
                            discovered.fetch_add(1, Ordering::Relaxed);
                        }
                        ScanResult::Rejected => {
                            rejected.fetch_add(1, Ordering::Relaxed);
                        }
                        ScanResult::Ignored => {}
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
    events: &Sender<LibraryEvent>,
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
    match evidence_lookup {
        EvidenceLookup::ExactUnchanged(..) => {
            // Truly unchanged on-disk evidence: decoding and re-reading tags would
            // reproduce the catalog row, so the scan only reports its presence.
            if !shutdown.load(Ordering::Acquire) {
                let _ = events.send(LibraryEvent::TrackUnchanged { uri });
            }
            return ScanResult::Ignored;
        }
        EvidenceLookup::Moved {
            audio_signature,
            acoustic_fingerprint,
        } => {
            // Moved or renamed file: identity and audio match cached evidence,
            // but its path and URI changed. We MUST emit a full Track observation
            // so the catalog updates its URI and path. We reuse the cached audio
            // evidence to avoid a redundant 30s PCM decode.
            let Ok(file) = File::open(&canonical) else {
                return ScanResult::Rejected;
            };
            let Ok(decoder) = Decoder::try_from(file) else {
                return ScanResult::Rejected;
            };
            let mut track = Track::from_path(TrackId::new(), uri, &canonical);
            track.duration_ms = decoder
                .total_duration()
                .and_then(|duration| u64::try_from(duration.as_millis()).ok())
                .unwrap_or_default();
            codec_label(&canonical).clone_into(&mut track.codec);
            apply_embedded_metadata(&canonical, &mut track);
            audio_evidence_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(CachedAudioEvidence {
                    path: canonical.clone(),
                    file: identity,
                    audio_signature,
                    acoustic_fingerprint: Some(acoustic_fingerprint.clone()),
                });
            let artwork = crate::extract_thumbnail(&track.uri);
            track.artwork_hash = artwork.as_ref().map(|thumb| thumb.hash);
            let scanned = ScannedTrack {
                track,
                path: canonical,
                file: identity,
                audio_signature,
                acoustic_fingerprint,
                artwork,
            };
            if shutdown.load(Ordering::Acquire) {
                return ScanResult::Ignored;
            }
            return if events.send(LibraryEvent::Track(Box::new(scanned))).is_ok() {
                ScanResult::Added
            } else {
                ScanResult::Ignored
            };
        }
        EvidenceLookup::Miss => {}
    }
    let Ok(file) = File::open(&canonical) else {
        return ScanResult::Rejected;
    };
    let Ok(mut decoder) = Decoder::try_from(file) else {
        return ScanResult::Rejected;
    };
    let mut track = Track::from_path(TrackId::new(), uri, &canonical);
    track.duration_ms = decoder
        .total_duration()
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or_default();
    codec_label(&canonical).clone_into(&mut track.codec);
    apply_embedded_metadata(&canonical, &mut track);
    let (audio_signature, acoustic_fingerprint) = decoded_audio_evidence(&mut decoder);
    audio_evidence_cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(CachedAudioEvidence {
            path: canonical.clone(),
            file: identity,
            audio_signature,
            acoustic_fingerprint: Some(acoustic_fingerprint.clone()),
        });
    let artwork = crate::extract_thumbnail(&track.uri);
    track.artwork_hash = artwork.as_ref().map(|thumb| thumb.hash);
    let scanned = ScannedTrack {
        track,
        path: canonical,
        file: identity,
        audio_signature,
        acoustic_fingerprint,
        artwork,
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
        | EvidenceLookup::Moved {
            audio_signature: sig,
            acoustic_fingerprint: fp,
        } => Some((sig, fp)),
        EvidenceLookup::Miss => None,
    }
}

fn apply_embedded_metadata(path: &Path, track: &mut Track) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let Ok(mut probed) = symphonia::default::get_probe().format(
        &hint,
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) else {
        return;
    };

    let mut embedded = EmbeddedMetadata::default();
    if let Some(mut metadata) = probed.metadata.get()
        && let Some(revision) = metadata.skip_to_latest()
    {
        embedded.absorb(revision);
    }
    if let Some(revision) = probed.format.metadata().skip_to_latest() {
        embedded.absorb(revision);
    }
    if let Some(title) = embedded.title {
        track.title = title;
    }
    if let Some(artist) = embedded.artist {
        track.artist = artist;
    }
    if let Some(album) = embedded.album {
        track.album = album;
    }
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

fn decoded_audio_evidence<R>(decoder: &mut Decoder<R>) -> ([u8; 32], AcousticFingerprint)
where
    R: std::io::Read + std::io::Seek,
{
    let sample_rate = decoder.sample_rate().get();
    let channels = decoder.channels().get();
    let sample_limit = u64::from(sample_rate)
        .saturating_mul(u64::from(channels))
        .saturating_mul(SIGNATURE_SECONDS);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"wavora-pcm-signature-v1");
    hasher.update(&sample_rate.to_le_bytes());
    hasher.update(&channels.to_le_bytes());
    let configuration = Configuration::preset_test2();
    let mut fingerprinter = Fingerprinter::new(&configuration);
    let fingerprinting = fingerprinter
        .start(sample_rate, u32::from(channels))
        .is_ok();
    let chunk_samples = FINGERPRINT_FRAMES_PER_CHUNK.saturating_mul(usize::from(channels));
    let mut fingerprint_buffer = Vec::with_capacity(chunk_samples);
    for sample in decoder
        .by_ref()
        .take(usize::try_from(sample_limit).unwrap_or(usize::MAX))
    {
        hasher.update(&sample.to_bits().to_le_bytes());
        if fingerprinting {
            fingerprint_buffer.push(pcm_i16(sample));
            if fingerprint_buffer.len() == chunk_samples {
                fingerprinter.consume(&fingerprint_buffer);
                fingerprint_buffer.clear();
            }
        }
    }
    let fingerprint = if fingerprinting {
        if !fingerprint_buffer.is_empty() {
            fingerprinter.consume(&fingerprint_buffer);
        }
        fingerprinter.finish();
        fingerprinter.fingerprint().to_vec()
    } else {
        Vec::new()
    };
    (
        *hasher.finalize().as_bytes(),
        AcousticFingerprint::current(fingerprint),
    )
}

#[allow(clippy::cast_possible_truncation)]
fn pcm_i16(sample: f32) -> i16 {
    let scaled = sample.clamp(-1.0, 1.0) * f32::from(i16::MAX);
    scaled.round() as i16
}

fn file_identity(metadata: &std::fs::Metadata) -> FileIdentity {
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

fn codec_label(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("flac") => "FLAC",
        Some("mp3") => "MP3",
        Some("m4a" | "aac") => "AAC",
        Some("ogg" | "oga") => "Ogg Vorbis",
        Some("wav") => "WAV",
        _ => "Audio",
    }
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
    fn recognizes_supported_extensions_case_insensitively() {
        assert!(is_supported_audio(Path::new("track.FLAC")));
        assert!(!is_supported_audio(Path::new("cover.png")));
        assert!(!is_supported_audio(Path::new("unsupported.opus")));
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
        let mut original_decoder = Decoder::try_from(std::io::Cursor::new(synthetic_wav(12_000)))
            .expect("original decoder");
        let mut normalized_decoder = Decoder::try_from(std::io::Cursor::new(synthetic_wav(8_000)))
            .expect("normalized decoder");

        let (original_signature, original_fingerprint) =
            decoded_audio_evidence(&mut original_decoder);
        let (normalized_signature, normalized_fingerprint) =
            decoded_audio_evidence(&mut normalized_decoder);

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
        // A moved file reconnects through its device and inode as EvidenceLookup::Moved.
        assert_eq!(
            cached_audio_evidence(&cache, Path::new("/music/renamed.flac"), identity),
            Some(([5; 32], AcousticFingerprint::from_parts(1, vec![7; 200])))
        );
        assert!(matches!(
            cache.lookup_evidence(Path::new("/music/renamed.flac"), identity),
            EvidenceLookup::Moved { .. }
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
            path: PathBuf::from("/music/a.flac"),
            file: identity,
            audio_signature: [1; 32],
            acoustic_fingerprint: Some(AcousticFingerprint::from_parts(1, vec![7; 200])),
        });
        // Same identity, second path: a hardlink twin.
        cache.insert(CachedAudioEvidence {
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
    fn reads_riff_info_metadata_with_symphonia() {
        let root = std::env::temp_dir().join(format!(
            "wavora-symphonia-metadata-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("test directory");
        let path = root.join("fallback.wav");
        std::fs::write(&path, tagged_wav()).expect("tagged wav");
        let mut track = Track::from_path(TrackId::new(), path_to_file_uri(&path), &path);

        apply_embedded_metadata(&path, &mut track);

        assert_eq!(track.title, "Symphonia title");
        assert_eq!(track.artist, "Symphonia artist");
        assert_eq!(track.album, "Symphonia album");
        let _ = std::fs::remove_dir_all(root);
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
    }
}
