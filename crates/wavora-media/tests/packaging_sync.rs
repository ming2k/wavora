//! Packaging and docs synchronization guards.
//!
//! These tests pin the surfaces that must agree with code but live outside
//! it: the .desktop MIME registration and the reference documentation. The
//! Rust constants in `wavora_media` are the single source of truth; when one
//! of these tests fails, change the constant first, then the failing
//! surface — never the other way around.
//!
//! `scripts/check-packaging-sync.sh` performs the desktop-file check without
//! a Rust toolchain (used by CI for an early, compile-free signal).

use std::path::PathBuf;

/// Locates the repository root relative to this crate's target dir.
fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR = <repo>/crates/wavora-media
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

#[test]
fn desktop_mime_registration_matches_supported_mimes() {
    let desktop =
        std::fs::read_to_string(repo_root().join("platforms/linux/com.hihusky.wavora.desktop"))
            .expect("platforms/linux/com.hihusky.wavora.desktop");

    let mut declared: Vec<&str> = desktop
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .expect("a MimeType= line")
        .split(';')
        .filter(|value| !value.is_empty())
        .collect();
    declared.sort_unstable();
    let expected = {
        let mut list: Vec<&str> = wavora_media::SUPPORTED_AUDIO_MIME_TYPES.to_vec();
        list.sort_unstable();
        list
    };

    assert_eq!(
        declared, expected,
        "platforms/linux/com.hihusky.wavora.desktop MimeType= drifted from \
         wavora_media::SUPPORTED_AUDIO_MIME_TYPES"
    );
}

#[test]
fn every_supported_extension_maps_to_a_registered_mime() {
    // A new extension without a MIME mapping cannot claim desktop-file
    // association for its files.
    for extension in wavora_media::SUPPORTED_AUDIO_EXTENSIONS {
        let mime = wavora_media::mime_type_for_extension(extension)
            .unwrap_or_else(|| panic!("extension {extension} has no MIME mapping"));
        assert!(
            wavora_media::SUPPORTED_AUDIO_MIME_TYPES.contains(&mime),
            "MIME {mime} for .{extension} is not registered in SUPPORTED_AUDIO_MIME_TYPES"
        );
    }
}

#[test]
fn mime_mapping_is_total_over_registered_types() {
    // Every registered MIME type must be produced by at least one supported
    // extension, so the desktop registration never over-claims.
    for mime in wavora_media::SUPPORTED_AUDIO_MIME_TYPES {
        assert!(
            wavora_media::SUPPORTED_AUDIO_EXTENSIONS
                .iter()
                .any(|extension| {
                    wavora_media::mime_types_for_extension(extension).contains(mime)
                }),
            "MIME {mime} is registered but no supported extension maps to it"
        );
    }
}

#[test]
fn desktop_opus_registration_matches_the_decoder_and_scanner() {
    // The decoder test decodes this file to EOF, including its last partial packet.
    let path = repo_root().join("crates/wavora-media/tests/fixtures/silence.opus");
    assert!(path.is_file() && wavora_media::is_supported_audio(&path));
    assert_eq!(
        wavora_media::mime_type_for_extension("opus"),
        Some("audio/opus")
    );
}

#[test]
fn format_reference_lists_the_registered_extensions_and_mimes() {
    let reference = std::fs::read_to_string(repo_root().join("docs/reference/nonfunctional.md"))
        .expect("format reference");
    for (name, values) in [
        (
            "SUPPORTED_AUDIO_EXTENSIONS",
            wavora_media::SUPPORTED_AUDIO_EXTENSIONS,
        ),
        (
            "SUPPORTED_AUDIO_MIME_TYPES",
            wavora_media::SUPPORTED_AUDIO_MIME_TYPES,
        ),
    ] {
        let row = format!("| `{name}` | `{values:?}` |");
        assert!(
            reference.lines().any(|line| line.starts_with(&row)),
            "missing {row}"
        );
    }
}
