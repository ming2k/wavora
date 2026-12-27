use super::kit::{self, Tone};
use super::*;
use crate::ui_widgets::tokens::{search, track_table};

const IMPORT_OVERLAY_ID: &str = "##library-import-popover";

/// Summary text yields space to the search field. Keep the edit viewport
/// stationary as queries, result counts and scan status change.
fn track_summary(
    app: &mut App,
    frame: &mut Frame,
    favorites: bool,
    language: Language,
    width: f32,
) -> String {
    let total = if favorites {
        app.favorite_count()
    } else {
        app.tracks().len()
    };
    let unit = text(language, Key::Tracks(total));
    if !app.search.is_empty() {
        let matched = app.visible_track_indices(favorites).len();
        return format!("{matched} / {total} {unit}");
    }
    let tracks = format!("{total} {unit}");
    if favorites {
        return tracks;
    }
    let stats = app.catalog_stats();
    let full = format!(
        "{tracks}  ·  {} {}  ·  {} {}",
        stats.albums,
        text(language, Key::Albums(stats.albums)),
        stats.artists,
        text(language, Key::Artists(stats.artists))
    );
    if frame.measure_text(&full, type_scale::LABEL).width <= width {
        full
    } else {
        tracks
    }
}

pub(super) fn library(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    favorites_only: bool,
    width: f32,
    height: f32,
    language: Language,
    search_buf: &mut TextBuf,
) {
    let p = palette();
    let toolbar_width = (width - CONTENT_PAD).max(1.0);
    if favorites_only && app.favorite_count() == 0 {
        kit::fill(frame);
        kit::empty_state(
            frame,
            app_icons,
            Glyph::Heart,
            Some(text(language, Key::EmptyFavorites)),
            text(language, Key::EmptyFavoritesHint),
            (toolbar_width - space::XXL * 2.0).max(1.0),
        );
        frame
            .row()
            .padding(Insets {
                right: CONTENT_PAD,
                ..Insets::ZERO
            })
            .show(|frame| {
                kit::fill(frame);
                if kit::button(
                    frame,
                    "favorites-browse-songs",
                    text(language, Key::BrowseSongs),
                    Some(app_icons.get(Glyph::Music)),
                    Tone::Primary,
                )
                .clicked
                {
                    app.view = View::Library;
                }
                kit::fill(frame);
            });
        kit::fill(frame);
        return;
    }

    let available = (toolbar_width - control::SM - space::SM).max(1.0);
    let show_summary = available >= search::MIN_WIDTH + space::SM + search::SUMMARY_MIN;
    let search_width = if show_summary {
        (toolbar_width * 0.4).clamp(search::MIN_WIDTH, search::MAX_WIDTH)
    } else {
        available
    };
    let scanning = !favorites_only && app.scanning;
    let (search, action) = kit::toolbar(frame, |frame| {
        if show_summary {
            // Match the first column's text inset.
            let width = available - search_width - space::SM - space::MD;
            let summary = if scanning {
                text(language, Key::Scanning).to_owned()
            } else {
                track_summary(app, frame, favorites_only, language, width)
            };
            frame
                .row()
                .flex(1.0)
                .padding(Insets {
                    left: space::MD,
                    ..Insets::ZERO
                })
                .items_center()
                .show(|frame| {
                    frame
                        .text(&summary)
                        .size(type_scale::LABEL)
                        .flex(1.0)
                        .ellipsis()
                        .color(if scanning {
                            p.accent_ink
                        } else {
                            p.text_secondary
                        })
                        .show();
                });
        }
        let hint = if favorites_only {
            Key::SearchFavorites
        } else if scanning && !show_summary {
            Key::Scanning
        } else {
            Key::SearchLibrary
        };
        let search = kit::search_field(
            frame,
            if favorites_only {
                "favorites-search"
            } else {
                "library-search"
            },
            search_buf,
            text(language, hint),
            text(language, Key::ClearSearch),
            app_icons,
            search_width,
        );
        let (id, label, glyph, tone) = if favorites_only {
            ("favorites-play", Key::Play, Glyph::Play, Tone::Primary)
        } else {
            let tone = if frame.place_is_open(IMPORT_OVERLAY_ID) {
                Tone::Active
            } else {
                Tone::Filled
            };
            ("library-import", Key::Import, Glyph::Plus, tone)
        };
        let action = kit::icon_button(
            frame,
            id,
            text(language, label),
            app_icons.get(glyph),
            control::SM,
            icon_size::MD,
            tone,
        );
        (search, action)
    });

    app.text_input_focused |= search.focused;
    if search.changed {
        app.set_search(search_buf.as_str());
        // The summary precedes the editor in layout order.
        kit::mark_animation_pending();
    }
    if favorites_only {
        if action.clicked {
            app.play_favorites();
        }
    } else {
        if action.clicked {
            frame.place_toggle(IMPORT_OVERLAY_ID);
        }
        if frame.place_is_open(IMPORT_OVERLAY_ID) {
            import_popover(app, frame, app_icons, action.rect, language);
        }
    }

    // Refresh the derived visible index cache after the search field so
    // keystrokes take effect in the same frame.
    app.visible_track_indices(favorites_only);
    if app.derived_visible(favorites_only).is_empty() {
        let empty_width = (width - 80.0).clamp(240.0, 440.0);
        if app.search.is_empty() {
            kit::empty_state(
                frame,
                app_icons,
                Glyph::Music,
                None,
                text(language, Key::EmptyLibrary),
                empty_width,
            );
            frame
                .wrap()
                .row_gap(space::SM)
                .padding(Insets {
                    right: CONTENT_PAD,
                    ..Insets::ZERO
                })
                .gap(space::SM)
                .show(|frame| {
                    if kit::button(
                        frame,
                        "library-empty-add-folder",
                        text(language, Key::AddMonitoredFolder),
                        Some(app_icons.get(Glyph::FolderPlus)),
                        Tone::Primary,
                    )
                    .clicked
                        && let Some(uri) =
                            optics_window::pick_folder(Some(text(language, Key::AddFolder)))
                    {
                        app.add_music_folder_by_uri(&uri);
                    }
                    if kit::button(
                        frame,
                        "library-empty-add-files",
                        text(language, Key::AddFile),
                        Some(app_icons.get(Glyph::Music)),
                        Tone::Filled,
                    )
                    .clicked
                        && let Ok(uris) =
                            optics_window::pick_files(Some(text(language, Key::AddFile)))
                    {
                        for uri in uris {
                            app.add_music_file_by_uri(&uri);
                        }
                    }
                });
        } else {
            kit::empty_state(
                frame,
                app_icons,
                Glyph::Search,
                Some(text(language, Key::NoMatchingTracks)),
                text(language, Key::NoMatchingTracksHint),
                empty_width,
            );
        }
        return;
    }

    // Share the row equally between visible text columns after reserving time.
    let show_album = width >= track_table::ALBUM_MIN_WIDTH;
    let title = TableColumn {
        title: text(language, Key::Title),
        width: 0.0,
    };
    let artist = TableColumn {
        title: text(language, Key::Artist),
        width: 0.0,
    };
    let album = TableColumn {
        title: text(language, Key::Album),
        width: 0.0,
    };
    let time = TableColumn {
        title: text(language, Key::Duration),
        width: track_table::DURATION,
    };
    let columns: &[_] = if show_album {
        &[title, artist, album, time]
    } else {
        &[title, artist, time]
    };
    let table_height = (height - control::SM - space::SM).max(1.0);
    frame.size_next(width, table_height);
    // Borrow `tracks` and `visible` by shared reference for the table callbacks
    // only (keeping `app` free to be mutably borrowed again for row activation/menu).
    let tracks: &[Track] = app.tracks();
    let visible: &[usize] = app.derived_visible(favorites_only);
    let result = table(
        frame,
        if favorites_only {
            "favorites-table"
        } else {
            "library-table"
        },
        columns,
        visible.len(),
        TableOpts {
            row_height: 44.0,
            show_header: true,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| visible.get(row).copied() == app.current_index,
        |row, column| {
            let Some(track) = visible.get(row).and_then(|index| tracks.get(*index)) else {
                return String::new();
            };
            match column {
                0 => track.title.clone(),
                1 => track.artist.clone(),
                2 if show_album => track.album.clone(),
                2 | 3 => format_duration(track.duration_ms),
                _ => String::new(),
            }
        },
    );
    // Resolve both interactions before touching `app`: the table callbacks
    // borrow `tracks`/`visible` for the rest of this scope, and the menu
    // needs the same row's track id, so the id is read first and the
    // mutations happen after the shared borrows end.
    let activated = result
        .clicked
        .then_some(result.selected)
        .flatten()
        .and_then(|row| visible.get(row).copied());
    let context = result.context_row.and_then(|(row, anchor)| {
        visible
            .get(row)
            .and_then(|index| tracks.get(*index))
            .map(|track| (track.id, anchor))
    });
    if let Some(index) = activated {
        app.click_library_table_row(index, favorites_only);
    }
    if let Some((track_id, anchor)) = context {
        crate::ui::menu_ui::open_track_row_menu(app, frame, track_id, anchor);
    }
}

/// Anchored `Band::Popup` menu on the Songs header for importing individual
/// audio files or jumping to Settings → Library to manage watched folders.
fn import_popover(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    anchor: Rect,
    language: Language,
) {
    const MIN_CARD_WIDTH: f32 = 196.0;
    const ROW_HEIGHT: f32 = 34.0;

    let p = palette();
    let add_files_label = text(language, Key::AddAudioFiles);
    let manage_folders_label = text(language, Key::ManageFolders);
    let max_text_w = frame
        .measure_text(add_files_label, type_scale::BODY)
        .width
        .max(
            frame
                .measure_text(manage_folders_label, type_scale::BODY)
                .width,
        );
    let card_width = (max_text_w + icon_size::SM + space::SM * 5.0 + 8.0).max(MIN_CARD_WIDTH);
    let inner_width = card_width - space::SM * 2.0;

    let mut pick_audio_files = false;
    let mut open_library_settings = false;

    frame.place(
        IMPORT_OVERLAY_ID,
        &PlaceOpts {
            anchor_align: Align::End,
            layout: LayoutOpts {
                gap: 2.0,
                padding: Insets::all(space::SM),
                cross: Align::Stretch,
                bg: p.surface_raised,
                corner_radii: radius::LG.into(),
                shadow: p.elevation_popover(),
                min_width: card_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::anchored(anchor)
        },
        |frame| {
            let items = [
                ("library-import-files", Glyph::Music, add_files_label, 0u8),
                (
                    "library-import-folders",
                    Glyph::Folder,
                    manage_folders_label,
                    1u8,
                ),
            ];
            for (id, glyph, label, action) in items {
                let motion = frame.motion(id);
                let bg = Color::TRANSPARENT
                    .lerp(p.hover, motion.hover_t)
                    .lerp(p.pressed, motion.active_t);
                let icon_color = p.text_secondary.lerp(p.text, motion.hover_t);
                let (response, ()) = frame
                    .row()
                    .id_label(id, label)
                    .width(inner_width)
                    .height(ROW_HEIGHT)
                    .gap(space::SM)
                    .padding_xy(space::SM, 0.0)
                    .items_center()
                    .bg(bg)
                    .corner_radii(radius::MD)
                    .show(|frame| {
                        kit::glyph(frame, app_icons.get(glyph), icon_size::SM, icon_color);
                        frame
                            .text(label)
                            .size(type_scale::BODY)
                            .color(p.text)
                            .flex(1.0)
                            .ellipsis()
                            .show();
                    });
                if response.clicked {
                    if action == 0 {
                        pick_audio_files = true;
                    } else {
                        open_library_settings = true;
                    }
                }
            }
        },
    );

    if pick_audio_files {
        frame.place_close(IMPORT_OVERLAY_ID);
        if let Ok(uris) = optics_window::pick_files(Some(text(language, Key::AddFile))) {
            for uri in uris {
                app.add_music_file_by_uri(&uri);
            }
        }
    } else if open_library_settings {
        frame.place_close(IMPORT_OVERLAY_ID);
        app.set_settings_category(SettingsCategory::Library);
        app.view = View::Settings;
    }
}
