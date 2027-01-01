//! Media services for Wavora.
//!
//! [`SUPPORTED_AUDIO_EXTENSIONS`] and [`SUPPORTED_AUDIO_MIME_TYPES`] are the
//! single source of truth for which audio formats Wavora claims to open.
//! The .desktop registration and the reference docs must stay derived from
//! them; `tests/packaging_sync.rs` and `scripts/check-packaging-sync.sh`
//! fail the build on drift.

mod artwork;
mod audio;
mod decoder;
mod dsp;
mod library;
mod lyrics;
mod scan;
mod stretcher;
mod uri;
mod watcher;
#[cfg(windows)]
mod windows_runtime;
#[cfg(windows)]
pub use windows_runtime::check_windows_runtime;

pub use artwork::{
    ARTWORK_CACHE_VERSION, ArtworkData, ArtworkDiskCache, THUMBNAIL_MAX_EDGE, artwork_hash,
    decode_square_artwork, load_artwork, read_artwork_bytes,
};
pub use audio::{
    AudioController, AudioError, AudioEvent, OutputLatencySnapshot, OutputTransportProfile,
    PlaybackDiagnostics,
};
pub use decoder::StreamFormat;
pub use dsp::DspChain;
pub use library::{
    AcousticFingerprint, CachedAudioEvidence, FileIdentity, LibraryEvent, LibraryScanner,
    METADATA_INDEX_VERSION, SUPPORTED_AUDIO_EXTENSIONS, SUPPORTED_AUDIO_MIME_TYPES, ScannedTrack,
    acoustic_fingerprints_match, demote_scan_thread, is_supported_audio, mime_type_for_extension,
    mime_types_for_extension,
};
pub use lyrics::{
    LYRIC_SIDECAR_EXTENSIONS, LoadedLyrics, LyricsFormat, LyricsOrigin, load_lyrics,
    lyric_sidecar_paths,
};
pub use scan::{ScanRoot, ScanScope};
pub use stretcher::{MAX_SPEED, MIN_SPEED, TimeStretcher};
pub use uri::{file_uri_to_path, path_to_file_uri};
pub use wavora_audio_analysis::{
    ANALYZER_BANDS, ANALYZER_FREQUENCIES, AudioFeatures, SPECTRUM_BANDS,
};
