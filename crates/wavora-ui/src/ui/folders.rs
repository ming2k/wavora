//! Folders: where the music lives.
//!
//! The offline counterpart of a streaming client's account and download
//! pages. Everything Wavora plays comes from these folders, so the page
//! shows what they hold, whether the library is being read, and the few
//! controls that decide it: add, remove, rescan, and when to scan.

use super::kit::{self, Tone};
use super::*;
use optics_window::pick_folder;

pub(super) fn folders(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
) {
    let subtitle = format!(
        "{} {}  ·  {}",
        app.library_roots().len(),
        text(language, Key::MusicFolders),
        text(language, Key::OfflineReady)
    );
    kit::page_header(
        frame,
        text(language, Key::Folders),
        Some(&subtitle),
        |frame| {
            let rescan_label = if app.scanning {
                text(language, Key::Scanning)
            } else {
                text(language, Key::RescanLibrary)
            };
            if kit::button(
                frame,
                "folders-rescan",
                rescan_label,
                Some(app_icons.get(Glyph::Refresh)),
                if app.scanning {
                    Tone::Active
                } else {
                    Tone::Filled
                },
            )
            .clicked
                && !app.scanning
            {
                app.rescan_library();
            }
            if kit::button(
                frame,
                "folders-add",
                text(language, Key::AddMonitoredFolder),
                Some(app_icons.get(Glyph::FolderPlus)),
                Tone::Primary,
            )
            .clicked
                && let Some(uri) = pick_folder(Some(text(language, Key::AddMusicFolder)))
            {
                app.add_music_folder_by_uri(&uri);
            }
        },
    );
    let _ = height;
    let inner_width = (width - CONTENT_PAD).max(280.0);
    frame
        .scroll_area("folders-scroll")
        .width(width)
        .flex(1.0)
        .padding_insets(Insets {
            top: 0.0,
            right: CONTENT_PAD,
            bottom: 0.0,
            left: 0.0,
        })
        .show(|frame| {
            frame
                .column()
                .width(inner_width)
                .gap(space::LG)
                .cross(Align::Stretch)
                .show(|frame| {
                    library_stats(app, frame, app_icons, inner_width, language);
                    folder_list(app, frame, app_icons, language);
                    scan_settings(app, frame, app_icons, language);
                    kit::card(frame, |frame| {
                        format_gallery(frame, app_icons, inner_width, language);
                    });
                });
        });
}

fn library_stats(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let p = palette();
    let stats = app.catalog_stats();
    let tiles = [
        (
            Glyph::Music,
            app.tracks().len(),
            text(language, Key::TracksInFolder),
        ),
        (Glyph::Album, stats.albums, text(language, Key::Albums)),
        (Glyph::Artist, stats.artists, text(language, Key::Artists)),
        (
            Glyph::Folder,
            app.library_roots().len(),
            text(language, Key::MusicFolders),
        ),
    ];
    let (columns, tile) = kit::columns_for(width, 150.0, space::MD, tiles.len());
    for chunk in tiles.chunks(columns) {
        frame.row().gap(space::MD).show(|frame| {
            for (glyph, count, label) in chunk {
                frame
                    .column()
                    .width(tile)
                    .gap(space::XS)
                    .padding(space::LG)
                    .bg(p.surface_control)
                    .corner_radii(radius::LG)
                    .show(|frame| {
                        kit::glyph(frame, app_icons.get(*glyph), icon_size::MD, p.accent_ink);
                        frame
                            .text(&count.to_string())
                            .size(type_scale::DISPLAY)
                            .weight(700.0)
                            .color(p.text)
                            .show();
                        kit::text(frame, label, type_scale::CAPTION, p.text_secondary);
                    });
            }
        });
    }
}

fn folder_list(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let p = palette();
    kit::card(frame, |frame| {
        frame
            .text(text(language, Key::MonitoredFolders))
            .size(type_scale::HEADLINE)
            .weight(650.0)
            .color(p.text)
            .show();
        monitored_folder_rows(app, frame, app_icons, language);
    });
}

/// Shared monitored-folder rows with Copy Path and Remove actions, used by both
/// `Settings → Library` and the standalone `Folders` view.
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
    let total = audio.len() + 1;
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
                            "m4a" => "AAC / ALAC",
                            "ogg" | "oga" => "Vorbis",
                            "wav" => "PCM",
                            "flac" => text(language, Key::LosslessAudio),
                            "aac" | "mp3" => text(language, Key::LossyAudio),
                            _ => text(language, Key::AudioFiles),
                        };
                        (ext, Glyph::Waveform, detail)
                    }
                    None => ("ttml", Glyph::Lyrics, text(language, Key::Lyrics)),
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

fn scan_settings(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let p = palette();
    kit::card(frame, |frame| {
        frame.row().gap(space::MD).items_center().show(|frame| {
            kit::glyph(
                frame,
                app_icons.get(Glyph::Refresh),
                icon_size::MD,
                p.text_secondary,
            );
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                kit::text_strong(
                    frame,
                    text(language, Key::ScanPolicy),
                    type_scale::BODY,
                    p.text,
                );
                frame
                    .text(text(language, Key::RescanLibraryHint))
                    .size(type_scale::CAPTION)
                    .color(p.text_secondary)
                    .wrap(true)
                    .max_width(420.0)
                    .show();
            });
            let labels = [
                text(language, Key::ScanPolicyStartup),
                text(language, Key::ScanPolicyManual),
            ];
            let mut index = match app.scan_policy() {
                ScanPolicy::Startup => 0,
                ScanPolicy::Manual => 1,
            };
            if kit::segmented(frame, "folders-scan-policy", &mut index, &labels) {
                app.set_scan_policy(if index == 1 {
                    ScanPolicy::Manual
                } else {
                    ScanPolicy::Startup
                });
            }
        });
    });
}
