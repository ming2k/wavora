use crate::file_uri_to_path;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageReader, Limits};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardVisualKey, Visual};
use symphonia::core::probe::Hint;

const MAX_ARTWORK_BYTES: u64 = 24 * 1024 * 1024;
const ARTWORK_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];
/// Maximum edge length for square CAS cover thumbnails.
///
/// Covers all UI surfaces (`256px` list/queue, `320px` player, `384px` album
/// cards) without upscaling and lets the UI upload decoded pixels directly to
/// the GPU without a runtime CPU resize pass.
pub const THUMBNAIL_MAX_EDGE: u32 = 384;
const THUMBNAIL_JPEG_QUALITY: u8 = 85;
const MAX_DECODE_DIMENSION: u32 = 8_192;
const MAX_DECODE_ALLOCATION: u64 = 96 * 1024 * 1024;
static TEMP_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Encoded cover artwork discovered for one local audio file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkData {
    pub media_type: Option<String>,
    pub bytes: Box<[u8]>,
}

/// Content hash of raw encoded artwork bytes, used to deduplicate cover
/// thumbnails across tracks and albums before image decoding.
#[must_use]
pub fn artwork_hash(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

/// Content-addressed disk cache for derived cover thumbnails.
///
/// Thumbnails live under `<root>/<ab>/<blake3_hex>.jpg` (256 two-hex-char
/// shard directories) as 384px-bounded JPEG files. Hashing the raw source
/// bytes before decoding lets tracks sharing an album cover skip image
/// decoding and encoding completely.
#[derive(Debug, Clone)]
pub struct ArtworkDiskCache {
    root: PathBuf,
}

impl ArtworkDiskCache {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn path_for(&self, hash: &[u8; 32]) -> PathBuf {
        let hex = encode_hex(hash);
        self.root.join(&hex[0..2]).join(format!("{hex}.jpg"))
    }

    #[must_use]
    pub fn contains(&self, hash: &[u8; 32]) -> bool {
        self.path_for(hash).is_file()
    }

    /// Reads the cached JPEG thumbnail bytes for `hash`, if present on disk.
    #[must_use]
    pub fn read(&self, hash: &[u8; 32]) -> Option<Vec<u8>> {
        fs::read(self.path_for(hash)).ok()
    }

    /// Ensures a 384px JPEG thumbnail exists on disk for `raw_bytes` and
    /// returns the BLAKE3 hash of `raw_bytes`.
    ///
    /// When the target file already exists, returns immediately without
    /// decoding or re-encoding the image.
    #[must_use]
    pub fn ensure_cached(&self, raw_bytes: &[u8]) -> Option<[u8; 32]> {
        if u64::try_from(raw_bytes.len()).ok()? > MAX_ARTWORK_BYTES {
            return None;
        }
        let hash = artwork_hash(raw_bytes);
        let destination = self.path_for(&hash);
        if destination.is_file() {
            return Some(hash);
        }
        let encoded = encode_thumbnail_jpeg(raw_bytes)?;
        write_atomic(&destination, &encoded).ok()?;
        Some(hash)
    }

    /// Removes a single cached thumbnail (used to evict a corrupted entry
    /// before self-healing from source media).
    pub fn remove(&self, hash: &[u8; 32]) {
        let _ = fs::remove_file(self.path_for(hash));
    }

    /// Removes cached thumbnails whose hashes are no longer in `active_hashes`,
    /// along with any stray temporary files left by an interrupted write and
    /// any shard directories that become empty.
    ///
    /// Returns the number of removed files.
    #[must_use]
    pub fn prune_unreferenced(&self, active_hashes: &HashSet<[u8; 32]>) -> usize {
        let Ok(shards) = fs::read_dir(&self.root) else {
            return 0;
        };
        let mut removed = 0_usize;
        for shard in shards.flatten() {
            let shard_path = shard.path();
            if !shard_path.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&shard_path) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if file_name.starts_with('.') {
                    if fs::remove_file(&path).is_ok() {
                        removed += 1;
                    }
                    continue;
                }
                let Some(stem) = file_name.strip_suffix(".jpg") else {
                    continue;
                };
                let Some(hash) = decode_hex(stem) else {
                    continue;
                };
                if !active_hashes.contains(&hash) && fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
            let _ = fs::remove_dir(&shard_path);
        }
        removed
    }
}

fn encode_thumbnail_jpeg(raw_bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(raw_bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOCATION);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let (width, height) = (decoded.width(), decoded.height());
    let prepared = if width == height && width <= THUMBNAIL_MAX_EDGE {
        decoded
    } else {
        let edge = width.min(height).clamp(1, THUMBNAIL_MAX_EDGE);
        decoded.resize_to_fill(edge, edge, FilterType::Triangle)
    };
    let rgb = prepared.to_rgb8();
    let mut jpeg = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut jpeg, THUMBNAIL_JPEG_QUALITY);
    rgb.write_with_encoder(encoder).ok()?;
    Some(jpeg)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::other("missing cache parent directory"));
    };
    create_private_directory(parent)?;
    let sequence = TEMP_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".artwork.tmp.{}.{}", std::process::id(), sequence));
    let result = (|| -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn encode_hex(bytes: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

fn decode_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(out)
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Loads a standalone cover image or the preferred artwork for a local track.
///
/// Embedded front-cover art wins. When it is absent, deterministic sidecar
/// names are considered, with track-specific files ahead of album-directory
/// conventions such as `cover.jpg` and `folder.png`.
#[must_use]
pub fn load_artwork(uri: &str) -> Option<ArtworkData> {
    let path = file_uri_to_path(uri)?;
    if path.extension().is_some_and(|ext| {
        ARTWORK_EXTENSIONS
            .iter()
            .any(|kind| ext.eq_ignore_ascii_case(kind))
    }) {
        return read_artwork_file(&path);
    }
    embedded_artwork(&path).or_else(|| sidecar_artwork(&path))
}

fn embedded_artwork(path: &Path) -> Option<ArtworkData> {
    let file = File::open(path).ok()?;
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .ok()?;

    if let Some(mut metadata) = probed.metadata.get()
        && let Some(revision) = metadata.skip_to_latest()
        && let Some(artwork) = artwork_from_revision(revision)
    {
        return Some(artwork);
    }
    probed
        .format
        .metadata()
        .skip_to_latest()
        .and_then(artwork_from_revision)
}

pub(crate) fn artwork_from_revision(revision: &MetadataRevision) -> Option<ArtworkData> {
    let visual = revision
        .visuals()
        .iter()
        .find(|visual| visual.usage == Some(StandardVisualKey::FrontCover))
        .or_else(|| revision.visuals().first())?;
    artwork_from_visual(visual)
}

fn artwork_from_visual(visual: &Visual) -> Option<ArtworkData> {
    (u64::try_from(visual.data.len()).ok()? <= MAX_ARTWORK_BYTES).then(|| ArtworkData {
        media_type: (!visual.media_type.trim().is_empty()).then(|| visual.media_type.clone()),
        bytes: visual.data.clone(),
    })
}

pub(crate) fn sidecar_artwork(audio_path: &Path) -> Option<ArtworkData> {
    let path = sidecar_candidates(audio_path).into_iter().next()?;
    read_artwork_file(&path)
}

fn read_artwork_file(path: &Path) -> Option<ArtworkData> {
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_ARTWORK_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?.into_boxed_slice();
    let media_type = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .and_then(|extension| match extension.as_str() {
            "jpg" | "jpeg" => Some("image/jpeg".to_owned()),
            "png" => Some("image/png".to_owned()),
            "webp" => Some("image/webp".to_owned()),
            _ => None,
        });
    Some(ArtworkData { media_type, bytes })
}

fn sidecar_candidates(audio_path: &Path) -> Vec<PathBuf> {
    let Some(parent) = audio_path.parent() else {
        return Vec::new();
    };
    let Some(track_stem) = audio_path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let track_stem = track_stem.to_ascii_lowercase();
    let mut candidates = parent
        .read_dir()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter_map(|path| {
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            if !ARTWORK_EXTENSIONS.contains(&extension.as_str()) {
                return None;
            }
            let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
            let rank = if stem == format!("{track_stem}.cover") {
                0
            } else if stem == track_stem {
                1
            } else {
                match stem.as_str() {
                    "cover" => 2,
                    "folder" => 3,
                    "front" => 4,
                    "album" => 5,
                    _ => return None,
                }
            };
            Some((rank, path))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    candidates.into_iter().map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!("wavora-artwork-{label}-{unique}"))
    }

    fn png_bytes(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(color)))
            .write_to(&mut buf, ImageFormat::Png)
            .expect("encode png");
        buf.into_inner()
    }

    #[test]
    fn standalone_playlist_cover_reads_only_the_requested_file() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = root.join("mix.png");
        let bytes = png_bytes(16, 16, [12, 23, 34]);
        std::fs::write(&path, &bytes).unwrap();
        let artwork = load_artwork(&crate::path_to_file_uri(&path)).unwrap();
        assert_eq!(&*artwork.bytes, bytes);
        assert_eq!(artwork.media_type.as_deref(), Some("image/png"));
        std::fs::rename(&path, root.join("cover.png")).unwrap();
        assert!(load_artwork(&crate::path_to_file_uri(&path)).is_none());
    }

    #[test]
    fn track_specific_sidecar_precedes_folder_cover() {
        let directory = unique_temp_dir("sidecar");
        fs::create_dir_all(&directory).expect("directory");
        let audio = directory.join("Track.FLAC");
        fs::write(directory.join("cover.png"), b"cover").expect("cover");
        fs::write(directory.join("track.cover.jpg"), b"track").expect("track cover");

        let candidates = sidecar_candidates(&audio);
        assert_eq!(
            candidates.first().and_then(|path| path.file_name()),
            Some(std::ffi::OsStr::new("track.cover.jpg"))
        );

        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn disk_cache_downscales_deduplicates_and_prunes_orphans() {
        let root = unique_temp_dir("cas");
        let cache = ArtworkDiskCache::new(&root);

        let large_a = png_bytes(1024, 512, [12, 34, 56]);
        let small_b = png_bytes(128, 128, [99, 88, 77]);

        let hash_a = cache.ensure_cached(&large_a).expect("cache large_a");
        let hash_a_repeat = cache.ensure_cached(&large_a).expect("cache repeat");
        assert_eq!(hash_a, hash_a_repeat);
        assert!(cache.contains(&hash_a));

        let cached_bytes = cache.read(&hash_a).expect("read cached jpeg");
        let decoded = image::load_from_memory(&cached_bytes).expect("decode cached jpeg");
        assert_eq!(decoded.width(), THUMBNAIL_MAX_EDGE);
        assert_eq!(decoded.height(), THUMBNAIL_MAX_EDGE);

        let hash_b = cache.ensure_cached(&small_b).expect("cache small_b");
        assert!(cache.contains(&hash_b));

        // Keep only hash_a; hash_b must be pruned.
        let active = HashSet::from([hash_a]);
        let removed = cache.prune_unreferenced(&active);
        assert_eq!(removed, 1);
        assert!(cache.contains(&hash_a));
        assert!(!cache.contains(&hash_b));

        fs::remove_dir_all(root).expect("cleanup");
    }
}
