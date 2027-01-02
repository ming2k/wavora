use crate::uri::encode;

fn drive_absolute(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

// `canonicalize()` on Windows adds a verbatim prefix. Do not leak that prefix
// into playlists or give watched and scanned copies of the same file two URIs.
pub(crate) fn path_to_file_uri(path: &str) -> String {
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

pub(crate) fn decoded_uri_to_path(path: &str) -> String {
    let local = path.strip_prefix("localhost/").unwrap_or(path);
    if let Some(drive) = local.strip_prefix('/').filter(|p| drive_absolute(p)) {
        return drive.replace('/', "\\");
    }
    // Read both standard `file:///C:/...` and older Wavora `file://C%3A%5C...`
    // or percent-encoded verbatim paths already present in a catalog.
    if !drive_absolute(local) && !local.starts_with(['/', '\\']) && local.contains('/') {
        return format!("\\\\{}", local.replace('/', "\\"));
    }
    local.replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uri::decode;

    #[test]
    fn windows_drive_and_verbatim_paths_have_one_portable_uri() {
        let path = r"C:\音楽\A B #100%.flac";
        let encoded = "file:///C:/%E9%9F%B3%E6%A5%BD/A%20B%20%23100%25.flac";
        assert_eq!(path_to_file_uri(path), encoded);
        assert_eq!(path_to_file_uri(&format!(r"\\?\{path}")), encoded);
        assert_eq!(decoded_uri_to_path(&decode(&encoded[7..]).unwrap()), path);
        assert_eq!(
            decoded_uri_to_path("localhost/C:/test/a.flac"),
            r"C:\test\a.flac"
        );
        assert_eq!(
            decoded_uri_to_path(&decode("C%3A%5Cold%20file").unwrap()),
            r"C:\old file"
        );
    }

    #[test]
    fn windows_unc_paths_preserve_the_server_and_share() {
        let share = r"\\nas\music\A B.flac";
        assert_eq!(path_to_file_uri(share), "file://nas/music/A%20B.flac");
        assert_eq!(
            path_to_file_uri(r"\\?\UNC\nas\music\A B.flac"),
            path_to_file_uri(share)
        );
        assert_eq!(decoded_uri_to_path("nas/music/A B.flac"), share);
        assert_eq!(decoded_uri_to_path(r"music\A B.flac"), r"music\A B.flac");
    }
}
