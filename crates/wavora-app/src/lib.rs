pub mod app;
pub mod config;
pub mod persistence;

pub use app::{
    AlbumSummary, App, AppError, CatalogStats, FrameSignals, PlaybackModeToast, PlaybackSpeedToast,
    PlaylistPreview, PresentationDecision, SettingsCategory, ShortcutAction, TrackMenuAction,
    TrackMenuTarget, TransientToast, View, build_albums, command_line_paths, command_line_preset,
    command_line_view,
};
pub use config::{
    AppConfig, AppState, AppearancePreference, PersistenceError, PersistenceStore, PersistentApp,
    PlaylistDisplay, ScanPolicy, UserData,
};
pub use wavora_visuals::VisualStage;
