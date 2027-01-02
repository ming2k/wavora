//! Platform-independent host integration contracts and no-op fallbacks (ADR-0025).
//!
//! Concrete operating-system implementations live under
//! `platforms/<os>/crates/wavora-platform-<os>` and are wired at the root
//! `wavora` binary composition root.

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wavora_app::{App, OpenMode};
use wavora_media::{AudioOutputDriver, DefaultAudioOutputDriver};
use wavora_visuals::vfx::{UnsupportedVfxBackend, VfxGpuBackend};

/// Thread-safe callback used by platform adapters (media sessions, activation
/// listeners, audio monitors) to wake the host UI event loop from idle.
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Command-line or OS-shell activation payload forwarded to the live window.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchRequest {
    pub paths: Vec<PathBuf>,
    pub mode: OpenMode,
    pub stage: bool,
}

/// Static platform capabilities queried by core entry points and UI instead of
/// inspecting `cfg!(target_os = ...)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlatformCapabilities {
    /// Whether the platform's GPU backend supports external `.wvfx` packs.
    pub external_vfx_packs: bool,
}

/// Live single-instance ownership guard for an application profile.
pub trait SingleInstance {
    /// Drains any queued launch requests forwarded by secondary processes.
    fn drain_pending(&mut self) -> Vec<LaunchRequest>;
}

/// Default no-op single-instance guard for platforms without activation IPC.
#[derive(Debug, Default)]
pub struct NoopSingleInstance;

impl SingleInstance for NoopSingleInstance {
    fn drain_pending(&mut self) -> Vec<LaunchRequest> {
        Vec::new()
    }
}

/// Result of attempting to acquire profile ownership during GUI startup.
pub enum SingleInstanceOutcome {
    /// Another instance already owns this profile and received the launch payload.
    Forwarded,
    /// This process owns the profile and should open its window.
    Primary {
        instance: Box<dyn SingleInstance>,
        /// Whether the platform coordinator has already queued the initial
        /// non-default selection (e.g., to coalesce Explorer multi-file bursts).
        handles_initial_selection: bool,
    },
}

/// Opaque OS-neutral native window handle forwarded from the windowing host
/// once the platform window has been created (`on_start`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeWindowHandle {
    /// Win32 `HWND` cast to `usize`.
    Win32 { hwnd: usize },
    /// Wayland `wl_display*` and `wl_surface*` cast to `usize`.
    Wayland { display: usize, surface: usize },
    /// Any other platform surface handle not currently consumed by platform adapters.
    Other,
}

/// Desktop OS media transport session (Linux MPRIS, Windows SMTC, etc.).
pub trait MediaSession {
    /// Attaches the live platform window handle once created by the windowing host.
    ///
    /// Sessions that do not require a window handle (such as Linux MPRIS) keep
    /// the default no-op implementation.
    fn attach_window(&mut self, _window: NativeWindowHandle) {}

    /// Applies a bounded batch of inbound OS transport commands on the UI thread.
    /// Returns `true` if any command mutated application state.
    fn dispatch(&mut self, app: &mut App) -> bool;

    /// Publishes changed transport metadata, playback state, and clock updates.
    fn publish(&mut self, app: &App);
}

/// Root platform integration contract injected into `wavora` and `wavora-ui`.
pub trait PlatformHost {
    /// One-time process initialization invoked before any threads or `GStreamer`
    /// plugins are initialized.
    ///
    /// # Errors
    /// Returns an I/O error if required runtime environment setup fails.
    fn bootstrap(&self) -> io::Result<()> {
        Ok(())
    }

    /// Handles platform-specific CLI diagnostic flags (such as Windows runtime
    /// or graphics probes). Returns `None` if `arg` is not a platform probe.
    fn handle_diagnostic_arg(&self, _arg: &OsStr) -> Option<Result<String, String>> {
        None
    }

    /// Declares static platform capabilities for help copy and UI gating.
    fn capabilities(&self) -> PlatformCapabilities;

    /// Acquires single-instance profile ownership or forwards `launch` to the
    /// active owner.
    ///
    /// # Errors
    /// Returns an I/O error if profile locking or IPC setup fails.
    fn acquire_single_instance(
        &self,
        _cache_dir: &Path,
        _launch: &LaunchRequest,
        _wake: WakeFn,
    ) -> io::Result<SingleInstanceOutcome> {
        Ok(SingleInstanceOutcome::Primary {
            instance: Box::new(NoopSingleInstance),
            handles_initial_selection: false,
        })
    }

    /// Starts the desktop OS media transport session, if supported.
    fn start_media_session(&self, _app: &App, _wake: WakeFn) -> Option<Box<dyn MediaSession>> {
        None
    }

    /// Constructs the platform's audio output driver for `wavora-media`.
    fn create_audio_driver(&self) -> Arc<dyn AudioOutputDriver> {
        Arc::new(DefaultAudioOutputDriver)
    }

    /// Constructs the platform's GPU VFX backend for `wavora-visuals`.
    fn create_vfx_backend(&self) -> Box<dyn VfxGpuBackend> {
        Box::new(UnsupportedVfxBackend)
    }

    /// Asks the desktop shell to reveal an existing directory without a shell.
    ///
    /// # Errors
    /// Returns the spawn error if no desktop file manager can be launched.
    fn open_directory(&self, dir: &Path) -> io::Result<()>;
}

/// Fallback host used by headless tests and unsupported operating systems.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHost;

impl PlatformHost for NoopHost {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::default()
    }

    fn open_directory(&self, _dir: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "opening directories is not supported by NoopHost",
        ))
    }
}

/// Launches a desktop file manager helper (`xdg-open`, `explorer.exe`, `open`)
/// without invoking a shell and reaps the child off the UI thread.
///
/// # Errors
/// Returns any process or reaper-thread spawn error.
pub fn spawn_directory_opener(program: &str, dir: &Path) -> io::Result<()> {
    let mut child = std::process::Command::new(program).arg(dir).spawn()?;
    // File managers can delegate to an existing instance or stay open. Reap
    // the helper off the GUI thread without waiting for it during shutdown.
    std::thread::Builder::new()
        .name("wavora-open-directory".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_host_defaults_are_safe_and_explicit() {
        let host = NoopHost;
        assert!(host.bootstrap().is_ok());
        assert!(
            host.handle_diagnostic_arg(OsStr::new("--check-runtime"))
                .is_none()
        );
        assert!(!host.capabilities().external_vfx_packs);
        assert_eq!(
            host.create_audio_driver().sink_candidates(),
            ["autoaudiosink"]
        );
        assert!(!host.create_vfx_backend().capabilities().builtin_gpu);

        let launch = LaunchRequest {
            paths: Vec::new(),
            mode: OpenMode::Default,
            stage: false,
        };
        let outcome = host
            .acquire_single_instance(Path::new("."), &launch, Arc::new(|| {}))
            .unwrap();
        match outcome {
            SingleInstanceOutcome::Primary {
                mut instance,
                handles_initial_selection,
            } => {
                assert!(!handles_initial_selection);
                assert_eq!(instance.drain_pending(), Vec::<LaunchRequest>::new());
            }
            SingleInstanceOutcome::Forwarded => panic!("NoopHost must never forward"),
        }

        let err = host.open_directory(Path::new(".")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn media_session_attach_window_defaults_to_noop() {
        struct DummySession;
        impl MediaSession for DummySession {
            fn dispatch(&mut self, _app: &mut App) -> bool {
                false
            }
            fn publish(&mut self, _app: &App) {}
        }

        let mut session = DummySession;
        session.attach_window(NativeWindowHandle::Win32 { hwnd: 0x1234 });
        session.attach_window(NativeWindowHandle::Wayland {
            display: 0x1,
            surface: 0x2,
        });
        session.attach_window(NativeWindowHandle::Other);
    }
}
