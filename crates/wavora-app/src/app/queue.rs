//! The playback queue: item list, hover cards, and panel state.

use super::helpers::*;
use super::*;

impl App {
    #[must_use]
    pub fn queue_panel_progress(&self) -> f32 {
        smoothstep(self.queue_panel_progress)
    }

    pub fn toggle_queue_panel(&mut self) {
        self.set_queue_panel_open(!self.queue_panel_open);
    }

    pub fn set_queue_panel_open(&mut self, open: bool) {
        if self.queue_panel_open != open {
            self.queue_panel_open = open;
            self.request_animation_frame();
        }
    }

    #[must_use]
    pub const fn queue_tab(&self) -> usize {
        self.queue_tab
    }

    pub fn set_queue_tab(&mut self, tab: usize) {
        self.queue_tab = tab.min(1);
    }

    fn ensure_queue_derived(&mut self) {
        if self.derived.queue_dirty {
            // TrackId lookups go through the maintained index: the queue
            // holds at most 20 entries, but the old linear `position` scan
            // over the whole library made each rebuild O(20·N) — and during
            // a scan every frame invalidated the queue.
            self.derived.queue = self
                .playback_queue
                .upcoming(self.playback_mode, 20)
                .into_iter()
                .filter_map(|(queue_position, track_id)| {
                    self.track_index
                        .get(&track_id)
                        .map(|track_index| (queue_position, *track_index))
                })
                .collect();
            self.derived.queue_history = self
                .playback_queue
                .history(50)
                .into_iter()
                .filter_map(|(queue_position, track_id)| {
                    self.track_index
                        .get(&track_id)
                        .map(|track_index| (queue_position, *track_index))
                })
                .collect();
            self.derived.queue_dirty = false;
        }
    }

    pub fn queue_items(&mut self) -> &[(usize, usize)] {
        self.ensure_queue_derived();
        &self.derived.queue
    }

    pub fn queue_history_items(&mut self) -> &[(usize, usize)] {
        self.ensure_queue_derived();
        &self.derived.queue_history
    }

    /// Reads the cached queue slice populated by [`App::queue_items`] by shared
    /// reference, allowing callers to borrow [`App::tracks`] simultaneously
    /// without cloning the queue vector every frame.
    #[must_use]
    pub fn derived_queue(&self) -> &[(usize, usize)] {
        &self.derived.queue
    }

    /// Reads the cached queue history slice populated by [`App::queue_history_items`].
    #[must_use]
    pub fn derived_queue_history(&self) -> &[(usize, usize)] {
        &self.derived.queue_history
    }

    #[must_use]
    pub fn queue_source(&self) -> &QueueSource {
        &self.queue_source
    }

    /// Human-readable label for the active playback playlist source.
    #[must_use]
    pub fn queue_source_label(&self) -> String {
        match &self.queue_source {
            QueueSource::Selection => text(self.language, Key::Queue).to_owned(),
            QueueSource::Library => text(self.language, Key::Songs).to_owned(),
            QueueSource::Favorites => text(self.language, Key::Favorites).to_owned(),
            QueueSource::Recent => text(self.language, Key::RecentlyPlayed).to_owned(),
            QueueSource::DailyMix => text(self.language, Key::DailyMix).to_owned(),
            QueueSource::MostPlayed => text(self.language, Key::MostPlayed).to_owned(),
            QueueSource::Album { title, .. } => title.clone(),
            QueueSource::Playlist(id) => self
                .playlists
                .iter()
                .find(|playlist| playlist.id == *id)
                .map_or_else(
                    || text(self.language, Key::Playlists).to_owned(),
                    |playlist| playlist.name.clone(),
                ),
        }
    }

    #[must_use]
    pub fn playback_queue_position(&self) -> Option<usize> {
        self.playback_queue.current_position()
    }
}
