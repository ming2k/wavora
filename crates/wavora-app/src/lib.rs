pub mod app;
pub mod config;
pub mod persistence;

pub use app::{
    AlbumSummary, App, AppError, CatalogStats, DAILY_MIX_LIMIT, FrameSignals, PlaybackModeToast,
    PlaybackSpeedToast, PlaylistPreview, PresentationDecision, QueueSource, SettingsCategory,
    ShortcutAction, TrackMenuAction, TrackMenuTarget, TransientToast, View, build_albums,
    command_line_paths, command_line_view,
};
pub use config::{
    AppConfig, AppState, AppearancePreference, DEFAULT_AV_SYNC_OFFSET_MS, MAX_AV_SYNC_OFFSET_MS,
    MIN_AV_SYNC_OFFSET_MS, PersistenceError, PersistenceStore, PersistentApp, PlaylistDisplay,
    ScanPolicy, UserData, discover_default_music_dir,
};
pub use wavora_library::MostPlayedTrack;
pub use wavora_visuals::VisualStage;
