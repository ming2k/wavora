use crossbeam_channel::Sender;
use image::imageops::FilterType;
use portico_app::Application;
use portico_app::gfx::{Device, Format, Image};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;
use std::hash::Hash;
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wavora_library::CatalogReader;
use wavora_media::{ArtworkDiskCache, THUMBNAIL_MAX_EDGE, load_artwork};

static ARTWORK_STORE: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
static RESOLVED_HASHES: OnceLock<Mutex<HashMap<String, [u8; 32]>>> = OnceLock::new();
static NEXT_TEXTURE_REVISION: AtomicU64 = AtomicU64::new(1);

fn next_texture_revision() -> u64 {
    NEXT_TEXTURE_REVISION.fetch_add(1, Ordering::Relaxed)
}

/// A live GPU artwork texture paired with a monotonic upload revision.
///
/// Holds a shared reference to the underlying `optics_gfx::Image` so UI
/// widgets can pass `&Image` safely to `Frame::picture(...).revision(...)`
/// without `unsafe`, while the monotonic revision uniquely identifies each
/// uploaded image across the process lifetime (preventing allocator ABA reuse
/// in both UI caches and the visual stage).
#[derive(Clone)]
pub struct ArtworkTexture {
    image: Rc<Image>,
    pub revision: u64,
}

impl ArtworkTexture {
    /// Borrows the underlying Optics GPU image handle for safe UI rendering.
    #[must_use]
    pub fn image(&self) -> &Image {
        &self.image
    }

    /// Raw `optics_gfx_image*` pointer for the VFX renderer's foreign shader ABI.
    #[must_use]
    pub fn raw(&self) -> *mut c_void {
        self.image.as_raw().cast()
    }
}

impl PartialEq for ArtworkTexture {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision && self.raw() == other.raw()
    }
}

impl Eq for ArtworkTexture {}

impl fmt::Debug for ArtworkTexture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtworkTexture")
            .field("image", &self.image.as_raw())
            .field("revision", &self.revision)
            .finish()
    }
}

fn resolved_hashes() -> &'static Mutex<HashMap<String, [u8; 32]>> {
    RESOLVED_HASHES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Configures the persistent catalog and content-addressed disk cache paths
/// for artwork fast-path queries.
pub fn configure_artwork_store(catalog_path: impl Into<PathBuf>, cache_dir: impl Into<PathBuf>) {
    let _ = ARTWORK_STORE.set((catalog_path.into(), cache_dir.into()));
}

/// Drops cached `uri -> artwork_hash` fast-path resolutions after an index
/// rebuild clears or replaces covers on disk.
pub fn clear_resolved_artwork_hashes() {
    resolved_hashes()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

const ARTWORK_TEXTURE_SIZE: u32 = 320;
const GALLERY_ARTWORK_TEXTURE_SIZE: u32 = 256;
/// Combined upload + submit budget per gallery paint; keeps one frame from
/// monopolizing the GPU while letting a full visible shelf populate promptly.
const GALLERY_LOOKUPS_PER_FRAME: usize = 16;
/// Maximum number of GPU textures retained across view switches per gallery.
/// 128 square 384×384 RGBA textures consume at most ~72 MiB of VRAM while
/// making Home ↔ Albums ↔ Recent ↔ Playlists navigation instantaneous.
const DEFAULT_GALLERY_MAX_ENTRIES: usize = 128;
/// Upper bound on the worker pool's in-memory `uri -> artwork_hash` fallback
/// table so browsing huge unindexed collections cannot grow memory unboundedly.
const MAX_RESOLVED_HASH_ENTRIES: usize = 4_096;
/// Maximum wall-clock time spent decoding CAS-cached JPEGs synchronously on
/// the UI thread in a single frame. Keeps Frame 1 instant for cached local
/// covers (~0.4 ms each) while guaranteeing smooth 60–120 fps framing; any
/// remaining covers or cache misses spill seamlessly to the async pool.
const SYNC_CAS_FRAME_BUDGET: Duration = Duration::from_millis(4);

/// Background artwork decode worker.
///
/// Cover discovery plus JPEG/PNG decode plus resizing cost tens
/// of milliseconds per cover (measured ~45 ms average, >140 ms worst case on
/// a real library) — far over the 16.7 ms frame budget, so running them in
/// the record callback visibly stutters any animation on screen. Caches
/// submit jobs here and only perform the sub-millisecond GPU upload once
/// pixels are ready.
struct ArtworkJob {
    id: u64,
    uri: String,
    size: u32,
    cancel: Arc<AtomicBool>,
}

type DecodedArtwork = Option<(u32, u32, Vec<u8>)>;

struct ArtworkWorker {
    submit: Sender<ArtworkJob>,
    completed: Arc<Mutex<HashMap<u64, DecodedArtwork>>>,
    next_id: AtomicU64,
}

impl ArtworkWorker {
    fn submit(&self, uri: &str, size: u32, cancel: Arc<AtomicBool>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let _ = self.submit.send(ArtworkJob {
            id,
            uri: uri.to_owned(),
            size,
            cancel,
        });
        id
    }

    /// Returns the finished decode for `id` (removing it), or `None` while
    /// the job is still queued or decoding.
    fn take(&self, id: u64) -> Option<DecodedArtwork> {
        self.completed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id)
    }

    /// Returns the ids currently parked in the completed map (test-only
    /// introspection for leak assertions).
    #[cfg(test)]
    fn completed_snapshot(&self) -> Vec<u64> {
        self.completed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .copied()
            .collect()
    }

    /// Cancels a submitted job and reclaims any result the worker parked
    /// after the flag was last observed.
    ///
    /// The insert path (worker thread) and this cancel path (UI thread) both
    /// synchronize on the `completed` map lock, so whichever side runs first
    /// the job ends in exactly one of two states: never inserted, or inserted
    /// and immediately removed here. Without the shared lock a decode that
    /// finished between the worker's flag check and its insert would park a
    /// full RGBA bitmap in the map forever, because the canceller had
    /// already dropped the id and would never call `take` again.
    fn cancel(&self, id: u64, cancel: &AtomicBool) {
        let mut completed = self
            .completed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cancel.store(true, Ordering::Relaxed);
        completed.remove(&id);
    }
}

fn artwork_worker() -> &'static ArtworkWorker {
    static WORKER: OnceLock<ArtworkWorker> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (submit, receive) = crossbeam_channel::unbounded::<ArtworkJob>();
        let completed = Arc::new(Mutex::new(HashMap::new()));
        let thread_count = std::thread::available_parallelism()
            .map_or(2, NonZeroUsize::get)
            .clamp(2, 4);
        for worker_index in 0..thread_count {
            let receive = receive.clone();
            let sink = Arc::clone(&completed);
            std::thread::Builder::new()
                .name(format!("wavora-artwork-{worker_index}"))
                .spawn(move || {
                    let mut catalog_reader: Option<CatalogReader> = None;
                    let mut disk_cache: Option<ArtworkDiskCache> = None;
                    while let Ok(job) = receive.recv() {
                        if job.cancel.load(Ordering::Relaxed) {
                            continue;
                        }
                        if catalog_reader.is_none()
                            && let Some((catalog_path, cache_dir)) = ARTWORK_STORE.get()
                        {
                            catalog_reader = CatalogReader::open(catalog_path).ok();
                            disk_cache = Some(ArtworkDiskCache::new(cache_dir));
                        }
                        let cached_decode = disk_cache.as_ref().and_then(|cache| {
                            let hash = resolved_hashes()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get(&job.uri)
                                .copied()
                                .or_else(|| {
                                    catalog_reader
                                        .as_ref()?
                                        .artwork_hash_by_uri(&job.uri)
                                        .ok()
                                        .flatten()
                                })?;
                            let cached_bytes = cache.read(&hash)?;
                            if let Some(pixels) = decode_artwork(&cached_bytes, job.size) {
                                Some(pixels)
                            } else {
                                // Corrupt or truncated cache file: evict so the fallback
                                // self-heals from the source media.
                                cache.remove(&hash);
                                resolved_hashes()
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .remove(&job.uri);
                                None
                            }
                        });
                        let decoded = cached_decode.or_else(|| {
                            load_artwork(&job.uri).and_then(|artwork| {
                                if let Some(cache) = disk_cache.as_ref()
                                    && let Some(hash) = cache.ensure_cached(&artwork.bytes)
                                {
                                    let mut map = resolved_hashes()
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                                    if map.len() >= MAX_RESOLVED_HASH_ENTRIES {
                                        map.clear();
                                    }
                                    // A replaced cover can reuse the URI while its old decode finishes.
                                    if !job.cancel.load(Ordering::Relaxed) {
                                        map.insert(job.uri.clone(), hash);
                                    }
                                }
                                decode_artwork(&artwork.bytes, job.size)
                            })
                        });
                        // Re-check the flag while holding the map lock so the
                        // insert and `ArtworkWorker::cancel` are serialized:
                        // either cancel observes our insert and reclaims it, or
                        // we observe the flag and drop the pixels. Checking
                        // before taking the lock would leave a window where a
                        // mid-decode cancellation parks the bitmap forever.
                        let inserted = if job.cancel.load(Ordering::Relaxed) {
                            false
                        } else {
                            let mut sink = sink
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if job.cancel.load(Ordering::Relaxed) {
                                false
                            } else {
                                sink.insert(job.id, decoded);
                                true
                            }
                        };
                        if inserted {
                            let _ = Application::post(|| {});
                        }
                    }
                })
                .expect("spawn artwork worker");
        }
        ArtworkWorker {
            submit,
            completed,
            next_id: AtomicU64::new(1),
        }
    })
}

/// UI-thread-local reader for the time-budgeted synchronous CAS fast path.
/// Only ever touches already-cached 384px JPEGs in `$XDG_CACHE_HOME`; audio
/// file probing and full-res decoding remain strictly on the async pool.
#[derive(Default)]
struct SyncCasReader {
    catalog_reader: Option<CatalogReader>,
    disk_cache: Option<ArtworkDiskCache>,
}

impl SyncCasReader {
    fn ensure_open(&mut self) {
        if self.catalog_reader.is_none()
            && let Some((catalog_path, cache_dir)) = ARTWORK_STORE.get()
        {
            self.catalog_reader = CatalogReader::open(catalog_path).ok();
            self.disk_cache = Some(ArtworkDiskCache::new(cache_dir));
        }
    }

    fn try_decode(&mut self, uri: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
        self.ensure_open();
        let cache = self.disk_cache.as_ref()?;
        let hash = resolved_hashes()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(uri)
            .copied()
            .or_else(|| {
                self.catalog_reader
                    .as_ref()?
                    .artwork_hash_by_uri(uri)
                    .ok()
                    .flatten()
            })?;
        let cached_bytes = cache.read(&hash)?;
        if let Some(pixels) = decode_artwork(&cached_bytes, size) {
            Some(pixels)
        } else {
            // Corrupt cache entry: evict so the async fallback self-heals.
            cache.remove(&hash);
            resolved_hashes()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(uri);
            None
        }
    }
}

thread_local! {
    static SYNC_CAS_READER: RefCell<SyncCasReader> = RefCell::new(SyncCasReader::default());
}

fn try_decode_cas_sync(uri: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    SYNC_CAS_READER.with(|reader| reader.borrow_mut().try_decode(uri, size))
}

/// Bridges cover discovery in the record callback with the next UI frame.
/// A failed lookup is cached for the current URI so missing artwork never
/// causes per-frame filesystem or metadata work.
pub struct ArtworkCache<Tex = Rc<Image>> {
    desired_uri: Option<String>,
    loaded_uri: Option<String>,
    texture: Option<(Tex, u64)>,
    dirty: bool,
    pending: Option<(u64, String, Arc<AtomicBool>)>,
}

impl<Tex> Default for ArtworkCache<Tex> {
    fn default() -> Self {
        Self {
            desired_uri: None,
            loaded_uri: None,
            texture: None,
            dirty: true,
            pending: None,
        }
    }
}

impl<Tex> ArtworkCache<Tex> {
    fn select_uri(&mut self, uri: Option<&str>) {
        if self.desired_uri.as_deref() != uri {
            self.desired_uri = uri.map(str::to_owned);
            self.dirty = true;
        }
    }

    fn prepare_with<F, S>(&mut self, mut upload: F, mut sync_decode: S) -> bool
    where
        F: FnMut(u32, u32, &[u8]) -> Option<Tex>,
        S: FnMut(&str, u32) -> Option<(u32, u32, Vec<u8>)>,
    {
        let mut changed = false;
        let worker = artwork_worker();
        if let Some((id, uri, cancel)) = self.pending.take() {
            match worker.take(id) {
                Some(decoded) => {
                    if self.desired_uri.as_deref() == Some(uri.as_str())
                        && let Some((width, height, pixels)) = decoded
                        && let Some(image) = upload(width, height, &pixels)
                    {
                        self.texture = Some((image, next_texture_revision()));
                        changed = true;
                        Application::request_frame();
                    }
                }
                None => self.pending = Some((id, uri, cancel)),
            }
        }
        if !self.dirty {
            return changed;
        }
        self.dirty = false;
        // Keep the previous texture alive until after any synchronous
        // replacement is allocated. Optics' UI command hash identifies
        // textures by `optics_gfx_image*` pointer, and Optics' display-list
        // snapshots own a separate struct rather than retaining the caller's
        // handle; freeing the old handle before `Image::from_bytes` lets the
        // allocator immediately reuse the exact same pointer (ABA).
        let previous_texture = self.texture.take();
        let had_previous = previous_texture.is_some();
        self.loaded_uri = self.desired_uri.clone();
        if let Some((id, _, cancel)) = self.pending.take() {
            worker.cancel(id, &cancel);
        }
        let Some(uri) = self.desired_uri.as_deref() else {
            return changed || had_previous;
        };
        // Fast path: if the 384px CAS thumbnail is already on disk, decode and
        // upload immediately (~0.4 ms) so the player bar never flashes blank.
        if let Some((width, height, pixels)) = sync_decode(uri, ARTWORK_TEXTURE_SIZE)
            && let Some(image) = upload(width, height, &pixels)
        {
            self.texture = Some((image, next_texture_revision()));
            drop(previous_texture);
            return true;
        }
        drop(previous_texture);
        let cancel = Arc::new(AtomicBool::new(false));
        let id = worker.submit(uri, ARTWORK_TEXTURE_SIZE, Arc::clone(&cancel));
        self.pending = Some((id, uri.to_owned(), cancel));
        if self.pending.is_some() {
            Application::request_frame();
        }
        changed || had_previous
    }

    /// Forces the active cover to re-read from disk/catalog on the next
    /// `prepare` pass without releasing the currently presented texture
    /// prematurely (preserving Optics' pointer-ABA invariant).
    pub fn invalidate(&mut self) {
        let worker = artwork_worker();
        if let Some((id, _, cancel)) = self.pending.take() {
            worker.cancel(id, &cancel);
        }
        self.dirty = true;
    }

    /// Drops the texture and cancels any in-flight decode.
    ///
    /// Called from Optics' stop hook, before the device is destroyed, so the
    /// GPU memory returns inside `portico_app_run` (optics ADR-0045) rather
    /// than relying on the record closure's late drop.
    pub fn release(&mut self) {
        let worker = artwork_worker();
        if let Some((id, _, cancel)) = self.pending.take() {
            worker.cancel(id, &cancel);
        }
        self.texture = None;
        self.loaded_uri = None;
        self.dirty = true;
    }
}

impl ArtworkCache<Rc<Image>> {
    /// Selects the current track and returns its live gfx texture, if ready.
    pub fn select(&mut self, uri: Option<&str>) -> Option<ArtworkTexture> {
        self.select_uri(uri);
        self.texture()
    }

    /// Returns the prepared current texture without changing the selection.
    #[must_use]
    pub fn texture(&self) -> Option<ArtworkTexture> {
        (self.loaded_uri == self.desired_uri)
            .then_some(self.texture.as_ref())
            .flatten()
            .map(|(image, revision)| ArtworkTexture {
                image: Rc::clone(image),
                revision: *revision,
            })
    }

    /// Picks up the finished decode and uploads it, and queues a background
    /// decode when the selection changed. All expensive work (metadata probe,
    /// image decode, resize) happens on the artwork worker thread.
    ///
    /// Returns `true` when the active texture changed this frame (uploaded,
    /// replaced, or cleared).
    pub fn prepare(&mut self, device: &Device) -> bool {
        self.prepare_with(
            |width, height, pixels| {
                Image::from_bytes(device, width, height, Format::Rgba8Srgb, pixels)
                    .ok()
                    .map(Rc::new)
            },
            try_decode_cas_sync,
        )
    }
}

struct GalleryEntry<Tex = Rc<Image>> {
    candidates: Vec<String>,
    texture: Option<(Tex, u64)>,
    next_candidate: usize,
    prepared: bool,
    desired: bool,
    last_used: u64,
    pending: Option<(u64, usize, Arc<AtomicBool>)>,
}

impl<Tex> Default for GalleryEntry<Tex> {
    fn default() -> Self {
        Self {
            candidates: Vec::new(),
            texture: None,
            next_candidate: 0,
            prepared: false,
            desired: false,
            last_used: 0,
            pending: None,
        }
    }
}

/// Bounded-work LRU GPU texture cache for covers in lists and galleries.
///
/// Each entry can supply several ordered candidates, allowing a playlist card
/// to fall through to a later track when the first track has no artwork.
/// Already-uploaded textures for off-screen views are retained up to
/// `max_entries` so switching between Home, Albums, Recent, and Playlists
/// renders instantaneously without re-decoding.
pub struct ArtworkGallery<Key, Tex = Rc<Image>> {
    entries: HashMap<Key, GalleryEntry<Tex>>,
    preview: Option<(Tex, u64)>,
    /// Replaced or evicted textures held until the end of the next `prepare`
    /// pass (or `set_active(false)` / `release()`) so synchronous replacement
    /// uploads cannot reuse a freed `optics_gfx_image*` address on the same
    /// frame (ABA pointer collision in Optics' UI cache).
    retired_textures: Vec<Tex>,
    active: bool,
    texture_size: u32,
    clock: u64,
    max_entries: usize,
    sync_deadline: Option<Instant>,
    sync_uploaded: bool,
}

impl<Key, Tex> Default for ArtworkGallery<Key, Tex> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            preview: None,
            retired_textures: Vec::new(),
            active: false,
            texture_size: GALLERY_ARTWORK_TEXTURE_SIZE,
            clock: 0,
            max_entries: DEFAULT_GALLERY_MAX_ENTRIES,
            sync_deadline: None,
            sync_uploaded: false,
        }
    }
}

impl<Key, Tex> ArtworkGallery<Key, Tex> {
    /// A gallery decoding covers at `size` device pixels (cover cards are
    /// drawn larger than list thumbnails, so they need the extra texels).
    #[must_use]
    pub fn with_texture_size(size: u32) -> Self {
        Self {
            texture_size: size.max(1),
            ..Self::default()
        }
    }

    /// Sets the shared per-frame synchronous CAS decode deadline (`<= 4 ms`
    /// across all galleries in one frame).
    pub const fn set_frame_sync_deadline(&mut self, deadline: Instant) {
        self.sync_deadline = Some(deadline);
    }

    fn within_sync_budget(&self) -> bool {
        self.sync_deadline
            .is_some_and(|deadline| Instant::now() < deadline)
    }

    fn sync_probe_skipped(&self, key: Key, uri: &str) -> bool
    where
        Key: Copy + Eq + Hash,
    {
        self.entries.get(&key).is_some_and(|entry| {
            entry.candidates.len() == 1
                && entry.candidates[0] == uri
                && (entry.prepared || entry.pending.is_some())
        })
    }
}

impl<Key, Tex> ArtworkGallery<Key, Tex>
where
    Key: Copy + Eq + Hash,
{
    /// Reconciles the active artwork requests while retaining loaded textures
    /// for recently viewed pages in an LRU cache.
    ///
    /// Steady-state frames where the requested keys and candidate slices are
    /// unchanged return in O(N) with zero heap allocations.
    pub fn synchronize<'a>(
        &mut self,
        requests: impl IntoIterator<Item = (Key, &'a [String])> + Clone,
    ) {
        let mut count = 0_usize;
        let mut unchanged = true;
        for (key, candidates) in requests.clone() {
            count += 1;
            if self
                .entries
                .get(&key)
                .is_none_or(|entry| !entry.desired || entry.candidates.as_slice() != candidates)
            {
                unchanged = false;
                break;
            }
        }
        let active_count = self.entries.values().filter(|entry| entry.desired).count();
        if unchanged && count == active_count {
            return;
        }

        let worker = artwork_worker();
        self.clock = self.clock.saturating_add(1);
        let now = self.clock;
        for entry in self.entries.values_mut() {
            entry.desired = false;
        }
        for (key, candidates) in requests {
            let entry = self.entries.entry(key).or_default();
            entry.desired = true;
            entry.last_used = now;
            if entry.candidates != candidates {
                entry.candidates = candidates.to_vec();
                if let Some((previous, _)) = entry.texture.take() {
                    self.retired_textures.push(previous);
                }
                entry.next_candidate = 0;
                entry.prepared = false;
                if let Some((id, _, cancel)) = entry.pending.take() {
                    worker.cancel(id, &cancel);
                }
            }
        }
        // Cancel off-screen in-flight decodes and drop empty off-screen entries,
        // while retaining already-uploaded GPU textures for instant back-navigation.
        self.entries.retain(|_, entry| {
            if entry.desired {
                return true;
            }
            if let Some((id, _, cancel)) = entry.pending.take() {
                worker.cancel(id, &cancel);
            }
            entry.texture.is_some()
        });
        self.evict_lru();
    }

    /// Promote the preview without a blank frame. Replacing an existing PNG
    /// reuses its URI, so discard the old hash after cancelling the old read.
    pub(crate) fn commit_preview(&mut self, key: Key, candidates: &[String]) {
        let Some(uri) = candidates.first() else {
            return;
        };
        let entry = self.entries.entry(key).or_default();
        if let Some((id, _, cancel)) = entry.pending.take() {
            artwork_worker().cancel(id, &cancel);
        }
        resolved_hashes()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(uri);
        if let Some((image, _)) = entry.texture.take() {
            self.retired_textures.push(image);
        }
        entry.texture = self.preview.take();
        entry.prepared = entry.texture.is_some();
        entry.candidates = candidates.to_vec();
        entry.next_candidate = 0;
        entry.last_used = self.clock;
    }

    fn evict_lru(&mut self) {
        if self.entries.len() <= self.max_entries {
            return;
        }
        let excess = self.entries.len() - self.max_entries;
        let mut candidates: Vec<(u64, Key)> = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.desired)
            .map(|(&key, entry)| (entry.last_used, key))
            .collect();
        candidates.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in candidates.into_iter().take(excess) {
            if let Some(removed) = self.entries.remove(&key)
                && let Some((previous, _)) = removed.texture
            {
                self.retired_textures.push(previous);
            }
        }
    }

    pub fn set_active(&mut self, active: bool) {
        self.active = active;
        if !active {
            self.retired_textures.clear();
        }
    }

    /// Consumes whether `try_load_cached_sync` uploaded a texture since the
    /// last check (used by the host loop to avoid skipping a frame render when
    /// a Frame-1 cover lands during UI build).
    pub const fn take_sync_uploaded(&mut self) -> bool {
        std::mem::replace(&mut self.sync_uploaded, false)
    }

    #[cfg(test)]
    pub(crate) fn requested_count(&self) -> usize {
        self.entries.values().filter(|entry| entry.desired).count()
    }

    /// Marks every cached cover stale so changed artwork reloads on the next
    /// `prepare` pass while retaining retired GPU handles through the frame
    /// to avoid Optics pointer-ABA reuse.
    pub fn invalidate(&mut self) {
        let worker = artwork_worker();
        for entry in self.entries.values_mut() {
            if let Some((id, _, cancel)) = entry.pending.take() {
                worker.cancel(id, &cancel);
            }
            if let Some((image, _)) = entry.texture.take() {
                self.retired_textures.push(image);
            }
            entry.next_candidate = 0;
            entry.prepared = false;
        }
        self.entries.retain(|_, entry| entry.desired);
        self.sync_uploaded = false;
    }

    /// Drops every cached texture and cancels in-flight decodes.
    ///
    /// Called from Optics' stop hook, before the device is destroyed, so
    /// gallery GPU memory returns inside `portico_app_run` (optics ADR-0045)
    /// rather than relying on the record closure's late drop.
    pub fn release(&mut self) {
        let worker = artwork_worker();
        for entry in self.entries.values_mut() {
            if let Some((id, _, cancel)) = entry.pending.take() {
                worker.cancel(id, &cancel);
            }
            entry.texture = None;
            entry.prepared = false;
            entry.next_candidate = 0;
        }
        self.entries.clear();
        self.preview = None;
        self.retired_textures.clear();
        self.sync_uploaded = false;
    }
}

impl<Key> ArtworkGallery<Key, Rc<Image>>
where
    Key: Copy + Eq + Hash,
{
    // Keep the dialog image alive through submission and release it with the device.
    pub(crate) fn preview(
        &mut self,
        device: &Device,
        pixels: &image::RgbaImage,
    ) -> Option<ArtworkTexture> {
        if self.preview.is_none() {
            let image = Image::from_bytes(
                device,
                pixels.width(),
                pixels.height(),
                Format::Rgba8Srgb,
                pixels,
            )
            .ok()?;
            self.preview = Some((Rc::new(image), next_texture_revision()));
        }
        let (image, revision) = self.preview.as_ref()?;
        Some(ArtworkTexture {
            image: Rc::clone(image),
            revision: *revision,
        })
    }

    pub(crate) fn clear_preview(&mut self) {
        if let Some((image, _)) = self.preview.take() {
            self.retired_textures.push(image);
        }
    }

    #[must_use]
    pub fn texture(&self, key: Key) -> Option<ArtworkTexture> {
        self.entries
            .get(&key)
            .and_then(|entry| entry.texture.as_ref())
            .map(|(image, revision)| ArtworkTexture {
                image: Rc::clone(image),
                revision: *revision,
            })
    }

    /// Lazy Frame-1 CAS fast path: if `key` is not yet in the LRU texture
    /// cache and the per-frame synchronous budget (`<= 4 ms`) has room, tries
    /// to decode its cached 384px JPEG directly from `$XDG_CACHE_HOME` and
    /// upload to the GPU immediately so the cover renders on Frame 1 with zero
    /// blank placeholder flash. Returns `None` on CAS miss or budget overflow,
    /// leaving the async worker pool to load it in the background.
    pub fn try_load_cached_sync(
        &mut self,
        key: Key,
        uri: &str,
        device: &Device,
    ) -> Option<ArtworkTexture> {
        if let Some(existing) = self.texture(key) {
            return Some(existing);
        }
        // Never re-query SQLite/disk every frame for an entry already known to
        // have no cover (`prepared`) or already decoding asynchronously.
        if self.sync_probe_skipped(key, uri) || !self.within_sync_budget() {
            return None;
        }
        let (width, height, pixels) = try_decode_cas_sync(uri, self.texture_size)?;
        let image =
            Rc::new(Image::from_bytes(device, width, height, Format::Rgba8Srgb, &pixels).ok()?);
        let revision = next_texture_revision();
        let handle = ArtworkTexture {
            image: Rc::clone(&image),
            revision,
        };
        self.clock = self.clock.saturating_add(1);
        let entry = self.entries.entry(key).or_default();
        entry.candidates = vec![uri.to_owned()];
        if let Some((previous, _)) = entry.texture.replace((image, revision)) {
            self.retired_textures.push(previous);
        }
        entry.next_candidate = 1;
        entry.prepared = true;
        entry.desired = true;
        entry.last_used = self.clock;
        self.sync_uploaded = true;
        if let Some((id, _, cancel)) = entry.pending.take() {
            artwork_worker().cancel(id, &cancel);
        }
        self.evict_lru();
        Some(handle)
    }

    /// Uploads finished decodes and submits new background decodes, both
    /// bounded per record callback so a large collection opening cannot
    /// monopolize a frame.
    ///
    /// Returns `true` when at least one texture was uploaded this frame.
    pub fn prepare(&mut self, device: &Device) -> bool {
        if !self.active {
            self.retired_textures.clear();
            return false;
        }
        let worker = artwork_worker();
        let sync_deadline = self
            .sync_deadline
            .unwrap_or_else(|| Instant::now() + SYNC_CAS_FRAME_BUDGET);
        let mut steps = 0;
        let mut uploaded = false;
        for entry in self.entries.values_mut().filter(|entry| entry.desired) {
            if steps == GALLERY_LOOKUPS_PER_FRAME {
                break;
            }
            let Some((id, candidate_index, _)) = entry.pending else {
                continue;
            };
            let Some(decoded) = worker.take(id) else {
                continue;
            };
            entry.pending = None;
            let next = decoded.and_then(|(width, height, pixels)| {
                Image::from_bytes(device, width, height, Format::Rgba8Srgb, &pixels)
                    .ok()
                    .map(|image| (Rc::new(image), next_texture_revision()))
            });
            if let Some((previous, _)) = std::mem::replace(&mut entry.texture, next) {
                self.retired_textures.push(previous);
            }
            if entry.texture.is_some() {
                uploaded = true;
            }
            entry.next_candidate = candidate_index + 1;
            entry.prepared =
                entry.texture.is_some() || entry.next_candidate == entry.candidates.len();
            steps += 1;
        }
        for entry in self
            .entries
            .values_mut()
            .filter(|entry| entry.desired && !entry.prepared && entry.pending.is_none())
        {
            if steps == GALLERY_LOOKUPS_PER_FRAME {
                break;
            }
            let Some(uri) = entry.candidates.get(entry.next_candidate) else {
                entry.prepared = true;
                continue;
            };
            if Instant::now() < sync_deadline
                && let Some((width, height, pixels)) = try_decode_cas_sync(uri, self.texture_size)
                && let Ok(image) =
                    Image::from_bytes(device, width, height, Format::Rgba8Srgb, &pixels)
            {
                if let Some((previous, _)) = entry
                    .texture
                    .replace((Rc::new(image), next_texture_revision()))
                {
                    self.retired_textures.push(previous);
                }
                entry.next_candidate += 1;
                entry.prepared = true;
                uploaded = true;
                steps += 1;
                continue;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let id = worker.submit(uri, self.texture_size, Arc::clone(&cancel));
            entry.pending = Some((id, entry.next_candidate, cancel));
            steps += 1;
        }
        let more_to_submit = self
            .entries
            .values()
            .any(|entry| entry.desired && !entry.prepared && entry.pending.is_none());
        if uploaded || more_to_submit {
            Application::request_frame();
        }
        self.retired_textures.clear();
        uploaded
    }
}

pub(crate) fn prepare_playlist_cover(
    path: &std::path::Path,
) -> Option<(image::RgbaImage, Vec<u8>)> {
    let bytes = wavora_media::read_artwork_bytes(path)?;
    let (w, h, pixels) = decode_artwork(&bytes, 768)?;
    let image = image::RgbaImage::from_raw(w, h, pixels)?;
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some((image, png.into_inner()))
}

fn decode_artwork(encoded: &[u8], size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let decoded = wavora_media::decode_square_artwork(encoded)?;
    // Fast path: square thumbnails from the CAS disk cache (<= 384px) upload
    // straight to the GPU without a CPU resize pass; the GPU sampler handles
    // downscaling to 256/320/384px at zero CPU cost.
    let max_direct = size.max(THUMBNAIL_MAX_EDGE);
    let cover = if decoded.width() <= max_direct {
        decoded
    } else {
        decoded.resize_exact(size, size, FilterType::Triangle)
    };
    let rgba = cover.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((width, height, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, RgbaImage};
    use std::time::{Duration, Instant};

    #[test]
    fn playlist_cover_replacement_keeps_the_preview_at_the_same_uri() {
        let mut gallery = ArtworkGallery::<u64, u32>::default();
        let root = tempfile::tempdir().unwrap();
        let uri = wavora_media::path_to_file_uri(&root.path().join("cover.png"));
        let candidates = std::slice::from_ref(&uri);
        gallery.synchronize([(1, candidates)]);
        gallery.entries.get_mut(&1).unwrap().texture = Some((1, 1));
        resolved_hashes()
            .lock()
            .unwrap()
            .insert(uri.clone(), [1; 32]);
        gallery.preview = Some((2, 2));
        gallery.commit_preview(1, candidates);
        gallery.synchronize([(1, candidates)]);
        assert_eq!(gallery.entries[&1].texture, Some((2, 2)));
        assert_eq!(gallery.retired_textures, [1]);
        assert!(!resolved_hashes().lock().unwrap().contains_key(&uri));
    }

    #[test]
    fn decoded_artwork_is_square_and_bounded() {
        let source = DynamicImage::ImageRgba8(RgbaImage::new(640, 320));
        let mut encoded = Cursor::new(Vec::new());
        source
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("encode png");
        let (width, height, pixels) =
            decode_artwork(encoded.get_ref(), ARTWORK_TEXTURE_SIZE).expect("decode artwork");
        assert_eq!(
            (width, height),
            (ARTWORK_TEXTURE_SIZE, ARTWORK_TEXTURE_SIZE)
        );
        assert_eq!(pixels.len(), (width * height * 4) as usize);
    }

    #[test]
    fn decode_artwork_skips_cpu_resize_for_square_cached_thumbnails() {
        let source =
            DynamicImage::ImageRgba8(RgbaImage::new(THUMBNAIL_MAX_EDGE, THUMBNAIL_MAX_EDGE));
        let mut encoded = Cursor::new(Vec::new());
        source
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("encode png");
        // Requesting 256px for a 384x384 square CAS thumbnail uploads 384x384 directly
        // so the GPU sampler scales it at zero CPU cost.
        let (width, height, pixels) =
            decode_artwork(encoded.get_ref(), GALLERY_ARTWORK_TEXTURE_SIZE).expect("decode");
        assert_eq!((width, height), (THUMBNAIL_MAX_EDGE, THUMBNAIL_MAX_EDGE));
        assert_eq!(pixels.len(), (width * height * 4) as usize);
    }

    #[test]
    fn gallery_retains_loaded_textures_across_view_switches_and_evicts_lru() {
        let mut gallery: ArtworkGallery<u64, ()> = ArtworkGallery {
            max_entries: 3,
            ..ArtworkGallery::default()
        };
        let a = [String::from("file:///a.flac")];
        let b = [String::from("file:///b.flac")];
        let c = [String::from("file:///c.flac")];
        let d = [String::from("file:///d.flac")];

        // View 1 (Home): requests A (loaded) and B (still unloaded).
        gallery.synchronize([(1, a.as_slice()), (2, b.as_slice())]);
        gallery.entries.get_mut(&1).expect("entry 1").texture = Some(((), 1));
        let cancel_b = Arc::new(AtomicBool::new(false));
        gallery.entries.get_mut(&2).expect("entry 2").pending =
            Some((999, 0, Arc::clone(&cancel_b)));

        // View 2 (Songs — empty request set): A stays cached, B's pending decode
        // is cancelled and empty entry B is dropped.
        gallery.synchronize(std::iter::empty::<(u64, &[String])>());
        assert!(cancel_b.load(Ordering::Relaxed));
        assert!(gallery.entries.contains_key(&1));
        assert!(!gallery.entries.contains_key(&2));

        // View 3 (Albums): requests C and D (both loaded). Total entries = 3 (A, C, D).
        gallery.synchronize([(3, c.as_slice()), (4, d.as_slice())]);
        gallery.entries.get_mut(&3).expect("entry 3").texture = Some(((), 2));
        gallery.entries.get_mut(&4).expect("entry 4").texture = Some(((), 3));
        assert_eq!(gallery.entries.len(), 3);
        assert!(gallery.entries.contains_key(&1));

        // View 4: requests B again -> total would be 4 > max_entries(3), so oldest
        // off-screen entry A (clock=1) is evicted while C, D (clock=3) and active B stay.
        gallery.synchronize([(2, b.as_slice())]);
        assert_eq!(gallery.entries.len(), 3);
        assert!(
            !gallery.entries.contains_key(&1),
            "oldest LRU entry must be evicted"
        );
        assert!(gallery.entries.contains_key(&2));
        assert!(gallery.entries.contains_key(&3));
        assert!(gallery.entries.contains_key(&4));
        // Evicted texture from A is retired until the next prepare/release pass.
        assert_eq!(gallery.retired_textures.len(), 1);
        gallery.set_active(false);
        assert_eq!(gallery.retired_textures.len(), 0);

        // Entries already marked `prepared` (e.g. cover-less album) or with an
        // in-flight async job must skip synchronous SQLite/CAS probes on later frames.
        gallery.entries.get_mut(&2).expect("entry 2").prepared = true;
        assert!(gallery.sync_probe_skipped(2, "file:///b.flac"));
        assert!(!gallery.sync_probe_skipped(2, "file:///other.flac"));
    }

    #[test]
    fn gallery_defers_dropping_replaced_textures_until_prepare_or_release() {
        let mut gallery: ArtworkGallery<u64, Box<u64>> = ArtworkGallery::default();
        let a = [String::from("file:///a.flac")];
        let b = [String::from("file:///b.flac")];

        gallery.synchronize([(1, a.as_slice())]);
        let old = Box::new(1_u64);
        let old_ptr = (&raw const *old) as usize;
        gallery.entries.get_mut(&1).expect("entry 1").texture = Some((old, 1));

        // Changing the candidate URI for key 1 must retire the previous texture
        // instead of dropping it immediately, preventing allocator address reuse
        // when the replacement texture is allocated in the same frame.
        gallery.synchronize([(1, b.as_slice())]);
        assert!(gallery.entries.get(&1).expect("entry 1").texture.is_none());
        assert_eq!(gallery.retired_textures.len(), 1);
        let replacement = Box::new(2_u64);
        let replacement_ptr = (&raw const *replacement) as usize;
        assert_ne!(
            replacement_ptr, old_ptr,
            "replacement allocation must not reuse the retired texture address"
        );

        gallery.release();
        assert_eq!(gallery.retired_textures.len(), 0);
    }

    #[test]
    fn artwork_cache_sync_replacement_avoids_address_reuse_and_bumps_revision() {
        let mut cache: ArtworkCache<Box<[u8; 64]>> = ArtworkCache::default();
        let sync_decode = |_uri: &str, _size: u32| Some((1, 1, vec![0, 0, 0, 255]));
        let upload = |_w: u32, _h: u32, pixels: &[u8]| Some(Box::new([pixels[0]; 64]));

        cache.select_uri(Some("file:///track-a.flac"));
        assert!(cache.prepare_with(upload, sync_decode));
        let (first_ptr, first_rev) = cache
            .texture
            .as_ref()
            .map(|(tex, rev)| ((&raw const **tex) as usize, *rev))
            .expect("first texture");

        // Steady-state prepare must report no change and keep the same revision.
        assert!(!cache.prepare_with(upload, sync_decode));
        assert_eq!(cache.texture.as_ref().map(|(_, rev)| *rev), Some(first_rev));

        // Switching to a new cached track must allocate the replacement while
        // the previous texture is still alive (preventing LIFO allocator ABA)
        // and assign a strictly newer monotonic revision.
        cache.select_uri(Some("file:///track-b.flac"));
        assert!(cache.prepare_with(upload, sync_decode));
        let (second_ptr, second_rev) = cache
            .texture
            .as_ref()
            .map(|(tex, rev)| ((&raw const **tex) as usize, *rev))
            .expect("second texture");
        assert_ne!(
            second_ptr, first_ptr,
            "synchronous replacement must not reuse the previous texture address"
        );
        assert!(
            second_rev > first_rev,
            "replacement must receive a strictly newer revision"
        );

        // Clearing selection drops the texture and reports a change once.
        cache.select_uri(None);
        assert!(cache.prepare_with(upload, sync_decode));
        assert!(cache.texture.is_none());
        assert!(!cache.prepare_with(upload, sync_decode));
    }

    #[test]
    fn invalidate_retires_textures_and_reloads_on_next_prepare() {
        let mut cache: ArtworkCache<Box<[u8; 64]>> = ArtworkCache::default();
        let sync_decode = |_uri: &str, _size: u32| Some((1, 1, vec![7, 7, 7, 255]));
        let upload = |_w: u32, _h: u32, pixels: &[u8]| Some(Box::new([pixels[0]; 64]));
        cache.select_uri(Some("file:///track-a.flac"));
        assert!(cache.prepare_with(upload, sync_decode));
        let (first_ptr, first_rev) = cache
            .texture
            .as_ref()
            .map(|(tex, rev)| ((&raw const **tex) as usize, *rev))
            .expect("initial texture");

        cache.invalidate();
        assert!(cache.prepare_with(upload, sync_decode));
        let (second_ptr, second_rev) = cache
            .texture
            .as_ref()
            .map(|(tex, rev)| ((&raw const **tex) as usize, *rev))
            .expect("reloaded texture");
        assert_ne!(second_ptr, first_ptr);
        assert!(second_rev > first_rev);

        let mut gallery: ArtworkGallery<u64, Box<u64>> = ArtworkGallery::default();
        let a = [String::from("file:///a.flac")];
        let b = [String::from("file:///b.flac")];
        gallery.synchronize([(1, a.as_slice()), (2, b.as_slice())]);
        gallery.entries.get_mut(&1).unwrap().texture = Some((Box::new(1), 1));
        gallery.entries.get_mut(&1).unwrap().prepared = true;
        gallery.entries.get_mut(&2).unwrap().texture = Some((Box::new(2), 2));
        gallery.entries.get_mut(&2).unwrap().prepared = true;
        // Move entry 2 off-screen (kept in LRU) while entry 1 stays visible.
        gallery.synchronize([(1, a.as_slice())]);
        assert!(gallery.entries.contains_key(&2));

        gallery.invalidate();
        assert!(!gallery.entries.contains_key(&2));
        let visible = gallery.entries.get(&1).expect("visible entry retained");
        assert!(visible.texture.is_none());
        assert!(!visible.prepared);
        assert_eq!(gallery.retired_textures.len(), 2);
        gallery.release();
    }

    #[test]
    fn artwork_worker_decodes_submitted_image_in_background() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("cover.png");
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(48, 48, image::Rgba([9, 8, 7, 255])))
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("encode png");
        std::fs::write(&path, encoded.into_inner()).expect("write png fixture");
        let uri = wavora_media::path_to_file_uri(&path);
        let cancel = Arc::new(AtomicBool::new(false));
        let id = artwork_worker().submit(&uri, 64, cancel);
        let deadline = Instant::now() + Duration::from_secs(5);
        let decoded = loop {
            if let Some(decoded) = artwork_worker().take(id) {
                break decoded;
            }
            assert!(Instant::now() < deadline, "worker never finished the job");
            std::thread::sleep(Duration::from_millis(5));
        };
        let (width, height, pixels) = decoded.expect("decode fixture");
        assert_eq!((width, height), (48, 48));
        assert_eq!(pixels.len(), 48 * 48 * 4);
        assert_eq!(&pixels[0..4], &[9, 8, 7, 255]);
    }

    /// A cancellation racing with the worker's insert must not park the
    /// decoded bitmap in the shared map. The insert re-checks the flag under
    /// the map lock, and `cancel` removes any parked result, so a rapid
    /// submit/cancel churn cannot grow memory: whatever order the two sides
    /// execute in, the id ends up either never inserted or reclaimed.
    #[test]
    fn cancelled_jobs_never_park_decoded_pixels() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("cover.png");
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(48, 48, image::Rgba([1, 2, 3, 255])))
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("encode png");
        std::fs::write(&path, encoded.into_inner()).expect("write png fixture");
        let uri = wavora_media::path_to_file_uri(&path);

        // Hammer submit/cancel through the same window a fast track switch or
        // gallery scroll produces: cancel right after submit, sometimes before
        // the worker even starts, sometimes while it holds the map lock.
        let worker = artwork_worker();
        for _ in 0..64 {
            let cancel = Arc::new(AtomicBool::new(false));
            let id = worker.submit(&uri, 64, Arc::clone(&cancel));
            worker.cancel(id, &cancel);
        }
        // Give the worker a chance to drain the queue and finish any in-flight
        // decode; every job was cancelled, so nothing may remain parked.
        std::thread::sleep(Duration::from_millis(200));
        let parked = worker.completed_snapshot();
        assert!(
            parked.is_empty(),
            "cancelled jobs parked decoded pixels: {parked:?}"
        );

        // A completed, non-cancelled job is still retrievable.
        let cancel = Arc::new(AtomicBool::new(false));
        let id = worker.submit(&uri, 64, Arc::clone(&cancel));
        let deadline = Instant::now() + Duration::from_secs(5);
        let decoded = loop {
            if let Some(decoded) = worker.take(id) {
                break decoded;
            }
            assert!(Instant::now() < deadline, "worker never finished the job");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(decoded.is_some(), "uncancelled job lost its decode");
    }

    #[test]
    fn artwork_worker_uses_catalog_fast_path() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let db_path = root.join("catalog.db");
        let cache_dir = root.join("artwork-cache");

        let mut catalog = wavora_library::Catalog::open(&db_path).expect("open catalog");
        let cache = ArtworkDiskCache::new(&cache_dir);
        configure_artwork_store(&db_path, &cache_dir);

        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([42, 84, 126]));
        let mut png_bytes = Cursor::new(Vec::new());
        img.write_to(&mut png_bytes, ImageFormat::Png)
            .expect("encode png");
        let hash = cache
            .ensure_cached(png_bytes.get_ref())
            .expect("populate disk cache");

        let path = root.join("unavailable.flac");
        let uri = wavora_media::path_to_file_uri(&path);
        let scanned = wavora_media::ScannedTrack {
            track: wavora_domain::Track {
                id: wavora_domain::TrackId::new(),
                uri: uri.clone(),
                title: "Fast Track".to_string(),
                artist: "Fast Artist".to_string(),
                album: "Fast Album".to_string(),
                duration_ms: 120_000,
                codec: "FLAC".to_string(),
                favorite: false,
                available: true,
                artwork_hash: Some(hash),
            },
            path,
            file: wavora_media::FileIdentity {
                device: Some(1),
                inode: Some(1),
                size_bytes: 1_000,
                modified_ns: 1,
            },
            audio_signature: [7_u8; 32],
            acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(1, Vec::new()),
        };
        catalog.reconcile(&scanned).expect("reconcile");

        // Submit the nonexistent file's URI to worker: only the catalog hash + CAS fast path can resolve it!
        let cancel = Arc::new(AtomicBool::new(false));
        let id = artwork_worker().submit(&uri, 64, cancel);
        let deadline = Instant::now() + Duration::from_secs(5);
        let decoded = loop {
            if let Some(decoded) = artwork_worker().take(id) {
                break decoded;
            }
            assert!(
                Instant::now() < deadline,
                "worker never returned fast-path decode"
            );
            std::thread::sleep(Duration::from_millis(5));
        };

        let (width, height, pixels) = decoded.expect("fast-path decode succeeded");
        assert_eq!((width, height), (64, 64));
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_eq!(&pixels[0..3], &[42, 84, 126]);

        // Corrupt the cached JPEG on disk and point a real audio/sidecar pair at
        // the same hash; the worker must evict the corrupt file and self-heal.
        let corrupt_path = cache.path_for(&hash);
        std::fs::write(&corrupt_path, b"not-a-valid-jpeg").expect("corrupt cache file");
        let audio_dir = root.join("heal-album");
        std::fs::create_dir_all(&audio_dir).expect("audio dir");
        let audio_path = audio_dir.join("song.flac");
        std::fs::write(&audio_path, b"stub").expect("stub audio");
        std::fs::write(audio_dir.join("cover.png"), png_bytes.get_ref()).expect("sidecar cover");
        let heal_uri = wavora_media::path_to_file_uri(&audio_path);
        let mut heal_scanned = scanned;
        heal_scanned.track.id = wavora_domain::TrackId::new();
        heal_scanned.track.uri = heal_uri.clone();
        heal_scanned.path = audio_path;
        heal_scanned.file.inode = Some(2);
        heal_scanned.audio_signature = [8_u8; 32];
        catalog.reconcile(&heal_scanned).expect("reconcile heal");

        let cancel = Arc::new(AtomicBool::new(false));
        let id = artwork_worker().submit(&heal_uri, 64, cancel);
        let deadline = Instant::now() + Duration::from_secs(5);
        let healed = loop {
            if let Some(decoded) = artwork_worker().take(id) {
                break decoded;
            }
            assert!(Instant::now() < deadline, "self-heal decode timed out");
            std::thread::sleep(Duration::from_millis(5));
        };
        let (hw, hh, hpixels) = healed.expect("self-heal decode succeeded");
        assert_eq!((hw, hh), (64, 64));
        assert_eq!(&hpixels[0..3], &[42, 84, 126]);
        // Cache file on disk must now be valid JPEG bytes again.
        let repaired = cache.read(&hash).expect("repaired cache bytes");
        assert!(image::load_from_memory(&repaired).is_ok());

        drop(catalog);
    }
}
