//! Shared small UI formatting helpers.

pub(super) fn ellipsize(value: &str, max_chars: usize) -> String {
    let count = value.chars().count();
    if count <= max_chars {
        return value.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut result = value.chars().take(keep).collect::<String>();
    result.push('…');
    result
}

pub(super) fn track_metadata(artist: &str, album: &str) -> Option<String> {
    let artist = artist.trim();
    let album = album.trim();
    let album = (!album.is_empty() && !album.eq_ignore_ascii_case("Local music")).then_some(album);
    match (!artist.is_empty(), album) {
        (true, Some(album)) => Some(format!("{artist}  ·  {album}")),
        (true, None) => Some(artist.to_owned()),
        (false, Some(album)) => Some(album.to_owned()),
        (false, None) => None,
    }
}

/// Clamped by construction, so the narrowing cast cannot lose a value.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, dead_code)]
pub(super) fn metric_alpha(value: f32) -> u8 {
    value.clamp(0.0, 255.0).round() as u8
}
