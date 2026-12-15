use super::chrome::{sidebar, sidebar_intrinsic_width};
use super::menu_ui::{open_track_row_menu, track_row_menu};
use super::player::{PlayerIcon, playback_speed_button, playback_speed_toast, player_icon_button};
use super::queue::{queue_layout, queue_panel_animation};
use super::shared::{ellipsize, track_metadata};
use super::*;
use optics_ui::{Input, MouseButton, Ui};
use wavora_app::{AppConfig, AppState, PersistenceStore, UserData};
use wavora_visuals::{SharedVisualState, visual_themes};

#[test]
fn ellipsis_is_unicode_safe() {
    assert_eq!(ellipsize("春日长标题", 4), "春日长…");
    assert_eq!(ellipsize("short", 8), "short");
}

#[test]
fn queue_collapses_to_artwork_before_squeezing_the_content_panel() {
    assert_eq!(queue_layout(1_380.0, 190.0, true), QueueLayout::Detailed);
    assert_eq!(queue_layout(1_000.0, 190.0, true), QueueLayout::ArtworkOnly);
    assert_eq!(queue_layout(759.0, 0.0, false), QueueLayout::ArtworkOnly);
}

#[test]
fn queue_transition_reserves_space_without_squeezing_its_inner_layout() {
    let opening = queue_panel_animation(QueueLayout::ArtworkOnly, 0.4);
    assert!((opening.reserved_width - 40.0).abs() < f32::EPSILON);
    assert!((opening.slide_offset - ROOT_PAD * 0.6).abs() < f32::EPSILON);

    let open = queue_panel_animation(QueueLayout::ArtworkOnly, 1.0);
    assert!((open.reserved_width - QUEUE_COMPACT_WIDTH).abs() < f32::EPSILON);
    assert!(open.slide_offset.abs() < f32::EPSILON);
}

#[test]
fn queue_opening_compresses_content_panel_symmetrically() {
    let width = 1200.0;
    let sidebar_width = 190.0;
    let show_sidebar = true;
    let layout = queue_layout(width, sidebar_width, show_sidebar);

    let calc_panel_width = |progress: f32| {
        let animation = queue_panel_animation(layout, progress);
        let queue_width = animation.reserved_width;
        let queue_gap = GAP * progress;
        (width - sidebar_width - queue_width - if show_sidebar { GAP } else { 0.0 } - queue_gap)
            .max(1.0)
    };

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
}

#[test]
fn visual_theme_uses_each_theme_palette() {
    for (index, theme) in visual_themes().iter().enumerate() {
        let preset = theme.preset();
        let themed = super::theme(index);
        assert_eq!(
            themed.accent(),
            Color::rgba(preset.accent[0], preset.accent[1], preset.accent[2], 255)
        );
    }
}

#[test]
fn shell_geometry_matches_the_layout_reference() {
    // Desktop: sidebar, gutter, content card above the player card.
    let shell = shell_geometry(1_280.0, 800.0, View::Home, SIDEBAR_WIDTH, 0.0);
    assert!((shell.content_x - (ROOT_PAD + SIDEBAR_WIDTH + GAP)).abs() < 1e-4);
    assert!((shell.content_y - ROOT_PAD).abs() < 1e-4);
    assert!((shell.content_width - (1_280.0 - ROOT_PAD * 2.0 - SIDEBAR_WIDTH - GAP)).abs() < 1e-4);
    assert!((shell.content_height - (800.0 - ROOT_PAD * 2.0 - PLAYER_HEIGHT - GAP)).abs() < 1e-4);
    assert!(shell.show_player && !shell.show_compact_nav);

    // Narrow: no sidebar, a compact nav strip above the card.
    let narrow = shell_geometry(700.0, 800.0, View::Library, SIDEBAR_WIDTH, 0.0);
    assert!(narrow.sidebar_width.abs() < f32::EPSILON && narrow.show_compact_nav);

    // Immersive lyrics: the whole window, no chrome.
    let lyrics = shell_geometry(1_280.0, 800.0, View::Lyrics, SIDEBAR_WIDTH, 1.0);
    assert!(lyrics.pad.abs() < f32::EPSILON && !lyrics.show_player && !lyrics.show_queue);
    assert!((lyrics.content_height - 800.0).abs() < 1e-4);

    // The queue takes its width from the content card, never from the player.
    let queued = shell_geometry(1_280.0, 800.0, View::Home, SIDEBAR_WIDTH, 1.0);
    assert!(queued.content_width < shell.content_width);
    assert!((queued.content_height - shell.content_height).abs() < 1e-4);
}

#[test]
fn visual_theme_accent_follows_the_active_theme() {
    let mut app_theme = 0;
    let pure = active_theme_accent_of(app_theme);
    app_theme = 2;
    let ember = active_theme_accent_of(app_theme);
    assert_ne!(pure, ember, "different themes carry different accents");
    // Out-of-range indices wrap instead of panicking.
    let _ = active_theme_accent_of(usize::MAX);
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
            row_height: 40.0,
            show_header: true,
            viewport_height: Some(500.0),
        };
        table(
            frame,
            "test-large-table",
            &columns,
            row_count,
            opts,
            |_| false,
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
fn player_controls_have_distinct_ids_and_render_all_buttons() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((800.0, 100.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-test-{}", std::process::id()));
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    ui.frame(&input, |frame| {
        frame.row().show(|frame| {
            player_icon_button(
                frame,
                &app_icons,
                PlayerIcon::Mode(Glyph::Shuffle),
                false,
                "Mode",
            );
            player_icon_button(frame, &app_icons, PlayerIcon::Previous, false, "");
            player_icon_button(frame, &app_icons, PlayerIcon::Play, true, "");
            player_icon_button(frame, &app_icons, PlayerIcon::Next, false, "");
            playback_speed_button(&mut app, frame);
            player_icon_button(frame, &app_icons, PlayerIcon::VolumeHigh, false, "Volume");
        });
        playback_speed_toast(&app, frame, 800.0, 600.0, Language::English);
    });
    assert!(ui.stats().overflow.is_empty());
    let _ = std::fs::remove_dir_all(root);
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
        View::Folders,
        View::Visuals,
        View::Settings,
    ] {
        let outline = chrome::view_icon(&app_icons, view, false);
        let solid = chrome::view_icon(&app_icons, view, true);
        assert_ne!(
            outline,
            optics_ui::sys::optics_ui_icon_id::OPTICS_UI_ICON_NONE,
            "{view:?} has no glyph"
        );
        assert_ne!(outline, solid, "{view:?} has no solid (selected) form");
    }
    app_icons.unregister(&mut ui);
}

#[test]
fn sidebar_width_stays_inside_its_clamp_in_both_languages() {
    let mut ui = Ui::headless().expect("create headless ui");
    let input = Input::new((1_380.0, 860.0), 1.0 / 60.0);
    ui.frame(&input, |frame| {
        for language in [Language::English, Language::SimplifiedChinese] {
            let width = sidebar_intrinsic_width(frame, language);
            assert!(
                (SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH).contains(&width),
                "{language:?}: {width} escaped the documented clamp"
            );
            for view in [View::Favorites, View::Recent, View::Folders] {
                let label = chrome::view_label(language, view);
                let row = 18.0 + 12.0 * 3.0 + frame.measure_text(label, 13.5).width;
                assert!(width >= row, "{language:?}: {label} does not fit the rail");
            }
        }
    });
}

#[test]
fn sidebar_renders_cleanly_with_playlists() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-sidebar-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    // Quick create a playlist to ensure inline playlists section is exercised
    app.create_playlist_quick();
    assert_eq!(app.playlists().len(), 1);
    assert!(app.playlist_detail_open());

    for language in [Language::English, Language::SimplifiedChinese] {
        ui.frame(&input, |frame| {
            let width = sidebar_intrinsic_width(frame, language);
            let empty_gallery = ArtworkGallery::default();
            sidebar(
                &mut app,
                frame,
                &app_icons,
                width,
                800.0,
                language,
                &empty_gallery,
            );
        });
        assert!(
            ui.stats().overflow.is_empty(),
            "{language:?}: sidebar overflowed"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn transient_toast_renders_in_top_right_without_overflow() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-toast-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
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
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn library_and_sidebar_render_scanning_indicator_when_active() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-scan-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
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
        let sidebar_w = sidebar_intrinsic_width(frame, Language::English);
        let empty_gallery = ArtworkGallery::default();
        sidebar(
            &mut app,
            frame,
            &app_icons,
            sidebar_w,
            600.0,
            Language::English,
            &empty_gallery,
        );
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "scanning indicators should render cleanly without overflow"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn sidebar_and_library_scanning_indicators_do_not_leak_theme_fg() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-leak-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    app.scanning = true;

    let mut search_buf = TextBuf::new(64, "");
    ui.frame(&input, |frame| {
        let base_theme = theme(app.visual_stage.theme);
        frame.set_theme(base_theme);
        let expected_fg = base_theme.fg();

        let sidebar_w = sidebar_intrinsic_width(frame, Language::English);
        let empty_gallery = ArtworkGallery::default();
        sidebar(
            &mut app,
            frame,
            &app_icons,
            sidebar_w,
            600.0,
            Language::English,
            &empty_gallery,
        );
        assert_eq!(
            frame.theme().fg(),
            expected_fg,
            "sidebar scanning indicator must not leak accent fg into subsequent frame rendering"
        );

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
    let _ = std::fs::remove_dir_all(root);
}

fn active_theme_accent_of(theme: usize) -> [u8; 3] {
    let themes = visual_themes();
    themes[theme % themes.len()].preset().accent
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
    let root = std::env::temp_dir().join(format!("wavora-ui-rail-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    ui.frame(&input, |frame| {
        visuals::visual_theme_rail(&mut app, &app_icons, frame, 800.0, 52.0, Language::English);
        let _ = frame.button("after-rail-test-button");
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "ID stack imbalance would cause arena overflow or corruption"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn main_content_routes_visuals_view() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((800.0, 600.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-visuals-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");
    app.view = View::Visuals;

    let mut search_buf = TextBuf::new(64, "");
    let mut pl_buf = TextBuf::new(64, "");
    ui.frame(&input, |frame| {
        let empty_playlists = ArtworkGallery::default();
        let empty_queue = ArtworkGallery::default();
        let empty_albums = ArtworkGallery::default();
        let galleries = Galleries {
            current: None,
            playlists: &empty_playlists,
            queue: &empty_queue,
            albums: &empty_albums,
        };
        chrome::main_content(
            &mut app,
            frame,
            &app_icons,
            800.0,
            600.0,
            Language::English,
            galleries,
            &mut search_buf,
            &mut pl_buf,
        );
    });
    assert!(ui.stats().overflow.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn settings_interface_renders_cleanly_across_categories_and_languages() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!("wavora-ui-settings-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut config = AppConfig::default();
    config.library_roots = vec![std::path::PathBuf::from("/music/sample")];
    let mut app = App::new(
        config,
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    for language in [Language::English, Language::SimplifiedChinese] {
        for category in [
            SettingsCategory::All,
            SettingsCategory::Playback,
            SettingsCategory::Visuals,
            SettingsCategory::Library,
            SettingsCategory::System,
        ] {
            app.set_settings_category(category);
            ui.frame(&input, |frame| {
                settings(&mut app, frame, &app_icons, 1_280.0, 800.0, language);
            });
            assert!(
                ui.stats().overflow.is_empty(),
                "{language:?} {category:?}: settings overflowed"
            );
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn settings_interface_adapts_to_narrow_layouts() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let input = Input::new((480.0, 600.0), 1.0 / 60.0);
    let root = std::env::temp_dir().join(format!(
        "wavora-ui-settings-narrow-test-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    ui.frame(&input, |frame| {
        settings(&mut app, frame, &app_icons, 480.0, 600.0, Language::English);
    });
    assert!(
        ui.stats().overflow.is_empty(),
        "settings overflowed on narrow layout"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn settings_state_mutations_and_actions() {
    let root = std::env::temp_dir().join(format!(
        "wavora-ui-settings-actions-test-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut config = AppConfig::default();
    config.library_roots = vec![
        std::path::PathBuf::from("/music/rock"),
        std::path::PathBuf::from("/music/jazz"),
    ];
    config.volume = 0.8;
    config.playback_mode = PlaybackMode::Sequential;
    config.playback_speed = PlaybackSpeed::NORMAL;

    let mut app = App::new(
        config,
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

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

    // Test playlist display mutation
    app.set_playlist_display(PlaylistDisplay::Covers);
    assert_eq!(app.playlist_display(), PlaylistDisplay::Covers);

    // Test library root removal (roots are sorted by normalize())
    let removed = app.remove_library_root(0);
    assert_eq!(removed, Some(std::path::PathBuf::from("/music/jazz")));
    assert_eq!(app.library_roots().len(), 1);
    assert_eq!(
        app.library_roots()[0],
        std::path::PathBuf::from("/music/rock")
    );

    // Test settings category
    app.set_settings_category(SettingsCategory::Playback);
    assert_eq!(app.settings_category, SettingsCategory::Playback);

    let _ = std::fs::remove_dir_all(root);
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
    let root = std::env::temp_dir().join(format!("wavora-ui-menu-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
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
            artwork: None,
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
        AppState::default(),
        UserData::default(),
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
        open_track_row_menu(&mut app, frame, track_id, anchor);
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

    let _ = std::fs::remove_dir_all(root);
}

/// An unknown track cannot open a menu: every item would resolve to nothing.
#[test]
fn track_row_menu_refuses_a_track_outside_the_catalog() {
    let mut ui = Ui::headless().expect("create headless ui");
    let app_icons = Icons::register(&mut ui);
    let root = std::env::temp_dir().join(format!("wavora-ui-menu-unknown-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let store = PersistenceStore::at(
        root.join("config.json"),
        root.join("state.json"),
        root.join("data.json"),
    );
    let mut app = App::new(
        AppConfig::default(),
        AppState::default(),
        UserData::default(),
        store,
        &[],
        SharedVisualState::default(),
    )
    .expect("create test app");

    let idle = Input::new((1_280.0, 800.0), 1.0 / 60.0);
    ui.frame(&idle, |frame| {
        open_track_row_menu(
            &mut app,
            frame,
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

    let _ = std::fs::remove_dir_all(root);
}
