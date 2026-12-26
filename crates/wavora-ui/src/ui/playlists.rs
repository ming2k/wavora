//! Playlists: the cover gallery and one playlist's tracks.

use super::kit::{self, Tone};
use super::*;
use crate::ui_widgets::tokens::playlist;

pub(super) fn playlists(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    playlist_name_buf: &mut TextBuf,
) {
    if app.playlist_detail_open() {
        playlist_detail(app, frame, app_icons, width, height, language, galleries);
    } else {
        playlist_collection(
            app,
            frame,
            app_icons,
            width,
            height,
            language,
            galleries,
            playlist_name_buf,
        );
    }
}

fn playlist_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    playlist_name_buf: &mut TextBuf,
) {
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let trigger = kit::toolbar(frame, |frame| {
        kit::fill(frame);
        kit::button_sm(
            frame,
            "playlist-new",
            text(language, Key::DefaultPlaylistName),
            Some(app_icons.get(Glyph::Plus)),
            Tone::Primary,
        )
    });

    let viewport = (height - control::SM - space::LG).max(1.0);
    if app.playlists().is_empty() {
        drop(galleries.playlist_covers(app, std::iter::empty()));
        frame
            .column()
            .width(grid_width)
            .height(viewport)
            .cross(Align::Center)
            .gap(space::LG)
            .show(|frame| {
                kit::fill(frame);
                let size = (viewport * 0.45)
                    .min(grid_width * 0.55)
                    .min(playlist::SLEEVE_MAX);
                sleeve(frame, app_icons, None, "", size);
                frame
                    .text(text(language, Key::NoPlaylists))
                    .size(type_scale::BODY)
                    .color(palette().text_secondary)
                    .wrap(true)
                    .show();
                kit::fill(frame);
            });
    } else {
        playlist_grid(app, frame, app_icons, width, viewport, galleries);
    }
    name_editor(app, frame, language, trigger, playlist_name_buf, grid_width);
}

fn name_editor(
    app: &mut App,
    frame: &mut Frame,
    language: Language,
    trigger: Response,
    name: &mut TextBuf,
    width: f32,
) {
    const EDITOR: &str = "playlist-name-editor";
    const FIELD: &str = "playlist-name";
    if app.lyrics_sheet_visible() {
        frame.place_close(EDITOR);
        return;
    }
    if trigger.clicked {
        frame.place_toggle(EDITOR);
    }
    if !frame.place_is_open(EDITOR) {
        return;
    }
    let p = palette();
    let mut submitted = false;
    frame.place(
        EDITOR,
        &PlaceOpts {
            anchor_align: Align::End,
            layout: LayoutOpts {
                padding: Insets::all(space::MD),
                bg: p.surface_raised,
                corner_radii: radius::LG.into(),
                shadow: p.elevation_popover(),
                ..LayoutOpts::default()
            },
            ..PlaceOpts::anchored(trigger.rect)
        },
        |frame| {
            frame
                .row()
                .width((width.min(playlist::EDITOR_MAX) - space::MD * 2.0).max(1.0))
                .gap(space::SM)
                .items_center()
                .show(|frame| {
                    if trigger.clicked {
                        frame.focus(FIELD);
                    }
                    frame.flex(1.0);
                    let field = frame
                        .field(FIELD, name)
                        .placeholder(text(language, Key::NewPlaylist))
                        .select_all_on_focus(true)
                        .submit_on_enter(true)
                        .show();
                    app.text_input_focused |= field.focused;
                    let valid = !name.as_str().trim().is_empty();
                    let submit = kit::button_sm(
                        frame,
                        "playlist-create",
                        text(language, Key::CreatePlaylist),
                        None,
                        if valid { Tone::Primary } else { Tone::Ghost },
                    );
                    submitted = valid && (submit.clicked || field.submitted);
                });
        },
    );
    if submitted && app.create_playlist(&name.as_str()) {
        name.set("");
        frame.place_close(EDITOR);
    }
}

const RECORD_WIDTH_RATIO: f32 = 1.36;

fn monogram(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or_default();
    let mut letters = first.chars();
    let initial = letters.next();
    let second = words
        .next()
        .and_then(|word| word.chars().next())
        .or_else(|| letters.next());
    initial
        .into_iter()
        .chain(second)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A sleeve and the record peeking out from its right edge form one
/// non-interactive illustration. Only the enclosing card receives clicks.
fn sleeve(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    name: &str,
    size: f32,
) {
    let p = palette();
    let width = size * RECORD_WIDTH_RATIO;
    frame.stack().width(width).height(size).show(|frame| {
        for (scale, color) in [
            (0.96, p.canvas),
            (0.88, p.surface_control),
            (0.84, p.canvas),
            (0.68, p.surface_control),
            (0.64, p.canvas),
            (0.36, p.accent),
        ] {
            let diameter = size * scale;
            frame
                .row()
                .width(width)
                .height(size)
                .items_center()
                .padding(Insets {
                    left: width - size.midpoint(diameter),
                    ..Insets::ZERO
                })
                .show(|frame| {
                    frame
                        .column()
                        .width(diameter)
                        .height(diameter)
                        .corner_radii(radius::PILL)
                        .bg(color)
                        .show(|_| {});
                });
        }
        if texture.is_some() {
            kit::artwork(frame, icons, texture, size, radius::MD, Glyph::Playlist);
        } else {
            frame
                .column()
                .width(size)
                .height(size)
                .cross(Align::Center)
                .bg(p.surface_selected.lerp(p.accent, 0.24))
                .corner_radii(radius::MD)
                .show(|frame| {
                    kit::fill(frame);
                    if name.is_empty() {
                        kit::glyph(frame, icons.get(Glyph::Playlist), size * 0.36, p.text);
                    } else {
                        let initials = monogram(name);
                        frame
                            .text(&initials)
                            .size(size * 0.3)
                            .weight(750.0)
                            .color(p.text)
                            .show();
                    }
                    kit::fill(frame);
                });
        }
    });
}

fn playlist_card(
    frame: &mut Frame,
    icons: &Icons,
    id: &str,
    name: &str,
    texture: Option<ArtworkTexture>,
    width: f32,
    size: f32,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let bg = p
        .surface_card
        .lerp(p.surface_selected, motion.hover_t)
        .lerp(p.pressed, motion.active_t);
    frame
        .column()
        .id_label(id, name)
        .width(width)
        .padding(space::LG)
        .gap(space::LG)
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::XL)
        .show(|frame| {
            sleeve(frame, icons, texture, name, size);
            frame
                .row()
                .width(width - space::LG * 2.0)
                .height(control::XS)
                .items_center()
                .gap(space::SM)
                .show(|frame| {
                    frame
                        .text(name)
                        .size(type_scale::TITLE)
                        .weight(650.0)
                        .color(p.text)
                        .flex(1.0)
                        .ellipsis()
                        .show();
                    kit::glyph(
                        frame,
                        icons.get(Glyph::ChevronRight),
                        icon_size::MD,
                        p.text_secondary,
                    );
                });
        })
        .0
}

type PlaylistAction = (&'static str, Glyph, Key, fn(&mut App));

fn playlist_detail(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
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
    let header_width = (width - CONTENT_PAD).max(1.0);
    let show_cover = header_width >= playlist::DETAIL_COVER_MIN_WIDTH;
    let cover = if header_width >= crate::ui_widgets::tokens::track_table::ALBUM_MIN_WIDTH {
        playlist::DETAIL_COVER
    } else {
        playlist::DETAIL_COVER_COMPACT
    };
    let playlist_artwork =
        galleries.playlist_covers(app, show_cover.then_some(playlist_id).into_iter());
    let mut go_back = false;
    let mut play_first = false;
    frame
        .row()
        .width(header_width)
        .gap(space::XXL)
        .items_center()
        .show(|frame| {
            if show_cover {
                kit::artwork(
                    frame,
                    app_icons,
                    playlist_artwork.texture(playlist_id),
                    cover,
                    radius::LG,
                    Glyph::Playlist,
                );
            }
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
                    &format!("{track_count} {}", text(language, Key::Tracks(track_count))),
                    type_scale::LABEL,
                    p.text_secondary,
                );
                frame.row().gap(space::XS).items_center().show(|frame| {
                    if track_count > 0
                        && kit::icon_button(
                            frame,
                            "playlist-play",
                            text(language, Key::Play),
                            app_icons.get(Glyph::Play),
                            control::SM,
                            icon_size::MD,
                            Tone::Primary,
                        )
                        .clicked
                    {
                        play_first = true;
                    }
                    let actions: [PlaylistAction; 5] = [
                        (
                            "playlist-add-current",
                            Glyph::Plus,
                            Key::AddCurrentTrack,
                            App::add_current_to_selected_playlist,
                        ),
                        (
                            "playlist-remove",
                            Glyph::X,
                            Key::RemoveFromPlaylist,
                            App::remove_selected_playlist_entry,
                        ),
                        ("playlist-up", Glyph::ArrowUp, Key::MoveUp, |app| {
                            app.move_selected_playlist_entry(-1);
                        }),
                        ("playlist-down", Glyph::ArrowDown, Key::MoveDown, |app| {
                            app.move_selected_playlist_entry(1);
                        }),
                        (
                            "playlist-delete",
                            Glyph::Trash,
                            Key::DeletePlaylist,
                            App::delete_selected_playlist,
                        ),
                    ];
                    for (id, glyph, key, action) in actions {
                        if kit::icon_button(
                            frame,
                            id,
                            text(language, key),
                            app_icons.get(glyph),
                            control::SM,
                            icon_size::MD,
                            Tone::Filled,
                        )
                        .clicked
                        {
                            action(app);
                        }
                    }
                });
            });
        });
    if go_back {
        app.close_playlist_detail();
        return;
    }
    if !app.playlist_detail_open() {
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
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Duration),
            width: crate::ui_widgets::tokens::track_table::DURATION,
        },
    ];
    let table_height = (height - playlist::DETAIL_COVER - space::LG).max(control::XS);
    let selected = app.selected_playlist_row();
    let tracks = app.selected_playlist_tracks();
    frame.size_next(width, table_height);
    let result = table(
        frame,
        "playlist-table",
        &columns,
        tracks.len(),
        TableOpts {
            row_height: playlist::ROW_HEIGHT,
            show_header: true,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| selected == Some(row),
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
    if let Some(row) = activated {
        app.click_playlist_table_row(row);
    }
    if let Some((row, anchor)) = result.context_row
        && app.open_playlist_row_menu(row, (anchor.x, anchor.y, anchor.w, anchor.h))
    {
        frame.place_open(compose::TRACK_MENU_ID);
    }
}

fn playlist_grid(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    viewport_height: f32,
    galleries: Galleries<'_>,
) {
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let card_count = app.playlists().len();
    let (columns, card) = kit::columns_for(
        grid_width,
        playlist::CARD_MIN,
        space::LG,
        card_count.clamp(2, 8),
    );
    let size = ((card - space::LG * 2.0) / RECORD_WIDTH_RATIO).clamp(1.0, playlist::SLEEVE_MAX);
    let row_height = size + space::LG * 3.0 + control::XS;
    let row_step = row_height + space::LG;
    let total_rows = card_count.div_ceil(columns);
    let scroll_y = frame
        .scroll_offset("playlist-cover-gallery")
        .map_or(0.0, |(_, y)| y)
        .clamp(
            0.0,
            (total_rows as f32 * row_step - space::LG - viewport_height).max(0.0),
        );
    let first_row = (scroll_y / row_step).floor() as usize;
    let visible_rows = (viewport_height.max(row_step) / row_step).ceil() as usize;
    let start_row = first_row.saturating_sub(1).min(total_rows);
    let end_row = (first_row + visible_rows + 1).min(total_rows);
    let visible = &app.playlists()[start_row * columns..(end_row * columns).min(card_count)];
    let playlist_artwork = galleries.playlist_covers(app, visible.iter().map(|list| list.id));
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
                .gap(space::LG)
                .cross(Align::Stretch)
                .show(|frame| {
                    if start_row > 0 {
                        frame.spacer(start_row as f32 * row_step - space::LG);
                    }
                    for row in visible.chunks(columns) {
                        frame.row().height(row_height).gap(space::LG).show(|frame| {
                            for playlist in row {
                                let id = format!("playlist-card-{}", playlist.id);
                                if playlist_card(
                                    frame,
                                    app_icons,
                                    &id,
                                    &playlist.name,
                                    playlist_artwork.texture(playlist.id),
                                    card,
                                    size,
                                )
                                .clicked
                                {
                                    open_action = Some(playlist.id);
                                }
                            }
                        });
                    }
                    if end_row < total_rows {
                        frame.spacer((total_rows - end_row) as f32 * row_step - space::LG);
                    }
                });
        });
    if let Some(playlist_id) = open_action {
        app.open_playlist(playlist_id);
    }
}
