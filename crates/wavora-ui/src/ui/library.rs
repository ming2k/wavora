use super::kit::{self, Tone};
use super::*;

const IMPORT_OVERLAY_ID: &str = "##library-import-popover";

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
    let total_tracks = if favorites_only {
        app.tracks().iter().filter(|track| track.favorite).count()
    } else {
        app.tracks().len()
    };
    let visible_len = app.visible_track_indices(favorites_only).len();
    let stats = app.catalog_stats();
    let subtitle = format!(
        "{} {}  ·  {} {}  ·  {} {}",
        visible_len,
        text(language, Key::TracksInFolder),
        stats.albums,
        text(language, Key::Albums),
        stats.artists,
        text(language, Key::Artists)
    );
    let title = if favorites_only {
        text(language, Key::Favorites)
    } else {
        text(language, Key::Songs)
    };
    let inline_search = width >= 600.0;
    let search_id = if favorites_only {
        "favorites-search"
    } else {
        "library-search"
    };
    let search_width = if inline_search {
        (width * 0.34)
            .clamp(196.0, 320.0)
            .min((width - 260.0).max(160.0))
    } else {
        (width - CONTENT_PAD).max(160.0)
    };
    let has_query = !search_buf.as_str().trim().is_empty();
    let match_badge = has_query.then(|| format!("{visible_len} / {total_tracks}"));
    let request_focus = kit::take_search_focus_request();

    let mut import_anchor: Option<Rect> = None;
    let mut import_clicked = false;
    let mut play_favorites = false;
    let mut search_changed = false;
    let mut search_focused = false;

    kit::page_header(frame, title, Some(&subtitle), |frame| {
        if !favorites_only && app.scanning {
            kit::chip(
                frame,
                text(language, Key::Scanning),
                Some(app_icons.get(Glyph::Refresh)),
                p.accent_ink,
                p.accent_soft,
            );
        }
        if inline_search {
            let search = kit::search_field(
                frame,
                search_id,
                search_buf,
                text(language, Key::SearchLibrary),
                text(language, Key::ClearSearch),
                app_icons.get(Glyph::Search),
                app_icons.get(Glyph::X),
                search_width,
                match_badge.as_deref(),
                request_focus,
            );
            search_changed = search.changed;
            search_focused = search.focused;
        }

        if favorites_only {
            if kit::button(
                frame,
                "favorites-play",
                text(language, Key::Play),
                Some(app_icons.get(Glyph::Play)),
                Tone::Primary,
            )
            .clicked
            {
                play_favorites = true;
            }
        } else {
            let trigger = kit::icon_button(
                frame,
                "library-import",
                text(language, Key::Import),
                app_icons.get(Glyph::Plus),
                control::MD,
                icon_size::MD,
                if frame.place_is_open(IMPORT_OVERLAY_ID) {
                    Tone::Active
                } else {
                    Tone::Filled
                },
            );
            import_anchor = Some(trigger.rect);
            import_clicked = trigger.clicked;
        }
    });

    if !inline_search {
        let search = kit::search_field(
            frame,
            search_id,
            search_buf,
            text(language, Key::SearchLibrary),
            text(language, Key::ClearSearch),
            app_icons.get(Glyph::Search),
            app_icons.get(Glyph::X),
            search_width,
            match_badge.as_deref(),
            request_focus,
        );
        search_changed = search.changed;
        search_focused = search.focused;
    }

    app.text_input_focused |= search_focused;
    if search_changed {
        app.set_search(search_buf.as_str());
    }
    if play_favorites {
        app.play_favorites();
    }
    if import_clicked {
        if frame.place_is_open(IMPORT_OVERLAY_ID) {
            frame.place_close(IMPORT_OVERLAY_ID);
        } else {
            frame.place_open(IMPORT_OVERLAY_ID);
        }
    }
    if let Some(anchor) = import_anchor
        && frame.place_is_open(IMPORT_OVERLAY_ID)
    {
        import_popover(app, frame, app_icons, anchor, language);
    }

    // Refresh the derived visible index cache after the search field so
    // keystrokes take effect in the same frame.
    app.visible_track_indices(favorites_only);
    if app.derived_visible(favorites_only).is_empty() {
        let empty_width = (width - 80.0).clamp(240.0, 440.0);
        if !search_buf.as_str().trim().is_empty() {
            kit::empty_state(
                frame,
                app_icons,
                Glyph::Search,
                text(language, Key::NoMatchingTracks),
                text(language, Key::NoMatchingTracksHint),
                empty_width,
            );
            frame
                .row()
                .padding_xy(space::XXL, 0.0)
                .gap(space::SM)
                .show(|frame| {
                    if kit::button(
                        frame,
                        "library-empty-clear-search",
                        text(language, Key::ClearSearch),
                        Some(app_icons.get(Glyph::X)),
                        Tone::Filled,
                    )
                    .clicked
                    {
                        search_buf.set("");
                        app.set_search("");
                    }
                });
        } else if favorites_only {
            kit::empty_state(
                frame,
                app_icons,
                Glyph::Heart,
                text(language, Key::Favorites),
                text(language, Key::EmptyFavorites),
                empty_width,
            );
        } else {
            kit::empty_state(
                frame,
                app_icons,
                Glyph::Music,
                text(language, Key::Songs),
                text(language, Key::EmptyLibrary),
                empty_width,
            );
            frame
                .row()
                .padding_xy(space::XXL, 0.0)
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
        }
        return;
    }

    //
    // Track table.
    //
    let columns = [
        TableColumn {
            title: text(language, Key::Title),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Artist),
            width: 220.0,
        },
        TableColumn {
            title: text(language, Key::Album),
            width: 230.0,
        },
        TableColumn {
            title: text(language, Key::Duration),
            width: 70.0,
        },
    ];
    let table_width = width.max(280.0);
    let reserved_height = if inline_search {
        76.0
    } else {
        76.0 + control::MD + space::LG
    };
    let table_height = (height - reserved_height).max(24.0);
    frame.size_next(table_width, table_height);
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
        &columns,
        visible.len(),
        TableOpts {
            row_height: 44.0,
            show_header: true,
            viewport_width: Some(table_width),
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
                2 => track.album.clone(),
                3 => format_duration(track.duration_ms),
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
