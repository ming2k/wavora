use super::kit::{self, Tone};
use super::shared::ellipsize;
use super::*;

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
    // Derive (and cache) the visible indices once, then read the derived
    // slice and the track slice by shared reference for the rest of the
    // frame. The old code cloned the whole index Vec every frame (a
    // 50k-track library meant a ~400 KB heap clone at 60 fps) only because
    // the search field below needs `&mut app`; the counts used before the
    // table are plain lengths, so the clone bought nothing.
    app.visible_track_indices(favorites_only);
    let visible_len = app.derived_visible(favorites_only).len();

    let p = palette();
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
        if kit::button(
            frame,
            if favorites_only {
                "favorites-play"
            } else {
                "library-shuffle"
            },
            if favorites_only {
                text(language, Key::Play)
            } else {
                text(language, Key::ShuffleAll)
            },
            Some(app_icons.get(if favorites_only {
                Glyph::Play
            } else {
                Glyph::Shuffle
            })),
            Tone::Primary,
        )
        .clicked
        {
            if favorites_only {
                app.play_favorites();
            } else {
                app.play_random();
            }
        }
        if !favorites_only
            && kit::button(
                frame,
                "library-import",
                text(language, Key::Import),
                Some(app_icons.get(Glyph::Plus)),
                Tone::Filled,
            )
            .clicked
            && let Some(uri) = optics_window::pick_file(Some(text(language, Key::AddFile)))
        {
            app.add_music_file_by_uri(&uri);
        }
    });

    // Search: a pill well with a leading magnifier.
    frame
        .row()
        .height(control::MD)
        .gap(space::SM)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(p.surface_sunken)
        .corner_radii(radius::PILL)
        .show(|frame| {
            kit::glyph(
                frame,
                app_icons.get(Glyph::Search),
                icon_size::SM,
                p.text_tertiary,
            );
            let field_theme = frame
                .theme()
                .with_surface_sunken(Color::TRANSPARENT)
                .with_hover(Color::TRANSPARENT);
            with_theme(frame, field_theme, |frame| {
                frame.flex(1.0);
                if frame
                    .field("##library-search", search_buf)
                    .placeholder(text(language, Key::SearchLibrary))
                    .show()
                    .changed
                {
                    app.set_search(search_buf.as_str());
                }
            });
        });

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
    let table_height = (height - 130.0).max(24.0);
    let fixed_width = columns
        .iter()
        .filter(|column| column.width > 0.0)
        .map(|column| column.width)
        .sum::<f32>();
    let title_cell_width = (table_width - fixed_width - 56.0).max(80.0);
    let title_chars = if title_cell_width >= 500.0 {
        60
    } else if title_cell_width >= 360.0 {
        44
    } else if title_cell_width >= 240.0 {
        30
    } else if title_cell_width >= 150.0 {
        18
    } else {
        10
    };
    frame.size_next(table_width, table_height);
    // Shared borrows for the table callbacks live only for this statement;
    // `app` is free to be mutably borrowed again afterwards (the click
    // handler below needs it).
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
            viewport_height: Some(table_height),
        },
        |row| visible.get(row).copied() == app.current_index,
        |row, column| {
            let Some(track) = visible.get(row).and_then(|index| tracks.get(*index)) else {
                return String::new();
            };
            match column {
                0 => ellipsize(&track.title, title_chars),
                1 => ellipsize(&track.artist, 30),
                2 => ellipsize(&track.album, 28),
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
