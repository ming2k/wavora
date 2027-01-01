pub mod app;
pub mod config;
pub mod persistence;

pub use app::{
    AlbumSummary, App, AppError, CatalogStats, DAILY_MIX_LIMIT, FrameSignals, HomeShelf,
    IndexRebuild, OpenMode, PlaybackModeToast, PlaybackSpeedToast, PresentationDecision,
    QueueSource, SettingsCategory, ShortcutAction, SoundKind, TrackInfoTab, TrackMenuAction,
    TrackMenuTarget, TransientToast, View, build_albums, command_line_open_stage,
    command_line_paths, command_line_view,
};
pub use config::{
    AppConfig, AppearancePreference, DEFAULT_AV_SYNC_OFFSET_MS, MAX_AV_SYNC_OFFSET_MS,
    MIN_AV_SYNC_OFFSET_MS, PersistenceError, PersistenceStore, ScanPolicy, StageTextEdge,
    VfxMotion, discover_default_music_dir,
};
pub use wavora_library::MostPlayedTrack;
