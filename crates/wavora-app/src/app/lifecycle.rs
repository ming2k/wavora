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
        let catalog = Catalog::open(persistence_store.catalog_path())?;
        let tracks = catalog.available_tracks()?;
        let playlists = catalog.playlists()?;
        let playlist_previews = load_playlist_previews(&catalog, &playlists)?;
        let selected_playlist_id = playlists.first().map(|playlist| playlist.id);
        let playlist_entries = selected_playlist_id
            .map_or_else(|| Ok(Vec::new()), |id| catalog.playlist_entries(id))?;
        let playlist_tracks = selected_playlist_id
            .map_or_else(|| Ok(Vec::new()), |id| catalog.playlist_tracks(id))?;
        let last_track_id = catalog.last_track_id()?;
        let current_index =
            last_track_id.and_then(|id| tracks.iter().position(|track| track.id == id));
        let playback_queue =
            PlaybackQueue::new(tracks.iter().map(|track| track.id).collect(), current_index);
        let scanner = LibraryScanner::spawn()?;
        let persistence_saver =
            crate::persistence::PersistenceSaver::spawn(persistence_store.clone())?;
        scanner.set_audio_evidence_cache(catalog.audio_evidence_cache()?);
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
        for track in &tracks {
            if let Some(path) = file_uri_to_path(&track.uri)
                && path.exists()
                && !config
                    .library_roots
                    .iter()
                    .any(|root| path.starts_with(root))
            {
                scheduled.insert(path);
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
        let app = Self {
            track_index: build_track_index(&tracks),
            track_search_keys: build_search_keys(&tracks),
            tracks,
            recent: Vec::new(),
            current_index,
            playback_state: PlaybackState::Stopped,
            position_ms: 0,
            duration_ms: 0,
            seek_ratio: 0.0,
            volume,
            playback_mode,
            playback_speed: config.playback_speed,
            visual_stage,
            selected_light_source: 0,
            visual_controls_open: false,
            view,
            search: String::new(),
            playlist_name: String::new(),
            selected_playlist_row: None,
            scanning: false,
            language,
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
            visuals_reveal_progress: if view == View::Lyrics || view == View::Visuals {
                1.0
            } else {
                0.0
            },
            queue_hover: QueueHoverTracker::default(),
            table_activation: TableActivationTracker::default(),
            lyrics: None,
            lyrics_path: None,
            lyrics_scroll_current: 0.0,
            lyrics_scroll_target: 0.0,
            lyrics_user_scroll_until: None,
            visuals,
            derived: DerivedCaches::default(),
            albums: albums::AlbumShelf::default(),
            selected_album: None,
            loaded_uri: None,
            autoplay_uri,
            preset_override: None,
            dirty_persistence,
            persistence_save_due: Instant::now() + Duration::from_millis(350),
            last_frame: Instant::now(),
            visual_frame_changed: false,
            visual_accumulator: 0.0,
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
}
