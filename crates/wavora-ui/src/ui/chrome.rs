//! The shell: sidebar, compact navigation, the content card, and toasts.

use super::kit::{self, Tone};
use super::shared::metric_alpha;
use super::*;
use optics_ui::sys::optics_ui_icon_id;
use std::cell::Cell;
use wavora_app::AppearancePreference;

/// Brand row, destination tiles, library rows, playlists header, footer.
const BRAND_HEIGHT: f32 = 40.0;
const TILE_HEIGHT: f32 = 64.0;
const FOOTER_HEIGHT: f32 = 40.0;
const SECTION_GAP: f32 = space::XL;

/// The glyph a destination draws with, solid when it is the current page.
pub(super) fn view_icon(app_icons: &Icons, view: View, selected: bool) -> optics_ui_icon_id {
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
            View::Albums => Key::Albums,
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
        .padding_xy(space::XS, space::XS)
        .cross(Align::Stretch)
        .show(|frame| {
            let inner = width - space::XS * 2.0;
            brand_row(frame, app_icons);
            frame.spacer(space::LG);

            // Primary destinations: a 2×2 grid of tiles.
            let tile_width = (inner - space::SM) * 0.5;
            for pair in [[View::Home, View::Library], [View::Albums, View::Visuals]] {
                frame.row().gap(space::SM).show(|frame| {
                    for view in pair {
                        let selected = is_current(app, view);
                        let id = format!("nav-tile-{view:?}");
                        if kit::nav_tile(
                            frame,
                            &id,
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
                frame.spacer(space::SM);
            }
            frame.spacer(SECTION_GAP - space::SM);

            // Library rows.
            for (view, trailing) in [
                (View::Favorites, None),
                (View::Recent, None),
                (View::Folders, None),
            ] {
                let selected = is_current(app, view);
                let id = format!("nav-row-{view:?}");
                if kit::nav_row(
                    frame,
                    &id,
                    view_label(language, view),
                    view_icon(app_icons, view, selected),
                    selected,
                    trailing,
                )
                .clicked
                {
                    navigate(app, view);
                }
                frame.spacer(space::XXS);
            }
            frame.spacer(SECTION_GAP);

            // Playlists.
            let playlists_selected = is_current(app, View::Playlists);
            frame
                .row()
                .height(control::SM)
                .gap(space::XS)
                .padding_xy(space::MD, 0.0)
                .items_center()
                .show(|frame| {
                    let (header, ()) = frame
                        .row()
                        .id_label("sidebar-playlists-header", text(language, Key::Playlists))
                        .flex(1.0)
                        .height(28.0)
                        .items_center()
                        .corner_radii(radius::SM)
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
                        });
                    if header.clicked {
                        navigate(app, View::Playlists);
                    }
                    if kit::icon_button(
                        frame,
                        "sidebar-new-playlist",
                        text(language, Key::NewPlaylist),
                        app_icons.get(Glyph::Plus),
                        28.0,
                        icon_size::SM,
                        Tone::Ghost,
                    )
                    .clicked
                    {
                        app.create_playlist_quick();
                        app.view = View::Playlists;
                    }
                });
            frame.spacer(space::XS);

            let fixed = BRAND_HEIGHT
                + space::LG
                + TILE_HEIGHT * 2.0
                + space::SM * 2.0
                + SECTION_GAP
                + (control::MD + space::XXS) * 3.0
                + SECTION_GAP
                + control::SM
                + space::XS
                + FOOTER_HEIGHT
                + space::SM
                + space::XS * 2.0;
            frame.size_next(0.0, (height - fixed).max(1.0));
            frame.scroll("sidebar-playlists", |frame| {
                frame
                    .column()
                    .gap(space::XXS)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        sidebar_playlists(app, frame, app_icons, playlist_artwork);
                    });
            });
            frame.spacer(space::SM);
            sidebar_footer(app, frame, app_icons, language);
        });
}

fn brand_row(frame: &mut Frame, app_icons: &Icons) {
    let p = palette();
    frame
        .row()
        .height(BRAND_HEIGHT)
        .gap(space::SM + space::XXS)
        .padding_xy(space::SM, 0.0)
        .items_center()
        .show(|frame| {
            frame
                .row()
                .width(30.0)
                .height(30.0)
                .items_center()
                .cross(Align::Center)
                .bg(p.accent)
                .corner_radii(9.0)
                .show(|frame| {
                    kit::fill(frame);
                    kit::glyph(frame, app_icons.get(Glyph::Wavora), 20.0, p.on_accent);
                    kit::fill(frame);
                });
            frame
                .text("Wavora")
                .size(type_scale::TITLE)
                .weight(700.0)
                .color(p.text)
                .show();
        });
}

fn sidebar_playlists(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    playlist_artwork: &ArtworkGallery<PlaylistId>,
) {
    let p = palette();
    let detail_open = app.view == View::Playlists && app.playlist_detail_open();
    let selected = app.selected_playlist_id();
    let mut clicked = None;
    for playlist in app.playlists() {
        let is_selected = detail_open && selected == Some(playlist.id);
        let row_id = format!("sidebar-pl-{}", playlist.id);
        let texture = playlist_artwork.texture(playlist.id);
        let (response, ()) = frame
            .row()
            .id_label(&row_id, &playlist.name)
            .height(control::MD)
            .gap(space::MD)
            .padding_xy(space::SM, 0.0)
            .items_center()
            .bg(if is_selected {
                p.surface_selected
            } else {
                Color::TRANSPARENT
            })
            .corner_radii(radius::MD)
            .show(|frame| {
                kit::artwork(frame, app_icons, texture, 28.0, radius::XS, Glyph::Playlist);
                frame
                    .text(&playlist.name)
                    .size(type_scale::LABEL)
                    .weight(if is_selected { 600.0 } else { 500.0 })
                    .color(if is_selected {
                        p.text
                    } else {
                        p.text_secondary
                    })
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

/// Library status (offline, track count or scan progress) and the
/// appearance and settings buttons.
fn sidebar_footer(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let p = palette();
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
        .padding_xy(space::SM, 0.0)
        .items_center()
        .show(|frame| {
            let (status_glyph, status_color, status) = if app.scanning {
                (
                    Glyph::Refresh,
                    p.accent_ink,
                    text(language, Key::Scanning).to_owned(),
                )
            } else {
                (
                    Glyph::Drive,
                    p.text_tertiary,
                    format!(
                        "{} {}",
                        app.tracks().len(),
                        text(language, Key::TracksInFolder)
                    ),
                )
            };
            kit::glyph(frame, app_icons.get(status_glyph), 14.0, status_color);
            frame
                .text(&status)
                .size(type_scale::CAPTION)
                .color(status_color)
                .flex(1.0)
                .ellipsis()
                .show();
            if kit::icon_button(
                frame,
                "sidebar-appearance",
                text(language, Key::Appearance),
                app_icons.get(appearance_glyph),
                control::SM,
                icon_size::MD,
                Tone::Ghost,
            )
            .clicked
            {
                app.set_appearance(next);
            }
            if kit::icon_button(
                frame,
                "sidebar-settings",
                text(language, Key::Settings),
                app_icons.pick(Glyph::Settings, is_settings),
                control::SM,
                icon_size::MD,
                if is_settings {
                    Tone::Active
                } else {
                    Tone::Ghost
                },
            )
            .clicked
            {
                app.view = View::Settings;
            }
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
        View::Favorites,
        View::Recent,
        View::Folders,
        View::Home,
        View::Library,
        View::Albums,
        View::Visuals,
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
                let fg = if selected { p.text } else { p.text_secondary };
                let (response, ()) = frame
                    .row()
                    .id_label(&id, view_label(language, view))
                    .flex(1.0)
                    .height(COMPACT_NAV_HEIGHT - space::XS * 2.0)
                    .gap(space::XS)
                    .items_center()
                    .cross(Align::Center)
                    .bg(if selected {
                        p.surface_selected
                    } else {
                        Color::TRANSPARENT
                    })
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
            mode: PlaceMode::Exact,
            rect: Rect {
                x: toast_x,
                y: toast_y,
                w: toast_width,
                h: 44.0,
            },
            transient: false,
            layout: LayoutOpts {
                padding: Insets::all(space::MD),
                gap: space::SM,
                cross: Align::Center,
                bg: fade(p.surface_raised),
                corner_radii: radius::LG.into(),
                shadow: Shadow::new(0.0, 8.0, 24.0, 0.0, fade(p.shadow)),
                min_width: toast_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::default()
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
    search_buf: &mut TextBuf,
    playlist_name_buf: &mut TextBuf,
) {
    let p = palette();
    let on_stage = app.view == View::Lyrics || app.view == View::Visuals;
    let immersive = app.view == View::Lyrics && frame.theme().scrollbar_width() < 0.01;
    let pad = if on_stage {
        0.0
    } else {
        space::XXL + space::XS
    };
    let inner_width = (width - pad * 2.0).max(1.0);
    let inner_height = (height - pad * 2.0).max(1.0);
    frame.size_next(width, height);
    frame
        .column()
        .flex(1.0)
        .gap(space::LG)
        .padding(pad)
        .cross(Align::Stretch)
        .bg(match app.view {
            View::Lyrics => Color::rgba(6, 8, 12, 226),
            View::Visuals => Color::TRANSPARENT,
            _ => p.surface,
        })
        .corner_radii(if immersive { 0.0 } else { radius::XL })
        .show(|frame| match app.view {
            View::Home => home::home(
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
            View::Lyrics => lyrics(
                app,
                frame,
                app_icons,
                width,
                height,
                language,
                galleries.current,
            ),
            View::Visuals => visuals::visuals(app, frame, app_icons, width, height, language),
            View::Settings => settings(app, frame, app_icons, inner_width, inner_height, language),
        });
}
