use super::menu_ui::{open_track_row_menu, track_row_menu};
use super::player::{PlayerIcon, playback_speed_button, player_icon_button};
use super::queue::{queue_item, queue_layout, queue_panel, queue_panel_animation};
use super::shared::track_metadata;
use super::*;
use portico_app::ui::{Input, MouseButton, Ui};
use wavora_app::{AppConfig, PersistenceStore};
use wavora_visuals::SharedVisualState;

#[test]
fn queue_collapses_to_artwork_before_squeezing_the_content_panel() {
    assert_eq!(queue_layout(1_380.0), QueueLayout::Detailed);
    assert_eq!(queue_layout(855.0), QueueLayout::ArtworkOnly);
    assert_eq!(queue_layout(759.0), QueueLayout::ArtworkOnly);
}

#[test]
fn queue_transition_reserves_space_without_squeezing_its_inner_layout() {
    let opening = queue_panel_animation(QueueLayout::ArtworkOnly, 0.4);
    assert!((opening.reserved_width - QUEUE_COMPACT_WIDTH * 0.4).abs() < f32::EPSILON);
    assert!((opening.slide_offset - ROOT_PAD * 0.6).abs() < f32::EPSILON);

    let open = queue_panel_animation(QueueLayout::ArtworkOnly, 1.0);
    assert!((open.reserved_width - QUEUE_COMPACT_WIDTH).abs() < f32::EPSILON);
    assert!(open.slide_offset.abs() < f32::EPSILON);
}

#[test]
fn queue_opening_compresses_content_panel_symmetrically() {
    let width = 1200.0;
    let layout = queue_layout(width);
    let calc_panel_width = |progress| shell_geometry(width, 800.0, progress).content_width;

    let closed_width = calc_panel_width(0.0);
    let half_width = calc_panel_width(0.5);
    let open_width = calc_panel_width(1.0);

    let anim_half = queue_panel_animation(layout, 0.5);
    let anim_open = queue_panel_animation(layout, 1.0);

    let total_remaining_0 = closed_width;
    let total_remaining_half = half_width + GAP * 0.5 + anim_half.reserved_width;
    let total_remaining_open = open_width + GAP * 1.0 + anim_open.reserved_width;

    assert!((total_remaining_0 - total_remaining_half).abs() < 1e-4);
    assert!((total_remaining_0 - total_remaining_open).abs() < 1e-4);
    assert!(open_width < closed_width);
}

#[test]
fn track_metadata_omits_the_local_music_placeholder() {
    assert_eq!(
        track_metadata("小瀬村晶", "Local music").as_deref(),
        Some("小瀬村晶")
    );
    assert_eq!(
        track_metadata("小瀬村晶", "Light Dance").as_deref(),
        Some("小瀬村晶  ·  Light Dance")
    );
    assert_eq!(track_metadata("", "Local music"), None);
    assert_eq!(track_metadata("", "  Four  ").as_deref(), Some("Four"));
}

#[test]
fn visual_theme_uses_default_stage_accent() {
    let accent = wavora_visuals::DEFAULT_STAGE_ACCENT;
    let themed = dark_theme();
    assert_eq!(
        themed.accent(),
        Color::rgba(accent[0], accent[1], accent[2], 255)
    );
}

#[test]
fn shell_geometry_matches_the_layout_reference() {
    // The library and player share the full inner width at every breakpoint.
    let shell = shell_geometry(1_280.0, 800.0, 0.0);
    assert!((shell.content_y - ROOT_PAD - HEADER_HEIGHT - GAP).abs() < 1e-4);
    assert!((shell.content_width - (1_280.0 - ROOT_PAD * 2.0)).abs() < 1e-4);
    assert!(
        (shell.content_height
            - (800.0 - ROOT_PAD * 2.0 - HEADER_HEIGHT - PLAYER_HEIGHT - GAP * 2.0))
            .abs()
            < 1e-4
    );

    let narrow = shell_geometry(700.0, 800.0, 0.0);
    assert_eq!(narrow.content_width, 700.0 - ROOT_PAD * 2.0);

    // The queue shares the body row and leaves the navigation in place.
    let queued = shell_geometry(1_280.0, 800.0, 1.0);
    assert!(queued.content_width < shell.content_width);
    assert_eq!(queued.content_y, shell.content_y);
    assert!((queued.content_height - shell.content_height).abs() < 1e-4);
}

#[test]
fn track_table_scrolls_rows_below_a_fixed_header() {
    let mut ui = Ui::headless().unwrap();
    let size = (600., 300.);
    let mut render = |input: &Input| {
        let mut first = usize::MAX;
        ui.frame(input, |frame| {
            frame.size_next(size.0, size.1);
            table(
                frame,
                "scrolling-tracks",
                &[TableColumn {
                    title: "Title",
                    width: 0.,
                }],
                200,
                TableOpts {
                    viewport_width: Some(size.0),
                    viewport_height: Some(size.1),
                    ..Default::default()
                },
                |_| compose::RowState::default(),
                |row, _| {
                    first = first.min(row);
                    format!("Track {row}")
                },
            );
        });
        let snapshot = ui.snapshot().unwrap();
        if first == 0 {
            let nodes = snapshot.accessibility_nodes();
            let bounds = |name: &str| {
                nodes
                    .iter()
                    .find(|n| n.name.as_deref() == Some(name))
                    .unwrap()
                    .bounds
            };
            let row = bounds("Track 0");
            let next = bounds("Track 1");
            assert_eq!(row.h, control::MD);
            assert_eq!(next.y - row.y - row.h, space::XXS);
        }
        let header = snapshot
            .accessibility_nodes()
            .into_iter()
            .find(|node| node.name.as_deref() == Some("Title"))
            .expect("column heading")
            .bounds;
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty());
        (header, first)
    };
    let idle = Input::new(size, 1. / 60.);
    let (header, first) = render(&idle);
    assert_eq!(first, 0);
    let mut wheel = Input::new(size, 1. / 60.);
    wheel.set_cursor(150., 180.).set_scroll_pixels(0., -240.);
    for _ in 0..4 {
        render(&wheel);
    }
    let (after, first) = render(&idle);
    assert!(first > 0, "scroll must move beyond overscan");
    assert_eq!(after, header);
}

#[test]
fn album_keyboard_focus_and_pointer_hover_preserve_playback_layout() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let mut render = |input: &Input, mark| {
        let mut response = None;
        ui.frame(input, |frame| {
            response = Some(kit::cover_card(
                frame,
                "album",
                &icons,
                None,
                Glyph::Album,
                "Album with a long title that must truncate",
                "Artist",
                180.,
                mark,
            ));
        });
        let snap = ui.snapshot().unwrap();
        ui.activate(&snap).unwrap();
        assert!(ui.stats().overflow.is_empty());
        response.unwrap()
    };
    let mut idle = Input::new((400., 400.), 1. / 60.);
    idle.set_cursor(350., 350.);
    render(&idle, kit::PlaybackMark::None);
    let rect = render(&idle, kit::PlaybackMark::Paused).rect;
    let mut tab = Input::new((400., 400.), 1. / 60.);
    tab.set_cursor(350., 350.)
        .push_key(portico_app::ui::key::TAB, true, false);
    render(&tab, kit::PlaybackMark::Playing(400));
    let focused = render(&idle, kit::PlaybackMark::Playing(500));
    assert!(focused.focus_visible && !focused.clicked && !focused.hovered);
    assert_eq!(focused.rect, rect);
    let mut hover = Input::new((400., 400.), 1. / 60.);
    hover.set_cursor(rect.x + 40., rect.y + 40.);
    let hovered = render(&hover, kit::PlaybackMark::Playing(800));
    assert!(hovered.hovered && !hovered.clicked);
    assert_eq!(hovered.rect, rect);
}

#[test]
fn playback_mark_preserves_table_column_geometry() {
    let mut ui = Ui::headless().unwrap();
    let mut render = |playback, selected| {
        ui.frame(&Input::new((500., 240.), 1. / 60.), |frame| {
            table(
                frame,
                "tracks",
                &[
                    TableColumn {
                        title: "Title",
                        width: 0.,
                    },
                    TableColumn {
                        title: "Time",
                        width: 64.,
                    },
                ],
                1,
                TableOpts {
                    viewport_width: Some(500.),
                    viewport_height: Some(220.),
                    ..Default::default()
                },
                |_| compose::RowState { playback, selected },
                |_, col| {
                    if col == 0 {
                        "Track ".repeat(50)
                    } else {
                        "3:20".into()
                    }
                },
            );
        });
        let snap = ui.snapshot().unwrap();
        let time = snap
            .accessibility_nodes()
            .into_iter()
            .find(|n| n.name.as_deref() == Some("3:20"))
            .unwrap()
            .bounds;
        ui.activate(&snap).unwrap();
        assert!(ui.stats().overflow.is_empty());
        time
    };
    let rest = render(kit::PlaybackMark::None, false);
    assert_eq!(rest, render(kit::PlaybackMark::Paused, true));
    assert_eq!(rest, render(kit::PlaybackMark::Playing(500), false));
}

#[test]
fn album_card_hover_covers_art_and_caption_without_layout_shift() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let mut render = |x, y| {
        let mut input = Input::new((400., 400.), 1. / 60.);
        input.set_cursor(x, y);
        let mut result = None;
        ui.frame(&input, |frame| {
            let motion = frame.motion("album");
            let response = kit::cover_card(
                frame,
                "album",
                &icons,
                None,
                Glyph::Album,
                "Album",
                "Artist",
                180.,
                kit::PlaybackMark::None,
            );
            result = Some((response.rect, response.hovered, motion.hover_t));
        });
        let snap = ui.snapshot().unwrap();
        ui.activate(&snap).unwrap();
        result.unwrap()
    };
    render(350., 350.);
    let (rect, _, _) = render(350., 350.);
    let x = rect.x + rect.w * 0.5;
    for y in [rect.y + 40., rect.y + rect.h - 18.] {
        assert!(render(x, y).1);
        let (hovered, _, intensity) = render(x, y);
        assert_eq!(hovered, rect);
        assert!(intensity > 0.);
    }
    assert!(!render(350., 350.).1);
    icons.unregister(&mut ui);
}

#[test]
fn home_and_collection_pages_share_content_alignment() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let (w, h) = (900., 600.);
    let input = &Input::new((w, h), 1. / 60.);
    app.recent = app.tracks().to_vec();
    assert!(app.create_playlist("Morning mix"));
    app.close_playlist_detail();
    let mut origin = None;
    for (view, heading, content) in [
        (
            View::Home,
            text(Language::English, Key::ForYou),
            text(Language::English, Key::RecentlyPlayed),
        ),
        (View::Library, "10", "Title"),
        (View::Favorites, "5", "Title"),
        (View::Albums, "10", "Artist 0"),
        (
            View::Recent,
            text(Language::English, Key::RecentlyPlayed),
            "Title",
        ),
        (View::Playlists, "Morning mix", "Morning mix"),
    ] {
        app.view = view;
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                &mut app,
                frame,
                &icons,
                w,
                h,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &RefCell::new(ArtworkGallery::default()),
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
        let nodes = snapshot.accessibility_nodes();
        let bounds = |name: &str| {
            nodes
                .iter()
                .find(|n| n.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("missing {name} in {view:?}"))
                .bounds
        };
        if matches!(view, View::Home | View::Playlists) {
            let name = if view == View::Home {
                text(Language::English, Key::DailyMix)
            } else {
                content
            };
            let card = bounds(name);
            assert_eq!(card.x, CONTENT_PAD);
            assert_eq!(
                card.y,
                collection::TOP + control::SM + collection::TOOLBAR_GAP
            );
            assert!(nodes.iter().any(|n| n.name.as_deref() == Some(name)
                && n.bounds.x == CONTENT_PAD + collection::INSET));
            if view == View::Playlists {
                continue;
            }
        }
        let summary = bounds(heading);
        assert_eq!(summary.x, CONTENT_PAD + collection::INSET);
        assert_eq!(summary.x, bounds(content).x);
        let offset = if view == View::Recent {
            control::SM + collection::TOOLBAR_GAP
        } else {
            0.0
        };
        assert_eq!(*origin.get_or_insert(summary.y), summary.y - offset);
    }
    icons.unregister(&mut ui);
}

#[test]
fn track_lists_reveal_the_bottom_inset_after_the_last_row() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    app.view = View::Library;
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let mut render = |app: &mut App, input: &Input| {
        let size = input.display_size();
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                app,
                frame,
                &icons,
                size.0,
                size.1,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &RefCell::new(ArtworkGallery::default()),
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty());
        snapshot
            .accessibility_nodes()
            .into_iter()
            .filter(|node| node.name.as_deref().is_some_and(|s| s.starts_with("Song ")))
            .map(|node| node.bounds.y + node.bounds.h)
            .fold(0.0_f32, f32::max)
    };
    for (view, size) in [(View::Library, (900., 300.)), (View::Albums, (480., 264.))] {
        if view == View::Albums {
            let key = app.albums()[0].key.clone();
            app.open_album(&key);
        }
        let idle = Input::new(size, 1. / 60.);
        render(&mut app, &idle);
        let mut wheel = Input::new(size, 1. / 60.);
        // The former fixed bottom margin must also accept scroll input.
        wheel
            .set_cursor(150., size.1 - 5.)
            .set_scroll_pixels(0., -2000.);
        render(&mut app, &wheel);
        for _ in 0..5 {
            render(&mut app, &idle);
        }
        let bottom = render(&mut app, &idle);
        assert!(
            (size.1 - bottom - CONTENT_PAD).abs() < 1.0,
            "{size:?} {bottom}"
        );
    }
    icons.unregister(&mut ui);
}

#[test]
fn secondary_navigation_keeps_a_fixed_origin_and_restores_the_album_grid() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    app.view = View::Albums;
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let size = (480., 420.);
    let idle = Input::new(size, 1. / 60.);
    let mut render = |app: &mut App, input: &Input| {
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                app,
                frame,
                &icons,
                size.0,
                size.1,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &RefCell::new(ArtworkGallery::default()),
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
        snapshot
            .accessibility_nodes()
            .into_iter()
            .rev()
            .filter_map(|n| n.name.map(|label| (label, n.bounds)))
            .collect::<std::collections::HashMap<_, _>>()
    };
    render(&mut app, &idle);
    let mut wheel = Input::new(size, 1. / 60.);
    wheel.set_cursor(150., 300.).set_scroll_pixels(0., -2000.);
    render(&mut app, &wheel);
    let bottom = render(&mut app, &idle)["Artist 9"].y;
    assert!(bottom > 0. && bottom < size.1);
    let key = app.albums().last().unwrap().key.clone();
    app.open_album(&key);
    for _ in 0..10 {
        render(&mut app, &idle);
    }
    let back = render(&mut app, &idle)["Albums"];
    assert_eq!((back.x, back.y), (CONTENT_PAD, collection::TOP));
    for down in [true, false] {
        let mut input = Input::new(size, 1. / 60.);
        input
            .set_cursor(back.x + back.w * 0.5, back.y + back.h * 0.5)
            .set_mouse_down(MouseButton::Left, down)
            .set_mouse_pressed(MouseButton::Left, down)
            .set_mouse_released(MouseButton::Left, !down);
        render(&mut app, &input);
    }
    assert!(app.selected_album().is_none());
    assert_eq!(render(&mut app, &idle)["Artist 9"].y, bottom);
    app.view = View::Recent;
    app.open_album(&key);
    for (label, target) in [("Recently played", View::Recent), ("Home", View::Home)] {
        let button = render(&mut app, &idle)[label];
        assert_eq!((button.x, button.y), (back.x, back.y));
        app.go_back();
        assert_eq!(app.view, target);
    }
    app.view = View::Playlists;
    assert!(app.create_playlist("Morning"));
    let button = render(&mut app, &idle)["Playlists"];
    assert_eq!((button.x, button.y), (back.x, back.y));
    app.go_back();
    assert!(!app.playlist_detail_open());
    assert_eq!(app.back_target(), None);
    icons.unregister(&mut ui);
}

#[test]
fn album_search_filters_cards_without_changing_song_search() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    app.view = View::Albums;
    app.set_search("Song 4");
    let mut search = WindowUi::new(&app.search);
    let mut dialog = PlaylistDialog::default();
    let mut render = |app: &mut App, input: &Input| {
        let (w, h) = input.display_size();
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                app,
                frame,
                &icons,
                w,
                h,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &RefCell::new(ArtworkGallery::default()),
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
        snapshot
            .accessibility_nodes()
            .into_iter()
            .filter_map(|n| n.name)
            .collect::<Vec<_>>()
    };
    let size = (900., 600.);
    let idle = Input::new(size, 1. / 60.);
    render(&mut app, &idle);
    kit::request_search_focus();
    let mut typing = Input::new(size, 1. / 60.);
    typing.set_text("ARTIST 9");
    let labels = render(&mut app, &typing);
    assert!(labels.iter().any(|s| s == "Album 3"), "{labels:?}");
    assert!(!labels.iter().any(|s| s == "Album 0"));
    assert_eq!(app.search, "Song 4");
    assert!(
        render(&mut app, &Input::new((320., 500.), 1. / 60.))
            .iter()
            .any(|s| s == "Album 3")
    );
    assert!(
        render(&mut app, &typing)
            .iter()
            .any(|s| s == "No matching albums")
    );
    assert_eq!(app.filtered_albums(" album 1 ").1.len(), 3);
    assert_eq!(app.filtered_albums("").1.len(), 10);
    icons.unregister(&mut ui);
}

#[test]
fn virtualized_table_does_not_overflow_arena_with_large_library() {
    let mut ui = Ui::headless().expect("create headless ui");
    let input = Input::new((800.0, 600.0), 1.0 / 60.0);
    let columns = [
        TableColumn {
            title: "Title",
            width: 200.0,
        },
        TableColumn {
            title: "Artist",
            width: 150.0,
        },
        TableColumn {
            title: "Duration",
            width: 60.0,
        },
    ];
    let row_count = 10_000;
    let mut cell_calls = 0;
    ui.frame(&input, |frame| {
        frame.size_next(700.0, 500.0);
        let opts = TableOpts {
            initial_scroll: 0.0,
            right_pressed: false,
            show_header: true,
            title_column: 0,
            viewport_height: Some(500.0),
            viewport_width: Some(700.0),
        };
        table(
            frame,
            "test-large-table",
            &columns,
            row_count,
            opts,
            |_| compose::RowState::default(),
            |row, col| {
                cell_calls += 1;
                format!("Row {row} Col {col}")
            },
        );
    });
    // With 500px viewport and 40px row height, ~13 rows are visible.
    // With overscan of 3 on both ends, ~19 rows are built.
    // For 3 columns, that is only ~57 cell calls, NOT 30,000!
    assert!(
        cell_calls < 100,
        "cell_calls={cell_calls} must be bounded by visible window"
    );
    assert!(
        ui.stats().overflow.is_empty(),
        "per-frame arena must not overflow with 10k rows"
    );
}

#[test]
fn player_bar_keeps_transport_centered_and_modes_mutually_exclusive() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(sandbox.path());
    let mut render = |app: &mut App, width: f32, x: f32, down: bool, released: bool| {
        let mut input = Input::new((width, PLAYER_HEIGHT), 1.0 / 60.0);
        input
            .set_cursor(x, space::XS + control::SM * 0.5)
            .set_mouse_down(MouseButton::Left, down)
            .set_mouse_pressed(MouseButton::Left, down)
            .set_mouse_released(MouseButton::Left, released);
        ui.frame(&input, |frame| {
            frame.set_theme(palette().theme());
            player_bar(app, frame, &icons, width, Language::English, None);
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "width {width}");
    };
    for current in [None, Some(0)] {
        app.current_index = current;
        for width in [360., 480., 532., 600., 668., 676., 720., 1080., 1600.] {
            render(&mut app, width, 0., false, false);
        }
    }
    let offset = 2.0 * (control::SM + space::MD);
    for (delta, expected) in [
        (-offset, PlaybackMode::Shuffle),
        (offset, PlaybackMode::RepeatOne),
        (offset, PlaybackMode::Sequential),
        (-offset, PlaybackMode::Shuffle),
        (-offset, PlaybackMode::Sequential),
    ] {
        for (down, released) in [(false, false), (true, false), (false, true)] {
            render(&mut app, 1080., 540. + delta, down, released);
        }
        assert_eq!(app.playback_mode, expected);
    }
    icons.unregister(&mut ui);
}

#[test]
fn playback_speed_popover_keeps_stable_trigger_width_and_renders_cleanly() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let dir = tempfile::tempdir().expect("create tempdir");
    let root = dir.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    let size = (960.0, 640.0);
    let input = Input::new(size, 1.0 / 60.0);
    let step = |ui: &mut Ui, app: &mut App, open: bool| {
        let mut popover_open = false;
        let mut trigger_w = 0.0;
        ui.frame(&input, |frame| {
            frame.column().width(size.0).height(size.1).show(|frame| {
                kit::fill(frame);
                frame
                    .row()
                    .width(size.0)
                    .height(PLAYER_HEIGHT)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        if open {
                            frame.place_open(super::player::SPEED_OVERLAY_ID);
                        }
                        let resp = playback_speed_button(app, frame, &app_icons);
                        popover_open = frame.place_is_open(super::player::SPEED_OVERLAY_ID);
                        trigger_w = resp.rect.w;
                    });
            });
        });
        let snapshot = ui.snapshot().expect("snapshot speed control");
        ui.activate(&snapshot).expect("activate speed control");
        (trigger_w, popover_open)
    };

    // Responses report bounds from the previously activated layout.
    step(&mut ui, &mut app, false);
    for &speed in &PlaybackSpeed::ALL {
        app.set_playback_speed(speed);
        let (trigger_w, _) = step(&mut ui, &mut app, false);
        assert!(
            ui.stats().overflow.is_empty(),
            "speed {speed} trigger overflowed"
        );
        assert_eq!(trigger_w, control::SM, "speed {speed} should match volume");
    }

    let (_, popover_open) = step(&mut ui, &mut app, true);
    assert!(popover_open);
    assert!(
        ui.stats().overflow.is_empty(),
        "open speed popover overflowed: {:?}",
        ui.stats().overflow
    );
}

#[test]
fn every_destination_has_an_outline_and_a_solid_glyph() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    for view in [
        View::Home,
        View::Recent,
        View::Library,
        View::Albums,
        View::Favorites,
        View::Playlists,
        View::Settings,
    ] {
        let outline = chrome::view_icon(&app_icons, view, false);
        let solid = chrome::view_icon(&app_icons, view, true);
        assert_ne!(
            outline,
            portico_app::ui::IconId::NONE,
            "{view:?} has no glyph"
        );
        assert_ne!(outline, solid, "{view:?} has no solid (selected) form");
    }
    app_icons.unregister(&mut ui);
}

#[test]
fn playlist_custom_cover_is_normalized_and_saved_only_for_the_selected_playlist() {
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(root.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    assert!(app.create_playlist("After Hours"));
    let id = app.selected_playlist_id().unwrap();
    let source = root.path().join("landscape.jpg");
    image::RgbImage::new(960, 800).save(&source).unwrap();
    let (preview, png) = crate::artwork::prepare_playlist_cover(&source).unwrap();
    assert_eq!(preview.width(), preview.height());
    assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
    assert_eq!(app.playlist_cover_candidates(id).len(), 0);
    assert!(app.save_playlist_cover(id, &png));
    let path = root
        .path()
        .join("playlist-covers")
        .join(format!("{id}.png"));
    assert_eq!(std::fs::read(&path).unwrap(), png);
    assert_eq!(
        app.playlist_cover_candidates(id),
        &[wavora_media::path_to_file_uri(&path)]
    );
    std::fs::write(&source, b"invalid").unwrap();
    assert!(crate::artwork::prepare_playlist_cover(&source).is_none());
    assert!(app.create_playlist("Other"));
    assert!(!app.save_playlist_cover(id, b"stale"));
    app.delete_confirmed_playlist(id);
    assert_eq!(app.playlists().len(), 2);
    assert_eq!(std::fs::read(&path).unwrap(), png);
}

#[test]
fn track_menu_cascade_toggles_membership_and_creates_for_the_context_track() {
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    let track = app.tracks()[1].id;
    assert!(app.create_playlist("Roadtrip"));
    let list = app.selected_playlist_id().unwrap();
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let size = (800., 480.);
    let idle = Input::new(size, 0.05);
    let mut dialog = PlaylistDialog::default();
    let covers = RefCell::new(ArtworkGallery::default());
    app.set_display_size(size.0, size.1);
    let mut render = |app: &mut App, input: &Input| {
        let mut create = None;
        ui.frame(input, |frame| {
            frame.set_theme(dark_theme());
            kit::begin_tooltip_frame();
            create = track_row_menu(app, frame, &icons, Language::English);
            dialog.show_for_track(
                app,
                frame,
                &icons,
                Galleries {
                    current: None,
                    playlists: &covers,
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                Language::English,
                create,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty());
        let labels = snapshot
            .accessibility_nodes()
            .into_iter()
            .filter_map(|n| n.name.map(|label| (label, n.bounds)))
            .collect::<std::collections::HashMap<_, _>>();
        (labels, create, snapshot)
    };
    assert!(app.open_track_menu(track, (20., 20., 1., 1.)));
    let (labels, _, _) = render(&mut app, &idle);
    let trigger = labels["Add to playlist"];
    assert!(!labels.contains_key("Roadtrip"));
    let mut hover = Input::new(size, 0.05);
    hover.set_cursor(trigger.x + trigger.w * 0.5, trigger.y + trigger.h * 0.5);
    for _ in 0..6 {
        render(&mut app, &hover);
    }
    let (labels, _, _) = render(&mut app, &hover);
    let target = labels["Roadtrip"];
    assert!(target.x > trigger.x);
    hover.set_cursor(target.x + target.w * 0.5, target.y + target.h * 0.5);
    {
        use portico_app::gfx::{Canvas, CanvasPassOptions};

        let (_, _, snapshot) = render(&mut app, &hover);
        let mut canvas = Canvas::new_cpu(800, 480, 1.).unwrap();
        let raw = canvas.as_raw();
        let session = canvas
            .begin_session(
                (),
                CanvasPassOptions {
                    clear: Some(palette().canvas.raw()),
                    damage: vec![],
                },
            )
            .unwrap();
        // SAFETY: the CPU canvas is live inside its active session.
        #[allow(unsafe_code)]
        unsafe { snapshot.submit(raw.cast()) }.unwrap();
        session.end().unwrap();
        let pixels = canvas.pixels().unwrap();
        // Sample blank row space between each label and the trailing arrow.
        let tone = |rect: &Rect| {
            let x = (rect.x + rect.w * 0.8) as usize;
            let y = (rect.y + rect.h * 0.5) as usize;
            pixels[(y * 800 + x) * 4 + 1]
        };
        assert!(tone(&trigger) > tone(&labels["Copy path"]));
        assert!(tone(&target) > tone(&labels["New Playlist"]));
    }
    let click = |rect: Rect, down| {
        let mut input = Input::new(size, 0.05);
        input
            .set_cursor(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
            .set_mouse_down(MouseButton::Left, down)
            .set_mouse_pressed(MouseButton::Left, down)
            .set_mouse_released(MouseButton::Left, !down);
        input
    };
    for expected in [true, false] {
        for down in [true, false] {
            render(&mut app, &click(target, down));
        }
        assert_eq!(
            app.playlists_containing_track(track).contains(&list),
            expected
        );
        assert_eq!(app.track_menu().unwrap().track_id, track);
    }
    let new = labels["New Playlist"];
    render(&mut app, &click(new, true));
    assert_eq!(render(&mut app, &click(new, false)).1, Some(track));
    assert!(app.track_menu().is_none());
    render(&mut app, &idle);
    let mut typing = Input::new(size, 0.05);
    typing.set_text("Night drive");
    render(&mut app, &typing);
    let mut enter = Input::new(size, 0.05);
    enter.push_key(portico_app::ui::key::RETURN, true, false);
    render(&mut app, &enter);
    let created = app
        .playlists()
        .iter()
        .find(|p| p.name == "Night drive")
        .expect("created playlist")
        .id;
    assert!(app.playlists_containing_track(track).contains(&created));
    assert_eq!(app.selected_playlist_id(), Some(list));
    assert!(!dialog.is_open());
    icons.unregister(&mut ui);
}

#[test]
fn playlist_row_context_menu_edits_the_clicked_row_and_keeps_header_stable() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    app.view = View::Playlists;
    assert!(app.create_described_playlist("Mix", "A quiet evening"));
    let id = app.selected_playlist_id().unwrap();
    for index in 0..3 {
        assert!(app.add_track_to_playlist(id, app.tracks()[index].id));
    }
    app.play_selected_playlist_row(1);
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let covers = RefCell::new(ArtworkGallery::default());
    let mut render = |app: &mut App, input: &Input| {
        let (w, h) = input.display_size();
        app.set_display_size(w, h);
        app.set_pointer_state(input.cursor(), false, false, false);
        app.set_table_pointer(
            input.mouse_down(MouseButton::Right),
            input.mouse_pressed(MouseButton::Right),
            input.mouse_released(MouseButton::Right),
        );
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                app,
                frame,
                &icons,
                w,
                h,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &covers,
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
            track_row_menu(app, frame, &icons, Language::English);
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
        snapshot
            .accessibility_nodes()
            .into_iter()
            .filter_map(|n| n.name.map(|label| (label, n.bounds)))
            .collect::<std::collections::HashMap<_, _>>()
    };
    let size = (960., 600.);
    let idle = Input::new(size, 1. / 60.);
    render(&mut app, &Input::new((268., 580.), 1. / 60.));
    let labels = render(&mut app, &idle);
    let more = labels["More playlist actions"];
    assert!(!labels.contains_key("Edit description"));
    let duration = app.selected_playlist_duration_ms();
    assert!(labels.contains_key("Pause"));
    assert!(labels.contains_key("Playing track already added"));
    assert!(!labels.contains_key("Remove from playlist"));
    let first = labels["Song 0"];
    let mouse = |rect: Rect, button, down| {
        let mut event = Input::new(size, 1. / 60.);
        event
            .set_cursor(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
            .set_mouse_down(button, down)
            .set_mouse_pressed(button, down)
            .set_mouse_released(button, !down);
        event
    };
    for down in [true, false] {
        render(&mut app, &mouse(first, MouseButton::Right, down));
    }
    let labels = render(&mut app, &idle);
    assert_eq!(app.track_menu_playlist_row(), Some(0));
    assert!(labels.contains_key("Move down"), "{labels:?}");
    let remove = labels["Remove from playlist"];
    for down in [true, false] {
        render(&mut app, &mouse(remove, MouseButton::Left, down));
    }
    let labels = render(&mut app, &idle);
    assert_eq!(app.selected_playlist_tracks().len(), 2);
    assert_eq!(app.selected_playlist_tracks()[0].title, "Song 1");
    assert_eq!(labels["More playlist actions"], more);
    assert!(app.selected_playlist_duration_ms() < duration);
    assert_eq!(app.playback_queue_position(), Some(0));
    app.playback_state = wavora_domain::PlaybackState::Paused;
    let labels = render(&mut app, &idle);
    assert!(labels.contains_key("Play"));
    assert_eq!(labels["More playlist actions"], more);
    for down in [true, false] {
        render(
            &mut app,
            &mouse(labels["More playlist actions"], MouseButton::Left, down),
        );
    }
    let edit = render(&mut app, &idle)["Edit description"];
    for down in [true, false] {
        render(&mut app, &mouse(edit, MouseButton::Left, down));
    }
    assert!(kit::is_input_focused("playlist-description"));
    let labels = render(&mut app, &idle);
    for down in [true, false] {
        render(
            &mut app,
            &mouse(labels["Clear description"], MouseButton::Left, down),
        );
    }
    let mut input = Input::new(size, 1. / 60.);
    input.set_text("深夜听歌");
    render(&mut app, &input);
    for down in [true, false] {
        render(&mut app, &mouse(labels["Save"], MouseButton::Left, down));
    }
    assert_eq!(app.selected_playlist_description(), "深夜听歌");
    app.view = View::Library;
    let labels = render(&mut app, &idle);
    let playing = app.current_index;
    for down in [true, false] {
        render(&mut app, &mouse(labels["Song 2"], MouseButton::Left, down));
    }
    assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[2].id));
    assert_eq!(app.current_index, playing);
    let target = labels["Song 1"];
    let press = mouse(target, MouseButton::Right, true);
    let mut held = mouse(target, MouseButton::Right, true);
    held.set_mouse_pressed(MouseButton::Right, false);
    for event in [&press, &held, &held] {
        render(&mut app, event);
        assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[1].id));
        assert!(app.track_menu().is_none());
        assert_eq!(app.current_index, playing);
    }
    render(
        &mut app,
        &mouse(labels["Song 0"], MouseButton::Right, false),
    );
    assert!(app.track_menu().is_none());
    assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[2].id));
    render(&mut app, &press);
    let mut outside = mouse(target, MouseButton::Right, false);
    outside.set_cursor(1., 1.);
    render(&mut app, &outside);
    assert!(app.track_menu().is_none());
    assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[2].id));

    render(&mut app, &press);
    render(&mut app, &held);
    render(&mut app, &mouse(target, MouseButton::Right, false));
    let labels = render(&mut app, &idle);
    assert!(labels.contains_key("Add to playlist"));
    assert!(!labels.contains_key("Remove from playlist"));
    assert_eq!(app.track_menu().unwrap().track_id, app.tracks()[1].id);
    assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[1].id));
    assert_eq!(app.current_index, playing);
    app.close_track_menu();
    assert_eq!(app.table_highlight(View::Library), Some(app.tracks()[2].id));
    render(&mut app, &idle);
    let mut tap = mouse(target, MouseButton::Right, false);
    tap.set_mouse_pressed(MouseButton::Right, true);
    render(&mut app, &tap);
    assert_eq!(app.track_menu().unwrap().track_id, app.tracks()[1].id);
    assert_eq!(app.current_index, playing);
    icons.unregister(&mut ui);
}

#[test]
fn playlist_gallery_creates_by_keyboard_and_opens_cards_at_compact_width() {
    use crate::ui_widgets::tokens::playlist;

    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    app.view = View::Playlists;
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let buttons = RefCell::new(Vec::new());
    let covers = RefCell::new(ArtworkGallery::default());
    let mut render = |app: &mut App, input: &Input| {
        let (w, h) = input.display_size();
        app.set_display_size(w, h);
        let mut editor_open = false;
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            chrome::main_content(
                app,
                frame,
                &icons,
                w,
                h,
                Language::English,
                Galleries {
                    current: None,
                    playlists: &covers,
                    queue: &ArtworkGallery::default(),
                    albums: &RefCell::new(ArtworkGallery::default()),
                    device: None,
                },
                None,
                &mut search,
                &mut dialog,
            );
            editor_open = dialog.is_open();
        });
        let snapshot = ui.snapshot().unwrap();
        buttons.replace(snapshot.accessibility_nodes());
        ui.activate(&snapshot).unwrap();
        assert!(
            ui.stats().overflow.is_empty(),
            "overflow at {w}: {:?}",
            ui.stats().overflow
        );
        editor_open
    };
    let size = (440.0, 580.0);
    let click = |x, y| {
        let mut press = Input::new(size, 1.0 / 60.0);
        press
            .set_cursor(x, y)
            .set_mouse_down(MouseButton::Left, true)
            .set_mouse_pressed(MouseButton::Left, true);
        let mut release = Input::new(size, 1.0 / 60.0);
        release
            .set_cursor(x, y)
            .set_mouse_released(MouseButton::Left, true);
        [press, release]
    };
    let idle = Input::new(size, 1.0 / 60.0);
    assert!(!render(&mut app, &idle));
    let new = buttons
        .borrow()
        .iter()
        .find(|node| node.name.as_deref() == Some("New Playlist"))
        .unwrap()
        .bounds;
    let [press, release] = click(new.x + new.w * 0.5, new.y + new.h * 0.5);
    render(&mut app, &press);
    assert!(render(&mut app, &release));
    let mut escape = Input::new(size, 1.0 / 60.0);
    escape.push_key(portico_app::ui::key::ESCAPE, true, false);
    render(&mut app, &escape);
    assert!(!render(&mut app, &idle));
    assert_eq!(app.playlists().len(), 0);
    render(&mut app, &press);
    assert!(render(&mut app, &release));
    let mut enter = Input::new(size, 1.0 / 60.0);
    enter.push_key(portico_app::ui::key::RETURN, true, false);
    assert!(render(&mut app, &enter));
    assert!(render(&mut app, &Input::new((268., size.1), 1.0 / 60.0)));
    assert_eq!(app.playlists().len(), 0);
    let mut input = Input::new(size, 1.0 / 60.0);
    input.set_text("  After Hours  ");
    render(&mut app, &input);
    assert!(kit::is_input_focused("playlist-name"));
    let clear = buttons
        .borrow()
        .iter()
        .find(|node| node.name.as_deref() == Some("Clear playlist name"))
        .expect("nonempty playlist field has a clear action")
        .bounds;
    for event in click(clear.x + clear.w * 0.5, clear.y + clear.h * 0.5) {
        assert!(render(&mut app, &event));
    }
    assert!(kit::is_input_focused("playlist-name"));
    assert!(render(&mut app, &enter));
    render(&mut app, &input);
    assert!(!render(&mut app, &enter));
    assert!(!kit::is_input_focused("playlist-name"));
    assert_eq!(app.playlists()[0].name, "After Hours");
    let first = app.selected_playlist_id();
    assert!(app.playlist_detail_open());
    let wide = Input::new((1128.0, size.1), 1.0 / 60.0);
    let first_card_width = || {
        buttons
            .borrow()
            .iter()
            .find(|node| node.name.as_deref() == Some("After Hours"))
            .expect("playlist card")
            .bounds
            .w
    };
    render(&mut app, &idle);
    let back = buttons
        .borrow()
        .iter()
        .find(|node| node.name.as_deref() == Some("Playlists"))
        .expect("playlist detail back button")
        .bounds;
    for event in click(back.x + back.w * 0.5, back.y + back.h * 0.5) {
        render(&mut app, &event);
    }
    assert!(!app.playlist_detail_open());
    render(&mut app, &wide);
    assert!(
        !buttons
            .borrow()
            .iter()
            .any(|node| node.name.as_deref() == Some("Play"))
    );
    let id = first.unwrap();
    let track = app.tracks()[1].id;
    assert!(app.add_track_to_playlist(id, track));
    assert!(app.add_track_to_playlist(id, app.tracks()[0].id));
    for label in ["Play", "Pause", "Play"] {
        render(&mut app, &idle);
        let rect = buttons
            .borrow()
            .iter()
            .find(|node| node.name.as_deref() == Some(label))
            .expect("card transport")
            .bounds;
        for input in click(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5) {
            render(&mut app, &input);
        }
        assert!(!app.playlist_detail_open());
        assert!(app.playlist_is_current(id));
        assert_eq!(app.current_track().unwrap().id, track);
        assert_eq!(app.queue_items().len(), 2);
        // The audio worker reports pause/resume asynchronously. Feed its state
        // back to the next frame without requiring a real audio device.
        if label == "Pause" {
            app.playback_state = wavora_domain::PlaybackState::Paused;
        }
    }
    render(&mut app, &wide);
    let single = first_card_width();
    assert!(
        (playlist::CARD_MIN..=playlist::CARD_MAX).contains(&single),
        "single card width {single}"
    );
    for i in 0..12 {
        assert!(app.create_playlist(&format!("Mix {i} {}", "歌单".repeat(20))));
        if i == 0 || i == 11 {
            app.close_playlist_detail();
            render(&mut app, &wide);
            assert!((first_card_width() - single).abs() < 1.0);
        }
    }
    for w in [268.0, 440.0, 1080.0, 1400.0, size.0] {
        assert!(!render(&mut app, &Input::new((w, size.1), 1.0 / 60.0)));
    }
    let requested = covers.borrow().requested_count();
    assert!(requested > 0 && requested < app.playlists().len());
    let [press, release] = click(120.0, 132.0);
    render(&mut app, &press);
    render(&mut app, &release);
    assert!(app.playlist_detail_open());
    assert_eq!(app.selected_playlist_id(), first);
    assert!(app.save_playlist_description(first.unwrap(), "Late night listening"));
    for w in [268.0, 320.0, 440.0, 490.0, 560.0, 700.0, 1080.0] {
        render(&mut app, &Input::new((w, size.1), 1.0 / 60.0));
        assert_eq!(covers.borrow().requested_count(), usize::from(w >= 490.0));
    }
    let mut activate = |app: &mut App, key: Key| {
        render(app, &idle);
        let label = text(Language::English, key);
        let rect = buttons
            .borrow()
            .iter()
            .rev()
            .find(|node| node.name.as_deref() == Some(label))
            .expect("playlist action")
            .bounds;
        let [press, release] = click(rect.x + rect.w / 2., rect.y + rect.h / 2.);
        render(app, &press);
        render(app, &release)
    };
    assert!(!activate(&mut app, Key::ShuffleAll));
    assert_eq!(app.playback_mode, PlaybackMode::Shuffle);
    assert!(app.selected_playlist_is_current());
    assert_eq!(app.queue_items().len(), 2);
    assert!(!activate(&mut app, Key::PlaylistActions));
    assert!(activate(&mut app, Key::ChangeCover));
    assert!(!activate(&mut app, Key::Cancel));
    assert!(!activate(&mut app, Key::PlaylistActions));
    assert!(activate(&mut app, Key::DeletePlaylist));
    assert_eq!(app.selected_playlist_id(), first);
    assert!(!activate(&mut app, Key::Cancel));
    assert_eq!(app.selected_playlist_id(), first);
    assert!(!activate(&mut app, Key::PlaylistActions));
    assert!(activate(&mut app, Key::DeletePlaylist));
    assert!(!activate(&mut app, Key::DeletePlaylist));
    assert!(!app.playlist_detail_open());
    assert!(app.playlists().iter().all(|list| Some(list.id) != first));
    icons.unregister(&mut ui);
}

#[test]
fn transient_toast_renders_in_top_right_without_overflow() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    app.set_toast("Reading media metadata…".to_string(), false);

    ui.frame(&input, |frame| {
        transient_toast(&app, frame, &app_icons, 1280.0, 800.0);
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "transient toast should render without UI overflow"
    );
}

#[test]
fn compact_search_accepts_immediate_typing_and_keeps_focus_after_clear() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let mut buf = TextBuf::new(256, "");
    let size = (280.0, 80.0);
    let mut render = |input: &Input| {
        let mut response = Response::default();
        ui.frame(input, |frame| {
            kit::begin_tooltip_frame();
            frame.set_theme(dark_theme());
            response = kit::search_field(
                frame,
                "library-search",
                &mut buf,
                "Search",
                "Clear search",
                &icons,
                size.0,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        let clear = snapshot
            .accessibility_nodes()
            .into_iter()
            .find(|node| node.name.as_deref() == Some("Clear search"))
            .map(|node| node.bounds);
        ui.activate(&snapshot).unwrap();
        assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
        (response, clear, buf.as_str().into_owned())
    };
    let idle = Input::new(size, 1.0 / 60.0);
    assert!(render(&idle).1.is_none());
    kit::request_search_focus();
    let mut typing = Input::new(size, 1.0 / 60.0);
    typing.set_text("test");
    let (edit, _, query) = render(&typing);
    assert!(edit.focused && edit.changed);
    assert_eq!(query, "test");
    let (edit, clear, _) = render(&idle);
    assert_eq!(edit.rect.h, control::SM);
    let clear = clear.expect("non-empty query has a localized clear action");
    for down in [true, false] {
        let mut click = Input::new(size, 1.0 / 60.0);
        click
            .set_cursor(clear.x + clear.w * 0.5, clear.y + clear.h * 0.5)
            .set_mouse_down(MouseButton::Left, down)
            .set_mouse_pressed(MouseButton::Left, down)
            .set_mouse_released(MouseButton::Left, !down);
        let (edit, _, query) = render(&click);
        if !down {
            assert!(edit.changed && edit.focused);
            assert_eq!(query, "");
        }
    }
    assert!(render(&idle).1.is_none());
    assert_eq!(render(&typing).2, "test");
    icons.unregister(&mut ui);
}

#[test]
fn empty_favorites_centers_browse_action_and_opens_songs() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(root.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    app.set_search("piano");
    let mut buf = TextBuf::new(256, &app.search);
    for (w, language) in [
        (268.0, Language::English),
        (1120.0, Language::SimplifiedChinese),
    ] {
        app.view = View::Favorites;
        let size = (w, 520.0);
        let mut render = |input: &Input| {
            ui.frame(input, |frame| {
                kit::begin_tooltip_frame();
                frame.set_theme(dark_theme());
                frame
                    .column()
                    .width(w)
                    .height(size.1)
                    .cross(Align::Stretch)
                    .gap(space::SM)
                    .show(|frame| {
                        library::library(
                            &mut app, frame, &icons, true, w, size.1, language, &mut buf,
                        );
                    });
            });
            let snapshot = ui.snapshot().unwrap();
            ui.activate(&snapshot).unwrap();
            assert!(ui.stats().overflow.is_empty(), "{:?}", ui.stats().overflow);
            let nodes = snapshot.accessibility_nodes();
            assert!(
                !nodes
                    .iter()
                    .any(|n| n.role == portico_app::ui::A11yRole::TextField
                        || n.name.as_deref() == Some(text(language, Key::Play)))
            );
            nodes
                .iter()
                .find(|n| n.name.as_deref() == Some(text(language, Key::BrowseSongs)))
                .unwrap()
                .bounds
        };
        let idle = Input::new(size, 1.0 / 60.0);
        render(&idle);
        let button = render(&idle);
        let x = button.x + button.w / 2.0;
        let y = button.y + button.h / 2.0;
        assert!((x - (w - CONTENT_PAD) / 2.0).abs() < 1.0, "{button:?}");
        assert!(y > size.1 * 0.5 && y < size.1 * 0.75, "{button:?}");
        let mut press = Input::new(size, 1.0 / 60.0);
        press.set_cursor(x, y);
        press.set_mouse_pressed(MouseButton::Left, true);
        press.set_mouse_down(MouseButton::Left, true);
        render(&press);
        let mut release = Input::new(size, 1.0 / 60.0);
        release.set_cursor(x, y);
        release.set_mouse_released(MouseButton::Left, true);
        render(&release);
        assert_eq!(app.view, View::Library);
        assert_eq!(app.search, "piano");
    }
    icons.unregister(&mut ui);
}

#[test]
fn collection_toolbar_fits_narrow_and_wide_panels_without_duplicate_titles() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let root = tempfile::tempdir().unwrap();
    let mut app = populated_library_app(root.path());
    let mut buf = TextBuf::new(256, "");
    let whitespace = " ".repeat(16);
    let long_query = "very long search text ".repeat(8);
    for w in [268.0, 395.0, 396.0, 600.0, 1120.0] {
        let input = Input::new((w, 520.0), 1.0 / 60.0);
        for (favorites, action, key) in [
            (false, Key::Import, Key::Songs),
            (true, Key::Play, Key::Favorites),
        ] {
            for query in ["", whitespace.as_str(), long_query.as_str()] {
                app.set_search(query);
                buf.set(query);
                for _ in 0..2 {
                    ui.frame(&input, |frame| {
                        kit::begin_tooltip_frame();
                        frame.set_theme(dark_theme());
                        frame
                            .column()
                            .width(w)
                            .height(520.0)
                            .cross(Align::Stretch)
                            .gap(space::SM)
                            .show(|frame| {
                                library::library(
                                    &mut app,
                                    frame,
                                    &icons,
                                    favorites,
                                    w,
                                    520.0,
                                    Language::English,
                                    &mut buf,
                                );
                            });
                    });
                    let snapshot = ui.snapshot().unwrap();
                    ui.activate(&snapshot).unwrap();
                    assert!(
                        ui.stats().overflow.is_empty(),
                        "w={w}, {key:?}: {:?}",
                        ui.stats().overflow
                    );
                    let nodes = snapshot.accessibility_nodes();
                    let find = |key| {
                        nodes
                            .iter()
                            .find(|n| n.name.as_deref() == Some(text(Language::English, key)))
                    };
                    assert!(find(key).is_none());
                    assert!(find(Key::AddMonitoredFolder).is_none());
                    assert!(find(Key::BrowseSongs).is_none());
                    let field = nodes
                        .iter()
                        .find(|n| n.role == portico_app::ui::A11yRole::TextField)
                        .expect("search field")
                        .bounds;
                    if favorites && w >= 1120.0 && query.is_empty() {
                        let count = nodes
                            .iter()
                            .find(|n| n.name.as_deref() == Some("5"))
                            .unwrap()
                            .bounds;
                        let unit = nodes
                            .iter()
                            .find(|n| n.name.as_deref() == Some("tracks"))
                            .unwrap()
                            .bounds;
                        assert!(count.h > unit.h);
                        assert!(count.x + count.w <= unit.x && unit.x < field.x);
                    }
                    let button = find(action).expect("toolbar action").bounds;
                    assert_eq!(field.h, control::SM);
                    assert_eq!(field.y, button.y);
                    assert!(field.x + field.w <= button.x);
                    assert!((button.x + button.w + CONTENT_PAD - w).abs() < 0.1);
                }
            }
        }
    }
    icons.unregister(&mut ui);
}

#[test]
fn library_renders_scanning_indicator_when_active() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    app.scanning = true;

    let mut search_buf = TextBuf::new(64, "");
    ui.frame(&input, |frame| {
        library::library(
            &mut app,
            frame,
            &app_icons,
            false,
            800.0,
            600.0,
            Language::English,
            &mut search_buf,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "scanning indicators should render cleanly without overflow"
    );
}

#[test]
fn library_scanning_indicator_does_not_leak_theme_fg() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    app.scanning = true;

    let mut search_buf = TextBuf::new(64, "");
    ui.frame(&input, |frame| {
        let base_theme = dark_theme();
        frame.set_theme(base_theme);
        let expected_fg = base_theme.fg();

        library::library(
            &mut app,
            frame,
            &app_icons,
            false,
            800.0,
            600.0,
            Language::English,
            &mut search_buf,
        );
        assert_eq!(
            frame.theme().fg(),
            expected_fg,
            "library scanning indicator must not leak accent fg into subsequent frame rendering"
        );
    });
}

fn dark_theme() -> portico_app::ui::Theme {
    use crate::ui_widgets::{Appearance, Palette};
    Palette::new(Appearance::Dark, wavora_visuals::DEFAULT_STAGE_ACCENT).theme()
}

#[test]
fn adjust_float_on_scroll_direction_and_clamping() {
    let mut ui = Ui::headless().expect("create headless ui");
    let input = Input::new((800.0, 600.0), 1.0 / 60.0);
    ui.frame(&input, |_frame| {
        let mut val = 0.5_f32;
        // Scroll up (+1.0) increases volume
        let changed = compose::adjust_float_on_scroll(1.0, &mut val, 0.0, 1.0, 0.05);
        assert!(changed);
        assert!(
            (val - 0.55).abs() < 1e-5,
            "scrolling up must increase value"
        );

        // Scroll down (-1.0) decreases volume
        let changed = compose::adjust_float_on_scroll(-1.0, &mut val, 0.0, 1.0, 0.05);
        assert!(changed);
        assert!(
            (val - 0.50).abs() < 1e-5,
            "scrolling down must decrease value"
        );

        // Zero scroll changes nothing
        let changed = compose::adjust_float_on_scroll(0.0, &mut val, 0.0, 1.0, 0.05);
        assert!(!changed);
        assert!((val - 0.50).abs() < 1e-5);

        // Clamping to max
        val = 0.98;
        compose::adjust_float_on_scroll(1.0, &mut val, 0.0, 1.0, 0.05);
        assert!((val - 1.0).abs() < 1e-5, "must clamp to max");

        // Clamping to min
        val = 0.02;
        compose::adjust_float_on_scroll(-1.0, &mut val, 0.0, 1.0, 0.05);
        assert!((val - 0.0).abs() < 1e-5, "must clamp to min");
    });
}

#[test]
fn visual_theme_rail_pops_all_ids() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((800.0, 600.0), 1.0 / 60.0);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    ui.frame(&input, |frame| {
        visuals::vfx_studio(
            &mut app,
            frame,
            &app_icons,
            800.0,
            600.0,
            Language::English,
            None,
            None,
        );
        let _ = frame.button("after-rail-test-button");
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "ID stack imbalance would cause arena overflow or corruption"
    );
}

#[test]
fn main_content_routes_settings_vfx_view() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((800.0, 600.0), 1.0 / 60.0);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.view = View::Settings;
    app.set_settings_category(SettingsCategory::Vfx);

    let mut search_buf = WindowUi::new("");
    let mut pl_buf = PlaylistDialog::default();
    ui.frame(&input, |frame| {
        let empty_playlists = RefCell::new(ArtworkGallery::default());
        let empty_queue = ArtworkGallery::default();
        let empty_albums = RefCell::new(ArtworkGallery::default());
        let galleries = Galleries {
            current: None,
            playlists: &empty_playlists,
            queue: &empty_queue,
            albums: &empty_albums,
            device: None,
        };
        chrome::main_content(
            &mut app,
            frame,
            &app_icons,
            800.0,
            600.0,
            Language::English,
            galleries,
            None,
            &mut search_buf,
            &mut pl_buf,
        );
    });
    assert!(ui.stats().overflow.is_empty());
}

// Optics scopes node IDs to their parents. Read the previous layout from
// inside that scope before rebuilding each scroll container.
thread_local! {
    static FOLDER_ACTIONS: std::cell::Cell<[Option<Rect>; 2]> = const { std::cell::Cell::new([None; 2]) };
    static SETTINGS_BOUNDS: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
}

pub(super) fn record_folder_actions(frame: &Frame) {
    FOLDER_ACTIONS
        .set(["settings-add-files", "settings-add-folder"].map(|id| frame.node_bounds(id)));
}

pub(super) fn record_settings_bounds(frame: &Frame, id: &str) {
    SETTINGS_BOUNDS.set(frame.node_bounds(id));
}

#[test]
fn settings_shell_preserves_gutters_across_tabs_and_viewports() {
    use crate::ui_widgets::{Appearance, Palette};
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().expect("create settings sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let config = AppConfig {
        library_roots: vec![root.join("music")],
        ..AppConfig::default()
    };
    let mut app =
        App::new(config, store, &[], SharedVisualState::default()).expect("create test app");

    app.view = View::Settings;
    let mut search = WindowUi::new("");
    let mut playlist = PlaylistDialog::default();
    let empty = RefCell::new(ArtworkGallery::default());
    let albums = RefCell::new(ArtworkGallery::default());
    let original = style::palette();
    // Resize the same tab across the breakpoint without resetting scroll/layout state.
    app.set_settings_category(SettingsCategory::Library);
    for w in [1280.0, 708.0, 707.0, 480.0, 360.0, 280.0, 720.0, 1024.0] {
        let input = Input::new((w, 600.0), 1.0 / 60.0);
        for _ in 0..2 {
            ui.frame(&input, |frame| {
                frame.set_theme(original.theme());
                chrome::main_content(
                    &mut app,
                    frame,
                    &app_icons,
                    w,
                    600.0,
                    Language::English,
                    Galleries {
                        current: None,
                        playlists: &empty,
                        queue: &ArtworkGallery::default(),
                        albums: &albums,
                        device: None,
                    },
                    None,
                    &mut search,
                    &mut playlist,
                );
            });
        }
        for bounds in FOLDER_ACTIONS.take() {
            let button = bounds.expect("missing action after resizing library settings");
            assert!(
                button.w > control::SM
                    && button.h >= control::SM
                    && button.x >= settings::PAGE_PAD
                    && button.x + button.w <= w - settings::PAGE_PAD,
                "{w} {button:?}"
            );
        }
    }
    for appearance in [Appearance::Dark, Appearance::Light] {
        let palette = Palette::new(appearance, wavora_visuals::DEFAULT_STAGE_ACCENT);
        style::install(palette);
        for (w, h) in [(1280.0, 800.0), (700.0, 600.0), (480.0, 360.0)] {
            let input = Input::new((w, h), 1.0 / 60.0);
            for language in [Language::English, Language::SimplifiedChinese] {
                for (category, _, _) in settings::CATEGORIES {
                    app.set_settings_category(category);
                    SETTINGS_BOUNDS.set(None);
                    FOLDER_ACTIONS.set([None; 2]);
                    let vfx = category == SettingsCategory::Vfx;
                    for _ in 0..2 {
                        ui.frame(&input, |frame| {
                            frame.set_theme(palette.theme());
                            chrome::main_content(
                                &mut app,
                                frame,
                                &app_icons,
                                w,
                                h,
                                language,
                                Galleries {
                                    current: None,
                                    playlists: &empty,
                                    queue: &ArtworkGallery::default(),
                                    albums: &albums,
                                    device: None,
                                },
                                None,
                                &mut search,
                                &mut playlist,
                            );
                        });
                    }
                    let context = format!("{appearance:?} {language:?} {category:?} {w}x{h}");
                    assert!(
                        ui.stats().overflow.is_empty(),
                        "{context}: {:?}",
                        ui.stats().overflow
                    );
                    let rect = SETTINGS_BOUNDS
                        .take()
                        .unwrap_or_else(|| panic!("{context}: missing scroll area"));
                    let pad = settings::PAGE_PAD;
                    if category == SettingsCategory::Library {
                        let [files, folder] = FOLDER_ACTIONS.take().map(|bounds| {
                            bounds.unwrap_or_else(|| panic!("{context}: missing action"))
                        });
                        for button in [files, folder] {
                            assert!(
                                button.w > control::SM
                                    && button.h >= control::SM
                                    && button.x >= rect.x
                                    && button.x + button.w <= rect.x + rect.w - pad + 1.0
                                    && button.y >= rect.y
                                    && button.y + button.h <= rect.y + rect.h,
                                "{context}: {button:?} outside {rect:?}"
                            );
                        }
                        assert!(files.x + files.w <= folder.x || files.y + files.h <= folder.y);
                    }
                    let right = if vfx { w - pad } else { w };
                    assert!((rect.x + rect.w - right).abs() < 1.0, "{context}: {rect:?}");
                    assert!(
                        (rect.y + rect.h - h + pad).abs() < 1.0,
                        "{context}: {rect:?}"
                    );
                    let stacked = w - pad * 2.0 < 660.0;
                    if !vfx || !stacked {
                        let top = pad + control::TAB_BAR + space::LG;
                        assert!((rect.y - top).abs() < 1.0, "{context}: {rect:?}");
                    }
                    if !vfx || stacked {
                        assert!((rect.x - pad).abs() < 1.0, "{context}: {rect:?}");
                    }
                }
            }
        }
    }
    style::install(original);
    app_icons.unregister(&mut ui);
}

#[test]
fn settings_state_mutations_and_actions() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let config = AppConfig {
        library_roots: vec![root.join("rock"), root.join("jazz")],
        volume: 0.8,
        playback_mode: PlaybackMode::Sequential,
        playback_speed: PlaybackSpeed::NORMAL,
        ..AppConfig::default()
    };

    let mut app =
        App::new(config, store, &[], SharedVisualState::default()).expect("create test app");

    assert_eq!(app.stage_text_edge(), wavora_app::StageTextEdge::None);
    app.set_stage_text_edge(wavora_app::StageTextEdge::HighContrast);
    assert_eq!(
        app.stage_text_edge(),
        wavora_app::StageTextEdge::HighContrast
    );

    // Test volume mutation & mute logic
    app.volume = 0.0;
    app.apply_volume();
    assert!(app.volume.abs() < f32::EPSILON);

    // Test playback mode mutation
    app.set_playback_mode(PlaybackMode::Shuffle);
    assert_eq!(app.playback_mode, PlaybackMode::Shuffle);

    // Test playback speed mutation
    app.set_playback_speed(PlaybackSpeed::DOUBLE);
    assert_eq!(app.playback_speed, PlaybackSpeed::DOUBLE);

    app.set_time_stretch_mode(TimeStretchMode::Tape);
    app.set_eq_preamp(-3.0);
    app.reset_playback_and_effects();
    let defaults = AppConfig::default();
    assert_eq!(app.volume, defaults.volume);
    assert_eq!(app.playback_mode, defaults.playback_mode);
    assert_eq!(app.playback_speed, defaults.playback_speed);
    assert_eq!(app.time_stretch_mode, defaults.time_stretch_mode);
    assert_eq!(app.audio_effects, defaults.audio_effects);
    assert_eq!(
        app.stage_text_edge(),
        wavora_app::StageTextEdge::HighContrast
    );

    // Test library root removal (roots are sorted by normalize())
    let removed = app.remove_library_root(0);
    assert_eq!(removed, Some(root.join("jazz")));
    assert_eq!(app.library_roots().len(), 1);
    assert_eq!(app.library_roots()[0], root.join("rock"));

    assert_eq!(app.settings_category, SettingsCategory::Interface);
    assert_eq!(
        settings::CATEGORIES.map(|(category, _, _)| category),
        [
            SettingsCategory::Interface,
            SettingsCategory::Library,
            SettingsCategory::Sfx,
            SettingsCategory::Vfx,
        ]
    );
    for (category, _, _) in settings::CATEGORIES {
        app.set_settings_category(category);
        assert_eq!(app.settings_category, category);
    }
}

/// The row menu must survive the frame that opened it and stay gone once
/// lens dismisses it.
///
/// This is the contract easiest to get backwards. lens hides placed
/// transients in `lens_end`, *after* the build, so a UI layer that re-opened
/// the popup on every frame in which it still saw app state would resurrect
/// the very menu the user dismissed by clicking outside. The test drives the
/// real sequence — open frame, held frame, press-outside frame — through the
/// real headless context, so flipping that ownership fails here.
#[test]
fn track_row_menu_opens_persists_and_stays_dismissed() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    // Put one track in the catalog the way the app does: a catalogue row plus
    // the scan observation that produced it. Seeding `App` with it through a
    // real `Catalog` keeps this test on the same path as a launch, which is
    // also what makes it catch a library whose derived indexes were not
    // seeded alongside the tracks.
    let track_id = {
        let mut catalog =
            wavora_library::Catalog::open(store.catalog_path()).expect("open catalog");
        let mut signature = [0_u8; 32];
        signature[0] = 1;
        let scanned = wavora_media::ScannedTrack {
            track: Track {
                id: TrackId::new(),
                uri: "file:///music/menu-test.flac".to_owned(),
                title: "Menu Test".to_owned(),
                artist: "Artist".to_owned(),
                album: "Album".to_owned(),
                duration_ms: 1_000,
                codec: "FLAC".to_owned(),
                favorite: false,
                available: true,
                artwork_hash: None,
            },
            path: std::path::PathBuf::from("/music/menu-test.flac"),
            file: wavora_media::FileIdentity {
                device: Some(1),
                inode: Some(1),
                size_bytes: 1_000,
                modified_ns: 1,
            },
            audio_signature: signature,
            acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(1, Vec::new()),
        };
        let id = scanned.track.id;
        catalog
            .reconcile_batch(std::slice::from_ref(&scanned))
            .expect("seed catalog");
        id
    };
    // Rebuild the app on top of the seeded catalog: `App::new` is what loads
    // the tracks the frames below render.
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    assert_eq!(
        app.tracks().len(),
        1,
        "the seeded track must reach the app's catalogue"
    );

    // Frame 0: nothing open, nothing painted.
    let idle = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    ui.frame(&idle, |frame| {
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });
    assert_eq!(app.track_menu(), None, "no click yet, so no menu");

    // Frame 1: the row's right-click opens it. The anchor is the row rect the
    // table reported; the app stores it as plain numbers.
    let anchor = Rect {
        x: 40.0,
        y: 120.0,
        w: 320.0,
        h: 46.0,
    };
    ui.frame(&idle, |frame| {
        open_track_row_menu(&mut app, track_id, anchor);
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });
    assert_eq!(
        app.track_menu().map(|menu| menu.track_id),
        Some(track_id),
        "the menu must name the row it was opened on"
    );
    assert!(
        app.track_menu()
            .is_some_and(|menu| menu.anchor == (40.0, 120.0, 320.0, 46.0)),
        "the anchor must be the row rect, not a recomputed guess"
    );

    // Frame 2: still open with no input. The popup is a retained transient,
    // and the app flag must not be cleared merely because a frame passed.
    ui.frame(&idle, |frame| {
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });
    assert!(
        app.track_menu().is_some(),
        "an untouched menu must stay open across frames"
    );
    // The popup must actually paint, and its damage must be *localized*. A
    // `context_menu` that silently drew nothing would satisfy every state
    // assertion above while showing the user an empty rectangle; a menu that
    // reported the whole display would pass a mere "non-empty" check while
    // giving up the very property ADR-0143 added.
    //
    // The damage arrives as a set: the closed menu is a placed band, and a
    // placed band reports its own region instead of being unioned into a
    // display-sized box. Union here, at the consumer that needs one rect —
    // collapsing inside the producer would merge unrelated regions before any
    // consumer could use them.
    let mut regions = [Rect::default(); 8];
    let count = ui.damage_rects(&mut regions);
    assert!(count > 0, "an open menu must produce frame damage");
    let damage = regions[..count.min(regions.len())]
        .iter()
        .fold(Rect::default(), |acc, region| Rect {
            x: acc.x.min(region.x),
            y: acc.y.min(region.y),
            w: acc.w.max(region.x + region.w) - acc.x.min(region.x),
            h: acc.h.max(region.y + region.h) - acc.y.min(region.y),
        });
    assert!(
        damage.x <= anchor.x + anchor.w && damage.x + damage.w >= anchor.x,
        "the menu's damage {damage:?} must overlap its anchor {anchor:?}"
    );
    // A localized report cannot cover the entire 1280x800 display: the menu
    // sits in one corner of it. Anything close to full output means the
    // damage walk regressed to reporting arranged boxes.
    assert!(
        damage.w < 1_280.0 || damage.h < 800.0,
        "menu damage {damage:?} spans the whole display — damage is no longer localized"
    );

    // Frame 3: a left press far outside the popup. lens dismisses the
    // transient during `lens_end`; the next build must observe that and drop
    // the app's record rather than re-opening it.
    let mut outside = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    outside.set_cursor(1_240.0, 780.0);
    outside.set_mouse_down(MouseButton::Left, true);
    outside.set_mouse_pressed(MouseButton::Left, true);
    ui.frame(&outside, |frame| {
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });

    let mut release = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    release.set_cursor(1_240.0, 780.0);
    release.set_mouse_released(MouseButton::Left, true);
    ui.frame(&release, |frame| {
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });
    assert_eq!(
        app.track_menu(),
        None,
        "lens dismissed the popup, so the app's record must follow it out"
    );

    // The pixels the popup occupied must be reported as damaged, or they stay
    // on screen until an unrelated full repaint crosses them. A dismissed
    // popup is a *departed* node, which the damage walk reaches only because
    // the stack sweeps leaving nodes explicitly; this assertion is what makes
    // that behaviour a contract rather than an implementation detail the pin
    // could silently lose.
    let mut vacated = [Rect::default(); 8];
    let count = ui.damage_rects(&mut vacated);
    assert!(
        count > 0,
        "hiding the popup must damage the region it vacated"
    );
    let vacated =
        vacated[..count.min(vacated.len())]
            .iter()
            .fold(Rect::default(), |acc, region| Rect {
                x: acc.x.min(region.x),
                y: acc.y.min(region.y),
                w: acc.w.max(region.x + region.w) - acc.x.min(region.x),
                h: acc.h.max(region.y + region.h) - acc.y.min(region.y),
            });
    assert!(
        vacated.x < damage.x + damage.w
            && vacated.x + vacated.w > damage.x
            && vacated.y < damage.y + damage.h
            && vacated.y + vacated.h > damage.y,
        "the erased popup at {vacated:?} must be reported against where it was drawn {damage:?}"
    );
    assert!(
        vacated.w < 1_280.0 || vacated.h < 800.0,
        "vacated damage {vacated:?} spans the whole display — departure damage is not localized"
    );
}

/// An unknown track cannot open a menu: every item would resolve to nothing.
#[test]
fn track_row_menu_refuses_a_track_outside_the_catalog() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    let idle = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    ui.frame(&idle, |frame| {
        open_track_row_menu(
            &mut app,
            TrackId::new(),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 40.0,
            },
        );
        track_row_menu(&mut app, frame, &app_icons, Language::English);
    });

    assert_eq!(
        app.track_menu(),
        None,
        "a menu with no resolvable track must not be recorded"
    );
}

#[test]
fn compact_queue_item_is_square_and_horizontally_symmetric_inside_panel() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let theme = palette().theme();
    let reserve = crate::ui_widgets::scrollbar_reserve(&theme);
    assert!(
        (reserve - crate::ui_widgets::SCROLLBAR_RESERVE).abs() < 1e-4,
        "theme scrollbar reserve ({reserve}) must match SCROLLBAR_RESERVE ({})",
        crate::ui_widgets::SCROLLBAR_RESERVE
    );
    assert!(
        QUEUE_COMPACT_PANEL_PAD >= reserve,
        "compact queue panel pad ({QUEUE_COMPACT_PANEL_PAD}) must cover scrollbar reserve ({reserve})"
    );

    for track_count in [1_usize, 12_usize] {
        let dir = tempfile::tempdir().expect("create tempdir");
        let root = dir.path();
        let store = PersistenceStore::in_dir(root);
        {
            let mut catalog =
                wavora_library::Catalog::open(store.catalog_path()).expect("open catalog");
            let scanned: Vec<wavora_media::ScannedTrack> = (0..track_count)
                .map(|i| {
                    let mut signature = [0_u8; 32];
                    signature[0] = (i as u8).wrapping_add(2);
                    wavora_media::ScannedTrack {
                        track: Track {
                            id: TrackId::new(),
                            uri: format!("file:///music/track-{i}.flac"),
                            title: format!("Track {i}"),
                            artist: "Ed Sheeran".to_owned(),
                            album: "Divide".to_owned(),
                            duration_ms: 263_000,
                            codec: "FLAC".to_owned(),
                            favorite: false,
                            available: true,
                            artwork_hash: None,
                        },
                        path: std::path::PathBuf::from(format!("/music/track-{i}.flac")),
                        file: wavora_media::FileIdentity {
                            device: Some(1),
                            inode: Some(i as u64 + 2),
                            size_bytes: 2_000,
                            modified_ns: i as i64 + 2,
                        },
                        audio_signature: signature,
                        acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(
                            i as u32 + 2,
                            Vec::new(),
                        ),
                    }
                })
                .collect();
            catalog.reconcile_batch(&scanned).expect("seed catalog");
        }
        let mut app = App::new(
            AppConfig::default(),
            store,
            &[],
            SharedVisualState::default(),
        )
        .expect("create test app");
        assert_eq!(
            app.queue_items().len(),
            track_count,
            "seeded tracks must populate queue"
        );
        let empty_queue = ArtworkGallery::default();

        let render_panel = |ui: &mut Ui,
                            app: &mut App,
                            layout: QueueLayout,
                            cursor: Option<(f32, f32)>|
         -> (bool, Rect) {
            let mut input = Input::new((layout.width(), 400.0), 1.0 / 60.0);
            if let Some((x, y)) = cursor {
                input.set_cursor(x, y);
            }
            ui.frame(&input, |frame| {
                frame.set_theme(theme);
                queue_panel(
                    app,
                    frame,
                    &app_icons,
                    400.0,
                    Language::English,
                    &empty_queue,
                    layout,
                );
            });
            let snap = ui.snapshot().expect("snapshot queue");
            ui.activate(&snap).expect("activate queue");
            assert!(
                ui.stats().overflow.is_empty(),
                "queue ({layout:?}) with {track_count} tracks must not overflow: {:?}",
                ui.stats().overflow
            );
            (
                queue::last_queue_item_0_hovered(),
                queue::last_queue_item_0_rect(),
            )
        };

        // Settle layout inside the real `queue_panel` + `queue-scroll` tree.
        render_panel(&mut ui, &mut app, QueueLayout::ArtworkOnly, None);
        let (_, rect) = render_panel(&mut ui, &mut app, QueueLayout::ArtworkOnly, None);

        let left = QUEUE_COMPACT_PANEL_PAD;
        let right = QUEUE_COMPACT_WIDTH - QUEUE_COMPACT_PANEL_PAD;
        let top = QUEUE_COMPACT_PANEL_PAD;
        let bottom = QUEUE_COMPACT_PANEL_PAD + QUEUE_COMPACT_ITEM_SIZE;
        let mid_x = f32::midpoint(left, right);
        let mid_y = f32::midpoint(top, bottom);

        assert!(
            (rect.x - left).abs() < 1e-3
                && (rect.y - top).abs() < 1e-3
                && (rect.w - QUEUE_COMPACT_ITEM_SIZE).abs() < 1e-3
                && (rect.h - QUEUE_COMPACT_ITEM_SIZE).abs() < 1e-3,
            "track_count={track_count}: compact queue item rect {rect:?} must be exact square {QUEUE_COMPACT_ITEM_SIZE}x{QUEUE_COMPACT_ITEM_SIZE} at ({left}, {top})"
        );
        assert!(
            ((right - left) - QUEUE_COMPACT_ITEM_SIZE).abs() < 1e-3,
            "compact width minus symmetric panel padding must equal QUEUE_COMPACT_ITEM_SIZE"
        );

        // Probe ±1px around all four edges of the real rendered item to confirm
        // square dimensions and exact horizontal symmetry inside `queue_panel`,
        // both without scroll overflow (1 track) and with vertical scroll
        // overflow (12 tracks, where Optics reserves the trailing scrollbar gutter).
        for (label, pos, expected_hovered) in [
            ("outside left margin", (left - 1.0, mid_y), false),
            ("inside left edge", (left + 1.0, mid_y), true),
            ("inside right edge", (right - 1.0, mid_y), true),
            ("outside right margin", (right + 1.0, mid_y), false),
            ("outside top margin", (mid_x, top - 1.0), false),
            ("inside top edge", (mid_x, top + 1.0), true),
            ("inside bottom edge", (mid_x, bottom - 1.0), true),
            ("outside bottom edge", (mid_x, bottom + 1.0), false),
        ] {
            let (hovered, _) = render_panel(&mut ui, &mut app, QueueLayout::ArtworkOnly, Some(pos));
            assert_eq!(
                hovered, expected_hovered,
                "track_count={track_count}: {label} at {pos:?} should have hovered={expected_hovered}"
            );
        }

        // Also verify Detailed mode stays unclipped and overflow-free under vertical scroll.
        render_panel(&mut ui, &mut app, QueueLayout::Detailed, None);
        let (_, detailed_rect) = render_panel(&mut ui, &mut app, QueueLayout::Detailed, None);
        let detailed_max_right = QUEUE_PANEL_WIDTH - reserve;
        assert!(
            detailed_rect.x + detailed_rect.w <= detailed_max_right + 1e-3,
            "track_count={track_count}: detailed queue item right ({}) must clear scrollbar gutter ({detailed_max_right})",
            detailed_rect.x + detailed_rect.w
        );
    }
}

#[test]
fn current_queue_title_has_room_next_to_playback_indicator() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let width = QueueLayout::Detailed.width();
    let title = "Song title ".repeat(32);
    let mut render = |playback| {
        ui.frame(&Input::new((width, 120.), 1. / 60.), |frame| {
            frame
                .column()
                .width(width)
                .cross(Align::Stretch)
                .show(|frame| {
                    queue_item(
                        frame,
                        &icons,
                        QueueItem {
                            position: 0,
                            title: &title,
                            metadata: Some("Artist"),
                            artwork: None,
                            playback,
                            context_target: true,
                        },
                        QueueLayout::Detailed,
                        false,
                    );
                });
        });
        let snap = ui.snapshot().unwrap();
        let label = snap
            .accessibility_nodes()
            .into_iter()
            .rev()
            .find(|n| n.name.as_deref() == Some(title.as_str()))
            .unwrap()
            .bounds;
        ui.activate(&snap).unwrap();
        assert!(label.w > 0. && label.x + label.w <= width, "{label:?}");
        label
    };
    let idle = render(kit::PlaybackMark::None);
    let paused = render(kit::PlaybackMark::Paused);
    assert!(paused.x > idle.x && paused.w < idle.w);
    assert_eq!(paused, render(kit::PlaybackMark::Playing(1200)));
}

#[test]
fn queue_item_artwork_play_overlay_preserves_hover_and_click() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);

    for layout in [QueueLayout::Detailed, QueueLayout::ArtworkOnly] {
        let width = layout.width();
        let mut rect = Rect::default();
        let idle = Input::new((width, 120.0), 1.0 / 60.0);
        for _ in 0..2 {
            ui.frame(&idle, |frame| {
                let response = queue_item(
                    frame,
                    &app_icons,
                    QueueItem {
                        position: 7,
                        title: "困獸之鬥",
                        metadata: Some("周杰倫 · 七里香"),
                        artwork: None,
                        playback: kit::PlaybackMark::None,
                        context_target: false,
                    },
                    layout,
                    false,
                );
                rect = response.rect;
            });
            let snap = ui.snapshot().expect("snapshot queue item");
            ui.activate(&snap).expect("activate queue item");
        }

        let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        // Frame 1: hover over the item so the dimmed artwork play overlay mounts.
        let mut hover = Input::new((width, 120.0), 1.0 / 60.0);
        hover.set_cursor(cx, cy);
        let mut hovered = false;
        ui.frame(&hover, |frame| {
            let response = queue_item(
                frame,
                &app_icons,
                QueueItem {
                    position: 7,
                    title: "困獸之鬥",
                    metadata: Some("周杰倫 · 七里香"),
                    artwork: None,
                    playback: kit::PlaybackMark::None,
                    context_target: false,
                },
                layout,
                false,
            );
            hovered = response.hovered;
        });
        let snap = ui.snapshot().expect("snapshot queue hover");
        ui.activate(&snap).expect("activate queue hover");
        assert!(hovered, "{layout:?}: queue item should report hovered");

        // Frame 2: press while the overlay is visible.
        let mut press = Input::new((width, 120.0), 1.0 / 60.0);
        press.set_cursor(cx, cy);
        press.set_mouse_down(MouseButton::Left, true);
        press.set_mouse_pressed(MouseButton::Left, true);
        ui.frame(&press, |frame| {
            let _ = queue_item(
                frame,
                &app_icons,
                QueueItem {
                    position: 7,
                    title: "困獸之鬥",
                    metadata: Some("周杰倫 · 七里香"),
                    artwork: None,
                    playback: kit::PlaybackMark::None,
                    context_target: false,
                },
                layout,
                false,
            );
        });
        let snap = ui.snapshot().expect("snapshot queue press");
        ui.activate(&snap).expect("activate queue press");

        // Frame 3: release to confirm click fires through the artwork overlay.
        let mut release = Input::new((width, 120.0), 1.0 / 60.0);
        release.set_cursor(cx, cy);
        release.set_mouse_released(MouseButton::Left, true);
        let mut clicked = false;
        ui.frame(&release, |frame| {
            let response = queue_item(
                frame,
                &app_icons,
                QueueItem {
                    position: 7,
                    title: "困獸之鬥",
                    metadata: Some("周杰倫 · 七里香"),
                    artwork: None,
                    playback: kit::PlaybackMark::None,
                    context_target: false,
                },
                layout,
                false,
            );
            clicked = response.clicked;
        });
        let snap = ui.snapshot().expect("snapshot queue release");
        ui.activate(&snap).expect("activate queue release");
        assert!(
            clicked,
            "{layout:?}: clicking queue item with play overlay visible must trigger click"
        );
        assert!(
            ui.stats().overflow.is_empty(),
            "{layout:?}: queue item with overlay overflowed: {:?}",
            ui.stats().overflow
        );
    }
}

fn populated_library_app(root: &std::path::Path) -> App {
    let store = PersistenceStore::in_dir(root);
    {
        let mut catalog =
            wavora_library::Catalog::open(store.catalog_path()).expect("open catalog");
        let batch: Vec<wavora_media::ScannedTrack> = (0_u8..10)
            .map(|i| {
                let path = format!("/music/artist-{i}/song-{i:02}.flac");
                let mut signature = [0_u8; 32];
                signature[0] = i + 1;
                wavora_media::ScannedTrack {
                    track: Track {
                        id: TrackId::new(),
                        uri: format!("file://{path}"),
                        title: format!("Song {i}"),
                        artist: format!("Artist {i}"),
                        album: format!("Album {}", i / 3),
                        duration_ms: 210_000,
                        codec: "FLAC".to_owned(),
                        favorite: i % 2 == 0,
                        available: true,
                        artwork_hash: None,
                    },
                    path: std::path::PathBuf::from(&path),
                    file: wavora_media::FileIdentity {
                        device: Some(1),
                        inode: Some(u64::from(i) + 1),
                        size_bytes: 1_000,
                        modified_ns: 1,
                    },
                    audio_signature: signature,
                    acoustic_fingerprint: wavora_media::AcousticFingerprint::from_parts(
                        1,
                        Vec::new(),
                    ),
                }
            })
            .collect();
        catalog.reconcile_batch(&batch).expect("seed catalog");
        for (i, item) in batch.iter().enumerate() {
            if i % 2 == 0 {
                catalog
                    .set_favorite(item.track.id, true)
                    .expect("seed favorite");
            }
        }
        for (i, item) in batch.iter().take(4).enumerate() {
            for _ in 0..=(3 - i) {
                catalog.record_played(item.track.id).expect("record play");
            }
        }
    }

    App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app")
}

#[test]
fn home_renders_daily_mix_quick_actions_and_track_grids() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let mut app = populated_library_app(root);

    assert_eq!(app.tracks().len(), 10);
    assert_eq!(app.favorite_count(), 5);
    assert_eq!(app.recent.len(), 4);
    // Tracks were played 4, 3, 2, 1 times; Most Played requires play_count >= 2.
    assert_eq!(app.most_played.len(), 3);
    let initial_mix = app.daily_mix().to_vec();
    assert_eq!(initial_mix.len(), 10);

    // Refresh persists across app restart on the same local day.
    app.refresh_daily_mix();
    let refreshed_mix = app.daily_mix().to_vec();
    assert_ne!(initial_mix, refreshed_mix);
    let store_reopen = PersistenceStore::in_dir(root);
    let mut reopened = App::new(
        AppConfig::default(),
        store_reopen,
        &[],
        SharedVisualState::default(),
    )
    .expect("reopen test app");
    assert_eq!(reopened.daily_mix(), refreshed_mix.as_slice());

    // Toggling favorite updates O(1) favorite_count without mutating today's mix.
    let target_id = app.tracks()[0].id;
    let before_fav = app.favorite_count();
    app.toggle_favorite(target_id);
    assert_ne!(app.favorite_count(), before_fav);
    assert_eq!(app.daily_mix(), refreshed_mix.as_slice());

    let playlists = RefCell::new(ArtworkGallery::<PlaylistId>::default());
    let queue = ArtworkGallery::<TrackId>::default();
    let albums = RefCell::new(ArtworkGallery::<u64>::default());
    let galleries = Galleries {
        current: None,
        playlists: &playlists,
        queue: &queue,
        albums: &albums,
        device: None,
    };

    for (w, h) in [(1_024.0, 720.0), (540.0, 720.0)] {
        let input = Input::new((w, h), 1.0 / 60.0);
        for language in [Language::English, Language::SimplifiedChinese] {
            ui.frame(&input, |frame| {
                home::home(
                    &mut app, frame, &app_icons, w, h, language, galleries, &mut 0.0,
                );
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "home overflowed at {w}x{h} ({language:?}): {:?}",
                ui.stats().overflow
            );
        }
    }

    // Follow both links through their actual hit boxes, including the
    // nested Home scroll region and the recent page's header.
    app.view = View::Home;
    let size = (1024.0, 720.0);
    let mut search = WindowUi::new("");
    let mut dialog = PlaylistDialog::default();
    let mut render = |app: &mut App, input: &Input| {
        let size = input.display_size();
        ui.frame(input, |frame| {
            chrome::main_content(
                app,
                frame,
                &app_icons,
                size.0,
                size.1,
                Language::English,
                galleries,
                None,
                &mut search,
                &mut dialog,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        ui.activate(&snapshot).unwrap();
        snapshot.accessibility_nodes()
    };
    for (key, expected) in [(Key::SeeAll, View::Recent), (Key::Home, View::Home)] {
        let nodes = render(&mut app, &Input::new(size, 1.0 / 60.0));
        let label = text(Language::English, key);
        let rect = nodes
            .iter()
            .find(|node| node.name.as_deref() == Some(label))
            .expect("page link")
            .bounds;
        for down in [true, false] {
            let mut input = Input::new(size, 1.0 / 60.0);
            input
                .set_cursor(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
                .set_mouse_down(MouseButton::Left, down)
                .set_mouse_pressed(MouseButton::Left, down)
                .set_mouse_released(MouseButton::Left, !down);
            render(&mut app, &input);
        }
        assert_eq!(app.view, expected);
    }

    // At the end of the page the final tile needs only the bottom inset.
    let size = (1024., 480.);
    let last_title = app.most_played.last().unwrap().track.title.clone();
    let mut scroll = Input::new(size, 1.0 / 60.0);
    scroll.set_cursor(300., 400.).set_scroll_pixels(0., -2000.);
    render(&mut app, &Input::new(size, 1. / 60.));
    render(&mut app, &scroll);
    let nodes = render(&mut app, &Input::new(size, 1. / 60.));
    let bottom = nodes
        .iter()
        .filter(|n| n.name.as_ref() == Some(&last_title))
        .map(|n| n.bounds.y + n.bounds.h)
        .reduce(f32::max)
        .unwrap();
    assert!(
        (size.1 - bottom - CONTENT_PAD).abs() < 1.0,
        "last tile ends at {bottom}"
    );

    app_icons.unregister(&mut ui);
}

#[test]
fn lyrics_card_width_is_elastic_and_respects_ceiling_and_viewport() {
    // Desktop: fits configured ceiling exactly.
    assert!((lyrics::elastic_card_width(440.0, 720.0, 340.0, true) - 340.0).abs() < f32::EPSILON);
    // Narrow column: elastically shrinks to available width.
    assert!((lyrics::elastic_card_width(260.0, 720.0, 380.0, true) - 260.0).abs() < f32::EPSILON);
    // Short viewport with square cover: shrinks so cover + controls never clip.
    let short_w = lyrics::elastic_card_width(440.0, 420.0, 380.0, true);
    assert!((160.0..380.0).contains(&short_w));
    assert!(lyrics::estimate_lyrics_card_height(short_w, true, true) <= 420.0);
    // Without cover card, short viewport does not unnecessarily shrink width.
    assert!((lyrics::elastic_card_width(440.0, 420.0, 380.0, false) - 380.0).abs() < f32::EPSILON);
}

#[test]
fn lyrics_anchor_origin_handles_nine_points_and_clamped_offsets() {
    use wavora_visuals::vfx::{AlignX, AlignY, SlotPlacement};

    let area_w = 800.0;
    let area_h = 600.0;
    let child_w = 300.0;
    let child_h = 400.0;

    let top_left = SlotPlacement {
        align_x: AlignX::Start,
        align_y: AlignY::Start,
        offset_x: 0.0,
        offset_y: 0.0,
        max_width: None,
    };
    assert_eq!(
        lyrics::resolve_anchored_origin(area_w, area_h, child_w, child_h, top_left),
        (0.0, 0.0)
    );

    let centered = SlotPlacement {
        align_x: AlignX::Center,
        align_y: AlignY::Center,
        offset_x: 40.0,
        offset_y: -30.0,
        max_width: None,
    };
    assert_eq!(
        lyrics::resolve_anchored_origin(area_w, area_h, child_w, child_h, centered),
        (290.0, 70.0)
    );

    let clamped_bottom_right = SlotPlacement {
        align_x: AlignX::End,
        align_y: AlignY::End,
        offset_x: 200.0,
        offset_y: 200.0,
        max_width: None,
    };
    assert_eq!(
        lyrics::resolve_anchored_origin(area_w, area_h, child_w, child_h, clamped_bottom_right),
        (500.0, 200.0)
    );
}

#[test]
fn lyrics_elastic_stage_renders_without_overflow_across_placements() {
    use wavora_visuals::vfx::{
        AiryDeckConfig, AlignX, AlignY, DeckSpec, DeckStyle, DockDeckConfig, LyricsSpec,
        LyricsStyle, PresentationLayout, SlotPlacement, VfxPresentationSpec,
    };

    let mut ui = Ui::headless().expect("headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().expect("create UI sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.open_lyrics_sheet_immediate();

    let presentations = [
        VfxPresentationSpec {
            layout: Some(PresentationLayout::Split),
            deck: DeckSpec::positioned(
                Some(DeckStyle::Airy(AiryDeckConfig::default())),
                SlotPlacement {
                    align_x: AlignX::Start,
                    align_y: AlignY::Center,
                    offset_x: 0.0,
                    offset_y: 0.0,
                    max_width: Some(340.0),
                },
            ),
            ..VfxPresentationSpec::default()
        }
        .resolve(),
        VfxPresentationSpec {
            layout: Some(PresentationLayout::Split),
            deck: DeckSpec::positioned(
                Some(DeckStyle::Airy(AiryDeckConfig {
                    serif: false,
                    progress: false,
                    ..AiryDeckConfig::default()
                })),
                SlotPlacement {
                    align_x: AlignX::End,
                    align_y: AlignY::End,
                    offset_x: -16.0,
                    offset_y: -12.0,
                    max_width: Some(260.0),
                },
            ),
            ..VfxPresentationSpec::default()
        }
        .resolve(),
        VfxPresentationSpec {
            layout: Some(PresentationLayout::Overlay),
            deck: DeckSpec::positioned(
                Some(DeckStyle::Dock(DockDeckConfig {
                    cover: true,
                    opacity: 0.78,
                    ..DockDeckConfig::default()
                })),
                SlotPlacement {
                    align_x: AlignX::Center,
                    align_y: AlignY::Start,
                    offset_x: 24.0,
                    offset_y: 12.0,
                    max_width: Some(480.0),
                },
            ),
            lyrics: LyricsSpec::style_only(LyricsStyle::Custom),
        }
        .resolve(),
        // Floating airy deck + independently anchored scrolling lyrics.
        VfxPresentationSpec {
            layout: Some(PresentationLayout::Overlay),
            deck: DeckSpec::positioned(
                Some(DeckStyle::Airy(AiryDeckConfig {
                    cover: false,
                    ..AiryDeckConfig::default()
                })),
                SlotPlacement {
                    align_x: AlignX::Center,
                    align_y: AlignY::End,
                    max_width: Some(360.0),
                    ..SlotPlacement::default()
                },
            ),
            lyrics: LyricsSpec::detached(
                Some(LyricsStyle::Scroll),
                SlotPlacement {
                    align_x: AlignX::End,
                    align_y: AlignY::Center,
                    max_width: Some(420.0),
                    ..SlotPlacement::default()
                },
            ),
        }
        .resolve(),
    ];

    for pres in presentations {
        for (w, h) in [(1_280.0, 800.0), (800.0, 520.0)] {
            let input = Input::new((w, h), 1.0 / 60.0);
            ui.frame(&input, |frame| {
                lyrics::lyrics(
                    &mut app,
                    frame,
                    &app_icons,
                    w,
                    h,
                    Language::SimplifiedChinese,
                    None,
                    pres,
                );
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "lyrics stage overflowed for {pres:?} at {w}x{h}: {:?}",
                ui.stats().overflow
            );
        }
    }

    app_icons.unregister(&mut ui);
}

#[test]
fn lyrics_stage_enters_zen_center_focus_when_no_lyrics_and_respects_overrides() {
    use wavora_visuals::vfx::{
        AlignX, AlignY, PRESENTATION_DEFAULT_AIRY_WIDTH, ResolvedPresentation, ResolvedSlot,
        SlotPlacement,
    };

    let default_pres = ResolvedPresentation::default();

    // No lyrics & no override -> Zen centered focus with generous elastic ceiling.
    let (zen_placement, zen_w) = lyrics::resolve_split_stage_layout(default_pres, false, false);
    assert_eq!(zen_placement.align_x, AlignX::Center);
    assert_eq!(zen_placement.align_y, AlignY::Center);
    assert!((zen_w - 380.0).abs() < f32::EPSILON);

    // With 2D lyrics -> standard left-anchored two-column layout.
    let (split_placement, split_w) = lyrics::resolve_split_stage_layout(default_pres, true, false);
    assert_eq!(split_placement.align_x, AlignX::Start);
    assert_eq!(split_placement.align_y, AlignY::Center);
    assert!((split_w - PRESENTATION_DEFAULT_AIRY_WIDTH).abs() < f32::EPSILON);

    // Explicit deck placement override is always preserved even without lyrics.
    let custom = SlotPlacement {
        align_x: AlignX::End,
        align_y: AlignY::Start,
        offset_x: -20.0,
        offset_y: 12.0,
        max_width: Some(300.0),
    };
    let custom_pres = ResolvedPresentation {
        deck: ResolvedSlot {
            placement: Some(custom),
            ..default_pres.deck
        },
        ..default_pres
    };
    let (resolved, custom_w) = lyrics::resolve_split_stage_layout(custom_pres, false, false);
    assert_eq!(resolved, custom);
    assert!((custom_w - 300.0).abs() < f32::EPSILON);
}

#[test]
fn lyrics_stage_subtitle_omits_middle_dot_and_local_music_placeholder() {
    let mut track = Track {
        id: TrackId::new(),
        uri: "file:///music/test.flac".to_owned(),
        title: "Love In The Dark".to_owned(),
        artist: "Adele".to_owned(),
        album: "25".to_owned(),
        duration_ms: 285_000,
        codec: "FLAC".to_owned(),
        favorite: false,
        available: true,
        artwork_hash: None,
    };
    assert_eq!(lyrics::stage_subtitle(&track), Some("Adele"));

    track.artist.clear();
    assert_eq!(lyrics::stage_subtitle(&track), Some("25"));

    track.album = "Local music".to_owned();
    assert_eq!(lyrics::stage_subtitle(&track), None);
}

#[test]
fn wide_split_layout_centers_stage_with_symmetric_margins_and_never_overflows() {
    use wavora_visuals::vfx::{PRESENTATION_DEFAULT_AIRY_WIDTH, SlotPlacement};

    let default_placement = SlotPlacement::default();

    // Wide desktop (1440px -> inner 1384px): centered spread with symmetric outer margins.
    let wide = lyrics::resolve_wide_split_layout(
        1384.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        default_placement,
    );
    assert!(
        wide.margin_x > 100.0,
        "wide stage must have symmetric outer breathing room"
    );
    assert!((wide.margin_x * 2.0 + wide.stage_w - 1384.0).abs() < 1e-3);
    assert!(
        (wide.card_col_w + wide.col_gap + wide.lyrics_col_w - wide.stage_w).abs() < 1e-3,
        "columns + gap must exactly fill stage_w"
    );

    // Ultrawide (1920px -> inner 1864px): stage width stays capped so重心 stays centered.
    let ultrawide = lyrics::resolve_wide_split_layout(
        1864.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        default_placement,
    );
    assert!((ultrawide.stage_w - wide.stage_w).abs() < 1e-3);
    assert!(ultrawide.margin_x > wide.margin_x);

    // Minimum wide breakpoint (720px -> inner 664px): zero margin, zero overflow.
    let compact_wide = lyrics::resolve_wide_split_layout(
        664.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        default_placement,
    );
    assert!(compact_wide.margin_x.abs() < 1e-3);
    assert!(
        compact_wide.card_col_w + compact_wide.col_gap + compact_wide.lyrics_col_w <= 664.0 + 1e-3
    );
}

#[test]
fn fullscreen_wide_split_layout_expands_on_large_displays_and_stays_centered() {
    use wavora_visuals::vfx::{PRESENTATION_DEFAULT_AIRY_WIDTH, SlotPlacement};

    let placement = SlotPlacement::default();
    let windowed = lyrics::resolve_stage_wide_split_layout(
        2504.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        placement,
        false,
    );
    let fullscreen = lyrics::resolve_stage_wide_split_layout(
        2504.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        placement,
        true,
    );

    assert!(
        fullscreen.stage_w > windowed.stage_w,
        "fullscreen on 1440p+ should expand stage spread beyond windowed ceiling"
    );
    assert!(fullscreen.stage_w <= 1120.0 + 1e-3);
    assert!((fullscreen.margin_x * 2.0 + fullscreen.stage_w - 2504.0).abs() < 1e-3);
    assert!(
        (fullscreen.card_col_w + fullscreen.col_gap + fullscreen.lyrics_col_w - fullscreen.stage_w)
            .abs()
            < 1e-3
    );

    // 1280px logical fullscreen (e.g. 2560x1440 @ 200% or 1920x1080 @ 150%):
    // must keep generous symmetric outer margins so cover art never hugs the left edge.
    let hidpi_fullscreen = lyrics::resolve_stage_wide_split_layout(
        1224.0,
        PRESENTATION_DEFAULT_AIRY_WIDTH,
        placement,
        true,
    );
    assert!(
        hidpi_fullscreen.margin_x >= 90.0,
        "1280px logical fullscreen must retain generous breathing room: margin_x={}",
        hidpi_fullscreen.margin_x
    );
    assert!((hidpi_fullscreen.margin_x * 2.0 + hidpi_fullscreen.stage_w - 1224.0).abs() < 1e-3);
}

#[test]
fn lyrics_curtain_suppresses_frame_scrollbar_theme_and_restores_when_closed() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        wavora_visuals::SharedVisualState::default(),
    )
    .expect("create app");
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let playlist_gallery = RefCell::new(ArtworkGallery::default());
    let queue_gallery = ArtworkGallery::default();
    let album_gallery = RefCell::new(ArtworkGallery::default());
    let mut search_buf = WindowUi::new("");
    let mut playlist_buf = PlaylistDialog::default();
    let input = portico_app::ui::Input::new((1280.0, 800.0), 1.0 / 60.0);

    // Closed: standard slim auto-hiding scrollbar theme is active.
    let mut closed_theme = None;
    ui.frame(&input, |frame| {
        build(
            &mut app,
            frame,
            &app_icons,
            1280.0,
            800.0,
            portico_app::window::WindowState::default(),
            Galleries {
                current: None,
                playlists: &playlist_gallery,
                queue: &queue_gallery,
                albums: &album_gallery,
                device: None,
            },
            None,
            &mut search_buf,
            &mut playlist_buf,
        );
        closed_theme = Some(frame.theme());
    });
    let closed_theme = closed_theme.expect("closed frame theme");
    assert!(closed_theme.scrollbar_width() >= 4.0);
    assert!(closed_theme.scrollbar_auto_hide());

    // Open: frame theme suppresses scrollbar chrome & auto-hide timer through `portico_ui_end`.
    app.open_lyrics_sheet_immediate();
    let mut open_theme = None;
    ui.frame(&input, |frame| {
        build(
            &mut app,
            frame,
            &app_icons,
            1280.0,
            800.0,
            portico_app::window::WindowState::default(),
            Galleries {
                current: None,
                playlists: &playlist_gallery,
                queue: &queue_gallery,
                albums: &album_gallery,
                device: None,
            },
            None,
            &mut search_buf,
            &mut playlist_buf,
        );
        open_theme = Some(frame.theme());
    });
    let open_theme = open_theme.expect("open frame theme");
    assert!(open_theme.scrollbar_width() < 0.01);
    assert!(!open_theme.scrollbar_auto_hide());
}

#[test]
fn lyrics_cue_animation_weight_is_smooth_and_bounded() {
    use wavora_domain::{LyricCue, LyricText};

    let cue = LyricCue {
        id: "cue-1".into(),
        track_id: "track-1".into(),
        start_ms: 10_000,
        end_ms: Some(14_000),
        texts: vec![LyricText {
            kind: "original".into(),
            language: None,
            direction: None,
            text: "Hello world".into(),
            segments: Vec::new(),
        }],
    };

    assert!((lyrics::cue_animation_weight(&cue, 9_999) - 0.0).abs() < 1e-4);
    let w_early = lyrics::cue_animation_weight(&cue, 10_025);
    let w_late = lyrics::cue_animation_weight(&cue, 10_065);
    let w_full = lyrics::cue_animation_weight(&cue, 10_100);
    assert!(w_early > 0.0 && w_early < w_late && w_late < w_full);
    assert!((w_full - 1.0).abs() < 1e-4);

    let w_fade_out = lyrics::cue_animation_weight(&cue, 14_140);
    assert!(w_fade_out > 0.0 && w_fade_out < 1.0);
    assert!((lyrics::cue_animation_weight(&cue, 14_350) - 0.0).abs() < 1e-4);
}

#[test]
fn lyrics_stream_scrolls_optics_viewport_on_seek_and_supports_direct_pointer_drag() {
    use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsDocument, LyricsMetadata};
    use wavora_visuals::vfx::ResolvedPresentation;

    let mut ui = Ui::headless().expect("headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.open_lyrics_sheet_immediate();
    app.duration_ms = 160_000;

    let cues: Vec<LyricCue> = (0..40)
        .map(|i| LyricCue {
            id: format!("c{i}"),
            track_id: "main".into(),
            start_ms: (i as u64) * 4_000,
            end_ms: Some((i as u64 + 1) * 4_000),
            texts: vec![
                LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: format!("Original lyric line number {i}"),
                    segments: Vec::new(),
                },
                LyricText {
                    kind: "translation".into(),
                    language: None,
                    direction: None,
                    text: format!("翻译歌词第 {i} 行"),
                    segments: Vec::new(),
                },
            ],
        })
        .collect();
    app.set_lyrics(Some(LyricsDocument {
        offset_ms: 0,
        media: None,
        metadata: LyricsMetadata::default(),
        tracks: vec![LyricTrack {
            id: "main".into(),
            role: "main".into(),
            label: None,
            language: None,
            direction: None,
        }],
        cues,
    }));

    let spec = ResolvedPresentation::default();
    let (w, h) = (1280.0_f32, 800.0_f32);

    // Frame 1 at t=0: scroll starts at 0.
    let mut run_frame = |app: &mut App| -> (Option<f32>, portico_app::ui::CursorHint) {
        let input = portico_app::ui::Input::new((w, h), 1.0 / 60.0);
        ui.frame(&input, |frame| {
            lyrics::lyrics(app, frame, &app_icons, w, h, Language::English, None, spec);
        });
        (lyrics::last_optics_scroll_y(), ui.cursor_hint())
    };

    run_frame(&mut app);
    assert!(app.lyrics_scroll_current < 10.0);

    // Seek to 74s (cue ~18): run frames and verify BOTH lyrics_scroll_current AND
    // the real portico-ui scroll_offset actually moved to center cue 18!
    app.seek_to_ms(74_000);
    let mut observed_offset = None;
    for _ in 0..90 {
        observed_offset = run_frame(&mut app).0;
    }
    assert!(
        app.lyrics_scroll_current > 700.0,
        "expected spring to scroll past 700px for cue 18, got {}",
        app.lyrics_scroll_current
    );
    let actual_scroll_y = observed_offset.expect("lyrics-scroll node must exist");
    assert!(
        (actual_scroll_y - app.lyrics_scroll_current).abs() < 2.0,
        "portico-ui scroll_offset ({actual_scroll_y}) must match lyrics_scroll_current ({})",
        app.lyrics_scroll_current
    );

    // Now test real pointer press + upward drag + release inside the lyrics column (x=820, y=400).
    let before_drag = app.lyrics_scroll_current;
    let before_pos = app.position_ms;

    // At rest over lyrics -> normal default cursor (never clickable hand).
    app.set_pointer_state((820.0, 400.0), false, false, false);
    let (_, cursor_idle) = run_frame(&mut app);
    assert_eq!(cursor_idle, portico_app::ui::CursorHint::Default);

    // Pressing inside lyrics column -> starts drag and switches cursor to Grabbing (closed fist).
    app.set_pointer_state((820.0, 400.0), true, true, false);
    let (_, cursor_press) = run_frame(&mut app);
    assert!(
        app.lyrics_drag_active(),
        "pressing inside lyrics column must start drag"
    );
    assert_eq!(cursor_press, portico_app::ui::CursorHint::Grabbing);

    app.set_pointer_state((820.0, 220.0), true, false, false);
    let (_, cursor_drag) = run_frame(&mut app);
    assert_eq!(cursor_drag, portico_app::ui::CursorHint::Grabbing);
    assert!(
        (app.lyrics_scroll_current - (before_drag + 180.0)).abs() < 2.0,
        "dragging upward by 180px must scroll forward by +180px (before={before_drag}, now={})",
        app.lyrics_scroll_current
    );

    // Release mouse -> snaps to nearest cue, seeks forward, and restores Default cursor.
    app.set_pointer_state((820.0, 220.0), false, false, true);
    let (_, cursor_release) = run_frame(&mut app);
    assert!(!app.lyrics_drag_active());
    assert_eq!(cursor_release, portico_app::ui::CursorHint::Default);
    assert!(
        app.position_ms > before_pos,
        "releasing upward drag must seek to a later cue (before={before_pos}, after={})",
        app.position_ms
    );

    // The preceding cue would normally start its release at full size.
    // A snap must skip that release, even if the clock stalls or jitters.
    assert_eq!(app.lyric_seek_start_ms(), Some(app.position_ms));
    let snap = Some((app.position_ms, 1.0));
    let (_, timings) = app.lyric_timings().unwrap();
    let row = timings.partition_point(|t| t.start_ms < app.position_ms);
    let previous = &timings[row - 1];
    assert_eq!(
        lyrics::stream_cue_weight(previous, app.position_ms, None),
        1.0
    );
    for delta in [0, 80, 30, 140, 280] {
        let pos = app.position_ms + delta;
        assert_eq!(lyrics::stream_cue_weight(previous, pos, snap), 0.0);
        assert_eq!(lyrics::stream_cue_weight(&timings[row], pos, snap), 1.0);
    }
    let next = timings[row].end_ms + App::LYRIC_CUE_RELEASE_MS / 2;
    assert_eq!(lyrics::stream_cue_weight(&timings[row], next, snap), 0.5);

    // A click above the center selects the earlier line without dragging.
    let after_drag = app.position_ms;
    app.set_pointer_state((820., 240.), true, true, false);
    run_frame(&mut app);
    app.set_pointer_state((820., 240.), false, false, true);
    run_frame(&mut app);
    assert!(app.position_ms < after_drag);
    assert_eq!(app.lyric_seek_start_ms(), Some(app.position_ms));
    app.seek_to_ms(0);
    assert_eq!(app.lyric_seek_start_ms(), None);

    app_icons.unregister(&mut ui);
}

#[test]
fn stage_cover_breathing_scale_bounds_are_clean() {
    assert!((lyrics::stage_cover_scale(0.0) - 0.94).abs() < 1e-5);
    assert!((lyrics::stage_cover_scale(1.0) - 1.0).abs() < 1e-5);
    assert!(lyrics::stage_cover_scale(0.5) > 0.94 && lyrics::stage_cover_scale(0.5) < 1.0);
    assert!((lyrics::stage_cover_scale(-1.0) - 0.94).abs() < 1e-5);
    assert!((lyrics::stage_cover_scale(2.0) - 1.0).abs() < 1e-5);
}

#[test]
fn stage_cover_elevation_lifts_monotonically() {
    use crate::ui_widgets::{Appearance, Palette};

    for appearance in [Appearance::Light, Appearance::Dark] {
        let p = Palette::new(appearance, [88, 166, 255]);
        let paused = p.elevation_stage_cover(0.0);
        let playing = p.elevation_stage_cover(1.0);
        assert!(playing.offset_y > paused.offset_y);
        assert!(playing.blur > paused.blur);
        assert!(playing.color.a() > paused.color.a());
        assert!(playing.color.a() <= 52);
        for shadow in [paused, playing] {
            assert!(shadow.spread <= -shadow.offset_y);
        }
    }
}

#[test]
fn stage_timeline_readout_formatting_and_clamping() {
    assert_eq!(
        player::stage_timeline_readout(0.0, 236_000),
        ("0:00".to_owned(), "-3:56".to_owned())
    );
    assert_eq!(
        player::stage_timeline_readout(0.5, 240_000),
        ("2:00".to_owned(), "-2:00".to_owned())
    );
    assert_eq!(
        player::stage_timeline_readout(1.0, 236_000),
        ("3:56".to_owned(), "-0:00".to_owned())
    );
    // Out-of-range ratios clamp cleanly.
    assert_eq!(
        player::stage_timeline_readout(-0.5, 100_000),
        ("0:00".to_owned(), "-1:40".to_owned())
    );
}

#[test]
fn lyrics_curtain_geometry_and_elevation_choreography() {
    use crate::ui_widgets::{Appearance, Palette};

    let h = 800.0;
    let closed = lyrics_curtain_geometry(h, 0.0);
    assert!((closed.sheet_y - h).abs() < 1e-4);
    assert!((closed.top_radius - radius::XL).abs() < 1e-4);
    assert!(closed.content_opacity.abs() < 1e-4);
    assert!((closed.content_parallax_y - 20.0).abs() < 1e-4);
    assert!(!closed.mid_flight);

    let mid = lyrics_curtain_geometry(h, 0.5);
    assert!((mid.sheet_y - 400.0).abs() < 1e-4);
    assert!((mid.top_radius - radius::XL).abs() < 1e-4);
    assert!(mid.content_opacity > 0.0 && mid.content_opacity < 1.0);
    assert!(mid.mid_flight);

    let docking = lyrics_curtain_geometry(h, 0.925);
    assert!(docking.top_radius > 0.0 && docking.top_radius < radius::XL);

    let open = lyrics_curtain_geometry(h, 1.0);
    assert!(open.sheet_y.abs() < 1e-4);
    assert!(open.top_radius.abs() < 1e-4);
    assert!((open.content_opacity - 1.0).abs() < 1e-4);
    assert!(open.content_parallax_y.abs() < 1e-4);
    assert!(!open.mid_flight);

    let p = Palette::new(Appearance::Dark, [88, 166, 255]);
    assert_eq!(p.elevation_curtain(0.0), portico_app::ui::Shadow::NONE);
    assert_eq!(p.elevation_curtain(1.0), portico_app::ui::Shadow::NONE);
    let lift = p.elevation_curtain(0.5);
    assert!(lift.offset_y < 0.0 && lift.blur > 0.0 && lift.color.a() > 0);
    assert_eq!(p.curtain_scrim(0.0).a(), 0);
    assert!(p.curtain_scrim(0.5).a() > 0);
}

#[test]
fn full_build_lyrics_curtain_has_zero_layout_overflow_closed_mid_flight_and_open() {
    use wavora_app::{AppConfig, PersistenceStore};

    let sandbox = tempfile::tempdir().expect("create sandbox dir");
    let dir = sandbox.path();
    let store = PersistenceStore::in_dir(dir);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create app");
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let playlists = RefCell::new(ArtworkGallery::with_texture_size(64));
    let queue = ArtworkGallery::with_texture_size(64);
    let albums = RefCell::new(ArtworkGallery::with_texture_size(64));
    let galleries = Galleries {
        current: None,
        playlists: &playlists,
        queue: &queue,
        albums: &albums,
        device: None,
    };
    let mut search_buf = WindowUi::new("");
    let mut playlist_dialog = PlaylistDialog::default();
    let (w, h) = (1_280.0, 800.0);
    let input = Input::new((w, h), 1.0 / 60.0);

    // 1. Closed
    ui.frame(&input, |frame| {
        build(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            portico_app::window::WindowState::default(),
            galleries,
            None,
            &mut search_buf,
            &mut playlist_dialog,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "closed state overflowed: {:?}",
        ui.stats().overflow
    );

    // 2. Mid-flight (both Band::Base shell and Band::Chrome curtain + parallax active)
    app.open_lyrics_sheet();
    let expected_mid_y = lyrics_curtain_geometry(h, app.lyrics_sheet_progress()).sheet_y;
    assert!(
        expected_mid_y > h * 0.5,
        "freshly opened curtain should start near the bottom edge, got sheet_y={expected_mid_y}"
    );
    let mut mid_bounds = None;
    ui.frame(&input, |frame| {
        build(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            portico_app::window::WindowState::default(),
            galleries,
            None,
            &mut search_buf,
            &mut playlist_dialog,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "mid-flight curtain overflowed: {:?}",
        ui.stats().overflow
    );
    ui.frame(&input, |frame| {
        mid_bounds = frame.node_bounds("lyrics-curtain");
        build(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            portico_app::window::WindowState::default(),
            galleries,
            None,
            &mut search_buf,
            &mut playlist_dialog,
        );
    });
    let mid_bounds = mid_bounds.expect("lyrics-curtain node must exist while mid-flight");
    assert!(
        (mid_bounds.y - expected_mid_y).abs() < 0.5,
        "mid-flight curtain must translate unclamped at sheet_y={expected_mid_y}, got {mid_bounds:?}"
    );
    assert!(
        (mid_bounds.h - h).abs() < 0.5,
        "mid-flight curtain must keep full window height {h}, got {mid_bounds:?}"
    );

    // 3. Settled open
    app.open_lyrics_sheet_immediate();
    ui.frame(&input, |frame| {
        build(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            portico_app::window::WindowState::default(),
            galleries,
            None,
            &mut search_buf,
            &mut playlist_dialog,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "settled open curtain overflowed: {:?}",
        ui.stats().overflow
    );
    let mut open_bounds = None;
    ui.frame(&input, |frame| {
        open_bounds = frame.node_bounds("lyrics-curtain");
        build(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            portico_app::window::WindowState::default(),
            galleries,
            None,
            &mut search_buf,
            &mut playlist_dialog,
        );
    });
    let open_bounds = open_bounds.expect("lyrics-curtain node must exist when settled open");
    assert!(
        open_bounds.y.abs() < 0.5 && (open_bounds.h - h).abs() < 0.5,
        "settled open curtain must dock flush at y=0 with height {h}, got {open_bounds:?}"
    );
}

#[test]
fn mid_flight_lyrics_curtain_occludes_itself_dismisses_above_and_moves_chrome_unclamped() {
    use portico_app::ui::MouseButton;
    use wavora_app::{AppConfig, PersistenceStore};

    let sandbox = tempfile::tempdir().expect("create sandbox dir");
    let dir = sandbox.path();
    let store = PersistenceStore::in_dir(dir);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create app");
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let playlists = RefCell::new(ArtworkGallery::with_texture_size(64));
    let queue = ArtworkGallery::with_texture_size(64);
    let albums = RefCell::new(ArtworkGallery::with_texture_size(64));
    let galleries = Galleries {
        current: None,
        playlists: &playlists,
        queue: &queue,
        albums: &albums,
        device: None,
    };
    let mut search_buf = WindowUi::new("");
    let mut playlist_dialog = PlaylistDialog::default();
    let (w, h) = (1_280.0, 800.0);

    // Advance the opening spring into mid-flight (~halfway up) so both the
    // exposed scrim above the curtain and the rising curtain itself are visible
    // and `content_opacity > 0.01` renders the floating collapse handle.
    app.open_lyrics_sheet();
    for _ in 0..8 {
        app.advance_lyrics_sheet(1.0 / 60.0);
    }
    let progress = app.lyrics_sheet_progress();
    let geom = lyrics_curtain_geometry(h, progress);
    assert!(
        geom.sheet_y > 100.0 && geom.sheet_y < h - 100.0 && geom.content_opacity > 0.1,
        "expected mid-flight sheet between 100..700 with visible content, got progress={progress}, geom={geom:?}"
    );

    let mut run_frame = |app: &mut App, input: &Input| -> Option<Rect> {
        let mut collapse_bounds = None;
        ui.frame(input, |frame| {
            collapse_bounds = frame.node_bounds("lyrics-chrome-collapse");
            build(
                app,
                frame,
                &app_icons,
                w,
                h,
                portico_app::window::WindowState::default(),
                galleries,
                None,
                &mut search_buf,
                &mut playlist_dialog,
            );
        });
        let snap = ui.snapshot().expect("snapshot lyrics curtain frame");
        ui.activate(&snap).expect("activate lyrics curtain frame");
        collapse_bounds
    };

    // Prime two layout frames so previous-frame hit boxes and node bounds exist.
    let idle = Input::new((w, h), 1.0 / 60.0);
    run_frame(&mut app, &idle);
    let collapse_bounds =
        run_frame(&mut app, &idle).expect("lyrics-chrome-collapse must be built during mid-flight");
    let expected_collapse_y = geom.sheet_y + geom.content_parallax_y + 16.0;
    assert!(
        (collapse_bounds.y - expected_collapse_y).abs() < 0.5,
        "floating collapse button must travel unclamped with curtain at y={expected_collapse_y}, got {collapse_bounds:?}"
    );

    // 1. Clicking ON the rising curtain body (below `sheet_y`) must be occluded
    //    by `lyrics-curtain` and must NOT dismiss the sheet.
    let (cx, cy) = (w * 0.5, (geom.sheet_y + 80.0).min(h - 10.0));
    let mut press_curtain = Input::new((w, h), 1.0 / 60.0);
    press_curtain.set_cursor(cx, cy);
    press_curtain.set_mouse_down(MouseButton::Left, true);
    press_curtain.set_mouse_pressed(MouseButton::Left, true);
    run_frame(&mut app, &press_curtain);
    let mut release_curtain = Input::new((w, h), 1.0 / 60.0);
    release_curtain.set_cursor(cx, cy);
    release_curtain.set_mouse_released(MouseButton::Left, true);
    run_frame(&mut app, &release_curtain);
    assert!(
        app.lyrics_sheet_open(),
        "clicking inside the rising curtain must not leak through to the scrim"
    );

    // 2. Clicking ABOVE the rising curtain (in the exposed scrim region) must
    //    hit `lyrics-curtain-scrim-hit` and dismiss the sheet.
    let (sx, sy) = (w * 0.5, geom.sheet_y * 0.5);
    let mut press_scrim = Input::new((w, h), 1.0 / 60.0);
    press_scrim.set_cursor(sx, sy);
    press_scrim.set_mouse_down(MouseButton::Left, true);
    press_scrim.set_mouse_pressed(MouseButton::Left, true);
    run_frame(&mut app, &press_scrim);
    let mut release_scrim = Input::new((w, h), 1.0 / 60.0);
    release_scrim.set_cursor(sx, sy);
    release_scrim.set_mouse_released(MouseButton::Left, true);
    run_frame(&mut app, &release_scrim);
    assert!(
        !app.lyrics_sheet_open(),
        "clicking exposed scrim above the rising curtain should smoothly dismiss the sheet"
    );
}

#[test]
fn volume_control_keeps_stable_anchor_across_icon_thresholds() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let tmp = tempfile::tempdir().expect("create isolated tempdir");
    let store = PersistenceStore::in_dir(tmp.path());
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.volume = 0.8;

    let size = (960.0, 640.0);
    let render_frame = |ui: &mut Ui, app: &mut App, input: &Input, open_overlay: bool| {
        let mut trigger_rect = Rect::default();
        let mut overlay_hovered = false;
        ui.frame(input, |frame| {
            frame.column().width(size.0).height(size.1).show(|frame| {
                kit::fill(frame);
                frame
                    .row()
                    .width(size.0)
                    .height(PLAYER_HEIGHT)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        if open_overlay {
                            frame.place_open(super::player::VOLUME_OVERLAY_ID);
                        }
                        let trigger = super::player::volume_control(
                            app,
                            frame,
                            &app_icons,
                            Language::English,
                        );
                        trigger_rect = trigger.rect;
                        overlay_hovered = place_hovered(frame, super::player::VOLUME_OVERLAY);
                    });
            });
        });
        let snap = ui.snapshot().expect("snapshot volume frame");
        ui.activate(&snap).expect("activate volume frame");
        (trigger_rect, overlay_hovered)
    };

    // Frame 1: establish initial trigger layout and open the anchored popover.
    let base_input = Input::new(size, 1.0 / 60.0);
    let _ = render_frame(&mut ui, &mut app, &base_input, true);

    // Frame 2: capture the settled anchor rect near the bottom-right player bar.
    let (expected_anchor, _) = render_frame(&mut ui, &mut app, &base_input, false);
    assert!(
        expected_anchor.x > 500.0
            && expected_anchor.y > 500.0
            && expected_anchor.w > 0.0
            && expected_anchor.h > 0.0,
        "volume trigger must settle in the bottom-right corner, got {expected_anchor:?}"
    );

    let mut probe_above_anchor = Input::new(size, 1.0 / 60.0);
    probe_above_anchor.set_cursor(
        expected_anchor.x + expected_anchor.w * 0.5,
        expected_anchor.y - 60.0,
    );

    let mut probe_origin = Input::new(size, 1.0 / 60.0);
    probe_origin.set_cursor(10.0, 10.0);

    // Cross every volume icon threshold (High -> Low -> Muted -> Low -> High).
    // The trigger widget ID must stay invariant so `trigger.rect` never resets
    // to (0, 0, 0, 0) and the anchored volume popover never flickers to (0, 0).
    for volume in [0.8_f32, 0.4, 0.0, 0.25, 0.75, 0.0, 0.9] {
        app.volume = volume;
        let (anchor, hovered_above) = render_frame(&mut ui, &mut app, &probe_above_anchor, false);
        assert_eq!(
            anchor, expected_anchor,
            "volume trigger rect shifted or reset at volume={volume}"
        );
        assert!(
            hovered_above,
            "volume popover jumped away from its anchor at volume={volume}"
        );

        let (_, hovered_origin) = render_frame(&mut ui, &mut app, &probe_origin, false);
        assert!(
            !hovered_origin,
            "volume popover must not appear at origin (0, 0) at volume={volume}"
        );
    }

    app_icons.unregister(&mut ui);
}

#[test]
fn volume_slider_drag_does_not_oscillate_or_jump_to_origin() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let tmp = tempfile::tempdir().expect("create isolated tempdir");
    let store = PersistenceStore::in_dir(tmp.path());
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.volume = 0.75;

    let size = (960.0, 640.0);
    let step = |ui: &mut Ui, app: &mut App, input: &Input, open_overlay: bool| {
        let mut trigger_rect = Rect::default();
        let mut overlay_hovered = false;
        ui.frame(input, |frame| {
            frame.column().width(size.0).height(size.1).show(|frame| {
                kit::fill(frame);
                frame
                    .row()
                    .width(size.0)
                    .height(PLAYER_HEIGHT)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        if open_overlay {
                            frame.place_open(super::player::VOLUME_OVERLAY_ID);
                        }
                        let trigger = super::player::volume_control(
                            app,
                            frame,
                            &app_icons,
                            Language::English,
                        );
                        trigger_rect = trigger.rect;
                        overlay_hovered = place_hovered(frame, super::player::VOLUME_OVERLAY);
                    });
            });
        });
        let snap = ui.snapshot().expect("snapshot volume drag frame");
        ui.activate(&snap).expect("activate volume drag frame");
        (trigger_rect, overlay_hovered)
    };

    // Establish layout and open the volume popover.
    let idle = Input::new(size, 1.0 / 60.0);
    let _ = step(&mut ui, &mut app, &idle, true);
    let (anchor, _) = step(&mut ui, &mut app, &idle, false);
    assert!(anchor.x > 500.0 && anchor.y > 500.0);

    // Popover sits directly above the anchor (top label 20px + slider 140px +
    // mute button 28px + padding/gaps). Press near ~70% on the vertical slider.
    let slider_x = anchor.x + anchor.w * 0.5;
    let high_y = anchor.y - 140.0;
    let low_y = anchor.y - 80.0;
    let muted_y = anchor.y - 36.0;

    let mut press = Input::new(size, 1.0 / 60.0);
    press.set_cursor(slider_x, high_y);
    press.set_mouse_down(MouseButton::Left, true);
    press.set_mouse_pressed(MouseButton::Left, true);
    let _ = step(&mut ui, &mut app, &press, false);
    assert!(
        app.volume >= 0.5,
        "initial drag press must sit in VolumeHigh range, got {}",
        app.volume
    );

    // Continuously drag across High -> Low -> Muted -> High while holding the
    // mouse button, holding each stop for 6 frames to expose any multi-frame
    // feedback oscillation.
    let stages: [(&str, f32, f32, f32); 3] = [
        ("VolumeLow", low_y, 0.05, 0.49),
        ("VolumeMuted", muted_y, 0.0, 0.001),
        ("VolumeHigh", high_y, 0.55, 1.0),
    ];
    for (stage_name, target_y, min_expected, max_expected) in stages {
        let mut drag = Input::new(size, 1.0 / 60.0);
        drag.set_cursor(slider_x, target_y);
        drag.set_mouse_down(MouseButton::Left, true);
        for frame_idx in 0..6 {
            let (rect, hovered) = step(&mut ui, &mut app, &drag, false);
            assert_eq!(
                rect, anchor,
                "{stage_name} frame {frame_idx}: anchor rect jumped during slider drag"
            );
            assert!(
                hovered,
                "{stage_name} frame {frame_idx}: volume overlay jumped away from anchor during drag"
            );
            assert!(
                app.volume >= min_expected && app.volume <= max_expected,
                "{stage_name} frame {frame_idx}: volume {} escaped expected range [{min_expected}, {max_expected}]",
                app.volume
            );
        }
    }

    app_icons.unregister(&mut ui);
}

#[test]
fn play_pause_button_keeps_stable_identity_across_toggle() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let size = (400.0, 120.0);
    let idle = Input::new(size, 1.0 / 60.0);

    let render = |ui: &mut Ui, input: &Input, icon: PlayerIcon| -> (bool, f32) {
        let mut clicked = false;
        let mut hover_t = 0.0;
        ui.frame(input, |frame| {
            frame.row().width(size.0).height(size.1).show(|frame| {
                clicked = player_icon_button(frame, &app_icons, icon, "Play/Pause");
                hover_t = frame.motion("##player-play-pause").hover_t;
            });
        });
        let snap = ui.snapshot().expect("snapshot play/pause frame");
        ui.activate(&snap).expect("activate play/pause frame");
        (clicked, hover_t)
    };

    // Frame 1: lay out Play button.
    let _ = render(&mut ui, &idle, PlayerIcon::Play);

    // Frame 2: hover over the Play button to build hover motion.
    let mut hover = Input::new(size, 1.0 / 60.0);
    hover.set_cursor(18.0, 18.0);
    let (_, hover_before) = render(&mut ui, &hover, PlayerIcon::Play);
    assert!(
        hover_before > 0.0,
        "hover_t should advance while hovering Play button"
    );

    // Frame 3: switch glyph to Pause while cursor stays on the button.
    // Because the widget ID is invariant, hover motion continues smoothly
    // instead of resetting to 0.0 on a newly-created node.
    let (_, hover_after) = render(&mut ui, &hover, PlayerIcon::Pause);
    assert!(
        hover_after >= hover_before,
        "switching Play -> Pause must preserve node motion (before={hover_before}, after={hover_after})"
    );

    app_icons.unregister(&mut ui);
}

fn sfx_test_app() -> (tempfile::TempDir, App) {
    let sandbox = tempfile::tempdir().expect("create UI sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let config = AppConfig {
        library_roots: vec![root.join("music")],
        ..AppConfig::default()
    };
    let mut app =
        App::new(config, store, &[], SharedVisualState::default()).expect("create test app");

    app.set_settings_category(SettingsCategory::Sfx);
    (sandbox, app)
}

#[test]
fn adjustment_sound_policy_respects_playback_mute_and_preference() {
    use wavora_app::SoundKind::{Fader, Volume};
    use wavora_domain::PlaybackState;
    let (_sandbox, mut app) = sfx_test_app();
    app.volume = 0.01;
    app.apply_volume();
    app.toggle_mute();
    app.toggle_mute();
    assert!((app.volume - 0.01).abs() < f32::EPSILON);
    for kind in [Volume, Fader] {
        assert!(app.can_preview_sound(kind));
        for state in [PlaybackState::Playing, PlaybackState::Buffering] {
            app.playback_state = state;
            assert_eq!(app.can_preview_sound(kind), state == PlaybackState::Playing);
        }
        app.playback_state = PlaybackState::Paused;
        assert!(app.can_preview_sound(kind));
        app.toggle_mute();
        assert!(!app.can_preview_sound(kind));
        app.toggle_mute();
        assert!(app.can_preview_sound(kind));
        app.set_sound_enabled(kind, false);
        assert!(!app.can_preview_sound(kind));
    }
}

#[test]
fn sfx_settings_renders_cleanly_across_column_breakpoint() {
    use wavora_domain::EqualizerPreset;
    let (_sandbox, mut app) = sfx_test_app();
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    // Apply preset and tweak band / stereo width.
    app.apply_eq_preset(EqualizerPreset::Vocal);
    assert!(app.audio_effects.enabled);
    assert_eq!(app.audio_effects.equalizer.preset, EqualizerPreset::Vocal);

    app.set_eq_band(5, 4.5);
    assert_eq!(app.audio_effects.equalizer.preset, EqualizerPreset::Custom);
    app.set_stereo_width(1.3);
    assert!((app.audio_effects.stereo_width - 1.3).abs() < 1e-5);

    // Render Settings -> SFX with Custom badge + Reset button active on both wide and narrow viewports.
    let inset = settings::PAGE_PAD + 2.0 * kit::CARD_PADDING;
    let pair = control::FADER_MIN * 2.0 + space::XXL;
    let trio = pair + space::XXL + control::LIMITER_WIDTH;
    let playback = control::SPEED_MIN + space::XXL + control::MODE_MIN;
    for width in [
        1600.0,
        860.0,
        trio,
        trio - 1.0,
        playback,
        playback - 1.0,
        pair,
        pair - 1.0,
        480.0 - inset,
    ] {
        let (w, h) = (width + inset, 1000.0);
        let sfx_input = Input::new((w, h), 1.0 / 60.0);
        for language in [Language::English, Language::SimplifiedChinese] {
            ui.frame(&sfx_input, |frame| {
                settings(
                    &mut fonts::WindowFonts::default(),
                    &mut app,
                    frame,
                    &app_icons,
                    w,
                    h,
                    language,
                    None,
                    None,
                );
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "Settings -> SFX overflowed at {w}x{h} in {language:?}: {:?}",
                ui.stats().overflow
            );
            let nodes = ui.snapshot().expect("SFX layout").accessibility_nodes();
            let bounds = |role, key| {
                nodes
                    .iter()
                    .find(|node| {
                        node.role == role && node.name.as_deref() == Some(text(language, key))
                    })
                    .unwrap_or_else(|| panic!("missing {key:?} at {w}"))
                    .bounds
            };
            let preamp = bounds(portico_app::ui::A11yRole::Slider, Key::Preamp);
            let stereo = bounds(portico_app::ui::A11yRole::Slider, Key::StereoWidth);
            let limiter = bounds(portico_app::ui::A11yRole::Checkbox, Key::SoftLimiter);
            assert!(preamp.w <= control::FADER_MAX + 1.0);
            assert!((preamp.w - stereo.w).abs() < 1.0);
            if width < pair {
                assert!(preamp.y + preamp.h < stereo.y);
            } else {
                assert!(
                    (preamp.y - stereo.y).abs() < 1.0,
                    "{width}: {preamp:?} {stereo:?}"
                );
                assert!(preamp.x + preamp.w < stereo.x);
            }
            if width < trio {
                assert!(stereo.y + stereo.h < limiter.y, "{width}: {limiter:?}");
            } else {
                assert!(stereo.x + stereo.w < limiter.x, "{width}: {limiter:?}");
            }
            let speed = bounds(portico_app::ui::A11yRole::Label, Key::PlaybackSpeed);
            let mode = bounds(portico_app::ui::A11yRole::Label, Key::TimeStretchMode);
            assert!(limiter.w <= control::LIMITER_WIDTH + 1.0);
            assert!(speed.w <= control::SPEED_MAX + 1.0);
            assert!(mode.w <= control::MODE_MAX + 1.0);
            if width < playback {
                assert!(speed.y + speed.h < mode.y);
            } else {
                assert!(
                    (speed.y - mode.y).abs() < 1.0,
                    "{width}: {speed:?} {mode:?}"
                );
                assert!(speed.x + speed.w < mode.x);
            }
        }
    }

    app_icons.unregister(&mut ui);
}

#[test]
fn sfx_settings_readouts_switch_and_choices_update_their_own_parameters() {
    use portico_app::ui::A11yRole::{Button, Checkbox};
    let (_sandbox, mut app) = sfx_test_app();
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    app.set_stereo_width(1.3);
    // Drive actual hit targets, including the readouts that disappear on reset.
    app.set_eq_preamp(3.0);
    let size = (960.0, 1400.0);
    let mut render = |input: &Input| {
        ui.frame(input, |frame| {
            settings(
                &mut fonts::WindowFonts::default(),
                &mut app,
                frame,
                &app_icons,
                size.0,
                size.1,
                Language::English,
                None,
                None,
            );
        });
        let snap = ui.snapshot().expect("SFX snapshot");
        ui.activate(&snap).expect("activate SFX");
        snap
    };
    let idle = Input::new(size, 1.0 / 60.0);
    render(&idle);
    for (role, name) in [
        (Button, "+3.0 dB"),
        (Button, "130%"),
        (Checkbox, "Limiter"),
        (Button, "1.5×"),
        (Button, "Tape"),
        (Checkbox, "Volume preview"),
        (Checkbox, "EQ, preamp and stereo width faders"),
    ] {
        let rect = render(&idle)
            .accessibility_nodes()
            .into_iter()
            .rev()
            .find(|node| node.role == role && node.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing {name}"))
            .bounds;
        let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let mut press = Input::new(size, 1.0 / 60.0);
        press.set_cursor(x, y);
        press.set_mouse_down(MouseButton::Left, true);
        press.set_mouse_pressed(MouseButton::Left, true);
        render(&press);
        let mut release = Input::new(size, 1.0 / 60.0);
        release.set_cursor(x, y);
        release.set_mouse_released(MouseButton::Left, true);
        render(&release);
    }
    assert!(!app.sound_enabled(wavora_app::SoundKind::Volume));
    assert!(!app.sound_enabled(wavora_app::SoundKind::Fader));
    assert!(app.audio_effects.equalizer.preamp_db.abs() < f32::EPSILON);
    assert!(app.audio_effects.is_stereo_width_neutral());
    assert!(!app.audio_effects.limiter);
    assert_eq!(app.playback_speed, PlaybackSpeed::OneAndHalf);
    assert_eq!(app.time_stretch_mode, TimeStretchMode::Tape);

    assert!(app.audio_effects.enabled);
    app.reset_audio_effects();
    assert_eq!(app.playback_speed, PlaybackSpeed::OneAndHalf);
    assert_eq!(app.time_stretch_mode, TimeStretchMode::Tape);
    app_icons.unregister(&mut ui);
}

#[test]
fn sfx_neutral_edits_preserve_bypass() {
    use wavora_domain::EqualizerPreset;
    let (_sandbox, mut app) = sfx_test_app();
    app.apply_eq_preset(EqualizerPreset::Vocal);
    app.reset_audio_effects();
    assert!(!app.audio_effects.enabled);
    assert!(app.audio_effects.equalizer.is_flat());

    // Resetting individual parameters to neutral while SFX is disabled must
    // NOT unexpectedly re-enable SFX; non-neutral edits MUST auto-enable SFX.
    app.apply_eq_preset(EqualizerPreset::BassBoost);
    app.set_stereo_width(1.35);
    app.set_eq_enabled(false);
    assert!(!app.audio_effects.enabled);
    app.set_eq_band(0, 0.0);
    app.set_eq_preamp(0.0);
    app.set_stereo_width(1.0);
    assert!(
        !app.audio_effects.enabled,
        "resetting parameters to neutral while SFX is off should keep SFX off"
    );
    app.set_eq_band(0, 3.0);
    assert!(app.audio_effects.enabled);
}

#[test]
fn stage_floating_chrome_uses_exact_button_hitboxes_and_clears_top_anchored_dock() {
    use wavora_visuals::vfx::{
        AiryDeckConfig, AlignX, AlignY, DeckSpec, DeckStyle, DockDeckConfig, PresentationLayout,
        ResolvedPresentation, SlotPlacement, VfxPresentationSpec,
    };

    let split_pres = ResolvedPresentation::default();
    let g = lyrics::StageFloatingChromeGeometry::resolve(1280.0, 800.0, 0.0, split_pres, false);
    assert!(g.floating_deck.is_none());
    // Collapse handle is dead-center horizontally; fullscreen button is top-right.
    assert!((g.collapse.x + g.collapse.w * 0.5 - 640.0).abs() < 1e-3);
    assert!(g.fullscreen.x > 1200.0);
    // Exact button hitboxes: top-left empty space at the same Y is NOT blocked!
    assert!(!g.hit_contains(100.0, g.collapse.y + 10.0, 1.0, false));
    assert!(g.hit_contains(g.collapse.x + 10.0, g.collapse.y + 10.0, 1.0, false));
    assert!(g.hit_contains(g.fullscreen.x + 10.0, g.fullscreen.y + 10.0, 1.0, false));
    // Auto-hidden in fullscreen (opacity <= 0.01): nothing blocks drag.
    assert!(!g.hit_contains(g.collapse.x + 10.0, g.collapse.y + 10.0, 0.0, false));

    // Top-anchored overlay dock clears the floating collapse chevron cleanly
    // and provides generous vertical breathing room (height > 64px).
    let top_dock_pres = VfxPresentationSpec {
        layout: Some(PresentationLayout::Overlay),
        deck: DeckSpec::positioned(
            Some(DeckStyle::Dock(DockDeckConfig::default())),
            SlotPlacement {
                align_x: AlignX::Center,
                align_y: AlignY::Start,
                ..SlotPlacement::default()
            },
        ),
        ..VfxPresentationSpec::default()
    }
    .resolve();
    let gf = lyrics::StageFloatingChromeGeometry::resolve(1280.0, 800.0, 0.0, top_dock_pres, false);
    let dock = gf
        .floating_deck
        .expect("overlay dock mode must resolve floating_deck rect");
    assert!(
        dock.h >= player::STAGE_DOCK_CONTROLS_HEIGHT + space::SM * 2.0,
        "floating dock must have >= 16px total vertical padding, got h={}",
        dock.h
    );
    assert!(
        dock.y >= gf.collapse.y + gf.collapse.h,
        "top-anchored floating dock (y={}) must clear collapse handle bottom ({})",
        dock.y,
        gf.collapse.y + gf.collapse.h
    );
    assert!(gf.hit_contains(dock.x + 20.0, dock.y + 20.0, 1.0, false));
    assert!(!gf.hit_contains(dock.x + 20.0, dock.y + 20.0, 0.0, false));

    // Top-anchored dock collapses upward without ever colliding with the collapse handle,
    // and narrows symmetrically around its horizontal center.
    let top_mid = gf.floating_deck_at(0.5).expect("collapsed top dock");
    let top_end = gf.floating_deck_at(0.0).expect("fully collapsed top dock");
    assert_eq!(gf.floating_deck_at(1.0), Some(dock));
    assert!(top_mid.y < dock.y, "top dock should retract upward");
    assert!(
        top_end.y >= gf.collapse.y + gf.collapse.h - 1e-3,
        "retracted top dock (y={}) must never overlap collapse handle bottom ({})",
        top_end.y,
        gf.collapse.y + gf.collapse.h
    );
    assert!(top_mid.w < dock.w, "top dock should converge horizontally");
    assert!(
        ((top_mid.x + top_mid.w * 0.5) - (dock.x + dock.w * 0.5)).abs() < 1e-3,
        "center-aligned dock must preserve horizontal center while collapsing"
    );

    // Bottom-anchored dock collapses downward and preserves right anchor when AlignX::End.
    let bottom_end_pres = VfxPresentationSpec {
        layout: Some(PresentationLayout::Overlay),
        deck: DeckSpec::positioned(
            Some(DeckStyle::Dock(DockDeckConfig::default())),
            SlotPlacement {
                align_x: AlignX::End,
                align_y: AlignY::End,
                ..SlotPlacement::default()
            },
        ),
        ..VfxPresentationSpec::default()
    }
    .resolve();
    let gb =
        lyrics::StageFloatingChromeGeometry::resolve(1280.0, 800.0, 0.0, bottom_end_pres, true);
    let bottom_rest = gb.floating_deck.expect("bottom dock resting rect");
    let bottom_mid = gb.floating_deck_at(0.5).expect("bottom dock mid-collapse");
    let bottom_end = gb
        .floating_deck_at(0.0)
        .expect("bottom dock fully collapsed");
    assert!(bottom_mid.y > bottom_rest.y && bottom_end.y > bottom_mid.y);
    assert!(bottom_mid.w < bottom_rest.w && bottom_end.w < bottom_mid.w);
    assert!(
        ((bottom_end.x + bottom_end.w) - (bottom_rest.x + bottom_rest.w)).abs() < 1e-3,
        "end-aligned dock must converge toward its right edge"
    );
    // Hit-testing stays in sync with reduced_motion: a point in the upper strip
    // vacated by downward collapse hits only when reduced_motion disables motion.
    let vacated_x = bottom_rest.x + bottom_rest.w * 0.5;
    let vacated_y = bottom_rest.y + 4.0;
    assert!(
        !gb.hit_contains(vacated_x, vacated_y, 0.5, false),
        "normal motion hit-test must track the collapsed dock rect"
    );
    assert!(
        gb.hit_contains(vacated_x, vacated_y, 0.5, true),
        "reduced_motion hit-test must stay locked to the resting dock rect"
    );

    // Dock column allocation never overflows inner_w for any (cover, track, controls) combo.
    for dock_w in [180.0_f32, 200.0, 240.0, 320.0, 486.0, 540.0, 720.0] {
        for show_cover in [false, true] {
            for show_track in [false, true] {
                for show_controls in [false, true] {
                    let cols = lyrics::resolve_stage_dock_columns(
                        dock_w,
                        show_cover,
                        show_track,
                        show_controls,
                    );
                    let visible_count = usize::from(cols.thumb_size > 0.0)
                        + usize::from(cols.text_w > 0.0)
                        + usize::from(cols.controls_w > 0.0);
                    let gaps = (visible_count.saturating_sub(1) as f32) * space::MD;
                    let total = cols.thumb_size + cols.text_w + cols.controls_w + gaps;
                    assert!(
                        total <= cols.inner_w + 1e-3,
                        "dock columns overflowed inner_w={}: total={total} (w={dock_w}, cover={show_cover}, track={show_track}, controls={show_controls}, cols={cols:?})",
                        cols.inner_w
                    );
                }
            }
        }
    }

    // Floating airy deck in Overlay layout also resolves an exact hitbox.
    let floating_airy_pres = VfxPresentationSpec {
        layout: Some(PresentationLayout::Overlay),
        deck: DeckSpec::positioned(
            Some(DeckStyle::Airy(AiryDeckConfig {
                cover: true,
                track: false,
                progress: false,
                controls: false,
                serif: true,
            })),
            SlotPlacement {
                align_x: AlignX::End,
                align_y: AlignY::End,
                ..SlotPlacement::default()
            },
        ),
        ..VfxPresentationSpec::default()
    }
    .resolve();
    let gc =
        lyrics::StageFloatingChromeGeometry::resolve(1280.0, 800.0, 0.0, floating_airy_pres, true);
    let airy_rect = gc
        .floating_deck
        .expect("airy deck in Overlay layout must resolve floating_deck rect");
    assert!(gc.hit_contains(airy_rect.x + 10.0, airy_rect.y + 10.0, 1.0, false));

    // Cover-only airy deck with no artwork produces no empty floating hitbox.
    let gc_empty =
        lyrics::StageFloatingChromeGeometry::resolve(1280.0, 800.0, 0.0, floating_airy_pres, false);
    assert!(
        gc_empty.floating_deck.is_none(),
        "cover-only airy deck without artwork must not reserve an empty floating rect"
    );

    // Detached lyrics placement respects both `align_y` and `offset_y`.
    let top_lyrics = lyrics::resolve_detached_lyrics_rect(
        1280.0,
        800.0,
        0.0,
        SlotPlacement {
            align_x: AlignX::Start,
            align_y: AlignY::Start,
            offset_x: 0.0,
            offset_y: 0.0,
            max_width: Some(420.0),
        },
    );
    let bottom_lyrics = lyrics::resolve_detached_lyrics_rect(
        1280.0,
        800.0,
        0.0,
        SlotPlacement {
            align_x: AlignX::Start,
            align_y: AlignY::End,
            offset_x: 0.0,
            offset_y: 0.0,
            max_width: Some(420.0),
        },
    );
    assert!(
        bottom_lyrics.y > top_lyrics.y + 100.0,
        "detached lyrics AlignY::End (y={}) must sit well below AlignY::Start (y={})",
        bottom_lyrics.y,
        top_lyrics.y
    );
}

#[test]
fn lyrics_edge_fade_dissolves_smoothly_at_viewport_edges_and_keeps_center_crisp() {
    let h = 800.0;
    let cue_h = 64.0;
    // Completely transparent before any pixel of a cue touches either clip edge
    // (including tall wrapped cues with translations).
    assert!(lyrics::lyrics_edge_fade(0.0, cue_h, h).abs() < 1e-5);
    assert!(lyrics::lyrics_edge_fade(-20.0, cue_h, h).abs() < 1e-5);
    assert!(lyrics::lyrics_edge_fade(h - cue_h, cue_h, h).abs() < 1e-5);
    assert!(lyrics::lyrics_edge_fade(h - cue_h + 10.0, cue_h, h).abs() < 1e-5);
    assert!(lyrics::lyrics_edge_fade(0.0, 120.0, h).abs() < 1e-5);
    assert!(lyrics::lyrics_edge_fade(h - 120.0, 120.0, h).abs() < 1e-5);

    // Full opacity throughout the center reading zone.
    assert!((lyrics::lyrics_edge_fade((h - cue_h) * 0.5, cue_h, h) - 1.0).abs() < 1e-5);
    assert!((lyrics::lyrics_edge_fade(200.0, cue_h, h) - 1.0).abs() < 1e-5);
    assert!((lyrics::lyrics_edge_fade(h - 200.0 - cue_h, cue_h, h) - 1.0).abs() < 1e-5);

    // Strictly monotonic symmetric ramp inside the top and bottom fade bands.
    let f20 = lyrics::lyrics_edge_fade(20.0, cue_h, h);
    let f64 = lyrics::lyrics_edge_fade(64.0, cue_h, h);
    let f100 = lyrics::lyrics_edge_fade(100.0, cue_h, h);
    assert!(f20 > 0.0 && f20 < f64 && f64 < f100 && f100 < 1.0);
    assert!((f64 - lyrics::lyrics_edge_fade(h - 64.0 - cue_h, cue_h, h)).abs() < 1e-5);

    // Tiny viewports still keep a centered cue at full opacity.
    assert!((lyrics::lyrics_edge_fade(40.0, 40.0, 120.0) - 1.0).abs() < 1e-5);
}

#[test]
fn gpu_lyrics_rotate_shared_cues_and_invalidate_same_track_edits() {
    use wavora_domain::{LyricCue, LyricText, LyricsDocument};
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(root.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    app.playback_state = wavora_domain::PlaybackState::Paused;
    app.duration_ms = 10000;
    let mut doc = LyricsDocument {
        cues: (0..3)
            .map(|i| LyricCue {
                id: format!("c{i}"),
                track_id: "lead".into(),
                start_ms: i * 1000,
                end_ms: None,
                texts: vec![LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: format!("Line {i}"),
                    segments: Vec::new(),
                }],
            })
            .collect(),
        ..LyricsDocument::default()
    };
    app.set_lyrics(Some(doc.clone()));
    let first = build_vfx_lyric_frame(&app).unwrap();
    app.position_ms = 1200;
    let second = build_vfx_lyric_frame(&app).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        first.next.as_ref().unwrap(),
        second.current.as_ref().unwrap()
    ));
    assert!(std::sync::Arc::ptr_eq(
        first.current.as_ref().unwrap(),
        second.prev.as_ref().unwrap()
    ));
    assert!((second.current_progress - 0.2).abs() < 1e-5);
    doc.cues[1].texts[0].text = "Edited".into();
    app.set_lyrics(Some(doc));
    let edited = build_vfx_lyric_frame(&app).unwrap().current.unwrap();
    assert_eq!(edited.text, "Edited");
    assert_ne!(edited.key, second.current.unwrap().key);
}

#[test]
fn fullbleed_floating_lyrics_allows_top_edge_drag_while_excluding_floating_buttons() {
    use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsDocument, LyricsMetadata};
    use wavora_visuals::vfx::{
        DeckSpec, DeckStyle, DockDeckConfig, LyricsSpec, LyricsStyle, PresentationLayout,
        VfxPresentationSpec,
    };

    let mut ui = Ui::headless().expect("headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().expect("create UI sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.open_lyrics_sheet_immediate();
    app.duration_ms = 120_000;
    app.set_lyrics(Some(LyricsDocument {
        offset_ms: 0,
        media: None,
        metadata: LyricsMetadata::default(),
        tracks: vec![LyricTrack {
            id: "main".into(),
            role: "main".into(),
            label: None,
            language: None,
            direction: None,
        }],
        cues: (0..20)
            .map(|i| LyricCue {
                id: format!("c{i}"),
                track_id: "main".into(),
                start_ms: (i as u64) * 4_000,
                end_ms: Some((i as u64 + 1) * 4_000),
                texts: vec![LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: format!("Overlay full-bleed lyric line {i}"),
                    segments: Vec::new(),
                }],
            })
            .collect(),
    }));

    // Full-bleed scroll lyrics presentation: layout = overlay, deck = dock, lyrics = scroll.
    let spec = VfxPresentationSpec {
        layout: Some(PresentationLayout::Overlay),
        deck: DeckSpec::style_only(DeckStyle::Dock(DockDeckConfig::default())),
        lyrics: LyricsSpec::style_only(LyricsStyle::Scroll),
    }
    .resolve();
    let (w, h) = (1280.0_f32, 800.0_f32);
    let geom = lyrics::StageFloatingChromeGeometry::resolve(w, h, 0.0, spec, false);

    let mut run_frame = |app: &mut App| {
        let input = portico_app::ui::Input::new((w, h), 1.0 / 60.0);
        ui.frame(&input, |frame| {
            lyrics::lyrics(app, frame, &app_icons, w, h, Language::English, None, spec);
        });
        assert!(
            ui.stats().overflow.is_empty(),
            "full-bleed floating lyrics overflowed: {:?}",
            ui.stats().overflow
        );
    };

    // 1. Pressing directly on the floating collapse button must NOT start a lyrics drag.
    app.set_pointer_state(
        (
            geom.collapse.x + geom.collapse.w * 0.5,
            geom.collapse.y + geom.collapse.h * 0.5,
        ),
        true,
        true,
        false,
    );
    run_frame(&mut app);
    assert!(
        !app.lyrics_drag_active(),
        "clicking floating collapse handle must not initiate lyrics drag"
    );

    // 2. Pressing in the top-left band (y=20, where a header bar used to block/clip)
    //    DOES start a full-bleed lyrics drag.
    app.set_pointer_state((200.0, 20.0), true, true, false);
    run_frame(&mut app);
    assert!(
        app.lyrics_drag_active(),
        "full-bleed lyrics stream must extend to the top edge (y=20)"
    );

    app_icons.unregister(&mut ui);
}

#[test]
fn hidden_lyrics_overlay_suppresses_scroll_stream_and_keeps_dock() {
    use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsDocument, LyricsMetadata};
    use wavora_visuals::vfx::{
        DeckSpec, DeckStyle, DockDeckConfig, LyricsSpec, LyricsStyle, PresentationLayout,
        VfxPresentationSpec,
    };

    let mut ui = Ui::headless().expect("headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().expect("create UI sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.open_lyrics_sheet_immediate();
    app.duration_ms = 120_000;
    app.set_lyrics(Some(LyricsDocument {
        offset_ms: 0,
        media: None,
        metadata: LyricsMetadata::default(),
        tracks: vec![LyricTrack {
            id: "main".into(),
            role: "main".into(),
            label: None,
            language: None,
            direction: None,
        }],
        cues: (0..12)
            .map(|i| LyricCue {
                id: format!("v{i}"),
                track_id: "main".into(),
                start_ms: (i as u64) * 3_000,
                end_ms: Some((i as u64 + 1) * 3_000),
                texts: vec![LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: format!("Hidden lyric line {i}"),
                    segments: Vec::new(),
                }],
            })
            .collect(),
    }));

    // Vinyl Halo presentation: layout = overlay, deck = dock, lyrics = hidden.
    let spec = VfxPresentationSpec {
        layout: Some(PresentationLayout::Overlay),
        deck: DeckSpec::style_only(DeckStyle::Dock(DockDeckConfig::default())),
        lyrics: LyricsSpec::style_only(LyricsStyle::Hidden),
    }
    .resolve();
    let (w, h) = (1280.0_f32, 800.0_f32);
    let geom = lyrics::StageFloatingChromeGeometry::resolve(w, h, 0.0, spec, true);
    assert!(
        geom.floating_deck.is_some(),
        "dock deck must remain visible when lyrics are hidden"
    );

    // Pressing anywhere on the stage center must NOT start a lyrics drag.
    app.set_pointer_state((w * 0.5, h * 0.5), true, true, false);
    let input = portico_app::ui::Input::new((w, h), 1.0 / 60.0);
    ui.frame(&input, |frame| {
        lyrics::lyrics(
            &mut app,
            frame,
            &app_icons,
            w,
            h,
            Language::English,
            None,
            spec,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "hidden-lyrics overlay overflowed: {:?}",
        ui.stats().overflow
    );
    assert!(
        !app.lyrics_drag_active(),
        "pressing stage center must not initiate lyrics drag when lyrics are hidden"
    );

    app_icons.unregister(&mut ui);
}

#[test]
fn slider_does_not_hijack_ancestor_scroll() {
    let size = (520.0, 520.0);
    let mut ui = Ui::headless().expect("create ui");
    let mut preamp = 0.0_f32;
    let effects = wavora_domain::AudioEffects::default();
    let mut eq_mutated = false;

    let mut run = |input: &Input, preamp: &mut f32, eq_mutated: &mut bool| {
        let mut offset = None;
        ui.frame(input, |frame| {
            frame
                .scroll_area("sfx-test-scroll")
                .width(520.0)
                .height(size.1)
                .show(|frame| {
                    frame.column().width(480.0).gap(space::SM).show(|frame| {
                        let mut mutations = super::equalizer::EffectsMutation::default();
                        super::equalizer::parameter(
                            frame,
                            super::equalizer::Parameter::Preamp,
                            &effects,
                            480.0,
                            Language::English,
                            &mut mutations,
                        );
                        if let Some(value) = mutations.preamp {
                            *preamp = value;
                        }
                        super::equalizer::sfx_equalizer_body(
                            frame,
                            &effects,
                            &[0.0; wavora_media::ANALYZER_BANDS],
                            48_000,
                            480.0,
                            Language::English,
                            &mut mutations,
                        );
                        if !mutations.bands.is_empty() {
                            *eq_mutated = true;
                        }
                        frame.spacer(600.0);
                    });
                });
            offset = frame.scroll_offset("sfx-test-scroll");
        });
        let snap = ui.snapshot().expect("snapshot scroll test");
        ui.activate(&snap).expect("activate scroll test");
        (offset.map_or(0.0, |(_, y)| y), snap)
    };

    // Use actual hit boxes so layout changes cannot turn this into a test
    // that only scrolls empty space between controls.
    let slider_center = |snap: &portico_app::ui::Snapshot, name: &str| {
        let rect = snap
            .accessibility_nodes()
            .into_iter()
            .find(|node| {
                node.role == portico_app::ui::A11yRole::Slider && node.name.as_deref() == Some(name)
            })
            .unwrap_or_else(|| panic!("missing slider {name}"))
            .bounds;
        let center = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        assert!((0.0..size.0).contains(&center.0) && (0.0..size.1).contains(&center.1));
        center
    };
    let settle = Input::new(size, 1.0 / 60.0);
    let (_, initial) = run(&settle, &mut preamp, &mut eq_mutated);
    let (x, y) = slider_center(&initial, "Preamp");
    let mut wheel_horiz = Input::new(size, 1.0 / 60.0);
    wheel_horiz.set_cursor(x, y);
    wheel_horiz.set_scroll(0.0, -2.0);
    run(&wheel_horiz, &mut preamp, &mut eq_mutated);
    let (scroll_after_horiz, scrolled) = run(&settle, &mut preamp, &mut eq_mutated);

    let (x, y) = slider_center(&scrolled, "100 Hz");
    let mut wheel_vert = Input::new(size, 1.0 / 60.0);
    wheel_vert.set_cursor(x, y);
    wheel_vert.set_scroll_pixels(0.0, -48.0);
    run(&wheel_vert, &mut preamp, &mut eq_mutated);
    let (scroll_after_vert, _) = run(&settle, &mut preamp, &mut eq_mutated);

    assert!(
        preamp.abs() < 1e-6,
        "scrolling over horizontal slider must never mutate its value, got {preamp}"
    );
    assert!(
        !eq_mutated,
        "scrolling over vertical EQ band sliders must never mutate band gains"
    );
    assert!(
        scroll_after_horiz > 0.0,
        "scrolling over horizontal slider must scroll ancestor container, got {scroll_after_horiz}"
    );
    assert!(
        scroll_after_vert > scroll_after_horiz + 30.0,
        "scrolling over vertical EQ sliders must keep scrolling ancestor container ({scroll_after_horiz} -> {scroll_after_vert})"
    );
}

#[test]
fn volume_popover_wheel_adjusts_by_single_step_without_double_stepping() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let tmp = tempfile::tempdir().expect("create isolated tempdir");
    let store = PersistenceStore::in_dir(tmp.path());
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.volume = 0.50;

    let size = (960.0, 640.0);
    let step = |ui: &mut Ui, app: &mut App, input: &Input, open_overlay: bool| {
        let (_sx, sy) = input.scroll();
        let (_spx, spy) = input.scroll_pixels();
        app.set_wheel_scroll_y(sy + spy / 40.0);
        let mut trigger_rect = Rect::default();
        ui.frame(input, |frame| {
            frame.column().width(size.0).height(size.1).show(|frame| {
                kit::fill(frame);
                frame
                    .row()
                    .width(size.0)
                    .height(PLAYER_HEIGHT)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        if open_overlay {
                            frame.place_open(super::player::VOLUME_OVERLAY_ID);
                        }
                        let trigger = super::player::volume_control(
                            app,
                            frame,
                            &app_icons,
                            Language::English,
                        );
                        trigger_rect = trigger.rect;
                    });
            });
        });
        let snap = ui.snapshot().expect("snapshot volume wheel frame");
        ui.activate(&snap).expect("activate volume wheel frame");
        trigger_rect
    };

    // Settle layout and open volume popover.
    let idle = Input::new(size, 1.0 / 60.0);
    let _ = step(&mut ui, &mut app, &idle, true);
    let anchor = step(&mut ui, &mut app, &idle, false);

    // 1. Scroll up directly over the vertical volume slider inside the open popover:
    //    must step by exactly +0.01 (never double-step).
    let mut over_slider = Input::new(size, 1.0 / 60.0);
    over_slider.set_cursor(anchor.x + anchor.w * 0.5, anchor.y - 100.0);
    over_slider.set_scroll(0.0, 1.0);
    let _ = step(&mut ui, &mut app, &over_slider, false);
    assert!(
        (app.volume - 0.51).abs() < 1e-4,
        "wheel over volume popover slider must adjust by exactly +0.01, got {}",
        app.volume
    );

    // 2. Scroll down over the volume trigger button itself: must step by -0.01.
    let mut over_trigger = Input::new(size, 1.0 / 60.0);
    over_trigger.set_cursor(anchor.x + anchor.w * 0.5, anchor.y + anchor.h * 0.5);
    over_trigger.set_scroll(0.0, -1.0);
    let _ = step(&mut ui, &mut app, &over_trigger, false);
    assert!(
        (app.volume - 0.50).abs() < 1e-4,
        "wheel over volume trigger button must adjust by exactly -0.01, got {}",
        app.volume
    );

    app_icons.unregister(&mut ui);
}

#[test]
fn settings_reset_controls_render_cleanly_across_languages_and_viewports() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().expect("create UI sandbox");
    let root = sandbox.path();
    let store = PersistenceStore::in_dir(root);
    let mut app = App::new(
        AppConfig::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    // 1. Settings -> SFX: playback reset row on wide & compact viewports.
    app.set_settings_category(SettingsCategory::Sfx);
    for (w, h) in [(1_280.0, 800.0), (480.0, 600.0)] {
        let input = Input::new((w, h), 1.0 / 60.0);
        for language in [Language::English, Language::SimplifiedChinese] {
            ui.frame(&input, |frame| {
                settings(
                    &mut fonts::WindowFonts::default(),
                    &mut app,
                    frame,
                    &app_icons,
                    w,
                    h,
                    language,
                    None,
                    None,
                );
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "Settings -> SFX overflowed at {w}x{h} in {language:?}: {:?}",
                ui.stats().overflow
            );
        }
    }

    // 2. Settings -> VFX: renders cleanly in both languages.
    app.set_settings_category(SettingsCategory::Vfx);
    let vis_input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    for language in [Language::English, Language::SimplifiedChinese] {
        ui.frame(&vis_input, |frame| {
            settings(
                &mut fonts::WindowFonts::default(),
                &mut app,
                frame,
                &app_icons,
                1_280.0,
                800.0,
                language,
                None,
                None,
            );
        });
        assert!(
            ui.stats().overflow.is_empty(),
            "Settings -> VFX overflowed in {language:?}: {:?}",
            ui.stats().overflow
        );
    }

    // 3. kit::button_xs respects control::XS height with and without Glyph::RotateCcw.
    let btn_input = Input::new((400.0, 120.0), 1.0 / 60.0);
    let mut text_only_rect = Rect::default();
    let mut with_icon_rect = Rect::default();
    for _ in 0..2 {
        ui.frame(&btn_input, |frame| {
            frame.row().gap(space::SM).items_center().show(|frame| {
                text_only_rect = kit::button_xs(
                    frame,
                    "test-reset-xs-text",
                    text(Language::English, Key::Reset),
                    None,
                    kit::Tone::Filled,
                )
                .rect;
                with_icon_rect = kit::button_xs(
                    frame,
                    "test-reset-xs-icon",
                    text(Language::SimplifiedChinese, Key::Reset),
                    Some(app_icons.get(Glyph::RotateCcw)),
                    kit::Tone::Ghost,
                )
                .rect;
            });
        });
        let snap = ui.snapshot().expect("snapshot button_xs frame");
        ui.activate(&snap).expect("activate button_xs frame");
    }
    assert!(
        (text_only_rect.h - control::XS).abs() < 0.5 && text_only_rect.w > 24.0,
        "unexpected text-only button_xs rect: {text_only_rect:?}"
    );
    assert!(
        (with_icon_rect.h - control::XS).abs() < 0.5 && with_icon_rect.w > 24.0,
        "unexpected icon button_xs rect: {with_icon_rect:?}"
    );

    app_icons.unregister(&mut ui);
}

#[test]
fn window_controls_clear_navigation_queue_and_lyrics_at_each_breakpoint() {
    let client = portico_app::window::WindowState {
        decoration: portico_app::window::DecorationMode::Client,
        can_minimize: true,
        can_maximize: true,
        ..Default::default()
    };
    for width in [320.0, 480.0, 760.0, 840.0, 960.0, 1173.0, 1380.0] {
        let group = window_chrome::cluster(client, width).unwrap();
        let controls = group.buttons;
        let right = controls.x + controls.w;
        assert_eq!(width - right, ROOT_PAD);
        let layout = chrome::header(width, Some(group));
        let nav = layout.nav;
        assert!(nav.x + nav.w <= layout.tools_start);
        assert!(nav.x + nav.w + GAP <= controls.x);
        assert_eq!((nav.y, nav.h), (controls.y, controls.h));
        for progress in [0.0, 0.5, 1.0] {
            let shell = shell_geometry(width, 650.0, progress);
            assert_eq!(shell.content_y, controls.y + controls.h + GAP);
            assert_eq!(ROOT_PAD, nav.x);
            assert_eq!(shell.body_height, 650.0 - shell.content_y - ROOT_PAD);
        }
        let stage = lyrics::StageFloatingChromeGeometry::resolve(
            width,
            650.0,
            0.0,
            wavora_visuals::vfx::ResolvedPresentation::default(),
            false,
        );
        assert!(
            stage.fullscreen.x + stage.fullscreen.w <= stage.collapse.x
                || stage.fullscreen.x >= stage.collapse.x + stage.collapse.w
        );
        assert!(!stage.hit_contains(right - space::MD, controls.y + space::MD, 0.0, false));
    }
}

#[test]
fn lyrics_curtain_covers_window_controls_and_owns_their_input() {
    use portico_app::window::{DecorationMode, WindowState};
    let root = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(root.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    let mut ui = Ui::headless().unwrap();
    ui.set_scale(1.5);
    let icons = Icons::register(&mut ui);
    let mut search = WindowUi::new("");
    let mut playlist = PlaylistDialog::default();
    let galleries = Galleries {
        current: None,
        playlists: &RefCell::new(ArtworkGallery::default()),
        queue: &ArtworkGallery::default(),
        albums: &RefCell::new(ArtworkGallery::default()),
        device: None,
    };
    let size = (960.0, 650.0);
    let mut render = |app: &mut App, state, input: &Input| {
        let (width, height) = input.display_size();
        let mut bounds = None;
        let mut action = None;
        ui.frame(input, |frame| {
            bounds = frame.node_bounds("lyrics-chrome-fullscreen");
            action = build(
                app,
                frame,
                &icons,
                width,
                height,
                state,
                galleries,
                None,
                &mut search,
                &mut playlist,
            );
        });
        let snapshot = ui.snapshot().unwrap();
        let close = text(app.language(), Key::WindowClose);
        assert_eq!(
            snapshot
                .accessibility_nodes()
                .iter()
                .any(|node| node.name.as_deref() == Some(close)),
            state.needs_client_frame() && !app.lyrics_sheet_settled_open()
        );
        ui.activate(&snapshot).unwrap();
        (bounds, action)
    };
    let window = WindowState {
        decoration: DecorationMode::Client,
        can_fullscreen: true,
        can_minimize: true,
        can_maximize: true,
        ..WindowState::default()
    };
    let native = WindowState {
        decoration: DecorationMode::Native,
        ..window
    };
    // Both ends of the navigation remain clickable beside the window capsule.
    for (width, x, expected) in [
        (320.0, 28.0, View::Home),
        (320.0, 168.0, View::Settings),
        (480.0, 40.0, View::Home),
        (480.0, 324.0, View::Settings),
        (760.0, 320.0, View::Favorites),
        (size.0, 60.0, View::Home),
        (size.0, 502.0, View::Playlists),
        (size.0, 810.0, View::Settings),
    ] {
        let y = ROOT_PAD + HEADER_HEIGHT * 0.5;
        let dims = (width, size.1);
        app.view = View::Library;
        let idle = Input::new(dims, 1.0 / 60.0);
        render(&mut app, native, &idle);
        render(&mut app, window, &idle);
        let mut press = Input::new(dims, 1.0 / 60.0);
        press.set_cursor(x, y);
        press.set_mouse_pressed(MouseButton::Left, true);
        press.set_mouse_down(MouseButton::Left, true);
        render(&mut app, window, &press);
        let mut release = Input::new(dims, 1.0 / 60.0);
        release.set_cursor(x, y);
        release.set_mouse_released(MouseButton::Left, true);
        assert_eq!(render(&mut app, window, &release).1, None);
        assert_eq!(app.view, expected, "at {width}px, x={x}");
    }
    let idle = Input::new(size, 1.0 / 60.0);
    app.open_lyrics_sheet_immediate();
    render(&mut app, window, &idle);
    let windowed = render(&mut app, window, &idle).0.unwrap();
    assert!(windowed.y < control::SM);
    let mut press = Input::new(size, 1.0 / 60.0);
    press.set_cursor(size.0 - 28.0, 36.0);
    press.set_mouse_pressed(MouseButton::Left, true);
    press.set_mouse_down(MouseButton::Left, true);
    render(&mut app, window, &press);
    let mut release = Input::new(size, 1.0 / 60.0);
    release.set_cursor(size.0 - 28.0, 36.0);
    release.set_mouse_released(MouseButton::Left, true);
    assert_eq!(render(&mut app, window, &release).1, None);
    assert!(app.lyrics_sheet_open());
    // The curtain's fullscreen button covers the close target. Drain each
    // click just as the runner does, leaving the stage unconfirmed.
    assert_eq!(app.take_stage_fullscreen_request(), Some(true));
    for state in [
        WindowState {
            fullscreen: true,
            ..window
        },
        native,
    ] {
        render(&mut app, state, &idle);
        let full = render(&mut app, state, &idle).0.unwrap();
        assert_eq!(windowed, full);
        render(&mut app, state, &press);
        assert_eq!(render(&mut app, state, &release).1, None);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        assert_eq!(app.take_stage_fullscreen_request(), None);
    }
    {
        let restricted = WindowState {
            can_fullscreen: false,
            ..window
        };
        let x = windowed.x + windowed.w * 0.5;
        let y = windowed.y + windowed.h * 0.5;
        press.set_cursor(x, y);
        release.set_cursor(x, y);
        for state in [restricted, window] {
            render(&mut app, state, &idle);
            render(&mut app, state, &press);
            render(&mut app, state, &release);
            assert!(!app.stage_fullscreen());
            assert_eq!(
                app.take_stage_fullscreen_request(),
                state.can_fullscreen.then_some(true)
            );
            app.observe_stage_fullscreen(state.can_fullscreen);
            assert_eq!(app.stage_fullscreen(), state.can_fullscreen);
        }
    }
    icons.unregister(&mut ui);
}

#[test]
fn plain_lyrics_scroll_without_seeking_or_emitting_a_vfx_window() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(sandbox.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    app.open_lyrics_sheet_immediate();
    app.set_lyrics_content(Some(wavora_domain::LyricsContent::Plain(
        "海风\n\nAnother verse\n".repeat(100),
    )));
    app.position_ms = 1234;
    assert!(app.anchor_lyric_cue_at(1234).is_none());
    assert_eq!(app.active_lyric_cues_at(1234), [] as [usize; 0]);
    assert!(build_vfx_lyric_frame(&app).is_none());
    let mut draw = |app: &mut App, delta| {
        let mut input = Input::new((1280., 800.), 1.0 / 60.0);
        input.set_cursor(820., 400.).set_scroll_pixels(0., delta);
        ui.frame(&input, |frame| {
            lyrics::lyrics(
                app,
                frame,
                &icons,
                1280.,
                800.,
                Language::English,
                None,
                wavora_visuals::vfx::ResolvedPresentation::default(),
            );
        });
        let snap = ui.snapshot().unwrap();
        ui.activate(&snap).unwrap();
        lyrics::last_optics_scroll_y().unwrap()
    };
    draw(&mut app, 0.);
    draw(&mut app, -240.);
    app.set_pointer_state((820., 400.), true, true, false);
    let y = draw(&mut app, 0.);
    assert!(y > 0.);
    assert!(!app.lyrics_drag_active());
    assert_eq!(app.position_ms, 1234);
    icons.unregister(&mut ui);
}

#[test]
fn typography_expanded_picker_fits_both_locales_at_maximum_scale() {
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let sandbox = tempfile::tempdir().unwrap();
    let mut app = App::new(
        AppConfig::default(),
        PersistenceStore::in_dir(sandbox.path()),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    app.set_settings_category(SettingsCategory::Interface);
    app.set_typography(wavora_fonts::Typography {
        interface_percent: 110,
        lyrics_percent: 120,
        ..Default::default()
    });
    let mut fonts = fonts::WindowFonts::default();
    fonts.sync(&app);
    let picker = fonts.picker.as_mut().unwrap();
    picker.open = Some(1);
    picker.imports = vec![(
        wavora_fonts::Source::Imported {
            digest: "a".repeat(64),
            index: 0,
        },
        "Extremely Long Font Name ".repeat(8),
    )];
    picker.removing = Some("a".repeat(64));
    picker.installed = vec![(
        wavora_fonts::Source::Installed("Test".into()),
        "Test".into(),
    )];
    for w in [480., 960.] {
        for language in [Language::English, Language::SimplifiedChinese] {
            ui.frame(&Input::new((w, 800.), 1. / 60.), |frame| {
                let _scope = fonts.registry.enter(frame, &fonts.resolved);
                frame.set_text_scale(1.1);
                settings(
                    &mut fonts, &mut app, frame, &icons, w, 800., language, None, None,
                );
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "{w} {language:?} {:?}",
                ui.stats().overflow
            );
        }
    }
    icons.unregister(&mut ui);
}

#[test]
#[allow(unsafe_code)]
fn lyrics_curtain_keeps_gpu_pixels_and_rounded_corners_during_repeated_slides() {
    use portico_app::gfx::{Canvas, CanvasPassOptions, Device, Surface};
    // Write directly so a native driver abort cannot discard buffered test output.
    let trace = |step: &str| {
        use std::io::Write;
        if std::env::var_os("OPTICS_TEST_REQUIRE_GPU").is_some() {
            let _ = writeln!(std::io::stderr(), "curtain GPU: {step}");
        }
    };
    trace("device creation");
    let device = match Device::new(true, &[], &[], 0) {
        Ok(device) => device,
        Err(err) => {
            assert!(
                std::env::var("OPTICS_TEST_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU required: {err:?}"
            );
            eprintln!("skipping curtain readback without GPU: {err:?}");
            return;
        }
    };
    trace("offscreen surface");
    let surface = Surface::offscreen_readback(&device, 640, 480).unwrap();
    let mut canvas = Canvas::new(&surface).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut renderer = VisualRenderer::new(wavora_visuals::vfx::VfxPaths::isolated(root.path()));
    // Drop the UI and its active snapshot before the renderer and device.
    // SAFETY: the device outlives the UI and all snapshots.
    let mut ui = unsafe { Ui::with_device(device.as_raw().cast()) }.unwrap();
    let state = wavora_visuals::shared_state();
    let mut pixels = vec![0; 640 * 480 * 4];
    for scale in [1.0, 1.25] {
        ui.set_scale(scale);
        renderer.vfx_mut().set_display_scale(scale);
        let (w, h) = (640. / scale, 480. / scale);
        for (progress, top) in [
            (0.05, 456),
            (0.5, 240),
            (0.95, 24),
            (1.0, 0),
            (0.5, 240),
            (0.2, 384),
        ] {
            let curtain = lyrics_curtain_geometry(h, progress);
            let rect = Rect {
                x: 0.,
                y: curtain.sheet_y,
                w,
                h,
            };
            let radii = [curtain.top_radius, curtain.top_radius, 0., 0.];
            state
                .write()
                .unwrap()
                .set_stage_viewport(Some((0., rect.y, w, h)));
            renderer.set_stage_radii(radii);
            trace(&format!("Chroma Wave scale={scale} progress={progress}"));
            let (list, rev) = renderer
                .prepare_and_record_stage_with_vfx(
                    Some(&device),
                    &state,
                    None,
                    false,
                    &wavora_media::AudioFeatures::default(),
                    0.,
                    false,
                    None,
                )
                .expect("built-in Chroma Wave");
            trace("UI frame");
            ui.frame(&Input::new((w, h), 1. / 60.), |frame| {
                frame.place(
                    "lyrics-curtain",
                    &PlaceOpts {
                        layout: LayoutOpts {
                            bg: palette().curtain_base(),
                            corner_radii: radii.into(),
                            ..LayoutOpts::default()
                        },
                        band: Band::Chrome,
                        interactive: true,
                        unclamped: true,
                        ..PlaceOpts::exact(rect)
                    },
                    |frame| {
                        frame.stack().width(w).height(h).show(|frame| {
                            stage_viewport(frame, list, rev, w, h);
                        });
                    },
                );
            });
            trace("snapshot");
            let snapshot = ui.snapshot().unwrap();
            trace("begin frame");
            let mut gfx = surface.begin_frame().unwrap();
            let raw = canvas.as_raw();
            trace("begin canvas session");
            let session = canvas
                .begin_session(
                    &mut gfx,
                    CanvasPassOptions {
                        clear: Some(palette().text.raw()),
                        damage: vec![],
                    },
                )
                .unwrap();
            trace("submit snapshot");
            // SAFETY: submit to a live canvas inside its active frame session.
            unsafe { snapshot.submit(raw.cast()) }.unwrap();
            trace("end canvas session");
            session.end().unwrap();
            trace("submit frame");
            let submitted = gfx.submit().unwrap();
            trace("present frame");
            submitted.present().unwrap();
            trace("readback");
            surface.read_pixels(&mut pixels).unwrap();
            let pixel = |x: usize, y: usize| &pixels[(640 * y + x) * 4..][..4];
            // Chroma Wave varies across the row. A missing layer exposes a flat ground.
            for y in [top + 2, 477] {
                assert_ne!(
                    pixel(120, y),
                    pixel(520, y),
                    "flat stage at {progress}, scale {scale}, row {y}"
                );
            }
            if top > 0 {
                assert_eq!(
                    pixel(0, top),
                    pixel(0, 0),
                    "top corner leaked at {progress}"
                );
                assert_eq!(pixel(639, top), pixel(639, 0));
            }
            ui.activate(&snapshot).unwrap();
        }
        trace("release stage");
        device.wait_idle().unwrap();
        renderer.clear_stage();
    }
}
