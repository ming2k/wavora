mod albums;
mod chrome;
pub(crate) mod compose;
mod equalizer;
mod folders;
pub(crate) mod fonts;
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
pub(crate) mod stage_compositor;
pub mod style;
mod vfx_port;
mod visuals;
pub(crate) mod window_chrome;
pub(crate) use visuals::install_vfx_paths;

#[cfg(test)]
mod tests;

use chrome::{main_content, navigation, transient_toast};
use library::library;
use lyrics::{
    StageFloatingChromeGeometry, lyrics_with_offset, render_stage_floating_chrome,
    stage_has_behind_glass_ui,
};
use menu_ui::track_row_menu;
use player::{playback_mode_toast, playback_speed_toast, player_bar};
pub use playlists::PlaylistDialog;
use playlists::playlists as playlists_page;
use queue::{queue, queue_layout, queue_panel_animation};
use recent::recent;
use settings::settings;
pub use stage_compositor::StageCompositor;
pub use window_chrome::Action as WindowAction;

// Cross-module helpers live in their own modules; feature modules reach
// them with a plain `use` sibling import rather than a re-export here
// (re-exports would force the items to crate-visible).

use crate::artwork::{ArtworkGallery, ArtworkTexture};
use crate::ui_widgets::tokens::player::HEIGHT as PLAYER_HEIGHT;
use crate::ui_widgets::tokens::{
    collection, control, icon as icon_size, radius, space, type_scale,
};
use compose::{TableColumn, TableOpts, adjust_float_on_scroll, table, with_theme};
use icons::{Glyph, Icons};
use portico_app::ui::{
    Align, Band, Color, Frame, Insets, LayoutOpts, PlaceMode, PlaceOpts, Rect, Response, TextBuf,
};
use std::cell::RefCell;
use style::palette;
use wavora_app::{App, ScanPolicy, SettingsCategory, View};
use wavora_domain::{
    PlaybackMode, PlaybackSpeed, PlaylistId, TimeStretchMode, Track, TrackId, format_duration,
};
use wavora_i18n::{Key, Language, LanguagePreference, builtin_theme_text, text};
use wavora_visuals::{SharedVisualState, VisualRenderer};

/// Inset between the window edge and the shell panels.
const ROOT_PAD: f32 = space::MD;
/// Gutter between shell panels.
const GAP: f32 = space::MD;
/// Visual content margin inside the main surface card.
pub(super) const CONTENT_PAD: f32 = space::XXL + space::XS;
const HEADER_HEIGHT: f32 = control::MD;
const QUEUE_PANEL_WIDTH: f32 = 300.0;
/// Symmetric horizontal/vertical padding of the compact artwork-only queue rail.
/// Must be at least [`crate::ui_widgets::SCROLLBAR_RESERVE`] so overflowing
/// vertical scroll never clips the trailing edge of the square tiles.
const QUEUE_COMPACT_PANEL_PAD: f32 = space::LG;
const _: () = assert!(QUEUE_COMPACT_PANEL_PAD >= crate::ui_widgets::SCROLLBAR_RESERVE);
const QUEUE_COMPACT_ROW_PAD: f32 = space::XS;
const QUEUE_ARTWORK_SIZE: f32 = 48.0;
const QUEUE_COMPACT_ITEM_SIZE: f32 = QUEUE_ARTWORK_SIZE + QUEUE_COMPACT_ROW_PAD * 2.0;
const QUEUE_COMPACT_WIDTH: f32 = QUEUE_COMPACT_ITEM_SIZE + QUEUE_COMPACT_PANEL_PAD * 2.0;
const QUEUE_FULL_MIN_CONTENT_WIDTH: f32 = 520.0;
const QUEUE_ITEM_HEIGHT: f32 = 64.0;

/// Per-frame geometry and choreography for the bottom-up / top-down Lyrics
/// curtain overlay (`Band::Chrome`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricsCurtainGeometry {
    /// Top Y coordinate of the full-height curtain (`height` offscreen -> `0.0` docked).
    pub sheet_y: f32,
    /// Leading top-left / top-right corner radius (`radius::XL` in flight -> `0.0` docked).
    pub top_radius: f32,
    /// Subtle vertical parallax lag (`+20px` -> `0px`) for foreground lyrics content.
    pub(super) content_parallax_y: f32,
    /// Smooth foreground opacity (`0.0` -> `1.0`) while the solid curtain travels.
    pub(super) content_opacity: f32,
    /// Whether the curtain is actively mid-flight (suppresses drag-to-seek).
    pub(super) mid_flight: bool,
}

/// Computes the curtain's vertical travel, top-edge corner docking, and
/// foreground parallax/opacity choreography from spring `progress` (`0.0..=1.0`).
#[must_use]
pub fn lyrics_curtain_geometry(height: f32, progress: f32) -> LyricsCurtainGeometry {
    let t = progress.clamp(0.0, 1.0);
    let sheet_y = (1.0 - t) * height;
    let dock = ((t - 0.85) / 0.15).clamp(0.0, 1.0);
    let dock_smooth = dock * dock * (3.0 - 2.0 * dock);
    let top_radius = radius::XL * (1.0 - dock_smooth);
    let content_parallax_y = (1.0 - t) * 20.0;
    let content_opacity = ((t - 0.10) / 0.55).clamp(0.0, 1.0);
    let mid_flight = t > f32::EPSILON && t < 0.99;
    LyricsCurtainGeometry {
        sheet_y,
        top_radius,
        content_parallax_y,
        content_opacity,
        mid_flight,
    }
}

// The stage image carries the curtain's corner clip. Do not add a
// second, full-window rounded layer to this translated viewport.
pub fn stage_viewport(
    frame: &mut Frame,
    list: &portico_app::gfx::DisplayList,
    revision: u64,
    width: f32,
    height: f32,
) {
    frame
        .viewport("visual-stage", Some(list), revision)
        .width(width)
        .height(height)
        .show();
}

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
    artwork: Option<&'a ArtworkTexture>,
    playback: kit::PlaybackMark,
    context_target: bool,
}

// Reuse the transport clock and its existing wakeups. A decorative indicator
// should never force continuous rendering during off-stage playback.
fn playback_mark(app: &App) -> kit::PlaybackMark {
    use wavora_domain::PlaybackState;
    match app.playback_state {
        PlaybackState::Stopped => kit::PlaybackMark::None,
        PlaybackState::Paused | PlaybackState::Buffering => kit::PlaybackMark::Paused,
        PlaybackState::Playing => kit::PlaybackMark::Playing(app.smooth_position_ms()),
    }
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

/// Whether any UI-owned animation (segmented underline, RTA spectrum, console
/// fader spring) needs another frame. Resets the latch for the next build.
#[must_use]
pub fn take_ui_animations_pending() -> bool {
    kit::take_animations_pending()
}

/// Whether any UI-owned surface changed pixels during this build (including
/// final settling frames or rebuilt vector viewports). Resets the latch for
/// the next build.
#[must_use]
pub fn take_ui_frame_dirty() -> bool {
    kit::take_frame_dirty()
}

/// Remaining dwell delay until a hovered tooltip reveals, drained once per
/// frame so the event loop can schedule a native timer wake instead of
/// spawning a dedicated OS thread.
#[must_use]
pub fn take_tooltip_wake_delay() -> Option<std::time::Duration> {
    kit::take_tooltip_wake_delay()
}

/// Artwork sources the frame draws from.
#[derive(Clone, Copy)]
pub struct Galleries<'a> {
    pub current: Option<&'a ArtworkTexture>,
    pub playlists: &'a RefCell<ArtworkGallery<PlaylistId>>,
    pub queue: &'a ArtworkGallery<TrackId>,
    pub albums: &'a RefCell<ArtworkGallery<u64>>,
    pub device: Option<&'a portico_app::gfx::Device>,
}

impl Galleries<'_> {
    /// The gallery may evict only off-screen textures. Request the same rows
    /// the grid builds, or just the selected cover in the detail view.
    fn playlist_covers(
        &self,
        app: &App,
        ids: impl Iterator<Item = PlaylistId> + Clone,
    ) -> std::cell::RefMut<'_, ArtworkGallery<PlaylistId>> {
        let mut gallery = self.playlists.borrow_mut();
        gallery.synchronize(ids.map(|id| (id, app.playlist_cover_candidates(id))));
        gallery.set_active(true);
        if let Some(device) = self.device
            && gallery.prepare(device)
        {
            kit::mark_frame_dirty();
        }
        gallery
    }

    /// Returns the album cover texture for `(token, cover_uri)` on the current
    /// frame: hits the LRU GPU cache in O(1), otherwise attempts a bounded
    /// synchronous CAS disk-cache decode+upload (`<= 4 ms` frame budget) so
    /// cached local covers appear on Frame 1 with zero blank placeholder flash,
    /// while registering the request for async fallback when uncached.
    pub(super) fn album_cover(&self, token: u64, cover_uri: &str) -> Option<ArtworkTexture> {
        request_album_cover(token, cover_uri);
        let mut gallery = self.albums.borrow_mut();
        if let Some(tex) = gallery.texture(token) {
            return Some(tex);
        }
        if let Some(device) = self.device {
            return gallery.try_load_cached_sync(token, cover_uri, device);
        }
        None
    }
}

/// Shell geometry for one frame, derived from the window size and state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shell {
    pad: f32,
    body_height: f32,
    queue_layout: QueueLayout,
    queue_animation: QueuePanelAnimation,
    queue_gap: f32,
    show_queue: bool,
    content_y: f32,
    content_width: f32,
    content_height: f32,
}

fn shell_geometry(width: f32, height: f32, queue_progress: f32) -> Shell {
    let pad = ROOT_PAD;
    let show_queue = queue_progress > f32::EPSILON;
    let queue_layout = queue_layout(width);
    let queue_animation =
        queue_panel_animation(queue_layout, if show_queue { queue_progress } else { 0.0 });
    let queue_gap = if show_queue {
        GAP * queue_progress
    } else {
        0.0
    };
    let content_y = pad + HEADER_HEIGHT + GAP;
    let body_height = (height - content_y - pad).max(1.0);
    let content_width = (width - pad * 2.0 - queue_animation.reserved_width - queue_gap).max(1.0);
    let content_height = (body_height - PLAYER_HEIGHT - GAP).max(1.0);
    Shell {
        pad,
        body_height,
        queue_layout,
        queue_animation,
        queue_gap,
        show_queue,
        content_y,
        content_width,
        content_height,
    }
}

/// Borrowed GPU visual stage handles passed from the platform runner into
/// [`build`]. Grouping them in one struct keeps the call site clean and lets
/// headless UI tests pass `None`.
pub struct StageHost<'a> {
    pub renderer: &'a mut wavora_visuals::VisualRenderer,
    pub device: Option<&'a portico_app::gfx::Device>,
    pub visuals: &'a wavora_visuals::SharedVisualState,
    pub compositor: &'a mut Option<StageCompositor>,
    pub input: &'a portico_app::ui::Input,
    pub platform: &'a dyn wavora_platform::PlatformHost,
}

/// Borrowed VFX inspector and desktop-action handles routed from [`build`]
/// into Settings → VFX.
pub(super) struct VfxHost<'a> {
    pub renderer: &'a mut VisualRenderer,
    pub device: Option<&'a portico_app::gfx::Device>,
    pub visuals: &'a SharedVisualState,
    pub platform: &'a dyn wavora_platform::PlatformHost,
}

/// Optics releases a scroll node while its page is absent. Keep the offset
/// per window so virtual grids can build the right rows before remounting.
#[derive(Default)]
struct BrowseScroll {
    home: f32,
    recent: f32,
    albums: f32,
    filtered_albums: f32,
    playlists: f32,
}

fn remember_scroll(frame: &mut Frame, id: &str, saved: &mut f32, restore: bool) {
    if restore && *saved > 0.0 {
        frame.scroll_to(id, 0.0, *saved);
    } else if let Some((_, y)) = frame.scroll_offset(id) {
        *saved = y.max(0.0);
    }
}

/// Persistent buffers and font handles owned by one window.
pub struct WindowUi {
    scroll: BrowseScroll,
    fonts: fonts::WindowFonts,
    pub(crate) tracks: TextBuf,
    pub(crate) albums: TextBuf,
}

impl WindowUi {
    #[must_use]
    pub fn new(track_query: &str) -> Self {
        Self {
            scroll: BrowseScroll::default(),
            fonts: fonts::WindowFonts::default(),
            tracks: TextBuf::new(256, track_query),
            albums: TextBuf::new(256, ""),
        }
    }
}

/// Build one frame in window coordinates. The runner dispatches any
/// requested window action on the thread that owns the native surface.
pub fn build(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    window: portico_app::window::WindowState,
    galleries: Galleries<'_>,
    stage_host: Option<StageHost<'_>>,
    search_buf: &mut WindowUi,
    playlist_dialog: &mut PlaylistDialog,
) -> Option<WindowAction> {
    search_buf.fonts.sync(app);
    let _fonts = search_buf
        .fonts
        .registry
        .enter(frame, &search_buf.fonts.resolved);
    frame.set_text_scale(f32::from(app.typography().interface_percent) / 100.);
    let vfx_accent = stage_host
        .as_ref()
        .and_then(|host| host.renderer.vfx().active_accent());
    let palette = style::palette_for_accent(app, vfx_accent);
    style::install(palette);
    kit::begin_tooltip_frame();
    equalizer::begin_frame();
    let frame_theme = palette.theme().with_bg(palette.canvas);
    let lyrics_visible = app.lyrics_sheet_visible();
    if (app.view != View::Playlists && !playlist_dialog.creating_for_track()) || lyrics_visible {
        playlist_dialog.close(frame, galleries);
    }
    let lyrics_settled = app.lyrics_sheet_settled_open();
    let lyrics_progress = app.lyrics_sheet_progress();
    frame.set_theme(frame_theme);
    let language = app.language();
    let shell = shell_geometry(width, height, app.queue_panel_progress());
    let controls = window_chrome::cluster(window, width);

    let mut stage_host = stage_host;
    if let Some(host) = stage_host.as_mut() {
        host.renderer
            .vfx_mut()
            .set_fonts(&search_buf.fonts.resolved);
    }
    if let Some(host) = stage_host.as_mut() {
        if !host.renderer.vfx().has_active_overlay() {
            // Free 100% of offscreen post-process resources when overlay is off.
            if let Some(mut compositor) = host.compositor.take() {
                compositor.release();
            }
        } else if !lyrics_visible && let Some(compositor) = host.compositor.as_mut() {
            // Release full-screen offscreen VRAM while browsing non-Lyrics views.
            compositor.release_targets();
        }
    }
    if !lyrics_visible && !app.stage_port_visible() {
        app.set_visual_viewport(None);
        if let Some(host) = stage_host.as_mut() {
            host.renderer.clear_stage();
        }
    }

    // Keep the underlying application shell live beneath the rising/lowering
    // Lyrics curtain so the sheet physically covers and uncovers the real page.
    // Once the opaque curtain is settled flush at `1.0`, skip building the
    // occluded shell to save layout and draw work.
    let action = if lyrics_settled {
        None
    } else {
        let shell_stage_host = if lyrics_visible {
            None
        } else {
            stage_host.take().map(|host| VfxHost {
                renderer: host.renderer,
                device: host.device,
                visuals: host.visuals,
                platform: host.platform,
            })
        };
        frame
            .column()
            .flex(1.0)
            .gap(GAP)
            .padding(shell.pad)
            .cross(Align::Stretch)
            .show(|frame| {
                navigation(app, frame, app_icons, language, width, controls);
                frame
                    .row()
                    .flex(1.0)
                    .gap(0.0)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        frame
                            .column()
                            .flex(1.0)
                            .gap(GAP)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                main_content(
                                    app,
                                    frame,
                                    app_icons,
                                    shell.content_width,
                                    shell.content_height,
                                    language,
                                    galleries,
                                    shell_stage_host,
                                    search_buf,
                                    playlist_dialog,
                                );
                                player_bar(
                                    app,
                                    frame,
                                    app_icons,
                                    shell.content_width,
                                    language,
                                    galleries.current,
                                );
                            });
                        if shell.show_queue {
                            frame.spacer(shell.queue_gap);
                            queue(
                                app,
                                frame,
                                app_icons,
                                shell.body_height,
                                language,
                                galleries.queue,
                                shell.queue_layout,
                                shell.queue_animation,
                            );
                        }
                    });
            });

        // Window buttons paint beneath the curtain. Its scrim owns input
        // throughout the transition, including a pending button release.
        window_chrome::draw(frame, app_icons, language, width, window).filter(|_| !lyrics_visible)
    };

    if lyrics_visible {
        let curtain = lyrics_curtain_geometry(height, lyrics_progress);
        let mut presentation = stage_host
            .as_ref()
            .map_or_else(wavora_visuals::vfx::ResolvedPresentation::default, |host| {
                host.renderer.vfx().resolved_presentation()
            });
        // Custom GPU lyrics require a timeline. Keep untimed text readable.
        if app.plain_lyrics().is_some()
            && presentation.lyrics.style == wavora_visuals::vfx::LyricsStyle::Custom
        {
            presentation.lyrics.style = wavora_visuals::vfx::LyricsStyle::Scroll;
        }
        // Only native text over live pixels uses the stage edge preference.
        let stage_palette = palette.over_vfx(app.stage_text_edge());
        let top_radii = [curtain.top_radius, curtain.top_radius, 0.0, 0.0];
        let window_rect = Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        };
        let curtain_rect = Rect {
            x: 0.0,
            y: curtain.sheet_y,
            w: width,
            h: height,
        };
        let fg_offset_y = curtain.sheet_y + curtain.content_parallax_y;
        let show_fullscreen = window_chrome::can_toggle_fullscreen(window);
        let stage_geometry = |presentation| {
            let mut geometry = StageFloatingChromeGeometry::resolve(
                width,
                height,
                fg_offset_y,
                presentation,
                galleries.current.is_some(),
            );
            geometry.show_fullscreen = show_fullscreen;
            geometry
        };
        let mut geometry = stage_geometry(presentation);

        app.set_visual_viewport(Some((0.0, curtain.sheet_y, width, height)));
        let overlay_post_active = stage_host.as_ref().is_some_and(|host| {
            host.device.is_some()
                && host.renderer.vfx().has_active_overlay()
                && stage_has_behind_glass_ui(app, width, presentation, galleries.current.is_some())
        });
        if !overlay_post_active
            && let Some(host) = stage_host.as_mut()
            && let Some(compositor) = host.compositor.as_mut()
        {
            compositor.release_targets();
        }

        let mut vfx_lyric_frame = None;
        let mut full_scene_post_composited = false;
        let mut stage_failure: Option<(wavora_visuals::vfx::VfxLoadFailure, u64)> = None;
        let stage_display = if let Some(host) = stage_host.as_mut() {
            host.renderer.set_stage_radii(top_radii);
            if host.renderer.vfx().active_uses_lyrics() {
                vfx_lyric_frame = build_vfx_lyric_frame(app);
            }
            let features = app.live_audio_features();
            let track_pos_sec = (app.smooth_position_ms() as f32) * 0.001;
            let is_playing = app.playback_state.is_playing();
            let artwork_arg = galleries.current.map(|tex| (tex.raw(), tex.revision));
            let (px, py) = app.pointer_pos();
            let over_chrome = geometry.hit_contains(
                px,
                py,
                app.fullscreen_chrome_opacity(),
                frame.reduced_motion(),
            );
            let pointer_occluded = curtain.mid_flight || app.lyrics_drag_active() || over_chrome;
            {
                let vfx = host.renderer.vfx_mut();
                vfx.set_display_scale(frame.scale());
                vfx.set_pointer_input(build_vfx_pointer_input(app, curtain_rect, pointer_occluded));
                sync_vfx_track_meta(app, vfx);
            }

            host.renderer.sync_stage_content(
                app.lyric_timings().map(|(generation, _)| generation),
                is_playing,
            );
            let signals = app.frame_signals();
            let reuse_overlay = overlay_post_active
                && lyrics_settled
                && !app.visual_frame_changed()
                && !signals.self_animating
                && !signals.transport_advanced
                && host
                    .compositor
                    .as_ref()
                    .is_some_and(|c| c.can_reuse(host.input))
                && host
                    .renderer
                    .can_reuse_overlay((width, height), artwork_arg.map(|(_, rev)| rev));
            let display = if reuse_overlay {
                full_scene_post_composited = true;
                host.renderer.cached_stage()
            } else if overlay_post_active {
                // Full-scene post-processing (ADR-0011):
                // 1. Run Pass 1 (Backdrop) + Pass 2 (optional GPU Lyrics) only.
                // 2. Render Pass 1+2 + native UI Cover/Track/Lyrics into
                //    an offscreen HiDPI capture target.
                // 3. Run Pass 3 (Foreground Overlay) over the full capture so
                //    raindrops / glass / atmosphere genuinely refract native UI.
                let scene_ready = host
                    .renderer
                    .prepare_and_record_stage_scene_with_vfx(
                        host.device,
                        host.visuals,
                        artwork_arg,
                        &features,
                        track_pos_sec,
                        is_playing,
                        vfx_lyric_frame.as_ref(),
                    )
                    .is_some();
                // Only run the offscreen UI capture when both Pass 1+2 and the
                // compiled Pass 3 overlay pipeline are ready; otherwise skip
                // capture so `lyrics_with_offset` is never invoked twice.
                if scene_ready && host.renderer.vfx().has_pending_overlay() {
                    let scene_display = host.renderer.cached_stage_scene();
                    let suppress_pointer =
                        curtain.mid_flight || (!app.lyrics_drag_active() && over_chrome);

                    style::install(stage_palette);
                    let capture = host.device.and_then(|device| {
                        if host.compositor.is_none() {
                            *host.compositor = StageCompositor::new(device);
                        }
                        let compositor = host.compositor.as_mut()?;
                        let display_scale = frame.scale();
                        let text_scale = frame.text_scale();
                        compositor.capture(
                            &search_buf.fonts.resolved,
                            device,
                            host.input,
                            width,
                            height,
                            display_scale,
                            text_scale,
                            Some(language.bcp47()),
                            frame_theme,
                            palette.curtain_base(),
                            curtain.sheet_y,
                            suppress_pointer,
                            |stage_frame, stage_icons| {
                                stage_frame.stack().width(width).height(height).show(
                                    |stage_frame| {
                                        if let Some((scene_list, scene_rev)) = scene_display {
                                            stage_frame
                                                .viewport(
                                                    "visual-stage-scene",
                                                    Some(scene_list),
                                                    scene_rev,
                                                )
                                                .width(width)
                                                .height(height)
                                                .show();
                                        }
                                        stage_frame.column().width(width).height(height).show(
                                            |stage_frame| {
                                                if curtain.content_parallax_y > 0.0 {
                                                    stage_frame.spacer(curtain.content_parallax_y);
                                                }
                                                let prev_opacity = stage_frame.opacity();
                                                stage_frame.set_opacity(
                                                    prev_opacity * curtain.content_opacity,
                                                );
                                                lyrics_with_offset(
                                                    app,
                                                    stage_frame,
                                                    stage_icons,
                                                    width,
                                                    height,
                                                    fg_offset_y,
                                                    language,
                                                    galleries.current,
                                                    presentation,
                                                    geometry,
                                                );
                                                stage_frame.set_opacity(prev_opacity);
                                            },
                                        );
                                    },
                                );
                            },
                        )
                    });

                    style::install(palette);
                    if let Some(captured) = capture {
                        if captured.cursor_hint != portico_app::ui::CursorHint::Default {
                            frame.set_cursor_hint(captured.cursor_hint);
                        }
                        if captured.anim_pending {
                            kit::mark_animation_pending();
                        }
                        if let Some(post_display) = host.renderer.apply_stage_overlay_to_capture(
                            host.device,
                            (width, height),
                            captured.phys_size,
                            captured.scale,
                            captured.image,
                            artwork_arg,
                        ) {
                            full_scene_post_composited = true;
                            Some(post_display)
                        } else {
                            // Overlay dispatch failed: reuse already-rendered Pass 1+2
                            // scene without re-dispatching GPU compute work.
                            host.renderer.cached_stage_scene()
                        }
                    } else {
                        host.renderer.cached_stage_scene()
                    }
                } else if scene_ready {
                    host.renderer.cached_stage_scene()
                } else {
                    None
                }
            } else {
                host.renderer.prepare_and_record_stage_with_vfx(
                    host.device,
                    host.visuals,
                    artwork_arg,
                    app.visual_frame_changed(),
                    &features,
                    track_pos_sec,
                    is_playing,
                    vfx_lyric_frame.as_ref(),
                )
            };
            if let Some(d) = display {
                Some(d)
            } else {
                if let Some(failure) = host.renderer.vfx().load_failure() {
                    stage_failure = Some((failure.clone(), host.renderer.vfx().failure_seq()));
                }
                None
            }
        } else {
            None
        };

        // If GPU VFX failed to render, never leave the Lyrics curtain blank:
        // gracefully restore native scrolling lyrics and airy deck for any
        // `custom` (pack-owned) slots while respecting explicit `hidden` slots,
        // and emit a single localized toast per distinct load failure so stage
        // degradation is never silent.
        if stage_display.is_none() {
            if let Some((failure, seq)) = stage_failure {
                thread_local! {
                    static LAST_NOTIFIED_VFX_FAILURE_SEQ: std::cell::Cell<u64> =
                        const { std::cell::Cell::new(0) };
                }
                let should_notify = LAST_NOTIFIED_VFX_FAILURE_SEQ.with(|cell| {
                    if cell.get() == seq {
                        false
                    } else {
                        cell.set(seq);
                        true
                    }
                });
                if should_notify {
                    app.set_toast(
                        format!(
                            "{} — {} ({})",
                            text(language, Key::VfxFallbackNoticeToast),
                            failure.pack_name,
                            vfx_port::vfx_failure_stage_label(language, failure.stage),
                        ),
                        true,
                    );
                }
            }
            if presentation.lyrics.style == wavora_visuals::vfx::LyricsStyle::Custom {
                presentation.lyrics.style = wavora_visuals::vfx::LyricsStyle::Scroll;
            }
            if presentation.deck.style == wavora_visuals::vfx::DeckStyle::Custom {
                presentation.deck.style = wavora_visuals::vfx::DeckStyle::Airy(
                    wavora_visuals::vfx::AiryDeckConfig::default(),
                );
            }
            geometry = stage_geometry(presentation);
        }
        let active_stage = if stage_display.is_some() {
            stage_palette
        } else {
            palette
        };

        frame.clip_begin(window_rect);

        // Layer 1: Backdrop scrim dims the underlying shell, blocks stray
        // clicks from leaking through, and lets clicking the exposed area
        // above a rising curtain smoothly dismiss it.
        if !lyrics_settled {
            frame.place(
                "lyrics-curtain-scrim",
                &PlaceOpts {
                    band: Band::Chrome,
                    interactive: true,
                    ..PlaceOpts::exact(window_rect)
                },
                |frame| {
                    let resp = frame
                        .row()
                        .id("lyrics-curtain-scrim-hit")
                        .width(width)
                        .height(height)
                        .bg(palette.curtain_scrim(lyrics_progress))
                        .show(|_| {});
                    if resp.0.clicked && app.lyrics_sheet_open() {
                        app.close_lyrics_sheet();
                    }
                },
            );
        }

        style::install(active_stage);
        // Layer 2: Unified unclamped curtain composite surface (`Band::Chrome`).
        // Ground, top-edge radius, flight shadow, live GPU VFX viewport,
        // and full-bleed lyrics content all live inside one
        // atomic `width × height` surface at `(0, curtain.sheet_y)` so the
        // entire curtain physically rises from the bottom edge to cover the
        // shell and drops back down to uncover it.
        frame.place(
            "lyrics-curtain",
            &PlaceOpts {
                layout: LayoutOpts {
                    bg: palette.curtain_base(),
                    corner_radii: top_radii.into(),
                    shadow: palette.elevation_curtain(lyrics_progress),
                    ..LayoutOpts::default()
                },
                band: Band::Chrome,
                interactive: true,
                unclamped: true,
                ..PlaceOpts::exact(curtain_rect)
            },
            |frame| {
                frame.stack().width(width).height(height).show(|frame| {
                    if let Some((stage_list, stage_revision)) = stage_display {
                        stage_viewport(frame, stage_list, stage_revision, width, height);
                    }
                    if !full_scene_post_composited {
                        frame.column().width(width).height(height).show(|frame| {
                            if curtain.content_parallax_y > 0.0 {
                                frame.spacer(curtain.content_parallax_y);
                            }
                            let prev_opacity = frame.opacity();
                            frame.set_opacity(prev_opacity * curtain.content_opacity);
                            lyrics_with_offset(
                                app,
                                frame,
                                app_icons,
                                width,
                                height,
                                fg_offset_y,
                                language,
                                galleries.current,
                                presentation,
                                geometry,
                            );
                            frame.set_opacity(prev_opacity);
                        });
                    }
                });
            },
        );

        // Layer 3: Independent floating stage controls (collapse handle,
        // fullscreen toggle, cohesive overlay group, and detached presentation
        // slots) rendered above the curtain surface, moving unclamped with
        // `fg_offset_y` and clipped strictly to the visible curtain bounds.
        frame.clip_begin(curtain_rect);
        render_stage_floating_chrome(
            app,
            frame,
            app_icons,
            geometry,
            fg_offset_y,
            curtain.content_opacity,
            language,
            galleries.current,
            presentation,
        );
        frame.clip_end();

        style::install(palette);
        if curtain.mid_flight {
            kit::dismiss_tooltip();
        }
        frame.clip_end();
        if stage_host
            .as_ref()
            .is_some_and(|host| host.renderer.vfx().needs_animation_frame())
        {
            app.request_animation_frame();
        }
    }
    // The row menu is a popup band: built last so it is anchored in the same
    // frame the row that opened it was laid out in (its anchor is that row's
    // *last* frame rect), and so nothing after it can cover it. Dismiss any
    // underlying table popups while the Lyrics curtain is visible.
    if lyrics_visible {
        app.close_track_menu();
        if frame.place_is_open(compose::TRACK_MENU_ID) {
            frame.place_close(compose::TRACK_MENU_ID);
        }
    } else {
        let create = track_row_menu(app, frame, app_icons, language);
        playlist_dialog.show_for_track(app, frame, app_icons, galleries, language, create);
    }
    playback_mode_toast(app, frame, width, height, language);
    playback_speed_toast(app, frame, width, height, language);
    transient_toast(app, frame, app_icons, width, height);
    kit::render_tooltip(frame, height);
    equalizer::end_frame();
    app.set_text_input_focused(matches!(
        frame.focused_role(),
        portico_app::ui::A11yRole::TextField | portico_app::ui::A11yRole::TextArea
    ));
    action.filter(|_| !playlist_dialog.is_open())
}

pub(super) fn sync_vfx_track_meta(app: &App, vfx: &mut wavora_visuals::vfx::VfxManager) {
    vfx.sync_track_meta(app.current_track().map(|track| {
        (
            track.title.as_str(),
            track.artist.as_str(),
            track.album.as_str(),
        )
    }));
}

pub(super) fn build_vfx_pointer_input(
    app: &App,
    rect: Rect,
    occluded: bool,
) -> wavora_visuals::vfx::VfxPointerInput {
    let (px, py) = app.pointer_pos();
    let local_x = px - rect.x;
    let local_y = py - rect.y;
    let inside = !occluded
        && rect.w > 0.0
        && rect.h > 0.0
        && local_x >= 0.0
        && local_x <= rect.w
        && local_y >= 0.0
        && local_y <= rect.h;
    wavora_visuals::vfx::VfxPointerInput {
        norm_x: if rect.w > 0.0 {
            (local_x / rect.w).clamp(0.0, 1.0)
        } else {
            0.5
        },
        norm_y: if rect.h > 0.0 {
            (local_y / rect.h).clamp(0.0, 1.0)
        } else {
            0.5
        },
        is_hover: inside,
        is_down: app.pointer_left_down(),
        pressed: app.pointer_left_pressed(),
        released: app.pointer_left_released(),
        local_px: (local_x, local_y),
    }
}

pub(super) fn build_vfx_lyric_frame(app: &App) -> Option<wavora_visuals::vfx::VfxLyricFrame> {
    // Retain a bounded cache of active + lookahead Arc cues so advancing cues
    // (`lookahead -> next -> current -> prev`) reuse identical Arcs with zero
    // re-allocation, while a refreshed sidecar carries a new generation.
    const EXTRA_LOOKAHEAD_CUES: usize = 2;
    type CueArc = std::sync::Arc<wavora_visuals::vfx::VfxLyricCue>;
    thread_local! {
        static CACHE: std::cell::RefCell<Vec<CueArc>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let doc = app.lyrics()?;
    let pos_ms = app.smooth_position_ms();
    let window = app.lyric_window_at(pos_ms)?;
    let (generation, timings) = app.lyric_timings()?;
    let previous = CACHE.take();
    let to_vfx_cue = |idx: usize| -> CueArc {
        let key = (generation << 32) | (idx as u64 + 1);
        if let Some(cached) = previous.iter().find(|c| c.key == key) {
            return std::sync::Arc::clone(cached);
        }
        let cue = &doc.cues[idx];
        let orig = cue.original_text();
        let text = orig.map_or_else(String::new, |t| t.text.clone());
        let translation = cue
            .texts
            .iter()
            .find(|t| t.kind == "translation" && !t.text.trim().is_empty())
            .map(|t| t.text.clone());
        let eff_start = timings[idx].start_ms;
        let eff_end = timings[idx].end_ms;
        let span_ms = eff_end.saturating_sub(eff_start).max(1) as f32;
        let segments = orig
            .map(|t| {
                t.segments
                    .iter()
                    .map(|seg| {
                        let seg_start = seg.start_ms.saturating_add_signed(doc.offset_ms);
                        let seg_end = seg.end_ms.saturating_add_signed(doc.offset_ms);
                        wavora_visuals::vfx::VfxLyricSegment {
                            text: seg.text.clone(),
                            start_norm: (seg_start.saturating_sub(eff_start) as f32 / span_ms)
                                .clamp(0.0, 1.0),
                            end_norm: (seg_end.saturating_sub(eff_start) as f32 / span_ms)
                                .clamp(0.0, 1.0),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let is_backing = doc
            .tracks
            .iter()
            .find(|tr| tr.id == cue.track_id)
            .is_some_and(|tr| tr.role == "background");
        std::sync::Arc::new(wavora_visuals::vfx::VfxLyricCue {
            key,
            text,
            translation,
            segments,
            role: if is_backing { 1.0 } else { 0.0 },
        })
    };
    let prev = window.prev.map(to_vfx_cue);
    let current = window.current.map(to_vfx_cue);
    let next = window.next.map(to_vfx_cue);
    let lookahead: Vec<CueArc> = app
        .lyric_lookahead_after(window.next, EXTRA_LOOKAHEAD_CUES)
        .into_iter()
        .map(to_vfx_cue)
        .collect();
    let mut retained = Vec::with_capacity(3 + lookahead.len());
    for slot in [&prev, &current, &next].into_iter().flatten() {
        retained.push(std::sync::Arc::clone(slot));
    }
    for cue in &lookahead {
        retained.push(std::sync::Arc::clone(cue));
    }
    CACHE.set(retained);
    Some(wavora_visuals::vfx::VfxLyricFrame {
        prev,
        current,
        next,
        lookahead,
        current_progress: window.current_progress,
        current_age_sec: window.current_age_sec,
        prev_age_sec: window.prev_age_sec,
        next_eta_sec: window.next_eta_sec,
        prev_duration_sec: window.prev_duration_sec,
        current_duration_sec: window.current_duration_sec,
        next_duration_sec: window.next_duration_sec,
        playback_speed: app.playback_speed.as_f32(),
    })
}
