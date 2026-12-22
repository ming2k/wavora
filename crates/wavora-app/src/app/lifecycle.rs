//! App construction and worker wiring.

use super::helpers::*;
use super::*;

impl App {
    pub fn new(
        mut config: AppConfig,
        mut state: AppState,
        mut user_data: UserData,
        persistence_store: PersistenceStore,
        paths: &[PathBuf],
        visuals: SharedVisualState,
    ) -> Result<Self, AppError> {
        config.normalize();
        state.normalize();
        user_data.normalize();
        let mut app = Self::new_inner(config, state, user_data, persistence_store, paths, visuals)?;
        app.refresh_current_lyrics();
        app.refresh_recent();
        Ok(app)
    }

    pub(crate) fn new_inner(
        mut config: AppConfig,
        state: AppState,
        user_data: UserData,
        persistence_store: PersistenceStore,
        paths: &[PathBuf],
        visuals: SharedVisualState,
    ) -> Result<Self, AppError> {
        let mut dirty_persistence = false;
        let mut autoplay_uri = None;
        for path in paths {
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if canonical.is_dir() {
                if !config.library_roots.contains(&canonical) {
                    config.library_roots.push(canonical);
                    dirty_persistence = true;
                }
            } else if is_supported_audio(&canonical) {
                let uri = path_to_file_uri(&canonical);
                autoplay_uri.get_or_insert(uri);
            }
        }
        config.normalize();
        let mut catalog = Catalog::open(persistence_store.catalog_path())?;
        let catalog_version = catalog.data_version()?;
        let tracks = catalog.available_tracks()?;
        let playlists = catalog.playlists()?;
        let playlist_previews = load_playlist_previews(&catalog, &playlists)?;
        let selected_playlist_id = playlists.first().map(|playlist| playlist.id);
        let (playlist_entries, playlist_tracks) = selected_playlist_id.map_or_else(
            || Ok((Vec::new(), Vec::new())),
            |id| catalog.playlist_detail(id),
        )?;
        let last_track_id = catalog.last_track_id()?;
        let current_index =
            last_track_id.and_then(|id| tracks.iter().position(|track| track.id == id));
        let playback_queue =
            PlaybackQueue::new(tracks.iter().map(|track| track.id).collect(), current_index);
        let scanner = LibraryScanner::spawn()?;
        let persistence_saver =
            crate::persistence::PersistenceSaver::spawn(persistence_store.clone())?;
        scanner.set_audio_evidence_cache(catalog.audio_evidence_cache()?);
        scanner.set_artwork_cache_dir(persistence_store.artwork_cache_dir());
        let mut scheduled = HashSet::new();
        for root in &config.library_roots {
            scheduled.insert(root.clone());
        }
        for path in paths.iter().filter(|path| path.is_file()) {
            scheduled.insert(path.canonicalize().unwrap_or_else(|_| path.clone()));
        }
        for uri in &state.recent_uris {
            if let Some(path) = file_uri_to_path(uri) {
                scheduled.insert(path);
            }
        }
        if config.scan_policy == ScanPolicy::Startup {
            let root_matchers: Vec<(PathBuf, Option<PathBuf>)> = config
                .library_roots
                .iter()
                .map(|root| (root.clone(), root.canonicalize().ok()))
                .collect();
            let loose_uris: Vec<String> = tracks
                .iter()
                .filter(|track| {
                    file_uri_to_path(&track.uri).is_some_and(|path| {
                        !root_matchers.iter().any(|(raw, canon)| {
                            path.starts_with(raw)
                                || canon.as_deref().is_some_and(|c| path.starts_with(c))
                        })
                    })
                })
                .map(|track| track.uri.clone())
                .collect();
            if !loose_uris.is_empty() {
                scanner.reconcile_loose_tracks(loose_uris, config.library_roots.clone());
            }
        }
        for root in &config.library_roots {
            scanner.watch(root);
        }
        for path in scheduled {
            // Manual policy: launching reads the catalog as-is. Bulk roots,
            // recents, and out-of-root catalog paths stay untouched until
            // the user asks for a rescan from Settings. Two exceptions stay
            // explicit: a file passed on the command line (its autoplay
            // resolves through scan events) and anything the user picked
            // this launch — both are direct actions on exactly that path.
            if config.scan_policy == ScanPolicy::Manual
                && config.library_roots.contains(&path)
                && autoplay_uri
                    .as_ref()
                    .and_then(|uri| file_uri_to_path(uri))
                    .as_ref()
                    != Some(&path)
            {
                continue;
            }
            scanner.scan(path);
        }
        let volume = config.volume;
        let playback_mode = config.playback_mode;
        let visual_stage = config.visual_stage.clone().normalized();
        let language = config.language.resolve();
        let view = if config.library_roots.is_empty() && tracks.is_empty() {
            View::Home
        } else {
            View::Library
        };
        let audio = AudioController::spawn(volume)?;
        if !config.playback_speed.is_normal() {
            audio.set_speed(config.playback_speed.as_f32());
        }
        if config.time_stretch_mode != TimeStretchMode::Music {
            audio.set_stretch_mode(config.time_stretch_mode);
        }
        let audio_effects = config.audio_effects.normalized();
        if !audio_effects.is_bypassed() {
            audio.set_effects(audio_effects);
        }
        if config.av_sync_offset_ms != 0 {
            audio.set_av_sync_offset_ms(config.av_sync_offset_ms);
        }
        let mut derived = DerivedCaches::default();
        derived.stats.rebuild(&tracks);
        let app = Self {
            track_index: build_track_index(&tracks),
            track_search_keys: build_search_keys(&tracks),
            tracks,
            recent: Vec::new(),
            most_played: Vec::new(),
            current_index,
            playback_state: PlaybackState::Stopped,
            position_ms: 0,
            duration_ms: 0,
            seek_ratio: 0.0,
            position_epoch: 0,
            volume,
            playback_mode,
            playback_speed: config.playback_speed,
            time_stretch_mode: config.time_stretch_mode,
            audio_effects,
            visual_stage,
            view,
            search: String::new(),
            playlist_name: String::new(),
            selected_playlist_row: None,
            scanning: false,
            language,
            system_locale: None,
            settings_category: SettingsCategory::default(),
            audio_features: AudioFeatures::default(),
            active_scans: 0,
            config,
            state,
            user_data,
            persistence_store,
            catalog,
            playlists,
            playlist_previews,
            selected_playlist_id,
            playlist_level: PlaylistLevel::Collection,
            playlist_entries,
            playlist_tracks,
            pending_playlist_delete: None,
            scanner,
            audio,
            persistence_saver,
            playback_queue,
            queue_source: QueueSource::Library,
            queue_panel_open: false,
            queue_panel_progress: 0.0,
            queue_tab: 0,
            visuals_reveal_progress: if view == View::Visuals { 1.0 } else { 0.0 },
            lyrics_sheet_open: false,
            lyrics_sheet_progress: 0.0,
            lyrics_sheet_velocity: 0.0,
            stage_fullscreen: false,
            fullscreen_opened_lyrics: false,
            fullscreen_last_activity: Instant::now(),
            fullscreen_chrome_opacity: 1.0,
            fullscreen_chrome_hovered: false,
            table_activation: TableActivationTracker::default(),
            lyrics: None,
            lyrics_path: None,
            lyrics_scroll_current: 0.0,
            lyrics_scroll_target: 0.0,
            lyrics_scroll_velocity: 0.0,
            lyrics_scroll_initialized: false,
            lyrics_drag_active: false,
            lyrics_drag_start_y: 0.0,
            lyrics_drag_start_scroll: 0.0,
            lyrics_drag_moved: false,
            position_synced_at: Instant::now(),
            last_frame_dt: 1.0 / 60.0,
            pointer_pos: (0.0, 0.0),
            pointer_left_down: false,
            pointer_left_pressed: false,
            pointer_left_released: false,
            visuals,
            derived,
            daily_mix: DailyMixCache::default(),
            albums: albums::AlbumShelf::default(),
            selected_album: None,
            loaded_uri: None,
            autoplay_uri,
            dirty_persistence,
            persistence_save_due: Instant::now() + Duration::from_millis(350),
            last_frame: Instant::now(),
            visual_frame_changed: false,
            visual_clock: helpers::StageClock::default(),
            wheel_scroll_y: 0.0,
            transport_advanced: false,
            transport_changed: false,
            presented_position_ms: 0,
            timeline_width_px: 0.0,
            toast: None,
            toast_is_error: false,
            playback_mode_toast: None,
            playback_speed_toast: None,
            last_audible_volume: if volume > 0.02 { volume } else { 0.72 },
            text_input_focused: false,
            animation_callback: None,
            display_size: (0.0, 0.0),
            track_menu: None,
            playlist_picker: None,
            playlist_memberships: None,
            catalog_version,
            catalog_checked: Instant::now(),
            playlists_changed: false,
            path_clipboard_request: None,
        };
        Ok(app)
    }

    /// A cheaply cloneable handle to the audio controller for teardown
    /// callbacks that must silence playback without owning `App`.
    #[must_use]
    pub fn audio_handle(&self) -> &AudioController {
        &self.audio
    }

    /// Registers a thread-safe wakeup callback on every background worker
    /// (audio, library scanner, filesystem watcher) so the UI event loop wakes
    /// promptly from idle quiescence when background events arrive.
    pub fn set_wakeup_callback<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + Clone + 'static,
    {
        self.audio.set_wakeup_callback(callback.clone());
        self.scanner.set_wakeup_callback(callback);
    }
}
