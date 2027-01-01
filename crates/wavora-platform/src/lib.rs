//! Desktop media sessions. The GUI thread owns the application.
#[cfg(any(windows, test))]
pub mod activation;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "linux")]
pub use mpris::Session;
#[cfg(windows)]
mod smtc;
#[cfg(windows)]
pub use smtc::Session;

/// Ask the desktop to show an existing directory without involving a shell.
///
/// # Errors
/// Returns the spawn error if no desktop file manager can be launched.
pub fn open_directory(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(windows)]
    let opener = "explorer.exe";
    #[cfg(not(any(target_os = "macos", windows)))]
    let opener = "xdg-open";
    let mut child = std::process::Command::new(opener).arg(dir).spawn()?;
    // File managers can delegate to an existing instance or stay open. Reap
    // the helper off the GUI thread without waiting for it during shutdown.
    std::thread::Builder::new()
        .name("wavora-open-directory".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(())
}
