//! Playlists: the collection (cover grid or list) and one playlist's tracks.

use super::kit::{self, Tone};
use super::shared::ellipsize;
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn playlists(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
    playlist_name_buf: &mut TextBuf,
) {
    if app.playlist_detail_open() && app.selected_playlist().is_some() {
        playlist_detail(
            app,
            frame,
            app_icons,
            width,
            height,
            language,
            playlist_artwork,
        );
    } else {
        playlist_collection(
            app,
            frame,
            app_icons,
            width,
            height,
            language,
            playlist_artwork,
            playlist_name_buf,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn playlist_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
    playlist_name_buf: &mut TextBuf,
) {
    let p = palette();
    let display = app.playlist_display();
    let mut requested_display = None;
    let subtitle = format!(
        "{} {}",
        app.playlists().len(),
        text(language, Key::Playlists)
    );
    kit::page_header(
        frame,
        text(language, Key::Playlists),
        Some(&subtitle),
        |frame| {
            for (mode, glyph, label) in [
                (
                    PlaylistDisplay::Covers,
                    Glyph::Grid,
                    text(language, Key::CoverView),
                ),
                (
                    PlaylistDisplay::List,
                    Glyph::List,
                    text(language, Key::ListView),
                ),
            ] {
                let id = format!("playlist-display-{mode:?}");
                if kit::icon_button(
                    frame,
                    &id,
                    label,
                    app_icons.get(glyph),
                    control::SM,
                    icon_size::MD,
                    if display == mode {
                        Tone::Active
                    } else {
                        Tone::Ghost
                    },
                )
                .clicked
                {
                    requested_display = Some(mode);
                }
            }
        },
    );
    if let Some(requested_display) = requested_display {
        app.set_playlist_display(requested_display);
    }

    // New playlist: a recessed pill field with a create button.
    let content_width = (width - CONTENT_PAD).max(1.0);
    let well_id = "playlist-new-well";
    let well_motion = frame.motion(well_id);
    let well_focused = kit::is_input_focused(well_id);
    let focus_t = frame.approach(
        "##playlist-new-well-focus-t",
        if well_focused { 1.0 } else { 0.0 },
        16.0,
    );
    let well_bg = kit::recessed_well_bg(focus_t, well_motion.hover_t);
    let icon_color = p.text_secondary.lerp(p.accent_ink, focus_t);
    let mut now_focused = false;
    let (_well_response, ()) = frame
        .row()
        .id(well_id)
        .width(content_width)
        .height(control::MD)
        .gap(space::SM)
        .padding_xy(space::MD, space::XS)
        .items_center()
        .bg(well_bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            kit::glyph(frame, app_icons.get(Glyph::Plus), icon_size::SM, icon_color);
            let field_theme = frame
                .theme()
                .with_surface_sunken(Color::TRANSPARENT)
                .with_hover(Color::TRANSPARENT);
            let response = with_theme(frame, field_theme, |frame| {
                frame.flex(1.0);
                frame
                    .field(text(language, Key::NewPlaylist), playlist_name_buf)
                    .placeholder(text(language, Key::NewPlaylist))
                    .select_all_on_focus(true)
                    .accept_tab(true)
                    .submit_on_enter(true)
                    .show()
            });
            now_focused = response.focused;
            app.text_input_focused |= response.focused;
            let create = kit::button(
                frame,
                "playlist-create",
                text(language, Key::CreatePlaylist),
                None,
                Tone::Primary,
            )
            .clicked
                || response.submitted;
            if create {
                app.set_playlist_name(playlist_name_buf.as_str());
                app.create_playlist();
                playlist_name_buf.set("");
            }
        });
    kit::track_input_focus(well_id, now_focused);

    if app.playlists().is_empty() {
        kit::empty_state(
            frame,
            app_icons,
            Glyph::Playlist,
            text(language, Key::Playlists),
            text(language, Key::NoPlaylists),
            (width - 80.0).clamp(240.0, 420.0),
        );
        return;
    }

    let collection_height = (height - 136.0).max(24.0);
    match app.playlist_display() {
        PlaylistDisplay::List => {
            playlist_list_collection(
                app,
                frame,
                app_icons,
                width,
                collection_height,
                playlist_artwork,
            );
        }
        PlaylistDisplay::Covers => {
            playlist_cover_collection(
                app,
                frame,
                app_icons,
                width,
                collection_height,
                playlist_artwork,
            );
        }
    }
}

pub(super) fn playlist_list_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
) {
    const ROW_HEIGHT: f32 = 52.0;
    const ROW_GAP: f32 = space::XXS;
    const ROW_STEP: f32 = ROW_HEIGHT + ROW_GAP;
    const OVERSCAN: usize = 3;

    let mut open_action = None;
    let playlist_count = app.playlists().len();
    let scroll_y = frame
        .scroll_offset("playlist-list-collection")
        .map_or(0.0, |(_, y)| y)
        .max(0.0);
    let first_visible = (scroll_y / ROW_STEP).floor() as usize;
    let visible_rows = (height.max(ROW_STEP) / ROW_STEP).ceil() as usize;
    let start_row = first_visible.saturating_sub(OVERSCAN).min(playlist_count);
    let end_row = (first_visible + visible_rows + OVERSCAN).min(playlist_count);

    let list_width = (width - CONTENT_PAD).max(1.0);
    frame
        .scroll_area("playlist-list-collection")
        .width(width)
        .height(height)
        .padding_insets(Insets {
            top: 0.0,
            right: CONTENT_PAD,
            bottom: 0.0,
            left: 0.0,
        })
        .show(|frame| {
            frame
                .column()
                .width(list_width)
                .gap(ROW_GAP)
                .cross(Align::Stretch)
                .show(|frame| {
                    if start_row > 0 {
                        frame.spacer(start_row as f32 * ROW_STEP - ROW_GAP);
                    }
                    for index in start_row..end_row {
                        let Some(playlist) = app.playlists().get(index) else {
                            continue;
                        };
                        let id = format!("playlist-row-{}", playlist.id);
                        if kit::media_row(
                            frame,
                            &id,
                            app_icons,
                            playlist_artwork.texture(playlist.id),
                            Glyph::Playlist,
                            &ellipsize(&playlist.name, 80),
                            None,
                            false,
                        )
                        .clicked
                        {
                            open_action = Some(playlist.id);
                        }
                    }
                    if end_row < playlist_count {
                        frame.spacer((playlist_count - end_row) as f32 * ROW_STEP - ROW_GAP);
                    }
                });
        });
    if let Some(playlist_id) = open_action {
        app.open_playlist(playlist_id);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn playlist_detail(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
) {
    let p = palette();
    let Some((playlist_id, playlist_name)) = app
        .selected_playlist()
        .map(|playlist| (playlist.id, playlist.name.clone()))
    else {
        app.close_playlist_detail();
        return;
    };
    let track_count = app.selected_playlist_tracks().len();
    let cover = if width >= 640.0 { 152.0 } else { 104.0 };
    let header_width = (width - CONTENT_PAD).max(1.0);
    let mut go_back = false;
    let mut play_first = false;
    frame
        .row()
        .width(header_width)
        .gap(space::XXL)
        .items_center()
        .show(|frame| {
            kit::artwork(
                frame,
                app_icons,
                playlist_artwork.texture(playlist_id),
                cover,
                radius::LG,
                Glyph::Playlist,
            );
            frame.column().flex(1.0).gap(space::SM).show(|frame| {
                frame.row().items_center().show(|frame| {
                    if kit::button(
                        frame,
                        "playlist-back",
                        text(language, Key::Playlists),
                        Some(app_icons.get(Glyph::ChevronLeft)),
                        Tone::Ghost,
                    )
                    .clicked
                    {
                        go_back = true;
                    }
                });
                frame
                    .text(&playlist_name)
                    .size(type_scale::DISPLAY)
                    .weight(700.0)
                    .color(p.text)
                    .ellipsis()
                    .show();
                kit::text(
                    frame,
                    &format!("{track_count} {}", text(language, Key::TracksInFolder)),
                    type_scale::LABEL,
                    p.text_secondary,
                );
                frame.row().gap(space::XS).items_center().show(|frame| {
                    if track_count > 0
                        && kit::button(
                            frame,
                            "playlist-play",
                            text(language, Key::Play),
                            Some(app_icons.get(Glyph::Play)),
                            Tone::Primary,
                        )
                        .clicked
                    {
                        play_first = true;
                    }
                    let actions: [(&str, Glyph, &str); 5] = [
                        (
                            "playlist-add-current",
                            Glyph::Plus,
                            text(language, Key::AddCurrentTrack),
                        ),
                        (
                            "playlist-remove",
                            Glyph::X,
                            text(language, Key::RemoveFromPlaylist),
                        ),
                        ("playlist-up", Glyph::ArrowUp, text(language, Key::MoveUp)),
                        (
                            "playlist-down",
                            Glyph::ArrowDown,
                            text(language, Key::MoveDown),
                        ),
                        (
                            "playlist-delete",
                            Glyph::Trash,
                            text(language, Key::DeletePlaylist),
                        ),
                    ];
                    for (id, glyph, label) in actions {
                        if kit::icon_button(
                            frame,
                            id,
                            label,
                            app_icons.get(glyph),
                            36.0,
                            icon_size::MD,
                            Tone::Filled,
                        )
                        .clicked
                        {
                            match id {
                                "playlist-add-current" => app.add_current_to_selected_playlist(),
                                "playlist-remove" => app.remove_selected_playlist_entry(),
                                "playlist-up" => app.move_selected_playlist_entry(-1),
                                "playlist-down" => app.move_selected_playlist_entry(1),
                                _ => app.delete_selected_playlist(),
                            }
                        }
                    }
                });
            });
        });
    if go_back {
        app.close_playlist_detail();
        return;
    }
    if play_first {
        app.play_selected_playlist_row(0);
    }

    let columns = [
        TableColumn {
            title: text(language, Key::Title),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Artist),
            width: if width >= 720.0 { 220.0 } else { 140.0 },
        },
        TableColumn {
            title: text(language, Key::Duration),
            width: 64.0,
        },
    ];
    let table_height = (height - cover - 48.0).max(24.0);
    let tracks = app.selected_playlist_tracks();
    frame.size_next(width, table_height);
    let result = table(
        frame,
        "playlist-table",
        &columns,
        tracks.len(),
        TableOpts {
            row_height: 44.0,
            show_header: true,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| app.selected_playlist_row == Some(row),
        |row, column| {
            let Some(track) = tracks.get(row) else {
                return String::new();
            };
            match column {
                0 if track.available => track.title.clone(),
                0 => format!("{} · {}", track.title, text(language, Key::MissingTrack)),
                1 => track.artist.clone(),
                2 => format_duration(track.duration_ms),
                _ => String::new(),
            }
        },
    );
    let activated = result.clicked.then_some(result.selected).flatten();
    let context = result
        .context_row
        .and_then(|(row, anchor)| tracks.get(row).map(|track| (track.id, anchor)));
    if let Some(row) = activated {
        app.click_playlist_table_row(row);
    }
    if let Some((track_id, anchor)) = context {
        crate::ui::menu_ui::open_track_row_menu(app, frame, track_id, anchor);
    }
}

pub(super) fn playlist_cover_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    viewport_height: f32,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
) {
    let grid_width = (width - CONTENT_PAD).max(160.0);
    let (columns, card) = kit::columns_for(grid_width, 168.0, space::SM, 8);
    let row_height = card + 40.0 + space::SM;
    let row_step = row_height + space::SM;
    let card_count = app.playlists().len();
    let total_rows = card_count.div_ceil(columns);
    let scroll_y = frame
        .scroll_offset("playlist-cover-gallery")
        .map_or(0.0, |(_, y)| y)
        .max(0.0);
    let first_row = (scroll_y / row_step).floor() as usize;
    let visible_rows = (viewport_height.max(row_step) / row_step).ceil() as usize;
    let start_row = first_row.saturating_sub(1).min(total_rows);
    let end_row = (first_row + visible_rows + 1).min(total_rows);
    let mut open_action = None;

    frame
        .scroll_area("playlist-cover-gallery")
        .width(width)
        .height(viewport_height)
        .padding_insets(Insets {
            top: 0.0,
            right: CONTENT_PAD,
            bottom: 0.0,
            left: 0.0,
        })
        .show(|frame| {
            frame
                .column()
                .width(grid_width)
                .gap(space::SM)
                .cross(Align::Stretch)
                .show(|frame| {
                    if start_row > 0 {
                        frame.spacer(start_row as f32 * row_step - space::SM);
                    }
                    for grid_row in start_row..end_row {
                        frame.row().height(row_height).gap(space::SM).show(|frame| {
                            for playlist in app
                                .playlists()
                                .iter()
                                .skip(grid_row * columns)
                                .take(columns)
                            {
                                let id = format!("playlist-card-{}", playlist.id);
                                if kit::cover_card(
                                    frame,
                                    &id,
                                    app_icons,
                                    playlist_artwork.texture(playlist.id),
                                    Glyph::Playlist,
                                    &playlist.name,
                                    "",
                                    card,
                                )
                                .clicked
                                {
                                    open_action = Some(playlist.id);
                                }
                            }
                        });
                    }
                    if end_row < total_rows {
                        frame.spacer((total_rows - end_row) as f32 * row_step - space::SM);
                    }
                });
        });
    if let Some(playlist_id) = open_action {
        app.open_playlist(playlist_id);
    }
}
