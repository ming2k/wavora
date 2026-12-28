//! Shared small UI formatting helpers.

/// Promote a lone album to the primary label so it stays readable on narrow rows.
pub(super) fn metadata_parts<'a>(artist: &'a str, album: &'a str) -> (&'a str, Option<&'a str>) {
    let artist = artist.trim();
    let album = album.trim();
    let album = (!album.is_empty() && !album.eq_ignore_ascii_case("Local music")).then_some(album);
    if artist.is_empty() {
        (album.unwrap_or_default(), None)
    } else {
        (artist, album)
    }
}

pub(super) fn track_metadata(artist: &str, album: &str) -> Option<String> {
    let (primary, album) = metadata_parts(artist, album);
    match album {
        Some(album) => Some(format!("{primary}  ·  {album}")),
        None => (!primary.is_empty()).then(|| primary.to_owned()),
    }
}

/// Clamped by construction, so the narrowing cast cannot lose a value.
pub(super) fn metric_alpha(value: f32) -> u8 {
    value.clamp(0.0, 255.0).round() as u8
}
