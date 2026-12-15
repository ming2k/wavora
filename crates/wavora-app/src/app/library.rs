//! Library ingestion and browsing: scans, search, visible-track
use super::helpers::*;
use super::page::LibraryPage;
/// caching, table interactions, favorites, and recents.
use super::*;

impl App {
    /// Drains the scanner channel and applies what it found.
    ///
    /// Events are grouped into *pages*, one per scan-session boundary, and each
    /// page is committed as a single catalog pass. Folding events one at a time
    /// made a frame's cost a function of the library size — 96 removals in one
    /// tick cost 400 ms and stalled the audio event pump that runs right after
    /// this (ADR-0006). A page's cost is O(events) in memory and a constant
    /// number of O(N) refreshes, no matter how many events arrived.
    ///
    /// Draining is unbounded on purpose: the channel is unbounded, the drain
    /// does no I/O, and a bounded budget would only spread the same work over
    /// more frames while delaying library correctness behind a constant.
    pub(crate) fn drain_library_events(&mut self) {
        let mut events = Vec::new();
        while let Ok(event) = self.scanner.try_recv() {
            events.push(event);
        }
        self.apply_library_events(events);
    }

    /// Folds a batch of library events into the projection, one catalog
    /// commit per scan-session boundary.
    ///
    /// Split from the drain so the cost bound is testable without a live
    /// scanner: `[INV-ARCH-05]` drives thousands of events through this entry
    /// point and counts whole-library refreshes.
    pub(crate) fn apply_library_events(&mut self, events: impl IntoIterator<Item = LibraryEvent>) {
        let mut page = LibraryPage::default();
        for event in events {
            match event {
                LibraryEvent::ScanStarted(scope) => {
                    self.commit_page(&mut page);
                    self.begin_session(scope);
                }
                LibraryEvent::Track(scanned) => page.push_observation(*scanned),
                LibraryEvent::TrackUnchanged { uri } => page.push_presence(uri),
                LibraryEvent::TrackRemoved { uri } => page.push_absence(uri),
                LibraryEvent::ScanFinished {
                    scope,
                    discovered,
                    rejected,
                } => {
                    self.commit_page(&mut page);
                    self.finish_session(&scope, discovered, rejected);
                }
                LibraryEvent::Error(message) => {
                    self.commit_page(&mut page);
                    self.catalog.abort_scan();
                    self.active_scans = 0;
                    self.scanning = false;
                    self.set_toast(message, true);
                }
            }
        }
        self.commit_page(&mut page);
        self.resolve_autoplay();
    }

    /// Commits `page` (if it holds anything) and leaves it empty.
    fn commit_page(&mut self, page: &mut LibraryPage) {
        if page.is_empty() {
            return;
        }
        let page = std::mem::take(page);
        page.commit(self);
    }

    fn begin_session(&mut self, scope: ScanScope) {
        self.active_scans = self.active_scans.saturating_add(1);
        self.scanning = true;
        self.catalog.begin_scan(scope);
    }

    /// Ends one session: the catalog tombstones what the session did not see
    /// and the projection is reloaded once.
    ///
    /// This is the only per-session O(N) work, which is why a scan session must
    /// correspond to a user intent (ADR-0006) and not to one worker command.
    fn finish_session(&mut self, scope: &ScanScope, discovered: usize, rejected: usize) {
        self.active_scans = self.active_scans.saturating_sub(1);
        self.scanning = self.active_scans > 0;
        match self.catalog.finish_scan() {
            Ok(_) => self.reload_library(),
            Err(CatalogError::NoActiveScan) => {}
            Err(error) => self.set_toast(format!("Catalog scan failed: {error}"), true),
        }
        self.refresh_selected_playlist();
        self.refresh_playlist_previews();
        self.refresh_recent();
        if rejected > 0 {
            self.set_toast(
                format!("{rejected} {}", text(self.language, Key::ScanSummary)),
                true,
            );
        } else if discovered > 0 {
            self.set_toast(
                format!("{discovered} {}", text(self.language, Key::AddedTracks)),
                false,
            );
        }
        if self.current_index.is_none()
            && let Ok(Some(id)) = self.catalog.last_track_id()
        {
            self.current_index = self.track_index.get(&id).copied();
        }
        self.watch_scope(scope);
    }

    /// Watches every location the session covered, so later external changes
    /// below a root the session reconciled are reported without a relaunch.
    fn watch_scope(&mut self, scope: &ScanScope) {
        for root in scope.roots() {
            self.scanner.watch(root.canonical());
        }
    }

    /// Resolves a pending command-line autoplay once its row exists.
    ///
    /// A file named on the command line is scanned (and, on a warm catalog,
    /// reported as `TrackUnchanged`), so the resolution cannot live in one
    /// event branch. It runs once per tick, after the page committed.
    fn resolve_autoplay(&mut self) {
        let Some(uri) = self.autoplay_uri.clone() else {
            return;
        };
        let Some(index) = self
            .tracks
            .iter()
            .position(|candidate| candidate.uri == uri)
        else {
            return;
        };
        self.autoplay_uri = None;
        self.play_index(index);
    }

    /// Folds rows the catalog wrote during one page into the in-memory
    /// projection.
    ///
    /// Incremental: `insert_track` maintains the id map, search keys, header
    /// refcounts, and visible lists per row, so a page costs O(rows) instead of
    /// the O(N) re-sort it replaces. Visible *order* is restored by the
    /// session-finished reload, which is the commit boundary: a table built
    /// from a page still being scanned shows scan order, exactly as it did
    /// before pages existed.
    pub(crate) fn apply_written_tracks(&mut self, written: Vec<Track>) {
        if written.is_empty() {
            return;
        }
        let current_id = self.current_track().map(|current| current.id);
        for track in written {
            self.insert_track(track);
        }
        // `insert_track` already maintained the visible lists for what it
        // appended or replaced, so only the queue projection is stale.
        self.finish_projection_update(current_id, false);
    }

    /// Removes rows the catalog marked unavailable from the projection.
    ///
    /// Incremental on purpose: a removal burst is one page, and rebuilding the
    /// catalogue per removed row is the shape ADR-0006 removed. The id map and
    /// the visible lists hold *positions*, so they are rebuilt once from the
    /// surviving slice rather than patched per removal.
    pub(crate) fn remove_tracks_by_id(&mut self, removed: &[TrackId]) {
        if removed.is_empty() {
            return;
        }
        let current_id = self.current_track().map(|current| current.id);
        let removed: HashSet<TrackId> = removed.iter().copied().collect();
        let mut tracks = Vec::with_capacity(self.tracks.len());
        let mut search_keys = Vec::with_capacity(self.track_search_keys.len());
        for (index, track) in std::mem::take(&mut self.tracks).into_iter().enumerate() {
            if removed.contains(&track.id) {
                self.derived.stats.remove(&track);
                continue;
            }
            tracks.push(track);
            search_keys.push(std::mem::take(&mut self.track_search_keys[index]));
        }
        self.tracks = tracks;
        self.track_search_keys = search_keys;
        self.track_index = build_track_index(&self.tracks);
        // The row whose menu is open may have just left the catalogue. The menu
        // names a track id, so it must not survive into a catalogue without
        // one — otherwise the popup stays on screen with every item resolving
        // to nothing.
        if self
            .track_menu
            .is_some_and(|menu| !self.track_index.contains_key(&menu.track_id))
        {
            self.track_menu = None;
        }
        // Removals shift every index above the holes, and the visible lists
        // hold *indices* into `tracks`; they cannot be patched cheaply, so they
        // are invalidated and re-derived on the next read.
        self.finish_projection_update(current_id, true);
    }

    /// Shared tail of a page's projection update: keep the playback cursor on
    /// its track and resync the queue projection.
    ///
    /// The cursor is an *index*, and a page can move rows, so it is re-resolved
    /// from the track id it named rather than trusted.
    fn finish_projection_update(&mut self, current_id: Option<TrackId>, indices_moved: bool) {
        self.current_index = current_id.and_then(|id| self.track_index.get(&id).copied());
        self.sync_library_queue();
        if indices_moved {
            self.derived.invalidate_tracks();
        } else {
            self.derived.invalidate_queue();
        }
    }

    /// Reloads the whole projection from the catalog.
    ///
    /// The session commit boundary: a finished session can have tombstoned rows
    /// anywhere in its scope, and restoring the sorted order costs one O(N log
    /// N) pass per *session* — which is exactly the cost ADR-0006 keeps, by
    /// making a session correspond to a user intent rather than to one worker
    /// command.
    pub(crate) fn reload_library(&mut self) {
        match self.catalog.available_tracks() {
            Ok(tracks) => self.replace_tracks(tracks),
            Err(error) => self.set_toast(format!("Catalog refresh failed: {error}"), true),
        }
    }

    /// Inserts or replaces a track without re-sorting or touching the queue;
    /// bulk scans batch those follow-ups until the scan finishes. The
    /// id→index map makes both the replace and the append O(1).
    ///
    /// Both shapes keep every derived structure exact, and both are O(1) in
    /// the library size:
    /// * the header counters un-count the old row before counting the new one
    ///   (a replace can rename the album or artist under an unchanged id);
    /// * the visible lists are extended for an append and fixed up in place
    ///   for a replace, so a *scanning* frame stays O(1) too.
    ///
    /// The second point is not cosmetic. A scan delivers up to 96 observations
    /// per frame (`App::tick`) and used to invalidate the whole derived layer
    /// on every batch, so the frame's unconditional `visible_track_indices`
    /// read rebuilt the O(N) index list once per scanning frame — measured at
    /// 0.33 ms/frame (release) and 2.5 ms/frame (debug) on a 100 000-track
    /// library, on top of the re-lowercasing that preceded it.
    pub(crate) fn insert_track(&mut self, track: Track) {
        let search_key = search_key_of(&track);
        let search_key_hit = self.search_key_matches(&search_key);
        let favorite = track.favorite;
        if let Some(&index) = self.track_index.get(&track.id) {
            self.derived.stats.remove(&self.tracks[index]);
            self.derived.stats.add(&track);
            self.tracks[index] = track;
            self.track_search_keys[index] = search_key;
            self.derived
                .track_replaced(index, search_key_hit, search_key_hit && favorite);
            return;
        }
        let index = self.tracks.len();
        self.derived.stats.add(&track);
        self.track_index.insert(track.id, index);
        self.track_search_keys.push(search_key);
        self.tracks.push(track);
        self.derived.track_appended(index, search_key_hit, favorite);
    }

    /// Whether a track's `artist\ttitle\talbum` key satisfies the active
    /// search filter, using the same case-insensitive `contains` the visible
    /// derivation uses.
    fn search_key_matches(&self, key: &str) -> bool {
        self.derived.search_key.is_empty() || key.contains(self.derived.search_key.as_str())
    }

    pub(crate) fn replace_tracks(&mut self, mut tracks: Vec<Track>) {
        #[cfg(test)]
        {
            self.derived.reloads += 1;
        }
        let current_id = self.current_track().map(|current| current.id);
        sort_tracks(&mut tracks);
        self.track_index = build_track_index(&tracks);
        self.track_search_keys = build_search_keys(&tracks);
        self.tracks = tracks;
        // A replace is a wholesale catalogue change (rescan, unavailable
        // batch), so the counters are rebuilt from the new list rather than
        // adjusted: the delta would require diffing two whole libraries.
        self.derived.stats = CatalogStatsIndex::default();
        self.derived.stats.rebuild(&self.tracks);
        self.current_index = current_id.and_then(|id| self.track_index.get(&id).copied());
        // A rescan can drop the row whose menu is open. The menu names a
        // track id, so it must not survive into a catalog that no longer has
        // one — otherwise the popup would stay on screen with every item
        // resolving to nothing.
        if self
            .track_menu
            .is_some_and(|menu| !self.track_index.contains_key(&menu.track_id))
        {
            self.track_menu = None;
        }
        self.sync_library_queue();
        self.derived.invalidate_tracks();
    }

    pub(crate) fn mark_track_unavailable(&mut self, track_id: TrackId) {
        let _ = self.catalog.set_available(track_id, false);
        if let Ok(tracks) = self.catalog.available_tracks() {
            self.replace_tracks(tracks);
            self.refresh_selected_playlist();
            self.refresh_recent();
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn add_music_file_by_uri(&mut self, uri: &str) {
        if let Some(path) = file_uri_to_path(uri) {
            if !is_supported_audio(&path) {
                self.set_toast(text(self.language, Key::UnsupportedFile).to_owned(), true);
                return;
            }
            self.scanner.scan(path);
        } else {
            self.set_toast(text(self.language, Key::InvalidFilePath).to_owned(), true);
        }
    }

    pub fn add_music_folder_by_uri(&mut self, uri: &str) {
        if let Some(path) = file_uri_to_path(uri) {
            let canonical = path.canonicalize().unwrap_or(path);
            if !canonical.is_dir() {
                self.set_toast(text(self.language, Key::InvalidFolder).to_owned(), true);
                return;
            }
            if !self.config.library_roots.contains(&canonical) {
                self.config.library_roots.push(canonical.clone());
                self.config.normalize();
                self.mark_persistence_dirty();
            }
            self.scanner.scan(canonical);
        } else {
            self.set_toast(text(self.language, Key::InvalidFolderPath).to_owned(), true);
        }
    }

    pub fn click_library_table_row(&mut self, index: usize, favorites_only: bool) {
        let Some(track_id) = self.tracks.get(index).map(|track| track.id) else {
            return;
        };
        if self.table_activation.register(
            TableActivationTarget::Library {
                favorites_only,
                track_id,
            },
            Instant::now(),
        ) {
            self.play_index(index);
        }
    }

    pub fn click_recent_row(&mut self, index: usize) {
        let Some(track_id) = self.recent.get(index).map(|track| track.id) else {
            return;
        };
        if self
            .table_activation
            .register(TableActivationTarget::Recent { track_id }, Instant::now())
        {
            self.play_recent(index);
        }
    }

    pub fn toggle_current_favorite(&mut self) {
        let Some(index) = self.current_index else {
            return;
        };
        let Some(track_id) = self.tracks.get(index).map(|track| track.id) else {
            return;
        };
        self.toggle_favorite(track_id);
    }

    /// Flips the favorite flag of one track by identity.
    ///
    /// Track-scoped rather than cursor-scoped because the row that asked for
    /// the change is not necessarily the playing one: a table row's context
    /// menu names its own track, and routing that through the playback cursor
    /// would star the wrong file. The index lookup goes through the
    /// maintained `track_index`, so a context action costs one hash probe
    /// instead of a scan.
    pub fn toggle_favorite(&mut self, track_id: TrackId) {
        let Some(&index) = self.track_index.get(&track_id) else {
            return;
        };
        let Some(track) = self.tracks.get_mut(index) else {
            return;
        };
        track.favorite = !track.favorite;
        let favorite = track.favorite;
        if let Err(error) = self.catalog.set_favorite(track_id, favorite) {
            track.favorite = !favorite;
            self.set_toast(format!("Could not update favorites: {error}"), true);
            return;
        }
        self.derived.favorites_dirty = true;
        let message = if favorite {
            format!("{} · {}", text(self.language, Key::Favorited), track.title)
        } else {
            format!(
                "{} · {}",
                text(self.language, Key::Unfavorited),
                track.title
            )
        };
        self.set_toast(message, false);
    }

    /// Whether `track_id` is currently marked as a favorite, or `None` when the
    /// track is not in the library (a stale row action).
    #[must_use]
    pub fn is_favorite(&self, track_id: TrackId) -> Option<bool> {
        self.track_index
            .get(&track_id)
            .and_then(|index| self.tracks.get(*index))
            .map(|track| track.favorite)
    }

    /// Appends one track to the currently selected playlist.
    pub fn add_track_to_selected_playlist(&mut self, track_id: TrackId) {
        let Some(playlist_id) = self.selected_playlist_id else {
            return;
        };
        match self.catalog.add_to_playlist(playlist_id, track_id) {
            Ok(_) => {
                self.refresh_selected_playlist();
                self.selected_playlist_row = self.playlist_tracks.len().checked_sub(1);
            }
            Err(error) => self.set_toast(format!("Could not update playlist: {error}"), true),
        }
    }

    pub fn set_playlist_display(&mut self, display: PlaylistDisplay) {
        if self.config.playlist_display != display {
            self.config.playlist_display = display;
            self.mark_persistence_dirty();
        }
    }

    #[must_use]
    pub fn selected_playlist_id(&self) -> Option<PlaylistId> {
        self.selected_playlist_id
    }

    #[must_use]
    pub const fn playlist_detail_open(&self) -> bool {
        matches!(self.playlist_level, PlaylistLevel::Detail)
    }

    pub fn open_playlist(&mut self, playlist_id: PlaylistId) {
        self.select_playlist(playlist_id);
        self.playlist_level = PlaylistLevel::Detail;
    }

    pub fn close_playlist_detail(&mut self) {
        self.playlist_level = PlaylistLevel::Collection;
        self.selected_playlist_row = None;
        self.pending_playlist_delete = None;
    }

    #[must_use]
    pub fn selected_playlist(&self) -> Option<&Playlist> {
        let selected = self.selected_playlist_id?;
        self.playlists
            .iter()
            .find(|playlist| playlist.id == selected)
    }

    #[must_use]
    pub fn selected_playlist_tracks(&self) -> &[Track] {
        &self.playlist_tracks
    }

    pub(crate) fn refresh_recent(&mut self) {
        match self.catalog.recent_tracks(RECENT_TRACK_LIMIT) {
            Ok(recent) => self.recent = recent,
            Err(error) => {
                self.set_toast(format!("Could not read playback history: {error}"), true);
            }
        }
    }

    #[must_use]
    pub fn favorite_count(&self) -> usize {
        self.tracks.iter().filter(|track| track.favorite).count()
    }

    /// Cheap length probe that never materializes the filtered list when a
    /// filter is not active (the whole library's length is the answer).
    pub fn visible_track_count(&mut self, favorites_only: bool) -> usize {
        if self.derived.search_key.is_empty() {
            if favorites_only {
                self.tracks.iter().filter(|track| track.favorite).count()
            } else {
                self.tracks.len()
            }
        } else {
            self.visible_track_indices(favorites_only).len()
        }
    }

    /// Distinct album names across the whole library, case-insensitively.
    ///
    /// O(1): maintained incrementally as tracks are inserted and replaced.
    #[must_use]
    pub fn album_count(&self) -> usize {
        self.derived.stats.albums.len()
    }

    /// Distinct artist names across the whole library, case-insensitively.
    ///
    /// O(1): maintained incrementally as tracks are inserted and replaced.
    #[must_use]
    pub fn artist_count(&self) -> usize {
        self.derived.stats.artists.len()
    }

    /// Library-wide distinct-name counts, for callers that want both.
    ///
    /// O(1). The Library header and the Settings overview both render this
    /// pair every frame; reading two `len()`s instead of taking two snapshots
    /// keeps them from having to agree on an accessor to share one walk.
    #[must_use]
    pub fn catalog_stats(&self) -> CatalogStats {
        self.derived.stats.stats()
    }

    /// Derives (if stale) and returns the visible track indices for the
    /// current view.
    pub fn visible_track_indices(&mut self, favorites_only: bool) -> &[usize] {
        // Only re-lowercase (and re-allocate) when the raw search text
        // actually changed; the old code built a fresh lowercase String on
        // every frame even with an untouched (or empty) field.
        if self.search != self.derived.search_source {
            let lowered = self.search.to_lowercase();
            self.search.clone_into(&mut self.derived.search_source);
            self.derived.search_key = lowered;
            self.derived.library_dirty = true;
            self.derived.favorites_dirty = true;
        }
        let dirty = if favorites_only {
            &mut self.derived.favorites_dirty
        } else {
            &mut self.derived.library_dirty
        };
        if *dirty {
            // The key is compared per track; clone it out of the struct so
            // the borrow of `self.derived` ends before the track filter
            // borrows `self.tracks`.
            let search_key = self.derived.search_key.clone();
            let visible: Vec<usize> = self
                .track_search_keys
                .iter()
                .enumerate()
                .filter(|(index, _)| !favorites_only || self.tracks[*index].favorite)
                .filter(|(_, key)| search_key.is_empty() || key.contains(&search_key))
                .map(|(index, _)| index)
                .collect();
            if favorites_only {
                self.derived.favorites_visible = visible;
                self.derived.favorites_dirty = false;
            } else {
                self.derived.library_visible = visible;
                self.derived.library_dirty = false;
            }
        }
        if favorites_only {
            &self.derived.favorites_visible
        } else {
            &self.derived.library_visible
        }
    }

    /// The catalogue, for presentation that only reads it.
    ///
    /// Shared access only: mutating through this slice is what the private
    /// field and the `insert_track`/`replace_tracks` pair exist to prevent.
    #[must_use]
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Returns the (already-derived) visible track indices for the current
    /// view without re-deriving them. Call
    /// [`Self::visible_track_indices`] first.
    #[must_use]
    pub fn derived_visible(&self, favorites_only: bool) -> &[usize] {
        if favorites_only {
            &self.derived.favorites_visible
        } else {
            &self.derived.library_visible
        }
    }

    #[must_use]
    pub fn library_roots(&self) -> &[PathBuf] {
        &self.config.library_roots
    }

    pub fn remove_library_root(&mut self, index: usize) -> Option<PathBuf> {
        if index < self.config.library_roots.len() {
            let removed = self.config.library_roots.remove(index);
            self.mark_persistence_dirty();
            Some(removed)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn language(&self) -> Language {
        self.language
    }

    #[must_use]
    pub const fn language_preference(&self) -> LanguagePreference {
        self.config.language
    }

    pub fn set_scan_policy(&mut self, policy: ScanPolicy) {
        if self.config.scan_policy != policy {
            self.config.scan_policy = policy;
            self.mark_persistence_dirty();
        }
    }

    /// Queues a full reconciliation of every library root.
    ///
    /// The manual-refresh entry point for `ScanPolicy::Manual` (and a
    /// convenience for everyone else): walks every root, re-decodes
    /// anything whose evidence no longer matches (new files, retags,
    /// re-encodes), and drops tracks whose files vanished. No-op while a
    /// scan is already in flight — the scanner processes roots serially,
    /// so a second identical request would just duplicate the walk.
    pub fn rescan_library(&mut self) {
        if self.scanning || self.active_scans > 0 {
            return;
        }
        let roots = self.config.library_roots.clone();
        if roots.is_empty() {
            return;
        }
        if let Ok(cache) = self.catalog.audio_evidence_cache() {
            self.scanner.set_audio_evidence_cache(cache);
        }
        for root in roots {
            self.scanner.watch(&root);
            self.scanner.scan(root);
        }
    }

    pub(crate) fn sync_library_queue(&mut self) {
        if self.queue_source != QueueSource::Library {
            return;
        }
        let preferred = self
            .playback_queue
            .current()
            .or_else(|| self.current_track().map(|track| track.id));
        self.playback_queue.replace(
            self.tracks.iter().map(|track| track.id).collect(),
            preferred,
        );
        self.derived.invalidate_queue();
    }
}
