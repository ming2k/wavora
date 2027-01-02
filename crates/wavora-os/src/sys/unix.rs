use std::fs::{File, Metadata};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(path)
}

pub(crate) fn create_private_new_file(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

pub(crate) fn ensure_private_file(path: &Path) -> io::Result<()> {
    match create_private_new_file(path) {
        Ok(_) => {
            // Newly created file: no existing SQLite connection can hold
            // POSIX fcntl locks on this inode yet.
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            // Never open+close an already-existing SQLite file: POSIX
            // `close(2)` drops every `fcntl` lock held by this process on
            // the same inode across all open connections. `metadata` and
            // `set_permissions` use only `stat(2)`/`chmod(2)`.
            let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
            if mode != 0o600 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn file_identity(metadata: &Metadata) -> (Option<u64>, Option<u64>) {
    (Some(metadata.dev()), Some(metadata.ino()))
}

#[allow(unsafe_code)]
pub(crate) fn demote_background_thread() {
    // SAFETY: `libc::nice` adjusts the calling thread's scheduling priority on
    // Linux (NPTL) and best-effort process priority on other POSIX systems.
    unsafe {
        libc::nice(10);
    }
}
