use std::path::{Path, PathBuf};

#[must_use]
pub fn path_to_file_uri(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        windows_uri(&path)
    }
    #[cfg(not(windows))]
    encode("file://", &path)
}

fn encode(prefix: &str, path: &str) -> String {
    let mut encoded = String::with_capacity(path.len() + prefix.len());
    encoded.push_str(prefix);
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[must_use]
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let path = decode(uri.strip_prefix("file://")?)?;
    #[cfg(windows)]
    let path = windows_path(&path);
    Some(PathBuf::from(path))
}

fn decode(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = encoded.get(index + 1..index + 3)?;
            if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    if decoded.contains(&0) {
        return None;
    }
    String::from_utf8(decoded).ok()
}

#[cfg(any(windows, test))]
fn drive_absolute(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

// canonicalize() on Windows adds a verbatim prefix. Do not leak that prefix
// into playlists or give watched and scanned copies of the same file two URIs.
#[cfg(any(windows, test))]
fn windows_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let drive = normalized.strip_prefix("//?/").unwrap_or(&normalized);
    if drive_absolute(drive) {
        return encode(&format!("file:///{}", &drive[..2]), &drive[2..]);
    }
    if let Some(share) = normalized
        .strip_prefix("//?/UNC/")
        .or_else(|| normalized.strip_prefix("//"))
    {
        return encode("file://", share);
    }
    // A relative path must not be confused with a UNC server name.
    encode("file://", &path.replace('/', "\\"))
}

#[cfg(any(windows, test))]
fn windows_path(path: &str) -> String {
    let local = path.strip_prefix("localhost/").unwrap_or(path);
    if let Some(drive) = local.strip_prefix('/').filter(|p| drive_absolute(p)) {
        return drive.replace('/', "\\");
    }
    // Read both standard file:///C:/... and older Wavora file://C%3A%5C...
    // or percent-encoded verbatim paths already present in a catalog.
    if !drive_absolute(local) && !local.starts_with(['/', '\\']) && local.contains('/') {
        return format!("\\\\{}", local.replace('/', "\\"));
    }
    local.replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_round_trip_handles_unicode_and_spaces() {
        let path = Path::new("/tmp/音乐/Hello World.flac");
        let uri = path_to_file_uri(path);
        assert_eq!(file_uri_to_path(&uri).as_deref(), Some(path));
    }

    #[test]
    fn windows_drive_and_verbatim_paths_have_one_portable_uri() {
        let path = r"C:\音楽\A B #100%.flac";
        let encoded = "file:///C:/%E9%9F%B3%E6%A5%BD/A%20B%20%23100%25.flac";
        assert_eq!(windows_uri(path), encoded);
        assert_eq!(windows_uri(&format!(r"\\?\{path}")), encoded);
        assert_eq!(windows_path(&decode(&encoded[7..]).unwrap()), path);
        assert_eq!(windows_path("localhost/C:/test/a.flac"), r"C:\test\a.flac");
        assert_eq!(
            windows_path(&decode("C%3A%5Cold%20file").unwrap()),
            r"C:\old file"
        );
    }

    #[test]
    fn windows_unc_paths_preserve_the_server_and_share() {
        let share = r"\\nas\music\A B.flac";
        assert_eq!(windows_uri(share), "file://nas/music/A%20B.flac");
        assert_eq!(
            windows_uri(r"\\?\UNC\nas\music\A B.flac"),
            windows_uri(share)
        );
        assert_eq!(windows_path("nas/music/A B.flac"), share);
        assert_eq!(windows_path(r"music\A B.flac"), r"music\A B.flac");
    }

    #[test]
    fn malformed_escapes_and_nuls_are_invalid() {
        for bad in ["%", "%0", "%+a", "%xx", "%00", "%ff"] {
            assert!(file_uri_to_path(&format!("file:///music/{bad}")).is_none());
        }
    }
}
