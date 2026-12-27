//! Small, typed translation catalog for Wavora.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LanguagePreference {
    #[default]
    System,
    English,
    SimplifiedChinese,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    SimplifiedChinese,
}

impl Language {
    /// BCP-47 language tag passed to the text shaper for OpenType `locl`
    /// glyph selection.
    #[must_use]
    pub const fn bcp47(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::SimplifiedChinese => "zh-Hans",
        }
    }
}

impl LanguagePreference {
    #[must_use]
    pub fn resolve(self) -> Language {
        self.resolve_with_locale(None)
    }

    /// Resolve the active language using an OS-provided BCP-47 locale tag
    /// (e.g. from `optics_window::system_locale`) when following the system,
    /// falling back to POSIX environment variables if `system_locale` is `None`.
    #[must_use]
    pub fn resolve_with_locale(self, system_locale: Option<&str>) -> Language {
        match self {
            Self::System => system_locale.map_or_else(system_language, language_from_locale),
            Self::English => Language::English,
            Self::SimplifiedChinese => Language::SimplifiedChinese,
        }
    }
}

#[must_use]
pub fn system_language() -> Language {
    ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty())
        .map_or(Language::English, |locale| language_from_locale(&locale))
}

#[must_use]
pub fn language_from_locale(locale: &str) -> Language {
    // GNU `LANGUAGE` may contain an ordered colon-separated fallback list.
    let primary = locale.split(':').next().unwrap_or(locale);
    let normalized = primary.trim().to_ascii_lowercase().replace('_', "-");
    if normalized == "zh" || normalized.starts_with("zh-") {
        Language::SimplifiedChinese
    } else {
        Language::English
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    RecentlyPlayed,
    Library,
    Favorites,
    Playlists,
    Lyrics,
    Scanning,
    ScanPolicy,
    ScanPolicyStartup,
    ScanPolicyManual,
    RescanLibrary,
    RescanLibraryHint,
    AddFile,
    AddFolder,
    Settings,
    AddMusicFolder,
    Albums(usize),
    AlbumsTitle,
    Artists(usize),
    Import,
    SearchLibrary,
    SearchFavorites,
    ClearSearch,
    AddAudioFiles,
    ManageFolders,
    EmptyLibrary,
    EmptyFavorites,
    EmptyFavoritesHint,
    BrowseSongs,
    NoMatchingTracks,
    NoMatchingTracksHint,
    NoRecentTracks,
    Title,
    Artist,
    Album,
    Duration,
    Appearance,
    Live,
    WaitingForAudio,
    Language,
    FollowSystem,
    English,
    SimplifiedChinese,
    ConfigFile,
    CatalogFile,
    MusicFolders,
    NoMusicFolder,
    SupportedFormats,
    UpNext,
    Queue,
    QueueHistory,
    EmptyQueue,
    EmptyQueueHistory,
    NothingPlaying,
    AddLocalTrack,
    Volume,
    Sequential,
    RepeatOne,
    Shuffle,
    LyricsLoadFailed,
    RestorePersistence,
    PlaybackFailed,
    SavePersistenceFailed,
    UnsupportedFile,
    InvalidFilePath,
    InvalidFolder,
    InvalidFolderPath,
    AddedTrack,
    AddedTracks,
    ScanSummarySingular,
    ScanSummary,
    Favorited,
    Unfavorited,
    NewPlaylist,
    CreatePlaylist,
    AddCurrentTrack,
    RemoveFromPlaylist,
    MoveUp,
    MoveDown,
    DeletePlaylist,
    ConfirmDeletePlaylist,
    NoPlaylists,
    MissingTrack,
    Home,
    Songs,
    Folders,
    Stage,
    UnknownArtist,
    VariousArtists,
    ShuffleAll,
    PlayFavorites,
    ForYou,
    DailyMix,
    DailyMixHint,
    RefreshMix,
    ContinueListening,
    MostPlayed,
    PlayAll,
    PlaysSuffix,
    TodaysPicks,
    GreetingHint,
    SeeAll,
    NoAlbums,
    OfflineReady,
    AppearanceLight,
    AppearanceDark,
    AppearanceDesc,
    Interface,
    InterfaceDesc,
    WelcomeTitle,
    WelcomeBody,
    Tracks(usize),
    Minutes,
    Play,
    Pause,
    PreviousTrack,
    NextTrack,
    Recent,
    AddMonitoredFolder,
    AddToFavorites,
    RemoveFromFavorites,
    AddToPlaylist,
    AddedToPlaylist,
    RemovedFromPlaylist,
    AlreadyInPlaylist,
    CopyPath,
    PathCopied,
    RemoveFolder,
    FolderRemoved,
    MonitoredFolders,
    Reset,
    ResetToDefault,
    ResetDefaults,
    ResetDefaultsDesc,
    DefaultsRestored,
    LanguageDesc,
    ScanningSectionDesc,
    ScanCadence,
    ScanCadenceDesc,
    ManualRescan,
    ManualRescanDesc,
    AudioFiles,
    LosslessAudio,
    LossyAudio,
    NoFoldersToScan,
    AddFilesShort,
    AddFolderShort,
    PlaybackSpeed,
    StretchModeMusic,
    StretchModeSpeech,
    StretchModeTape,
    SettingsLibrary,
    SettingsVfx,
    SettingsSfx,
    SettingsSystem,
    SystemSectionDesc,
    TrackInfo,
    Format,
    Location,
    Mute,
    Unmute,
    WindowTitle,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    WindowClose,
    DefaultPlaylistName,
    CreatePlaylistFailed,
    DeletePlaylistFailed,
    UpdatePlaylistFailed,
    ReorderPlaylistFailed,
    ReadPlaylistFailed,
    ReadPlaylistCoversFailed,
    PlaylistItemMissing,
    UpdatePlaybackHistoryFailed,
    ReadPlaybackHistoryFailed,
    UpdateFavoritesFailed,
    CatalogScanFailed,
    CatalogRefreshFailed,
    CatalogUpdateFailed,
    LyricsVerifyBindingFailed,
    CollapseLyrics,
    EnterFullscreen,
    ExitFullscreen,
    Equalizer,
    EffectsOn,
    EffectsOff,
    Preamp,
    StereoWidth,
    SoftLimiter,
    ResetEffects,
    EqPresetFlat,
    EqPresetBassBoost,
    EqPresetVocal,
    EqPresetElectronic,
    EqPresetAcoustic,
    EqPresetRock,
    EqPresetClassical,
    EqPresetLateNight,
    EqPresetCustom,
    SfxEqualizerDesc,
    AudioPath,
    AudioSource,
    AudioSink,
    AudioResampled,
    AudioSinkNote,
    AudioGaps,
    AudioDrops,
    AnalysisDrops,
    WidthMono,
    WidthOriginal,
    WidthWide,
    SoftLimiterDesc,
    VolumePreview,
    FaderPreview,
    SoundFeedback,
    LimiterBypassed,
    TimeStretchMode,
    MusicModeDesc,
    SpeechModeDesc,
    TapeModeDesc,
    AvSyncOffset,
    AvSyncOffsetDesc,
    VfxImportPack,
    VfxImportFolder,
    VfxOpenFolder,
    VfxRescan,
    VfxUninstall,
    VfxRetry,
    VfxClearQuarantineRetry,
    VfxUseDefault,
    VfxQuarantinedTag,
    VfxStageQuarantined,
    VfxStageMissing,
    VfxStageManifest,
    VfxStageShaderCompile,
    VfxStageGpuPipeline,
    VfxStageRuntimeDispatch,
    VfxDiagnosticsTitle,
    VfxInstalledToast,
    VfxUpdatedToast,
    VfxUninstalledToast,
    VfxInstallFailedToast,
    VfxStartupQuarantinedToast,
    VfxStartupMissingToast,
    VfxFallbackNoticeToast,
    VfxOpenFolderFailedToast,
    VfxScannedCountToast,
    VfxDiagnosticsMore,
    VfxPortPausedSubtitle,
    VfxRendererNotReadyTitle,
    VfxRendererNotReadySubtitle,
    VfxBatchInstallSummary,
}

#[must_use]
pub const fn text(language: Language, key: Key) -> &'static str {
    match language {
        Language::English => english(key),
        Language::SimplifiedChinese => chinese(key),
    }
}

#[allow(clippy::too_many_lines, clippy::match_same_arms)]
const fn english(key: Key) -> &'static str {
    match key {
        Key::Home => "Home",
        Key::Songs => "Songs",
        Key::Folders => "Folders",
        Key::Stage => "Visuals",
        Key::UnknownArtist => "Unknown artist",
        Key::VariousArtists => "Various artists",
        Key::ShuffleAll => "Shuffle all",
        Key::PlayFavorites => "Play favorites",
        Key::ForYou => "For you today",
        Key::DailyMix => "Daily mix",
        Key::DailyMixHint => "A fixed mix from your library, updated each day",
        Key::RefreshMix => "Refresh mix",
        Key::ContinueListening => "Continue listening",
        Key::MostPlayed => "Most played",
        Key::PlayAll => "Play all",
        Key::PlaysSuffix => "plays",
        Key::TodaysPicks => "Today's picks",
        Key::GreetingHint => "Put on some music from your library",
        Key::SeeAll => "See all",
        Key::NoAlbums => "No albums yet. Albums appear once your folders are scanned.",
        Key::OfflineReady => "Offline · stored on this device",
        Key::AppearanceDark => "Dark",
        Key::AppearanceDesc => "Follow the desktop, or keep Wavora light or dark.",
        Key::Interface => "Interface",
        Key::InterfaceDesc => "Appearance, language and playlist layout.",
        Key::WelcomeTitle => "Your music, on your machine",
        Key::WelcomeBody => {
            "Wavora plays the files you already own. Point it at a folder; nothing is uploaded, streamed or tracked."
        }
        Key::Tracks(1) => "track",
        Key::Tracks(_) => "tracks",
        Key::Minutes => "min",
        Key::Play => "Play",
        Key::Pause => "Pause",
        Key::PreviousTrack => "Previous",
        Key::NextTrack => "Next",
        Key::Recent => "Recent",
        Key::AddMonitoredFolder => "Add music folder",
        Key::AddToFavorites => "Add to favorites",
        Key::RemoveFromFavorites => "Remove from favorites",
        Key::AddToPlaylist => "Add to playlist",
        Key::AddedToPlaylist => "Added to",
        Key::RemovedFromPlaylist => "Removed from",
        Key::AlreadyInPlaylist => "Already in playlist",
        Key::CopyPath => "Copy path",
        Key::PathCopied => "Path copied",
        Key::RemoveFolder => "Remove folder",
        Key::FolderRemoved => "Folder removed",
        Key::MonitoredFolders => "Watched folders",
        Key::Reset => "Reset",
        Key::ResetToDefault => "Reset to default",
        Key::ResetDefaults => "Reset to defaults",
        Key::ResetDefaultsDesc => {
            "Restore volume, playback mode, speed, equalizer, and playlist view to factory defaults."
        }
        Key::DefaultsRestored => "Defaults restored",
        Key::LanguageDesc => "Interface language or follow the system locale.",
        Key::ScanningSectionDesc => "Keep your local catalog in sync with disk changes.",
        Key::ScanCadence => "Scan cadence",
        Key::ScanCadenceDesc => "Automatically reconcile new, retagged, or removed tracks.",
        Key::ManualRescan => "Folder sync",
        Key::ManualRescanDesc => "Find new, changed and missing tracks in watched folders.",
        Key::AudioFiles => "Audio",
        Key::LosslessAudio => "Lossless",
        Key::LossyAudio => "Lossy",
        Key::NoFoldersToScan => "Add a folder to sync your library.",
        Key::AddFilesShort => "Add files",
        Key::AddFolderShort => "Add folder",
        Key::PlaybackSpeed => "Playback speed",
        Key::StretchModeMusic => "Music",
        Key::StretchModeSpeech => "Speech",
        Key::StretchModeTape => "Tape",
        Key::SettingsLibrary => "Library",
        Key::SettingsVfx => "VFX",
        Key::SettingsSfx => "SFX",
        Key::SettingsSystem => "System",
        Key::SystemSectionDesc => "Privacy, storage paths and engine details.",
        Key::TrackInfo => "Track info",
        Key::Format => "Format",
        Key::Location => "Location",
        Key::Mute => "Mute",
        Key::Unmute => "Unmute",
        Key::RecentlyPlayed => "Recently played",
        Key::Library => "Library",
        Key::Favorites => "Favorites",
        Key::Playlists => "Playlists",
        Key::Lyrics => "Lyrics",
        Key::Scanning => "Reading media metadata…",
        Key::ScanPolicy => "Library scanning",
        Key::ScanPolicyStartup => "On every launch",
        Key::ScanPolicyManual => "Manual only",
        Key::RescanLibrary => "Rescan library",
        Key::RescanLibraryHint => {
            "Launches with the saved catalog; rescans reconcile new, retagged, and removed files"
        }
        Key::AddFile => "Add music file",
        Key::AddFolder => "Add music folder",
        Key::Settings => "Settings",
        Key::AddMusicFolder => "+ Add music folder",
        Key::Albums(1) => "album",
        Key::Albums(_) => "albums",
        Key::AlbumsTitle => "Albums",
        Key::Artists(1) => "artist",
        Key::Artists(_) => "artists",
        Key::Import => "Import",
        Key::SearchLibrary => "Search your library…",
        Key::SearchFavorites => "Search favorites…",
        Key::ClearSearch => "Clear search",
        Key::AddAudioFiles => "Add audio files...",
        Key::ManageFolders => "Manage music folders",
        Key::EmptyLibrary => "No playable tracks yet. Add a music folder to get started.",
        Key::EmptyFavorites => "No favorites yet",
        Key::EmptyFavoritesHint => "Right-click a song and choose “Add to favorites”.",
        Key::BrowseSongs => "Browse songs",
        Key::NoMatchingTracks => "No matching tracks",
        Key::NoMatchingTracksHint => "Try a different title, artist, or album keyword.",
        Key::NoRecentTracks => "Nothing played yet. Your recent tracks will appear here.",
        Key::Title => "Title",
        Key::Artist => "Artist",
        Key::Album => "Album",
        Key::Duration => "Time",
        Key::Appearance => "Appearance",
        Key::Live => "Live",
        Key::WaitingForAudio => "Play a track to wake the visuals",
        Key::AppearanceLight => "Light",
        Key::Language => "Language",
        Key::FollowSystem => "Follow system",
        Key::English => "English",
        Key::SimplifiedChinese => "简体中文",
        Key::ConfigFile => "Configuration",
        Key::CatalogFile => "Music catalog",
        Key::MusicFolders => "Music folders",
        Key::NoMusicFolder => "None added",
        Key::SupportedFormats => "Supported formats",
        Key::UpNext => "Up next",
        Key::Queue => "Queue",
        Key::QueueHistory => "History",
        Key::EmptyQueue => "The queue is empty",
        Key::EmptyQueueHistory => "No played tracks in this queue yet",
        Key::NothingPlaying => "Nothing playing",
        Key::AddLocalTrack => "Add a local track to begin",
        Key::Volume => "Volume",
        Key::Sequential => "Sequential",
        Key::RepeatOne => "Repeat one",
        Key::Shuffle => "Shuffle",
        Key::LyricsLoadFailed => "Could not load lyrics",
        Key::RestorePersistence => "Stored data recovered; invalid file(s) saved at",
        Key::PlaybackFailed => "Playback failed",
        Key::SavePersistenceFailed => "Could not save local data",
        Key::UnsupportedFile => "That file format is not supported",
        Key::InvalidFilePath => "The selected file path could not be read",
        Key::InvalidFolder => "The selected location is not a folder",
        Key::InvalidFolderPath => "The selected folder path could not be read",
        Key::AddedTrack => "track added",
        Key::AddedTracks => "tracks added",
        Key::ScanSummarySingular => "file could not be decoded and was skipped",
        Key::ScanSummary => "files could not be decoded and were skipped",
        Key::Favorited => "Added to favorites",
        Key::Unfavorited => "Removed from favorites",
        Key::NewPlaylist => "New playlist name",
        Key::CreatePlaylist => "Create",
        Key::AddCurrentTrack => "Add playing track",
        Key::RemoveFromPlaylist => "Remove",
        Key::MoveUp => "Move up",
        Key::MoveDown => "Move down",
        Key::DeletePlaylist => "Delete playlist",
        Key::ConfirmDeletePlaylist => "Select Delete playlist again to confirm",
        Key::NoPlaylists => "Create a playlist to organize your local music.",
        Key::MissingTrack => "Missing file",
        Key::WindowTitle => "Wavora",
        Key::WindowMinimize => "Minimize",
        Key::WindowMaximize => "Maximize",
        Key::WindowRestore => "Restore",
        Key::WindowClose => "Close window",
        Key::DefaultPlaylistName => "New Playlist",
        Key::CreatePlaylistFailed => "Could not create playlist",
        Key::DeletePlaylistFailed => "Could not delete playlist",
        Key::UpdatePlaylistFailed => "Could not update playlist",
        Key::ReorderPlaylistFailed => "Could not reorder playlist",
        Key::ReadPlaylistFailed => "Could not read playlist",
        Key::ReadPlaylistCoversFailed => "Could not read playlist covers",
        Key::PlaylistItemMissing => "This playlist item is missing from the library",
        Key::UpdatePlaybackHistoryFailed => "Could not update playback history",
        Key::ReadPlaybackHistoryFailed => "Could not read playback history",
        Key::UpdateFavoritesFailed => "Could not update favorites",
        Key::CatalogScanFailed => "Catalog scan failed",
        Key::CatalogRefreshFailed => "Catalog refresh failed",
        Key::CatalogUpdateFailed => "Catalog update failed",
        Key::LyricsVerifyBindingFailed => "Could not verify media binding",
        Key::CollapseLyrics => "Collapse",
        Key::EnterFullscreen => "Fullscreen (F11)",
        Key::ExitFullscreen => "Exit fullscreen (F11)",
        Key::Equalizer => "Equalizer & Effects",
        Key::EffectsOn => "On",
        Key::EffectsOff => "Off",
        Key::Preamp => "Preamp",
        Key::StereoWidth => "Stereo width",
        Key::SoftLimiter => "Limiter",
        Key::ResetEffects => "Reset effects",
        Key::EqPresetFlat => "Flat",
        Key::EqPresetBassBoost => "Bass",
        Key::EqPresetVocal => "Vocal",
        Key::EqPresetElectronic => "Electronic",
        Key::EqPresetAcoustic => "Acoustic",
        Key::EqPresetRock => "Rock",
        Key::EqPresetClassical => "Classical",
        Key::EqPresetLateNight => "Late Night",
        Key::EqPresetCustom => "Custom",
        Key::SfxEqualizerDesc => "Adjust gain, stereo width and peak limiting.",
        Key::AudioPath => "Playback signal path",
        Key::AudioSource => "Source",
        Key::AudioSink => "Output",
        Key::AudioResampled => "Resampled",
        Key::AudioSinkNote => {
            "Output is measured before the system mixer. The device rate may differ."
        }
        Key::AudioGaps => "Timestamp gaps",
        Key::AudioDrops => "Dropped buffers",
        Key::AnalysisDrops => "Skipped analyses",
        Key::WidthMono => "Mono",
        Key::WidthOriginal => "Original",
        Key::WidthWide => "Wide",
        Key::VolumePreview => "Volume preview",
        Key::FaderPreview => "EQ and stereo width faders when paused or stopped",
        Key::SoundFeedback => "Sound feedback",
        Key::SoftLimiterDesc => "Softens peaks above −0.9 dBFS.",
        Key::LimiterBypassed => "Idle while effects are bypassed.",
        Key::TimeStretchMode => "Speed processing",
        Key::MusicModeDesc => "Keeps pitch and preserves musical detail.",
        Key::SpeechModeDesc => "Keeps pitch and prioritizes clear speech.",
        Key::TapeModeDesc => "Pitch rises or falls with playback speed.",
        Key::AvSyncOffset => "VFX Timing Offset",
        Key::AvSyncOffsetDesc => {
            "Automatically detects active audio output latency; add -400..+600 ms relative VFX & lyrics trim (positive delays, negative advances)."
        }
        Key::VfxImportPack => "Import VFX pack (.wvfx)",
        Key::VfxImportFolder => "Import VFX folder",
        Key::VfxOpenFolder => "Open VFX folder",
        Key::VfxRescan => "Rescan VFX packs",
        Key::VfxUninstall => "Uninstall pack",
        Key::VfxRetry => "Retry",
        Key::VfxClearQuarantineRetry => "Clear quarantine & retry",
        Key::VfxUseDefault => "Use default",
        Key::VfxQuarantinedTag => "Quarantined",
        Key::VfxStageQuarantined => "Pack quarantined after previous crash",
        Key::VfxStageMissing => "Pack no longer found on disk",
        Key::VfxStageManifest => "Invalid manifest.toml",
        Key::VfxStageShaderCompile => "Shader compilation or ABI validation failed",
        Key::VfxStageGpuPipeline => "GPU pipeline initialization failed",
        Key::VfxStageRuntimeDispatch => "GPU frame dispatch failed",
        Key::VfxDiagnosticsTitle => "Skipped invalid VFX packs",
        Key::VfxInstalledToast => "Installed VFX pack",
        Key::VfxUpdatedToast => "Updated VFX pack",
        Key::VfxUninstalledToast => "Uninstalled VFX pack",
        Key::VfxInstallFailedToast => "Could not install VFX pack",
        Key::VfxStartupQuarantinedToast => {
            "Quarantined VFX pack after previous crash; reverted to default"
        }
        Key::VfxStartupMissingToast => "Saved VFX pack was not found; reverted to default",
        Key::VfxFallbackNoticeToast => "Visual effect unavailable; switched stage to safe display",
        Key::VfxOpenFolderFailedToast => "Could not open VFX folder",
        Key::VfxScannedCountToast => "VFX pack(s) scanned",
        Key::VfxDiagnosticsMore => "more invalid pack(s)",
        Key::VfxPortPausedSubtitle => {
            "Rendering is paused for this pack. Retry after fixing or switch to default."
        }
        Key::VfxRendererNotReadyTitle => "Visual Renderer Unavailable",
        Key::VfxRendererNotReadySubtitle => "Waiting for the GPU rendering context to initialize.",
        Key::VfxBatchInstallSummary => "VFX pack import finished",
    }
}

#[allow(clippy::too_many_lines, clippy::match_same_arms)]
const fn chinese(key: Key) -> &'static str {
    match key {
        Key::Home => "首页",
        Key::Songs => "歌曲",
        Key::Folders => "文件夹",
        Key::Stage => "律动背景",
        Key::UnknownArtist => "未知艺人",
        Key::VariousArtists => "群星",
        Key::ShuffleAll => "随机播放全部",
        Key::PlayFavorites => "播放喜欢",
        Key::ForYou => "今日为你推荐",
        Key::DailyMix => "每日推荐",
        Key::DailyMixHint => "按日固定的本地精选，每天换一批",
        Key::RefreshMix => "换一批",
        Key::ContinueListening => "继续上次",
        Key::MostPlayed => "最常听",
        Key::PlayAll => "播放全部",
        Key::PlaysSuffix => "次",
        Key::TodaysPicks => "今日精选",
        Key::GreetingHint => "来点本地音乐提提神吧",
        Key::SeeAll => "查看全部",
        Key::NoAlbums => "还没有专辑。扫描文件夹后专辑会出现在这里。",
        Key::OfflineReady => "离线 · 存储在本设备",
        Key::AppearanceLight => "浅色",
        Key::AppearanceDark => "深色",
        Key::AppearanceDesc => "跟随系统，或固定为浅色/深色。",
        Key::Interface => "界面",
        Key::InterfaceDesc => "外观、语言和播放列表布局。",
        Key::WelcomeTitle => "你的音乐，只在你的设备上",
        Key::WelcomeBody => {
            "Wavora 播放你本地已有的音乐文件。添加一个文件夹即可：不上传、不串流、不追踪。"
        }
        Key::Tracks(_) => "首",
        Key::Minutes => "分钟",
        Key::Play => "播放",
        Key::Pause => "暂停",
        Key::PreviousTrack => "上一首",
        Key::NextTrack => "下一首",
        Key::Recent => "最近播放",
        Key::AddMonitoredFolder => "添加音乐文件夹",
        Key::AddToFavorites => "添加到喜欢",
        Key::RemoveFromFavorites => "取消喜欢",
        Key::AddToPlaylist => "添加到歌单",
        Key::AddedToPlaylist => "已添加到",
        Key::RemovedFromPlaylist => "已移出",
        Key::AlreadyInPlaylist => "已在歌单中",
        Key::CopyPath => "复制路径",
        Key::PathCopied => "已复制路径",
        Key::RemoveFolder => "移除文件夹",
        Key::FolderRemoved => "已移除文件夹",
        Key::MonitoredFolders => "监听文件夹",
        Key::Reset => "重置",
        Key::ResetToDefault => "恢复默认值",
        Key::ResetDefaults => "恢复默认设置",
        Key::ResetDefaultsDesc => "将音量、播放模式、倍速、均衡器及歌单视图恢复为初始默认配置。",
        Key::DefaultsRestored => "已恢复默认设置",
        Key::LanguageDesc => "界面显示语言，或跟随系统区域设置。",
        Key::ScanningSectionDesc => "让本地曲库与磁盘变更保持同步。",
        Key::ScanCadence => "扫描时机",
        Key::ScanCadenceDesc => "自动同步新增、改标签或已移除的曲目。",
        Key::ManualRescan => "文件夹同步",
        Key::ManualRescanDesc => "同步监听文件夹中新增、修改和移除的曲目。",
        Key::AudioFiles => "音频",
        Key::LosslessAudio => "无损音频",
        Key::LossyAudio => "有损音频",
        Key::NoFoldersToScan => "添加文件夹后即可同步曲库。",
        Key::AddFilesShort => "添加文件",
        Key::AddFolderShort => "添加文件夹",
        Key::PlaybackSpeed => "播放速度",
        Key::StretchModeMusic => "音乐",
        Key::StretchModeSpeech => "人声",
        Key::StretchModeTape => "磁带",
        Key::SettingsLibrary => "音乐库",
        Key::SettingsVfx => "视效",
        Key::SettingsSfx => "音效",
        Key::SettingsSystem => "系统",
        Key::SystemSectionDesc => "隐私、存储路径与引擎详情。",
        Key::TrackInfo => "歌曲信息",
        Key::Format => "格式",
        Key::Location => "位置",
        Key::Mute => "静音",
        Key::Unmute => "取消静音",
        Key::RecentlyPlayed => "最近播放",
        Key::Library => "音乐库",
        Key::Favorites => "我喜欢",
        Key::Playlists => "歌单",
        Key::Lyrics => "歌词",
        Key::Scanning => "正在读取媒体信息…",
        Key::ScanPolicy => "音乐库扫描",
        Key::ScanPolicyStartup => "每次启动时",
        Key::ScanPolicyManual => "仅手动刷新",
        Key::RescanLibrary => "重新扫描音乐库",
        Key::RescanLibraryHint => "启动直接使用已存目录；重新扫描会整理新增、改标签与移除的文件",
        Key::AddFile => "添加音乐文件",
        Key::AddFolder => "添加音乐文件夹",
        Key::Settings => "设置",
        Key::AddMusicFolder => "＋ 添加音乐文件夹",
        Key::Albums(_) => "张专辑",
        Key::AlbumsTitle => "专辑",
        Key::Artists(_) => "位艺人",
        Key::Import => "导入",
        Key::SearchLibrary => "搜索你的音乐库…",
        Key::SearchFavorites => "搜索收藏…",
        Key::ClearSearch => "清除搜索",
        Key::AddAudioFiles => "添加音频文件…",
        Key::ManageFolders => "管理音乐文件夹",
        Key::EmptyLibrary => "还没有可播放的曲目。添加音乐文件夹即可开始。",
        Key::EmptyFavorites => "还没有收藏的歌曲",
        Key::EmptyFavoritesHint => "右键点击歌曲，选择“添加到喜欢”。",
        Key::BrowseSongs => "浏览歌曲",
        Key::NoMatchingTracks => "没有匹配的曲目",
        Key::NoMatchingTracksHint => "换一个歌名、艺人或专辑关键词试试。",
        Key::NoRecentTracks => "还没有播放记录，播放过的曲目会出现在这里。",
        Key::Title => "标题",
        Key::Artist => "艺人",
        Key::Album => "专辑",
        Key::Duration => "时长",
        Key::Appearance => "外观",
        Key::Live => "实时",
        Key::WaitingForAudio => "播放音乐，唤醒律动",
        Key::Language => "语言",
        Key::FollowSystem => "跟随系统",
        Key::English => "English",
        Key::SimplifiedChinese => "简体中文",
        Key::ConfigFile => "配置文件",
        Key::CatalogFile => "音乐目录数据库",
        Key::MusicFolders => "音乐文件夹",
        Key::NoMusicFolder => "尚未添加",
        Key::SupportedFormats => "支持的格式",
        Key::UpNext => "接下来播放",
        Key::Queue => "队列",
        Key::QueueHistory => "历史记录",
        Key::EmptyQueue => "队列为空",
        Key::EmptyQueueHistory => "当前队列暂无播放历史",
        Key::NothingPlaying => "没有正在播放的音乐",
        Key::AddLocalTrack => "添加本地曲目开始",
        Key::Volume => "音量",
        Key::Sequential => "顺序播放",
        Key::RepeatOne => "单曲重复",
        Key::Shuffle => "随机播放",
        Key::LyricsLoadFailed => "歌词载入失败",
        Key::RestorePersistence => "本地数据已恢复，损坏文件保存在",
        Key::PlaybackFailed => "播放失败",
        Key::SavePersistenceFailed => "保存本地数据失败",
        Key::UnsupportedFile => "暂不支持所选文件格式",
        Key::InvalidFilePath => "无法读取所选文件路径",
        Key::InvalidFolder => "所选位置不是文件夹",
        Key::InvalidFolderPath => "无法读取所选文件夹路径",
        Key::AddedTrack | Key::AddedTracks => "首曲目已加入",
        Key::ScanSummarySingular | Key::ScanSummary => "个文件无法解码，已跳过",
        Key::Favorited => "已收藏",
        Key::Unfavorited => "已取消收藏",
        Key::NewPlaylist => "新歌单名称",
        Key::CreatePlaylist => "创建",
        Key::AddCurrentTrack => "加入正在播放的曲目",
        Key::RemoveFromPlaylist => "移除",
        Key::MoveUp => "上移",
        Key::MoveDown => "下移",
        Key::DeletePlaylist => "删除歌单",
        Key::ConfirmDeletePlaylist => "再次选择“删除歌单”以确认",
        Key::NoPlaylists => "创建一个歌单，整理你的本地音乐。",
        Key::MissingTrack => "文件已丢失",
        Key::WindowTitle => "Wavora",
        Key::WindowMinimize => "最小化",
        Key::WindowMaximize => "最大化",
        Key::WindowRestore => "还原",
        Key::WindowClose => "关闭窗口",
        Key::DefaultPlaylistName => "新建歌单",
        Key::CreatePlaylistFailed => "无法创建歌单",
        Key::DeletePlaylistFailed => "无法删除歌单",
        Key::UpdatePlaylistFailed => "无法更新歌单",
        Key::ReorderPlaylistFailed => "无法调整歌单顺序",
        Key::ReadPlaylistFailed => "无法读取歌单",
        Key::ReadPlaylistCoversFailed => "无法读取歌单封面",
        Key::PlaylistItemMissing => "该歌单曲目已不在音乐库中",
        Key::UpdatePlaybackHistoryFailed => "无法更新播放历史",
        Key::ReadPlaybackHistoryFailed => "无法读取播放历史",
        Key::UpdateFavoritesFailed => "无法更新喜欢列表",
        Key::CatalogScanFailed => "曲库扫描失败",
        Key::CatalogRefreshFailed => "曲库刷新失败",
        Key::CatalogUpdateFailed => "曲库更新失败",
        Key::LyricsVerifyBindingFailed => "无法校验媒体绑定",
        Key::CollapseLyrics => "收起歌词页",
        Key::EnterFullscreen => "全屏播放 (F11)",
        Key::ExitFullscreen => "退出全屏 (F11)",
        Key::Equalizer => "均衡器与音效",
        Key::EffectsOn => "开启",
        Key::EffectsOff => "关闭",
        Key::Preamp => "前级增益",
        Key::StereoWidth => "声场宽度",
        Key::SoftLimiter => "防削波限幅",
        Key::ResetEffects => "重置音效",
        Key::EqPresetFlat => "平直",
        Key::EqPresetBassBoost => "低音",
        Key::EqPresetVocal => "人声",
        Key::EqPresetElectronic => "电子",
        Key::EqPresetAcoustic => "原声",
        Key::EqPresetRock => "摇滚",
        Key::EqPresetClassical => "古典",
        Key::EqPresetLateNight => "深夜",
        Key::EqPresetCustom => "自定义",
        Key::SfxEqualizerDesc => "调节均衡器、前级增益、声场宽度和限幅。",
        Key::AudioPath => "播放信号链",
        Key::AudioSource => "音源",
        Key::AudioSink => "输出",
        Key::AudioResampled => "已重采样",
        Key::AudioSinkNote => "输出参数取自系统混音器之前，设备实际采样率可能不同。",
        Key::AudioGaps => "时间戳缺口",
        Key::AudioDrops => "丢弃缓冲块",
        Key::AnalysisDrops => "跳过分析",
        Key::WidthMono => "单声道",
        Key::WidthOriginal => "原始宽度",
        Key::WidthWide => "加宽",
        Key::VolumePreview => "音量调节试听",
        Key::FaderPreview => "暂停或停止时的均衡器与声场宽度推子提示音",
        Key::SoundFeedback => "声音反馈",
        Key::SoftLimiterDesc => "柔和限制超过 −0.9 dBFS 的峰值。",
        Key::LimiterBypassed => "音效旁路时限幅器不生效。",
        Key::TimeStretchMode => "变速方式",
        Key::MusicModeDesc => "保持音高，保留和声与瞬态细节。",
        Key::SpeechModeDesc => "保持音高，优先保证人声清晰。",
        Key::TapeModeDesc => "加速时音调升高，减速时音调降低。",
        Key::AvSyncOffset => "视觉时序偏移",
        Key::AvSyncOffsetDesc => {
            "自动识别外放协议并补偿基础延迟；可在此基础上追加 -400..+600 ms 视觉与歌词偏移（正值延后，负值提前）。"
        }
        Key::VfxImportPack => "导入效果包 (.wvfx)",
        Key::VfxImportFolder => "导入效果文件夹",
        Key::VfxOpenFolder => "打开效果目录",
        Key::VfxRescan => "重新扫描效果",
        Key::VfxUninstall => "卸载效果包",
        Key::VfxRetry => "重试",
        Key::VfxClearQuarantineRetry => "解除隔离并重试",
        Key::VfxUseDefault => "切回默认",
        Key::VfxQuarantinedTag => "已隔离",
        Key::VfxStageQuarantined => "该效果包上次崩溃已被隔离",
        Key::VfxStageMissing => "磁盘上已找不到该效果包",
        Key::VfxStageManifest => "清单文件 manifest.toml 无效",
        Key::VfxStageShaderCompile => "着色器编译或 ABI 校验失败",
        Key::VfxStageGpuPipeline => "GPU 管线初始化失败",
        Key::VfxStageRuntimeDispatch => "GPU 帧渲染调度失败",
        Key::VfxDiagnosticsTitle => "以下效果包未能加载",
        Key::VfxInstalledToast => "已安装效果包",
        Key::VfxUpdatedToast => "已更新效果包",
        Key::VfxUninstalledToast => "已卸载效果包",
        Key::VfxInstallFailedToast => "效果包安装失败",
        Key::VfxStartupQuarantinedToast => "检测到视觉效果上次崩溃，已隔离并切回默认效果",
        Key::VfxStartupMissingToast => "上次使用的视觉效果已缺失，已切回默认效果",
        Key::VfxFallbackNoticeToast => "当前视觉效果加载失败，舞台已切换为安全显示",
        Key::VfxOpenFolderFailedToast => "无法打开视觉效果目录",
        Key::VfxScannedCountToast => "个视觉效果包已扫描",
        Key::VfxDiagnosticsMore => "个异常效果包未展开",
        Key::VfxPortPausedSubtitle => "已暂停该效果渲染，可重试或切回内置默认效果。",
        Key::VfxRendererNotReadyTitle => "视觉渲染器未就绪",
        Key::VfxRendererNotReadySubtitle => "正在等待 GPU 渲染上下文初始化。",
        Key::VfxBatchInstallSummary => "效果包导入完成",
    }
}

/// The bundled shader is localized here. External packs supply their own copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualThemeText {
    pub name: &'static str,
    pub subtitle: &'static str,
}

#[must_use]
pub const fn builtin_theme_text(language: Language) -> VisualThemeText {
    match language {
        Language::English => VisualThemeText {
            name: "Chroma Wave",
            subtitle: "Classic cosine shader driven by music",
        },
        Language::SimplifiedChinese => VisualThemeText {
            name: "流光渐变",
            subtitle: "随音乐三要素律动的经典余弦着色器",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_chinese_locale_variants() {
        assert_eq!(
            language_from_locale("zh_CN.UTF-8"),
            Language::SimplifiedChinese
        );
        assert_eq!(language_from_locale("zh-Hans"), Language::SimplifiedChinese);
        assert_eq!(
            language_from_locale("zh_CN:en_US"),
            Language::SimplifiedChinese
        );
        assert_eq!(language_from_locale("en_US.UTF-8"), Language::English);
    }

    #[test]
    fn catalog_units_follow_the_count_and_language() {
        for (key, singular, plural, chinese) in [
            (Key::Tracks as fn(usize) -> Key, "track", "tracks", "首"),
            (Key::Albums, "album", "albums", "张专辑"),
            (Key::Artists, "artist", "artists", "位艺人"),
        ] {
            for count in [0, 1, 2] {
                assert_eq!(
                    text(Language::English, key(count)),
                    if count == 1 { singular } else { plural }
                );
                assert_eq!(text(Language::SimplifiedChinese, key(count)), chinese);
            }
        }
    }

    #[test]
    fn catalog_has_both_languages() {
        assert_eq!(text(Language::English, Key::Library), "Library");
        assert_eq!(text(Language::SimplifiedChinese, Key::Library), "音乐库");
    }

    /// Both translation tables are exhaustive `match`es over `Key` (no `_`
    /// arm), so adding a key without translating it fails to compile. What
    /// that cannot catch is an empty or copy-paste-placeholder entry —
    /// guard the scan-policy strings added alongside `ScanPolicy::Manual`,
    /// which are the newest keys and the easiest to forget under both
    /// languages.
    #[test]
    fn scan_policy_strings_are_localized_in_both_languages() {
        for key in [
            Key::ScanPolicy,
            Key::ScanPolicyStartup,
            Key::ScanPolicyManual,
            Key::RescanLibrary,
            Key::RescanLibraryHint,
            Key::ScanningSectionDesc,
            Key::ScanCadence,
            Key::ScanCadenceDesc,
            Key::ManualRescan,
            Key::ManualRescanDesc,
            Key::AudioFiles,
            Key::LosslessAudio,
            Key::LossyAudio,
            Key::NoFoldersToScan,
            Key::AddFilesShort,
            Key::AddFolderShort,
            Key::AddedTrack,
            Key::AddedTracks,
            Key::ScanSummarySingular,
            Key::ScanSummary,
        ] {
            let english = text(Language::English, key);
            let chinese = text(Language::SimplifiedChinese, key);
            assert!(!english.is_empty(), "{key:?} missing English text");
            assert!(!chinese.is_empty(), "{key:?} missing Chinese text");
            assert_ne!(english, chinese, "{key:?} looks untranslated");
        }
    }

    #[test]
    fn bcp47_and_resolve_with_locale() {
        assert_eq!(Language::English.bcp47(), "en");
        assert_eq!(Language::SimplifiedChinese.bcp47(), "zh-Hans");
        assert_eq!(
            LanguagePreference::System.resolve_with_locale(Some("zh-CN")),
            Language::SimplifiedChinese
        );
        assert_eq!(
            LanguagePreference::System.resolve_with_locale(Some("en-US")),
            Language::English
        );
        assert_eq!(
            LanguagePreference::English.resolve_with_locale(Some("zh-CN")),
            Language::English
        );
    }

    #[test]
    fn window_title_is_brand_name() {
        assert_eq!(text(Language::English, Key::WindowTitle), "Wavora");
        assert_eq!(
            text(Language::SimplifiedChinese, Key::WindowTitle),
            "Wavora"
        );
    }

    #[test]
    fn error_strings_are_localized_in_both_languages() {
        for key in [
            Key::DefaultPlaylistName,
            Key::CreatePlaylistFailed,
            Key::DeletePlaylistFailed,
            Key::UpdatePlaylistFailed,
            Key::ReorderPlaylistFailed,
            Key::ReadPlaylistFailed,
            Key::ReadPlaylistCoversFailed,
            Key::PlaylistItemMissing,
            Key::UpdatePlaybackHistoryFailed,
            Key::ReadPlaybackHistoryFailed,
            Key::UpdateFavoritesFailed,
            Key::CatalogScanFailed,
            Key::CatalogRefreshFailed,
            Key::CatalogUpdateFailed,
            Key::LyricsVerifyBindingFailed,
        ] {
            let english = text(Language::English, key);
            let chinese = text(Language::SimplifiedChinese, key);
            assert!(!english.is_empty(), "{key:?} missing English text");
            assert!(!chinese.is_empty(), "{key:?} missing Chinese text");
            assert_ne!(english, chinese, "{key:?} looks untranslated");
        }
    }

    #[test]
    fn builtin_theme_is_localized() {
        let english = builtin_theme_text(Language::English);
        let chinese = builtin_theme_text(Language::SimplifiedChinese);
        for (en, zh) in [
            (english.name, chinese.name),
            (english.subtitle, chinese.subtitle),
        ] {
            assert!(!en.is_empty() && !zh.is_empty());
            assert!(!en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
            assert!(zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
        }
    }

    #[test]
    fn equalizer_strings_are_localized_in_both_languages() {
        for key in [
            Key::Equalizer,
            Key::EffectsOn,
            Key::EffectsOff,
            Key::Preamp,
            Key::StereoWidth,
            Key::SoftLimiter,
            Key::Reset,
            Key::ResetToDefault,
            Key::ResetEffects,
            Key::ResetDefaults,
            Key::ResetDefaultsDesc,
            Key::EqPresetFlat,
            Key::EqPresetBassBoost,
            Key::EqPresetVocal,
            Key::EqPresetElectronic,
            Key::EqPresetAcoustic,
            Key::EqPresetRock,
            Key::EqPresetClassical,
            Key::EqPresetLateNight,
            Key::EqPresetCustom,
            Key::SettingsVfx,
            Key::SettingsSfx,
            Key::SfxEqualizerDesc,
            Key::AudioPath,
            Key::AudioSource,
            Key::AudioSink,
            Key::AudioResampled,
            Key::AudioSinkNote,
            Key::AudioGaps,
            Key::AudioDrops,
            Key::AnalysisDrops,
            Key::WidthMono,
            Key::WidthOriginal,
            Key::WidthWide,
            Key::SoftLimiterDesc,
            Key::VolumePreview,
            Key::FaderPreview,
            Key::SoundFeedback,
            Key::LimiterBypassed,
            Key::TimeStretchMode,
            Key::MusicModeDesc,
            Key::SpeechModeDesc,
            Key::TapeModeDesc,
            Key::AvSyncOffset,
            Key::AvSyncOffsetDesc,
            Key::VfxImportPack,
            Key::VfxImportFolder,
            Key::VfxOpenFolder,
            Key::VfxRescan,
            Key::VfxUninstall,
            Key::VfxRetry,
            Key::VfxClearQuarantineRetry,
            Key::VfxUseDefault,
            Key::VfxQuarantinedTag,
            Key::VfxStageQuarantined,
            Key::VfxStageMissing,
            Key::VfxStageManifest,
            Key::VfxStageShaderCompile,
            Key::VfxStageGpuPipeline,
            Key::VfxStageRuntimeDispatch,
            Key::VfxDiagnosticsTitle,
            Key::VfxInstalledToast,
            Key::VfxUpdatedToast,
            Key::VfxUninstalledToast,
            Key::VfxInstallFailedToast,
            Key::VfxStartupQuarantinedToast,
            Key::VfxStartupMissingToast,
            Key::VfxFallbackNoticeToast,
            Key::VfxOpenFolderFailedToast,
            Key::VfxScannedCountToast,
            Key::VfxDiagnosticsMore,
            Key::VfxPortPausedSubtitle,
            Key::VfxRendererNotReadyTitle,
            Key::VfxRendererNotReadySubtitle,
            Key::VfxBatchInstallSummary,
        ] {
            let english = text(Language::English, key);
            let chinese = text(Language::SimplifiedChinese, key);
            assert!(!english.is_empty(), "{key:?} missing English text");
            assert!(!chinese.is_empty(), "{key:?} missing Chinese text");
            assert_ne!(english, chinese, "{key:?} looks untranslated");
        }
    }
}
