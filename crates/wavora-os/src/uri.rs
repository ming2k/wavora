//! Portable `file://` URI conversion across Unix and Windows path rules.

use crate::sys;
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// Encodes a local filesystem `path` as a `file://` URI.
#[must_use]
pub fn path_to_file_uri(path: &Path) -> String {
    let path = path.to_string_lossy();
    sys::path_to_file_uri(&path)
}

/// Decodes a `file://` URI back into a local filesystem path.
#[must_use]
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let decoded = decode(uri.strip_prefix("file://")?)?;
    Some(PathBuf::from(sys::decoded_uri_to_path(decoded)))
}

pub(crate) fn encode(prefix: &str, path: &str) -> String {
    let mut encoded = String::with_capacity(path.len() + prefix.len());
    encoded.push_str(prefix);
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

pub(crate) fn decode(encoded: &str) -> Option<String> {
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
    fn malformed_escapes_and_nuls_are_invalid() {
        for bad in ["%", "%0", "%+a", "%xx", "%00", "%ff"] {
            assert!(file_uri_to_path(&format!("file:///music/{bad}")).is_none());
        }
    }
}
