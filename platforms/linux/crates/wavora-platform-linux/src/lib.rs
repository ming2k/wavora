//! Linux desktop host integration: MPRIS D-Bus session, PipeWire/PulseAudio
//! output driver & live latency monitor, Optics Vulkan bindless VFX backend,
//! and `xdg-open` directory launching (ADR-0025).

pub mod audio;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "linux")]
pub mod vfx;

#[cfg(target_os = "linux")]
mod imp {
    use std::io;
    use std::path::Path;
    use std::sync::Arc;
    use wavora_app::App;
    use wavora_media::AudioOutputDriver;
    use wavora_platform::{
        MediaSession, PlatformCapabilities, PlatformHost, WakeFn, spawn_directory_opener,
    };
    use wavora_visuals::vfx::VfxGpuBackend;

    /// Concrete Linux desktop platform host wired at the `wavora` composition root.
    #[derive(Debug, Default)]
    pub struct LinuxHost;

    impl LinuxHost {
        #[must_use]
        pub const fn new() -> Self {
            Self
        }
    }

    impl PlatformHost for LinuxHost {
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities {
                external_vfx_packs: true,
            }
        }

        fn start_media_session(&self, app: &App, wake: WakeFn) -> Option<Box<dyn MediaSession>> {
            crate::mpris::Session::start(app, move || wake())
                .map(|session| Box::new(session) as Box<dyn MediaSession>)
        }

        fn create_audio_driver(&self) -> Arc<dyn AudioOutputDriver> {
            Arc::new(crate::audio::LinuxAudioOutputDriver)
        }

        fn create_vfx_backend(&self) -> Box<dyn VfxGpuBackend> {
            crate::vfx::vfx_backend()
        }

        fn open_directory(&self, dir: &Path) -> io::Result<()> {
            spawn_directory_opener("xdg-open", dir)
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::LinuxHost;

#[cfg(target_os = "linux")]
pub use vfx::vfx_backend;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use wavora_platform::PlatformHost;

    #[test]
    fn linux_host_advertises_vulkan_vfx_and_pipewire_driver() {
        let host = LinuxHost::new();
        assert!(host.bootstrap().is_ok());
        assert!(
            host.handle_diagnostic_arg(OsStr::new("--check-graphics"))
                .is_none()
        );
        assert!(host.capabilities().external_vfx_packs);
        assert!(
            host.create_audio_driver()
                .is_shared_mixer_sink("pipewiresink")
        );
        let vfx_caps = host.create_vfx_backend().capabilities();
        assert!(vfx_caps.builtin_gpu);
        assert!(vfx_caps.external_packs);
        assert!(vfx_caps.multipass_overlay);
    }
}
