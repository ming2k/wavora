//! Playlist collection state: selection, edits, previews, and row
//! actions.

use super::helpers::*;
use super::*;

impl App {
    #[must_use]
    pub fn playlists(&self) -> &[Playlist] {
        &self.playlists
    }

    #[must_use]
    pub fn playlist_previews(&self) -> &[PlaylistPreview] {
        &self.playlist_previews
    }

    #[must_use]
    pub const fn playlist_display(&self) -> PlaylistDisplay {
        self.config.playlist_display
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
        let selected = self
            .selected_playlist_id
            .filter(|id| playlists.iter().any(|p| p.id == *id));
        let (entries, tracks) = selected.map_or_else(
            || Ok((Vec::new(), Vec::new())),
            |id| self.catalog.playlist_detail(id),
        )?;
        let selected_entry = self
            .selected_playlist_row
            .and_then(|row| self.playlist_entries.get(row));
        self.selected_playlist_row =
            selected_entry.and_then(|entry| entries.iter().position(|e| e.id == entry.id));
        if selected.is_none() {
            self.playlist_level = PlaylistLevel::Collection;
        }
        self.selected_playlist_id = selected;
        self.playlists = playlists;
        self.playlist_previews = previews;
        self.playlist_entries = entries;
        self.playlist_tracks = tracks;
        self.playlist_memberships = None;
        self.pending_playlist_delete = None;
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

    pub fn select_playlist(&mut self, playlist_id: PlaylistId) {
        if self.selected_playlist_id == Some(playlist_id) {
            return;
        }
        self.selected_playlist_id = Some(playlist_id);
        self.selected_playlist_row = None;
        self.pending_playlist_delete = None;
        self.refresh_selected_playlist();
    }

    pub fn create_playlist(&mut self) {
        let name = self.playlist_name.trim().to_owned();
        self.create_named_playlist(&name);
    }

    pub fn create_playlist_quick(&mut self) {
        let count = self.playlists.len() + 1;
        let default_name = format!("{} {count}", text(self.language, Key::DefaultPlaylistName));
        self.create_named_playlist(&default_name);
    }

    fn create_named_playlist(&mut self, name: &str) {
        match self.catalog.create_playlist(name) {
            Ok(playlist) => {
                self.selected_playlist_id = Some(playlist.id);
                self.playlist_level = PlaylistLevel::Detail;
                self.playlist_previews.push(PlaylistPreview {
                    playlist_id: playlist.id,
                    cover_candidates: Vec::new(),
                });
                self.playlists.push(playlist);
                self.playlists
                    .sort_by_key(|playlist| playlist.name.to_lowercase());
                self.playlist_name.clear();
                self.selected_playlist_row = None;
                self.refresh_selected_playlist();
            }
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::CreatePlaylistFailed)
                ),
                true,
            ),
        }
    }

    pub fn delete_selected_playlist(&mut self) {
        let Some(playlist_id) = self.selected_playlist_id else {
            return;
        };
        let now = Instant::now();
        let confirmed = self
            .pending_playlist_delete
            .is_some_and(|(pending, requested_at)| {
                pending == playlist_id && now.duration_since(requested_at) < Duration::from_secs(4)
            });
        if !confirmed {
            self.pending_playlist_delete = Some((playlist_id, now));
            self.set_toast(
                text(self.language, Key::ConfirmDeletePlaylist).to_owned(),
                true,
            );
            return;
        }
        self.pending_playlist_delete = None;
        match self.catalog.delete_playlist(playlist_id) {
            Ok(()) => {
                self.playlist_memberships = None;
                self.playlists.retain(|playlist| playlist.id != playlist_id);
                self.refresh_playlist_queue_source();
                self.playlist_previews
                    .retain(|preview| preview.playlist_id != playlist_id);
                self.selected_playlist_id = self.playlists.first().map(|playlist| playlist.id);
                self.playlist_level = PlaylistLevel::Collection;
                self.selected_playlist_row = None;
                self.refresh_selected_playlist();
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

    pub fn add_current_to_selected_playlist(&mut self) {
        let Some(track) = self.current_track() else {
            return;
        };
        let track_id = track.id;
        self.add_track_to_selected_playlist(track_id);
    }

    pub fn remove_selected_playlist_entry(&mut self) {
        let Some(row) = self.selected_playlist_row else {
            return;
        };
        let Some(entry) = self.playlist_entries.get(row).copied() else {
            return;
        };
        match self.catalog.remove_playlist_entry(entry.id) {
            Ok(()) => {
                self.playlist_memberships = None;
                self.refresh_selected_playlist();
                if let Some(playlist_id) = self.selected_playlist_id {
                    self.sync_active_playlist_queue(playlist_id);
                }
                self.selected_playlist_row = row
                    .checked_sub(1)
                    .or_else(|| (!self.playlist_entries.is_empty()).then_some(0));
            }
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::UpdatePlaylistFailed)
                ),
                true,
            ),
        }
    }

    pub fn move_selected_playlist_entry(&mut self, offset: isize) {
        let Some(row) = self.selected_playlist_row else {
            return;
        };
        let Some(entry) = self.playlist_entries.get(row).copied() else {
            return;
        };
        let target = row
            .saturating_add_signed(offset)
            .min(self.playlist_entries.len() - 1);
        if target == row {
            return;
        }
        match self.catalog.move_playlist_entry(entry.id, target) {
            Ok(()) => {
                self.refresh_selected_playlist();
                if let Some(playlist_id) = self.selected_playlist_id {
                    self.sync_active_playlist_queue(playlist_id);
                }
                self.selected_playlist_row = Some(target);
            }
            Err(error) => self.set_toast(
                format!(
                    "{}: {error}",
                    text(self.language, Key::ReorderPlaylistFailed)
                ),
                true,
            ),
        }
    }

    pub fn play_selected_playlist_row(&mut self, row: usize) {
        let Some(track) = self.playlist_tracks.get(row) else {
            return;
        };
        self.selected_playlist_row = Some(row);
        if !track.available {
            self.set_toast(
                text(self.language, Key::PlaylistItemMissing).to_owned(),
                true,
            );
            return;
        }
        let track_id = track.id;
        let Some(playlist_id) = self.selected_playlist_id else {
            return;
        };
        let entry_id = self.playlist_entries[row].id;
        let queue = self.playable_items(&self.playlist_entries, &self.playlist_tracks);
        let Some(position) = queue.iter().position(|(id, _)| *id == entry_id) else {
            return;
        };
        self.queue_source = QueueSource::Playlist(playlist_id);
        self.playback_queue = PlaybackQueue::from_playlist(queue, position);
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    pub fn click_playlist_table_row(&mut self, row: usize) {
        let Some(track_id) = self.playlist_tracks.get(row).map(|track| track.id) else {
            return;
        };
        self.selected_playlist_row = Some(row);
        let Some(playlist_id) = self.selected_playlist_id else {
            return;
        };
        if self.table_activation.register(
            TableActivationTarget::Playlist {
                playlist_id,
                row,
                track_id,
            },
            Instant::now(),
        ) {
            self.play_selected_playlist_row(row);
        }
    }

    pub(crate) fn refresh_selected_playlist(&mut self) {
        let result: Result<(Vec<PlaylistEntry>, Vec<Track>), CatalogError> =
            self.selected_playlist_id.map_or_else(
                || Ok((Vec::new(), Vec::new())),
                |playlist_id| self.catalog.playlist_detail(playlist_id),
            );
        match result {
            Ok((entries, tracks)) => {
                if let Some(playlist_id) = self.selected_playlist_id {
                    let preview =
                        playlist_preview(playlist_id, &tracks).with_local_cover(&self.catalog);
                    if let Some(existing) = self
                        .playlist_previews
                        .iter_mut()
                        .find(|candidate| candidate.playlist_id == playlist_id)
                    {
                        *existing = preview;
                    } else {
                        self.playlist_previews.push(preview);
                    }
                }
                self.playlist_entries = entries;
                self.playlist_tracks = tracks;
            }
            Err(error) => self.set_toast(
                format!("{}: {error}", text(self.language, Key::ReadPlaylistFailed)),
                true,
            ),
        }
    }

    pub(crate) fn refresh_playlist_preview(&mut self, playlist_id: PlaylistId) {
        if let Ok(cover_candidates) = self
            .catalog
            .playlist_cover_candidates(playlist_id, COVER_CANDIDATE_LIMIT)
        {
            let preview = PlaylistPreview {
                playlist_id,
                cover_candidates,
            }
            .with_local_cover(&self.catalog);
            if let Some(existing) = self
                .playlist_previews
                .iter_mut()
                .find(|candidate| candidate.playlist_id == playlist_id)
            {
                *existing = preview;
            } else {
                self.playlist_previews.push(preview);
            }
        }
    }

    fn playable_items(&self, entries: &[PlaylistEntry], tracks: &[Track]) -> Vec<(i64, TrackId)> {
        entries
            .iter()
            .zip(tracks)
            .filter(|(_, track)| track.available && self.track_index.contains_key(&track.id))
            .map(|(entry, track)| (entry.id, track.id))
            .collect()
    }

    pub(crate) fn sync_active_playlist_queue(&mut self, playlist_id: PlaylistId) {
        if self.queue_source != QueueSource::Playlist(playlist_id) {
            return;
        }
        let items = if self.selected_playlist_id == Some(playlist_id) {
            self.playable_items(&self.playlist_entries, &self.playlist_tracks)
        } else if let Ok((entries, tracks)) = self.catalog.playlist_detail(playlist_id) {
            self.playable_items(&entries, &tracks)
        } else {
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
