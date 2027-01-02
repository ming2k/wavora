//! Windows desktop host integration: runtime bootstrap, single-instance
//! activation, SMTC media controls, WASAPI audio driver & runtime probe,
//! Optics D3D12 DXIL VFX backend & graphics probe, and `explorer.exe`
//! directory launching (ADR-0025).

pub mod activation;
pub mod audio;
#[cfg(windows)]
mod bootstrap;
#[cfg(windows)]
mod smtc;
#[cfg(windows)]
pub mod vfx;

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::path::Path;
    use std::sync::Arc;
    use wavora_app::App;
    use wavora_media::AudioOutputDriver;
    use wavora_platform::{
        LaunchRequest, MediaSession, PlatformCapabilities, PlatformHost, SingleInstance,
        SingleInstanceOutcome, WakeFn, spawn_directory_opener,
    };
    use wavora_visuals::vfx::VfxGpuBackend;

    /// Concrete Windows desktop platform host wired at the `wavora` composition root.
    #[derive(Debug, Default)]
    pub struct WindowsHost;

    impl WindowsHost {
        #[must_use]
        pub const fn new() -> Self {
            Self
        }
    }

    impl PlatformHost for WindowsHost {
        fn bootstrap(&self) -> io::Result<()> {
            crate::bootstrap::initialize()
        }

        fn handle_diagnostic_arg(&self, arg: &OsStr) -> Option<Result<String, String>> {
            if arg == "--check-graphics" {
                return Some(crate::vfx::check_graphics().map(ToOwned::to_owned));
            }
            if arg == "--check-runtime" {
                return Some(
                    crate::audio::check_windows_runtime()
                        .map(|()| "Windows playback plugins and PCM pipeline OK".to_owned()),
                );
            }
            None
        }

        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities {
                external_vfx_packs: false,
            }
        }

        fn acquire_single_instance(
            &self,
            cache_dir: &Path,
            launch: &LaunchRequest,
            wake: WakeFn,
        ) -> io::Result<SingleInstanceOutcome> {
            match crate::activation::Instance::start(cache_dir, launch, move || wake())? {
                Some(instance) => Ok(SingleInstanceOutcome::Primary {
                    instance: Box::new(instance) as Box<dyn SingleInstance>,
                    handles_initial_selection: true,
                }),
                None => Ok(SingleInstanceOutcome::Forwarded),
            }
        }

        fn start_media_session(&self, _app: &App, wake: WakeFn) -> Option<Box<dyn MediaSession>> {
            Some(Box::new(crate::smtc::Session::new(wake)))
        }

        fn create_audio_driver(&self) -> Arc<dyn AudioOutputDriver> {
            Arc::new(crate::audio::WindowsAudioOutputDriver)
        }

        fn create_vfx_backend(&self) -> Box<dyn VfxGpuBackend> {
            crate::vfx::vfx_backend()
        }

        fn open_directory(&self, dir: &Path) -> io::Result<()> {
            spawn_directory_opener("explorer.exe", dir)
        }
    }
}

#[cfg(windows)]
pub use imp::WindowsHost;

#[cfg(windows)]
pub use vfx::vfx_backend;
