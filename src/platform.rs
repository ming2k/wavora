//! Single target-gated platform composition root for the `wavora` binary (ADR-0025).

use wavora_platform::PlatformHost;

/// Instantiates the concrete [`PlatformHost`] for the active compilation target.
#[must_use]
pub fn current_host() -> Box<dyn PlatformHost> {
    #[cfg(target_os = "linux")]
    {
        Box::new(wavora_platform_linux::LinuxHost::new())
    }
    #[cfg(windows)]
    {
        Box::new(wavora_platform_windows::WindowsHost::new())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Box::new(wavora_platform::NoopHost)
    }
}
