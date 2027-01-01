use directories::{ProjectDirs, UserDirs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;
use wavora_domain::{AudioEffects, PlaybackMode, PlaybackSpeed, TimeStretchMode};
use wavora_i18n::LanguagePreference;

const CONFIG_VERSION: u32 = 11;
pub(crate) const DEFAULT_VOLUME: f32 = 0.72;
/// Default manual trim on top of automatic output compensation.
pub const DEFAULT_AV_SYNC_OFFSET_MS: i32 = 0;
/// Minimum user-configurable VFX timing offset in milliseconds (ADR-0014 `INV-SYNC-06`).
/// Bounded to `-400 ms` so negative trim stays within the physical `appsrc` +
/// auto-latency lookahead horizon with zero dead zone.
pub const MIN_AV_SYNC_OFFSET_MS: i32 = -400;
/// Maximum user-configurable VFX timing offset in milliseconds (ADR-0014 `INV-SYNC-06`).
pub const MAX_AV_SYNC_OFFSET_MS: i32 = 600;
static TEMPORARY_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanPolicy {
    /// Reconcile the library on every launch.
    #[default]
    Startup,
    /// Skip automatic scans on launch. Explicit paths and live watches still apply.
    Manual,
}

/// Which palette the interface paints with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppearancePreference {
    /// Follow the desktop's light/dark preference (default).
    #[default]
    System,
    Light,
    Dark,
}

/// GPU cadence independent of native controls and scrolling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VfxMotion {
    Smooth,
    Eco,
    #[default]
    #[serde(other)]
    Balanced,
}

/// Edge treatment for native stage text over live effects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StageTextEdge {
    SoftHalo,
    ThinOutline,
    HighContrast,
    #[default]
    #[serde(other)]
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub library_roots: Vec<PathBuf>,
    /// Records whether first-launch discovery of the platform default music
    /// directory (e.g. `XDG_MUSIC_DIR`) has already run. Once `true`, explicitly
    /// removing all library roots in Settings is respected across restarts.
    pub default_music_root_seeded: bool,
    pub volume: f32,
    pub volume_preview: bool,
    pub fader_preview: bool,
    pub playback_mode: PlaybackMode,
    pub playback_speed: PlaybackSpeed,
    pub time_stretch_mode: TimeStretchMode,
    pub audio_effects: AudioEffects,
    /// Signed A/V sync offset in milliseconds (`-400..=600`, default `0`).
    /// Positive values compensate for delayed audio output (e.g. Bluetooth
    /// earbuds) by delaying visuals & lyrics; negative values advance visuals.
    pub av_sync_offset_ms: i32,
    pub vfx: wavora_visuals::vfx::VfxConfig,
    pub language: LanguagePreference,
    /// When the library is (re)scanned.
    ///
    /// `Startup` (default): every launch walks the library roots and
    /// reconciles what changed — a few seconds of stat traffic for a warm
    /// library, full decode for new or retagged files.
    /// `Manual`: skip bulk reconciliation until the user requests a rescan.
    /// Explicit paths and the live folder watcher still update the catalog.
    pub scan_policy: ScanPolicy,
    /// Light, dark, or follow the desktop.
    pub appearance: AppearancePreference,
    pub vfx_motion: VfxMotion,
    pub stage_text_edge: StageTextEdge,
    pub typography: wavora_fonts::Typography,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            library_roots: Vec::new(),
            default_music_root_seeded: false,
            volume: DEFAULT_VOLUME,
            volume_preview: true,
            fader_preview: true,
            playback_mode: PlaybackMode::Sequential,
            playback_speed: PlaybackSpeed::NORMAL,
            time_stretch_mode: TimeStretchMode::Music,
            audio_effects: AudioEffects::default(),
            av_sync_offset_ms: DEFAULT_AV_SYNC_OFFSET_MS,
            vfx: wavora_visuals::vfx::VfxConfig::default(),
            language: LanguagePreference::System,
            scan_policy: ScanPolicy::Startup,
            appearance: AppearancePreference::System,
            vfx_motion: VfxMotion::default(),
            stage_text_edge: StageTextEdge::default(),
            typography: wavora_fonts::Typography::default(),
        }
    }
}

impl AppConfig {
    pub fn normalize(&mut self) {
        self.version = CONFIG_VERSION;
        self.typography.normalize();
        self.volume = self.volume.clamp(0.0, 1.0);
        self.audio_effects = self.audio_effects.normalized();
        self.av_sync_offset_ms = self
            .av_sync_offset_ms
            .clamp(MIN_AV_SYNC_OFFSET_MS, MAX_AV_SYNC_OFFSET_MS);
        self.vfx = std::mem::take(&mut self.vfx).normalized();
        self.library_roots.sort();
        self.library_roots.dedup();
        if !self.library_roots.is_empty() {
            self.default_music_root_seeded = true;
        }
    }

    /// Seeds `library_roots` with the platform's default user music directory
    /// once on first launch, unless the user invoked Wavora with explicit
    /// command-line paths.
    ///
    /// Returns `true` when the configuration changed and should be persisted.
    pub fn seed_default_music_root(
        &mut self,
        default_music_dir: Option<&Path>,
        has_cli_paths: bool,
    ) -> bool {
        if self.default_music_root_seeded || has_cli_paths {
            return false;
        }
        self.default_music_root_seeded = true;
        if let Some(dir) = default_music_dir
            && let Ok(canonical) = dir.canonicalize()
            && canonical.is_dir()
            && !self.library_roots.contains(&canonical)
        {
            self.library_roots.push(canonical);
            self.normalize();
        }
        true
    }
}

#[derive(Debug, Error)]
pub enum PersistenceError {
    #[error("the operating system did not provide application storage directories")]
    NoStorageDirectory,
    #[error(
        "config.json uses version {0}, this build supports up to version {CONFIG_VERSION}. Open it with a newer Wavora release"
    )]
    UnsupportedVersion(u32),
    #[error("persistence I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("stored data is invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// Resolves the platform's default user music directory (`XDG_MUSIC_DIR`
/// environment variable first, then `~/.config/user-dirs.dirs` / `~/Music`
/// via [`UserDirs::audio_dir`]), returning its canonical path if it exists
/// and is a directory.
#[must_use]
pub fn discover_default_music_dir() -> Option<PathBuf> {
    let env_dir = std::env::var_os("XDG_MUSIC_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let candidate = env_dir.or_else(|| UserDirs::new()?.audio_dir().map(Path::to_path_buf))?;
    let canonical = candidate.canonicalize().ok()?;
    canonical.is_dir().then_some(canonical)
}

#[derive(Debug, Clone)]
pub struct PersistenceStore {
    config: PathBuf,
    data_dir: PathBuf,
    cache_dir: PathBuf,
}

impl PersistenceStore {
    /// Finds the platform-native config, data, and cache locations.
    ///
    /// On Linux these honor `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and
    /// `XDG_CACHE_HOME`, including the defaults prescribed by the XDG Base
    /// Directory Specification.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform provides no usable storage directory.
    pub fn discover() -> Result<Self, PersistenceError> {
        let dirs = ProjectDirs::from(
            wavora_domain::APP_QUALIFIER,
            wavora_domain::APP_ORGANIZATION,
            wavora_domain::APP_NAME,
        )
        .ok_or(PersistenceError::NoStorageDirectory)?;
        Ok(Self {
            config: dirs.config_dir().join("config.json"),
            data_dir: dirs.data_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
        })
    }

    /// Creates an isolated persistence store rooted inside `root` (for tests
    /// and sandboxes).
    #[must_use]
    pub fn in_dir(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config: root.join("config.json"),
            data_dir: root.to_path_buf(),
            cache_dir: root.join("cache"),
        }
    }

    #[must_use]
    pub fn config_path(&self) -> &Path {
        &self.config
    }

    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    #[must_use]
    pub fn fonts_dir(&self) -> PathBuf {
        self.data_dir.join("fonts")
    }

    #[must_use]
    pub fn artwork_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("artwork")
    }

    #[must_use]
    pub fn catalog_path(&self) -> PathBuf {
        self.data_dir.join("library.sqlite3")
    }

    /// Loads `config.json` resiliently.
    ///
    /// If `config.json` contains invalid JSON, it is moved aside to
    /// `config.json.invalid` (or `.invalid.N`) and its backup path is returned
    /// so the UI can notify the user.
    ///
    /// # Errors
    ///
    /// Returns an error for newer schemas or if reading or backing up the file fails.
    pub fn load_resilient(&self) -> Result<(AppConfig, Option<PathBuf>), PersistenceError> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        let bytes = match fs::read(&self.config) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((AppConfig::default(), None));
            }
            Err(error) => return Err(error.into()),
        };
        // Check the schema before decoding fields a later release may have changed.
        if let Ok(header) = serde_json::from_slice::<Header>(&bytes)
            && header.version > CONFIG_VERSION
        {
            return Err(PersistenceError::UnsupportedVersion(header.version));
        }
        if let Ok(mut config) = serde_json::from_slice::<AppConfig>(&bytes) {
            config.normalize();
            Ok((config, None))
        } else {
            let backup = available_invalid_backup(&self.config);
            fs::rename(&self.config, &backup)?;
            Ok((AppConfig::default(), Some(backup)))
        }
    }

    /// Atomically saves `config.json` in its platform-native directory.
    ///
    /// Newly-created directories use mode `0700` and files use `0600` on Unix.
    /// The file and containing directory are synchronized before returning.
    ///
    /// # Errors
    ///
    /// Returns an I/O or JSON serialization error.
    pub fn save(&self, config: &AppConfig) -> Result<(), PersistenceError> {
        self.write_config_bytes(&snapshot_config(config)?)
    }

    /// Writes pre-serialized `config.json` bytes (as produced by
    /// [`snapshot_config`]) with the same atomicity and durability as
    /// [`PersistenceStore::save`]. Used by the background persistence
    /// writer, which owns serialization on the caller's thread and only the
    /// disk work here.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the configuration file cannot be written durably.
    pub fn write_config_bytes(&self, bytes: &[u8]) -> Result<(), PersistenceError> {
        save_bytes(&self.config, bytes)
    }
}

/// Serializes `config` into the pretty-printed JSON payload consumed by
/// [`PersistenceStore::write_config_bytes`].
///
/// # Errors
///
/// Returns a JSON serialization error.
pub fn snapshot_config(config: &AppConfig) -> Result<Vec<u8>, PersistenceError> {
    let mut bytes = serde_json::to_vec_pretty(config)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn available_invalid_backup(path: &Path) -> PathBuf {
    let first = path.with_extension("json.invalid");
    if !first.exists() {
        return first;
    }
    for suffix in 1_u32.. {
        let candidate = path.with_extension(format!("json.invalid.{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("the backup suffix space is finite but cannot be exhausted in practice")
}

/// Sync a private temporary file before replacing the destination.
/// On Unix, also sync the parent directory to persist the rename.
pub(crate) fn save_bytes(path: &Path, bytes: &[u8]) -> Result<(), PersistenceError> {
    let parent = path.parent().ok_or(PersistenceError::NoStorageDirectory)?;
    wavora_domain::create_private_directory(parent)?;

    let (temporary, mut file) = create_private_temporary_file(path)?;
    let write_result = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result.map_err(Into::into)
}

fn create_private_temporary_file(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("wavora-storage");
    loop {
        let sequence = TEMPORARY_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!(
            ".{file_name}.tmp.{}.{}",
            std::process::id(),
            sequence
        ));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vfx_motion_defaults_and_round_trips() {
        assert_eq!(
            serde_json::from_str::<AppConfig>("{}").unwrap().vfx_motion,
            VfxMotion::Balanced
        );
        for vfx_motion in [VfxMotion::Smooth, VfxMotion::Balanced, VfxMotion::Eco] {
            let saved = serde_json::to_string(&AppConfig {
                vfx_motion,
                ..AppConfig::default()
            })
            .unwrap();
            assert_eq!(
                serde_json::from_str::<AppConfig>(&saved)
                    .unwrap()
                    .vfx_motion,
                vfx_motion
            );
        }
    }

    #[test]
    fn stage_text_edge_defaults_and_round_trips() {
        for json in ["{}", r#"{"stage_text_edge":"future"}"#] {
            assert_eq!(
                serde_json::from_str::<AppConfig>(json)
                    .unwrap()
                    .stage_text_edge,
                StageTextEdge::None
            );
        }
        for stage_text_edge in [
            StageTextEdge::None,
            StageTextEdge::SoftHalo,
            StageTextEdge::ThinOutline,
            StageTextEdge::HighContrast,
        ] {
            let config = AppConfig {
                stage_text_edge,
                ..AppConfig::default()
            };
            let saved = serde_json::to_string(&config).unwrap();
            assert_eq!(
                serde_json::from_str::<AppConfig>(&saved)
                    .unwrap()
                    .stage_text_edge,
                stage_text_edge
            );
        }
    }

    #[test]
    fn vfx_timing_defaults_to_zero_and_preserves_saved_trim() {
        assert_eq!(AppConfig::default().av_sync_offset_ms, 0);
        let minimal: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(minimal.av_sync_offset_ms, 0);
        let saved: AppConfig = serde_json::from_str(r#"{"av_sync_offset_ms":-40}"#).unwrap();
        assert_eq!(saved.av_sync_offset_ms, -40);
    }

    #[test]
    fn missing_sound_settings_default_to_enabled() {
        let config: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(config.volume_preview);
        assert!(config.fader_preview);

        let partial: AppConfig = serde_json::from_str(r#"{"volume_preview":false}"#).unwrap();
        assert!(!partial.volume_preview);
        assert!(partial.fader_preview);
    }

    #[test]
    fn retired_playlist_display_is_ignored_without_losing_other_preferences() {
        let config: AppConfig =
            serde_json::from_str(r#"{"playlist_display":"list","volume_preview":false}"#).unwrap();
        assert!(!config.volume_preview);
        assert!(
            serde_json::to_value(config)
                .unwrap()
                .get("playlist_display")
                .is_none()
        );
    }

    #[test]
    fn typography_defaults_and_persists_independent_roles() {
        let dir = tempfile::tempdir().unwrap();
        let store = PersistenceStore::in_dir(dir.path());
        fs::write(
            store.config_path(),
            br#"{"typography":{"interface_percent":999}}"#,
        )
        .unwrap();
        let (mut config, recovery) = store.load_resilient().unwrap();
        assert!(recovery.is_none());
        assert_eq!(config.typography.interface_percent, 110);
        assert_eq!(config.typography.lyrics, wavora_fonts::Source::Interface);
        config.typography.lyrics = wavora_fonts::Source::Installed("Test-Regular".into());
        config.typography.stage = wavora_fonts::Source::Imported {
            digest: "0".repeat(64),
            index: 3,
        };
        store.save(&config).unwrap();
        assert_eq!(
            store.load_resilient().unwrap().0.typography,
            config.typography
        );
    }

    #[test]
    fn failed_rename_keeps_destination_and_removes_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("config.json");
        fs::create_dir(&destination).unwrap();
        assert!(save_bytes(&destination, b"{}").is_err());
        assert!(destination.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn round_trips_configuration_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let config = AppConfig {
            volume: 0.41,
            fader_preview: false,
            playback_mode: PlaybackMode::Shuffle,
            time_stretch_mode: TimeStretchMode::Tape,
            ..AppConfig::default()
        };

        store.save(&config).expect("save config");
        let (loaded, recovered) = store.load_resilient().expect("load config");

        assert!(recovered.is_none());
        assert!((loaded.volume - 0.41).abs() < f32::EPSILON);
        assert!(loaded.volume_preview);
        assert!(!loaded.fader_preview);
        assert_eq!(loaded.playback_mode, PlaybackMode::Shuffle);
        assert_eq!(loaded.time_stretch_mode, TimeStretchMode::Tape);
        assert!(!dir.path().join(".config.json.tmp").exists());
    }

    #[test]
    fn scan_policy_defaults_to_startup_and_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        fs::write(store.config_path(), br#"{"library_roots": ["/music"]}"#).expect("write config");
        let (mut loaded, _) = store.load_resilient().expect("load");
        assert_eq!(loaded.scan_policy, ScanPolicy::Startup);

        loaded.scan_policy = ScanPolicy::Manual;
        store.save(&loaded).expect("save");
        let (reloaded, _) = store.load_resilient().expect("reload");
        assert_eq!(reloaded.scan_policy, ScanPolicy::Manual);
    }

    #[test]
    fn future_config_is_neither_downgraded_nor_treated_as_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let store = PersistenceStore::in_dir(dir.path());
        let version = CONFIG_VERSION + 1;
        for volume in [serde_json::json!(0.4), serde_json::json!({"gain": 3})] {
            let bytes =
                serde_json::to_vec(&serde_json::json!({"version": version, "volume": volume}))
                    .unwrap();
            fs::write(store.config_path(), &bytes).unwrap();
            assert!(
                matches!(store.load_resilient(), Err(PersistenceError::UnsupportedVersion(v)) if v == version)
            );
            assert_eq!(fs::read(store.config_path()).unwrap(), bytes);
            assert!(!dir.path().join("config.json.invalid").exists());
        }
    }

    #[test]
    fn recovers_invalid_config_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        fs::write(store.config_path(), b"{ definitely not json").expect("corrupt config");

        let (loaded, recovered) = store.load_resilient().expect("recover config");

        assert!((loaded.volume - AppConfig::default().volume).abs() < f32::EPSILON);
        let backup = recovered.expect("backup path");
        assert_eq!(
            fs::read(&backup).expect("read backup"),
            b"{ definitely not json"
        );
    }

    #[cfg(unix)]
    #[test]
    fn creates_private_directories_and_files() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path().join("nested"));

        store.save(&AppConfig::default()).expect("save config");

        let path = store.config_path();
        let parent_mode = fs::metadata(path.parent().expect("parent"))
            .expect("directory metadata")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(path)
            .expect("file metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[test]
    fn seeds_default_music_root_once_and_respects_user_removal() {
        let dir = tempfile::tempdir().expect("tempdir");
        let music_dir = dir.path().join("Music");
        fs::create_dir_all(&music_dir).expect("create music dir");
        let canonical = music_dir.canonicalize().expect("canonical music dir");

        let mut config = AppConfig::default();
        assert!(!config.default_music_root_seeded);

        // Launching with explicit CLI paths must not burn the first-launch seed.
        assert!(!config.seed_default_music_root(Some(&music_dir), true));
        assert!(!config.default_music_root_seeded);
        assert_eq!(config.library_roots, [] as [PathBuf; 0]);

        // First normal launch discovers and adds the default music directory.
        assert!(config.seed_default_music_root(Some(&music_dir), false));
        assert!(config.default_music_root_seeded);
        assert_eq!(config.library_roots, vec![canonical]);

        // Removing the directory later stays respected across subsequent launches.
        config.library_roots.clear();
        assert!(!config.seed_default_music_root(Some(&music_dir), false));
        assert_eq!(config.library_roots, [] as [PathBuf; 0]);
    }

    #[test]
    fn existing_library_roots_mark_default_music_root_seeded_on_normalize() {
        let mut config: AppConfig = serde_json::from_str(r#"{"library_roots": ["/custom/music"]}"#)
            .expect("deserialize config");
        config.normalize();
        assert!(config.default_music_root_seeded);
        assert_eq!(config.audio_effects, AudioEffects::default());
    }

    #[test]
    fn audio_effects_round_trip_and_normalize_in_config() {
        let mut config = AppConfig::default();
        config.audio_effects.enabled = true;
        config
            .audio_effects
            .equalizer
            .apply_preset(wavora_domain::EqualizerPreset::BassBoost);
        config.audio_effects.stereo_width = 1.35;
        let json = serde_json::to_string(&config).expect("serialize config");
        let mut parsed: AppConfig = serde_json::from_str(&json).expect("deserialize config");
        parsed.normalize();
        assert_eq!(parsed.audio_effects, config.audio_effects);
    }
}
