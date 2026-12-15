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

    pub fn queue_items(&mut self) -> &[(usize, usize)] {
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
            self.derived.queue_dirty = false;
        }
        &self.derived.queue
    }

    /// Reads the cached queue slice populated by [`App::queue_items`] by shared
    /// reference, allowing callers to borrow [`App::tracks`] simultaneously
    /// without cloning the queue vector every frame.
    #[must_use]
    pub fn derived_queue(&self) -> &[(usize, usize)] {
        &self.derived.queue
    }

    #[must_use]
    pub fn playback_queue_position(&self) -> Option<usize> {
        self.playback_queue.current_position()
    }

    #[must_use]
    pub fn queue_hover_details_visible(&self, position: usize) -> bool {
        self.queue_hover.details_visible(position, Instant::now())
    }

    pub fn update_queue_hover(&mut self, hovered: Option<usize>) {
        if self.queue_hover.update(hovered, Instant::now()) {
            self.request_animation_frame();
        }
    }
}
