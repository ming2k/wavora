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

impl LanguagePreference {
    #[must_use]
    pub fn resolve(self) -> Language {
        match self {
            Self::System => system_language(),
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
    AppSubtitle,
    YourSpace,
    RecentlyPlayed,
    Library,
    Favorites,
    Playlists,
    Lyrics,
    VisualStage,
    Scanning,
    LazyVisuals,
    ScanPolicy,
    ScanPolicyStartup,
    ScanPolicyManual,
    RescanLibrary,
    RescanLibraryHint,
    Search,
    AddFile,
    AddFolder,
    Settings,
    ImmersiveListening,
    SoundInMotion,
    EmptyHomeDescription,
    AddMusicFolder,
    LibraryCard,
    VisualCard,
    EngineCard,
    LocalArchive,
    SystemDecode,
    LocalLibrary,
    Tracks,
    Albums,
    Artists,
    Import,
    SearchLibrary,
    Quit,
    EmptyLibrary,
    NoRecentTracks,
    Title,
    Artist,
    Album,
    Duration,
    VisualDescription,
    VisualFootnote,
    VisualPreview,
    VisualControls,
    OpenVisualStage,
    Subject,
    Ambient,
    SubjectEffects,
    SubjectEffect,
    SubjectEnabled,
    SubjectResponse,
    AmbientLayer,
    AmbientEnabled,
    Material,
    Placement,
    Appearance,
    MotionAndAudio,
    Live,
    Listening,
    WaitingForAudio,
    Loudness,
    Pitch,
    Centroid,
    Onset,
    Intensity,
    Motion,
    Depth,
    Glow,
    MaterialField,
    NoMaterial,
    Watercolor,
    Caustics,
    Aurora,
    Nebula,
    TextureScale,
    FieldMotion,
    NewVariation,
    LightSources,
    LightSource,
    AddLight,
    RemoveLight,
    Palette,
    FollowSubject,
    CustomColor,
    SourceShape,
    Circle,
    Oval,
    Beam,
    AspectRatio,
    Rotation,
    Falloff,
    Diffuse,
    Focused,
    Halo,
    Horizontal,
    Vertical,
    Radius,
    Strength,
    Hue,
    Saturation,
    Drift,
    AudioResponse,
    NoResponse,
    Energy,
    Bass,
    Midrange,
    Treble,
    ScaleResponse,
    StrengthResponse,
    AmbientHint,
    SettingsDescription,
    DefaultVolume,
    Language,
    FollowSystem,
    English,
    SimplifiedChinese,
    ConfigFile,
    StateFile,
    FavoritesFile,
    CatalogFile,
    MusicFolders,
    NoMusicFolder,
    SupportedFormats,
    UpNext,
    Queue,
    EmptyQueue,
    NothingPlaying,
    AddLocalTrack,
    Volume,
    PlaybackMode,
    Sequential,
    RepeatOne,
    Shuffle,
    NoLyrics,
    LyricsSidecarHint,
    ReloadLyrics,
    LyricsLoadFailed,
    RestorePersistence,
    PlaybackFailed,
    SavePersistenceFailed,
    UnsupportedFile,
    InvalidFilePath,
    InvalidFolder,
    InvalidFolderPath,
    AddedTracks,
    ScanSummary,
    Favorited,
    Unfavorited,
    NewPlaylist,
    CreatePlaylist,
    ListView,
    CoverView,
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
    VariousArtists,
    QuickActions,
    ShuffleAll,
    PlayFavorites,
    JumpBackIn,
    Rediscover,
    RediscoverHint,
    AllAlbums,
    SeeAll,
    NoAlbums,
    Back,
    OfflineReady,
    LastScanIdle,
    AppearanceLight,
    AppearanceDark,
    AppearanceDesc,
    Interface,
    WelcomeTitle,
    WelcomeBody,
    TracksInFolder,
    StageHint,
    Minutes,
    Play,
    Recent,
    AddMonitoredFolder,
    AddToFavorites,
    RemoveFromFavorites,
    AddToPlaylist,
    CopyPath,
    PathCopied,
    RemoveFolder,
    FolderRemoved,
    MonitoredFolders,
    PrivacyGuarantee,
    PrivacyModel,
    PureLocal,
    AudioEngine,
    GraphicsStack,
    StorageBackend,
    EngineSpecs,
    ResetDefaults,
    DefaultsRestored,
    DefaultVolumeDesc,
    LanguageDesc,
    LazyVisualsDesc,
    LibrarySectionDesc,
    OpenFineTune,
    OpenFineTuneDesc,
    PlaybackModeDesc,
    PlaybackSectionDesc,
    PlaybackSpeed,
    PlaybackSpeedDesc,
    PlaylistDisplayStyle,
    PlaylistDisplayStyleDesc,
    SettingsAll,
    SettingsLibrary,
    SettingsPlayback,
    SettingsSystem,
    SystemSectionDesc,
    VisualsSectionDesc,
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
        Key::Stage => "Stage",
        Key::VariousArtists => "Various artists",
        Key::QuickActions => "Quick actions",
        Key::ShuffleAll => "Shuffle all",
        Key::PlayFavorites => "Play favorites",
        Key::JumpBackIn => "Jump back in",
        Key::Rediscover => "Rediscover today",
        Key::RediscoverHint => "A fresh pick from your shelves every day",
        Key::AllAlbums => "All albums",
        Key::SeeAll => "See all",
        Key::NoAlbums => "No albums yet. Albums appear once your folders are scanned.",
        Key::Back => "Back",
        Key::OfflineReady => "Offline · stored on this device",
        Key::LastScanIdle => "Up to date",
        Key::AppearanceDark => "Dark",
        Key::AppearanceDesc => "Follow the desktop, or keep Wavora light or dark.",
        Key::Interface => "Interface",
        Key::WelcomeTitle => "Your music, on your machine",
        Key::WelcomeBody => {
            "Wavora plays the files you already own. Point it at a folder; nothing is uploaded, streamed or tracked."
        }
        Key::TracksInFolder => "tracks",
        Key::StageHint => "Lyrics and visuals, full screen",
        Key::Minutes => "min",
        Key::Play => "Play",
        Key::Recent => "Recent",
        Key::AddMonitoredFolder => "Add music folder",
        Key::AddToFavorites => "Add to favorites",
        Key::RemoveFromFavorites => "Remove from favorites",
        Key::AddToPlaylist => "Add to playlist",
        Key::CopyPath => "Copy path",
        Key::PathCopied => "Path copied",
        Key::RemoveFolder => "Remove folder",
        Key::FolderRemoved => "Folder removed",
        Key::MonitoredFolders => "Watched folders",
        Key::PrivacyGuarantee => "Pure local playback — no accounts, telemetry, or cloud sync.",
        Key::PrivacyModel => "Privacy",
        Key::PureLocal => "100% local & offline",
        Key::AudioEngine => "Audio engine",
        Key::GraphicsStack => "Graphics stack",
        Key::StorageBackend => "Library storage",
        Key::EngineSpecs => "Engine details",
        Key::ResetDefaults => "Reset to defaults",
        Key::DefaultsRestored => "Defaults restored",
        Key::DefaultVolumeDesc => "Starting volume for new sessions.",
        Key::LanguageDesc => "Interface language or follow the system locale.",
        Key::LazyVisualsDesc => "Freeze the visual stage while playback is paused.",
        Key::LibrarySectionDesc => "Watched folders, scan cadence, and catalog location.",
        Key::OpenFineTune => "Fine-tune stage",
        Key::OpenFineTuneDesc => "Open the live stage controls to adjust effects and lighting.",
        Key::PlaybackModeDesc => "Order in which tracks advance through the queue.",
        Key::PlaybackSectionDesc => "Volume, playback order, and speed.",
        Key::PlaybackSpeed => "Playback speed",
        Key::PlaybackSpeedDesc => "Adjust listening tempo without changing pitch.",
        Key::PlaylistDisplayStyle => "Playlist display",
        Key::PlaylistDisplayStyleDesc => "Show playlists as cover cards or a compact list.",
        Key::SettingsAll => "All",
        Key::SettingsLibrary => "Library",
        Key::SettingsPlayback => "Playback",
        Key::SettingsSystem => "System",
        Key::SystemSectionDesc => "Appearance, language, storage paths, and engine info.",
        Key::VisualsSectionDesc => "Stage rendering cadence and live visual customization.",
        Key::AppSubtitle => "LOCAL AUDIO SPACE",
        Key::YourSpace => "Home",
        Key::RecentlyPlayed => "Recently played",
        Key::Library => "Library",
        Key::Favorites => "Favorites",
        Key::Playlists => "Playlists",
        Key::Lyrics => "Lyrics",
        Key::VisualStage => "Visual stage",
        Key::Scanning => "Reading media metadata…",
        Key::LazyVisuals => "Freeze animated background while paused",
        Key::ScanPolicy => "Library scanning",
        Key::ScanPolicyStartup => "On every launch",
        Key::ScanPolicyManual => "Only when I rescan",
        Key::RescanLibrary => "Rescan library",
        Key::RescanLibraryHint => {
            "Launches with the saved catalog; rescans reconcile new, retagged, and removed files"
        }
        Key::Search => "Search music",
        Key::AddFile => "Add music file",
        Key::AddFolder => "Add music folder",
        Key::Settings => "Settings",
        Key::ImmersiveListening => "Immersive local listening",
        Key::SoundInMotion => "Your sound, in motion.",
        Key::EmptyHomeDescription => {
            "Add a local music folder to begin building your private listening space."
        }
        Key::AddMusicFolder => "+ Add music folder",
        Key::LibraryCard => "LIBRARY",
        Key::VisualCard => "VISUAL",
        Key::EngineCard => "ENGINE",
        Key::LocalArchive => "Your local sound archive",
        Key::SystemDecode => "Built-in decoding · native output",
        Key::LocalLibrary => "Local Library",
        Key::Tracks => "Tracks",
        Key::Albums => "albums",
        Key::Artists => "artists",
        Key::Import => "Import",
        Key::SearchLibrary => "Search your library...",
        Key::Quit => "Quit",
        Key::EmptyLibrary => "No playable tracks yet. Add a music folder to get started.",
        Key::NoRecentTracks => "Nothing played yet. Your recent tracks will appear here.",
        Key::Title => "Title",
        Key::Artist => "Artist",
        Key::Album => "Album",
        Key::Duration => "Time",
        Key::VisualDescription => {
            "Eleven subject effects turn frequency, pitch, loudness and transients into motion."
        }
        Key::VisualFootnote => {
            "Driven by 32-band PCM analysis, bass/mid/treble, dBFS loudness, pitch, centroid and onset."
        }
        Key::VisualPreview => "Audio-reactive stage",
        Key::VisualControls => "Visual controls",
        Key::OpenVisualStage => "Open visual stage",
        Key::Subject => "Subject",
        Key::Ambient => "Ambient",
        Key::SubjectEffects => "Subject layer",
        Key::SubjectEffect => "Subject effect",
        Key::SubjectEnabled => "Subject enabled",
        Key::SubjectResponse => "Subject response",
        Key::AmbientLayer => "Ambient layer",
        Key::AmbientEnabled => "Ambient light enabled",
        Key::Material => "Material",
        Key::Placement => "Placement and size",
        Key::Appearance => "Appearance",
        Key::MotionAndAudio => "Motion and audio",
        Key::Live => "Live",
        Key::Listening => "Listening to decoded PCM",
        Key::WaitingForAudio => "Play a track to wake the stage",
        Key::Loudness => "Loudness",
        Key::Pitch => "Pitch",
        Key::Centroid => "Centroid",
        Key::Onset => "Onset",
        Key::Intensity => "Response",
        Key::Motion => "Motion",
        Key::Depth => "Depth",
        Key::Glow => "Glow",
        Key::MaterialField => "Material field",
        Key::NoMaterial => "None",
        Key::Watercolor => "Watercolour diffusion",
        Key::Caustics => "Water caustics",
        Key::Aurora => "Aurora curtains",
        Key::Nebula => "Nebula clouds",
        Key::TextureScale => "Material scale",
        Key::FieldMotion => "Material drift",
        Key::NewVariation => "New material variation",
        Key::LightSources => "Light sources",
        Key::LightSource | Key::AppearanceLight => "Light",
        Key::AddLight => "+ Add light",
        Key::RemoveLight => "Remove light",
        Key::Palette => "Colour source",
        Key::FollowSubject => "Follow subject effect",
        Key::CustomColor => "Custom colour",
        Key::SourceShape => "Source shape",
        Key::Circle => "Circle",
        Key::Oval => "Oval area light",
        Key::Beam => "Directional beam",
        Key::AspectRatio => "Elongation",
        Key::Rotation => "Direction",
        Key::Falloff => "Falloff",
        Key::Diffuse => "Diffuse",
        Key::Focused => "Focused",
        Key::Halo => "Halo",
        Key::Horizontal => "Horizontal position",
        Key::Vertical => "Vertical position",
        Key::Radius => "Radius",
        Key::Strength => "Strength",
        Key::Hue => "Hue",
        Key::Saturation => "Saturation",
        Key::Drift => "Independent drift",
        Key::AudioResponse => "Audio response",
        Key::NoResponse => "Off",
        Key::Energy => "Energy",
        Key::Bass => "Bass",
        Key::Midrange => "Midrange",
        Key::Treble => "Treble",
        Key::ScaleResponse => "Audio size",
        Key::StrengthResponse => "Audio brightness",
        Key::AmbientHint => {
            "Ambient light is independent from the subject; the subject's own glow is controlled in the Subject tab. Sources may extend beyond the window so only their soft tail remains visible."
        }
        Key::SettingsDescription => "Playback and visual preferences are stored locally.",
        Key::DefaultVolume => "Default volume",
        Key::Language => "Language",
        Key::FollowSystem => "Follow system",
        Key::English => "English",
        Key::SimplifiedChinese => "简体中文",
        Key::ConfigFile => "Configuration",
        Key::StateFile => "Session state",
        Key::FavoritesFile => "Favorites data",
        Key::CatalogFile => "Music catalog",
        Key::MusicFolders => "Music folders",
        Key::NoMusicFolder => "None added",
        Key::SupportedFormats => "Built-in: FLAC · MP3 · M4A/AAC · Ogg Vorbis · WAV",
        Key::UpNext => "Up next",
        Key::Queue => "Queue",
        Key::EmptyQueue => "The queue is empty",
        Key::NothingPlaying => "Nothing playing",
        Key::AddLocalTrack => "Add a local track to begin",
        Key::Volume => "Volume",
        Key::PlaybackMode => "Playback mode",
        Key::Sequential => "Sequential",
        Key::RepeatOne => "Repeat one",
        Key::Shuffle => "Shuffle",
        Key::NoLyrics => "No synchronized lyrics for this track",
        Key::LyricsSidecarHint => "Add a .ttml sidecar next to the audio file.",
        Key::ReloadLyrics => "Reload lyrics",
        Key::LyricsLoadFailed => "Could not load lyrics",
        Key::RestorePersistence => "Stored data recovered; invalid file(s) saved at",
        Key::PlaybackFailed => "Playback failed",
        Key::SavePersistenceFailed => "Could not save local data",
        Key::UnsupportedFile => "That file format is not supported",
        Key::InvalidFilePath => "The selected file path could not be read",
        Key::InvalidFolder => "The selected location is not a folder",
        Key::InvalidFolderPath => "The selected folder path could not be read",
        Key::AddedTracks => "tracks added",
        Key::ScanSummary => "files could not be decoded and were skipped",
        Key::Favorited => "Added to favorites",
        Key::Unfavorited => "Removed from favorites",
        Key::NewPlaylist => "New playlist name",
        Key::CreatePlaylist => "Create",
        Key::ListView => "List",
        Key::CoverView => "Covers",
        Key::AddCurrentTrack => "Add playing track",
        Key::RemoveFromPlaylist => "Remove",
        Key::MoveUp => "Move up",
        Key::MoveDown => "Move down",
        Key::DeletePlaylist => "Delete playlist",
        Key::ConfirmDeletePlaylist => "Select Delete playlist again to confirm",
        Key::NoPlaylists => "Create a playlist to organize your local music.",
        Key::MissingTrack => "Missing file",
    }
}

#[allow(clippy::too_many_lines, clippy::match_same_arms)]
const fn chinese(key: Key) -> &'static str {
    match key {
        Key::Home => "首页",
        Key::Songs => "歌曲",
        Key::Folders => "文件夹",
        Key::Stage => "舞台",
        Key::VariousArtists => "群星",
        Key::QuickActions => "常用功能",
        Key::ShuffleAll => "随机播放全部",
        Key::PlayFavorites => "播放喜欢",
        Key::JumpBackIn => "最近常听",
        Key::Rediscover => "今日重温",
        Key::RediscoverHint => "每天从你的收藏里挑一些",
        Key::AllAlbums => "全部专辑",
        Key::SeeAll => "查看全部",
        Key::NoAlbums => "还没有专辑。扫描文件夹后专辑会出现在这里。",
        Key::Back => "返回",
        Key::OfflineReady => "离线 · 存储在本设备",
        Key::LastScanIdle => "已是最新",
        Key::AppearanceLight => "浅色",
        Key::AppearanceDark => "深色",
        Key::AppearanceDesc => "跟随系统，或固定为浅色/深色。",
        Key::Interface => "界面",
        Key::WelcomeTitle => "你的音乐，只在你的设备上",
        Key::WelcomeBody => {
            "Wavora 播放你本地已有的音乐文件。添加一个文件夹即可：不上传、不串流、不追踪。"
        }
        Key::TracksInFolder => "首",
        Key::StageHint => "歌词与视觉，全屏沉浸",
        Key::Minutes => "分钟",
        Key::Play => "播放",
        Key::Recent => "最近播放",
        Key::AddMonitoredFolder => "添加音乐文件夹",
        Key::AddToFavorites => "添加到喜欢",
        Key::RemoveFromFavorites => "取消喜欢",
        Key::AddToPlaylist => "添加到歌单",
        Key::CopyPath => "复制路径",
        Key::PathCopied => "已复制路径",
        Key::RemoveFolder => "移除文件夹",
        Key::FolderRemoved => "已移除文件夹",
        Key::MonitoredFolders => "监听文件夹",
        Key::PrivacyGuarantee => "纯本地离线播放——无账号、无遥测、无云端同步。",
        Key::PrivacyModel => "隐私模式",
        Key::PureLocal => "纯本地离线",
        Key::AudioEngine => "音频引擎",
        Key::GraphicsStack => "图形栈",
        Key::StorageBackend => "曲库存储",
        Key::EngineSpecs => "引擎信息",
        Key::ResetDefaults => "恢复默认设置",
        Key::DefaultsRestored => "已恢复默认设置",
        Key::DefaultVolumeDesc => "新会话启动时的默认音量。",
        Key::LanguageDesc => "界面显示语言，或跟随系统区域设置。",
        Key::LazyVisualsDesc => "暂停播放时冻结视觉舞台以节省资源。",
        Key::LibrarySectionDesc => "监听文件夹、扫描策略与曲库位置。",
        Key::OpenFineTune => "精调视觉舞台",
        Key::OpenFineTuneDesc => "打开实时舞台面板，微调特效与灯光。",
        Key::PlaybackModeDesc => "播放队列中曲目的切换顺序。",
        Key::PlaybackSectionDesc => "音量、播放模式与播放速度。",
        Key::PlaybackSpeed => "播放速度",
        Key::PlaybackSpeedDesc => "调整聆听倍速。",
        Key::PlaylistDisplayStyle => "歌单视图",
        Key::PlaylistDisplayStyleDesc => "以封面卡片或紧凑列表展示歌单。",
        Key::SettingsAll => "全部",
        Key::SettingsLibrary => "音乐库",
        Key::SettingsPlayback => "播放",
        Key::SettingsSystem => "系统",
        Key::SystemSectionDesc => "外观、语言、存储路径与引擎详情。",
        Key::VisualsSectionDesc => "舞台渲染策略与实时视觉定制。",
        Key::AppSubtitle => "本地声场",
        Key::YourSpace => "首页",
        Key::RecentlyPlayed => "最近播放",
        Key::Library | Key::LibraryCard => "音乐库",
        Key::Favorites => "我喜欢",
        Key::Playlists => "歌单",
        Key::Lyrics => "歌词",
        Key::VisualStage => "视觉舞台",
        Key::Scanning => "正在读取媒体信息…",
        Key::LazyVisuals => "暂停时冻结动态背景",
        Key::ScanPolicy => "音乐库扫描",
        Key::ScanPolicyStartup => "每次启动时",
        Key::ScanPolicyManual => "仅手动刷新时",
        Key::RescanLibrary => "重新扫描音乐库",
        Key::RescanLibraryHint => "启动直接使用已存目录；重新扫描会整理新增、改标签与移除的文件",
        Key::Search => "搜索音乐",
        Key::AddFile => "添加音乐文件",
        Key::AddFolder => "添加音乐文件夹",
        Key::Settings => "设置",
        Key::ImmersiveListening => "沉浸式本地聆听",
        Key::SoundInMotion => "让声音，流动起来。",
        Key::EmptyHomeDescription => "添加本地音乐文件夹，开始构建只属于你的聆听空间。",
        Key::AddMusicFolder => "＋ 添加音乐文件夹",
        Key::VisualCard => "视觉",
        Key::EngineCard => "引擎",
        Key::LocalArchive => "你的本地声音档案",
        Key::SystemDecode => "内置解码 · 原生输出",
        Key::LocalLibrary => "本地音乐库",
        Key::Tracks => "首曲目",
        Key::Albums => "张专辑",
        Key::Artists => "位艺人",
        Key::Import => "导入",
        Key::SearchLibrary => "搜索你的音乐库…",
        Key::Quit => "退出",
        Key::EmptyLibrary => "还没有可播放的曲目。添加音乐文件夹即可开始。",
        Key::NoRecentTracks => "还没有播放记录，播放过的曲目会出现在这里。",
        Key::Title => "标题",
        Key::Artist => "艺人",
        Key::Album => "专辑",
        Key::Duration => "时长",
        Key::VisualDescription => "十一种主体效果，把频率、音高、响度和瞬态变成不同的空间运动。",
        Key::VisualFootnote => {
            "由 32 段 PCM 频谱、低中高频、dBFS 响度、音高、频谱质心与瞬态共同驱动。"
        }
        Key::VisualPreview => "音频响应舞台",
        Key::VisualControls => "视觉控制",
        Key::OpenVisualStage => "打开视觉舞台",
        Key::Subject => "主体",
        Key::Ambient => "环境光",
        Key::SubjectEffects => "主体图层",
        Key::SubjectEffect => "主体效果",
        Key::SubjectEnabled => "启用主体",
        Key::SubjectResponse => "主体响应",
        Key::AmbientLayer => "环境光图层",
        Key::AmbientEnabled => "启用环境光",
        Key::Material => "材质",
        Key::Placement => "位置与尺寸",
        Key::Appearance => "外观",
        Key::MotionAndAudio => "运动与音频",
        Key::Live => "实时",
        Key::Listening => "正在解析 PCM 音频",
        Key::WaitingForAudio => "播放音乐，唤醒舞台",
        Key::Loudness => "响度",
        Key::Pitch => "音高",
        Key::Centroid => "频谱质心",
        Key::Onset => "瞬态",
        Key::Intensity => "响应强度",
        Key::Motion => "运动速率",
        Key::Depth => "空间纵深",
        Key::Glow => "辉光",
        Key::MaterialField => "氛围材质",
        Key::NoMaterial => "无",
        Key::Watercolor => "水彩浸染",
        Key::Caustics => "水面焦散",
        Key::Aurora => "极光帷幕",
        Key::Nebula => "星云雾气",
        Key::TextureScale => "材质尺度",
        Key::FieldMotion => "材质漂移",
        Key::NewVariation => "生成新的材质变化",
        Key::LightSources | Key::LightSource => "光源",
        Key::AddLight => "＋ 添加光源",
        Key::RemoveLight => "移除光源",
        Key::Palette => "颜色来源",
        Key::FollowSubject => "跟随主体配色",
        Key::CustomColor => "自定义颜色",
        Key::SourceShape => "光源形状",
        Key::Circle => "圆形",
        Key::Oval => "椭圆面积光",
        Key::Beam => "方向光束",
        Key::AspectRatio => "拉伸比例",
        Key::Rotation => "光源方向",
        Key::Falloff => "晕开样式",
        Key::Diffuse => "扩散",
        Key::Focused => "聚焦",
        Key::Halo => "光环",
        Key::Horizontal => "水平位置",
        Key::Vertical => "垂直位置",
        Key::Radius => "光晕半径",
        Key::Strength => "光源强度",
        Key::Hue => "色相",
        Key::Saturation => "饱和度",
        Key::Drift => "独立漂移",
        Key::AudioResponse => "音频响应",
        Key::NoResponse => "关闭",
        Key::Energy => "整体能量",
        Key::Bass => "低频",
        Key::Midrange => "中频",
        Key::Treble => "高频",
        Key::ScaleResponse => "音频尺寸响应",
        Key::StrengthResponse => "音频亮度响应",
        Key::AmbientHint => {
            "环境光与主体相互独立，主体自身的辉光由“主体”页控制。光源可以放在窗口外，只让柔和的光晕尾部进入画面。"
        }
        Key::SettingsDescription => "播放与视觉偏好只保存在本机。",
        Key::DefaultVolume => "默认音量",
        Key::Language => "语言",
        Key::FollowSystem => "跟随系统",
        Key::English => "English",
        Key::SimplifiedChinese => "简体中文",
        Key::ConfigFile => "配置文件",
        Key::StateFile => "会话状态",
        Key::FavoritesFile => "收藏数据",
        Key::CatalogFile => "音乐目录数据库",
        Key::MusicFolders => "音乐文件夹",
        Key::NoMusicFolder => "尚未添加",
        Key::SupportedFormats => "内置支持：FLAC · MP3 · M4A/AAC · Ogg Vorbis · WAV",
        Key::UpNext => "接下来播放",
        Key::Queue => "队列",
        Key::EmptyQueue => "队列为空",
        Key::NothingPlaying => "没有正在播放的音乐",
        Key::AddLocalTrack => "添加本地曲目开始",
        Key::Volume => "音量",
        Key::PlaybackMode => "播放模式",
        Key::Sequential => "顺序播放",
        Key::RepeatOne => "单曲重复",
        Key::Shuffle => "随机播放",
        Key::NoLyrics => "当前曲目没有同步歌词",
        Key::LyricsSidecarHint => "在音频文件旁添加 .ttml 歌词文件。",
        Key::ReloadLyrics => "重新载入歌词",
        Key::LyricsLoadFailed => "歌词载入失败",
        Key::RestorePersistence => "本地数据已恢复，损坏文件保存在",
        Key::PlaybackFailed => "播放失败",
        Key::SavePersistenceFailed => "保存本地数据失败",
        Key::UnsupportedFile => "暂不支持所选文件格式",
        Key::InvalidFilePath => "无法读取所选文件路径",
        Key::InvalidFolder => "所选位置不是文件夹",
        Key::InvalidFolderPath => "无法读取所选文件夹路径",
        Key::AddedTracks => "首曲目已加入",
        Key::ScanSummary => "个文件无法解码，已跳过",
        Key::Favorited => "已收藏",
        Key::Unfavorited => "已取消收藏",
        Key::NewPlaylist => "新歌单名称",
        Key::CreatePlaylist => "创建",
        Key::ListView => "列表",
        Key::CoverView => "封面",
        Key::AddCurrentTrack => "加入正在播放的曲目",
        Key::RemoveFromPlaylist => "移除",
        Key::MoveUp => "上移",
        Key::MoveDown => "下移",
        Key::DeletePlaylist => "删除歌单",
        Key::ConfirmDeletePlaylist => "再次选择“删除歌单”以确认",
        Key::NoPlaylists => "创建一个歌单，整理你的本地音乐。",
        Key::MissingTrack => "文件已丢失",
    }
}

/// Localized display copy for a built-in subject effect.
///
/// Visual rendering deliberately stays language-neutral; UI copy lives here
/// so switching languages never leaves a half-translated preset row behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualPresetText {
    pub name: &'static str,
    pub subtitle: &'static str,
    pub response: &'static str,
}

#[must_use]
#[allow(clippy::too_many_lines)]
pub const fn visual_preset_text(language: Language, index: usize) -> VisualPresetText {
    match language {
        Language::English => match index {
            0 => VisualPresetText {
                name: "Particle Veil",
                subtitle: "A folded particle fabric",
                response: "Pitch · mids · spectral centroid",
            },
            1 => VisualPresetText {
                name: "Pulse Tunnel",
                subtitle: "A low-frequency depth tunnel",
                response: "Bass · transients · loudness",
            },
            2 => VisualPresetText {
                name: "Orbital Core",
                subtitle: "Frequency in orbit",
                response: "Dominant frequency · treble · energy",
            },
            3 => VisualPresetText {
                name: "Spectral Void",
                subtitle: "A transient eclipse",
                response: "Spectrum · peak · transients",
            },
            4 => VisualPresetText {
                name: "Vinyl Halo",
                subtitle: "Loudness etched into grooves",
                response: "Loudness · bass · spectrum",
            },
            5 => VisualPresetText {
                name: "Star River",
                subtitle: "A three-band flow field",
                response: "Bass · mids · treble",
            },
            6 => VisualPresetText {
                name: "Prism Ribbons",
                subtitle: "Layered spectrum ribbons in depth",
                response: "Spectrum · energy · centroid",
            },
            7 => VisualPresetText {
                name: "Luminous Bloom",
                subtitle: "A radial flower of sound",
                response: "Spectrum · pitch · transients",
            },
            8 => VisualPresetText {
                name: "Ripple Field",
                subtitle: "A point surface carrying concentric waves",
                response: "Spectrum · transients · energy",
            },
            9 => VisualPresetText {
                name: "Particle Terrain",
                subtitle: "A glowing landscape of travelling ridges",
                response: "Spectrum · bass · energy",
            },
            _ => VisualPresetText {
                name: "Cover Relief",
                subtitle: "Album artwork fragmented across rising columns",
                response: "Artwork · spectrum · bass · transients",
            },
        },
        Language::SimplifiedChinese => match index {
            0 => VisualPresetText {
                name: "粒子帷幕",
                subtitle: "折叠的粒子织面",
                response: "音高 · 中频 · 频谱质心",
            },
            1 => VisualPresetText {
                name: "脉冲隧道",
                subtitle: "低频塑造纵深",
                response: "低频 · 瞬态 · 响度",
            },
            2 => VisualPresetText {
                name: "轨道核心",
                subtitle: "让频率进入轨道",
                response: "主频 · 高频 · 能量",
            },
            3 => VisualPresetText {
                name: "频谱虚空",
                subtitle: "瞬态掠过日蚀",
                response: "频谱 · 峰值 · 瞬态",
            },
            4 => VisualPresetText {
                name: "黑胶光环",
                subtitle: "把响度刻进声槽",
                response: "响度 · 低频 · 频谱",
            },
            5 => VisualPresetText {
                name: "星河",
                subtitle: "三频交织的流场",
                response: "低频 · 中频 · 高频",
            },
            6 => VisualPresetText {
                name: "棱镜飘带",
                subtitle: "层叠在纵深中的频谱飘带",
                response: "频谱 · 能量 · 频谱质心",
            },
            7 => VisualPresetText {
                name: "流光花",
                subtitle: "由声音绽放的径向花朵",
                response: "频谱 · 音高 · 瞬态",
            },
            8 => VisualPresetText {
                name: "涟漪场",
                subtitle: "同心波掠过粒子曲面",
                response: "频谱 · 瞬态 · 能量",
            },
            9 => VisualPresetText {
                name: "粒子地形",
                subtitle: "发光山脊持续穿行",
                response: "频谱 · 低频 · 能量",
            },
            _ => VisualPresetText {
                name: "封面浮雕",
                subtitle: "完整封面分散投影在起伏柱阵上",
                response: "封面 · 频谱 · 低频 · 瞬态",
            },
        },
    }
}

/// User-facing copy for a bundled visual theme.
#[must_use]
#[allow(clippy::too_many_lines)]
pub const fn visual_theme_text(language: Language, index: usize) -> VisualPresetText {
    match language {
        Language::English => match index {
            0 => VisualPresetText {
                name: "Clear Night",
                subtitle: "A pure drifting starfield",
                response: "A few stars swell with the bass",
            },
            1 => VisualPresetText {
                name: "Veil",
                subtitle: "Folded particles under a teal light",
                response: "Pitch · mids · spectral centroid",
            },
            2 => VisualPresetText {
                name: "Ember Tunnel",
                subtitle: "A warm tunnel of low-frequency depth",
                response: "Bass · transients · loudness",
            },
            3 => VisualPresetText {
                name: "Orbit",
                subtitle: "Frequency in orbit over an ocean wash",
                response: "Dominant frequency · treble · energy",
            },
            4 => VisualPresetText {
                name: "Void",
                subtitle: "A transient eclipse in violet",
                response: "Spectrum · peak · transients",
            },
            5 => VisualPresetText {
                name: "Vinyl",
                subtitle: "Loudness etched into golden grooves",
                response: "Loudness · bass · spectrum",
            },
            6 => VisualPresetText {
                name: "Star River",
                subtitle: "A three-band flow over night haze",
                response: "Bass · mids · treble",
            },
            7 => VisualPresetText {
                name: "Prism",
                subtitle: "Spectrum ribbons blooming magenta",
                response: "Spectrum · energy · centroid",
            },
            8 => VisualPresetText {
                name: "Bloom",
                subtitle: "A radial flower of sound",
                response: "Spectrum · pitch · transients",
            },
            9 => VisualPresetText {
                name: "Ripple",
                subtitle: "Concentric waves on a silver field",
                response: "Spectrum · transients · energy",
            },
            10 => VisualPresetText {
                name: "Terrain",
                subtitle: "Sunset ridges of travelling particles",
                response: "Spectrum · pitch · energy",
            },
            _ => VisualPresetText {
                name: "Cover Relief",
                subtitle: "The artwork carried into the stage",
                response: "Spectrum · bass · artwork",
            },
        },
        Language::SimplifiedChinese => match index {
            0 => VisualPresetText {
                name: "静夜",
                subtitle: "纯粹流动的星光",
                response: "少数星辰随低音明灭",
            },
            1 => VisualPresetText {
                name: "薄纱",
                subtitle: "青色光晕下的粒子褶皱",
                response: "音高 · 中频 · 频谱质心",
            },
            2 => VisualPresetText {
                name: "余烬隧道",
                subtitle: "暖色低频深度隧道",
                response: "低音 · 瞬态 · 响度",
            },
            3 => VisualPresetText {
                name: "轨道",
                subtitle: "海洋光晕中的频率轨道",
                response: "主频 · 高频 · 能量",
            },
            4 => VisualPresetText {
                name: "虚空",
                subtitle: "紫色瞬态食相",
                response: "频谱 · 峰值 · 瞬态",
            },
            5 => VisualPresetText {
                name: "黑胶",
                subtitle: "刻入金色纹路的响度",
                response: "响度 · 低音 · 频谱",
            },
            6 => VisualPresetText {
                name: "星河",
                subtitle: "夜霭之上的三段流场",
                response: "低音 · 中频 · 高频",
            },
            7 => VisualPresetText {
                name: "棱镜",
                subtitle: "品红绽放的频谱缎带",
                response: "频谱 · 能量 · 质心",
            },
            8 => VisualPresetText {
                name: "绽放",
                subtitle: "声音的花冠",
                response: "频谱 · 音高 · 瞬态",
            },
            9 => VisualPresetText {
                name: "涟漪",
                subtitle: "银色场上的同心波",
                response: "频谱 · 瞬态 · 能量",
            },
            10 => VisualPresetText {
                name: "地形",
                subtitle: "落日余烬般的粒子山脊",
                response: "频谱 · 音高 · 能量",
            },
            _ => VisualPresetText {
                name: "封面浮雕",
                subtitle: "把封面带进舞台",
                response: "频谱 · 低音 · 封面",
            },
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
        ] {
            let english = text(Language::English, key);
            let chinese = text(Language::SimplifiedChinese, key);
            assert!(!english.is_empty(), "{key:?} missing English text");
            assert!(!chinese.is_empty(), "{key:?} missing Chinese text");
            assert_ne!(english, chinese, "{key:?} looks untranslated");
        }
    }

    #[test]
    fn visual_presets_are_fully_localized() {
        for index in 0..11 {
            let english = visual_preset_text(Language::English, index);
            assert!(
                !english
                    .name
                    .chars()
                    .chain(english.subtitle.chars())
                    .chain(english.response.chars())
                    .any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character))
            );
            let chinese = visual_preset_text(Language::SimplifiedChinese, index);
            assert!(
                chinese
                    .name
                    .chars()
                    .chain(chinese.subtitle.chars())
                    .chain(chinese.response.chars())
                    .any(|character| ('\u{4e00}'..='\u{9fff}').contains(&character))
            );
        }
    }
}
