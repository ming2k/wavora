use super::*;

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
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn metric_alpha(value: f32) -> u8 {
    value.clamp(0.0, 255.0).round() as u8
}

pub(super) fn mix_rgb(left: [u8; 3], right: [u8; 3], right_percent: u16) -> [u8; 3] {
    let right_percent = right_percent.min(100);
    let left_percent = 100 - right_percent;
    std::array::from_fn(|index| {
        let mixed = u16::from(left[index]) * left_percent + u16::from(right[index]) * right_percent;
        u8::try_from((mixed + 50) / 100).unwrap_or(255)
    })
}

pub(super) fn metric_palette(preset: usize) -> [[u8; 3]; 4] {
    let preset = SUBJECT_EFFECTS[preset % SUBJECT_EFFECTS.len()];
    [
        preset.accent,
        mix_rgb(preset.accent, preset.secondary, 36),
        preset.secondary,
        mix_rgb(preset.secondary, [255, 255, 255], 24),
    ]
}
