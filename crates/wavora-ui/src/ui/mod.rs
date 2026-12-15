mod albums;
mod chrome;
pub(crate) mod compose;
mod folders;
mod home;
pub(crate) mod icons;
pub(crate) mod kit;
mod library;
mod lyrics;
mod menu_ui;
mod player;
mod playlists;
mod queue;
mod recent;
mod settings;
mod shared;
pub mod style;
mod visuals;

#[cfg(test)]
mod tests;

use chrome::{compact_navigation, main_content, sidebar, sidebar_intrinsic_width, transient_toast};
use library::library;
use lyrics::lyrics;
use menu_ui::track_row_menu;
use player::{playback_mode_toast, playback_speed_toast, player_bar};
use playlists::playlists as playlists_page;
use queue::{queue, queue_layout, queue_panel_animation};
use recent::recent;
use settings::settings;

// Cross-module helpers live in their own modules; feature modules reach
// them with a plain `use` sibling import rather than a re-export here
// (re-exports would force the items to crate-visible).

use crate::artwork::ArtworkGallery;
use crate::ui_widgets::tokens::{control, icon as icon_size, radius, space, type_scale};
use crate::ui_widgets::{inspector_group, inspector_note, inspector_section, inspector_slider};
use compose::{
    TableColumn, TableOpts, adjust_float_on_scroll, place_hovered, scroll_offset, scroll_to, table,
    with_theme,
};
use icons::{Glyph, Icons};
use optics_ui::{
    Align, Band, Color, Frame, Insets, LayoutOpts, PlaceMode, PlaceOpts, Rect, Response, Shadow,
    TextBuf, Theme,
};
use std::cell::RefCell;
use std::ffi::c_void;
use style::palette;
use wavora_app::{App, PlaylistDisplay, ScanPolicy, SettingsCategory, View};
use wavora_domain::{PlaybackMode, PlaybackSpeed, PlaylistId, Track, TrackId, format_duration};
use wavora_i18n::{Key, Language, LanguagePreference, text, visual_theme_text};
use wavora_visuals::{
    LightAudioResponse, LightFalloff, LightMaterialKind, LightPalette, LightSourceShape,
    MAX_LIGHT_SOURCES, SUBJECT_EFFECTS, visual_themes,
};

/// Inset between the window edge and the shell panels.
const ROOT_PAD: f32 = 12.0;
/// Gutter between shell panels.
const GAP: f32 = 12.0;
const COMPACT_NAV_HEIGHT: f32 = 48.0;
/// The floating player card.
const PLAYER_HEIGHT: f32 = 84.0;
const TIMELINE_TRACK_THICKNESS: f32 = 4.0;
const TIMELINE_KNOB_SIZE: f32 = 12.0;
const TIMELINE_TIME_WIDTH: f32 = 40.0;
const TIMELINE_GAP: f32 = 10.0;
pub(super) const SIDEBAR_MIN_WIDTH: f32 = 216.0;
pub(super) const SIDEBAR_MAX_WIDTH: f32 = 260.0;
pub(super) const SIDEBAR_WIDTH: f32 = 232.0;
const QUEUE_PANEL_WIDTH: f32 = 300.0;
const QUEUE_COMPACT_WIDTH: f32 = 100.0;
const QUEUE_FULL_MIN_CONTENT_WIDTH: f32 = 520.0;
const QUEUE_ITEM_HEIGHT: f32 = 64.0;
const QUEUE_ARTWORK_SIZE: f32 = 48.0;
/// Width at which the sidebar mounts.
const DESKTOP_MIN_WIDTH: f32 = 760.0;
/// Width at which Lyrics becomes chrome-less.
const IMMERSIVE_MIN_WIDTH: f32 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueLayout {
    Detailed,
    ArtworkOnly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct QueuePanelAnimation {
    reserved_width: f32,
    slide_offset: f32,
}

#[derive(Clone, Copy)]
struct QueueItem<'a> {
    position: usize,
    title: &'a str,
    metadata: Option<&'a str>,
    artwork: Option<*mut c_void>,
    active: bool,
}

impl QueueLayout {
    const fn width(self) -> f32 {
        match self {
            Self::Detailed => QUEUE_PANEL_WIDTH,
            Self::ArtworkOnly => QUEUE_COMPACT_WIDTH,
        }
    }
}

// Album covers the views drew this frame, keyed by [`album_token`]; the
// runner reconciles the album gallery with them after the build.
thread_local! {
    static ALBUM_REQUESTS: RefCell<Vec<(u64, String)>> = const { RefCell::new(Vec::new()) };
}

/// Stable texture key for an album (FNV-1a over its key).
#[must_use]
pub fn album_token(key: &str) -> u64 {
    key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Record that `album`'s cover is on screen this frame.
fn request_album_cover(token: u64, cover_uri: &str) {
    ALBUM_REQUESTS.with_borrow_mut(|requests| {
        if !requests.iter().any(|(seen, _)| *seen == token) {
            requests.push((token, cover_uri.to_owned()));
        }
    });
}

/// Take the covers requested during the last build.
#[must_use]
pub fn take_album_requests() -> Vec<(u64, String)> {
    ALBUM_REQUESTS.with_borrow_mut(std::mem::take)
}

/// The Optics theme for `theme_index` in the dark appearance (tests, tools).
#[must_use]
pub fn theme(theme_index: usize) -> Theme {
    crate::ui_widgets::Palette::new(
        crate::ui_widgets::Appearance::Dark,
        style::theme_accent(theme_index),
    )
    .theme()
}

/// Accent RGB of the active bundled theme.
#[must_use]
pub fn active_theme_accent(app: &App) -> [u8; 3] {
    style::theme_accent(app.visual_stage.theme)
}

/// Artwork sources the frame draws from.
#[derive(Clone, Copy)]
pub struct Galleries<'a> {
    pub current: Option<*mut c_void>,
    pub playlists: &'a ArtworkGallery<PlaylistId>,
    pub queue: &'a ArtworkGallery<TrackId>,
    pub albums: &'a ArtworkGallery<u64>,
}

/// Shell geometry for one frame, derived from the window size and state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shell {
    pad: f32,
    sidebar_width: f32,
    show_player: bool,
    show_compact_nav: bool,
    queue_layout: QueueLayout,
    queue_animation: QueuePanelAnimation,
    queue_gap: f32,
    show_queue: bool,
    content_x: f32,
    content_y: f32,
    content_width: f32,
    content_height: f32,
}

#[allow(clippy::fn_params_excessive_bools)]
fn shell_geometry(
    width: f32,
    height: f32,
    view: View,
    sidebar_width: f32,
    queue_progress: f32,
) -> Shell {
    let immersive = view == View::Lyrics && width >= IMMERSIVE_MIN_WIDTH;
    let pad = if immersive { 0.0 } else { ROOT_PAD };
    let show_sidebar = width >= DESKTOP_MIN_WIDTH && !immersive;
    let sidebar_width = if show_sidebar { sidebar_width } else { 0.0 };
    let show_queue = queue_progress > f32::EPSILON && !immersive;
    let queue_layout = queue_layout(width, sidebar_width, show_sidebar);
    let queue_animation =
        queue_panel_animation(queue_layout, if show_queue { queue_progress } else { 0.0 });
    let queue_gap = if show_queue {
        GAP * queue_progress
    } else {
        0.0
    };
    let show_player = !immersive;
    let show_compact_nav = !show_sidebar && !immersive && view != View::Visuals;
    let content_x = pad
        + if show_sidebar {
            sidebar_width + GAP
        } else {
            0.0
        };
    let nav = if show_compact_nav {
        COMPACT_NAV_HEIGHT + GAP
    } else {
        0.0
    };
    let content_y = pad + nav;
    let content_width = (width
        - pad * 2.0
        - if show_sidebar {
            sidebar_width + GAP
        } else {
            0.0
        }
        - queue_animation.reserved_width
        - queue_gap)
        .max(1.0);
    let content_height = (height
        - pad * 2.0
        - nav
        - if show_player {
            PLAYER_HEIGHT + GAP
        } else {
            0.0
        })
    .max(1.0);
    Shell {
        pad,
        sidebar_width,
        show_player,
        show_compact_nav,
        queue_layout,
        queue_animation,
        queue_gap,
        show_queue,
        content_x,
        content_y,
        content_width,
        content_height,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    galleries: Galleries<'_>,
    search_buf: &mut TextBuf,
    playlist_name_buf: &mut TextBuf,
) {
    let palette = style::palette_for(app);
    style::install(palette);
    let base_theme = palette.theme().with_bg(palette.canvas);
    let active_theme = if app.view == View::Lyrics {
        base_theme
            .with_scrollbar_width(0.0001)
            .with_scrollbar_track_color(Color::TRANSPARENT)
            .with_scrollbar_thumb_color(Color::TRANSPARENT)
            .with_scrollbar_thumb_hover_color(Color::TRANSPARENT)
            .with_scrollbar_thumb_active_color(Color::TRANSPARENT)
    } else {
        base_theme
    };
    frame.set_theme(active_theme);
    let language = app.language();
    let sidebar_width = sidebar_intrinsic_width(frame, language);
    let queue_progress = app.queue_panel_progress();
    let shell = shell_geometry(width, height, app.view, sidebar_width, queue_progress);
    if !shell.show_queue {
        app.update_queue_hover(None);
    }

    // The Visual Stage paints under the content card. While its reveal runs
    // the rect grows from the card's bottom edge upward, so the stage reads as
    // unfolding out of the player card beneath it.
    let visuals_reveal = app.visuals_reveal();
    if (app.view == View::Lyrics || app.view == View::Visuals) && visuals_reveal > f32::EPSILON {
        let stage_height = shell.content_height * visuals_reveal;
        let stage_y = shell.content_y + shell.content_height - stage_height;
        app.set_visual_viewport(Some((
            shell.content_x,
            stage_y,
            shell.content_width,
            stage_height,
        )));
    } else {
        app.set_visual_viewport(None);
    }

    frame
        .row()
        .flex(1.0)
        .gap(0.0)
        .padding(shell.pad)
        .cross(Align::Stretch)
        .show(|frame| {
            if shell.sidebar_width > 0.0 {
                sidebar(
                    app,
                    frame,
                    app_icons,
                    shell.sidebar_width,
                    height - shell.pad * 2.0,
                    language,
                    galleries.playlists,
                );
                frame.spacer(GAP);
            }
            frame
                .column()
                .flex(1.0)
                .gap(GAP)
                .cross(Align::Stretch)
                .show(|frame| {
                    if shell.show_compact_nav {
                        compact_navigation(app, frame, app_icons, language);
                    }
                    main_content(
                        app,
                        frame,
                        app_icons,
                        shell.content_width,
                        shell.content_height,
                        language,
                        galleries,
                        search_buf,
                        playlist_name_buf,
                    );
                    if shell.show_player {
                        player_bar(
                            app,
                            frame,
                            app_icons,
                            shell.content_width,
                            language,
                            galleries.current,
                        );
                    }
                });
            if shell.show_queue {
                frame.spacer(shell.queue_gap);
                queue(
                    app,
                    frame,
                    app_icons,
                    height - shell.pad * 2.0,
                    language,
                    galleries.queue,
                    shell.queue_layout,
                    shell.queue_animation,
                );
            }
        });
    // The row menu is a popup band: built last so it is anchored in the same
    // frame the row that opened it was laid out in (its anchor is that row's
    // *last* frame rect), and so nothing after it can cover it.
    track_row_menu(app, frame, app_icons, language);
    playback_mode_toast(app, frame, width, height, language);
    playback_speed_toast(app, frame, width, height, language);
    transient_toast(app, frame, app_icons, width, height);
}
