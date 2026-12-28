//! Library folder rows and supported-format gallery widgets shared by
//! `Settings → Library`.

use super::kit::{self, Tone};
use super::*;

/// Monitored-folder rows with Copy Path and Remove actions (`Settings → Library`).
pub(super) fn monitored_folder_rows(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    let p = palette();
    let roots: Vec<std::path::PathBuf> = app.library_roots().to_vec();
    let mut to_remove = None;
    let mut copied = None;
    if roots.is_empty() {
        frame
            .row()
            .padding_xy(space::MD, space::SM)
            .items_center()
            .bg(p.surface_control)
            .corner_radii(radius::MD)
            .show(|frame| {
                kit::text(
                    frame,
                    text(language, Key::NoMusicFolder),
                    type_scale::CAPTION,
                    p.text_secondary,
                );
            });
    } else {
        frame
            .column()
            .gap(space::XXS)
            .padding(space::XS)
            .cross(Align::Stretch)
            .bg(p.surface_control)
            .corner_radii(radius::MD)
            .show(|frame| {
                for (index, root) in roots.iter().enumerate() {
                    frame.push_id_int(index as i64);
                    let path = root.display().to_string();
                    let name = root
                        .file_name()
                        .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
                    frame
                        .row()
                        .height(52.0)
                        .gap(space::MD)
                        .padding_xy(space::SM, 0.0)
                        .items_center()
                        .corner_radii(radius::SM)
                        .show(|frame| {
                            frame
                                .row()
                                .width(control::SM)
                                .height(control::SM)
                                .items_center()
                                .cross(Align::Center)
                                .bg(p.surface_selected)
                                .corner_radii(radius::SM)
                                .show(|frame| {
                                    kit::fill(frame);
                                    kit::glyph(
                                        frame,
                                        app_icons.get(Glyph::Folder),
                                        icon_size::SM,
                                        p.text_secondary,
                                    );
                                    kit::fill(frame);
                                });
                            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                                kit::text_strong(frame, &name, type_scale::LABEL, p.text);
                                kit::text_clip(frame, &path, type_scale::CAPTION, p.text_secondary);
                            });
                            if kit::icon_button(
                                frame,
                                "folder-copy",
                                text(language, Key::CopyPath),
                                app_icons.get(Glyph::Copy),
                                control::SM,
                                icon_size::SM,
                                Tone::Ghost,
                            )
                            .clicked
                            {
                                copied = Some(path.clone());
                            }
                            if kit::icon_button(
                                frame,
                                "folder-remove",
                                text(language, Key::RemoveFolder),
                                app_icons.get(Glyph::Trash),
                                control::SM,
                                icon_size::SM,
                                Tone::Ghost,
                            )
                            .clicked
                            {
                                to_remove = Some(index);
                            }
                        });
                    frame.pop_id();
                }
            });
    }
    if let Some(path) = copied {
        frame.copy(&path);
        app.set_toast(text(language, Key::PathCopied).to_string(), false);
    }
    if let Some(index) = to_remove
        && app.remove_library_root(index).is_some()
    {
        app.set_toast(text(language, Key::FolderRemoved).to_string(), false);
    }
}

/// The gallery follows the scanner's file extensions, including containers.
pub(super) fn format_gallery(frame: &mut Frame, app_icons: &Icons, width: f32, language: Language) {
    let p = palette();
    kit::text_strong(
        frame,
        text(language, Key::SupportedFormats),
        type_scale::HEADLINE,
        p.text,
    );
    let audio = wavora_media::SUPPORTED_AUDIO_EXTENSIONS;
    let lyrics = wavora_media::LYRIC_SIDECAR_EXTENSIONS;
    let total = audio.len() + lyrics.len();
    let content = width - kit::CARD_PADDING * 2.0;
    let (capacity, _) = kit::columns_for(content, control::FORMAT_TILE_MIN, space::SM, total);
    let columns = total.div_ceil(total.div_ceil(capacity));
    let (_, tile) = kit::columns_for(content, control::FORMAT_TILE_MIN, space::SM, columns);
    for start in (0..total).step_by(columns) {
        frame.row().gap(space::SM).show(|frame| {
            for index in start..(start + columns).min(total) {
                let (ext, glyph, label) = match audio.get(index) {
                    Some(&ext) => {
                        let detail = match ext {
                            "m4a" => "AAC · ALAC",
                            "ogg" | "oga" => "Vorbis · Opus",
                            "wav" => "PCM",
                            "flac" => text(language, Key::LosslessAudio),
                            "aac" | "mp3" | "opus" => text(language, Key::LossyAudio),
                            _ => text(language, Key::AudioFiles),
                        };
                        (ext, Glyph::Waveform, detail)
                    }
                    None => (
                        lyrics[index - audio.len()],
                        Glyph::Lyrics,
                        text(language, Key::Lyrics),
                    ),
                };
                frame
                    .column()
                    .width(tile)
                    .padding(space::MD)
                    .gap(space::XS)
                    .bg(p.surface_control)
                    .corner_radii(radius::MD)
                    .show(|frame| {
                        kit::glyph(frame, app_icons.get(glyph), icon_size::MD, p.accent_ink);
                        kit::text_strong(
                            frame,
                            &ext.to_ascii_uppercase(),
                            type_scale::LABEL,
                            p.text,
                        );
                        kit::text(frame, label, type_scale::CAPTION, p.text_secondary);
                    });
            }
        });
    }
}
