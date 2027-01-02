//! Private filesystem creation, directory sync, and file identity helpers.

use crate::sys;
use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

pub use crate::sys::sync_dir;

/// Creates `path` and any missing parent directories with user-only (`0700`)
/// permissions on Unix.
///
/// # Errors
/// Returns any I/O error raised while creating the directory tree.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    sys::create_private_dir(path)
}

/// Atomically creates a brand-new writable file at `path` with user-only
/// (`0600`) permissions on Unix. Fails with `ErrorKind::AlreadyExists` if
/// `path` already exists.
///
/// # Errors
/// Returns any I/O error raised while opening the new file.
pub fn create_private_new_file(path: &Path) -> io::Result<File> {
    sys::create_private_new_file(path)
}

/// Ensures `path` exists with user-only (`0600`) permissions on Unix without
/// reopening an already-existing file (safe for live SQLite POSIX `fcntl`
/// locks).
///
/// # Errors
/// Returns any I/O error raised while creating or tightening permissions.
pub fn ensure_private_file(path: &Path) -> io::Result<()> {
    sys::ensure_private_file(path)
}

/// Extracts stable OS file identity `(device, inode)` when available (Unix).
#[must_use]
pub fn file_identity(metadata: &Metadata) -> (Option<u64>, Option<u64>) {
    sys::file_identity(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_dir_and_new_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b/c");
        create_private_dir(&nested).unwrap();
        assert!(nested.is_dir());

        let file_path = nested.join("secret.tmp");
        let file = create_private_new_file(&file_path).unwrap();
        drop(file);
        assert_eq!(
            create_private_new_file(&file_path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        sync_dir(&nested).unwrap();
        let meta = std::fs::metadata(&file_path).unwrap();
        let (dev, ino) = file_identity(&meta);
        if cfg!(unix) {
            assert!(dev.is_some() && ino.is_some());
        } else {
            assert!(dev.is_none() && ino.is_none());
        }
    }

    #[test]
    fn sync_dir_preserves_platform_error_semantics() {
        let root = tempfile::tempdir().unwrap();
        let result = sync_dir(&root.path().join("missing"));
        #[cfg(unix)]
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
        #[cfg(not(unix))]
        result.unwrap();
    }

    #[test]
    fn ensure_private_file_creates_and_tightens_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("library.sqlite3");
        ensure_private_file(&db).unwrap();
        assert!(db.is_file());
        // Calling again on an existing file succeeds without truncating.
        std::fs::write(&db, b"keep").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        ensure_private_file(&db).unwrap();
        assert_eq!(std::fs::read(&db).unwrap(), b"keep");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
