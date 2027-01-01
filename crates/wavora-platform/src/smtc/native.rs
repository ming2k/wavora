//! Desktop `WinRT` boundary. Keep the COM apartment and HWND-bound controls
//! on Portico's UI thread. `WinRT` callbacks only enqueue transport requests.
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, Sender, bounded};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    SystemMediaTransportControls as Controls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties as Timeline,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{
    ISystemMediaTransportControlsInterop, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::{HSTRING, Result, factory};

pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek { selection: u64, ms: u64 },
}

fn send(queue: &Sender<Command>, wake: &Wake, command: Command) {
    if queue.try_send(command).is_ok() {
        wake();
    }
}

const TICKS_PER_MS: i64 = 10_000;

fn span(ms: u64) -> TimeSpan {
    TimeSpan {
        Duration: i64::try_from(ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(TICKS_PER_MS),
    }
}

fn seek_command(selection: u64, requested: TimeSpan) -> Option<Command> {
    let ticks = u64::try_from(requested.Duration).ok()?;
    Some(Command::Seek {
        selection,
        ms: ticks / TICKS_PER_MS.cast_unsigned(),
    })
}

/// Assign the same identity as the installed Start menu shortcut before
/// Portico creates the taskbar window.
#[allow(unsafe_code)]
pub(super) fn set_app_id(id: &str) -> Result<()> {
    // SAFETY: HSTRING keeps the UTF-16 application ID alive for the call.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(id)) }
}

// An active HWND is thread-local. Wait for activation when Windows launches
// us in the background. Never attach controls to another process's window.
#[allow(unsafe_code)]
pub(super) fn active_window() -> Option<HWND> {
    let mut process = 0;
    // SAFETY: GetActiveWindow takes no arguments. process is a valid out parameter.
    let window = unsafe { GetActiveWindow() };
    if window.0.is_null() {
        return None;
    }
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    (process == std::process::id()).then_some(window)
}

// A successful RoInitialize, including S_FALSE on an existing STA, requires
// exactly one RoUninitialize on the same thread after releasing WinRT objects.
struct Apartment(PhantomData<Rc<()>>);

impl Drop for Apartment {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: Only created after successful initialization. The guard is !Send.
        unsafe { RoUninitialize() };
    }
}

pub(super) struct Native {
    controls: Controls,
    buttons: i64,
    seeks: Option<i64>,
    selection: Arc<AtomicU64>,
    pub(super) requests: Receiver<Command>,
    _apartment: Apartment,
}

impl Native {
    #[allow(unsafe_code)]
    pub(super) fn connect(window: HWND, wake: Wake) -> Result<Self> {
        // SAFETY: Portico's Win32 UI thread uses a single-threaded apartment.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
        let apartment = Apartment(PhantomData);
        let factory = factory::<Controls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: The caller obtained this process's live active HWND on this thread.
        let controls: Controls = unsafe { factory.GetForWindow(window)? };
        let (tx, requests) = bounded(32);
        let queue = tx.clone();
        let wake_ui = Arc::clone(&wake);
        let buttons = controls.ButtonPressed(&TypedEventHandler::<
            Controls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, args| {
            let command = match args.ok()?.Button()? {
                Button::Play => Command::Play,
                Button::Pause => Command::Pause,
                Button::Stop => Command::Stop,
                Button::Next => Command::Next,
                Button::Previous => Command::Previous,
                _ => return Ok(()),
            };
            send(&queue, &wake_ui, command);
            Ok(())
        }))?;
        // Install the cleanup guard before registering the second event.
        let mut session = Self {
            controls,
            buttons,
            seeks: None,
            selection: Arc::new(AtomicU64::new(0)),
            requests,
            _apartment: apartment,
        };
        let selection = Arc::clone(&session.selection);
        session.seeks = Some(session.controls.PlaybackPositionChangeRequested(
            &TypedEventHandler::<Controls, PlaybackPositionChangeRequestedEventArgs>::new(
                move |_, args| {
                    if let Some(command) = seek_command(
                        selection.load(Ordering::Acquire),
                        args.ok()?.RequestedPlaybackPosition()?,
                    ) {
                        send(&tx, &wake, command);
                    }
                    Ok(())
                },
            ),
        )?);
        Ok(session)
    }

    pub(super) fn metadata(&self, selection: u64, track: Option<(&str, &str, &str)>) -> Result<()> {
        let updater = self.controls.DisplayUpdater()?;
        updater.ClearAll()?;
        if let Some((title, artist, album)) = track {
            updater.SetType(MediaPlaybackType::Music)?;
            let music = updater.MusicProperties()?;
            music.SetTitle(&HSTRING::from(title))?;
            music.SetArtist(&HSTRING::from(artist))?;
            music.SetAlbumTitle(&HSTRING::from(album))?;
        }
        updater.Update()?;
        self.selection.store(selection, Ordering::Release);
        Ok(())
    }

    pub(super) fn playback(
        &self,
        status: MediaPlaybackStatus,
        rate: f64,
        next: bool,
        previous: bool,
    ) -> Result<()> {
        let enabled = status != MediaPlaybackStatus::Closed;
        self.controls.SetIsPlayEnabled(enabled)?;
        self.controls.SetIsPauseEnabled(enabled)?;
        self.controls.SetIsStopEnabled(enabled)?;
        self.controls.SetIsNextEnabled(enabled && next)?;
        self.controls.SetIsPreviousEnabled(enabled && previous)?;
        self.controls.SetPlaybackRate(rate)?;
        self.controls.SetPlaybackStatus(status)?;
        self.controls.SetIsEnabled(enabled)
    }

    pub(super) fn timeline(&self, duration: u64, position: u64) -> Result<()> {
        let timeline = Timeline::new()?;
        timeline.SetStartTime(span(0))?;
        timeline.SetMinSeekTime(span(0))?;
        timeline.SetEndTime(span(duration))?;
        timeline.SetMaxSeekTime(span(duration))?;
        timeline.SetPosition(span(position.min(duration)))?;
        self.controls.UpdateTimelineProperties(&timeline)
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        let _ = self.controls.RemoveButtonPressed(self.buttons);
        if let Some(token) = self.seeks {
            let _ = self.controls.RemovePlaybackPositionChangeRequested(token);
        }
        let _ = self.controls.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let _ = self.controls.SetIsEnabled(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeks_are_in_100ns_ticks_and_preserve_selection() {
        assert_eq!(span(1_234).Duration, 12_340_000);
        assert_eq!(span(u64::MAX).Duration, i64::MAX);
        assert_eq!(
            seek_command(7, span(500)),
            Some(Command::Seek {
                selection: 7,
                ms: 500
            })
        );
        assert_eq!(seek_command(7, TimeSpan { Duration: -1 }), None);
    }
}
