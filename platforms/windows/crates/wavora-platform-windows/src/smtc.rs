//! Windows desktop System Media Transport Controls (SMTC).
mod native;

use std::ffi::c_void;
use std::sync::Arc;

use wavora_app::App;
use wavora_domain::{PlaybackSpeed, PlaybackState, SkipDirection, Track};
use wavora_platform::{MediaSession, NativeWindowHandle, WakeFn};
use windows::Media::MediaPlaybackStatus;
use windows::Win32::Foundation::HWND;

use native::{Command, Native};

/// The UI loop owns the session. Portico assigns the process `AppUserModelID`
/// via `Config::app_id` and supplies the live `HWND` through `StartHost::native_surface`
/// (`MediaSession::attach_window`), so SMTC attaches reliably even when Wavora
/// starts unfocused or minimized.
pub struct Session {
    window: Option<HWND>,
    pending: Option<WakeFn>,
    native: Option<Native>,
    last: Option<Snapshot>,
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    track: Option<Arc<Track>>,
    selection: u64,
    timeline: u64,
    duration_ms: u64,
    position_ms: u64,
    status: MediaPlaybackStatus,
    speed: PlaybackSpeed,
    next: bool,
    previous: bool,
}

impl Snapshot {
    fn read(app: &App, last: Option<&Self>) -> Self {
        let (selection, timeline) = app.transport_epochs();
        let track = app
            .current_track()
            .map(|t| match last.and_then(|s| s.track.as_ref()) {
                Some(old) if **old == *t => Arc::clone(old),
                _ => Arc::new(t.clone()),
            });
        let status = match (track.is_some(), app.playback_state) {
            (false, _) => MediaPlaybackStatus::Closed,
            (_, PlaybackState::Buffering) => MediaPlaybackStatus::Changing,
            (_, PlaybackState::Playing) => MediaPlaybackStatus::Playing,
            (_, PlaybackState::Paused) => MediaPlaybackStatus::Paused,
            (_, PlaybackState::Stopped) => MediaPlaybackStatus::Stopped,
        };
        Self {
            track,
            selection,
            timeline,
            duration_ms: if app.can_seek() { app.duration_ms } else { 0 },
            position_ms: app.transport_clock().position_ms(),
            speed: app.playback_speed,
            status,
            next: app.can_skip(SkipDirection::Next),
            previous: app.can_skip(SkipDirection::Previous),
        }
    }

    fn publish(&self, native: &Native, old: Option<&Self>) -> windows::core::Result<()> {
        let selection_changed =
            old.is_none_or(|s| self.selection != s.selection || self.track != s.track);
        if selection_changed {
            native.metadata(
                self.selection,
                self.track.as_ref().map(|track| {
                    (
                        track.title.as_str(),
                        track.artist.as_str(),
                        track.album.as_str(),
                    )
                }),
            )?;
        }
        let state_changed = old.is_none_or(|s| self.status != s.status || self.speed != s.speed);
        if state_changed || old.is_none_or(|s| self.next != s.next || self.previous != s.previous) {
            native.playback(
                self.status,
                f64::from(self.speed.as_f32()),
                self.next,
                self.previous,
            )?;
        }
        // The shell interpolates playback. Resync on seeks and transport changes
        // immediately, otherwise at most once per five seconds of playhead travel.
        if self.track.is_some()
            && (selection_changed
                || state_changed
                || old.is_none_or(|s| {
                    self.timeline != s.timeline
                        || self.duration_ms != s.duration_ms
                        || self.position_ms / 5000 != s.position_ms / 5000
                }))
        {
            native.timeline(self.duration_ms, self.position_ms)?;
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn new(wake: WakeFn) -> Self {
        Self {
            window: None,
            pending: Some(wake),
            native: None,
            last: None,
        }
    }
}

impl MediaSession for Session {
    fn attach_window(&mut self, window: NativeWindowHandle) {
        if let NativeWindowHandle::Win32 { hwnd } = window
            && hwnd != 0
        {
            self.window = Some(HWND(std::ptr::with_exposed_provenance_mut::<c_void>(hwnd)));
        }
    }

    /// Run a bounded batch on the host thread before deciding whether to paint.
    fn dispatch(&mut self, app: &mut App) -> bool {
        let Some(native) = &self.native else {
            return false;
        };
        let mut changed = false;
        for command in native.requests.try_iter().take(32) {
            match command {
                Command::Play => app.play(),
                Command::Pause => app.pause(),
                Command::Stop => app.stop_playback(),
                Command::Next => app.skip_track(SkipDirection::Next),
                Command::Previous => app.skip_track(SkipDirection::Previous),
                Command::Seek { selection, ms }
                    if valid_seek(
                        selection,
                        app.transport_epochs().0,
                        ms,
                        app.duration_ms,
                        app.can_seek(),
                    ) =>
                {
                    app.seek_to_ms(ms);
                }
                Command::Seek { .. } => continue,
            }
            changed = true;
        }
        changed
    }

    fn publish(&mut self, app: &App) {
        if self.pending.is_some()
            && app.current_track().is_some()
            && let Some(window) = self.window
            && let Some(wake) = self.pending.take()
        {
            self.native = Native::connect(window, wake)
                .map_err(|err| eprintln!("SMTC unavailable: {err}"))
                .ok();
        }
        let Some(native) = &self.native else {
            return;
        };
        let snapshot = Snapshot::read(app, self.last.as_ref());
        if let Err(error) = snapshot.publish(native, self.last.as_ref()) {
            eprintln!("SMTC disabled after update failure: {error}");
            self.native = None;
            self.last = None;
            return;
        }
        self.last = Some(snapshot);
    }
}

fn valid_seek(requested: u64, active: u64, ms: u64, duration_ms: u64, can_seek: bool) -> bool {
    can_seek && requested == active && ms <= duration_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_or_out_of_range_seeks_are_discarded() {
        assert!(valid_seek(2, 2, 500, 500, true));
        assert!(!valid_seek(1, 2, 250, 500, true));
        assert!(!valid_seek(2, 2, 501, 500, true));
        assert!(!valid_seek(2, 2, 250, 500, false));
    }
}
