//! Albums: a virtualized cover grid, and one album's tracks.

use super::home::album_subtitle;
use super::kit::{self, Tone};
use super::shared::ellipsize;
use super::*;

const CARD_MIN: f32 = 168.0;
const CARD_MAX_COLUMNS: usize = 8;
const GRID_SCROLL_ID: &str = "albums-grid";
/// Card height beyond its square cover: padding, gap, two text lines.
const CARD_CHROME: f32 = space::SM * 2.0 + space::SM + 40.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn albums(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
) {
    app.albums();
    if let Some(key) = app.selected_album().map(|album| album.key.clone()) {
        album_detail(
            app, frame, app_icons, &key, width, height, language, galleries,
        );
        return;
    }
    let count = app.derived_albums().len();
    let subtitle = format!("{count} {}", text(language, Key::Albums));
    kit::page_header(frame, text(language, Key::Albums), Some(&subtitle), |_| {});
    if count == 0 {
        kit::empty_state(
            frame,
            app_icons,
            Glyph::Album,
            text(language, Key::Albums),
            text(language, Key::NoAlbums),
            (width - 80.0).clamp(240.0, 420.0),
        );
        return;
    }

    let grid_width = width - space::SM;
    let (columns, card) = kit::columns_for(grid_width, CARD_MIN, space::SM, CARD_MAX_COLUMNS);
    let row_height = card + CARD_CHROME - space::SM * 2.0 + space::SM * 2.0;
    let row_step = row_height + space::SM;
    let rows = count.div_ceil(columns);
    let viewport = (height - 72.0).max(80.0);
    let scroll_y = scroll_offset(frame, GRID_SCROLL_ID)
        .map_or(0.0, |(_, y)| y)
        .max(0.0);
    let first = (scroll_y / row_step).floor() as usize;
    let visible = (viewport / row_step).ceil() as usize + 1;
    let start = first.saturating_sub(1).min(rows);
    let end = (first + visible + 1).min(rows);

    let mut opened = None;
    frame.size_next(width, viewport);
    frame.scroll(GRID_SCROLL_ID, |frame| {
        frame
            .column()
            .width(grid_width)
            .gap(space::SM)
            .cross(Align::Stretch)
            .show(|frame| {
                if start > 0 {
                    frame.spacer(start as f32 * row_step - space::SM);
                }
                let albums = app.derived_albums();
                for row in start..end {
                    frame.row().height(row_height).gap(space::SM).show(|frame| {
                        for album in albums.iter().skip(row * columns).take(columns) {
                            let token = album_token(&album.key);
                            request_album_cover(token, &album.cover_uri);
                            let id = format!("albums-card-{token:x}");
                            if kit::cover_card(
                                frame,
                                &id,
                                app_icons,
                                galleries.albums.texture(token),
                                Glyph::Album,
                                &album.title,
                                &album_subtitle(album, language),
                                card,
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

#[allow(clippy::too_many_arguments)]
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
    request_album_cover(token, &album.cover_uri);
    let cover = if width >= 640.0 { 176.0 } else { 120.0 };

    let mut back = false;
    let mut play = None;
    frame.row().gap(space::XXL).items_center().show(|frame| {
        kit::artwork(
            frame,
            app_icons,
            galleries.albums.texture(token),
            cover,
            radius::LG,
            Glyph::Album,
        );
        frame.column().flex(1.0).gap(space::SM).show(|frame| {
            if kit::button(
                frame,
                "album-back",
                text(language, Key::Albums),
                Some(app_icons.get(Glyph::ChevronLeft)),
                Tone::Ghost,
            )
            .clicked
            {
                back = true;
            }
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
                album_subtitle(&album, language),
                album.track_count(),
                text(language, Key::TracksInFolder),
                minutes,
                text(language, Key::Minutes),
            );
            kit::text_clip(frame, &meta, type_scale::LABEL, p.text_secondary);
            frame.spacer(space::XS);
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
    frame.spacer(space::SM);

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
            width: if width >= 720.0 { 220.0 } else { 140.0 },
        },
        TableColumn {
            title: text(language, Key::Duration),
            width: 64.0,
        },
    ];
    let table_height = (height - cover - 64.0).max(80.0);
    frame.size_next(width, table_height);
    let tracks = app.tracks();
    let rows: Vec<Option<&Track>> = album
        .tracks
        .iter()
        .map(|id| tracks.iter().find(|track| track.id == *id))
        .collect();
    let current = app.current_track().map(|track| track.id);
    let result = table(
        frame,
        "album-tracks",
        &columns,
        rows.len(),
        TableOpts {
            row_height: 44.0,
            show_header: true,
            viewport_height: Some(table_height),
        },
        |row| rows.get(row).copied().flatten().map(|t| t.id) == current && current.is_some(),
        |row, column| {
            let Some(track) = rows.get(row).copied().flatten() else {
                return String::new();
            };
            match column {
                0 => format!("{}", row + 1),
                1 => ellipsize(&track.title, 60),
                2 => ellipsize(&track.artist, 30),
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
        crate::ui::menu_ui::open_track_row_menu(app, frame, track_id, anchor);
    }
    if back {
        app.close_album();
    }
    if let Some(start) = play {
        app.play_album(&album.key, start);
    }
}
