//! Playlist collection state: selection, edits, previews, and row
use super::helpers::*;
/// actions.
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
        match self.catalog.create_playlist(&name) {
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
            Err(error) => self.set_toast(format!("Could not create playlist: {error}"), true),
        }
    }

    pub fn create_playlist_quick(&mut self) {
        let count = self.playlists.len() + 1;
        let default_name = match self.language {
            Language::SimplifiedChinese => format!("新建歌单 {count}"),
            Language::English => format!("New Playlist {count}"),
        };
        match self.catalog.create_playlist(&default_name) {
            Ok(playlist) => {
                let id = playlist.id;
                self.selected_playlist_id = Some(id);
                self.playlist_level = PlaylistLevel::Detail;
                self.playlist_previews.push(PlaylistPreview {
                    playlist_id: id,
                    cover_candidates: Vec::new(),
                });
                self.playlists.push(playlist);
                self.playlists
                    .sort_by_key(|playlist| playlist.name.to_lowercase());
                self.playlist_name.clear();
                self.selected_playlist_row = None;
                self.refresh_selected_playlist();
            }
            Err(error) => self.set_toast(format!("Could not create playlist: {error}"), true),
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
                self.playlists.retain(|playlist| playlist.id != playlist_id);
                self.playlist_previews
                    .retain(|preview| preview.playlist_id != playlist_id);
                self.selected_playlist_id = self.playlists.first().map(|playlist| playlist.id);
                self.playlist_level = PlaylistLevel::Collection;
                self.selected_playlist_row = None;
                self.refresh_selected_playlist();
            }
            Err(error) => self.set_toast(format!("Could not delete playlist: {error}"), true),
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
                self.refresh_selected_playlist();
                self.selected_playlist_row = row
                    .checked_sub(1)
                    .or_else(|| (!self.playlist_entries.is_empty()).then_some(0));
            }
            Err(error) => self.set_toast(format!("Could not update playlist: {error}"), true),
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
                self.selected_playlist_row = Some(target);
            }
            Err(error) => self.set_toast(format!("Could not reorder playlist: {error}"), true),
        }
    }

    pub fn play_selected_playlist_row(&mut self, row: usize) {
        let Some(track) = self.playlist_tracks.get(row) else {
            return;
        };
        self.selected_playlist_row = Some(row);
        if !track.available {
            self.set_toast(
                "This playlist item is missing from the library".to_owned(),
                true,
            );
            return;
        }
        let track_id = track.id;
        let Some(playlist_id) = self.selected_playlist_id else {
            return;
        };
        let mut queue = Vec::new();
        let mut queue_position = None;
        for (playlist_row, candidate) in self.playlist_tracks.iter().enumerate() {
            if candidate.available && self.track_index.contains_key(&candidate.id) {
                if playlist_row == row {
                    queue_position = Some(queue.len());
                }
                queue.push(candidate.id);
            }
        }
        let Some(queue_position) = queue_position else {
            return;
        };
        self.queue_source = QueueSource::Playlist(playlist_id);
        self.playback_queue = PlaybackQueue::new(queue, Some(queue_position));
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
                |playlist_id| {
                    Ok((
                        self.catalog.playlist_entries(playlist_id)?,
                        self.catalog.playlist_tracks(playlist_id)?,
                    ))
                },
            );
        match result {
            Ok((entries, tracks)) => {
                if let Some(playlist_id) = self.selected_playlist_id {
                    let preview = playlist_preview(playlist_id, &tracks);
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
            Err(error) => self.set_toast(format!("Could not read playlist: {error}"), true),
        }
    }

    pub(crate) fn refresh_playlist_previews(&mut self) {
        match load_playlist_previews(&self.catalog, &self.playlists) {
            Ok(previews) => self.playlist_previews = previews,
            Err(error) => {
                self.set_toast(format!("Could not read playlist covers: {error}"), true);
            }
        }
    }
}
