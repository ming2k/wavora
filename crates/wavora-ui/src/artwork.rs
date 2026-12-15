use image::imageops::FilterType;
use image::{ImageReader, Limits};
use optics_gfx::{Device, Format, Image};
use optics_window::request_animation_frame;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::hash::Hash;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use wavora_library::CatalogReader;
use wavora_media::load_artwork;

static CATALOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Configures the persistent catalog path for artwork thumbnail fast-path queries.
pub fn configure_artwork_catalog(path: impl Into<PathBuf>) {
    let _ = CATALOG_PATH.set(path.into());
}

const ARTWORK_TEXTURE_SIZE: u32 = 320;
const GALLERY_ARTWORK_TEXTURE_SIZE: u32 = 256;
/// Combined upload + submit budget per gallery paint; keeps one frame from
/// monopolizing the GPU or the decode queue when a large collection opens.
const GALLERY_LOOKUPS_PER_FRAME: usize = 8;
const MAX_DECODE_DIMENSION: u32 = 8_192;
const MAX_DECODE_ALLOCATION: u64 = 96 * 1024 * 1024;

/// Background artwork decode worker.
///
/// Cover discovery plus JPEG/PNG decode plus the Lanczos3 resize cost tens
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
    submit: std::sync::mpsc::Sender<ArtworkJob>,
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
        let (submit, receive) = std::sync::mpsc::channel::<ArtworkJob>();
        let completed = Arc::new(Mutex::new(HashMap::new()));
        let sink = Arc::clone(&completed);
        std::thread::Builder::new()
            .name("wavora-artwork".to_owned())
            .spawn(move || {
                let mut catalog_reader: Option<CatalogReader> = None;
                while let Ok(job) = receive.recv() {
                    if catalog_reader.is_none()
                        && let Some(path) = CATALOG_PATH.get()
                    {
                        catalog_reader = CatalogReader::open(path).ok();
                    }
                    let decoded = if let Some(reader) = catalog_reader.as_ref()
                        && let Ok(Some(thumbnail)) = reader.artwork_by_uri(&job.uri)
                    {
                        decode_artwork(&thumbnail.data, job.size)
                    } else {
                        load_artwork(&job.uri)
                            .and_then(|artwork| decode_artwork(&artwork.bytes, job.size))
                    };
                    // Re-check the flag while holding the map lock so the
                    // insert and `ArtworkWorker::cancel` are serialized:
                    // either cancel observes our insert and reclaims it, or
                    // we observe the flag and drop the pixels. Checking
                    // before taking the lock would leave a window where a
                    // mid-decode cancellation parks the bitmap forever.
                    if !job.cancel.load(Ordering::Relaxed) {
                        let mut sink = sink
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if job.cancel.load(Ordering::Relaxed) {
                            continue;
                        }
                        sink.insert(job.id, decoded);
                    }
                }
            })
            .expect("spawn artwork worker");
        ArtworkWorker {
            submit,
            completed,
            next_id: AtomicU64::new(1),
        }
    })
}

/// Bridges cover discovery in the record callback with the next UI frame.
/// A failed lookup is cached for the current URI so missing artwork never
/// causes per-frame filesystem or metadata work.
pub struct ArtworkCache {
    desired_uri: Option<String>,
    loaded_uri: Option<String>,
    texture: Option<Image>,
    dirty: bool,
    pending: Option<(u64, String, Arc<AtomicBool>)>,
}

impl Default for ArtworkCache {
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

impl ArtworkCache {
    /// Selects the current track and returns its live gfx texture, if ready.
    pub fn select(&mut self, uri: Option<&str>) -> Option<*mut c_void> {
        if self.desired_uri.as_deref() != uri {
            self.desired_uri = uri.map(str::to_owned);
            self.dirty = true;
        }
        (self.loaded_uri == self.desired_uri)
            .then_some(self.texture.as_ref())
            .flatten()
            .map(|image| image.as_raw().cast())
    }

    /// Returns the prepared current texture without changing the selection.
    #[must_use]
    pub fn texture(&self) -> Option<*mut c_void> {
        (self.loaded_uri == self.desired_uri)
            .then_some(self.texture.as_ref())
            .flatten()
            .map(|image| image.as_raw().cast())
    }

    /// Picks up the finished decode and uploads it, and queues a background
    /// decode when the selection changed. All expensive work (metadata probe,
    /// image decode, resize) happens on the artwork worker thread.
    #[allow(unsafe_code)]
    pub fn prepare(&mut self, device: &Device) {
        let worker = artwork_worker();
        if let Some((id, uri, cancel)) = self.pending.take() {
            match worker.take(id) {
                Some(decoded) => {
                    if self.desired_uri.as_deref() == Some(uri.as_str())
                        && let Some((width, height, pixels)) = decoded
                    {
                        self.texture =
                            Image::from_bytes(device, width, height, Format::Rgba8Srgb, &pixels)
                                .ok();
                        if self.texture.is_some() {
                            request_animation_frame();
                        }
                    }
                }
                None => self.pending = Some((id, uri, cancel)),
            }
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.texture = None;
        self.loaded_uri = self.desired_uri.clone();
        if let Some((id, _, cancel)) = self.pending.take() {
            worker.cancel(id, &cancel);
        }
        let Some(uri) = self.desired_uri.as_deref() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let id = worker.submit(uri, ARTWORK_TEXTURE_SIZE, Arc::clone(&cancel));
        self.pending = Some((id, uri.to_owned(), cancel));
        if self.pending.is_some() {
            request_animation_frame();
        }
    }

    /// Whether an artwork decode job or dirty state is currently awaiting processing.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.is_some() || self.dirty
    }

    /// Drops the texture and cancels any in-flight decode.
    ///
    /// Called from Optics' stop hook, before the device is destroyed, so the
    /// GPU memory returns inside `optics_app_run` (optics ADR-0045) rather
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

#[derive(Default)]
struct GalleryEntry {
    candidates: Vec<String>,
    texture: Option<Image>,
    next_candidate: usize,
    prepared: bool,
    pending: Option<(u64, usize, Arc<AtomicBool>)>,
}

/// Bounded-work texture cache for covers in lists and galleries.
///
/// Each entry can supply several ordered candidates, allowing a playlist card
/// to fall through to a later track when the first track has no artwork.
pub struct ArtworkGallery<Key> {
    entries: HashMap<Key, GalleryEntry>,
    active: bool,
    texture_size: u32,
}

impl<Key> Default for ArtworkGallery<Key> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            active: false,
            texture_size: GALLERY_ARTWORK_TEXTURE_SIZE,
        }
    }
}

impl<Key> ArtworkGallery<Key> {
    /// A gallery decoding covers at `size` device pixels (cover cards are
    /// drawn larger than list thumbnails, so they need the extra texels).
    #[must_use]
    pub fn with_texture_size(size: u32) -> Self {
        Self {
            texture_size: size.max(1),
            ..Self::default()
        }
    }
}

impl<Key> ArtworkGallery<Key>
where
    Key: Copy + Eq + Hash,
{
    /// Reconciles the active artwork requests and caches failed lookups.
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
                .is_none_or(|entry| entry.candidates.as_slice() != candidates)
            {
                unchanged = false;
                break;
            }
        }
        if unchanged && count == self.entries.len() {
            return;
        }

        let worker = artwork_worker();
        let requests = requests.into_iter().collect::<Vec<_>>();
        let desired = requests.iter().map(|(key, _)| *key).collect::<HashSet<_>>();
        self.entries.retain(|key, entry| {
            let keep = desired.contains(key);
            if !keep && let Some((id, _, cancel)) = entry.pending.take() {
                worker.cancel(id, &cancel);
            }
            keep
        });
        for (key, candidates) in requests {
            let entry = self.entries.entry(key).or_default();
            if entry.candidates != candidates {
                entry.candidates = candidates.to_vec();
                entry.texture = None;
                entry.next_candidate = 0;
                entry.prepared = false;
                if let Some((id, _, cancel)) = entry.pending.take() {
                    worker.cancel(id, &cancel);
                }
            }
        }
    }

    pub const fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.active
            && self.entries.values().any(|entry| {
                entry.pending.is_some() || (!entry.prepared && entry.texture.is_none())
            })
    }

    #[must_use]
    pub fn texture(&self, key: Key) -> Option<*mut c_void> {
        self.entries
            .get(&key)
            .and_then(|entry| entry.texture.as_ref())
            .map(|image| image.as_raw().cast())
    }

    /// Uploads finished decodes and submits new background decodes, both
    /// bounded per record callback so a large collection opening cannot
    /// monopolize a frame.
    #[allow(unsafe_code)]
    pub fn prepare(&mut self, device: &Device) {
        if !self.active {
            return;
        }
        let worker = artwork_worker();
        let mut steps = 0;
        for entry in self.entries.values_mut() {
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
            entry.texture = decoded.and_then(|(width, height, pixels)| {
                Image::from_bytes(device, width, height, Format::Rgba8Srgb, &pixels).ok()
            });
            entry.next_candidate = candidate_index + 1;
            entry.prepared =
                entry.texture.is_some() || entry.next_candidate == entry.candidates.len();
            steps += 1;
        }
        for entry in self
            .entries
            .values_mut()
            .filter(|entry| !entry.prepared && entry.pending.is_none())
        {
            if steps == GALLERY_LOOKUPS_PER_FRAME {
                break;
            }
            let Some(uri) = entry.candidates.get(entry.next_candidate) else {
                entry.prepared = true;
                continue;
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let id = worker.submit(uri, self.texture_size, Arc::clone(&cancel));
            entry.pending = Some((id, entry.next_candidate, cancel));
            steps += 1;
        }
        if steps > 0 || self.entries.values().any(|entry| entry.pending.is_some()) {
            request_animation_frame();
        }
    }

    /// Drops every cached texture and cancels in-flight decodes.
    ///
    /// Called from Optics' stop hook, before the device is destroyed, so
    /// gallery GPU memory returns inside `optics_app_run` (optics ADR-0045)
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
    }
}

fn decode_artwork(encoded: &[u8], size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let mut reader = ImageReader::new(Cursor::new(encoded))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOCATION);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let cover = if decoded.width() == size && decoded.height() == size {
        decoded
    } else {
        decoded.resize_to_fill(size, size, FilterType::Lanczos3)
    };
    let rgba = cover.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some((width, height, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, RgbaImage};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    fn artwork_worker_decodes_submitted_image_in_background() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("wavora-artwork-job-{unique}.png"));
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
        let _ = std::fs::remove_file(path);
        let (width, height, pixels) = decoded.expect("decode fixture");
        assert_eq!((width, height), (64, 64));
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_eq!(&pixels[0..4], &[9, 8, 7, 255]);
    }

    /// A cancellation racing with the worker's insert must not park the
    /// decoded bitmap in the shared map. The insert re-checks the flag under
    /// the map lock, and `cancel` removes any parked result, so a rapid
    /// submit/cancel churn cannot grow memory: whatever order the two sides
    /// execute in, the id ends up either never inserted or reclaimed.
    #[test]
    fn cancelled_jobs_never_park_decoded_pixels() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("wavora-artwork-cancel-{unique}.png"));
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
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn artwork_worker_uses_catalog_fast_path() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("wavora-ui-artwork-fastpath-{unique}"));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::create_dir_all(&root);
        let db_path = root.join("catalog.db");

        let mut catalog = wavora_library::Catalog::open(&db_path).expect("open catalog");
        configure_artwork_catalog(&db_path);

        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([42, 84, 126]));
        let mut jpeg_bytes = Cursor::new(Vec::new());
        img.write_to(&mut jpeg_bytes, ImageFormat::Jpeg)
            .expect("encode jpeg");
        let jpeg_raw = jpeg_bytes.into_inner();
        let hash = wavora_media::artwork_hash(&jpeg_raw);

        let thumbnail = wavora_domain::ArtworkThumbnail {
            hash,
            mime_type: "image/jpeg".to_string(),
            width: 64,
            height: 64,
            data: jpeg_raw.into_boxed_slice(),
        };

        let uri = format!("file:///nonexistent/audio_{unique}.flac");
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
            path: PathBuf::from(format!("/nonexistent/audio_{unique}.flac")),
            file: wavora_media::FileIdentity {
                device: Some(1),
                inode: Some(unique as u64),
                size_bytes: 1_000,
                modified_ns: 1,
            },
            audio_signature: [7_u8; 32],
            acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(1, Vec::new()),
            artwork: Some(thumbnail),
        };
        catalog.reconcile(&scanned).expect("reconcile");

        // Submit the nonexistent file's URI to worker: only the SQLite fast path can resolve it!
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
        // The decoded pixel matches the encoded RGB
        assert_eq!(&pixels[0..3], &[42, 84, 126]);

        drop(catalog);
        let _ = std::fs::remove_dir_all(&root);
    }
}
