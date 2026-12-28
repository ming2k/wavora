//! Playlist collection state: selection, edits, previews, and row
//! actions.

use super::helpers::*;
use super::*;

/// Loaded only while a playlist is open. Publish the ID and its rows together
/// so a failed catalog read cannot attach old rows to a new playlist.
pub(super) struct PlaylistDetail {
    id: PlaylistId,
    description: String,
    entries: Vec<PlaylistEntry>,
    tracks: Vec<Track>,
    duration_ms: u64,
    selected_row: Option<usize>,
}

impl PlaylistDetail {
    fn load(
        catalog: &mut Catalog,
        id: PlaylistId,
        selection: Option<i64>,
    ) -> Result<Self, CatalogError> {
        let wavora_library::PlaylistSnapshot {
            description,
            entries,
            tracks,
        } = catalog.playlist_snapshot(id)?;
        let selected_row =
            selection.and_then(|key| entries.iter().position(|entry| entry.id == key));
        Ok(Self {
            id,
            description,
            entries,
            duration_ms: tracks
                .iter()
                .fold(0_u64, |sum, track| sum.saturating_add(track.duration_ms)),
            tracks,
            selected_row,
        })
    }

    fn selected_entry(&self) -> Option<&PlaylistEntry> {
        self.entries.get(self.selected_row?)
    }
}

impl App {
    #[must_use]
    pub fn playlists(&self) -> &[Playlist] {
        &self.playlists
    }

    #[must_use]
    pub fn playlist_cover_candidates(&self, id: PlaylistId) -> &[String] {
        self.playlist_previews
            .get(&id)
            .map_or(&[], |preview| preview.covers.as_slice())
    }

    #[must_use]
    pub fn playlist_has_available_tracks(&self, id: PlaylistId) -> bool {
        self.playlist_previews
            .get(&id)
            .is_some_and(|preview| preview.has_available_tracks)
    }

    // Sample the version before reading so a concurrent commit is retried
    // on the next tick. Publish the rebuilt state only after all reads succeed.
    pub(crate) fn reload_external_playlists(&mut self) -> Result<bool, CatalogError> {
        let version = self.catalog.data_version()?;
        if version == self.catalog_version {
            return Ok(false);
        }
        let playlists = self.catalog.playlists()?;
        let previews = load_playlist_previews(&self.catalog, &playlists)?;
        let selection = self.selected_entry_id();
        let detail = self
            .selected_playlist_id()
            .filter(|id| playlists.iter().any(|p| p.id == *id))
            .map(|id| PlaylistDetail::load(&mut self.catalog, id, selection))
            .transpose()?;
        self.playlist_detail = detail;
        self.playlists = playlists;
        self.playlist_previews = previews;
        self.playlist_memberships = None;
        self.catalog_version = version;
        self.refresh_playlist_queue_source();
        Ok(true)
    }

    fn refresh_playlist_queue_source(&mut self) {
        if let QueueSource::Playlist(id) = self.queue_source {
            if self.playlists.iter().any(|p| p.id == id) {
                self.sync_active_playlist_queue(id);
            } else {
                self.queue_source = QueueSource::Library;
                self.sync_library_queue();
            }
        }
    }

    #[must_use]
    pub fn selected_playlist_id(&self) -> Option<PlaylistId> {
        self.playlist_detail.as_ref().map(|detail| detail.id)
    }

    #[must_use]
    pub const fn playlist_detail_open(&self) -> bool {
        self.playlist_detail.is_some()
    }

    #[must_use]
    pub fn selected_playlist(&self) -> Option<&Playlist> {
        let id = self.selected_playlist_id()?;
        self.playlists.iter().find(|playlist| playlist.id == id)
    }

    #[must_use]
    pub fn selected_playlist_duration_ms(&self) -> u64 {
        self.playlist_detail
            .as_ref()
            .map_or(0, |detail| detail.duration_ms)
    }

    #[must_use]
    pub fn selected_playlist_tracks(&self) -> &[Track] {
        self.playlist_detail
            .as_ref()
            .map_or(&[], |detail| &detail.tracks)
    }

    #[must_use]
    pub fn selected_playlist_row(&self) -> Option<usize> {
        self.playlist_detail.as_ref()?.selected_row
    }

    pub fn open_playlist(&mut self, id: PlaylistId) {
        if self.playlists.iter().any(|playlist| playlist.id == id) {
            self.load_playlist(id, None);
        }
    }

    pub fn close_playlist_detail(&mut self) {
        self.playlist_detail = None;
    }

    pub fn create_playlist(&mut self, name: &str) -> bool {
        self.create_described_playlist(name, "")
    }

    pub fn create_described_playlist(&mut self, name: &str, description: &str) -> bool {
        self.create_manual_playlist(name, description, None)
    }

    /// Seed a new playlist without navigating away from the source row.
    pub fn create_playlist_for_track(
        &mut self,
        name: &str,
        description: &str,
        track: TrackId,
    ) -> bool {
        self.create_manual_playlist(name, description, Some(track))
    }

    fn create_manual_playlist(
        &mut self,
        name: &str,
        description: &str,
        track: Option<TrackId>,
    ) -> bool {
        match self.catalog.create_described_playlist_with_tracks(
            name,
            description,
            track.as_slice(),
        ) {
            Ok(playlist) => {
                let id = playlist.id;
                if track.is_none() {
                    self.playlist_detail = Some(PlaylistDetail {
                        id: playlist.id,
                        description: description.trim().to_owned(),
                        entries: Vec::new(),
                        tracks: Vec::new(),
                        duration_ms: 0,
                        selected_row: None,
                    });
                } else {
                    self.playlist_memberships = None;
                    self.set_toast(
                        format!(
                            "{} · {}",
                            text(self.language, Key::AddedToPlaylist),
                            playlist.name
                        ),
                        false,
                    );
                }
                self.playlists.push(playlist);
                if track.is_some() {
                    self.refresh_playlist_preview(id);
                }
                self.playlists
                    .sort_by_key(|playlist| playlist.name.to_lowercase());
                true
            }
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::CreatePlaylistFailed)
                    ),
                    true,
                );
                false
            }
        }
    }

    #[must_use]
    pub fn selected_playlist_description(&self) -> &str {
        self.playlist_detail
            .as_ref()
            .map_or("", |detail| detail.description.as_str())
    }

    pub fn save_playlist_description(&mut self, id: PlaylistId, description: &str) -> bool {
        let Some(detail) = self.playlist_detail.as_mut().filter(|d| d.id == id) else {
            return false;
        };
        let description = description.trim();
        if detail.description == description {
            return true;
        }
        if let Err(error) = self.catalog.set_playlist_description(id, description) {
            self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::UpdatePlaylistFailed)
                ),
                true,
            );
            return false;
        }
        description.clone_into(&mut detail.description);
        true
    }

    /// Save a normalized PNG alongside the catalog, preserving track fallbacks.
    pub fn save_playlist_cover(&mut self, id: PlaylistId, png: &[u8]) -> bool {
        if self.selected_playlist_id() != Some(id) {
            return false;
        }
        if let Err(error) = crate::config::save_bytes(&playlist_cover_path(&self.catalog, id), png)
        {
            self.set_toast(
                format!("{}: {error}", text(self.language, Key::SaveCoverFailed)),
                true,
            );
            return false;
        }
        self.update_preview(id, playlist_preview(self.selected_playlist_tracks()));
        true
    }

    /// The dialog must confirm the same playlist that is still open.
    pub fn delete_confirmed_playlist(&mut self, playlist_id: PlaylistId) {
        if self.selected_playlist_id() != Some(playlist_id) {
            return;
        }
        match self.catalog.delete_playlist(playlist_id) {
            Ok(()) => {
                self.playlist_memberships = None;
                self.playlists.retain(|playlist| playlist.id != playlist_id);
                self.refresh_playlist_queue_source();
                self.playlist_previews.remove(&playlist_id);
                self.close_playlist_detail();
            }
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::DeletePlaylistFailed)
                ),
                true,
            ),
        }
    }

    /// Appends one track to the specified playlist, skipping duplicates.
    ///
    /// Returns `true` when the track was newly added.
    pub fn add_track_to_playlist(&mut self, playlist_id: PlaylistId, track_id: TrackId) -> bool {
        let Some(playlist_name) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
        else {
            return false;
        };
        match self.catalog.add_unique(playlist_id, track_id) {
            Ok(None) => {
                self.set_toast(
                    format!(
                        "{} · {}",
                        text(self.language, Key::AlreadyInPlaylist),
                        playlist_name
                    ),
                    false,
                );
                false
            }
            Ok(Some(entry)) => {
                self.membership_changed(playlist_id, Some(entry.id));
                self.set_toast(
                    format!(
                        "{} · {}",
                        text(self.language, Key::AddedToPlaylist),
                        playlist_name
                    ),
                    false,
                );
                true
            }
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::UpdatePlaylistFailed)
                    ),
                    true,
                );
                false
            }
        }
    }

    /// Returns the cached set of user playlists that currently contain `track_id`.
    pub fn playlists_containing_track(&mut self, track_id: TrackId) -> &HashSet<PlaylistId> {
        let needs_load = self
            .playlist_memberships
            .as_ref()
            .is_none_or(|(cached_id, _)| *cached_id != track_id);
        if needs_load {
            let set = self
                .catalog
                .playlists_containing_track(track_id)
                .unwrap_or_default()
                .into_iter()
                .collect();
            return &self.playlist_memberships.insert((track_id, set)).1;
        }
        &self
            .playlist_memberships
            .get_or_insert_with(|| (track_id, HashSet::new()))
            .1
    }

    /// Borrow names and checked states together without copying the membership set.
    pub fn playlist_choices(
        &mut self,
        track: TrackId,
    ) -> impl ExactSizeIterator<Item = (&Playlist, bool)> {
        self.playlists_containing_track(track);
        let memberships = &self.playlist_memberships;
        self.playlists.iter().map(move |list| {
            (
                list,
                memberships
                    .as_ref()
                    .is_some_and(|(_, ids)| ids.contains(&list.id)),
            )
        })
    }

    /// Removes `track_id` from `playlist_id`.
    ///
    /// Returns `true` when at least one entry was removed.
    pub fn remove_track_from_playlist(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> bool {
        let Some(playlist_name) = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .map(|playlist| playlist.name.clone())
        else {
            return false;
        };
        match self
            .catalog
            .remove_track_from_playlist(playlist_id, track_id)
        {
            Ok(removed) if removed > 0 => {
                self.membership_changed(playlist_id, None);
                self.set_toast(
                    format!(
                        "{} · {}",
                        text(self.language, Key::RemovedFromPlaylist),
                        playlist_name
                    ),
                    false,
                );
                true
            }
            Ok(_) => false,
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::UpdatePlaylistFailed)
                    ),
                    true,
                );
                false
            }
        }
    }

    /// Toggles membership of `track_id` in `playlist_id`.
    ///
    /// Returns `true` if the track is in the playlist after the toggle, or `false` if removed.
    pub fn toggle_track_in_playlist(&mut self, playlist_id: PlaylistId, track_id: TrackId) -> bool {
        if self
            .playlists_containing_track(track_id)
            .contains(&playlist_id)
        {
            self.remove_track_from_playlist(playlist_id, track_id);
            false
        } else {
            self.add_track_to_playlist(playlist_id, track_id)
        }
    }

    pub fn add_current_to_selected_playlist(&mut self) {
        if let (Some(id), Some(track)) = (self.selected_playlist_id(), self.current_track()) {
            self.add_track_to_playlist(id, track.id);
        }
    }

    fn membership_changed(&mut self, id: PlaylistId, added: Option<i64>) {
        self.playlist_memberships = None;
        if self.selected_playlist_id() == Some(id) {
            self.load_playlist(id, added.or_else(|| self.selected_entry_id()));
        } else {
            self.refresh_playlist_preview(id);
        }
        self.sync_active_playlist_queue(id);
    }

    pub fn remove_selected_playlist_entry(&mut self) {
        self.edit_selected_entry(None);
    }

    pub fn move_selected_playlist_entry(&mut self, offset: isize) {
        self.edit_selected_entry(Some(offset));
    }

    fn edit_selected_entry(&mut self, offset: Option<isize>) {
        let Some(detail) = &self.playlist_detail else {
            return;
        };
        let Some(row) = detail.selected_row else {
            return;
        };
        let Some(entry) = detail.entries.get(row) else {
            return;
        };
        let id = detail.id;
        let target = offset.map(|delta| {
            row.saturating_add_signed(delta)
                .min(detail.entries.len() - 1)
        });
        if target == Some(row) {
            return;
        }
        let selection = if target.is_some() {
            Some(entry.id)
        } else {
            // Prefer the previous occurrence, or the next when deleting the first.
            detail
                .entries
                .get(if row == 0 { 1 } else { row - 1 })
                .map(|e| e.id)
        };
        match self.catalog.edit_manual_entry(id, entry.id, target) {
            Ok(()) => {
                if target.is_none() {
                    self.playlist_memberships = None;
                }
                self.load_playlist(id, selection);
                self.sync_active_playlist_queue(id);
            }
            Err(error) => {
                let key = if target.is_some() {
                    Key::ReorderPlaylistFailed
                } else {
                    Key::UpdatePlaylistFailed
                };
                self.set_toast(format!("{}: {error}", text(self.language, key)), true);
            }
        }
    }

    #[must_use]
    pub fn selected_playlist_is_current(&self) -> bool {
        self.selected_playlist_id()
            .is_some_and(|id| self.playlist_is_current(id))
    }

    #[must_use]
    pub fn playlist_is_current(&self, id: PlaylistId) -> bool {
        self.queue_source == QueueSource::Playlist(id)
            && self
                .current_track()
                .is_some_and(|track| self.playback_queue.current() == Some(track.id))
    }

    #[must_use]
    pub fn playlist_row_is_current(&self, row: usize) -> bool {
        self.selected_playlist_is_current()
            && self
                .playlist_entry_at(row)
                .is_some_and(|entry| Some(entry.id) == self.playback_queue.current_playlist_entry())
    }

    /// The gallery and detail share transport. Only select a row if the
    /// requested playlist is already open.
    pub fn toggle_playlist(&mut self, id: PlaylistId) {
        if self.playlist_is_current(id) {
            self.toggle_playback();
            return;
        }
        let queue = match self.playlist_queue_items(id) {
            Ok(queue) => queue,
            Err(error) => {
                self.set_toast(
                    format!("{}: {error}", text(self.language, Key::ReadPlaylistFailed)),
                    true,
                );
                return;
            }
        };
        let Some(&(entry, _)) = queue.first() else {
            self.set_toast(
                text(self.language, Key::PlaylistItemMissing).to_owned(),
                true,
            );
            return;
        };
        if let Some(detail) = self
            .playlist_detail
            .as_mut()
            .filter(|detail| detail.id == id)
        {
            detail.selected_row = detail.entries.iter().position(|item| item.id == entry);
        }
        self.start_playlist_queue(id, queue, 0);
    }

    pub fn shuffle_selected_playlist(&mut self) {
        let Some(detail) = &mut self.playlist_detail else {
            return;
        };
        let items = Self::playable_items(&self.track_index, &detail.entries, &detail.tracks);
        let queue = PlaybackQueue::shuffled_playlist(items);
        let Some(track) = queue.current() else {
            self.set_toast(
                text(self.language, Key::PlaylistItemMissing).to_owned(),
                true,
            );
            return;
        };
        detail.selected_row = detail
            .entries
            .iter()
            .position(|entry| Some(entry.id) == queue.current_playlist_entry());
        self.queue_source = QueueSource::Playlist(detail.id);
        self.playback_queue = queue;
        self.playback_mode = PlaybackMode::Shuffle;
        self.config.playback_mode = PlaybackMode::Shuffle;
        self.mark_persistence_dirty();
        self.derived.invalidate_queue();
        self.play_track(track);
    }

    pub fn play_selected_playlist_row(&mut self, row: usize) {
        let Some(detail) = &mut self.playlist_detail else {
            return;
        };
        let Some(track) = detail.tracks.get(row) else {
            return;
        };
        detail.selected_row = Some(row);
        if !track.available {
            self.set_toast(
                text(self.language, Key::PlaylistItemMissing).to_owned(),
                true,
            );
            return;
        }
        let playlist_id = detail.id;
        let entry_id = detail.entries[row].id;
        let queue = Self::playable_items(&self.track_index, &detail.entries, &detail.tracks);
        let Some(position) = queue.iter().position(|(id, _)| *id == entry_id) else {
            return;
        };
        self.start_playlist_queue(playlist_id, queue, position);
    }

    fn start_playlist_queue(
        &mut self,
        playlist_id: PlaylistId,
        queue: Vec<(i64, TrackId)>,
        position: usize,
    ) {
        let track_id = queue[position].1;
        self.queue_source = QueueSource::Playlist(playlist_id);
        self.playback_queue = PlaybackQueue::from_playlist(queue, position);
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    pub fn click_playlist_table_row(&mut self, row: usize) {
        let Some(detail) = &mut self.playlist_detail else {
            return;
        };
        let Some(entry) = detail.entries.get(row) else {
            return;
        };
        detail.selected_row = Some(row);
        if self.table_activation.register(
            TableActivationTarget::Playlist {
                playlist_id: detail.id,
                entry_id: entry.id,
            },
            Instant::now(),
        ) {
            self.play_selected_playlist_row(row);
        }
    }

    fn selected_entry_id(&self) -> Option<i64> {
        Some(self.playlist_detail.as_ref()?.selected_entry()?.id)
    }

    pub(crate) fn refresh_selected_playlist(&mut self) {
        if let Some(id) = self.selected_playlist_id() {
            self.load_playlist(id, self.selected_entry_id());
        }
    }

    fn load_playlist(&mut self, id: PlaylistId, selection: Option<i64>) {
        match PlaylistDetail::load(&mut self.catalog, id, selection) {
            Ok(detail) => {
                self.update_preview(id, playlist_preview(&detail.tracks));
                self.playlist_detail = Some(detail);
            }
            Err(error) => self.set_toast(
                format!("{}: {error}", text(self.language, Key::ReadPlaylistFailed)),
                true,
            ),
        }
    }

    fn update_preview(&mut self, id: PlaylistId, candidates: Vec<String>) {
        self.playlist_previews
            .insert(id, with_local_cover(&self.catalog, id, candidates));
    }

    fn refresh_playlist_preview(&mut self, playlist_id: PlaylistId) {
        match self
            .catalog
            .playlist_cover_candidates(playlist_id, COVER_CANDIDATE_LIMIT)
        {
            Ok(candidates) => self.update_preview(playlist_id, candidates),
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::ReadPlaylistCoversFailed)
                ),
                true,
            ),
        }
    }

    pub(super) fn playlist_entry_at(&self, row: usize) -> Option<PlaylistEntry> {
        self.playlist_detail.as_ref()?.entries.get(row).copied()
    }

    pub(super) fn playlist_entry_row(&self, id: i64) -> Option<usize> {
        self.playlist_detail
            .as_ref()?
            .entries
            .iter()
            .position(|entry| entry.id == id)
    }

    pub(super) fn edit_playlist_entry(&mut self, id: i64, offset: Option<isize>) {
        if let Some(row) = self.playlist_entry_row(id)
            && let Some(detail) = &mut self.playlist_detail
        {
            detail.selected_row = Some(row);
            self.edit_selected_entry(offset);
        }
    }

    fn playable_items(
        track_index: &HashMap<TrackId, usize>,
        entries: &[PlaylistEntry],
        tracks: &[Track],
    ) -> Vec<(i64, TrackId)> {
        entries
            .iter()
            .zip(tracks)
            .filter(|(_, track)| track.available && track_index.contains_key(&track.id))
            .map(|(entry, track)| (entry.id, track.id))
            .collect()
    }

    fn playlist_queue_items(
        &mut self,
        id: PlaylistId,
    ) -> Result<Vec<(i64, TrackId)>, CatalogError> {
        if let Some(detail) = self
            .playlist_detail
            .as_ref()
            .filter(|detail| detail.id == id)
        {
            return Ok(Self::playable_items(
                &self.track_index,
                &detail.entries,
                &detail.tracks,
            ));
        }
        let (entries, tracks) = self.catalog.playlist_detail(id)?;
        Ok(Self::playable_items(&self.track_index, &entries, &tracks))
    }

    pub(crate) fn sync_active_playlist_queue(&mut self, playlist_id: PlaylistId) {
        if self.queue_source != QueueSource::Playlist(playlist_id) {
            return;
        }
        let Ok(items) = self.playlist_queue_items(playlist_id) else {
            return;
        };
        if self.playback_queue.replace_playlist(items) {
            self.derived.invalidate_queue();
            self.reserve_next();
        }
    }

    pub(crate) fn refresh_playlist_previews(&mut self) {
        match load_playlist_previews(&self.catalog, &self.playlists) {
            Ok(previews) => self.playlist_previews = previews,
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::ReadPlaylistCoversFailed)
                    ),
                    true,
                );
            }
        }
    }
}
