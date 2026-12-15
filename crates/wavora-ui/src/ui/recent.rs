use super::home::album_subtitle;
use super::kit;
use super::shared::ellipsize;
use super::*;

#[allow(clippy::too_many_arguments)]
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
    let subtitle = format!(
        "{} {}",
        app.recent.len(),
        text(language, Key::TracksInFolder)
    );
    kit::page_header(
        frame,
        text(language, Key::RecentlyPlayed),
        Some(&subtitle),
        |_| {},
    );
    if app.recent.is_empty() {
        kit::empty_state(
            frame,
            app_icons,
            Glyph::Clock,
            text(language, Key::RecentlyPlayed),
            text(language, Key::NoRecentTracks),
            (width - 80.0).clamp(240.0, 420.0),
        );
        return;
    }

    // The albums behind the recent tracks, as a single shelf.
    let (columns, card) = kit::columns_for(width - space::SM, 148.0, space::SM, 8);
    let albums: Vec<(String, String, String, String)> = app
        .recent_albums(columns)
        .into_iter()
        .map(|album| {
            (
                album.key.clone(),
                album.title.clone(),
                album_subtitle(album, language),
                album.cover_uri.clone(),
            )
        })
        .collect();
    let mut shelf_height = 0.0;
    if !albums.is_empty() && height >= 520.0 {
        shelf_height = card + 64.0;
        let mut opened = None;
        frame.row().gap(space::SM).show(|frame| {
            for (key, title, subtitle, cover) in &albums {
                let token = album_token(key);
                request_album_cover(token, cover);
                let id = format!("recent-album-{token:x}");
                if kit::cover_card(
                    frame,
                    &id,
                    app_icons,
                    galleries.albums.texture(token),
                    Glyph::Album,
                    title,
                    subtitle,
                    card,
                )
                .clicked
                {
                    opened = Some(key.clone());
                }
            }
        });
        if let Some(key) = opened {
            app.open_album(&key);
        }
    }

    let show_album = width >= 640.0;
    let all_columns = [
        TableColumn {
            title: text(language, Key::Title),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Artist),
            width: if show_album { 200.0 } else { 150.0 },
        },
        TableColumn {
            title: text(language, Key::Album),
            width: 200.0,
        },
    ];
    let columns = if show_album {
        &all_columns[..]
    } else {
        &all_columns[..2]
    };
    let table_height = (height - 72.0 - shelf_height).max(24.0);
    frame.size_next(width, table_height);
    let recent = &app.recent;
    let result = table(
        frame,
        "recent-table",
        columns,
        recent.len(),
        TableOpts {
            row_height: 44.0,
            show_header: true,
            viewport_height: Some(table_height),
        },
        |row| recent.get(row).map(|t| t.id) == app.current_track().map(|t| t.id),
        |row, column| {
            let Some(track) = recent.get(row) else {
                return String::new();
            };
            match column {
                0 => ellipsize(&track.title, 48),
                1 => ellipsize(&track.artist, 26),
                2 => ellipsize(&track.album, 26),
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
        crate::ui::menu_ui::open_track_row_menu(app, frame, track_id, anchor);
    }
}
