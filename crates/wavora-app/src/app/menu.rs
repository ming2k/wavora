use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMenuAction {
    Play,
    ToggleFavorite,
    AddToPlaylist,
    CopyPath,
    MoveUp,
    MoveDown,
    RemoveFromPlaylist,
}

/// A right press previews a row without opening a popup or changing selection.
#[derive(Clone, Copy)]
pub(super) enum TablePress {
    Idle,
    Pressed,
    Held(TrackMenuTarget),
    Released(Option<TrackMenuTarget>),
}

impl App {
    /// Feed secondary button transitions before building the table. A complete
    /// tap in one input batch already has a release hit from the UI.
    pub fn set_table_pointer(&mut self, down: bool, pressed: bool, released: bool) {
        self.table_press = match (pressed, released, down, self.table_press) {
            (true, false, _, _) => TablePress::Pressed,
            (false, true, _, TablePress::Held(target)) => TablePress::Released(Some(target)),
            (false, true, _, _) => TablePress::Released(None),
            (false, false, true, held @ TablePress::Held(_)) => held,
            _ => TablePress::Idle,
        };
    }

    #[must_use]
    pub fn table_right_pressed(&self) -> bool {
        matches!(self.table_press, TablePress::Pressed)
    }

    fn table_menu_hit(&mut self, target: TrackMenuTarget) -> bool {
        match self.table_press {
            TablePress::Pressed => {
                self.table_activation.pending = None;
                self.table_press = TablePress::Held(target);
                true
            }
            TablePress::Released(pressed) => {
                self.table_press = TablePress::Idle;
                pressed.is_some_and(|start| {
                    start.origin == target.origin && start.track_id == target.track_id
                }) && self.open_menu(target)
            }
            TablePress::Idle => self.open_menu(target),
            TablePress::Held(_) => false,
        }
    }

    pub fn open_track_menu(&mut self, track_id: TrackId, anchor: (f32, f32, f32, f32)) -> bool {
        self.table_menu_hit(TrackMenuTarget {
            origin: MenuOrigin::Table(self.view),
            track_id,
            anchor,
        })
    }

    pub fn open_home_menu(
        &mut self,
        section: HomeShelf,
        track_id: TrackId,
        anchor: (f32, f32, f32, f32),
    ) -> bool {
        self.open_menu(TrackMenuTarget {
            origin: MenuOrigin::Home(section),
            track_id,
            anchor,
        })
    }

    /// Keep the same row highlighted through the handoff to the playlist picker.
    fn row_context(&self) -> Option<TrackMenuTarget> {
        match self.table_press {
            TablePress::Held(target) | TablePress::Released(Some(target)) => Some(target),
            _ => self.track_menu.or(self.playlist_picker),
        }
    }

    #[must_use]
    pub fn home_context_track(&self, section: HomeShelf) -> Option<TrackId> {
        let target = self.row_context()?;
        (target.origin == MenuOrigin::Home(section)).then_some(target.track_id)
    }

    #[must_use]
    pub fn queue_context_position(&self) -> Option<usize> {
        let target = self.row_context()?;
        let MenuOrigin::QueuePosition(position) = target.origin else {
            return None;
        };
        (self.playback_queue.entries().get(position) == Some(&target.track_id)).then_some(position)
    }

    #[must_use]
    pub fn playlist_highlight_row(&self) -> Option<usize> {
        if let Some(MenuOrigin::PlaylistEntry(entry)) =
            self.row_context().map(|target| target.origin)
        {
            return self.playlist_entry_row(entry);
        }
        self.selected_playlist_row()
    }

    /// Selection follows track identity across filtering and reordering.
    /// A context menu temporarily takes precedence over the last left click.
    #[must_use]
    pub fn table_highlight(&self, view: View) -> Option<TrackId> {
        if let Some(target) = self.row_context()
            && target.origin == MenuOrigin::Table(view)
        {
            return Some(target.track_id);
        }
        match (view, self.table_activation.selected?) {
            (
                View::Library,
                TableActivationTarget::Library {
                    favorites_only: false,
                    track_id,
                },
            )
            | (
                View::Favorites,
                TableActivationTarget::Library {
                    favorites_only: true,
                    track_id,
                },
            )
            | (View::Recent, TableActivationTarget::Recent { track_id }) => Some(track_id),
            _ => None,
        }
    }

    pub fn open_playlist_row_menu(&mut self, row: usize, anchor: (f32, f32, f32, f32)) -> bool {
        let Some(entry) = self.playlist_entry_at(row) else {
            return false;
        };
        self.table_menu_hit(TrackMenuTarget {
            origin: MenuOrigin::PlaylistEntry(entry.id),
            track_id: entry.track_id,
            anchor,
        })
    }

    pub fn open_queue_row_menu(&mut self, position: usize, anchor: (f32, f32, f32, f32)) -> bool {
        let Some(&track_id) = self.playback_queue.entries().get(position) else {
            return false;
        };
        self.open_menu(TrackMenuTarget {
            origin: MenuOrigin::QueuePosition(position),
            track_id,
            anchor,
        })
    }

    #[must_use]
    pub fn track_menu_playlist_row(&self) -> Option<usize> {
        let MenuOrigin::PlaylistEntry(entry) = self.track_menu?.origin else {
            return None;
        };
        self.playlist_entry_row(entry)
    }

    fn open_menu(&mut self, mut target: TrackMenuTarget) -> bool {
        if !matches!(target.origin, MenuOrigin::PlaylistEntry(_))
            && !self.track_index.contains_key(&target.track_id)
        {
            return false;
        }
        // Keep menus near the pointer on wide rows. Keyboard invocation
        // or a pointer outside the row retains the supplied row anchor.
        let (x, y) = self.pointer_pos();
        let (left, top, w, h) = target.anchor;
        if (left..left + w).contains(&x) && (top..top + h).contains(&y) && (x, y) != (0., 0.) {
            target.anchor = (x, y, 1., 1.);
        }
        self.playlist_picker = None;
        self.table_activation.pending = None;
        self.track_menu_requested = true;
        self.track_menu = Some(target);
        true
    }

    /// The root overlay consumes a secondary click once, in its own ID scope.
    pub fn take_track_menu_request(&mut self) -> bool {
        // A release outside the table has no row hit to consume the preview.
        if let TablePress::Released(target) = self.table_press {
            self.table_press = TablePress::Idle;
            if target.is_some() {
                self.request_animation_frame();
            }
        }
        std::mem::take(&mut self.track_menu_requested) && self.track_menu.is_some()
    }

    pub fn close_track_menu(&mut self) {
        self.track_menu_requested = false;
        self.track_menu = None;
    }

    #[must_use]
    pub fn track_menu(&self) -> Option<TrackMenuTarget> {
        self.track_menu
    }

    pub fn close_playlist_picker(&mut self) {
        self.playlist_picker = None;
    }

    #[must_use]
    pub fn playlist_picker(&self) -> Option<TrackMenuTarget> {
        self.playlist_picker
    }

    #[must_use]
    pub fn track_menu_favorite(&self) -> Option<bool> {
        let target = self.track_menu?;
        let index = *self.track_index.get(&target.track_id)?;
        Some(self.tracks[index].favorite)
    }

    #[must_use]
    pub fn track_menu_can_add_to_playlist(&self) -> bool {
        self.track_menu.is_some() && !self.playlists.is_empty()
    }

    pub fn take_path_clipboard_request(&mut self) -> Option<String> {
        self.path_clipboard_request.take()
    }

    pub fn apply_track_menu_action(&mut self, action: TrackMenuAction) {
        self.track_menu_requested = false;
        let Some(target) = self.track_menu.take() else {
            return;
        };
        if let MenuOrigin::PlaylistEntry(entry) = target.origin {
            match action {
                TrackMenuAction::MoveUp => return self.edit_playlist_entry(entry, Some(-1)),
                TrackMenuAction::MoveDown => return self.edit_playlist_entry(entry, Some(1)),
                TrackMenuAction::RemoveFromPlaylist => {
                    return self.edit_playlist_entry(entry, None);
                }
                TrackMenuAction::Play => {
                    if let Some(row) = self.playlist_entry_row(entry) {
                        self.play_selected_playlist_row(row);
                    }
                    return;
                }
                _ => {}
            }
        }
        let Some(&index) = self.track_index.get(&target.track_id) else {
            return;
        };
        match action {
            TrackMenuAction::Play => {
                if let MenuOrigin::QueuePosition(position) = target.origin {
                    if self.playback_queue.entries().get(position) == Some(&target.track_id) {
                        self.play_queue_position(position);
                    }
                } else {
                    self.play_track_in_current_view(target.track_id, index);
                }
            }
            TrackMenuAction::MoveUp
            | TrackMenuAction::MoveDown
            | TrackMenuAction::RemoveFromPlaylist => {}
            TrackMenuAction::ToggleFavorite => {
                self.toggle_favorite(target.track_id);
            }
            TrackMenuAction::AddToPlaylist => {
                self.playlist_picker = Some(target);
            }
            TrackMenuAction::CopyPath => {
                let path_str = file_uri_to_path(&self.tracks[index].uri).map_or_else(
                    || self.tracks[index].uri.clone(),
                    |p| p.display().to_string(),
                );
                self.path_clipboard_request = Some(path_str);
            }
        }
    }

    fn play_track_in_current_view(&mut self, track_id: TrackId, library_index: usize) {
        match self.view {
            View::Home => {
                if let Some(pos) = self.recent.iter().position(|track| track.id == track_id) {
                    self.play_recent(pos);
                } else if let Some(pos) = self
                    .most_played
                    .iter()
                    .position(|entry| entry.track.id == track_id)
                {
                    self.play_most_played(pos);
                } else if let Some(pos) = self.daily_mix().iter().position(|&id| id == track_id) {
                    self.play_daily_mix(pos);
                } else {
                    self.play_index(library_index);
                }
            }
            View::Favorites => self.play_favorite_track(track_id),
            View::Recent => {
                if let Some(pos) = self.recent.iter().position(|track| track.id == track_id) {
                    self.play_recent(pos);
                } else {
                    self.play_index(library_index);
                }
            }
            View::Albums => {
                self.albums();
                if let Some(key) = self.selected_album.clone()
                    && let Some(pos) = self
                        .album(&key)
                        .and_then(|album| album.tracks.iter().position(|&id| id == track_id))
                {
                    self.play_album(&key, pos);
                } else {
                    self.play_index(library_index);
                }
            }
            _ => self.play_index(library_index),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn seeded_app(sandbox: &tempfile::TempDir) -> App {
        let store = PersistenceStore::in_dir(sandbox.path());
        let mut catalog = Catalog::open(store.catalog_path()).expect("open catalog");
        let album_dir = sandbox.path().join("music/album-a");
        fs::create_dir_all(&album_dir).expect("create album dir");

        let specs = [
            ("01-alpha.flac", "Alpha", "Artist A", "Album A"),
            ("02-beta.flac", "Beta", "Artist A", "Album A"),
            ("03-gamma.flac", "Gamma", "Artist B", "Album B"),
        ];
        let mut scanned = Vec::new();
        for (idx, (file, title, artist, album)) in specs.iter().enumerate() {
            let path = album_dir.join(file);
            fs::write(&path, format!("audio-{idx}")).expect("write dummy audio");
            let uri = path_to_file_uri(&path);
            let mut track = Track::from_path(TrackId::new(), uri, &path);
            track.title = (*title).to_owned();
            track.artist = (*artist).to_owned();
            track.album = (*album).to_owned();
            track.duration_ms = 120_000;
            scanned.push(ScannedTrack {
                track,
                path,
                file: wavora_media::FileIdentity {
                    device: Some(1),
                    inode: Some(idx as u64 + 1),
                    size_bytes: 7,
                    modified_ns: idx as i64 + 1,
                },
                audio_signature: [idx as u8 + 1; 32],
                acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(1, Vec::new()),
            });
        }
        catalog.reconcile_batch(&scanned).expect("seed catalog");
        drop(catalog);

        App::new(
            AppConfig::default(),
            store,
            &[],
            SharedVisualState::default(),
        )
        .expect("create app")
    }

    #[test]
    fn unified_queue_sources_for_songs_favorites_albums_and_playlists() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        assert_eq!(app.tracks().len(), 3);

        // Mark Beta and Gamma as favorites.
        let beta_id = app.tracks().iter().find(|t| t.title == "Beta").unwrap().id;
        let gamma_id = app.tracks().iter().find(|t| t.title == "Gamma").unwrap().id;
        app.toggle_favorite(beta_id);
        app.toggle_favorite(gamma_id);

        // 1. Songs with active search still plays the full Songs library as the playlist.
        app.set_search("Beta");
        let beta_idx = app
            .tracks()
            .iter()
            .position(|t| t.id == beta_id)
            .expect("beta index");
        app.click_library_table_row(beta_idx, false);
        app.click_library_table_row(beta_idx, false);
        assert_eq!(app.queue_source(), &QueueSource::Library);
        assert_eq!(app.playback_queue_position(), Some(beta_idx));
        assert_eq!(app.queue_items().len(), 2); // Beta -> Gamma (upcoming from index 1 of 3)

        // 2. Favorites double-click plays the Favorites playlist (2 tracks), not all songs.
        app.click_library_table_row(beta_idx, true);
        app.click_library_table_row(beta_idx, true);
        assert_eq!(app.queue_source(), &QueueSource::Favorites);
        assert_eq!(app.playback_queue_position(), Some(0));
        assert_eq!(app.queue_items().len(), 2); // Beta -> Gamma (both favorites)

        // 3. Album playback sets QueueSource::Album with only that album's tracks.
        let album_key = app
            .albums()
            .iter()
            .find(|a| a.title == "Album A")
            .expect("Album A")
            .key
            .clone();
        app.open_album(&album_key);
        app.play_album(&album_key, 0);
        assert_eq!(
            app.queue_source(),
            &QueueSource::Album {
                key: album_key.clone(),
                title: "Album A".to_owned(),
            }
        );
        assert_eq!(app.queue_items().len(), 2);

        // 4. Right-click Play in Favorites uses Favorites queue, not Library.
        app.view = View::Favorites;
        assert!(app.open_track_menu(gamma_id, (0.0, 0.0, 100.0, 40.0)));
        app.apply_track_menu_action(TrackMenuAction::Play);
        assert_eq!(app.queue_source(), &QueueSource::Favorites);
        assert_eq!(app.playback_queue_position(), Some(1));
        assert_eq!(app.queue_items().len(), 1); // Gamma (second of 2 favorites)

        // 5. Custom playlist playback sets QueueSource::Playlist(id).
        assert!(app.create_playlist("Roadtrip"));
        let playlist_id = app.selected_playlist_id().expect("playlist created");
        assert!(app.add_track_to_playlist(playlist_id, gamma_id));
        app.play_selected_playlist_row(0);
        assert_eq!(app.queue_source(), &QueueSource::Playlist(playlist_id));
        assert_eq!(app.queue_items().len(), 1);
        assert_eq!(app.queue_source_label(), "Roadtrip");
    }

    #[test]
    fn playlist_description_survives_reopen_and_is_deleted_with_playlist() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        assert!(app.create_described_playlist("Reading", "  安静的夜晚  "));
        let id = app.selected_playlist_id().unwrap();
        app.close_playlist_detail();
        app.open_playlist(id);
        assert_eq!(app.selected_playlist_description(), "安静的夜晚");
        assert!(app.save_playlist_description(id, "  "));
        assert_eq!(app.catalog.playlist_snapshot(id).unwrap().description, "");
        assert!(app.save_playlist_description(id, "New"));
        app.delete_confirmed_playlist(id);
        assert!(matches!(
            app.catalog.playlist_snapshot(id),
            Err(CatalogError::PlaylistNotFound)
        ));
    }

    #[test]
    fn playlist_menu_and_transport_preserve_duplicate_occurrences() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        let mut other = Catalog::open(app.catalog.path()).unwrap();
        let id = PlaylistId::new();
        let a = app.tracks()[0].id;
        let b = app.tracks()[1].id;
        other
            .create_playlist_with_tracks(id, "Repeated", &[a, b, a])
            .unwrap();
        app.reload_external_playlists().unwrap();
        app.open_playlist(id);
        let anchor = (10., 10., 100., 40.);
        app.toggle_selected_playlist();
        assert!(app.selected_playlist_is_current());
        assert!(app.open_home_menu(HomeShelf::Recent, a, anchor));
        assert_eq!(app.home_context_track(HomeShelf::Recent), Some(a));
        assert_eq!(app.home_context_track(HomeShelf::MostPlayed), None);
        assert!(app.open_queue_row_menu(2, anchor));
        assert_eq!(app.queue_context_position(), Some(2));
        assert_eq!(app.home_context_track(HomeShelf::Recent), None);
        app.apply_track_menu_action(TrackMenuAction::Play);
        assert_eq!(app.playback_queue_position(), Some(2));
        app.toggle_selected_playlist();
        assert_eq!(app.playback_queue_position(), Some(2));
        assert!(app.open_playlist_row_menu(2, anchor));
        assert_eq!(app.playlist_highlight_row(), Some(2));
        app.click_playlist_table_row(0);
        assert!(app.playlist_row_is_current(2));
        assert!(!app.playlist_row_is_current(0));
        assert_eq!(app.playlist_highlight_row(), Some(2));
        assert_eq!(app.queue_context_position(), None);
        app.apply_track_menu_action(TrackMenuAction::MoveUp);
        assert_eq!(app.playback_queue_position(), Some(1));
        assert!(app.open_playlist_row_menu(0, anchor));
        app.apply_track_menu_action(TrackMenuAction::RemoveFromPlaylist);
        assert_eq!(app.playback_queue_position(), Some(0));
        assert_eq!(app.selected_playlist_tracks().len(), 2);
        assert_eq!(app.selected_playlist_tracks()[0].id, a);
        assert!(app.open_playlist_row_menu(0, anchor));
        app.apply_track_menu_action(TrackMenuAction::MoveDown);
        assert_eq!(app.playback_queue_position(), Some(1));
    }

    #[test]
    fn playlist_menu_follows_the_clicked_occurrence_across_edits() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        let mut other = Catalog::open(app.catalog.path()).unwrap();
        let id = PlaylistId::new();
        let a = app.tracks()[0].id;
        let b = app.tracks()[1].id;
        other
            .create_playlist_with_tracks(id, "Repeats", &[a, b, a])
            .unwrap();
        app.reload_external_playlists().unwrap();
        app.view = View::Playlists;
        app.open_playlist(id);
        let anchor = (0.0, 0.0, 100.0, 40.0);
        assert!(app.open_playlist_row_menu(2, anchor));
        app.apply_track_menu_action(TrackMenuAction::Play);
        assert_eq!(app.playback_queue_position(), Some(2));
        assert!(app.open_playlist_row_menu(2, anchor));
        app.remove_track_from_playlist(id, b);
        assert_eq!(app.selected_playlist_row(), Some(1));
        app.apply_track_menu_action(TrackMenuAction::Play);
        assert_eq!(app.playback_queue_position(), Some(1));
        app.move_selected_playlist_entry(-1);
        assert_eq!(app.selected_playlist_row(), Some(0));
        assert!(app.open_playlist_row_menu(0, anchor));
        app.remove_selected_playlist_entry();
        app.apply_track_menu_action(TrackMenuAction::Play);
        assert_eq!(app.selected_playlist_tracks().len(), 1);
        assert_eq!(app.selected_playlist_row(), Some(0));
        app.close_playlist_detail();
        assert_eq!(app.selected_playlist_id(), None);
        assert_eq!(app.selected_playlist_tracks(), &[]);
        assert_eq!(app.queue_source(), &QueueSource::Playlist(id));
        other.delete_playlist(id).unwrap();
        app.open_playlist(id);
        assert!(!app.playlist_detail_open());
    }

    #[test]
    fn external_playlist_commits_refresh_selection_preview_membership_and_queue() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        let mut other = Catalog::open(app.catalog.path()).unwrap();
        let a = app.tracks()[0].id;
        let b = app.tracks()[1].id;
        let id = PlaylistId::new();
        assert!(app.playlists_containing_track(a).is_empty());
        other
            .create_playlist_with_tracks(id, "Mix", &[a, b, a])
            .unwrap();
        assert!(app.reload_external_playlists().unwrap());
        assert!(!app.reload_external_playlists().unwrap());
        assert!(app.playlists_containing_track(a).contains(&id));
        assert_eq!(app.playlist_cover_candidates(id).len(), 2);
        app.open_playlist(id);
        app.play_selected_playlist_row(2);
        let covers = sandbox.path().join("playlist-covers");
        fs::create_dir(&covers).unwrap();
        let cover = covers.join(format!("{id}.png"));
        fs::write(&cover, b"preview path").unwrap();
        other.rename_playlist(id, "Renamed").unwrap();
        assert!(app.reload_external_playlists().unwrap());
        assert_eq!(
            app.playlist_cover_candidates(id)[0],
            path_to_file_uri(&cover)
        );
        app.refresh_selected_playlist();
        assert_eq!(
            app.playlist_cover_candidates(id)[0],
            path_to_file_uri(&cover)
        );
        assert_eq!(app.queue_source_label(), "Renamed");
        assert_eq!(app.playback_queue_position(), Some(2));
        let entry = other.playlist_entries(id).unwrap()[2];
        other.edit_manual_entry(id, entry.id, Some(0)).unwrap();
        assert!(app.reload_external_playlists().unwrap());
        assert_eq!(app.selected_playlist_row(), Some(0));
        assert_eq!(app.playback_queue_position(), Some(0));
        other.delete_playlist(id).unwrap();
        assert!(app.reload_external_playlists().unwrap());
        assert_eq!(app.queue_source(), &QueueSource::Library);
        assert_eq!(app.playlists(), &[]);
        assert_eq!(app.selected_playlist_tracks(), &[]);
        assert!(!app.playlist_detail_open());
    }

    #[test]
    fn add_track_to_playlist_skips_duplicates_and_toasts() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        assert!(app.create_playlist("Focus"));
        let playlist_id = app.selected_playlist_id().expect("playlist created");
        let track_id = app.tracks()[0].id;

        assert!(app.add_track_to_playlist(playlist_id, track_id));
        assert_eq!(app.selected_playlist_tracks().len(), 1);
        assert!(
            app.transient_toast()
                .is_some_and(|toast| toast.message.contains("Focus"))
        );

        // Second add is skipped and surfaces the "already in playlist" toast.
        assert!(!app.add_track_to_playlist(playlist_id, track_id));
        assert_eq!(app.selected_playlist_tracks().len(), 1);
        let expected_prefix = text(app.language(), Key::AlreadyInPlaylist);
        assert!(
            app.transient_toast()
                .is_some_and(|toast| toast.message.starts_with(expected_prefix))
        );
    }

    #[test]
    fn track_menu_add_to_playlist_opens_picker_at_same_anchor() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        let track_id = app.tracks()[0].id;
        let anchor = (10.0, 20.0, 300.0, 44.0);

        app.view = View::Library;
        // Without any playlists, Add to playlist is disabled.
        assert!(app.open_track_menu(track_id, anchor));
        assert!(!app.track_menu_can_add_to_playlist());

        // Creating a playlist enables Add to playlist in the context menu.
        assert!(app.create_playlist("Mix"));
        assert!(app.track_menu_can_add_to_playlist());

        app.apply_track_menu_action(TrackMenuAction::AddToPlaylist);
        assert_eq!(app.track_menu(), None);
        assert_eq!(app.table_highlight(View::Library), Some(track_id));
        assert_eq!(
            app.playlist_picker(),
            Some(TrackMenuTarget {
                track_id,
                anchor,
                origin: MenuOrigin::Table(View::Library),
            })
        );
    }

    #[test]
    fn toggle_track_in_playlist_adds_and_removes_continuously() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        assert!(app.create_playlist("Night"));
        let p1 = app.selected_playlist_id().expect("p1");
        assert!(app.create_playlist("Morning"));
        let p2 = app.selected_playlist_id().expect("p2");
        let track_id = app.tracks()[0].id;

        assert!(app.playlists_containing_track(track_id).is_empty());

        // Toggle on in both playlists.
        assert!(app.toggle_track_in_playlist(p1, track_id));
        assert!(app.toggle_track_in_playlist(p2, track_id));
        assert!(app.playlists_containing_track(track_id).contains(&p1));
        assert!(app.playlists_containing_track(track_id).contains(&p2));

        // Toggle off in p1 removes it and surfaces RemovedFromPlaylist toast.
        assert!(!app.toggle_track_in_playlist(p1, track_id));
        assert!(!app.playlists_containing_track(track_id).contains(&p1));
        assert!(app.playlists_containing_track(track_id).contains(&p2));
        let expected_prefix = text(app.language(), Key::RemovedFromPlaylist);
        assert!(
            app.transient_toast()
                .is_some_and(|toast| toast.message.starts_with(expected_prefix))
        );
    }

    #[test]
    fn toggle_playback_after_end_of_stream_preserves_queue_source() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = seeded_app(&sandbox);
        let beta_id = app.tracks().iter().find(|t| t.title == "Beta").unwrap().id;
        app.toggle_favorite(beta_id);

        app.play_favorites();
        assert_eq!(app.queue_source(), &QueueSource::Favorites);

        // Simulate track finishing at end of the Favorites playlist.
        app.advance_after_end();
        assert_eq!(app.playback_state, PlaybackState::Stopped);

        // Pressing Play again must reload the track without resetting QueueSource to Library.
        app.toggle_playback();
        assert_eq!(app.queue_source(), &QueueSource::Favorites);
        assert_eq!(app.current_track().map(|t| t.id), Some(beta_id));
    }
}
