//! The shell: global navigation, the content card, and toasts.

use super::kit;
use super::shared::metric_alpha;
use super::*;
use portico_app::ui::IconId;
use wavora_app::AppearancePreference;

const TOOLS_WIDTH: f32 = control::SM * 2.0 + space::XS;

/// The glyph a destination draws with, solid when it is the current page.
pub(super) fn view_icon(app_icons: &Icons, view: View, selected: bool) -> IconId {
    let glyph = match view {
        View::Home => Glyph::Home,
        View::Recent => Glyph::Clock,
        View::Library => Glyph::Music,
        View::Albums => Glyph::Album,
        View::Favorites => Glyph::Heart,
        View::Playlists => Glyph::Playlist,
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
            View::Recent => Key::RecentlyPlayed,
            View::Library => Key::Songs,
            View::Albums => Key::AlbumsTitle,
            View::Favorites => Key::Favorites,
            View::Playlists => Key::Playlists,
            View::Settings => Key::Settings,
        },
    )
}

fn navigate(app: &mut App, view: View) {
    match view {
        View::Playlists => app.close_playlist_detail(),
        View::Albums => app.close_album(),
        _ => {}
    }
    app.view = view;
}

fn header_tools(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let appearance = app.appearance();
    let (appearance_glyph, next) = match appearance {
        AppearancePreference::System => (Glyph::Monitor, AppearancePreference::Light),
        AppearancePreference::Light => (Glyph::Sun, AppearancePreference::Dark),
        AppearancePreference::Dark => (Glyph::Moon, AppearancePreference::System),
    };
    let is_settings = app.view == View::Settings;
    frame
        .row()
        .width(TOOLS_WIDTH)
        .height(control::SM)
        .gap(space::XS)
        .items_center()
        .show(|frame| {
            if kit::frameless_icon_button(
                frame,
                "header-appearance",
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
                "header-settings",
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
        });
}

const DESTINATIONS: [(View, &str); 6] = [
    (View::Home, "nav-home"),
    (View::Library, "nav-library"),
    (View::Albums, "nav-albums"),
    (View::Favorites, "nav-favorites"),
    (View::Playlists, "nav-playlists"),
    (View::Settings, "nav-settings"),
];

/// The navigation and utility bounds also define the safe title drag region.
/// Neither the page nor the queue can change these horizontal positions.
pub(super) struct Header {
    pub nav: Rect,
    pub tools_start: f32,
    tools: bool,
}

pub(super) fn header(width: f32, controls: Option<window_chrome::Cluster>) -> Header {
    let end = controls.map_or(width - ROOT_PAD, |c| c.buttons.x - GAP);
    let available = (end - ROOT_PAD).max(0.0);
    let tabs = (DESTINATIONS.len() - 1) as f32;
    let inset = space::XS * 2.0;
    let minimum = tabs * (control::LG + control::MD) + inset;
    let preferred = tabs * (control::LG * 2.0 + space::MD) + inset;
    let tools = available >= minimum + control::LG + TOOLS_WIDTH;
    let tools_start = end - if tools { TOOLS_WIDTH } else { 0.0 };
    let nav = Rect {
        x: ROOT_PAD,
        y: ROOT_PAD,
        w: if tools {
            preferred.min(tools_start - ROOT_PAD - control::LG)
        } else {
            available
        },
        h: HEADER_HEIGHT,
    };
    Header {
        nav,
        tools_start,
        tools,
    }
}

pub(super) fn navigation(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
    width: f32,
    controls: Option<window_chrome::Cluster>,
) {
    let p = palette();
    let layout = header(width, controls);
    let nav = layout.nav;
    // Settings joins the navigation when there is no separate utility group.
    let views = if layout.tools {
        &DESTINATIONS[..DESTINATIONS.len() - 1]
    } else {
        &DESTINATIONS[..]
    };
    let show_labels =
        layout.tools || nav.w >= views.len() as f32 * (control::LG + control::MD) + space::XS * 2.0;
    frame
        .row()
        .height(nav.h)
        .gap(0.0)
        .items_center()
        .show(|frame| {
            frame
                .row()
                .width(nav.w)
                .height(nav.h)
                .gap(0.0)
                .padding(space::XS)
                .items_center()
                .bg(p.surface)
                .corner_radii(radius::PILL)
                .show(|frame| {
                    for &(view, id) in views {
                        let selected =
                            app.view == view || (view == View::Home && app.view == View::Recent);
                        if destination(
                            frame,
                            id,
                            view_label(language, view),
                            view_icon(app_icons, view, selected),
                            selected,
                            show_labels,
                        )
                        .clicked
                        {
                            navigate(app, view);
                        }
                    }
                });
            if layout.tools {
                frame.spacer(layout.tools_start - nav.x - nav.w);
                header_tools(app, frame, app_icons, language);
            }
        });
}

fn destination(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon: IconId,
    selected: bool,
    show_labels: bool,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let fg = if selected {
        p.accent_ink
    } else {
        p.text_secondary.lerp(p.text, motion.hover_t)
    };
    let bg = if selected {
        p.selected_fill(motion.hover_t, motion.active_t)
    } else {
        Color::TRANSPARENT
            .lerp(p.hover, motion.hover_t)
            .lerp(p.pressed, motion.active_t)
    };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .flex(1.0)
        .height(control::SM)
        .gap(0.0)
        .items_center()
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            kit::fill(frame);
            kit::glyph(frame, icon, icon_size::SM, fg);
            if show_labels {
                frame.spacer(space::SM);
                frame
                    .text(label)
                    .size(type_scale::LABEL)
                    .weight(600.0)
                    .color(fg)
                    .ellipsis()
                    .show();
            }
            kit::fill(frame);
        });
    if !show_labels {
        kit::track_tooltip(id, label, response.rect, response.hovered, response.clicked);
    }
    response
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
                let text_max_w =
                    (toast_width - space::MD * 2.0 - icon_size::MD - space::SM).max(40.0);
                kit::glyph(frame, app_icons.get(glyph), icon_size::MD, fade(tone));
                frame
                    .text(toast.message)
                    .max_width(text_max_w)
                    .size(type_scale::LABEL)
                    .color(fade(p.text))
                    .ellipsis()
                    .show();
            });
        },
    );
}

pub(super) fn main_content(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    stage_host: Option<VfxHost<'_>>,
    search_buf: &mut WindowUi,
    playlist_dialog: &mut PlaylistDialog,
) {
    let p = palette();
    let has_toolbar = !matches!(app.view, View::Home | View::Settings);
    let panel_insets = match app.view {
        View::Home => Insets::ZERO,
        View::Settings => Insets {
            top: settings::PAGE_PAD,
            left: settings::PAGE_PAD,
            bottom: settings::PAGE_PAD,
            right: 0.0,
        },
        // Collections scroll to the panel edge, including the final inset.
        _ => Insets {
            top: collection::TOP,
            left: CONTENT_PAD,
            ..Insets::ZERO
        },
    };
    let inner_width = (width - panel_insets.left - panel_insets.right).max(1.0);
    let inner_height = (height - panel_insets.top - panel_insets.bottom).max(1.0);
    frame.size_next(width, height);
    frame
        .column()
        .flex(1.0)
        .gap(if has_toolbar {
            collection::TOOLBAR_GAP
        } else {
            space::LG
        })
        .padding(panel_insets)
        .cross(Align::Stretch)
        .bg(p.surface)
        .corner_radii(radius::XL)
        .show(|frame| {
            let mut inner_height = inner_height;
            let mut back_clicked = false;
            if let Some(target) = app.back_target() {
                let label = view_label(language, target);
                back_clicked = kit::back_navigation(frame, app_icons, label).clicked;
                inner_height -= control::SM + collection::TOOLBAR_GAP;
            }
            match app.view {
                View::Home => home::home(
                    app,
                    frame,
                    app_icons,
                    inner_width,
                    inner_height,
                    language,
                    galleries,
                    &mut search_buf.scroll.home,
                ),
                View::Recent => recent(
                    app,
                    frame,
                    app_icons,
                    inner_width,
                    inner_height,
                    language,
                    galleries,
                    &mut search_buf.scroll.recent,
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
                        &mut search_buf.tracks,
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
                    &mut search_buf.scroll,
                    &mut search_buf.albums,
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
                        &mut search_buf.tracks,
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
                        galleries,
                        &mut search_buf.scroll.playlists,
                        playlist_dialog,
                    );
                }
                View::Settings => settings(
                    &mut search_buf.fonts,
                    app,
                    frame,
                    app_icons,
                    inner_width,
                    inner_height,
                    language,
                    galleries.current,
                    stage_host,
                ),
            }
            // Finish the current page before switching so the release frame stays populated.
            if back_clicked {
                app.go_back();
                app.request_animation_frame();
            }
        });
}
