#[cfg(not(any(unix, windows)))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
mod unix;
#[cfg(any(windows, test))]
mod windows;

use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        unix::create_private_dir(path)
    }
    #[cfg(not(unix))]
    {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        builder.create(path)
    }
}

pub(crate) fn create_private_new_file(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        unix::create_private_new_file(path)
    }
    #[cfg(not(unix))]
    {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
    }
}

pub(crate) fn ensure_private_file(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        unix::ensure_private_file(path)
    }
    #[cfg(not(unix))]
    {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// Flushes directory metadata to durable storage on platforms that support
/// syncing directory descriptors (Unix). No-op on platforms that do not.
///
/// # Errors
/// Returns any I/O error raised while opening or syncing the directory.
pub fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) fn file_identity(metadata: &Metadata) -> (Option<u64>, Option<u64>) {
    #[cfg(unix)]
    {
        unix::file_identity(metadata)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        (None, None)
    }
}

pub(crate) fn demote_background_thread() {
    #[cfg(unix)]
    unix::demote_background_thread();
    #[cfg(target_os = "linux")]
    linux::demote_background_io();
    #[cfg(not(any(unix, windows)))]
    fallback::demote_background_thread();
}

pub(crate) fn path_to_file_uri(path: &str) -> String {
    #[cfg(windows)]
    {
        windows::path_to_file_uri(path)
    }
    #[cfg(not(windows))]
    {
        crate::uri::encode("file://", path)
    }
}

pub(crate) fn decoded_uri_to_path(decoded: String) -> String {
    #[cfg(windows)]
    if decoded.contains('/') {
        return windows::decoded_uri_to_path(&decoded);
    }
    decoded
}
