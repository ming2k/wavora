use crate::config::{AppConfig, PersistenceError, PersistenceStore, ScanPolicy};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use thiserror::Error;
use wavora_domain::{
    AudioEffects, EqualizerPreset, LyricsContent, LyricsDocument, PlaybackMode, PlaybackQueue,
    PlaybackSpeed, PlaybackState, Playlist, PlaylistId, TimeStretchMode, Track, TrackId,
};
use wavora_i18n::{Key, Language, LanguagePreference, text};
use wavora_library::{Catalog, CatalogError, MostPlayedTrack, PlaylistEntry};
use wavora_media::{
    AudioController, AudioError, AudioEvent, AudioFeatures, LibraryEvent, LibraryScanner,
    ScanScope, ScannedTrack, file_uri_to_path, is_supported_audio, load_lyrics, path_to_file_uri,
};
use wavora_visuals::SharedVisualState;

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Persistence(#[from] PersistenceError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error("failed to start a background worker: {0}")]
    Worker(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Landing page: quick actions and shelves drawn from the local library.
    Home,
    Recent,
    Library,
    /// Album shelf, or one album's tracks when an album is selected.
    Albums,
    Favorites,
    Playlists,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    Volume,
    Fader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Interface,
    Library,
    Sfx,
    Vfx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackInfoTab {
    #[default]
    Details,
    Lyrics,
}

impl TrackInfoTab {
    #[must_use]
    pub const fn as_index(self) -> usize {
        match self {
            Self::Details => 0,
            Self::Lyrics => 1,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Lyrics,
            _ => Self::Details,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackModeToast {
    pub mode: PlaybackMode,
    pub opacity: f32,
    pub offset_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSpeedToast {
    pub speed: PlaybackSpeed,
    pub opacity: f32,
    pub offset_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransientToast<'a> {
    pub message: &'a str,
    pub is_error: bool,
    pub opacity: f32,
    pub offset_y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueSource {
    /// Explicit file selection or a queue with manually appended tracks.
    Selection,
    /// All songs in the library (`Songs` view).
    Library,
    /// Favorited songs (`Favorites` view).
    Favorites,
    /// Recently played tracks (`Recent` view).
    Recent,
    /// Fixed daily mix (`Home` view).
    DailyMix,
    /// Most played tracks (`Home` view).
    MostPlayed,
    /// A single album (`Albums` view).
    Album { key: String, title: String },
    /// A user-created custom playlist (`Playlists` view).
    Playlist(PlaylistId),
}

const TABLE_ACTIVATION_INTERVAL: Duration = Duration::from_millis(400);
const RECENT_TRACK_LIMIT: usize = 100;
const MOST_PLAYED_LIMIT: usize = 24;
const MOST_PLAYED_MIN_PLAYS: u64 = 2;
pub const DAILY_MIX_LIMIT: usize = 20;
const DAY_CHECK_INTERVAL: Duration = Duration::from_secs(60);
const MODE_TOAST_ENTER: Duration = Duration::from_millis(180);
const MODE_TOAST_HOLD: Duration = Duration::from_millis(900);
const MODE_TOAST_EXIT: Duration = Duration::from_millis(420);
const TOAST_ENTER: Duration = Duration::from_millis(180);
const TOAST_SUCCESS_HOLD: Duration = Duration::from_millis(2_600);
const TOAST_ERROR_HOLD: Duration = Duration::from_millis(4_600);
const TOAST_EXIT: Duration = Duration::from_millis(260);
const QUEUE_PANEL_TRANSITION_SECONDS: f32 = 0.28;
/// Natural frequency (rad/s) for the critically-damped Lyrics curtain spring
/// when rising from the bottom player bar (lush, unhurried deceleration).
const LYRICS_SHEET_OPEN_OMEGA: f32 = 15.0;
/// Natural frequency (rad/s) for the critically-damped Lyrics curtain spring
/// when dismissing downward (snappier, decisive exit).
const LYRICS_SHEET_CLOSE_OMEGA: f32 = 19.0;
/// Settle position tolerance for the Lyrics curtain spring.
const LYRICS_SHEET_SETTLE_EPSILON: f32 = 0.0015;
/// Settle velocity tolerance for the Lyrics curtain spring.
const LYRICS_SHEET_VELOCITY_EPSILON: f32 = 0.004;
/// Idle delay before fullscreen stage chrome fades out to reveal an
/// unobstructed rhythm/lyrics stage.
const FULLSCREEN_CHROME_IDLE_DELAY: Duration = Duration::from_secs(3);
/// Exponential fade rate (1/s) for fullscreen stage chrome reveal/hide.
const FULLSCREEN_CHROME_FADE_RATE: f32 = 8.0;
/// Epsilon for snapping fullscreen stage chrome opacity to 0.0 or 1.0.
const FULLSCREEN_CHROME_OPACITY_EPSILON: f32 = 0.005;
/// The elapsed-time text renders whole seconds, so it changes at this
/// granularity; anything finer is invisible and must not cost a present
/// (ADR-0007).
const TRANSPORT_TEXT_QUANTUM_MS: u64 = 1_000;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableActivationTarget {
    Library {
        favorites_only: bool,
        track_id: TrackId,
    },
    Recent {
        track_id: TrackId,
    },
    Playlist {
        playlist_id: PlaylistId,
        entry_id: i64,
    },
}

#[derive(Debug, Default)]
struct TableActivationTracker {
    selected: Option<TableActivationTarget>,
    pending: Option<(TableActivationTarget, Instant)>,
}

impl TableActivationTracker {
    fn register(&mut self, target: TableActivationTarget, now: Instant) -> bool {
        self.selected = Some(target);
        let activates = self.pending.is_some_and(|(pending, clicked_at)| {
            pending == target
                && now.saturating_duration_since(clicked_at) <= TABLE_ACTIVATION_INTERVAL
        });
        self.pending = (!activates).then_some((target, now));
        activates
    }
}

#[derive(Clone, Copy, Default)]
enum TimelineDrag {
    #[default]
    Idle,
    Preview(f32),
    /// Ignore further slider changes from a press that outlived its track.
    Cancelled,
}

#[allow(clippy::struct_excessive_bools)]
pub struct App {
    /// The catalogue. Private on purpose: three derived structures
    /// (`track_index`, `track_search_keys`, `derived.stats`) are aligned with
    /// this slice, and a write that skipped them would desynchronize the id
    /// map, the search filter, and the header counters independently. Reads go
    /// through [`App::tracks`]; every mutation goes through
    /// [`App::insert_track`] or [`App::replace_tracks`], which is the only
    /// way to keep all four in step — enforced by the compiler rather than by
    /// a comment a future caller has to notice.
    tracks: Vec<Track>,
    /// `TrackId` → index into [`App::tracks`], kept in lockstep by
    /// `insert_track`/`replace_tracks` so bulk-scan inserts stay O(1)
    /// (a linear `position()` per event is O(N) per frame at 60 Hz and
    /// quadratic over a scan of a five-digit library).
    track_index: HashMap<TrackId, usize>,
    /// Lowercased `artist\ttitle\talbum` per track, aligned with
    /// [`App::tracks`]; the search filter matches against these instead of
    /// re-lowercasing (and re-allocating) every field of every track on
    /// each rebuild of the visible-indices cache.
    track_search_keys: Vec<String>,
    pub recent: Vec<Track>,
    pub most_played: Vec<MostPlayedTrack>,
    pub current_index: Option<usize>,
    pub playback_state: PlaybackState,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub seek_ratio: f32,
    /// Only this timeline can update position, analysis and EOS. A prepared
    /// successor becomes current once its audible transition is accepted.
    position_epoch: u64,
    /// State changes from the current load remain valid across seeks.
    load_epoch: u64,
    pub volume: f32,
    pub playback_mode: PlaybackMode,
    pub playback_speed: PlaybackSpeed,
    pub time_stretch_mode: TimeStretchMode,
    pub audio_effects: AudioEffects,
    pub view: View,
    pub search: String,
    pub scanning: bool,
    pub language: Language,
    system_locale: Option<String>,
    pub settings_category: SettingsCategory,
    audio_features: AudioFeatures,
    active_scans: usize,
    scanning_selection: bool,
    index_maintenance: library::IndexMaintenance,
    artwork_generation: u64,
    config: AppConfig,
    persistence_store: PersistenceStore,
    catalog: Catalog,
    playlists: Vec<Playlist>,
    playlist_previews: HashMap<PlaylistId, PlaylistPreview>,
    playlist_detail: Option<playlists::PlaylistDetail>,
    scanner: LibraryScanner,
    audio: AudioController,
    playback_io: playback_io::PlaybackIo,
    diagnostics: Option<wavora_media::PlaybackDiagnostics>,
    continuation: Option<(u64, TrackId)>,
    persistence_saver: crate::persistence::PersistenceSaver,
    playback_queue: PlaybackQueue,
    queue_source: QueueSource,
    queue_panel_open: bool,
    queue_panel_progress: f32,
    queue_tab: usize,
    track_info_tab: TrackInfoTab,
    /// Whether the full-window Lyrics curtain overlay is requested open.
    lyrics_sheet_open: bool,
    /// Critically-damped spring progress for the Lyrics curtain overlay
    /// (`0.0` = offscreen below, `1.0` = docked flush at the top).
    lyrics_sheet_progress: f32,
    /// Normalized velocity (units/sec) of the Lyrics curtain spring so
    /// mid-flight open/close reversals stay C1-continuous without jumping.
    lyrics_sheet_velocity: f32,
    /// Confirmed by the window host. Requests never change the layout directly.
    stage_fullscreen: bool,
    stage_request: Option<visual::StageRequest>,
    /// Whether entering fullscreen automatically opened the Lyrics curtain,
    /// so exiting fullscreen restores the previous page cleanly.
    fullscreen_opened_lyrics: bool,
    /// Last time pointer/wheel/toggle activity occurred while fullscreen.
    fullscreen_last_activity: Instant,
    /// Current smoothed opacity (`0.0..=1.0`) for auto-hiding fullscreen stage chrome.
    fullscreen_chrome_opacity: f32,
    /// Whether the pointer is currently hovering over an interactive fullscreen
    /// chrome region (top bar or floating pill). Reset each tick and re-marked
    /// during `ui::build` so hovered controls never fade out under the cursor.
    fullscreen_chrome_hovered: bool,
    table_activation: TableActivationTracker,
    lyrics: Option<lyrics::CurrentLyrics>,
    lyrics_error: Option<(TrackId, wavora_media::LyricsLoadError)>,
    pub lyrics_scroll_current: f32,
    pub lyrics_scroll_target: f32,
    lyrics_scroll_velocity: f32,
    lyrics_scroll_initialized: bool,
    lyrics_drag_active: bool,
    lyrics_drag_start_y: f32,
    lyrics_drag_start_scroll: f32,
    lyrics_drag_moved: bool,
    position_synced_at: Instant,
    /// True only once hardware position polls confirm audible clock movement
    /// past the current anchor (or on gapless continuation), gating wall-clock
    /// extrapolation during preroll, post-seek flush, and sink-latency drain
    /// (ADR-0027 `INV-SYNC-07`).
    clock_advancing: bool,
    /// Monotonic display floor absorbing minor backward poll jitter without
    /// ever ratcheting `position_ms` ahead of hardware truth.
    clock_floor_ms: u64,
    last_frame_dt: f32,
    pointer_pos: (f32, f32),
    pointer_left_down: bool,
    pointer_left_pressed: bool,
    pointer_left_released: bool,
    visuals: SharedVisualState,
    derived: DerivedCaches,
    daily_mix: DailyMixCache,
    albums: albums::AlbumShelf,
    selected_album: Option<(String, View)>,
    loaded_uri: Option<String>,
    autoplay_uri: Option<String>,
    dirty_persistence: bool,
    persistence_save_due: Instant,
    last_frame: Instant,
    /// Whether the current frame's visual stage actually changed content.
    /// The build callback consults this (via `animation_pending`) to decide
    /// [`portico_window::record_mark_static`]: a stage tick records; the
    /// in-between frames the event loop still runs are declared static so
    /// Optics skips
    /// the present entirely instead of burning render-engine time on a
    /// pixel-identical frame.
    visual_frame_changed: bool,
    visual_clock: helpers::StageClock,
    /// Wheel-step delta of the current frame, captured from the input
    /// snapshot for scroll-adjust widgets (the portico-ui primitive that used
    /// to read it internally was removed with the compound-widget cull).
    wheel_scroll_y: f32,
    /// Whether the playhead crossed a visible quantum since the last presented
    /// frame. Recomputed once per tick by `update_transport_advance`, which is
    /// what keeps the present rate a function of visible change rather than of
    /// transport state (ADR-0007).
    transport_advanced: bool,
    /// One-shot: a transport mutation (load, seek, pause, stop) changed what
    /// the player bar shows and must be presented regardless of quantization.
    transport_changed: bool,
    /// The playhead that was last presented, i.e. the baseline the quantum is
    /// measured against.
    presented_position_ms: u64,
    /// Drawn width of the timeline, reported by the presentation layer; the
    /// knob's one-pixel quantum is derived from it.
    timeline_width_px: f32,
    timeline_drag: TimelineDrag,
    toast: Option<(String, Instant)>,
    toast_is_error: bool,
    playback_mode_toast: Option<(PlaybackMode, Instant)>,
    playback_speed_toast: Option<(PlaybackSpeed, Instant)>,
    last_audible_volume: f32,
    pub text_input_focused: bool,
    animation_callback: Option<fn()>,
    pub display_size: (f32, f32),
    /// The track whose row context menu is open, or `None`. One slot, because
    /// two anchors cannot both be the answer to "what did I right-click".
    /// Cleared on view change, playback restart, and when the row it names
    /// leaves the catalog.
    track_menu: Option<TrackMenuTarget>,
    track_menu_requested: bool,
    table_press: menu::TablePress,
    /// Cached user-playlist memberships for the last inspected track so the
    /// playlist picker renders checkmarks without querying SQLite every frame.
    playlist_memberships: Option<(TrackId, HashSet<PlaylistId>)>,
    catalog_version: i64,
    catalog_checked: Instant,
    playlists_changed: bool,
    /// A source path the UI must place on the system clipboard. The request
    /// travels through the app as data because only `wavora-ui` holds the
    /// frame that owns the clipboard interface.
    path_clipboard_request: Option<String>,
}

impl App {
    #[must_use]
    pub fn back_target(&self) -> Option<View> {
        match self.view {
            View::Recent => Some(View::Home),
            View::Albums => self.selected_album.as_ref().map(|(_, origin)| *origin),
            View::Playlists if self.playlist_detail_open() => Some(View::Playlists),
            _ => None,
        }
    }

    pub fn go_back(&mut self) {
        let Some(target) = self.back_target() else {
            return;
        };
        match self.view {
            View::Albums => self.close_album(),
            View::Playlists => self.close_playlist_detail(),
            _ => {}
        }
        self.view = target;
    }

    pub fn set_animation_callback(&mut self, callback: fn()) {
        self.animation_callback = Some(callback);
    }

    pub fn request_animation_frame(&self) {
        if let Some(callback) = self.animation_callback {
            callback();
        }
    }

    pub fn set_display_size(&mut self, width: f32, height: f32) {
        self.display_size = (width, height);
    }

    #[must_use]
    pub const fn display_size(&self) -> (f32, f32) {
        self.display_size
    }

    #[must_use]
    pub const fn track_info_tab(&self) -> TrackInfoTab {
        self.track_info_tab
    }

    pub fn set_track_info_tab(&mut self, tab: TrackInfoTab) {
        self.track_info_tab = tab;
    }

    pub fn set_search(&mut self, search: impl Into<String>) {
        self.search = search.into();
    }

    pub fn set_settings_category(&mut self, category: SettingsCategory) {
        if self.settings_category != category {
            self.settings_category = category;
            self.sync_audio_analysis();
        }
    }
}

/// A track can appear on more than one Home shelf at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeShelf {
    Recent,
    MostPlayed,
    DailyMix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuOrigin {
    Table(View),
    Home(HomeShelf),
    PlaylistEntry(i64),
    QueuePosition(usize),
}

/// Which track a row context menu belongs to, and where it was opened from.
///
/// The anchor is stored as plain numbers rather than a `Rect` because
/// `wavora-app` is headless: it must not link presentation types to describe
/// a point on screen that only the UI layer will draw at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackMenuTarget {
    origin: MenuOrigin,
    pub track_id: TrackId,
    /// Pointer anchor or fallback row rectangle in logical pixels.
    /// Kept for the menu's lifetime so a scrolling table
    /// cannot drag its own popup along with it.
    pub anchor: (f32, f32, f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    TogglePlayback,
    Previous,
    Next,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    ToggleFavorite,
    ToggleFullscreen,
    LeaveVisualStage,
    CyclePlaybackSpeed,
    CyclePlaybackSpeedReverse,
}

/// Library-wide header statistics.
///
/// Both numbers are *distinct-name* counts over the whole library, so they
/// cannot be answered from a length: they need name bookkeeping over every
/// track. A refcounted name index alongside [`App`] maintains them
/// incrementally, so reading them costs two `len()` calls, never a walk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CatalogStats {
    pub albums: usize,
    pub artists: usize,
}

/// Refcounted distinct album and artist names, maintained alongside
/// [`App::tracks`].
///
/// The Library header reports "N albums · M artists" and asks for both on
/// every painted frame. Deriving them by walking the catalogue is the shape
/// this type exists to rule out: measured on the pre-fix code, the pair cost
/// 1.5 ms/frame at 10 000 tracks and 9.5 ms/frame at 100 000 in a release
/// build (83 ms in debug), paid on every presented frame. Idle, that was
/// invisible — the frame loop ticks at ~4 Hz when nothing animates — but the
/// moment playback starts the cadence goes continuous and the walk pins the
/// UI thread while the audio thread keeps playing, which is the reported
/// "the app froze but the music continued".
///
/// Counting instead of re-walking also fixes the second-order cost: a scan
/// invalidates the whole derived layer on every batch, so a dirty-flag cache
/// would still re-walk the library once per scan frame. `add`/`remove` are
/// O(names per track) and leave the counts correct frame by frame.
///
/// `App::tracks` is private and only `insert_track`/`replace_tracks` mutate
/// it, which is what keeps this index (and the id map and search keys) in
/// step: the compiler rejects a write that skips them.
#[derive(Debug, Default)]
struct CatalogStatsIndex {
    /// Lowercased album name → number of tracks carrying it.
    albums: HashMap<String, usize>,
    /// Lowercased artist name → number of tracks crediting it.
    artists: HashMap<String, usize>,
    /// Number of tracks currently marked as favorite.
    favorites: usize,
    /// Test-only: how many full-library rebuilds have run. The point of the
    /// index is that *reading* the counters never walks the tracks; counting
    /// rebuilds is how a test pins that without measuring time.
    #[cfg(test)]
    rebuilds: usize,
}

/// The album a track contributes to `CatalogStats`, if any.
///
/// Blank albums and the "Local music" placeholder are not albums a user would
/// count; both were excluded by the walks this replaces, so the exclusion has
/// to live with the bookkeeping instead of in the reader.
fn stat_album(track: &Track) -> Option<String> {
    let album = track.album.trim();
    (!album.is_empty() && !album.eq_ignore_ascii_case("Local music")).then(|| album.to_lowercase())
}

/// The artists a track credits, lowercased, without repeats.
///
/// A multi-artist credit is comma-split, which is the same rule the search
/// key and the header have always used. Duplicates are dropped here rather
/// than by the caller's set: a track listing the same artist twice must
/// refcount that artist once, or removing the track would leave the name
/// behind at a zero count.
fn stat_artists(track: &Track) -> Vec<String> {
    let mut artists: Vec<String> = Vec::new();
    for artist in track.artist.split(',') {
        let artist = artist.trim();
        if artist.is_empty() {
            continue;
        }
        let artist = artist.to_lowercase();
        if !artists.contains(&artist) {
            artists.push(artist);
        }
    }
    artists
}

impl CatalogStatsIndex {
    fn rebuild(&mut self, tracks: &[Track]) {
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        self.albums.clear();
        self.artists.clear();
        self.favorites = 0;
        for track in tracks {
            self.add(track);
        }
    }

    fn add(&mut self, track: &Track) {
        if let Some(album) = stat_album(track) {
            *self.albums.entry(album).or_insert(0) += 1;
        }
        for artist in stat_artists(track) {
            *self.artists.entry(artist).or_insert(0) += 1;
        }
        if track.favorite {
            self.favorites += 1;
        }
    }

    fn remove(&mut self, track: &Track) {
        if let Some(album) = stat_album(track) {
            self.forget_album(&album);
        }
        for artist in stat_artists(track) {
            self.forget_artist(&artist);
        }
        if track.favorite {
            self.favorites = self.favorites.saturating_sub(1);
        }
    }

    fn set_favorite(&mut self, favorite: bool) {
        if favorite {
            self.favorites += 1;
        } else {
            self.favorites = self.favorites.saturating_sub(1);
        }
    }

    /// Drops one reference to `album`, removing the name at zero.
    fn forget_album(&mut self, album: &str) {
        if let Some(count) = self.albums.get_mut(album) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.albums.remove(album);
            }
        }
    }

    /// Drops one reference to `artist`, removing the name at zero.
    fn forget_artist(&mut self, artist: &str) {
        if let Some(count) = self.artists.get_mut(artist) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.artists.remove(artist);
            }
        }
    }

    fn stats(&self) -> CatalogStats {
        CatalogStats {
            albums: self.albums.len(),
            artists: self.artists.len(),
        }
    }
}

/// Derived data caches.
///
/// `visible_track_indices`, `queue_items`, and `playlist_clones` used to be
/// recomputed on every frame — an O(N) filter (with three `to_lowercase`
/// allocations per track while searching), two O(20×N) lookups, and a full
/// `Vec` clone. With large libraries that work ran inside the input path
/// (60 Hz while the pointer moves). Each cache is rebuilt lazily on first
/// access after [`App::invalidate_derived`] marked it dirty, and the search
/// filter compares against pre-lowercased keys stored per track.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent dirty flags, one per cache
struct DerivedCaches {
    library_dirty: bool,
    favorites_dirty: bool,
    library_visible: Vec<usize>,
    favorites_visible: Vec<usize>,
    queue_dirty: bool,
    queue: Vec<(usize, usize)>,
    queue_history: Vec<(usize, usize)>,
    /// The album shelf no longer matches the catalogue.
    albums_dirty: bool,
    /// The daily mix no longer matches the catalogue or day seed.
    daily_mix_dirty: bool,
    /// Raw search text the lowercase `search_key` was derived from, so the
    /// per-frame check is a String compare instead of a fresh allocation.
    search_source: String,
    search_key: String,
    /// Header counters, maintained per track rather than re-derived. Not
    /// invalidated by the search filter: narrowing the table does not change
    /// what the header reports about the catalogue.
    stats: CatalogStatsIndex,
    /// Test-only: how many whole-library reloads have run. A tick's library
    /// work must be a constant number of these regardless of how many events
    /// it drained (`[INV-ARCH-05]`); counting them is how a test pins that
    /// without measuring time.
    #[cfg(test)]
    reloads: usize,
}

impl Default for DerivedCaches {
    fn default() -> Self {
        Self {
            library_dirty: true,
            favorites_dirty: true,
            library_visible: Vec::new(),
            favorites_visible: Vec::new(),
            queue_dirty: true,
            queue: Vec::new(),
            queue_history: Vec::new(),
            albums_dirty: true,
            daily_mix_dirty: true,
            search_source: String::new(),
            search_key: String::new(),
            stats: CatalogStatsIndex::default(),
            #[cfg(test)]
            reloads: 0,
        }
    }
}

impl DerivedCaches {
    fn invalidate_tracks(&mut self) {
        self.albums_dirty = true;
        self.daily_mix_dirty = true;
        self.library_dirty = true;
        self.favorites_dirty = true;
        self.queue_dirty = true;
    }

    fn invalidate_queue(&mut self) {
        self.queue_dirty = true;
    }

    /// Maintains the visible lists for a *newly appended* track at `index`.
    ///
    /// A scan appends tracks and nothing else, so the filtered index lists can
    /// be extended instead of rebuilt: the new position is the highest index
    /// and therefore already in ascending order. That is what keeps a scanning
    /// frame O(1) instead of O(N) — see [`App::insert_track`].
    ///
    /// A dirty list is left alone: it is about to be rebuilt from scratch, and
    /// appending to a stale one would double-count.
    fn track_appended(&mut self, index: usize, matches_search: bool, favorite: bool) {
        self.albums_dirty = true;
        self.daily_mix_dirty = true;
        if !self.library_dirty && matches_search {
            self.library_visible.push(index);
        }
        if !self.favorites_dirty && matches_search && favorite {
            self.favorites_visible.push(index);
        }
    }

    /// Maintains the visible lists for a *replaced* track at `index`, whose
    /// match state or favorite flag may both have changed.
    ///
    /// `set_member` decides from the desired state rather than the previous
    /// one, so a retag that keeps the track visible, one that hides it, and
    /// one that flips it from hidden to visible all go through the same path.
    fn track_replaced(&mut self, index: usize, matches_search: bool, matches_favorites: bool) {
        self.albums_dirty = true;
        if !self.library_dirty {
            set_member(&mut self.library_visible, index, matches_search);
        }
        if !self.favorites_dirty {
            set_member(&mut self.favorites_visible, index, matches_favorites);
        }
    }
}

/// Adds or removes `index` from an ascending, deduplicated index list.
///
/// The lists are produced by filtering `0..len`, so they are ordered; that
/// ordering is what makes a per-track fix-up a binary search rather than the
/// O(N) rebuild it replaces.
fn set_member(list: &mut Vec<usize>, index: usize, member: bool) {
    match (list.binary_search(&index), member) {
        (Ok(position), false) => {
            list.remove(position);
        }
        (Err(position), true) => list.insert(position, index),
        // Already in the desired state.
        _ => {}
    }
}

#[derive(Debug, Default)]
struct DailyMixCache {
    day: u64,
    salt: u64,
    checked_at: Option<Instant>,
    tracks: Vec<TrackId>,
}

mod albums;
mod frame;
mod helpers;
mod library;
mod lifecycle;
mod lyrics;
mod menu;
mod page;
mod persist;
mod playback;
pub use library::IndexRebuild;
pub use playback::TransportClock;
#[cfg(test)]
mod index_rebuild_tests;
mod playback_io;
mod playlists;
mod queue;
mod toast;
mod visual;

pub use albums::{AlbumSummary, build_albums};
pub use frame::{FrameSignals, PresentationDecision};
pub use helpers::*;
pub use menu::TrackMenuAction;
