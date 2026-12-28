//! Albums: a virtualized cover grid, and one album's tracks.

use super::kit::{self, Tone};
use super::*;
use crate::ui_widgets::tokens::{album, search, track_table};

const CARD_MIN: f32 = 168.0;
const CARD_MAX_COLUMNS: usize = 8;
const GRID_SCROLL_ID: &str = "albums-grid";

pub(super) fn album_artist(album: &wavora_app::AlbumSummary, language: Language) -> &str {
    if album.various_artists {
        text(language, Key::VariousArtists)
    } else if album.artist.is_empty() {
        text(language, Key::UnknownArtist)
    } else {
        &album.artist
    }
}

pub(super) fn albums(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    search_buf: &mut TextBuf,
) {
    app.albums();
    if let Some(key) = app.selected_album().map(|album| album.key.clone()) {
        album_detail(
            app, frame, app_icons, &key, width, height, language, galleries,
        );
        return;
    }
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let show_summary = grid_width >= search::MIN_WIDTH + space::SM + search::SUMMARY_MIN;
    let search_width = if show_summary {
        (grid_width * 0.4).clamp(search::MIN_WIDTH, search::MAX_WIDTH)
    } else {
        grid_width
    };
    let search = kit::toolbar(frame, |frame| {
        if show_summary {
            let (albums, matches) = app.filtered_albums(&search_buf.as_str());
            let total = albums.len();
            let unit = text(language, Key::Albums(total));
            let width = grid_width - search_width - space::SM - collection::INSET;
            kit::toolbar_leading(frame, |frame| {
                if search_buf.as_str().trim().is_empty() {
                    kit::collection_summary(frame, width, total, unit, None);
                } else {
                    kit::collection_summary(
                        frame,
                        width,
                        matches.len(),
                        &format!("/ {total} {unit}"),
                        None,
                    );
                }
            });
        }
        kit::search_field(
            frame,
            "albums-search",
            search_buf,
            text(language, Key::SearchAlbums),
            text(language, Key::ClearSearch),
            app_icons,
            search_width,
        )
    });
    app.text_input_focused |= search.focused;
    let query = search_buf.as_str();
    let scroll_id = if query.trim().is_empty() {
        GRID_SCROLL_ID
    } else {
        "albums-filtered-grid"
    };
    if search.changed {
        if scroll_id != GRID_SCROLL_ID {
            frame.scroll_to(scroll_id, 0.0, 0.0);
        }
        kit::mark_animation_pending();
    }
    let current = app.current_track().map(|track| track.id);
    let playback = playback_mark(app);
    let (albums, matches) = app.filtered_albums(&query);
    let count = matches.len();
    if count == 0 {
        let (glyph, title, hint) = if albums.is_empty() {
            (Glyph::Album, None, Key::NoAlbums)
        } else {
            (
                Glyph::Search,
                Some(text(language, Key::NoMatchingAlbums)),
                Key::NoMatchingAlbumsHint,
            )
        };
        kit::empty_state(
            frame,
            app_icons,
            glyph,
            title,
            text(language, hint),
            (grid_width - space::XXL * 2.0).max(1.0),
        );
        return;
    }
    let viewport = (height - control::SM - collection::TOOLBAR_GAP).max(1.0);
    let (columns, card) = kit::columns_for(grid_width, CARD_MIN, space::SM, CARD_MAX_COLUMNS);
    let row_height = card + kit::COVER_CARD_CHROME;
    let row_step = row_height + space::SM;
    let rows = count.div_ceil(columns);
    let scroll_y = frame
        .scroll_offset(scroll_id)
        .map_or(0.0, |(_, y)| y)
        .clamp(
            0.0,
            (rows as f32 * row_step - space::SM + kit::COLLECTION_SCROLL_INSETS.bottom - viewport)
                .max(0.0),
        );
    let first = (scroll_y / row_step).floor() as usize;
    let visible = (viewport / row_step).ceil() as usize + 1;
    let start = first.saturating_sub(1).min(rows);
    let end = (first + visible + 1).min(rows);

    let mut opened = None;
    frame
        .scroll_area(scroll_id)
        .width(width)
        .flex(1.0)
        .padding_insets(kit::COLLECTION_SCROLL_INSETS)
        .show(|frame| {
            frame
                .column()
                .width(grid_width)
                .gap(space::SM)
                .cross(Align::Stretch)
                .show(|frame| {
                    if start > 0 {
                        frame.spacer(start as f32 * row_step - space::SM);
                    }
                    for row in start..end {
                        frame.row().height(row_height).gap(space::SM).show(|frame| {
                            for &index in matches.iter().skip(row * columns).take(columns) {
                                let album = &albums[index];
                                let token = album_token(&album.key);
                                let id = format!("albums-card-{token:x}");
                                if kit::cover_card(
                                    frame,
                                    &id,
                                    app_icons,
                                    galleries.album_cover(token, &album.cover_uri),
                                    Glyph::Album,
                                    &album.title,
                                    album_artist(album, language),
                                    card,
                                    playback
                                        .when(current.is_some_and(|id| album.tracks.contains(&id))),
                                )
                                .clicked
                                {
                                    opened = Some(album.key.clone());
                                }
                            }
                        });
                    }
                    if end < rows {
                        frame.spacer((rows - end) as f32 * row_step - space::SM);
                    }
                });
        });
    if let Some(key) = opened {
        app.open_album(&key);
    }
}

fn album_detail(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    key: &str,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
) {
    let p = palette();
    let Some(album) = app.album(key).cloned() else {
        return;
    };
    let token = album_token(&album.key);
    let cover = if width >= track_table::ALBUM_MIN_WIDTH {
        album::DETAIL_HEADER
    } else {
        album::DETAIL_COVER_COMPACT
    };

    let header_width = (width - CONTENT_PAD).max(1.0);
    let mut back = false;
    let mut play = None;
    frame
        .row()
        .width(header_width)
        .height(album::DETAIL_HEADER)
        .padding(Insets {
            left: collection::INSET,
            ..Insets::ZERO
        })
        .gap(space::XXL)
        .items_center()
        .show(|frame| {
            kit::artwork(
                frame,
                app_icons,
                galleries.album_cover(token, &album.cover_uri),
                cover,
                radius::LG,
                Glyph::Album,
            );
            frame.column().flex(1.0).gap(space::SM).show(|frame| {
                frame.row().items_center().show(|frame| {
                    if kit::button(
                        frame,
                        "album-back",
                        text(language, Key::AlbumsTitle),
                        Some(app_icons.get(Glyph::ChevronLeft)),
                        Tone::Ghost,
                    )
                    .clicked
                    {
                        back = true;
                    }
                });
                frame
                    .text(&album.title)
                    .size(type_scale::DISPLAY)
                    .weight(700.0)
                    .color(p.text)
                    .ellipsis()
                    .show();
                let minutes = album.duration_ms / 60_000;
                let meta = format!(
                    "{}  ·  {} {}  ·  {} {}",
                    album_artist(&album, language),
                    album.track_count(),
                    text(language, Key::Tracks(album.track_count())),
                    minutes,
                    text(language, Key::Minutes),
                );
                kit::text_clip(frame, &meta, type_scale::LABEL, p.text_secondary);
                frame.spacer(space::XS);
                frame.row().gap(space::XS).items_center().show(|frame| {
                    if kit::button(
                        frame,
                        "album-play",
                        text(language, Key::Play),
                        Some(app_icons.get(Glyph::Play)),
                        Tone::Primary,
                    )
                    .clicked
                    {
                        play = Some(0);
                    }
                });
            });
        });

    let columns = [
        TableColumn {
            title: "#",
            width: 32.0,
        },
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
            width: 64.0,
        },
    ];
    let table_height = (height - album::DETAIL_HEADER - space::LG).max(control::XS);
    frame.size_next(width, table_height);
    let rows: Vec<Option<&Track>> = album.tracks.iter().map(|&id| app.track_by_id(id)).collect();
    let current = app.current_track().map(|track| track.id);
    let highlight = app.table_highlight(View::Albums);
    let playback = playback_mark(app);
    let result = table(
        frame,
        "album-tracks",
        &columns,
        rows.len(),
        TableOpts {
            right_pressed: app.table_right_pressed(),
            show_header: true,
            title_column: 1,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| compose::RowState {
            playback: playback.when(Some(album.tracks[row]) == current),
            selected: Some(album.tracks[row]) == highlight,
        },
        |row, column| {
            let Some(track) = rows.get(row).copied().flatten() else {
                return String::new();
            };
            match column {
                0 => format!("{}", row + 1),
                1 => track.title.clone(),
                2 => track.artist.clone(),
                3 => format_duration(track.duration_ms),
                _ => String::new(),
            }
        },
    );
    if result.clicked
        && let Some(row) = result.selected
    {
        play = Some(row);
    }
    let context = result.context_row.and_then(|(row, anchor)| {
        rows.get(row)
            .copied()
            .flatten()
            .map(|track| (track.id, anchor))
    });
    if let Some((track_id, anchor)) = context {
        crate::ui::menu_ui::open_track_row_menu(app, track_id, anchor);
    }
    if back {
        app.close_album();
    }
    if let Some(start) = play {
        app.play_album(&album.key, start);
    }
}
