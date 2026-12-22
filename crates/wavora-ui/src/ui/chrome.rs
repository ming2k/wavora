//! The shell: sidebar, compact navigation, the content card, and toasts.

use super::kit;
use super::shared::metric_alpha;
use super::*;
use optics_ui::IconId;
use std::cell::Cell;
use wavora_app::AppearancePreference;

/// Library status anchor, destination tiles, recent row, playlists header, footer.
const STATUS_HEIGHT: f32 = 32.0;
const TILE_HEIGHT: f32 = 56.0;
const FOOTER_HEIGHT: f32 = 36.0;
const SECTION_GAP: f32 = space::XL;

/// The glyph a destination draws with, solid when it is the current page.
pub(super) fn view_icon(app_icons: &Icons, view: View, selected: bool) -> IconId {
    let glyph = match view {
        View::Home => Glyph::Home,
        View::Recent => Glyph::Clock,
        View::Library => Glyph::Music,
        View::Albums => Glyph::Album,
        View::Favorites => Glyph::Heart,
        View::Playlists => Glyph::Playlist,
        View::Folders => Glyph::Folder,
        View::Visuals | View::Lyrics => Glyph::Stage,
        View::Settings => Glyph::Settings,
    };
    app_icons.pick(glyph, selected)
}

/// The localized name of a destination.
pub(super) fn view_label(language: Language, view: View) -> &'static str {
    text(
        language,
        match view {
            View::Home => Key::Home,
            View::Recent => Key::Recent,
            View::Library => Key::Songs,
            View::Albums => Key::AlbumsTitle,
            View::Favorites => Key::Favorites,
            View::Playlists => Key::Playlists,
            View::Folders => Key::Folders,
            View::Visuals | View::Lyrics => Key::Stage,
            View::Settings => Key::Settings,
        },
    )
}

/// Whether `view` is the page on screen (detail pages count as their parent).
fn is_current(app: &App, view: View) -> bool {
    match view {
        View::Visuals => app.view == View::Visuals || app.view == View::Lyrics,
        View::Playlists => app.view == View::Playlists && !app.playlist_detail_open(),
        other => app.view == other,
    }
}

fn navigate(app: &mut App, view: View) {
    match view {
        View::Playlists => app.close_playlist_detail(),
        View::Albums => app.close_album(),
        _ => {}
    }
    app.view = view;
}

/// The desktop sidebar: it sits directly on the canvas, like the reference
/// layout, so the content and player cards read as the foreground.
pub(super) fn sidebar(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
) {
    let p = palette();
    frame
        .column()
        .width(width)
        .height(height)
        .gap(0.0)
        .padding_xy(space::SM, space::MD)
        .cross(Align::Stretch)
        .show(|frame| {
            let inner = width - space::SM * 2.0;

            // Top anchor: local library status (clicks through to Settings → Library).
            sidebar_library_status(app, frame, app_icons, language);
            frame.spacer(space::MD);

            // Zone 1: Primary destinations (2×2 grid of tiles).
            let tile_width = (inner - space::SM) * 0.5;
            for (row_idx, pair) in [
                [
                    (View::Home, "nav-tile-Home"),
                    (View::Library, "nav-tile-Library"),
                ],
                [
                    (View::Albums, "nav-tile-Albums"),
                    (View::Favorites, "nav-tile-Favorites"),
                ],
            ]
            .into_iter()
            .enumerate()
            {
                frame.row().gap(space::SM).show(|frame| {
                    for (view, id) in pair {
                        let selected = is_current(app, view);
                        if kit::nav_tile(
                            frame,
                            id,
                            view_label(language, view),
                            view_icon(app_icons, view, selected),
                            selected,
                            tile_width,
                        )
                        .clicked
                        {
                            navigate(app, view);
                        }
                    }
                });
                if row_idx == 0 {
                    frame.spacer(space::SM);
                }
            }
            frame.spacer(SECTION_GAP);

            // Zone 2: Recent listening history.
            let recent_selected = is_current(app, View::Recent);
            if kit::nav_row(
                frame,
                "nav-row-Recent",
                view_label(language, View::Recent),
                view_icon(app_icons, View::Recent, recent_selected),
                recent_selected,
                None,
            )
            .clicked
            {
                navigate(app, View::Recent);
            }
            frame.spacer(SECTION_GAP);

            // Zone 3: Playlists (non-clickable heading + frameless icon actions).
            let playlists_selected = is_current(app, View::Playlists);
            frame
                .row()
                .height(control::SM)
                .gap(space::XXS)
                .padding_xy(space::MD, 0.0)
                .items_center()
                .show(|frame| {
                    frame
                        .text(text(language, Key::Playlists))
                        .size(type_scale::CAPTION)
                        .weight(650.0)
                        .color(if playlists_selected {
                            p.text
                        } else {
                            p.text_tertiary
                        })
                        .show();
                    kit::fill(frame);
                    if kit::frameless_icon_button(
                        frame,
                        "sidebar-new-playlist",
                        text(language, Key::NewPlaylist),
                        app_icons.get(Glyph::Plus),
                        28.0,
                        icon_size::SM,
                        false,
                    )
                    .clicked
                    {
                        app.create_playlist_quick();
                        app.view = View::Playlists;
                    }
                    if kit::frameless_icon_button(
                        frame,
                        "sidebar-playlists-overview",
                        text(language, Key::Playlists),
                        app_icons.get(Glyph::ChevronRight),
                        28.0,
                        icon_size::SM,
                        playlists_selected,
                    )
                    .clicked
                    {
                        navigate(app, View::Playlists);
                    }
                });
            frame.spacer(space::XS);

            let fixed = space::MD * 2.0
                + STATUS_HEIGHT
                + space::MD
                + TILE_HEIGHT * 2.0
                + space::SM
                + SECTION_GAP
                + control::MD
                + SECTION_GAP
                + control::SM
                + space::XS
                + space::MD
                + FOOTER_HEIGHT;
            let playlists_height = (height - fixed).max(0.0);
            if playlists_height >= 1.0 {
                frame
                    .scroll_area("sidebar-playlists")
                    .height(playlists_height)
                    .show(|frame| {
                        frame
                            .column()
                            .gap(space::XXS)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                sidebar_playlists(
                                    app,
                                    frame,
                                    app_icons,
                                    playlist_artwork,
                                    language,
                                );
                            });
                    });
            }
            frame.spacer(space::MD);
            sidebar_footer(app, frame, app_icons, language);
        });
}

fn sidebar_playlists(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
    language: Language,
) {
    let p = palette();
    if app.playlists().is_empty() {
        let label = text(language, Key::CreateFirstPlaylist);
        let id = "sidebar-create-first-playlist";
        let motion = frame.motion(id);
        let fg = p
            .text_tertiary
            .lerp(p.text_secondary, motion.hover_t)
            .lerp(p.text_tertiary, motion.active_t * 0.25);
        let (response, ()) = frame
            .row()
            .id_label(id, label)
            .height(control::MD)
            .gap(space::SM)
            .padding_xy(space::MD, 0.0)
            .items_center()
            .bg(Color::TRANSPARENT)
            .show(|frame| {
                kit::glyph(frame, app_icons.get(Glyph::Plus), icon_size::SM, fg);
                frame
                    .text(label)
                    .size(type_scale::CAPTION)
                    .color(fg)
                    .flex(1.0)
                    .ellipsis()
                    .show();
            });
        if response.clicked {
            app.create_playlist_quick();
            app.view = View::Playlists;
        }
        return;
    }
    let detail_open = app.view == View::Playlists && app.playlist_detail_open();
    let selected = app.selected_playlist_id();
    let mut clicked = None;
    for playlist in app.playlists() {
        let is_selected = detail_open && selected == Some(playlist.id);
        let row_id = format!("sidebar-pl-{}", playlist.id);
        let motion = frame.motion(&row_id);
        let row_bg = if is_selected {
            p.surface_selected.lerp(p.pressed, motion.active_t * 0.45)
        } else {
            Color::TRANSPARENT
                .lerp(p.hover, motion.hover_t)
                .lerp(p.pressed, motion.active_t)
        };
        let label_color = if is_selected {
            p.text
        } else {
            p.text_secondary.lerp(p.text, motion.hover_t)
        };
        let texture = playlist_artwork.texture(playlist.id);
        let (response, ()) = frame
            .row()
            .id_label(&row_id, &playlist.name)
            .height(control::MD)
            .gap(space::MD)
            .padding_xy(space::MD, 0.0)
            .items_center()
            .bg(row_bg)
            .corner_radii(radius::MD)
            .show(|frame| {
                kit::artwork(frame, app_icons, texture, 28.0, radius::XS, Glyph::Playlist);
                frame
                    .text(&playlist.name)
                    .size(type_scale::LABEL)
                    .weight(if is_selected { 600.0 } else { 500.0 })
                    .color(label_color)
                    .flex(1.0)
                    .ellipsis()
                    .show();
            });
        if response.clicked {
            clicked = Some(playlist.id);
        }
    }
    if let Some(playlist_id) = clicked {
        app.open_playlist(playlist_id);
        app.view = View::Playlists;
    }
}

/// Top anchor showing local library track count or live scan state; clicks
/// through to Settings → Library to manage watched folders.
fn sidebar_library_status(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let p = palette();
    let id = "sidebar-library-status";
    let motion = frame.motion(id);
    let (status_glyph, icon_color, text_color, bg, status) = if app.scanning {
        (
            Glyph::Refresh,
            p.accent_ink,
            p.accent_ink,
            p.accent_soft.lerp(p.pressed, motion.active_t * 0.45),
            text(language, Key::Scanning).to_owned(),
        )
    } else {
        (
            Glyph::Drive,
            p.text_tertiary.lerp(p.text_secondary, motion.hover_t),
            p.text_secondary.lerp(p.text, motion.hover_t),
            Color::TRANSPARENT
                .lerp(p.hover, motion.hover_t)
                .lerp(p.pressed, motion.active_t),
            format!(
                "{} {}",
                app.tracks().len(),
                text(language, Key::TracksInFolder)
            ),
        )
    };
    let (response, ()) = frame
        .row()
        .id_label(id, text(language, Key::ManageFolders))
        .height(STATUS_HEIGHT)
        .gap(space::SM)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::MD)
        .show(|frame| {
            kit::glyph(frame, app_icons.get(status_glyph), 14.0, icon_color);
            frame
                .text(&status)
                .size(type_scale::CAPTION)
                .weight(550.0)
                .color(text_color)
                .flex(1.0)
                .ellipsis()
                .show();
        });
    kit::track_tooltip(
        id,
        text(language, Key::ManageFolders),
        response.rect,
        response.hovered,
        response.clicked,
    );
    if response.clicked {
        app.set_settings_category(SettingsCategory::Library);
        app.view = View::Settings;
    }
}

/// Minimalist frameless icon-only footer: appearance cycle and settings.
fn sidebar_footer(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let appearance = app.appearance();
    let (appearance_glyph, next) = match appearance {
        AppearancePreference::System => (Glyph::Monitor, AppearancePreference::Light),
        AppearancePreference::Light => (Glyph::Sun, AppearancePreference::Dark),
        AppearancePreference::Dark => (Glyph::Moon, AppearancePreference::System),
    };
    let is_settings = app.view == View::Settings;
    frame
        .row()
        .height(FOOTER_HEIGHT)
        .gap(space::XS)
        .padding_xy(space::XS, 0.0)
        .items_center()
        .show(|frame| {
            if kit::frameless_icon_button(
                frame,
                "sidebar-appearance",
                text(language, Key::Appearance),
                app_icons.get(appearance_glyph),
                control::SM,
                icon_size::MD,
                false,
            )
            .clicked
            {
                app.set_appearance(next);
            }
            if kit::frameless_icon_button(
                frame,
                "sidebar-settings",
                text(language, Key::Settings),
                app_icons.pick(Glyph::Settings, is_settings),
                control::SM,
                icon_size::MD,
                is_settings,
            )
            .clicked
            {
                app.view = View::Settings;
            }
            kit::fill(frame);
        });
}

/// The sidebar's width: the widest destination label must fit a tile row,
/// clamped to the design range.
///
/// Cached per language so steady-state frames avoid `measure_text` FFI calls.
pub(super) fn sidebar_intrinsic_width(frame: &Frame, language: Language) -> f32 {
    thread_local! {
        static CACHE: Cell<Option<(Language, f32)>> = const { Cell::new(None) };
    }
    if let Some((cached_language, cached)) = CACHE.get()
        && cached_language == language
    {
        return cached;
    }
    let row = |view: View| {
        icon_size::MD
            + space::MD
            + frame
                .measure_text(view_label(language, view), type_scale::BODY)
                .width
            + space::MD * 2.0
            + 40.0
    };
    let widest = [
        View::Recent,
        View::Home,
        View::Library,
        View::Albums,
        View::Favorites,
    ]
    .into_iter()
    .map(row)
    .fold(0.0_f32, f32::max);
    let width = (widest + space::XS * 2.0)
        .max(SIDEBAR_WIDTH)
        .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
    CACHE.set(Some((language, width)));
    width
}

/// Narrow-window navigation: a strip of destination chips above the card.
pub(super) fn compact_navigation(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    let p = palette();
    frame.size_next(0.0, COMPACT_NAV_HEIGHT);
    frame
        .row()
        .height(COMPACT_NAV_HEIGHT)
        .gap(space::XS)
        .padding(space::XS)
        .items_center()
        .bg(p.surface)
        .corner_radii(radius::XL)
        .show(|frame| {
            for view in [
                View::Home,
                View::Library,
                View::Albums,
                View::Favorites,
                View::Playlists,
                View::Settings,
            ] {
                let selected = is_current(app, view);
                let id = format!("compact-nav-{view:?}");
                let motion = frame.motion(&id);
                let fg = if selected {
                    p.text
                } else {
                    p.text_secondary.lerp(p.text, motion.hover_t)
                };
                let bg = if selected {
                    p.surface_selected.lerp(p.pressed, motion.active_t * 0.45)
                } else {
                    Color::TRANSPARENT
                        .lerp(p.hover, motion.hover_t)
                        .lerp(p.pressed, motion.active_t)
                };
                let (response, ()) = frame
                    .row()
                    .id_label(&id, view_label(language, view))
                    .flex(1.0)
                    .height(COMPACT_NAV_HEIGHT - space::XS * 2.0)
                    .gap(space::XS)
                    .items_center()
                    .cross(Align::Center)
                    .bg(bg)
                    .corner_radii(radius::LG)
                    .show(|frame| {
                        kit::fill(frame);
                        kit::glyph(
                            frame,
                            view_icon(app_icons, view, selected),
                            icon_size::SM,
                            fg,
                        );
                        frame
                            .text(view_label(language, view))
                            .size(type_scale::CAPTION)
                            .weight(600.0)
                            .color(fg)
                            .ellipsis()
                            .show();
                        kit::fill(frame);
                    });
                if response.clicked {
                    navigate(app, view);
                }
            }
        });
}

/// Transient toast, positioned at the top-right corner of the window.
pub(super) fn transient_toast(
    app: &App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
) {
    let Some(toast) = app.transient_toast() else {
        return;
    };
    let opacity = toast.opacity;
    if opacity <= f32::EPSILON {
        return;
    }
    let p = palette();
    let tone = if toast.is_error {
        p.danger
    } else {
        p.accent_ink
    };
    let text_w = frame.measure_text(toast.message, type_scale::LABEL).width;
    let toast_width = (text_w + 64.0)
        .max(200.0)
        .min((width - ROOT_PAD * 4.0).max(200.0));
    // Bottom-right, just above the player card: clear of every page header's
    // actions, and next to the controls that usually caused the message.
    let toast_x = (width - toast_width - ROOT_PAD * 2.0).max(8.0);
    let toast_y = (height - ROOT_PAD - PLAYER_HEIGHT - GAP - 44.0 - toast.offset_y).max(4.0);
    let fade = |c: Color| c.with_alpha(metric_alpha(f32::from(c.a()) * opacity));

    frame.place(
        "transient-toast",
        &PlaceOpts {
            band: Band::Notify,
            layout: LayoutOpts {
                padding: Insets::all(space::MD),
                gap: space::SM,
                cross: Align::Center,
                bg: fade(p.surface_raised),
                corner_radii: radius::LG.into(),
                shadow: p.elevation_toast(opacity),
                min_width: toast_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::exact(Rect {
                x: toast_x,
                y: toast_y,
                w: toast_width,
                h: 44.0,
            })
        },
        |frame| {
            frame.row().gap(space::SM).items_center().show(|frame| {
                let glyph = if toast.is_error {
                    Glyph::Alert
                } else {
                    Glyph::Check
                };
                kit::glyph(frame, app_icons.get(glyph), icon_size::MD, fade(tone));
                frame
                    .text(toast.message)
                    .size(type_scale::LABEL)
                    .color(fade(p.text))
                    .show();
            });
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn main_content(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    stage_host: Option<(
        &mut VisualRenderer,
        Option<&optics_gfx::Device>,
        &SharedVisualState,
    )>,
    search_buf: &mut TextBuf,
    playlist_name_buf: &mut TextBuf,
) {
    let p = palette();
    let on_stage = app.view == View::Visuals;
    let is_home = app.view == View::Home;
    let panel_insets = if on_stage || is_home {
        Insets::ZERO
    } else {
        // Each page reserves its trailing inset inside the scroll area.
        let pad = if app.view == View::Settings {
            settings::PAGE_PAD
        } else {
            CONTENT_PAD
        };
        Insets {
            top: pad,
            right: 0.0,
            bottom: pad,
            left: pad,
        }
    };
    let inner_width = (width - panel_insets.left - panel_insets.right).max(1.0);
    let inner_height = (height - panel_insets.top - panel_insets.bottom).max(1.0);
    frame.size_next(width, height);
    frame
        .column()
        .flex(1.0)
        .gap(space::LG)
        .padding(panel_insets)
        .cross(Align::Stretch)
        .bg(p.surface)
        .corner_radii(radius::XL)
        .show(|frame| match app.view {
            View::Home | View::Lyrics => home::home(
                app,
                frame,
                app_icons,
                inner_width,
                inner_height,
                language,
                galleries,
            ),
            View::Recent => recent(
                app,
                frame,
                app_icons,
                inner_width,
                inner_height,
                language,
                galleries,
            ),
            View::Library => {
                library(
                    app,
                    frame,
                    app_icons,
                    false,
                    inner_width,
                    inner_height,
                    language,
                    search_buf,
                );
            }
            View::Albums => albums::albums(
                app,
                frame,
                app_icons,
                inner_width,
                inner_height,
                language,
                galleries,
            ),
            View::Favorites => {
                library(
                    app,
                    frame,
                    app_icons,
                    true,
                    inner_width,
                    inner_height,
                    language,
                    search_buf,
                );
            }
            View::Playlists => {
                playlists_page(
                    app,
                    frame,
                    app_icons,
                    inner_width,
                    inner_height,
                    language,
                    galleries.playlists,
                    playlist_name_buf,
                );
            }
            View::Folders => {
                folders::folders(app, frame, app_icons, inner_width, inner_height, language);
            }

            View::Visuals => visuals::visuals(
                app,
                frame,
                app_icons,
                width,
                height,
                language,
                galleries.current,
                stage_host,
            ),
            View::Settings => settings(
                app,
                frame,
                app_icons,
                inner_width,
                inner_height,
                language,
                galleries.current,
                stage_host,
            ),
        });
}
