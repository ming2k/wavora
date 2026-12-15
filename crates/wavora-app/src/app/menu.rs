use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMenuAction {
    Play,
    ToggleFavorite,
    AddToSelectedPlaylist,
    CopyPath,
}

impl App {
    pub fn open_track_menu(&mut self, track_id: TrackId, anchor: (f32, f32, f32, f32)) -> bool {
        if !self.track_index.contains_key(&track_id) {
            return false;
        }
        self.track_menu = Some(TrackMenuTarget { track_id, anchor });
        true
    }

    pub fn close_track_menu(&mut self) {
        self.track_menu = None;
    }

    #[must_use]
    pub fn track_menu(&self) -> Option<TrackMenuTarget> {
        self.track_menu
    }

    #[must_use]
    pub fn track_menu_favorite(&self) -> Option<bool> {
        let target = self.track_menu?;
        let index = *self.track_index.get(&target.track_id)?;
        Some(self.tracks[index].favorite)
    }

    #[must_use]
    pub fn track_menu_can_add_to_playlist(&self) -> bool {
        self.track_menu.is_some() && self.selected_playlist_id.is_some()
    }

    pub fn take_path_clipboard_request(&mut self) -> Option<String> {
        self.path_clipboard_request.take()
    }

    pub fn apply_track_menu_action(&mut self, action: TrackMenuAction) {
        let Some(target) = self.track_menu.take() else {
            return;
        };
        let Some(&index) = self.track_index.get(&target.track_id) else {
            return;
        };
        match action {
            TrackMenuAction::Play => {
                self.play_index(index);
            }
            TrackMenuAction::ToggleFavorite => {
                self.toggle_favorite(target.track_id);
            }
            TrackMenuAction::AddToSelectedPlaylist => {
                self.add_track_to_selected_playlist(target.track_id);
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
}
