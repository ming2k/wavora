use super::albums::album_artist;
use super::kit;
use super::*;

pub(super) fn recent(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
) {
    app.albums();
    kit::toolbar(frame, |frame| {
        kit::toolbar_leading(frame, |frame| {
            frame
                .text(text(language, Key::RecentlyPlayed))
                .size(type_scale::TITLE)
                .weight(650.0)
                .color(palette().text)
                .flex(1.0)
                .ellipsis()
                .show();
        });
        if kit::button_sm(
            frame,
            "recent-back-home",
            text(language, Key::Home),
            Some(app_icons.get(Glyph::ChevronLeft)),
            kit::Tone::Ghost,
        )
        .clicked
        {
            app.view = View::Home;
        }
    });
    if app.recent.is_empty() {
        frame
            .column()
            .width((width - CONTENT_PAD).max(1.0))
            .gap(space::MD)
            .cross(Align::Center)
            .show(|frame| {
                kit::glyph(
                    frame,
                    app_icons.get(Glyph::Clock),
                    icon_size::XL,
                    palette().accent_ink,
                );
                frame
                    .text(text(language, Key::NoRecentTracks))
                    .size(type_scale::BODY)
                    .color(palette().text_secondary)
                    .wrap(true)
                    .show();
            });
        return;
    }

    // The albums behind the recent tracks, as a single shelf.
    let (columns, card) = kit::columns_for((width - CONTENT_PAD).max(160.0), 148.0, space::SM, 8);
    let current = app.current_track().map(|track| track.id);
    let playback = playback_mark(app);
    let albums = app.recent_albums(columns);
    let mut shelf_height = 0.0;
    if !albums.is_empty() && height >= 520.0 {
        let row_height = card + kit::COVER_CARD_CHROME;
        shelf_height = row_height + collection::TOOLBAR_GAP;
        let mut opened = None;
        frame.row().height(row_height).gap(space::SM).show(|frame| {
            for album in albums {
                let token = album_token(&album.key);
                let id = format!("recent-album-{token:x}");
                if kit::cover_card(
                    frame,
                    &id,
                    app_icons,
                    galleries.album_cover(token, &album.cover_uri),
                    Glyph::Album,
                    &album.title,
                    album_artist(album, language),
                    card,
                    playback.when(current.is_some_and(|id| album.tracks.contains(&id))),
                )
                .clicked
                {
                    opened = Some(album.key.clone());
                }
            }
        });
        if let Some(key) = opened {
            app.open_album(&key);
        }
    }

    let show_album = width >= crate::ui_widgets::tokens::track_table::ALBUM_MIN_WIDTH;
    let all_columns = [
        TableColumn {
            title: text(language, Key::Title),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Artist),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Album),
            width: 0.0,
        },
    ];
    let columns = if show_album {
        &all_columns[..]
    } else {
        &all_columns[..2]
    };
    let table_height =
        (height - control::SM - collection::TOOLBAR_GAP - shelf_height).max(control::XS);
    frame.size_next(width, table_height);
    let recent = &app.recent;
    let highlight = app.table_highlight(View::Recent);
    let playback = playback_mark(app);
    let result = table(
        frame,
        "recent-table",
        columns,
        recent.len(),
        TableOpts {
            right_pressed: app.table_right_pressed(),
            show_header: true,
            title_column: 0,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| compose::RowState {
            playback: playback.when(Some(recent[row].id) == app.current_track().map(|t| t.id)),
            selected: Some(recent[row].id) == highlight,
        },
        |row, column| {
            let Some(track) = recent.get(row) else {
                return String::new();
            };
            match column {
                0 => track.title.clone(),
                1 => track.artist.clone(),
                2 => track.album.clone(),
                _ => String::new(),
            }
        },
    );
    // Read the row's identity before mutating `app`: `recent` stays borrowed
    // for the rest of the scope (the cell callback above uses it), so the id
    // is resolved first and the click/menu handlers run afterwards.
    let activated = result.clicked.then_some(result.selected).flatten();
    let context = result
        .context_row
        .and_then(|(row, anchor)| recent.get(row).map(|track| (track.id, anchor)));
    if let Some(row) = activated {
        app.click_recent_row(row);
    }
    if let Some((track_id, anchor)) = context {
        crate::ui::menu_ui::open_track_row_menu(app, track_id, anchor);
    }
}
