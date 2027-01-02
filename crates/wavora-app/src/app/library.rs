//! Library ingestion and browsing: scans, search, visible-track
//! caching, table interactions, favorites, and recents.

use super::helpers::*;
use super::page::LibraryPage;
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndexRebuild {
    #[default]
    Idle,
    Running {
        updated: usize,
        total: usize,
        automatic: bool,
    },
    Finished {
        updated: usize,
        skipped: usize,
        automatic: bool,
    },
    Failed,
}

impl IndexRebuild {
    #[must_use]
    pub const fn busy(self) -> bool {
        matches!(self, Self::Running { .. })
    }
}

#[derive(Debug, Default)]
pub(super) struct IndexMaintenance {
    pub(super) status: IndexRebuild,
    skipped: usize,
    failed: bool,
    pub(super) ui_changed: bool,
}

impl IndexMaintenance {
    pub(super) fn start(&mut self, total: usize, automatic: bool) {
        self.status = IndexRebuild::Running {
            updated: 0,
            total,
            automatic,
        };
        self.skipped = 0;
        self.failed = false;
    }

    pub(super) const fn busy(&self) -> bool {
        self.status.busy()
    }

    fn note_updated(&mut self, count: usize) -> bool {
        if count == 0 {
            return false;
        }
        if let IndexRebuild::Running { updated, total, .. } = &mut self.status {
            *updated = updated.saturating_add(count);
            if *updated > *total {
                *total = *updated;
            }
            return true;
        }
        false
    }

    fn note_skipped(&mut self, count: usize) {
        if self.busy() {
            self.skipped = self.skipped.saturating_add(count);
        }
    }

    fn note_failed(&mut self) {
        if self.busy() {
            self.failed = true;
        }
    }

    fn complete(&mut self) -> bool {
        let IndexRebuild::Running {
            updated, automatic, ..
        } = self.status
        else {
            return false;
        };
        let skipped = std::mem::take(&mut self.skipped);
        let failed = std::mem::take(&mut self.failed);
        self.status = if failed {
            IndexRebuild::Failed
        } else if automatic && updated == 0 {
            IndexRebuild::Idle
        } else {
            IndexRebuild::Finished {
                updated,
                skipped,
                automatic,
            }
        };
        true
    }
}

pub(super) fn loose_track_uris(tracks: &[Track], roots: &[PathBuf]) -> Vec<String> {
    let root_matchers = normalized_roots(roots);
    tracks
        .iter()
        .filter(|track| {
            file_uri_to_path(&track.uri).is_some_and(|path| {
                !root_matchers
                    .iter()
                    .any(|root| path_under_root(&path, root))
            })
        })
        .map(|track| track.uri.clone())
        .collect()
}

impl App {
    #[must_use]
    pub const fn index_rebuild_status(&self) -> IndexRebuild {
        self.index_maintenance.status
    }

    #[must_use]
    pub const fn artwork_generation(&self) -> u64 {
        self.artwork_generation
    }

    pub(crate) fn mark_index_ui_changed(&mut self) {
        if self.view == View::Settings && self.settings_category == SettingsCategory::Library {
            self.index_maintenance.ui_changed = true;
        }
    }

    pub(crate) fn note_index_tracks_updated(&mut self, count: usize) {
        if self.index_maintenance.note_updated(count) {
            self.mark_index_ui_changed();
        }
    }

    fn finish_index_rebuild(&mut self) {
        if !self.index_maintenance.complete() {
            return;
        }
        self.catalog.maintenance_checkpoint();
        self.artwork_generation = self.artwork_generation.wrapping_add(1);
        self.request_playback_io(false);
        self.mark_index_ui_changed();
    }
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
                LibraryEvent::LooseReconcileStarted => {
                    self.commit_page(&mut page);
                    self.active_scans = self.active_scans.saturating_add(1);
                    self.scanning = true;
                    self.mark_index_ui_changed();
                }
                LibraryEvent::LooseTracksReconciled {
                    missing,
                    discovered,
                    rejected,
                } => {
                    self.commit_page(&mut page);
                    self.finish_loose_reconcile(&missing, discovered, rejected);
                }
                LibraryEvent::IndexRefreshStarted { total } => {
                    self.commit_page(&mut page);
                    self.active_scans = self.active_scans.saturating_add(1);
                    self.scanning = true;
                    if !self.index_maintenance.busy() {
                        self.index_maintenance.start(total, true);
                    }
                    self.mark_index_ui_changed();
                }
                LibraryEvent::IndexRefreshFinished { refreshed, skipped } => {
                    self.commit_page(&mut page);
                    self.finish_index_refresh(refreshed, skipped);
                }
                LibraryEvent::IndexRebuildCompleted => {
                    self.commit_page(&mut page);
                    self.finish_index_rebuild();
                }
                LibraryEvent::SelectionStarted => {
                    self.commit_page(&mut page);
                    self.scanning_selection = true;
                }
                LibraryEvent::SelectionFinished { uris, enqueue } => {
                    self.commit_page(&mut page);
                    self.finish_selection(&uris, enqueue);
                    self.scanning_selection = false;
                    self.index_maintenance.ui_changed = true;
                }
                LibraryEvent::ScanStarted(scope) => {
                    self.commit_page(&mut page);
                    self.begin_session(scope);
                }
                LibraryEvent::Track(scanned) => page.push_observation(*scanned),
                LibraryEvent::TrackUnchanged { uri } => page.push_presence(uri),
                LibraryEvent::TrackRemoved { uri } => page.push_absence(uri),
                LibraryEvent::DirectoryRemoved { uri_prefix } => page.push_dir_absence(uri_prefix),
                LibraryEvent::ScanFinished {
                    scope,
                    discovered,
                    rejected,
                } => {
                    self.commit_page(&mut page);
                    self.finish_session(&scope, discovered, rejected);
                }
                LibraryEvent::WatchBatchFinished { updated } => {
                    self.commit_page(&mut page);
                    if updated > 0 {
                        self.finish_watched_batch();
                    }
                }
                LibraryEvent::Error(message) => {
                    self.commit_page(&mut page);
                    self.catalog.abort_scan();
                    if self.index_maintenance.busy() {
                        self.index_maintenance.note_failed();
                    } else {
                        self.active_scans = 0;
                        self.scanning = false;
                    }
                    self.mark_index_ui_changed();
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
        self.mark_index_ui_changed();
    }

    /// Ends one session: the catalog tombstones what the session did not see
    /// and the projection is reloaded once.
    ///
    /// This is the only per-session O(N) work, which is why a scan session must
    /// correspond to a user intent (ADR-0006) and not to one worker command.
    fn finish_session(&mut self, scope: &ScanScope, discovered: usize, rejected: usize) {
        self.active_scans = self.active_scans.saturating_sub(1);
        self.scanning = self.active_scans > 0;
        let in_index_rebuild = self.index_maintenance.busy();
        match self.catalog.finish_scan() {
            Ok(_) => self.reload_library(),
            Err(CatalogError::NoActiveScan) => {}
            Err(error) => self.set_toast(
                format!("{}: {error}", text(self.language, Key::CatalogScanFailed)),
                true,
            ),
        }
        self.refresh_selected_playlist();
        self.refresh_playlist_previews();
        self.refresh_recent();
        if !in_index_rebuild {
            if rejected > 0 {
                let key = if rejected == 1 {
                    Key::ScanSummarySingular
                } else {
                    Key::ScanSummary
                };
                self.set_toast(format!("{rejected} {}", text(self.language, key)), true);
            } else if discovered > 0 {
                let key = if discovered == 1 {
                    Key::AddedTrack
                } else {
                    Key::AddedTracks
                };
                self.set_toast(format!("{discovered} {}", text(self.language, key)), false);
            }
        }
        if self.current_index.is_none()
            && let Ok(Some(id)) = self.catalog.last_track_id()
        {
            self.current_index = self.track_index.get(&id).copied();
        }
        self.watch_scope(scope);
        if self.active_scans == 0
            && let Ok(active_hashes) = self.catalog.active_artwork_hashes()
        {
            self.scanner.prune_artwork_cache(active_hashes);
        }
        self.index_maintenance.note_skipped(rejected);
        self.mark_index_ui_changed();
    }

    /// Ends a batched reconciliation of loose (out-of-root) tracks: drops any
    /// confirmed-missing entries while preserving playlist tombstones, reports
    /// decode errors or updated tracks, and prunes artwork once idle.
    fn finish_loose_reconcile(
        &mut self,
        missing: &HashSet<String>,
        discovered: usize,
        rejected: usize,
    ) {
        self.active_scans = self.active_scans.saturating_sub(1);
        self.scanning = self.active_scans > 0;
        let in_index_rebuild = self.index_maintenance.busy();
        if !missing.is_empty() {
            let ids: Vec<_> = self
                .tracks
                .iter()
                .filter(|t| missing.contains(&t.uri))
                .map(|t| t.id)
                .collect();
            if !ids.is_empty() {
                match self.catalog.set_unavailable(&ids) {
                    Ok(changed) if changed > 0 => self.remove_tracks_by_id(&ids),
                    Ok(_) => {}
                    Err(error) => self.set_toast(
                        format!("{}: {error}", text(self.language, Key::CatalogUpdateFailed)),
                        true,
                    ),
                }
            }
        }
        if discovered > 0 {
            self.reload_library();
            self.refresh_selected_playlist();
            self.refresh_playlist_previews();
            self.refresh_recent();
        }
        if !in_index_rebuild {
            if rejected > 0 {
                let key = if rejected == 1 {
                    Key::ScanSummarySingular
                } else {
                    Key::ScanSummary
                };
                self.set_toast(format!("{rejected} {}", text(self.language, key)), true);
            } else if discovered > 0 {
                let key = if discovered == 1 {
                    Key::AddedTrack
                } else {
                    Key::AddedTracks
                };
                self.set_toast(format!("{discovered} {}", text(self.language, key)), false);
            }
        }
        if self.active_scans == 0
            && let Ok(active_hashes) = self.catalog.active_artwork_hashes()
        {
            self.scanner.prune_artwork_cache(active_hashes);
        }
        self.index_maintenance.note_skipped(rejected);
        self.mark_index_ui_changed();
    }

    fn finish_index_refresh(&mut self, refreshed: usize, skipped: usize) {
        self.active_scans = self.active_scans.saturating_sub(1);
        self.scanning = self.active_scans > 0;
        if refreshed > 0 {
            self.reload_library();
            self.refresh_selected_playlist();
            self.refresh_playlist_previews();
            self.refresh_recent();
        }
        if self.active_scans == 0
            && let Ok(active_hashes) = self.catalog.active_artwork_hashes()
        {
            self.scanner.prune_artwork_cache(active_hashes);
        }
        self.index_maintenance.note_skipped(skipped);
        self.mark_index_ui_changed();
    }

    /// Finalizes a background filesystem-watcher batch that added or updated
    /// at least one track.
    ///
    /// Restores canonical library sort order and refreshes derived views
    /// without opening a catalog scan session, re-registering watches, or
    /// flashing scan-progress / error-toast notifications.
    pub(crate) fn finish_watched_batch(&mut self) {
        self.reload_library();
        self.refresh_selected_playlist();
        self.refresh_playlist_previews();
        self.refresh_recent();
        if self.current_index.is_none()
            && let Ok(Some(id)) = self.catalog.last_track_id()
        {
            self.current_index = self.track_index.get(&id).copied();
        }
        if self.active_scans == 0
            && let Ok(active_hashes) = self.catalog.active_artwork_hashes()
        {
            self.scanner.prune_artwork_cache(active_hashes);
        }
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
            self.close_track_menu();
        }
        // Removals shift every index above the holes, and the visible lists
        // hold *indices* into `tracks`; they cannot be patched cheaply, so they
        // are invalidated and re-derived on the next read.
        self.finish_projection_update(current_id, true);
        self.refresh_selected_playlist();
        self.refresh_playlist_previews();
        self.refresh_recent();
        if self.active_scans == 0
            && let Ok(active_hashes) = self.catalog.active_artwork_hashes()
        {
            self.scanner.prune_artwork_cache(active_hashes);
        }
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
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::CatalogRefreshFailed)
                ),
                true,
            ),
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
            self.close_track_menu();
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

    /// Explicit play/enqueue actions never change the watched folders.
    pub fn open_selection(&mut self, paths: Vec<PathBuf>, enqueue: bool) {
        if !enqueue {
            self.autoplay_uri = None;
        }
        self.scanner.scan_selection(paths, enqueue);
    }

    fn finish_selection(&mut self, uris: &[String], enqueue: bool) {
        if uris.is_empty() {
            self.set_toast(text(self.language, Key::UnsupportedFile).to_owned(), true);
            return;
        }
        self.finish_watched_batch();
        let by_uri: HashMap<_, _> = self
            .tracks
            .iter()
            .map(|track| (track.uri.as_str(), track.id))
            .collect();
        let ids: Vec<_> = uris
            .iter()
            .filter_map(|uri| by_uri.get(uri.as_str()).copied())
            .collect();
        if ids.is_empty() {
            self.set_toast(text(self.language, Key::UnsupportedFile).to_owned(), true);
        } else if enqueue {
            if self.current_index.is_none() && self.queue_source == QueueSource::Library {
                self.playback_queue = PlaybackQueue::new(Vec::new(), None);
            }
            self.queue_source = QueueSource::Selection;
            self.playback_queue.append(&ids);
            if self.current_index.is_none() {
                self.current_index = self
                    .playback_queue
                    .current()
                    .and_then(|id| self.track_index.get(&id).copied());
            }
            self.derived.invalidate_queue();
            self.reserve_next();
        } else {
            self.start_queue(QueueSource::Selection, ids, 0);
        }
    }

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
            if favorites_only {
                self.play_favorite_track(track_id);
            } else {
                self.play_index(index);
            }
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
            self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::UpdateFavoritesFailed)
                ),
                true,
            );
            return;
        }
        self.derived.favorites_dirty = true;
        self.derived.stats.set_favorite(favorite);
        for item in &mut self.recent {
            if item.id == track_id {
                item.favorite = favorite;
            }
        }
        for entry in &mut self.most_played {
            if entry.track.id == track_id {
                entry.track.favorite = favorite;
            }
        }
        let message = if favorite {
            format!("{} · {}", text(self.language, Key::Favorited), track.title)
        } else {
            format!(
                "{} · {}",
                text(self.language, Key::Unfavorited),
                track.title
            )
        };
        self.sync_library_queue();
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

    pub(crate) fn refresh_recent(&mut self) {
        match self.catalog.recent_tracks(RECENT_TRACK_LIMIT) {
            Ok(recent) => self.recent = recent,
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::ReadPlaybackHistoryFailed)
                    ),
                    true,
                );
            }
        }
        match self
            .catalog
            .most_played_tracks(MOST_PLAYED_LIMIT, MOST_PLAYED_MIN_PLAYS)
        {
            Ok(most_played) => self.most_played = most_played,
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::ReadPlaybackHistoryFailed)
                    ),
                    true,
                );
            }
        }
    }

    #[must_use]
    pub fn favorite_count(&self) -> usize {
        self.derived.stats.favorites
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
            let remaining_roots = normalized_roots(&self.config.library_roots);
            let removed_canonical = removed.canonicalize().ok();
            let covered_by_remaining = remaining_roots
                .iter()
                .any(|root| path_under_root(&removed, root));
            if !covered_by_remaining {
                self.scanner.unwatch(&removed);
                // Re-arm any remaining child roots that were nested inside the
                // removed parent so recursive watches stay intact.
                for child in &self.config.library_roots {
                    if path_under_root_with_canonical(child, &removed, removed_canonical.as_deref())
                    {
                        self.scanner.watch(child);
                    }
                }
            }
            let removed_ids: Vec<TrackId> = self
                .tracks
                .iter()
                .filter(|track| {
                    file_uri_to_path(&track.uri).is_some_and(|path| {
                        path_under_root_with_canonical(
                            &path,
                            &removed,
                            removed_canonical.as_deref(),
                        ) && !remaining_roots
                            .iter()
                            .any(|root| path_under_root(&path, root))
                    })
                })
                .map(|track| track.id)
                .collect();
            if !removed_ids.is_empty() {
                match self.catalog.set_unavailable(&removed_ids) {
                    Ok(changed) if changed > 0 => self.remove_tracks_by_id(&removed_ids),
                    Ok(_) => {}
                    Err(error) => self.set_toast(
                        format!("{}: {error}", text(self.language, Key::CatalogUpdateFailed)),
                        true,
                    ),
                }
            }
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

    /// Queues a full reconciliation of every library root, plus a batched
    /// reconciliation for any loose (out-of-root) tracks imported individually.
    ///
    /// The manual-refresh entry point for `ScanPolicy::Manual` (and a
    /// convenience for everyone else): walks every root, re-decodes
    /// anything whose evidence no longer matches (new files, retags,
    /// re-encodes), and drops tracks whose files vanished. No-op while a
    /// scan or index rebuild is already in flight.
    pub fn rescan_library(&mut self) {
        if self.scanning || self.active_scans > 0 || self.index_maintenance.busy() {
            return;
        }
        let roots = self.config.library_roots.clone();
        let loose_uris = loose_track_uris(&self.tracks, &roots);
        if roots.is_empty() && loose_uris.is_empty() {
            self.set_toast(text(self.language, Key::NoFoldersToScan).to_owned(), false);
            return;
        }
        if let Ok(cache) = self.catalog.audio_evidence_cache() {
            self.scanner.set_audio_evidence_cache(cache);
        }
        self.scanning = true;
        self.mark_index_ui_changed();
        for root in &roots {
            self.scanner.watch(root);
            self.scanner.scan(root);
        }
        if !loose_uris.is_empty() {
            self.scanner.reconcile_loose_tracks(loose_uris, roots);
        }
    }

    /// Rebuilds the entire derived library index (metadata tags, container
    /// properties, and disk cover cache) across all roots and loose tracks.
    ///
    /// Preserves durable `TrackId`s, playlists, favorites, playback history,
    /// and decoded PCM/Chromaprint identity evidence so unchanged audio skips
    /// expensive PCM decoding. Interrupted rebuilds resume automatically on
    /// the next launch via per-track `metadata_version = 0` rows.
    pub fn rebuild_library_index(&mut self) {
        if self.scanning || self.active_scans > 0 || self.index_maintenance.busy() {
            return;
        }
        let roots = self.config.library_roots.clone();
        let loose_uris = loose_track_uris(&self.tracks, &roots);
        if roots.is_empty() && loose_uris.is_empty() {
            self.set_toast(text(self.language, Key::NoFoldersToScan).to_owned(), false);
            return;
        }
        let invalidated = match self.catalog.invalidate_metadata_index() {
            Ok(count) => count,
            Err(error) => {
                self.index_maintenance.status = IndexRebuild::Failed;
                self.mark_index_ui_changed();
                self.set_toast(
                    format!("{}: {error}", text(self.language, Key::IndexRebuildFailed)),
                    true,
                );
                return;
            }
        };
        let cache = match self.catalog.audio_evidence_cache() {
            Ok(cache) => cache,
            Err(error) => {
                self.index_maintenance.status = IndexRebuild::Failed;
                self.mark_index_ui_changed();
                self.set_toast(
                    format!("{}: {error}", text(self.language, Key::IndexRebuildFailed)),
                    true,
                );
                return;
            }
        };
        self.scanner.set_audio_evidence_cache(cache);
        self.scanner.clear_artwork_cache();
        self.artwork_generation = self.artwork_generation.wrapping_add(1);
        self.index_maintenance
            .start(invalidated.max(self.tracks.len()), false);
        self.mark_index_ui_changed();
        for root in &roots {
            self.scanner.watch(root);
            self.scanner.scan(root);
        }
        if !loose_uris.is_empty() {
            self.scanner.reconcile_loose_tracks(loose_uris, roots);
        }
        self.scanner.finish_index_rebuild();
        self.request_animation_frame();
    }

    pub(crate) fn sync_library_queue(&mut self) {
        // A selection is one transaction from the queue's perspective. In
        // particular, do not append new rows twice via library synchronization.
        if self.scanning_selection {
            return;
        }
        let tracks = match self.queue_source.clone() {
            QueueSource::Selection => {
                let entries = self.playback_queue.entries();
                if entries.iter().all(|id| self.track_index.contains_key(id)) {
                    return;
                }
                entries
                    .iter()
                    .copied()
                    .filter(|id| self.track_index.contains_key(id))
                    .collect()
            }
            QueueSource::Library => self.tracks.iter().map(|track| track.id).collect(),
            QueueSource::Favorites => self
                .tracks
                .iter()
                .filter(|track| track.favorite)
                .map(|track| track.id)
                .collect(),
            QueueSource::Recent => self
                .recent
                .iter()
                .filter(|track| self.track_index.contains_key(&track.id))
                .map(|track| track.id)
                .collect(),
            QueueSource::DailyMix => self.daily_mix().to_vec(),
            QueueSource::MostPlayed => self
                .most_played
                .iter()
                .filter(|entry| self.track_index.contains_key(&entry.track.id))
                .map(|entry| entry.track.id)
                .collect(),
            QueueSource::Album { key, .. } => {
                self.albums();
                self.album(&key)
                    .map(|album| {
                        album
                            .tracks
                            .iter()
                            .copied()
                            .filter(|id| self.track_index.contains_key(id))
                            .collect()
                    })
                    .unwrap_or_default()
            }
            QueueSource::Playlist(playlist_id) => {
                self.sync_active_playlist_queue(playlist_id);
                return;
            }
        };
        let preferred = self
            .playback_queue
            .current()
            .or_else(|| self.current_track().map(|track| track.id));
        if self.playback_queue.replace(tracks, preferred) {
            self.derived.invalidate_queue();
            self.reserve_next();
        }
    }
}

fn normalized_roots(roots: &[PathBuf]) -> Vec<(PathBuf, Option<PathBuf>)> {
    roots
        .iter()
        .map(|root| (root.clone(), root.canonicalize().ok()))
        .collect()
}

fn path_under_root(path: &Path, root: &(PathBuf, Option<PathBuf>)) -> bool {
    path_under_root_with_canonical(path, &root.0, root.1.as_deref())
}

fn path_under_root_with_canonical(
    path: &Path,
    raw_root: &Path,
    canonical_root: Option<&Path>,
) -> bool {
    path.starts_with(raw_root) || canonical_root.is_some_and(|canon| path.starts_with(canon))
}

#[cfg(test)]
mod watcher_event_tests {
    use super::*;
    use wavora_media::{AcousticFingerprint, FileIdentity, ScannedTrack};

    fn test_app(dir: &Path) -> App {
        let store = PersistenceStore::in_dir(dir);
        let config = AppConfig {
            language: LanguagePreference::English,
            ..AppConfig::default()
        };
        App::new(config, store, &[], SharedVisualState::default()).expect("create app")
    }

    fn scanned_track(path: impl AsRef<Path>, title: &str, sig_byte: u8) -> ScannedTrack {
        let path = path.as_ref();
        let mut track = Track::from_path(TrackId::new(), path_to_file_uri(path), path);
        track.title = title.to_owned();
        track.artist = "Artist".to_owned();
        track.album = "Album".to_owned();
        track.duration_ms = 120_000;
        ScannedTrack {
            track,
            path: PathBuf::from(path),
            file: FileIdentity {
                device: Some(1),
                inode: Some(u64::from(sig_byte)),
                size_bytes: 1024,
                modified_ns: 100,
            },
            audio_signature: [sig_byte; 32],
            acoustic_fingerprint: AcousticFingerprint::from_parts(1, Vec::new()),
        }
    }

    #[test]
    fn watched_batch_updates_library_silently_in_sorted_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());

        let zeta = scanned_track("/music/zeta.flac", "Zeta", 1);
        let alpha = scanned_track("/music/alpha.flac", "Alpha", 2);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(zeta)),
            LibraryEvent::Track(Box::new(alpha)),
            LibraryEvent::WatchBatchFinished { updated: 2 },
        ]);

        assert!(!app.scanning);
        assert_eq!(app.active_scans, 0);
        assert!(app.toast.is_none(), "watcher batch should not show a toast");
        let titles: Vec<&str> = app.tracks().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["Alpha", "Zeta"]);
    }

    #[test]
    fn manual_scan_summary_uses_singular_and_plural_copy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        let scope = ScanScope::single(dir.path());

        app.apply_library_events([
            LibraryEvent::ScanStarted(scope.clone()),
            LibraryEvent::ScanFinished {
                scope: scope.clone(),
                discovered: 0,
                rejected: 1,
            },
        ]);
        let toast = app.transient_toast().expect("singular rejected toast");
        assert!(toast.is_error);
        assert_eq!(toast.message, "1 file could not be decoded and was skipped");

        app.apply_library_events([
            LibraryEvent::ScanStarted(scope.clone()),
            LibraryEvent::ScanFinished {
                scope: scope.clone(),
                discovered: 0,
                rejected: 2,
            },
        ]);
        let toast = app.transient_toast().expect("plural rejected toast");
        assert!(toast.is_error);
        assert_eq!(
            toast.message,
            "2 files could not be decoded and were skipped"
        );

        app.apply_library_events([
            LibraryEvent::ScanStarted(scope.clone()),
            LibraryEvent::ScanFinished {
                scope,
                discovered: 1,
                rejected: 0,
            },
        ]);
        let toast = app.transient_toast().expect("singular added toast");
        assert!(!toast.is_error);
        assert_eq!(toast.message, "1 track added");
    }

    #[test]
    fn directory_removed_only_drops_tracks_under_matching_prefix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());

        let album = dir.path().join("Album");
        let t1 = scanned_track(album.join("01.flac"), "One", 1);
        let t2 = scanned_track(album.join("disc2/02.flac"), "Two", 2);
        let sibling = scanned_track(dir.path().join("Album2/03.flac"), "Three", 3);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(t1)),
            LibraryEvent::Track(Box::new(t2)),
            LibraryEvent::Track(Box::new(sibling)),
            LibraryEvent::WatchBatchFinished { updated: 3 },
        ]);
        assert_eq!(app.tracks().len(), 3);

        app.apply_library_events([LibraryEvent::DirectoryRemoved {
            uri_prefix: format!("{}/", path_to_file_uri(&album)),
        }]);

        let titles: Vec<&str> = app.tracks().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["Three"]);
        assert!(app.transient_toast().is_none());
    }

    #[test]
    fn loose_reconcile_tracks_scanning_state_removes_missing_and_keeps_playlist_links() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let path = dir.path().join("gone.flac");
        let gone = scanned_track(&path, "Gone", 1);
        let uri = gone.track.uri.clone();
        let kept = scanned_track(dir.path().join("keep.flac"), "Keep", 2);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(gone)),
            LibraryEvent::Track(Box::new(kept)),
            LibraryEvent::WatchBatchFinished { updated: 2 },
        ]);
        let id = app.catalog.track_id_for_uri(&uri).unwrap().unwrap();
        let list = app.catalog.create_playlist("Test").unwrap();
        app.catalog.add_to_playlist(list.id, id).unwrap();

        app.apply_library_events([LibraryEvent::LooseReconcileStarted]);
        assert!(app.scanning);
        assert_eq!(app.active_scans, 1);

        app.apply_library_events([LibraryEvent::LooseTracksReconciled {
            missing: HashSet::from([uri.clone()]),
            discovered: 0,
            rejected: 0,
        }]);
        assert!(!app.scanning);
        assert_eq!(app.active_scans, 0);
        assert_eq!(app.tracks().len(), 1);
        assert_eq!(app.tracks()[0].title, "Keep");
        assert_eq!(
            app.catalog.playlist_entries(list.id).unwrap()[0].track_id,
            id
        );
        assert!(app.transient_toast().is_none());
        app.apply_library_events([LibraryEvent::TrackUnchanged { uri }]);
        assert!(app.tracks().iter().any(|track| track.id == id));
    }

    #[test]
    fn remove_library_root_marks_exclusive_tracks_unavailable_and_preserves_nested_coverage() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        app.config.library_roots = vec![
            PathBuf::from("/music"),
            PathBuf::from("/music/jazz"),
            PathBuf::from("/other"),
        ];

        let jazz = scanned_track("/music/jazz/a.flac", "Jazz", 1);
        let rock = scanned_track("/music/rock/r.flac", "Rock", 4);
        let other = scanned_track("/other/b.flac", "Other", 2);
        let other_uri = other.track.uri.clone();
        let loose = scanned_track("/downloads/c.flac", "Loose", 3);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(jazz)),
            LibraryEvent::Track(Box::new(rock)),
            LibraryEvent::Track(Box::new(other)),
            LibraryEvent::Track(Box::new(loose)),
            LibraryEvent::WatchBatchFinished { updated: 4 },
        ]);
        let other_id = app.catalog.track_id_for_uri(&other_uri).unwrap().unwrap();
        let playlist = app.catalog.create_playlist("Saved").unwrap();
        app.catalog.add_to_playlist(playlist.id, other_id).unwrap();

        // Removing `/music` drops `/music/rock/r.flac` while keeping `/music/jazz/a.flac`
        // because `/music/jazz` is still a monitored root.
        assert_eq!(app.remove_library_root(0), Some(PathBuf::from("/music")));
        let titles: Vec<&str> = app.tracks().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["Jazz", "Loose", "Other"]);

        // Removing `/other` drops `/other/b.flac` while preserving playlist links and loose tracks.
        assert_eq!(app.remove_library_root(1), Some(PathBuf::from("/other")));
        let titles: Vec<&str> = app.tracks().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["Jazz", "Loose"]);
        assert_eq!(
            app.catalog.playlist_entries(playlist.id).unwrap()[0].track_id,
            other_id
        );
    }

    fn write_silent_wav(path: &Path, declared_bytes: u32) {
        // Write a tiny valid PCM WAV file so `scan_paths_parallel` succeeds on it.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + declared_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&declared_bytes.to_le_bytes());
        wav.extend_from_slice(&[0u8; 8]);
        std::fs::write(path, &wav).expect("write silent wav");
    }

    fn run_selection(app: &mut App, paths: Vec<PathBuf>, enqueue: bool) {
        let (wake, events) = std::sync::mpsc::sync_channel(1);
        app.scanner.set_wakeup_callback(move || {
            let _ = wake.try_send(());
        });
        app.open_selection(paths, enqueue);
        let mut batch = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            while let Ok(event) = app.scanner.try_recv() {
                let finished = matches!(event, LibraryEvent::SelectionFinished { .. });
                batch.push(event);
                if finished {
                    app.apply_library_events(batch);
                    return;
                }
            }
        }
    }

    #[test]
    fn selection_imports_in_order_without_watching_or_interrupting_playback() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let folder = dir.path().join("音乐 & files");
        std::fs::create_dir(&folder).unwrap();
        let a = folder.join("a.wav");
        let b = folder.join("b.wav");
        write_silent_wav(&a, 8);
        write_silent_wav(&b, 16);
        std::fs::write(folder.join("broken.wav"), b"broken").unwrap();
        run_selection(&mut app, vec![b.clone(), folder], false);
        assert_eq!(app.library_roots(), &[] as &[PathBuf]);
        let queue = |app: &App| {
            app.playback_queue
                .entries()
                .iter()
                .map(|id| app.tracks[app.track_index[id]].uri.clone())
                .collect::<Vec<_>>()
        };
        let first = path_to_file_uri(&b.canonicalize().unwrap());
        let second = path_to_file_uri(&a.canonicalize().unwrap());
        assert_eq!(queue(&app), [first.clone(), second.clone()]);
        assert_eq!(app.current_track().unwrap().uri, first);
        let epoch = app.load_epoch;
        run_selection(&mut app, vec![a], true);
        app.reload_library();
        assert_eq!(queue(&app), [first, second.clone(), second]);
        assert_eq!(app.load_epoch, epoch);
        assert_eq!(app.playback_queue.current_position(), Some(0));
    }

    #[test]
    fn selection_enqueue_when_idle_is_silent_and_empty_requests_preserve_queue() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        run_selection(&mut app, vec![dir.path().join("missing.wav")], true);
        assert_eq!(app.queue_source, QueueSource::Library);
        let a = dir.path().join("a.wav");
        write_silent_wav(&a, 8);
        let epoch = app.load_epoch;
        run_selection(&mut app, vec![a], true);
        assert_eq!(app.load_epoch, epoch);
        assert_eq!(
            app.playback_queue.entries(),
            &[app.current_track().unwrap().id]
        );
        let id = app.playback_queue.current();
        run_selection(&mut app, vec![dir.path().join("missing.wav")], false);
        assert_eq!(app.playback_queue.current(), id);
    }

    #[test]
    fn shuffle_eos_loads_the_next_visible_queue_entry_across_cycles() {
        check_shuffle_transitions(false);
    }

    #[test]
    fn shuffle_continuation_commits_the_visible_queue_entry() {
        check_shuffle_transitions(true);
    }

    fn check_shuffle_transitions(continuous: bool) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        for i in 1..=3 {
            let title = format!("Track {i}");
            let path = dir.path().join(format!("{i}.wav"));
            if continuous {
                // Give the loader enough runway for a real preroll.
                write_silent_wav(&path, 70_560);
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(44 + 70_560)
                    .unwrap();
            } else {
                // The header advertises three seconds but the file ends after
                // four samples. A duration-based watchdog cannot advance this.
                write_silent_wav(&path, 3 * 88_200);
            }
            let scanned = scanned_track(&path, &title, i);
            app.apply_library_events([
                LibraryEvent::Track(Box::new(scanned)),
                LibraryEvent::WatchBatchFinished { updated: 1 },
            ]);
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        app.audio.set_wakeup_callback(move || {
            let _ = tx.try_send(());
        });
        app.play_random();
        for _ in 0..if continuous { 2 } else { 5 } {
            let reservation = app.continuation;
            let (position, index) = app.queue_items()[1];
            let expected = app.tracks()[index].id;
            let epoch = app.position_epoch;
            let deadline = Instant::now() + Duration::from_secs(2);
            while app.position_epoch == epoch && Instant::now() < deadline {
                if let Ok(event) = app.audio.try_recv() {
                    app.handle_audio_event(event);
                } else {
                    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .expect("audio worker did not wake the app");
                }
            }
            if continuous {
                assert_eq!(reservation, Some((app.position_epoch, expected)));
                assert_eq!(app.playback_state, PlaybackState::Playing);
            }
            assert_eq!(app.playback_queue_position(), Some(position));
            assert_eq!(app.current_track().unwrap().id, expected);
            assert_eq!(
                app.loaded_uri.as_deref(),
                Some(app.tracks()[index].uri.as_str())
            );
        }
    }

    #[test]
    fn rescan_library_reconciles_loose_tracks_even_without_roots() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        let kept_path = dir.path().join("keep #100% 音乐.wav");
        write_silent_wav(&kept_path, 8);
        let gone_path = dir.path().join("gone.flac");

        let gone = scanned_track(&gone_path, "Gone", 1);
        let kept = scanned_track(&kept_path, "Keep", 2);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(gone)),
            LibraryEvent::Track(Box::new(kept)),
            LibraryEvent::WatchBatchFinished { updated: 2 },
        ]);
        assert_eq!(app.library_roots(), &[] as &[PathBuf]);

        let (wake, events) = std::sync::mpsc::sync_channel(1);
        app.scanner.set_wakeup_callback(move || {
            let _ = wake.try_send(());
        });
        app.rescan_library();
        assert!(app.scanning);
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.scanning {
            events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("loose track reconciliation timed out");
            app.drain_library_events();
        }
        assert_eq!(app.tracks().len(), 1);
        assert_eq!(app.tracks()[0].uri, path_to_file_uri(&kept_path));
    }

    #[test]
    fn track_unchanged_outside_scan_restores_unavailable_track() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());

        let t1 = scanned_track("/music/restored.flac", "Restored", 9);
        let uri = t1.track.uri.clone();
        app.apply_library_events([
            LibraryEvent::Track(Box::new(t1)),
            LibraryEvent::WatchBatchFinished { updated: 1 },
        ]);
        assert_eq!(app.tracks().len(), 1);

        app.apply_library_events([LibraryEvent::TrackRemoved { uri: uri.clone() }]);
        assert_eq!(app.tracks(), []);

        app.apply_library_events([LibraryEvent::TrackUnchanged { uri }]);
        assert_eq!(app.tracks().len(), 1);
        assert_eq!(app.tracks()[0].title, "Restored");
    }

    fn minimal_ttml(line: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:timeBase="media" xml:lang="en">
  <body><div><p begin="00:00:01.000" end="00:00:03.000">{line}</p></div></body>
</tt>"#
        )
    }

    #[test]
    fn closed_lyrics_sheet_suppresses_late_missing_hint() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let path = dir.path().join("song.flac");
        app.insert_track(scanned_track(&path, "Song", 1).track);
        app.current_index = Some(0);
        let (tx, rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = tx.send(());
        });
        app.open_lyrics_sheet();
        app.close_lyrics_sheet();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert!(app.toast.is_none());

        app.open_lyrics_sheet();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert_eq!(
            app.toast.as_ref().unwrap().0,
            text(app.language, Key::LyricsMissing)
        );
    }

    #[test]
    fn playback_start_preserves_pending_missing_lyrics_hint() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let path = dir.path().join("song.flac");
        app.apply_library_events([
            LibraryEvent::Track(Box::new(scanned_track(&path, "Song", 1))),
            LibraryEvent::WatchBatchFinished { updated: 1 },
        ]);
        app.current_index = Some(0);
        let (tx, rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = tx.send(());
        });
        app.open_lyrics_sheet();
        app.request_playback_io(true);
        // The first lookup may have completed or been superseded.
        for _ in 0..3 {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
            app.poll_playback_io();
            if !app.recent.is_empty() {
                break;
            }
        }
        assert_eq!(app.recent.len(), 1);
        assert_eq!(
            app.toast.as_ref().unwrap().0,
            text(app.language, Key::LyricsMissing)
        );
    }

    #[test]
    fn embedded_lyrics_load_through_playback_worker_without_sidecar_or_history() {
        let sandbox = tempfile::tempdir().unwrap();
        let path = sandbox.path().join("song.flac");
        let bytes = include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac");
        std::fs::write(&path, bytes).unwrap();
        let mut app = test_app(sandbox.path());
        app.insert_track(scanned_track(&path, "Song", 1).track);
        app.current_index = Some(0);
        let (tx, rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = tx.send(());
        });
        app.open_lyrics_sheet();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert!(
            matches!(app.lyrics_origin(), Some(wavora_media::LyricsOrigin::Embedded { audio, .. }) if audio == &path)
        );
        assert_eq!(app.lyrics_format(), Some(wavora_media::LyricsFormat::Lrc));
        assert_eq!(app.lyrics_timing(), Some(wavora_domain::LyricsTiming::Line));
        assert!(app.has_lyrics());
        assert!(app.lyrics_path().is_none());
        assert_eq!(app.active_lyric_cues_at(10), [0]);
        assert_eq!(app.lyrics_text().unwrap().lines().next(), Some("海风"));
        assert_eq!(app.recent.len(), 0);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn opening_lyrics_distinguishes_missing_invalid_and_new_sidecars() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let path = dir.path().join("song.flac");
        app.insert_track(scanned_track(&path, "Song", 1).track);
        app.current_index = Some(0);
        let (tx, rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = tx.send(());
        });
        let open = |app: &mut App| {
            app.close_lyrics_sheet();
            app.toast = None;
            app.open_lyrics_sheet();
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
            app.poll_playback_io();
        };
        open(&mut app);
        assert!(app.toast.as_ref().unwrap().0.contains(".ttml"));
        assert!(!app.toast_is_error);
        let sidecar = path.with_extension("ttml");
        std::fs::write(&sidecar, [0xff]).unwrap();
        open(&mut app);
        assert!(app.toast_is_error);
        std::fs::write(&sidecar, minimal_ttml("Found")).unwrap();
        open(&mut app);
        assert!(app.toast.is_none());
        assert_eq!(app.lyrics_path(), Some(sidecar.as_path()));
        assert_eq!(app.lyrics_format(), Some(wavora_media::LyricsFormat::Ttml));
        assert_eq!(app.lyrics_timing(), Some(wavora_domain::LyricsTiming::Line));
        assert!(app.has_lyrics());
        assert_eq!(app.lyrics().unwrap().cues[0].texts[0].text, "Found");
        assert_eq!(app.lyrics_text().as_deref(), Some("Found"));
        std::fs::write(&sidecar, minimal_ttml("Updated")).unwrap();
        app.refresh_current_lyrics();
        assert_eq!(app.lyrics_text().as_deref(), Some("Found"));
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert_eq!(app.lyrics_text().as_deref(), Some("Updated"));
        std::fs::remove_file(&sidecar).unwrap();
        app.refresh_current_lyrics();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert!(app.lyrics_text().is_none());
        assert_eq!(app.recent.len(), 0, "lyrics refresh must not record a play");
    }

    #[test]
    fn playback_history_and_sidecar_lyrics_succeed_during_active_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        let (wake_tx, wake_rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = wake_tx.send(());
        });

        let track_path = dir.path().join("during-scan.flac");
        std::fs::write(&track_path, b"placeholder").expect("write audio placeholder");
        let ttml_path = dir.path().join("during-scan.flac.ttml");
        std::fs::write(&ttml_path, minimal_ttml("Playing during scan"))
            .expect("write sidecar ttml");

        let scope = ScanScope::single(dir.path().to_path_buf());
        let item = scanned_track(&track_path, "During Scan", 42);
        let expected_id = item.track.id;

        // Open a scan session and deliver a track batch, deliberately keeping
        // the scan active (no `ScanFinished` yet).
        app.apply_library_events([
            LibraryEvent::ScanStarted(scope.clone()),
            LibraryEvent::Track(Box::new(item)),
        ]);
        assert!(app.scanning);
        assert_eq!(app.tracks().len(), 1);

        // Trigger background playback history + sidecar lyric I/O while the
        // scan session is still active.
        app.current_index = Some(0);
        app.request_playback_io(true);

        let deadline = Instant::now() + Duration::from_secs(2);
        while (app.recent.is_empty() || app.lyrics().is_none()) && Instant::now() < deadline {
            app.poll_playback_io();
            if !app.recent.is_empty() && app.lyrics().is_some() {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = wake_rx.recv_timeout(remaining.min(Duration::from_millis(50)));
        }
        app.poll_playback_io();

        assert!(
            app.toast.is_none(),
            "active scan must not trigger playback history lock errors: {:?}",
            app.toast
        );
        assert!(app.scanning, "scan should still be active");
        assert_eq!(app.recent.len(), 1);
        assert_eq!(app.recent[0].id, expected_id);
        let loaded = app.lyrics().expect("sidecar lyrics should load");
        assert_eq!(loaded.cues[0].texts[0].text, "Playing during scan");

        app.apply_library_events([LibraryEvent::ScanFinished {
            scope,
            discovered: 1,
            rejected: 0,
        }]);
        assert!(!app.scanning);
        assert_eq!(app.tracks().len(), 1);
        assert_eq!(app.recent.len(), 1);
    }

    #[test]
    fn rapid_playback_requests_record_every_play_and_apply_latest_lyrics() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = test_app(dir.path());
        let (wake_tx, wake_rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = wake_tx.send(());
        });

        let first_path = dir.path().join("first.flac");
        let second_path = dir.path().join("second.flac");
        std::fs::write(&first_path, b"placeholder").expect("write first");
        std::fs::write(&second_path, b"placeholder").expect("write second");
        std::fs::write(
            dir.path().join("first.flac.ttml"),
            minimal_ttml("First lyrics"),
        )
        .expect("write first ttml");
        std::fs::write(
            dir.path().join("second.flac.ttml"),
            minimal_ttml("Second lyrics"),
        )
        .expect("write second ttml");

        let first = scanned_track(&first_path, "Alpha", 1);
        let second = scanned_track(&second_path, "Beta", 2);
        app.apply_library_events([
            LibraryEvent::Track(Box::new(first)),
            LibraryEvent::Track(Box::new(second)),
            LibraryEvent::WatchBatchFinished { updated: 2 },
        ]);
        assert_eq!(app.tracks().len(), 2);

        // Queue two accepted plays back-to-back: both must be persisted in
        // playback history, while only the second track's lyrics must land.
        app.current_index = Some(0);
        app.request_playback_io(true);
        app.current_index = Some(1);
        app.request_playback_io(true);

        let deadline = Instant::now() + Duration::from_secs(2);
        while (app.recent.len() < 2 || app.lyrics().is_none()) && Instant::now() < deadline {
            app.poll_playback_io();
            if app.recent.len() >= 2 && app.lyrics().is_some() {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = wake_rx.recv_timeout(remaining.min(Duration::from_millis(50)));
        }
        app.poll_playback_io();

        assert!(app.toast.is_none(), "unexpected toast: {:?}", app.toast);
        assert_eq!(app.recent.len(), 2);
        assert_eq!(app.recent[0].title, "Beta");
        assert_eq!(app.recent[1].title, "Alpha");
        let loaded = app.lyrics().expect("latest lyrics loaded");
        assert_eq!(loaded.cues.len(), 1);
        assert_eq!(loaded.cues[0].texts[0].text, "Second lyrics");
        assert_eq!(app.lyrics_text().as_deref(), Some("Second lyrics"));
    }

    #[test]
    fn lyrics_errors_use_friendly_localized_messages_and_gate_background_toasts() {
        use crate::app::playback_io::format_lyrics_load_error;
        use wavora_media::{
            LyricsCandidateError, LyricsFailureKind, LyricsLoadError, LyricsOrigin,
        };

        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        let path = dir.path().join("song.flac");
        std::fs::write(&path, b"not a valid audio container").unwrap();
        let sidecar = path.with_extension("lrc");
        std::fs::write(&sidecar, [0xff, 0xfe]).unwrap();
        app.apply_library_events([
            LibraryEvent::Track(Box::new(scanned_track(&path, "Song", 1))),
            LibraryEvent::WatchBatchFinished { updated: 1 },
        ]);
        app.current_index = Some(0);
        let (tx, rx) = std::sync::mpsc::channel();
        app.playback_io.wake_with(move || {
            let _ = tx.send(());
        });

        // 1. Background playback load with lyrics closed must NOT pop up a toast,
        // while still recording the structured error for Track Info -> Lyrics.
        app.request_playback_io(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while app.recent.is_empty() && Instant::now() < deadline {
            app.poll_playback_io();
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = rx.recv_timeout(remaining.min(Duration::from_millis(50)));
        }
        app.poll_playback_io();
        assert_eq!(app.recent.len(), 1);
        assert!(
            app.toast.is_none(),
            "unexpected background toast: {:?}",
            app.toast
        );
        assert_eq!(
            app.lyrics_error()
                .and_then(|err| err.primary())
                .map(|f| f.kind),
            Some(LyricsFailureKind::InvalidEncoding)
        );

        // 2. Explicit refresh (e.g. Track Info -> Lyrics / Reload) surfaces a
        // friendly localized error toast naming only the file basename.
        app.refresh_current_lyrics();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        let (message, _) = app.toast.as_ref().expect("explicit refresh error toast");
        assert!(app.toast_is_error);
        assert!(message.contains("song.lrc"), "message was: {message}");
        assert!(
            message.contains(text(Language::English, Key::LyricsErrorInvalidEncoding)),
            "message was: {message}"
        );
        assert!(
            !message.contains("Sidecar("),
            "message leaked Debug: {message}"
        );
        assert!(
            !message.contains(&dir.path().display().to_string()),
            "message leaked full directory path: {message}"
        );

        // 3. Closing the lyrics sheet before a late error arrives suppresses the toast.
        app.toast = None;
        app.open_lyrics_sheet();
        app.close_lyrics_sheet();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert!(
            app.toast.is_none(),
            "late closed-sheet error should stay silent"
        );

        // 4. Opening the lyrics sheet in Chinese on a corrupt embedded container
        // shows a localized Chinese message without raw Rust Debug or lofty text.
        std::fs::remove_file(&sidecar).unwrap();
        app.language = Language::SimplifiedChinese;
        app.open_lyrics_sheet();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        let (message, _) = app.toast.as_ref().expect("chinese embedded error toast");
        assert!(app.toast_is_error);
        assert!(message.contains("歌词载入失败"), "message was: {message}");
        assert!(message.contains("内嵌标签"), "message was: {message}");
        assert!(
            message.contains(text(
                Language::SimplifiedChinese,
                Key::LyricsErrorInvalidAudioMetadata
            )),
            "message was: {message}"
        );
        assert!(
            !message.contains("Embedded {"),
            "message leaked Debug: {message}"
        );

        // 5. Every failure kind formats cleanly in both languages.
        for kind in [
            LyricsFailureKind::UnsupportedUri,
            LyricsFailureKind::Io,
            LyricsFailureKind::InvalidEncoding,
            LyricsFailureKind::TooLarge,
            LyricsFailureKind::InvalidAudioMetadata,
            LyricsFailureKind::InvalidTtml,
            LyricsFailureKind::InvalidLrc,
            LyricsFailureKind::InvalidSylt,
            LyricsFailureKind::EmptyOrInvalidText,
            LyricsFailureKind::MediaBindingMismatch,
        ] {
            let err = LyricsLoadError {
                failures: vec![LyricsCandidateError {
                    origin: Some(LyricsOrigin::Embedded {
                        audio: path.clone(),
                        field: "ID3".into(),
                    }),
                    kind,
                    detail: "internal parser detail".into(),
                }],
            };
            let en = format_lyrics_load_error(Language::English, &err);
            let zh = format_lyrics_load_error(Language::SimplifiedChinese, &err);
            assert!(!en.contains("internal parser detail"));
            assert!(!zh.contains("internal parser detail"));
            assert!(!en.contains("Embedded {"));
            assert!(!zh.contains("Embedded {"));
            assert_ne!(en, zh);
            let en_detail = App::format_lyrics_error_detail(Language::English, &err);
            let zh_detail = App::format_lyrics_error_detail(Language::SimplifiedChinese, &err);
            assert!(!en_detail.contains("internal parser detail"));
            assert!(!zh_detail.contains("internal parser detail"));
            assert_ne!(en_detail, zh_detail);
        }

        // 6. Fixing or removing the broken source clears `lyrics_error`, and
        // switching tracks never exposes the previous track's error.
        let other = dir.path().join("other.flac");
        app.insert_track(scanned_track(&other, "Other", 2).track);
        app.current_index = Some(1);
        assert!(app.lyrics_error().is_none());
        app.current_index = Some(0);
        assert!(app.lyrics_error().is_some());
        std::fs::write(&sidecar, "[00:00.01]Recovered").unwrap();
        app.refresh_current_lyrics();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.poll_playback_io();
        assert!(app.lyrics_error().is_none());
        assert!(app.has_lyrics());
    }
}
