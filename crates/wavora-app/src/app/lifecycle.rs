//! App construction and worker wiring.

use super::helpers::*;
use super::*;

#[derive(Default)]
struct StartupScan {
    paths: HashSet<PathBuf>,
    autoplay_uri: Option<String>,
    added_root: bool,
}

impl StartupScan {
    fn plan(config: &mut AppConfig, paths: &[PathBuf]) -> Self {
        let mut plan = Self::default();
        // Manual mode skips automatic reconciliation. Explicit paths still
        // represent a scan request, even if the directory is already watched.
        for path in paths {
            let Ok(path) = path.canonicalize() else {
                continue;
            };
            if path.is_dir() {
                if !config.library_roots.contains(&path) {
                    config.library_roots.push(path.clone());
                    plan.added_root = true;
                }
            } else if path.is_file() && is_supported_audio(&path) {
                plan.autoplay_uri
                    .get_or_insert_with(|| path_to_file_uri(&path));
            } else {
                continue;
            }
            plan.paths.insert(path);
        }
        if config.scan_policy == ScanPolicy::Startup {
            plan.paths.extend(config.library_roots.iter().cloned());
        }
        plan
    }
}

impl App {
    pub fn new(
        config: AppConfig,
        persistence_store: PersistenceStore,
        paths: &[PathBuf],
        visuals: SharedVisualState,
    ) -> Result<Self, AppError> {
        Self::new_with_audio_driver(
            config,
            persistence_store,
            paths,
            visuals,
            std::sync::Arc::new(wavora_media::DefaultAudioOutputDriver),
        )
    }

    pub fn new_with_audio_driver(
        mut config: AppConfig,
        persistence_store: PersistenceStore,
        paths: &[PathBuf],
        visuals: SharedVisualState,
        audio_driver: std::sync::Arc<dyn wavora_media::AudioOutputDriver>,
    ) -> Result<Self, AppError> {
        let startup = StartupScan::plan(&mut config, paths);
        config.normalize();
        let catalog = Catalog::open(persistence_store.catalog_path())?;
        let catalog_version = catalog.data_version()?;
        let tracks = catalog.available_tracks()?;
        let playlists = catalog.playlists()?;
        let playlist_previews = load_playlist_previews(&catalog, &playlists)?;
        let last_track_id = catalog.last_track_id()?;
        let current_index =
            last_track_id.and_then(|id| tracks.iter().position(|track| track.id == id));
        let playback_queue =
            PlaybackQueue::new(tracks.iter().map(|track| track.id).collect(), current_index);
        let scanner = LibraryScanner::spawn()?;
        let persistence_saver =
            crate::persistence::PersistenceSaver::spawn(persistence_store.clone())?;
        let evidence = catalog.audio_evidence_cache()?;
        let stale_paths: Vec<PathBuf> = evidence
            .values()
            .filter(|entry| entry.needs_index_refresh())
            .map(|entry| entry.path.clone())
            .collect();
        scanner.set_audio_evidence_cache(evidence);
        scanner.set_artwork_cache_dir(persistence_store.artwork_cache_dir());
        let mut startup_scans_queued = false;
        if config.scan_policy == ScanPolicy::Startup {
            let loose_uris = library::loose_track_uris(&tracks, &config.library_roots);
            if !loose_uris.is_empty() {
                scanner.reconcile_loose_tracks(loose_uris, config.library_roots.clone());
                startup_scans_queued = true;
            }
        }
        for root in &config.library_roots {
            scanner.watch(root);
        }
        let startup_roots: Vec<PathBuf> = startup.paths.iter().cloned().collect();
        for path in startup.paths {
            scanner.scan(path);
            startup_scans_queued = true;
        }
        let mut index_maintenance = library::IndexMaintenance::default();
        if !stale_paths.is_empty() {
            if config.scan_policy == ScanPolicy::Startup {
                if !startup_scans_queued {
                    scanner.refresh_tracks(stale_paths.clone());
                }
            } else {
                // System-level index backfill runs automatically even in manual
                // scan mode so schema/parser upgrades and interrupted rebuilds
                // converge without discovering or tombstoning unrelated files.
                let remaining_stale: Vec<PathBuf> = stale_paths
                    .iter()
                    .filter(|path| {
                        !startup_roots.iter().any(|root| {
                            if root.is_dir() {
                                path.starts_with(root)
                            } else {
                                *path == root
                            }
                        })
                    })
                    .cloned()
                    .collect();
                if !remaining_stale.is_empty() {
                    scanner.refresh_tracks(remaining_stale);
                }
            }
            index_maintenance.start(stale_paths.len(), true);
            scanner.finish_index_rebuild();
        }
        let volume = config.volume;
        let playback_mode = config.playback_mode;
        let language = config.language.resolve();
        let view = if config.library_roots.is_empty() && tracks.is_empty() {
            View::Home
        } else {
            View::Library
        };
        remove_retired_lyrics_cache(persistence_store.cache_dir());
        let playback_io = playback_io::PlaybackIo::new(Catalog::open(catalog.path())?)?;
        let audio = AudioController::spawn_with_driver(volume, audio_driver)?;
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
        let mut app = Self {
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
            load_epoch: 0,
            volume,
            playback_mode,
            playback_speed: config.playback_speed,
            time_stretch_mode: config.time_stretch_mode,
            audio_effects,
            view,
            search: String::new(),
            scanning: false,
            language,
            system_locale: None,
            settings_category: SettingsCategory::default(),
            audio_features: AudioFeatures::default(),
            active_scans: 0,
            scanning_selection: false,
            index_maintenance,
            artwork_generation: 0,
            config,
            persistence_store,
            catalog,
            playlists,
            playlist_previews,
            playlist_detail: None,
            scanner,
            audio,
            diagnostics: None,
            playback_io,
            continuation: None,
            persistence_saver,
            playback_queue,
            queue_source: QueueSource::Library,
            queue_panel_open: false,
            queue_panel_progress: 0.0,
            queue_tab: 0,
            track_info_tab: TrackInfoTab::default(),
            lyrics_sheet_open: false,
            lyrics_sheet_progress: 0.0,
            lyrics_sheet_velocity: 0.0,
            stage_fullscreen: false,
            stage_request: None,
            fullscreen_opened_lyrics: false,
            fullscreen_last_activity: Instant::now(),
            fullscreen_chrome_opacity: 1.0,
            fullscreen_chrome_hovered: false,
            table_activation: TableActivationTracker::default(),
            lyrics: None,
            lyrics_error: None,
            lyrics_scroll_current: 0.0,
            lyrics_scroll_target: 0.0,
            lyrics_scroll_velocity: 0.0,
            lyrics_scroll_initialized: false,
            lyrics_drag_active: false,
            lyrics_drag_start_y: 0.0,
            lyrics_drag_start_scroll: 0.0,
            lyrics_drag_moved: false,
            position_synced_at: Instant::now(),
            clock_advancing: false,
            clock_floor_ms: 0,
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
            autoplay_uri: startup.autoplay_uri,
            dirty_persistence: startup.added_root,
            persistence_save_due: Instant::now() + Duration::from_millis(350),
            last_frame: Instant::now(),
            visual_frame_changed: false,
            visual_clock: helpers::StageClock::default(),
            wheel_scroll_y: 0.0,
            transport_advanced: false,
            transport_changed: false,
            presented_position_ms: 0,
            timeline_width_px: 0.0,
            timeline_drag: TimelineDrag::Idle,
            toast: None,
            toast_is_error: false,
            playback_mode_toast: None,
            playback_speed_toast: None,
            last_audible_volume: if wavora_domain::volume_is_muted(volume) {
                crate::config::DEFAULT_VOLUME
            } else {
                volume
            },
            text_input_focused: false,
            animation_callback: None,
            display_size: (0.0, 0.0),
            track_menu: None,
            track_menu_requested: false,
            table_press: menu::TablePress::Idle,
            playlist_memberships: None,
            catalog_version,
            catalog_checked: Instant::now(),
            playlists_changed: false,
            path_clipboard_request: None,
        };
        app.request_playback_io(false);
        app.refresh_recent();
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
        self.playback_io.wake_with(callback.clone());
        self.audio.set_wakeup_callback(callback.clone());
        self.scanner.set_wakeup_callback(callback);
    }
}

fn remove_retired_lyrics_cache(cache_dir: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(cache_dir.join(format!("lyrics-v1.sqlite3{suffix}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_startup_scans_only_explicit_paths_and_keeps_the_first_audio_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let saved = root.join("saved");
        let requested = root.join("requested");
        std::fs::create_dir(&saved).unwrap();
        std::fs::create_dir(&requested).unwrap();
        let first = root.join("first.wav");
        let second = root.join("second.flac");
        let unsupported = root.join("notes.txt");
        for path in [&first, &second, &unsupported] {
            std::fs::write(path, []).unwrap();
        }
        let mut config = AppConfig {
            library_roots: vec![saved.clone()],
            scan_policy: ScanPolicy::Manual,
            ..AppConfig::default()
        };
        let plan = StartupScan::plan(
            &mut config,
            &[
                first.clone(),
                second.clone(),
                unsupported,
                requested.clone(),
                requested.clone(),
            ],
        );
        assert!(plan.added_root);
        assert_eq!(plan.autoplay_uri, Some(path_to_file_uri(&first)));
        assert_eq!(
            plan.paths,
            HashSet::from([requested.clone(), first, second])
        );
        assert_eq!(config.library_roots, [saved.clone(), requested.clone()]);
        let again = StartupScan::plan(&mut config, std::slice::from_ref(&requested));
        assert!(!again.added_root);
        assert_eq!(again.paths, HashSet::from([requested.clone()]));
        config.scan_policy = ScanPolicy::Startup;
        assert_eq!(
            StartupScan::plan(&mut config, &[]).paths,
            HashSet::from([saved, requested])
        );
    }
}
