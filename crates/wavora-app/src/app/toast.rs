//! Transient feedback: error/success toasts and the playback-mode
//! toast.

use super::helpers::*;
use super::*;

impl App {
    #[must_use]
    pub fn playback_mode_toast(&self) -> Option<PlaybackModeToast> {
        let (mode, started_at) = self.playback_mode_toast?;
        let (opacity, offset_y) =
            mode_toast_animation(Instant::now().saturating_duration_since(started_at))?;
        Some(PlaybackModeToast {
            mode,
            opacity,
            offset_y,
        })
    }

    #[must_use]
    pub fn playback_speed_toast(&self) -> Option<PlaybackSpeedToast> {
        let (speed, started_at) = self.playback_speed_toast?;
        let (opacity, offset_y) =
            mode_toast_animation(Instant::now().saturating_duration_since(started_at))?;
        Some(PlaybackSpeedToast {
            speed,
            opacity,
            offset_y,
        })
    }

    #[must_use]
    pub const fn queue_panel_open(&self) -> bool {
        self.queue_panel_open
    }

    #[must_use]
    pub fn transient_toast(&self) -> Option<TransientToast<'_>> {
        let (message, started_at) = self.toast.as_ref()?;
        let (opacity, offset_y) = toast_animation(
            Instant::now().saturating_duration_since(*started_at),
            self.toast_is_error,
        )?;
        Some(TransientToast {
            message,
            is_error: self.toast_is_error,
            opacity,
            offset_y,
        })
    }

    pub fn set_toast(&mut self, message: String, is_error: bool) {
        self.toast = Some((message, Instant::now()));
        self.toast_is_error = is_error;
    }
}
