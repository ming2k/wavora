use super::player::{
    STAGE_CONTROLS_HEIGHT, STAGE_DOCK_HEIGHT, STAGE_MINIMAL_CONTROLS_HEIGHT,
    STAGE_PROGRESS_ONLY_HEIGHT, lyrics_card_playback_controls, stage_airy_progress_only,
    stage_dock_playback_controls, stage_minimal_playback_controls,
};
use super::*;
use optics_ui::{CursorHint, Style};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use wavora_visuals::vfx::{
    AiryDeckConfig, AlignX, AlignY, DeckStyle, DockDeckConfig, LyricsStyle,
    PRESENTATION_DEFAULT_AIRY_WIDTH, PRESENTATION_DEFAULT_DETACHED_LYRICS_WIDTH,
    PRESENTATION_MAX_WIDTH, PRESENTATION_MIN_WIDTH, PresentationLayout, ResolvedPresentation,
    SlotPlacement,
};

const CARD_CONTROLS_H: f32 = STAGE_CONTROLS_HEIGHT;
const CARD_TITLE_H: f32 = 30.0;
const CARD_DISPLAY_TITLE_H: f32 = 42.0;
const CARD_SUBTITLE_H: f32 = 22.0;
const CARD_DISPLAY_SUBTITLE_H: f32 = 25.0;
const CARD_META_AND_CONTROLS_H: f32 = CARD_CONTROLS_H
    + CARD_TITLE_H
    + space::XS
    + CARD_SUBTITLE_H
    + space::XL
    + space::MD
    + space::SM;
const COMPACT_TRACK_HEIGHT: f32 = 46.0;
const STAGE_CHROME_TOP_INSET: f32 = 16.0;
const STAGE_CHROME_SIDE_INSET: f32 = 24.0;
const STAGE_CHROME_BUTTON_SIZE: f32 = 34.0;
const STAGE_FLOATING_SAFE_PAD: f32 = 24.0;
/// Maximum vertical retraction travel (logical px) for bottom-anchored `dock`
/// decks during fullscreen idle auto-hide.
const STAGE_DOCK_COLLAPSE_BOTTOM_TRAVEL: f32 = 40.0;
/// Maximum upward retraction travel (logical px) for top-anchored `dock` decks,
/// bounded by `space::SM` so the dock never overlaps the top collapse handle.
const STAGE_DOCK_COLLAPSE_TOP_TRAVEL: f32 = space::SM;
/// Subtle downward tuck (logical px) for center-anchored `dock` decks.
const STAGE_DOCK_COLLAPSE_CENTER_TRAVEL: f32 = 18.0;
/// Maximum horizontal convergence ratio (fraction of resting width) when a
/// floating `dock` collapses during fullscreen idle auto-hide.
const STAGE_DOCK_COLLAPSE_WIDTH_RATIO: f32 = 0.10;
/// Minimum width floor while converging so inner controls never invert.
const STAGE_DOCK_COLLAPSE_MIN_WIDTH: f32 = 180.0;
const STAGE_WIDE_SIDE_PAD: f32 = 28.0;
const ZEN_FOCUS_DEFAULT_WIDTH: f32 = 380.0;
const WIDE_STAGE_MAX_WIDTH: f32 = 980.0;
const FULLSCREEN_WIDE_STAGE_MAX_WIDTH: f32 = 1120.0;
const WIDE_MAX_LYRICS_WIDTH: f32 = 540.0;
const FULLSCREEN_MAX_LYRICS_WIDTH: f32 = 580.0;
const WIDE_MIN_LYRICS_WIDTH: f32 = 300.0;
pub(super) const LYRICS_FOCAL_RATIO: f32 = 0.50;
const COVER_PAUSED_SCALE: f32 = 0.94;
const COVER_PLAYING_SCALE: f32 = 1.0;
const COVER_LIFT_RATE: f32 = 12.0;

#[cfg(test)]
thread_local! {
    static LAST_OPTICS_SCROLL_Y: Cell<Option<f32>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(super) fn last_optics_scroll_y() -> Option<f32> {
    LAST_OPTICS_SCROLL_Y.with(Cell::get)
}

/// Maps normalized playback `lift` (`0.0` paused -> `1.0` playing) to the
/// artwork scale factor (`0.94` -> `1.00`).
pub(super) fn stage_cover_scale(lift: f32) -> f32 {
    let t = lift.clamp(0.0, 1.0);
    COVER_PAUSED_SCALE + (COVER_PLAYING_SCALE - COVER_PAUSED_SCALE) * t
}

fn rect_contains(rect: Rect, x: f32, y: f32) -> bool {
    rect.w > 0.0
        && rect.h > 0.0
        && x >= rect.x
        && x <= rect.x + rect.w
        && y >= rect.y
        && y <= rect.y + rect.h
}

/// Balanced two-column stage geometry for wide desktop viewports.
/// Caps the total spread width to [`WIDE_STAGE_MAX_WIDTH`] and centers it with
/// symmetric horizontal breathing room so cover art and lyrics share one
/// balanced visual center of gravity instead of hugging the left bezel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WideSplitLayout {
    pub(super) margin_x: f32,
    pub(super) stage_w: f32,
    pub(super) card_col_w: f32,
    pub(super) col_gap: f32,
    pub(super) lyrics_col_w: f32,
}

#[cfg(test)]
pub(super) fn resolve_wide_split_layout(
    inner_w: f32,
    configured_max_w: f32,
    placement: SlotPlacement,
) -> WideSplitLayout {
    resolve_stage_wide_split_layout(inner_w, configured_max_w, placement, false)
}

/// Resolves the two-column stage spread so cover art and left-aligned lyrics
/// share one optically centered visual center of gravity with generous outer
/// breathing room (never hugging the left bezel or leaving a huge right void).
pub(super) fn resolve_stage_wide_split_layout(
    inner_w: f32,
    configured_max_w: f32,
    placement: SlotPlacement,
    fullscreen: bool,
) -> WideSplitLayout {
    let effective_card_max = if fullscreen {
        (configured_max_w * 1.08)
            .min(420.0)
            .min(PRESENTATION_MAX_WIDTH)
    } else {
        configured_max_w
    };
    let desired_col = effective_card_max + placement.offset_x.abs();
    let max_lyrics_col = if fullscreen {
        FULLSCREEN_MAX_LYRICS_WIDTH
    } else {
        WIDE_MAX_LYRICS_WIDTH
    };
    let target_gap = if fullscreen { 84.0 } else { 72.0 };
    let natural_stage_w = (desired_col + target_gap + max_lyrics_col).min(if fullscreen {
        FULLSCREEN_WIDE_STAGE_MAX_WIDTH
    } else {
        WIDE_STAGE_MAX_WIDTH
    });
    // Guarantee comfortable symmetric outer breathing room (>= 8% each side)
    // on desktop/fullscreen viewports so the cover and lyrics
    // never hug or clip against the viewport bezel.
    let framed_cap = if inner_w >= 1000.0 {
        natural_stage_w.min(inner_w * 0.84)
    } else {
        natural_stage_w
    };
    let stage_w = inner_w.clamp(200.0, framed_cap.max(200.0));
    let margin_x = ((inner_w - stage_w) * 0.5).max(0.0);
    let col_gap = (stage_w * 0.075).clamp(40.0, target_gap);
    let max_card_col = (stage_w - col_gap - WIDE_MIN_LYRICS_WIDTH).max(220.0);
    let card_col_w = desired_col
        .min(max_card_col)
        .max(200.0_f32.min(max_card_col));
    let lyrics_col_w = (stage_w - card_col_w - col_gap).max(240.0);
    WideSplitLayout {
        margin_x,
        stage_w,
        card_col_w,
        col_gap,
        lyrics_col_w,
    }
}

fn has_active_lyrics_content(app: &App) -> bool {
    app.plain_lyrics().is_some() || app.lyrics().is_some_and(|doc| !doc.cues.is_empty())
}

/// Clean stage subtitle: artist name only (no middle-dot `· album` clutter),
/// falling back to album only when artist is absent and album is meaningful.
pub(super) fn stage_subtitle(track: &Track) -> Option<&str> {
    let artist = track.artist.trim();
    if !artist.is_empty() {
        return Some(artist);
    }
    let album = track.album.trim();
    if !album.is_empty() && !album.eq_ignore_ascii_case("local music") {
        return Some(album);
    }
    None
}

fn stage_text_line(
    frame: &mut Frame,
    value: &str,
    family: optics_ui::FontFamily,
    content_w: f32,
    size: f32,
    weight: f32,
    color: Color,
    centered: bool,
) {
    let roles = super::fonts::roles();
    let family = if roles.display_stage && wavora_fonts::display_needs_sans(value) {
        roles.sans
    } else {
        family
    };
    let mut b = frame
        .text(value)
        .family(family)
        .max_width(content_w)
        .size(size)
        .weight(weight)
        .style(palette().stage_style(color))
        .ellipsis();
    if !centered {
        b = b.width(content_w);
    }
    b.show();
}

/// Resolves the effective `(placement, configured_max_w)` for the `Split`
/// presentation layout. When neither custom shader lyrics nor scrolling 2D
/// lyrics occupy the stage and no explicit deck placement override is set,
/// the `airy` deck automatically enters Zen centered focus (`Center × Center`, 380px).
pub(super) fn resolve_split_stage_layout(
    presentation: ResolvedPresentation,
    has_ui_lyrics: bool,
    vfx_takes_over_lyrics: bool,
) -> (SlotPlacement, f32) {
    let zen_focus = !has_ui_lyrics && !vfx_takes_over_lyrics;
    let base = presentation.resolved_deck_placement();
    if zen_focus && presentation.deck.placement.is_none() {
        (
            SlotPlacement {
                align_x: AlignX::Center,
                align_y: AlignY::Center,
                ..base
            },
            ZEN_FOCUS_DEFAULT_WIDTH,
        )
    } else {
        (
            base,
            base.effective_max_width(PRESENTATION_DEFAULT_AIRY_WIDTH),
        )
    }
}

/// Computes the unified elastic width for the `airy` deck so cover art,
/// title, subtitle, transport buttons, and progress scrubber share one flush
/// width ceiling while adapting smoothly to narrow or short viewports.
pub(super) fn elastic_card_width(
    avail_w: f32,
    avail_h: f32,
    configured_max_w: f32,
    show_cover: bool,
) -> f32 {
    let ceiling = configured_max_w.clamp(PRESENTATION_MIN_WIDTH, PRESENTATION_MAX_WIDTH);
    let mut w = avail_w.min(ceiling);
    if show_cover {
        let max_by_height = (avail_h - CARD_META_AND_CONTROLS_H).max(160.0);
        w = w.min(max_by_height);
    }
    w.max(160.0).min(avail_w.max(1.0))
}

fn airy_controls_height(cfg: AiryDeckConfig) -> f32 {
    match (cfg.progress, cfg.controls) {
        (true, true) => STAGE_CONTROLS_HEIGHT,
        (false, true) => STAGE_MINIMAL_CONTROLS_HEIGHT,
        (true, false) => STAGE_PROGRESS_ONLY_HEIGHT,
        (false, false) => 0.0,
    }
}

fn airy_track_height(serif: bool, show_cover: bool, has_subtitle: bool) -> f32 {
    if serif {
        let (title_h, sub_h) = if show_cover {
            (CARD_TITLE_H, CARD_SUBTITLE_H)
        } else {
            (CARD_DISPLAY_TITLE_H, CARD_DISPLAY_SUBTITLE_H)
        };
        title_h + if has_subtitle { space::XS + sub_h } else { 0.0 }
    } else if has_subtitle {
        COMPACT_TRACK_HEIGHT
    } else {
        24.0
    }
}

/// Estimates the rendered height of the default `airy` deck from design tokens
/// for accurate vertical anchor & offset clamping.
#[cfg(test)]
pub(super) fn estimate_lyrics_card_height(
    content_w: f32,
    show_cover: bool,
    has_subtitle: bool,
) -> f32 {
    estimate_airy_deck_height(
        content_w,
        AiryDeckConfig::default(),
        show_cover,
        has_subtitle,
    )
}

fn estimate_airy_deck_height(
    content_w: f32,
    cfg: AiryDeckConfig,
    has_artwork: bool,
    has_subtitle: bool,
) -> f32 {
    let show_cover = cfg.cover && has_artwork;
    let has_controls = cfg.progress || cfg.controls;
    let mut h = 0.0;
    if show_cover {
        h += content_w;
        if cfg.track || has_controls {
            h += space::XL;
        }
    }
    if cfg.track {
        h += airy_track_height(cfg.serif, show_cover, has_subtitle);
        if has_controls {
            h += if show_cover { space::MD } else { space::LG };
        }
    }
    if has_controls {
        h += airy_controls_height(cfg);
    }
    h
}

/// Computes the clamped `(left, top)` origin of a `(child_w, child_h)` box
/// inside an `(area_w, area_h)` safe container using 9-point anchor alignment
/// (`align_x` × `align_y`) plus `(offset_x, offset_y)`.
pub(super) fn resolve_anchored_origin(
    area_w: f32,
    area_h: f32,
    child_w: f32,
    child_h: f32,
    placement: SlotPlacement,
) -> (f32, f32) {
    let placement = placement.clamped();
    let free_x = (area_w - child_w).max(0.0);
    let free_y = (area_h - child_h).max(0.0);
    let base_x = match placement.align_x {
        AlignX::Start => 0.0,
        AlignX::Center => free_x * 0.5,
        AlignX::End => free_x,
    };
    let base_y = match placement.align_y {
        AlignY::Start => 0.0,
        AlignY::Center => free_y * 0.5,
        AlignY::End => free_y,
    };
    let x = (base_x + placement.offset_x).clamp(0.0, free_x);
    let y = (base_y + placement.offset_y).clamp(0.0, free_y);
    (x, y)
}

fn render_anchored_box(
    frame: &mut Frame,
    area_w: f32,
    area_h: f32,
    child_w: f32,
    child_h: f32,
    placement: SlotPlacement,
    content: impl FnOnce(&mut Frame),
) {
    let (x, y) = resolve_anchored_origin(area_w, area_h, child_w, child_h, placement);
    frame.size_next(area_w, area_h);
    frame
        .column()
        .width(area_w)
        .height(area_h)
        .cross(Align::Start)
        .show(|frame| {
            if y > 0.5 {
                frame.spacer(y);
            }
            frame.row().width(area_w).cross(Align::Start).show(|frame| {
                if x > 0.5 {
                    frame.spacer(x);
                }
                content(frame);
            });
        });
}

fn resolve_floating_slot_rect(
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    placement: SlotPlacement,
    default_w: f32,
    box_h: f32,
) -> Rect {
    let safe_x = STAGE_FLOATING_SAFE_PAD.min(width * 0.1);
    let inner_w = (width - safe_x * 2.0).max(1.0);
    let max_w = placement.effective_max_width(default_w);
    let box_w = inner_w.min(max_w).max(180.0_f32.min(inner_w));
    let top_safe = if placement.align_y == AlignY::Start {
        STAGE_CHROME_TOP_INSET + STAGE_CHROME_BUTTON_SIZE + space::SM
    } else {
        STAGE_FLOATING_SAFE_PAD
    };
    let area_h = (height - top_safe - STAGE_FLOATING_SAFE_PAD).max(box_h);
    let (ox, oy) = resolve_anchored_origin(inner_w, area_h, box_w, box_h, placement);
    Rect {
        x: safe_x + ox,
        y: curtain_offset_y + top_safe + oy,
        w: box_w,
        h: box_h,
    }
}

/// Returns `true` when the deck should float in `Band::Chrome` rather than
/// occupying a Split document-flow column.
fn deck_is_floating(presentation: ResolvedPresentation, has_artwork: bool) -> bool {
    match presentation.deck.style {
        DeckStyle::Dock(cfg) => cfg.has_visible_content(has_artwork),
        DeckStyle::Airy(cfg) => {
            presentation.layout != PresentationLayout::Split && cfg.has_visible_content(has_artwork)
        }
        DeckStyle::Custom | DeckStyle::Hidden => false,
    }
}

/// Returns the effective opacity factor driving spatial dock collapse
/// (`1.0` under `reduced_motion` so the dock fades in place without motion).
#[inline]
const fn dock_collapse_opacity(chrome_opacity: f32, reduced_motion: bool) -> f32 {
    if reduced_motion { 1.0 } else { chrome_opacity }
}

/// Computes the collapsed/converged floating `dock` rect for a given
/// `chrome_opacity` (`1.0` = fully expanded resting rect, `0.0` = fully
/// retracted toward its anchor edge and gently converged horizontally).
pub(super) fn collapse_stage_dock_rect(
    rest: Rect,
    placement: SlotPlacement,
    chrome_opacity: f32,
) -> Rect {
    let vis = chrome_opacity.clamp(0.0, 1.0);
    let eased = vis * vis * (3.0 - 2.0 * vis);
    let collapse = 1.0 - eased;
    if collapse <= 1e-4 {
        return rest;
    }

    let min_w = STAGE_DOCK_COLLAPSE_MIN_WIDTH.min(rest.w);
    let target_w = (rest.w * (1.0 - STAGE_DOCK_COLLAPSE_WIDTH_RATIO)).max(min_w);
    let w = rest.w + (target_w - rest.w) * collapse;
    let dx = match placement.align_x {
        AlignX::Start => 0.0,
        AlignX::Center => (rest.w - w) * 0.5,
        AlignX::End => rest.w - w,
    };
    let dy = match placement.align_y {
        AlignY::Start => -STAGE_DOCK_COLLAPSE_TOP_TRAVEL * collapse,
        AlignY::Center => STAGE_DOCK_COLLAPSE_CENTER_TRAVEL * collapse,
        AlignY::End => STAGE_DOCK_COLLAPSE_BOTTOM_TRAVEL * collapse,
    };
    Rect {
        x: rest.x + dx,
        y: rest.y + dy,
        w,
        h: rest.h,
    }
}

/// Window-space geometry for floating stage controls (`Band::Chrome` overlay).
/// Computed once from `(width, height, curtain_offset_y, presentation)` and
/// shared as the single source of truth between floating chrome rendering and
/// lyrics drag hit-exclusion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StageFloatingChromeGeometry {
    pub(super) collapse: Rect,
    pub(super) fullscreen: Rect,
    pub(super) show_fullscreen: bool,
    /// Floating deck resting rect (any `Dock` deck, or an `Airy` deck in `Overlay`/`Cinema` layout).
    pub(super) floating_deck: Option<Rect>,
    /// Anchor placement for a floating `Dock` deck so fullscreen idle auto-hide
    /// collapses and converges it smoothly toward its anchor edge.
    dock_placement: Option<SlotPlacement>,
}

impl StageFloatingChromeGeometry {
    pub(super) fn resolve(
        width: f32,
        height: f32,
        curtain_offset_y: f32,
        presentation: ResolvedPresentation,
        has_artwork: bool,
    ) -> Self {
        let btn = STAGE_CHROME_BUTTON_SIZE;
        let top_y = curtain_offset_y + STAGE_CHROME_TOP_INSET;
        let collapse_x = ((width - btn) * 0.5).max(0.0);
        let fullscreen_x = (width - STAGE_CHROME_SIDE_INSET - btn).max(0.0);
        let collapse = Rect {
            x: collapse_x,
            y: top_y,
            w: btn,
            h: btn,
        };
        let fullscreen = Rect {
            x: fullscreen_x,
            y: top_y,
            w: btn,
            h: btn,
        };

        let mut dock_placement = None;
        let floating_deck = if deck_is_floating(presentation, has_artwork) {
            let placement = presentation.resolved_deck_placement();
            let default_w = presentation.default_deck_width();
            match presentation.deck.style {
                DeckStyle::Dock(_) => {
                    dock_placement = Some(placement);
                    Some(resolve_floating_slot_rect(
                        width,
                        height,
                        curtain_offset_y,
                        placement,
                        default_w,
                        STAGE_DOCK_HEIGHT,
                    ))
                }
                DeckStyle::Airy(cfg) => {
                    let safe_x = STAGE_FLOATING_SAFE_PAD.min(width * 0.1);
                    let inner_w = (width - safe_x * 2.0).max(1.0);
                    let max_w = placement.effective_max_width(default_w);
                    let box_w = inner_w.min(max_w).max(180.0_f32.min(inner_w));
                    let max_h = (height - STAGE_FLOATING_SAFE_PAD * 2.0).max(120.0);
                    let content_w =
                        elastic_card_width(box_w, max_h, max_w, cfg.cover && has_artwork);
                    let deck_h =
                        estimate_airy_deck_height(content_w, cfg, has_artwork, true).min(max_h);
                    (deck_h > 0.0).then(|| {
                        let tight_placement = SlotPlacement {
                            max_width: Some(content_w),
                            ..placement
                        };
                        resolve_floating_slot_rect(
                            width,
                            height,
                            curtain_offset_y,
                            tight_placement,
                            content_w,
                            deck_h,
                        )
                    })
                }
                DeckStyle::Custom | DeckStyle::Hidden => None,
            }
        } else {
            None
        };

        Self {
            collapse,
            fullscreen,
            show_fullscreen: true,
            floating_deck,
            dock_placement,
        }
    }

    /// Returns the floating deck rect at the current `chrome_opacity`. For a
    /// `Dock` deck, smoothly collapses and converges toward its anchor edge as
    /// `chrome_opacity` drops from `1.0` toward `0.0` in fullscreen mode.
    pub(super) fn floating_deck_at(&self, chrome_opacity: f32) -> Option<Rect> {
        let rect = self.floating_deck?;
        match self.dock_placement {
            Some(placement) => Some(collapse_stage_dock_rect(rect, placement, chrome_opacity)),
            None => Some(rect),
        }
    }

    /// Returns `true` when `(px, py)` hits any visible floating stage control,
    /// preventing pointer presses on floating chrome from starting a lyrics drag.
    pub(super) fn hit_contains(
        &self,
        px: f32,
        py: f32,
        chrome_opacity: f32,
        reduced_motion: bool,
    ) -> bool {
        if chrome_opacity <= 0.01 {
            return false;
        }
        rect_contains(self.collapse, px, py)
            || (self.show_fullscreen && rect_contains(self.fullscreen, px, py))
            || self
                .floating_deck_at(dock_collapse_opacity(chrome_opacity, reduced_motion))
                .is_some_and(|rect| rect_contains(rect, px, py))
    }
}

#[cfg(test)]
pub(super) fn lyrics(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    presentation: ResolvedPresentation,
) {
    let geometry =
        StageFloatingChromeGeometry::resolve(width, height, 0.0, presentation, artwork.is_some());
    lyrics_with_offset(
        app,
        frame,
        app_icons,
        width,
        height,
        0.0,
        language,
        artwork,
        presentation,
        geometry,
    );
    render_stage_floating_chrome(
        app,
        frame,
        app_icons,
        geometry,
        0.0,
        1.0,
        language,
        artwork,
        presentation,
    );
}

/// Returns `true` when the active stage presentation renders any native UI
/// content (scrolling lyrics or Split Airy deck) behind a
/// Pass 3 foreground overlay, requiring offscreen [`StageCompositor`] capture.
///
/// Packs that own their full scene (e.g. `layout = "overlay"`, `deck = "dock"`,
/// `lyrics = "custom"`) have zero behind-glass UI widgets and should run Pass 3
/// directly on GPU VRAM without allocating or rasterizing an offscreen `HiDPI` UI
/// surface every frame.
pub(super) fn stage_has_behind_glass_ui(
    app: &App,
    width: f32,
    presentation: ResolvedPresentation,
    has_artwork: bool,
) -> bool {
    presentation_has_behind_glass_ui(
        width,
        presentation,
        has_active_lyrics_content(app),
        has_artwork,
    )
}

fn presentation_has_behind_glass_ui(
    width: f32,
    presentation: ResolvedPresentation,
    has_lyrics_content: bool,
    has_artwork: bool,
) -> bool {
    let custom_lyrics = presentation.lyrics.style == LyricsStyle::Custom;
    let has_ui_lyrics = presentation.lyrics.style == LyricsStyle::Scroll && has_lyrics_content;
    let has_split_deck = matches!(
        presentation.deck.style,
        DeckStyle::Airy(cfg) if cfg.has_visible_content(has_artwork)
    ) && presentation.layout == PresentationLayout::Split;
    match presentation.layout {
        PresentationLayout::Cinema | PresentationLayout::Overlay => has_ui_lyrics,
        PresentationLayout::Split => {
            if has_split_deck {
                width >= 720.0 || !custom_lyrics
            } else {
                has_ui_lyrics
            }
        }
    }
}

pub(super) fn lyrics_with_offset(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    presentation: ResolvedPresentation,
    floating_chrome: StageFloatingChromeGeometry,
) {
    let custom_lyrics = presentation.lyrics.style == LyricsStyle::Custom;
    let has_ui_lyrics =
        presentation.lyrics.style == LyricsStyle::Scroll && has_active_lyrics_content(app);
    let has_split_deck = matches!(
        presentation.deck.style,
        DeckStyle::Airy(cfg) if cfg.has_visible_content(artwork.is_some())
    ) && presentation.layout == PresentationLayout::Split;
    let detached_lyrics_placement = presentation.lyrics.placement;

    match presentation.layout {
        PresentationLayout::Cinema | PresentationLayout::Overlay => {
            render_fullbleed_lyrics_layout(
                app,
                frame,
                width,
                height,
                curtain_offset_y,
                has_ui_lyrics,
                detached_lyrics_placement,
                floating_chrome,
            );
        }
        PresentationLayout::Split => {
            if !has_split_deck {
                render_fullbleed_lyrics_layout(
                    app,
                    frame,
                    width,
                    height,
                    curtain_offset_y,
                    has_ui_lyrics,
                    detached_lyrics_placement,
                    floating_chrome,
                );
            } else if width >= 720.0 {
                render_wide_lyrics_layout(
                    app,
                    frame,
                    app_icons,
                    width,
                    height,
                    curtain_offset_y,
                    language,
                    artwork,
                    custom_lyrics,
                    has_ui_lyrics,
                    presentation,
                    floating_chrome,
                );
            } else if !custom_lyrics {
                render_compact_lyrics_layout(
                    app,
                    frame,
                    app_icons,
                    width,
                    height,
                    curtain_offset_y,
                    language,
                    artwork,
                    has_ui_lyrics,
                    presentation,
                    floating_chrome,
                );
            } else {
                render_fullbleed_lyrics_layout(
                    app,
                    frame,
                    width,
                    height,
                    curtain_offset_y,
                    false,
                    detached_lyrics_placement,
                    floating_chrome,
                );
            }
        }
    }
    if app.lyrics_drag_active() {
        frame.set_cursor_hint(CursorHint::Grabbing);
    }
}

/// Layer 3c: Independent floating stage controls (`Band::Chrome`) rendered
/// above the full-bleed stage content, occupying zero document-flow space.
/// Emits exact hit-boxes for the centered collapse handle,
/// fullscreen toggle, cohesive overlay group, and any detached presentation slots.
pub(super) fn render_stage_floating_chrome(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    geom: StageFloatingChromeGeometry,
    curtain_offset_y: f32,
    content_opacity: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    presentation: ResolvedPresentation,
) {
    let chrome_opacity = app.fullscreen_chrome_opacity();
    if chrome_opacity <= 0.01 || content_opacity <= 0.01 {
        return;
    }

    let reduced_motion = frame.reduced_motion();
    let fullscreen = app.stage_fullscreen();
    if fullscreen {
        let (px, py) = app.pointer_pos();
        let in_top_zone = py >= curtain_offset_y && py <= curtain_offset_y + 76.0;
        let in_dock_zone = geom
            .floating_deck
            .is_some_and(|rect| rect_contains(rect, px, py));
        if in_top_zone || in_dock_zone || geom.hit_contains(px, py, chrome_opacity, reduced_motion)
        {
            app.mark_fullscreen_chrome_hovered();
        }
    }

    let effective_opacity = content_opacity * chrome_opacity;
    let collapse_tooltip = text(language, Key::CollapseLyrics);
    let fullscreen_tooltip = text(
        language,
        if fullscreen {
            Key::ExitFullscreen
        } else {
            Key::EnterFullscreen
        },
    );
    let fullscreen_glyph = if fullscreen {
        Glyph::Minimize
    } else {
        Glyph::Maximize
    };

    // 1. Centered floating collapse handle (exact 34×34 hit-box).
    frame.place(
        "lyrics-chrome-collapse",
        &PlaceOpts {
            band: Band::Chrome,
            interactive: true,
            unclamped: true,
            ..PlaceOpts::exact(geom.collapse)
        },
        |frame| {
            let prev = frame.opacity();
            frame.set_opacity(prev * effective_opacity);
            if kit::frameless_icon_button(
                frame,
                "lyrics-sheet-collapse",
                collapse_tooltip,
                app_icons.get(Glyph::ChevronDown),
                STAGE_CHROME_BUTTON_SIZE,
                icon_size::MD,
                false,
            )
            .clicked
            {
                app.close_lyrics_sheet();
            }
            frame.set_opacity(prev);
        },
    );

    // 2. Floating fullscreen toggle (exact 34×34 hit-box).
    if geom.show_fullscreen {
        frame.place(
            "lyrics-chrome-fullscreen",
            &PlaceOpts {
                band: Band::Chrome,
                interactive: true,
                unclamped: true,
                ..PlaceOpts::exact(geom.fullscreen)
            },
            |frame| {
                let prev = frame.opacity();
                frame.set_opacity(prev * effective_opacity);
                if kit::frameless_icon_button(
                    frame,
                    "lyrics-stage-fullscreen",
                    fullscreen_tooltip,
                    app_icons.get(fullscreen_glyph),
                    STAGE_CHROME_BUTTON_SIZE,
                    icon_size::MD,
                    false,
                )
                .clicked
                {
                    app.toggle_stage_fullscreen();
                }
                frame.set_opacity(prev);
            },
        );
    }

    // 3. Floating stage deck (`Dock` in any layout, or `Airy` in `Overlay`/`Cinema`).
    let deck_collapse_opacity = dock_collapse_opacity(chrome_opacity, reduced_motion);
    if let Some(deck_rect) = geom.floating_deck_at(deck_collapse_opacity) {
        let placement = presentation.resolved_deck_placement();
        let centered = placement.align_x == AlignX::Center;
        let interactive = match presentation.deck.style {
            DeckStyle::Dock(cfg) => cfg.controls || cfg.progress,
            DeckStyle::Airy(cfg) => cfg.controls || cfg.progress,
            DeckStyle::Custom | DeckStyle::Hidden => false,
        };

        frame.place(
            "lyrics-chrome-floating-deck",
            &PlaceOpts {
                band: Band::Chrome,
                interactive,
                unclamped: true,
                ..PlaceOpts::exact(deck_rect)
            },
            |frame| {
                let prev = frame.opacity();
                frame.set_opacity(prev * effective_opacity);
                match presentation.deck.style {
                    DeckStyle::Dock(cfg) => {
                        render_stage_dock_bar(
                            app,
                            frame,
                            app_icons,
                            deck_rect.w,
                            language,
                            artwork,
                            cfg,
                        );
                    }
                    DeckStyle::Airy(cfg) => {
                        let content_w = elastic_card_width(
                            deck_rect.w,
                            deck_rect.h,
                            deck_rect.w,
                            cfg.cover && artwork.is_some(),
                        );
                        render_airy_deck(
                            app, frame, app_icons, content_w, language, artwork, cfg, centered,
                        );
                    }
                    DeckStyle::Custom | DeckStyle::Hidden => {}
                }
                frame.set_opacity(prev);
            },
        );
    }
}

const STAGE_DOCK_THUMB_SIZE: f32 = 48.0;
const STAGE_DOCK_MIN_TRACK_WIDTH: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StageDockColumns {
    pub(super) inner_w: f32,
    pub(super) thumb_size: f32,
    pub(super) text_w: f32,
    pub(super) controls_w: f32,
}

/// Allocates non-overlapping inner column widths for the floating `dock` bar
/// so cover thumbnail, track metadata, and playback controls always fit
/// strictly within `inner_w = (dock_w - space::LG * 2.0).max(0.0)` at every
/// viewport width (including narrow windows and fullscreen collapse).
pub(super) fn resolve_stage_dock_columns(
    dock_w: f32,
    show_cover: bool,
    show_track: bool,
    show_controls_col: bool,
) -> StageDockColumns {
    let inner_w = (dock_w - space::LG * 2.0).max(0.0);
    let thumb_size = if show_cover && inner_w >= STAGE_DOCK_THUMB_SIZE {
        STAGE_DOCK_THUMB_SIZE
    } else {
        0.0
    };
    let has_thumb = thumb_size > 0.0;
    let after_thumb = if has_thumb && (show_track || show_controls_col) {
        (inner_w - thumb_size - space::MD).max(0.0)
    } else if has_thumb {
        (inner_w - thumb_size).max(0.0)
    } else {
        inner_w
    };

    let (text_w, controls_w) = match (show_track, show_controls_col) {
        (true, true) => {
            let budget = (after_thumb - space::MD).max(0.0);
            if budget < STAGE_DOCK_MIN_TRACK_WIDTH + 96.0 {
                (0.0, after_thumb)
            } else {
                let controls = (budget * 0.46)
                    .clamp(112.0, 224.0)
                    .min((budget - STAGE_DOCK_MIN_TRACK_WIDTH).max(0.0));
                let text = (budget - controls).max(0.0);
                (text, controls)
            }
        }
        (true, false) => (after_thumb, 0.0),
        (false, true) => (0.0, after_thumb),
        (false, false) => (0.0, 0.0),
    };

    StageDockColumns {
        inner_w,
        thumb_size,
        text_w,
        controls_w,
    }
}

/// Unified translucent stage dock bar (`deck.style = "dock"`, ADR-0009
/// borderless tonal surface with configurable opacity, optional compact artwork
/// thumbnail, track metadata, transport glyphs, and knobless hairline scrubber).
fn render_stage_dock_bar(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    dock_w: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    cfg: DockDeckConfig,
) {
    let p = palette();
    let show_cover = cfg.cover && artwork.is_some();
    let show_controls_col = cfg.controls || cfg.progress;
    let cols = resolve_stage_dock_columns(dock_w, show_cover, cfg.track, show_controls_col);
    let render_cover = cols.thumb_size > 0.0;
    let render_track = cols.text_w > 0.0;
    let render_controls = cols.controls_w > 0.0;
    let bg_alpha = (cfg.clamped().opacity * 255.0).round().clamp(0.0, 255.0) as u8;

    frame
        .row()
        .width(dock_w)
        .height(STAGE_DOCK_HEIGHT)
        .padding_xy(space::LG, space::SM)
        .gap(space::MD)
        .items_center()
        .bg(p.stage_dock_surface().with_alpha(bg_alpha))
        .corner_radii(radius::XL)
        .shadow(p.elevation_popover())
        .show(|frame| {
            let cover_only = render_cover && !render_track && !render_controls;
            if cover_only {
                kit::fill(frame);
            }
            if render_cover {
                kit::artwork(
                    frame,
                    app_icons,
                    artwork,
                    cols.thumb_size,
                    radius::SM,
                    Glyph::Album,
                );
            }
            if cover_only {
                kit::fill(frame);
            }
            if render_track {
                render_stage_track_widget(app, frame, cols.text_w, language, false, true, false);
            }
            if render_controls {
                stage_dock_playback_controls(
                    app,
                    frame,
                    app_icons,
                    cols.controls_w,
                    language,
                    cfg.controls,
                    cfg.progress,
                );
            }
        });
}

fn render_stage_track_widget(
    app: &App,
    frame: &mut Frame,
    content_w: f32,
    language: Language,
    serif: bool,
    in_tight_context: bool,
    centered: bool,
) {
    let p = palette();
    let fg = p.stage_ink(255);
    let text_align = if centered {
        Align::Center
    } else {
        Align::Start
    };
    if serif {
        let display_font = super::fonts::roles().stage;
        let (title_size, subtitle_size) = if in_tight_context {
            (20.0, 14.0)
        } else {
            (30.0, 18.0)
        };
        frame
            .column()
            .width(content_w)
            .gap(space::XS)
            .cross(text_align)
            .show(|frame| {
                if let Some(track) = app.current_track() {
                    stage_text_line(
                        frame,
                        &track.title,
                        display_font,
                        content_w,
                        title_size,
                        600.0,
                        fg,
                        centered,
                    );
                    if let Some(subtitle) = stage_subtitle(track) {
                        stage_text_line(
                            frame,
                            subtitle,
                            display_font,
                            content_w,
                            subtitle_size,
                            400.0,
                            p.stage_ink(165),
                            centered,
                        );
                    }
                } else {
                    stage_text_line(
                        frame,
                        text(language, Key::NothingPlaying),
                        display_font,
                        content_w,
                        type_scale::TITLE,
                        400.0,
                        p.stage_ink(175),
                        centered,
                    );
                }
            });
    } else {
        let title = app.current_track().map_or_else(
            || text(language, Key::NothingPlaying).to_owned(),
            |t| t.title.clone(),
        );
        let subtitle = app
            .current_track()
            .and_then(stage_subtitle)
            .map(ToOwned::to_owned);
        frame
            .column()
            .width(content_w)
            .gap(space::XXS)
            .cross(text_align)
            .show(|frame| {
                let mut tb = frame
                    .text(&title)
                    .max_width(content_w)
                    .size(type_scale::BODY)
                    .weight(650.0)
                    .style(p.stage_style(fg))
                    .ellipsis();
                if !centered {
                    tb = tb.width(content_w);
                }
                tb.show();
                if let Some(sub) = subtitle.as_deref() {
                    let mut sb = frame
                        .text(sub)
                        .max_width(content_w)
                        .size(type_scale::CAPTION)
                        .style(p.stage_style(p.stage_ink(168)))
                        .ellipsis();
                    if !centered {
                        sb = sb.width(content_w);
                    }
                    sb.show();
                }
            });
    }
}

fn render_stage_cover_widget(
    playing: bool,
    frame: &mut Frame,
    app_icons: &Icons,
    content_w: f32,
    artwork: ArtworkTexture,
) {
    let p = palette();
    let lift = if frame.reduced_motion() {
        1.0
    } else {
        frame.approach("##stage-cover-lift", f32::from(playing), COVER_LIFT_RATE)
    };
    let scale = stage_cover_scale(lift);
    let cover_size = (content_w * scale).round().max(1.0);
    let cover_radius = radius::LG * scale;
    // Fixed outer square reserves `content_w × content_w` so play/pause
    // breathing never shifts surrounding metadata or transport.
    frame
        .row()
        .width(content_w)
        .height(content_w)
        .items_center()
        .cross(Align::Center)
        .show(|frame| {
            kit::fill(frame);
            frame
                .row()
                .width(cover_size)
                .height(cover_size)
                .corner_radii(cover_radius)
                .shadow(p.elevation_stage_cover(lift))
                .show(|frame| {
                    kit::artwork(
                        frame,
                        app_icons,
                        Some(artwork),
                        cover_size,
                        cover_radius,
                        Glyph::Album,
                    );
                });
            kit::fill(frame);
        });
}

/// Computes the anchored window-space rect for a detached `lyrics` slot,
/// honoring both horizontal (`align_x`, `offset_x`, `max_width`) and vertical
/// (`align_y`, `offset_y`) placement.
pub(super) fn resolve_detached_lyrics_rect(
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    lp: SlotPlacement,
) -> Rect {
    let lp = lp.clamped();
    let inner_w = (width - STAGE_FLOATING_SAFE_PAD * 2.0).max(200.0);
    let stream_w = inner_w
        .min(lp.effective_max_width(PRESENTATION_DEFAULT_DETACHED_LYRICS_WIDTH))
        .max(200.0_f32.min(inner_w));
    let full_vertical = lp.align_y == AlignY::Center && lp.offset_y.abs() <= 0.5;
    let top_safe = if full_vertical {
        0.0
    } else if lp.align_y == AlignY::Start {
        STAGE_CHROME_TOP_INSET + STAGE_CHROME_BUTTON_SIZE + space::SM
    } else {
        STAGE_FLOATING_SAFE_PAD
    };
    let bottom_safe = if full_vertical {
        0.0
    } else {
        STAGE_FLOATING_SAFE_PAD
    };
    let area_h = (height - top_safe - bottom_safe).max(160.0);
    let stream_h = if full_vertical {
        area_h
    } else {
        (area_h * 0.65).clamp(200.0_f32.min(area_h), area_h)
    };
    let (ox, oy) = resolve_anchored_origin(inner_w, area_h, stream_w, stream_h, lp);
    Rect {
        x: STAGE_FLOATING_SAFE_PAD + ox,
        y: curtain_offset_y + top_safe + oy,
        w: stream_w,
        h: stream_h,
    }
}

/// Full-bleed stage content for `Overlay`, `Cinema`, or detached-lyrics
/// presentations: gives 100% of the vertical viewport (`0..height`) to the
/// lyrics stream (or anchors it to `lyrics_placement` when detached).
fn render_fullbleed_lyrics_layout(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    has_ui_lyrics: bool,
    lyrics_placement: Option<SlotPlacement>,
    floating_chrome: StageFloatingChromeGeometry,
) {
    if !has_ui_lyrics {
        return;
    }
    if let Some(lp) = lyrics_placement {
        let rect = resolve_detached_lyrics_rect(width, height, curtain_offset_y, lp);
        let local_y = (rect.y - curtain_offset_y).max(0.0);
        frame
            .column()
            .width(width)
            .height(height)
            .cross(Align::Start)
            .show(|frame| {
                if local_y > 0.5 {
                    frame.spacer(local_y);
                }
                frame
                    .row()
                    .width(width)
                    .height(rect.h)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        if rect.x > 0.5 {
                            frame.spacer(rect.x);
                        }
                        render_lyrics_stream(app, frame, rect, floating_chrome);
                    });
            });
    } else {
        let inner_w = (width - STAGE_FLOATING_SAFE_PAD * 2.0).max(200.0);
        frame
            .column()
            .width(width)
            .height(height)
            .padding_xy(STAGE_FLOATING_SAFE_PAD, 0.0)
            .cross(Align::Stretch)
            .show(|frame| {
                render_lyrics_stream(
                    app,
                    frame,
                    Rect {
                        x: STAGE_FLOATING_SAFE_PAD,
                        y: curtain_offset_y,
                        w: inner_w,
                        h: height,
                    },
                    floating_chrome,
                );
            });
    }
}

/// Desktop / wide `Split` layout: elastic now-playing card (single unified
/// width across in-group artwork, metadata, and controls) paired with
/// full-bleed synchronized lyrics. When no 2D lyrics are present, the card
/// enters a Zen centered focal stage (unless overridden by explicit placement).
fn render_wide_lyrics_layout(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    vfx_takes_over_lyrics: bool,
    has_ui_lyrics: bool,
    presentation: ResolvedPresentation,
    floating_chrome: StageFloatingChromeGeometry,
) {
    let inner_w = (width - STAGE_WIDE_SIDE_PAD * 2.0).max(200.0);
    let card_area_h = (height - STAGE_WIDE_SIDE_PAD * 2.0).max(200.0);
    let in_group_lyrics = has_ui_lyrics && presentation.lyrics.placement.is_none();
    let (placement, configured_max_w) =
        resolve_split_stage_layout(presentation, in_group_lyrics, vfx_takes_over_lyrics);

    if in_group_lyrics {
        // Balanced two-column spread centered inside the viewport: the cover
        // card sits inside symmetric vertical safe margins while the lyrics
        // stream runs full-bleed (`0..height`) with soft edge fade.
        let fullscreen = app.stage_fullscreen();
        let split =
            resolve_stage_wide_split_layout(inner_w, configured_max_w, placement, fullscreen);
        let effective_card_max = if fullscreen {
            (configured_max_w * 1.08)
                .min(420.0)
                .min(PRESENTATION_MAX_WIDTH)
        } else {
            configured_max_w
        };
        frame
            .row()
            .width(width)
            .height(height)
            .padding_xy(STAGE_WIDE_SIDE_PAD, 0.0)
            .gap(0.0)
            .cross(Align::Stretch)
            .show(|frame| {
                if split.margin_x > 0.5 {
                    frame.spacer(split.margin_x);
                }
                frame
                    .row()
                    .width(split.stage_w)
                    .height(height)
                    .gap(split.col_gap)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        let render_card_col = |app: &mut App, frame: &mut Frame| {
                            frame
                                .column()
                                .width(split.card_col_w)
                                .height(height)
                                .padding_xy(0.0, STAGE_WIDE_SIDE_PAD)
                                .cross(Align::Stretch)
                                .show(|frame| {
                                    render_lyrics_card_region(
                                        app,
                                        frame,
                                        app_icons,
                                        split.card_col_w,
                                        card_area_h,
                                        effective_card_max,
                                        language,
                                        artwork,
                                        presentation,
                                        placement,
                                    );
                                });
                        };

                        if placement.align_x == AlignX::End {
                            render_lyrics_stream(
                                app,
                                frame,
                                Rect {
                                    x: STAGE_WIDE_SIDE_PAD + split.margin_x,
                                    y: curtain_offset_y,
                                    w: split.lyrics_col_w,
                                    h: height,
                                },
                                floating_chrome,
                            );
                            render_card_col(app, frame);
                        } else {
                            render_card_col(app, frame);
                            render_lyrics_stream(
                                app,
                                frame,
                                Rect {
                                    x: STAGE_WIDE_SIDE_PAD
                                        + split.margin_x
                                        + split.card_col_w
                                        + split.col_gap,
                                    y: curtain_offset_y,
                                    w: split.lyrics_col_w,
                                    h: height,
                                },
                                floating_chrome,
                            );
                        }
                    });
            });
    } else {
        // Full open stage: Zen centered focus when no in-group lyrics exist,
        // or card + independently anchored detached lyrics stream.
        let zen_max_w = if app.stage_fullscreen() {
            (configured_max_w * 1.12)
                .min(440.0)
                .min(PRESENTATION_MAX_WIDTH)
        } else {
            configured_max_w
        };
        if has_ui_lyrics && presentation.lyrics.placement.is_some() {
            frame.stack().width(width).height(height).show(|frame| {
                render_fullbleed_lyrics_layout(
                    app,
                    frame,
                    width,
                    height,
                    curtain_offset_y,
                    true,
                    presentation.lyrics.placement,
                    floating_chrome,
                );
                frame
                    .column()
                    .width(width)
                    .height(height)
                    .padding(STAGE_WIDE_SIDE_PAD)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        render_lyrics_card_region(
                            app,
                            frame,
                            app_icons,
                            inner_w,
                            card_area_h,
                            zen_max_w,
                            language,
                            artwork,
                            presentation,
                            placement,
                        );
                    });
            });
        } else {
            frame
                .column()
                .width(width)
                .height(height)
                .padding(STAGE_WIDE_SIDE_PAD)
                .cross(Align::Stretch)
                .show(|frame| {
                    render_lyrics_card_region(
                        app,
                        frame,
                        app_icons,
                        inner_w,
                        card_area_h,
                        zen_max_w,
                        language,
                        artwork,
                        presentation,
                        placement,
                    );
                });
        }
    }
}

/// Anchored region hosting the elastic `airy` now-playing deck.
fn render_lyrics_card_region(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    area_w: f32,
    area_h: f32,
    configured_max_w: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    presentation: ResolvedPresentation,
    placement: SlotPlacement,
) {
    let DeckStyle::Airy(cfg) = presentation.deck.style else {
        return;
    };
    let show_cover_card = cfg.cover && artwork.is_some();
    let content_w = elastic_card_width(area_w, area_h, configured_max_w, show_cover_card);
    let has_subtitle = app.current_track().and_then(stage_subtitle).is_some();
    let card_h =
        estimate_airy_deck_height(content_w, cfg, artwork.is_some(), has_subtitle).min(area_h);

    let centered_text = placement.align_x == AlignX::Center;
    render_anchored_box(
        frame,
        area_w,
        area_h,
        content_w,
        card_h,
        placement,
        |frame| {
            render_airy_deck(
                app,
                frame,
                app_icons,
                content_w,
                language,
                artwork,
                cfg,
                centered_text,
            );
        },
    );
}

/// Borderless, weightless `airy` deck: floating cover art (when enabled),
/// editorial track metadata, hairline scrubber, and frameless transport glyphs
/// all sharing one unified `content_w` with deliberate Gestalt spacing rhythm.
fn render_airy_deck(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    content_w: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    cfg: AiryDeckConfig,
    centered_text: bool,
) {
    let cover = artwork.filter(|_| cfg.cover);
    let show_cover = cover.is_some();
    let has_controls = cfg.progress || cfg.controls;
    let meta_to_controls_gap = if show_cover { space::MD } else { space::LG };
    frame
        .column()
        .width(content_w)
        .cross(Align::Stretch)
        .show(|frame| {
            if let Some(artwork) = cover {
                render_stage_cover_widget(
                    app.playback_state.is_active(),
                    frame,
                    app_icons,
                    content_w,
                    artwork,
                );
                if cfg.track || has_controls {
                    frame.spacer(space::XL);
                }
            }

            if cfg.track {
                render_stage_track_widget(
                    app,
                    frame,
                    content_w,
                    language,
                    cfg.serif,
                    show_cover,
                    centered_text,
                );
                if has_controls {
                    frame.spacer(meta_to_controls_gap);
                }
            }

            match (cfg.progress, cfg.controls) {
                (true, true) => {
                    lyrics_card_playback_controls(app, frame, app_icons, content_w, language);
                }
                (false, true) => {
                    stage_minimal_playback_controls(app, frame, app_icons, content_w, language);
                }
                (true, false) => {
                    stage_airy_progress_only(app, frame, content_w);
                }
                (false, false) => {}
            }
        });
}

/// Compact layout for narrow screens (< 720px width).
/// When no lyrics are present, presents the same Zen centered elastic card
/// rather than an empty void.
fn render_compact_lyrics_layout(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    curtain_offset_y: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    has_ui_lyrics: bool,
    presentation: ResolvedPresentation,
    floating_chrome: StageFloatingChromeGeometry,
) {
    if !has_ui_lyrics {
        let inner_w = (width - 40.0).max(180.0);
        let body_h = (height - 40.0).max(200.0);
        let (placement, configured_max_w) = resolve_split_stage_layout(presentation, false, false);
        frame
            .column()
            .width(width)
            .height(height)
            .padding(20.0)
            .cross(Align::Stretch)
            .show(|frame| {
                render_lyrics_card_region(
                    app,
                    frame,
                    app_icons,
                    inner_w,
                    body_h,
                    configured_max_w,
                    language,
                    artwork,
                    presentation,
                    placement,
                );
            });
        return;
    }

    let inner_w = (width - space::LG * 2.0).max(180.0);
    let airy_cfg = match presentation.deck.style {
        DeckStyle::Airy(cfg) => Some(cfg),
        DeckStyle::Dock(_) | DeckStyle::Custom | DeckStyle::Hidden => None,
    };
    let has_track = airy_cfg.is_some_and(|c| c.track) && app.current_track().is_some();
    let has_subtitle = app.current_track().and_then(stage_subtitle).is_some();
    let top_clearance = if has_track {
        STAGE_CHROME_TOP_INSET + STAGE_CHROME_BUTTON_SIZE + space::SM
    } else {
        0.0
    };
    let meta_h = if has_track {
        28.0 + if has_subtitle { space::XXS + 22.0 } else { 0.0 }
    } else {
        0.0
    };
    let header_total = top_clearance + if has_track { meta_h + space::MD } else { 0.0 };
    let stream_h = (height - header_total).max(120.0);

    frame
        .column()
        .width(width)
        .height(height)
        .padding_xy(space::LG, 0.0)
        .cross(Align::Stretch)
        .show(|frame| {
            if top_clearance > 0.0 {
                frame.spacer(top_clearance);
            }
            if has_track && let Some(cfg) = airy_cfg {
                render_stage_track_widget(app, frame, inner_w, language, cfg.serif, true, false);
                frame.spacer(space::MD);
            }

            render_lyrics_stream(
                app,
                frame,
                Rect {
                    x: space::LG,
                    y: curtain_offset_y + header_total,
                    w: inner_w,
                    h: stream_h,
                },
                floating_chrome,
            );
        });
}

/// Keep native wheel scrolling independent of the transport. Only materialize
/// visible lines and overscan so long lyrics cannot exhaust the UI node arena.
fn render_reader(frame: &mut Frame, id: &str, text: &str, rect: Rect, key: LayoutKey) {
    let text_width = key.width;
    let compact = key.compact;
    let p = palette();
    let size = super::fonts::roles().scale
        * (if compact {
            MAIN_COMPACT_IDLE_SIZE
        } else {
            MAIN_IDLE_SIZE
        });
    let layout = CueLayout::cached(key, || {
        let measure = wrapped_height(frame, size, 1.14, text_width);
        let mut start = 0;
        let mut ranges = Vec::new();
        let heights = text
            .split('\n')
            .map(|line| {
                let end = start + line.len();
                ranges.push(start..end);
                start = end + 1;
                measure(line) + CUE_ROW_PAD_Y
            })
            .collect();
        (heights, ranges)
    });
    let scroll_y = frame.scroll_offset(id).map_or(0.0, |(_, y)| y);
    #[cfg(test)]
    LAST_OPTICS_SCROLL_Y.with(|cell| cell.set(Some(scroll_y)));
    frame
        .scroll_area(id)
        .width(rect.w)
        .height(rect.h)
        .show(|frame| {
            frame
                .column()
                .width(rect.w)
                .padding_xy(space::MD, space::LG)
                .gap(0.0)
                .cross(Align::Start)
                .show(|frame| {
                    let mut cursor = 0.0;
                    let top = scroll_y - space::LG;
                    for i in layout.visible(top - rect.h, top + rect.h * 2.0) {
                        let line = &text[layout.lines[i].clone()];
                        if line.trim().is_empty() {
                            continue;
                        }
                        if layout.tops[i] > cursor {
                            frame.spacer(layout.tops[i] - cursor);
                        }
                        let h = layout.heights[i];
                        cursor = layout.tops[i] + h;
                        frame
                            .column()
                            .width(text_width)
                            .min_height(h)
                            .show(|frame| {
                                frame
                                    .text(line)
                                    .size(size)
                                    .weight(600.0)
                                    .style(p.stage_style(p.stage_ink(u8::MAX)))
                                    .wrap(true)
                                    .max_width(text_width)
                                    .show();
                            });
                    }
                    if layout.total > cursor {
                        frame.spacer(layout.total - cursor);
                    }
                });
        });
}

/// Pure visual lyrics stage (Apple Music-inspired):
/// - Active lyric is always smoothly centered vertically (`50%`) via a
///   critically damped spring inside `frame.scroll_area("lyrics-scroll")`,
///   while the frame theme suppresses scrollbar chrome and auto-hide timers
///   so the stage stays completely borderless and scrollbar-free.
/// - Normal default cursor at rest; switches to vertical drag cursor while
///   pressed/dragging.
/// - Timed lines support direct click and drag-to-snap. Plain text uses
///   native scrolling and never participates in seek gestures.
fn render_lyrics_stream(
    app: &mut App,
    frame: &mut Frame,
    stream_rect: Rect,
    floating_chrome: StageFloatingChromeGeometry,
) {
    let previous = frame.text_family();
    frame.set_text_scale(1.);
    frame.set_text_family(super::fonts::roles().lyrics);
    render_stream_content(app, frame, stream_rect, floating_chrome);
    frame.set_text_family(previous);
    frame.set_text_scale(f32::from(app.typography().interface_percent) / 100.);
}

#[derive(Clone, Copy, PartialEq)]
struct LayoutKey {
    generation: u64,
    context: usize,
    language: Language,
    width: f32,
    compact: bool,
    family: optics_ui::FontFamily,
    font_scale: f32,
    display_scale: f32,
}

struct CueLayout {
    key: LayoutKey,
    // Content coordinates exclude viewport-dependent leading/trailing space.
    tops: Vec<f32>,
    centers: Vec<f32>,
    heights: Vec<f32>,
    // UTF-8 byte ranges for the untimed reader only.
    lines: Vec<std::ops::Range<usize>>,
    total: f32,
}

thread_local! {
    // Only retain the last layout, never the document or any UI handles.
    static CUE_LAYOUT: RefCell<Option<Rc<CueLayout>>> = const { RefCell::new(None) };
}

impl CueLayout {
    fn cached(
        key: LayoutKey,
        measure: impl FnOnce() -> (Vec<f32>, Vec<std::ops::Range<usize>>),
    ) -> Rc<Self> {
        CUE_LAYOUT.with_borrow_mut(|slot| {
            if let Some(layout) = slot
                && layout.key == key
            {
                return Rc::clone(layout);
            }
            let (heights, lines) = measure();
            let mut tops = Vec::with_capacity(heights.len());
            let mut centers = Vec::with_capacity(heights.len());
            let mut total = 0.0;
            for &height in &heights {
                tops.push(total);
                centers.push(total + height * 0.5);
                total += height;
            }
            let layout = Rc::new(Self {
                key,
                tops,
                centers,
                heights,
                lines,
                total,
            });
            *slot = Some(Rc::clone(&layout));
            layout
        })
    }

    fn visible(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        let start = self.tops.partition_point(|&y| y <= top).saturating_sub(1);
        let end = self.tops.partition_point(|&y| y < bottom);
        start..end
    }

    fn nearest(&self, y: f32) -> usize {
        let i = self.centers.partition_point(|&center| center < y);
        if i > 0 && (i == self.centers.len() || y - self.centers[i - 1] <= self.centers[i] - y) {
            i - 1
        } else {
            i
        }
    }
}

// The transport owns the seek boundary. Only the native stream animates
// emphasis, using real time even while audio is paused or buffering.
#[derive(Clone, Copy)]
struct CueRise {
    generation: u64,
    epoch: u64,
    started: Instant,
    from: f32,
}

impl CueRise {
    const DURATION: Duration = Duration::from_millis(180);

    fn weight(self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / Self::DURATION.as_secs_f32())
        .min(1.0);
        // Quadratic ease-out gives immediate feedback and settles without overshoot.
        1.0 - (1.0 - self.from) * (1.0 - t).powi(2)
    }
}

thread_local! {
    static CUE_RISE: Cell<Option<CueRise>> = const { Cell::new(None) };
}

fn stream_selection(
    app: &mut App,
    generation: u64,
    selected: Option<usize>,
    reduced_motion: bool,
    now: Instant,
) -> Option<(u64, f32)> {
    let mut rise = CUE_RISE
        .get()
        .filter(|r| r.generation == generation && r.epoch == app.transport_epochs().1);
    let previous = app.lyric_seek_start_ms();
    if let Some(index) = selected {
        let timing = app.lyric_timings()?.1.get(index)?;
        let old = previous.map(|start| (start, rise.map_or(1.0, |r| r.weight(now))));
        let from = stream_cue_weight(timing, app.smooth_position_ms(), old);
        let continuing = previous == Some(timing.start_ms) && from < 1.0 && rise.is_some();
        app.seek_to_lyric(index);
        let epoch = app.transport_epochs().1;
        rise = if continuing {
            rise.map(|r| CueRise { epoch, ..r })
        } else {
            (from < 1.0).then_some(CueRise {
                generation,
                epoch,
                started: now,
                from,
            })
        };
    }
    let weight = if reduced_motion {
        1.0
    } else {
        rise.map_or(1.0, |r| r.weight(now))
    };
    if weight < 1.0 {
        kit::mark_animation_pending();
    } else if rise.take().is_some() {
        kit::mark_frame_dirty();
    }
    CUE_RISE.set(rise);
    app.lyric_seek_start_ms().map(|start| (start, weight))
}

fn render_stream_content(
    app: &mut App,
    frame: &mut Frame,
    stream_rect: Rect,
    floating_chrome: StageFloatingChromeGeometry,
) {
    let width = stream_rect.w;
    let height = stream_rect.h;
    let compact = width < 440.0;
    let max_text_width = if app.stage_fullscreen() {
        FULLSCREEN_MAX_LYRICS_WIDTH
    } else {
        WIDE_MAX_LYRICS_WIDTH
    };
    let text_width = (width - space::MD * 2.0).clamp(180.0, max_text_width);
    let Some((generation, _)) = app.lyric_timings() else {
        return;
    };
    let key = LayoutKey {
        generation,
        context: frame.as_raw() as usize,
        language: app.language(),
        width: text_width,
        compact,
        family: frame.text_family(),
        font_scale: super::fonts::roles().scale,
        display_scale: frame.scale(),
    };
    if let Some(text) = app.plain_lyrics() {
        let id = format!("lyrics-reader-{:?}", app.current_track().map(|t| t.id));
        render_reader(frame, &id, text, stream_rect, key);
        return;
    }
    let row_width = width.max(180.0);
    let Some(document) = app.lyrics().filter(|doc| !doc.cues.is_empty()) else {
        return;
    };
    let layout = CueLayout::cached(key, || {
        let main_size = key.font_scale
            * if compact {
                MAIN_COMPACT_ACTIVE_SIZE
            } else {
                MAIN_ACTIVE_SIZE
            };
        let trans_size = key.font_scale
            * if compact {
                TRANS_COMPACT_ACTIVE_SIZE
            } else {
                TRANS_ACTIVE_SIZE
            };
        // Active bold text is wider than the regular face used by measure_text.
        let main = wrapped_height(frame, main_size, 1.14, text_width);
        let translation = wrapped_height(frame, trans_size, 1.06, text_width);
        (
            document
                .cues
                .iter()
                .map(|cue| measure_cue_height(cue, &main, &translation))
                .collect(),
            Vec::new(),
        )
    });
    let top_padding = (height * LYRICS_FOCAL_RATIO - layout.centers[0]).max(0.0);
    let bottom_padding = (height * (1.0 - LYRICS_FOCAL_RATIO)
        - layout.heights[layout.heights.len() - 1] * 0.5)
        .max(0.0);
    let total_scroll_height = top_padding + layout.total + bottom_padding;

    let max_scroll_y = (total_scroll_height - height).max(0.0);

    // Suppress starting a drag while the curtain is actively mid-flight or when
    // the pointer is targeting a visible floating stage control.
    let (px, py) = app.pointer_pos();
    let progress = app.lyrics_sheet_progress();
    let mid_slide = progress > f32::EPSILON && progress < 0.99;
    let chrome_opacity = app.fullscreen_chrome_opacity();
    let pointer_in_stream = !mid_slide
        && rect_contains(stream_rect, px, py)
        && !floating_chrome.hit_contains(px, py, chrome_opacity, frame.reduced_motion());

    if app.pointer_left_pressed() && pointer_in_stream {
        app.begin_lyrics_drag(py, app.lyrics_scroll_current);
    }
    let mut selected = None;
    if app.lyrics_drag_active() {
        if app.pointer_left_down() {
            frame.set_cursor_hint(CursorHint::Grabbing);
            app.update_lyrics_drag(py, max_scroll_y);
        } else if app.end_lyrics_drag() {
            // A drag previews a position. Select the line nearest the focus.
            let focal = app.lyrics_scroll_current + height * LYRICS_FOCAL_RATIO;
            selected = Some(layout.nearest(focal - top_padding));
        } else if app.pointer_left_released() && pointer_in_stream {
            // A click must hit an actual row, excluding both end spacers.
            let y = app.lyrics_scroll_current + py - stream_rect.y - top_padding;
            selected = layout
                .tops
                .partition_point(|&top| top <= y)
                .checked_sub(1)
                .filter(|&i| y < layout.tops[i] + layout.heights[i]);
        }
    }
    // Render the release frame on the same timeline as the scroll target.
    let selection = stream_selection(
        app,
        generation,
        selected,
        frame.reduced_motion(),
        Instant::now(),
    );
    let position_ms = app.smooth_position_ms();
    let anchor_idx = app.anchor_lyric_cue_at(position_ms);
    let snap_center_y = selected
        .or(anchor_idx)
        .map(|i| top_padding + layout.centers[i]);
    app.update_lyrics_scroll(snap_center_y, height, max_scroll_y, LYRICS_FOCAL_RATIO);
    let scroll_y = app.lyrics_scroll_current;
    let focal_content_y = scroll_y + height * LYRICS_FOCAL_RATIO;

    let (Some(document), Some((_, timings))) = (app.lyrics(), app.lyric_timings()) else {
        return;
    };

    let lyrics_scroll_theme = frame
        .theme()
        .with_gap(0.0)
        .with_hover(Color::TRANSPARENT)
        .with_active(Color::TRANSPARENT);
    let frameless_row_style = Style::default()
        .with_bg_hover(Color::TRANSPARENT)
        .with_bg_pressed(Color::TRANSPARENT)
        .with_border_width(0.0)
        .with_outline_color(Color::TRANSPARENT);

    with_theme(frame, lyrics_scroll_theme, |frame| {
        frame
            .scroll_area("lyrics-scroll")
            .width(width)
            .height(height)
            .show(|frame| {
                let viewport_top = scroll_y - top_padding;
                let visible = layout.visible(viewport_top, viewport_top + height);
                let mut cursor = 0.0;
                let current_anchor = anchor_idx.unwrap_or(0);

                for index in visible {
                    let cue = &document.cues[index];
                    let line_height = layout.heights[index];
                    let cue_top = top_padding + layout.tops[index];
                    let cue_center = top_padding + layout.centers[index];
                    let edge_fade = lyrics_edge_fade(cue_top - scroll_y, line_height, height);
                    if edge_fade <= 0.001 {
                        continue;
                    }
                    let timing = &timings[index];
                    let is_active =
                        (timing.start_ms..timing.active_until_ms).contains(&position_ms);
                    let weight = stream_cue_weight(timing, position_ms, selection);

                    if cue_top > cursor {
                        frame.spacer(cue_top - cursor);
                    }
                    cursor = cue_top + line_height;

                    let dist_ratio =
                        ((cue_center - focal_content_y).abs() / (height * 0.55)).clamp(0.0, 1.0);
                    let is_past = index < current_anchor && !is_active;

                    // Non-interactive column (no `.id(...)`) so cursor stays
                    // normal default arrow at rest and never shows a hand or
                    // hover box. Use `min_height` so wrapped multi-line lyrics
                    // can never overflow into the next cue.
                    frame
                        .column()
                        .width(row_width)
                        .min_height(line_height)
                        .padding_xy(space::XS, CUE_ROW_PAD_Y)
                        .gap(CUE_INNER_GAP)
                        .cross(Align::Start)
                        .bg(Color::TRANSPARENT)
                        .style(frameless_row_style)
                        .show(|frame| {
                            lyric_cue_texts(
                                frame, cue, text_width, compact, weight, dist_ratio, edge_fade,
                                is_past,
                            );
                        });
                }

                frame.spacer((total_scroll_height - cursor).max(0.0));
            });
    });

    // Unconditionally lock the scroll viewport to our spring/drag position in
    // the exact same ID scope as `frame.scroll_area("lyrics-scroll")`, so
    // `frame.scroll_to` always finds the node and wheel input never hijacks it.
    #[cfg(test)]
    LAST_OPTICS_SCROLL_Y.with(|cell| {
        cell.set(frame.scroll_offset("lyrics-scroll").map(|(_, y)| y));
    });
    frame.scroll_to("lyrics-scroll", 0.0, scroll_y);
}

const CUE_ROW_PAD_Y: f32 = 9.0;
const CUE_INNER_GAP: f32 = 3.0;
const MAIN_IDLE_SIZE: f32 = 22.0;
const MAIN_ACTIVE_SIZE: f32 = 26.5;
const MAIN_COMPACT_IDLE_SIZE: f32 = 19.0;
const MAIN_COMPACT_ACTIVE_SIZE: f32 = 23.0;
const TRANS_IDLE_SIZE: f32 = 13.5;
const TRANS_ACTIVE_SIZE: f32 = 15.0;
const TRANS_COMPACT_IDLE_SIZE: f32 = 12.5;
const TRANS_COMPACT_ACTIVE_SIZE: f32 = 13.5;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth vertical edge fade (`0.0` once a cue's outer edge reaches the
/// viewport top/bottom clip boundary -> `1.0` inside the reading band) so
/// full-bleed lyrics dissolve naturally before a single glyph pixel can be
/// sliced, regardless of multi-line wrapping or translation height.
pub(super) fn lyrics_edge_fade(cue_top_y: f32, cue_height: f32, viewport_h: f32) -> f32 {
    let margin = (viewport_h * 0.16)
        .clamp(56.0, 128.0)
        .min((viewport_h - cue_height).max(1.0) * 0.45);
    let top_clearance = cue_top_y;
    let bottom_clearance = viewport_h - (cue_top_y + cue_height);
    let clearance = top_clearance.min(bottom_clearance);
    smoothstep(clearance / margin)
}

/// Smooth cubic-eased transition animation weight (`0.0..=1.0`) with crisp
/// attack ([`App::LYRIC_CUE_ATTACK_MS`]) and gentle release
/// ([`App::LYRIC_CUE_RELEASE_MS`]) (ADR-0014 `INV-SYNC-05`).
#[cfg(test)]
pub(super) fn cue_animation_weight(cue: &wavora_domain::LyricCue, position_ms: u64) -> f32 {
    let end_ms = cue.end_ms.unwrap_or_else(|| {
        cue.start_ms
            .saturating_add(wavora_domain::LyricsDocument::DEFAULT_CUE_FALLBACK_DURATION_MS)
    });
    cue_animation_weight_for_span(cue.start_ms, end_ms, position_ms)
}

pub(super) fn stream_cue_weight(
    timing: &wavora_domain::LyricTiming,
    position_ms: u64,
    selection: Option<(u64, f32)>,
) -> f32 {
    // A jump skips the outgoing line. Replaying its release would briefly
    // enlarge it, and would leave it highlighted indefinitely while paused.
    if let Some((start, emphasis)) = selection {
        if timing.active_until_ms <= start {
            return 0.0;
        }
        if timing.start_ms == start {
            if position_ms < timing.active_until_ms {
                return emphasis;
            }
            // Very short cues can end during the rise. Never jump to full size.
            return emphasis.min(cue_animation_weight_for_span(
                timing.start_ms,
                timing.end_ms,
                position_ms,
            ));
        }
    }
    let weight = cue_animation_weight_for_span(timing.start_ms, timing.end_ms, position_ms);
    if (timing.start_ms..timing.active_until_ms).contains(&position_ms) {
        weight.max(0.15)
    } else {
        weight
    }
}

fn cue_animation_weight_for_span(start_ms: u64, end_ms: u64, position_ms: u64) -> f32 {
    let attack_ms = App::LYRIC_CUE_ATTACK_MS;
    let release_ms = App::LYRIC_CUE_RELEASE_MS;
    let linear = if position_ms >= start_ms && position_ms < end_ms {
        let elapsed = position_ms - start_ms;
        if elapsed < attack_ms {
            (elapsed as f32 / attack_ms as f32).clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else if position_ms < start_ms {
        0.0
    } else {
        let elapsed = position_ms.saturating_sub(end_ms);
        if elapsed < release_ms {
            1.0 - (elapsed as f32 / release_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    smoothstep(linear)
}

/// Measure common font metrics once per layout, including on a cold open.
fn wrapped_height(
    frame: &Frame,
    size: f32,
    weight_scale: f32,
    max_width: f32,
) -> impl Fn(&str) -> f32 {
    let safe_w = max_width.max(80.0);
    let sample = frame.measure_text("Ag", size);
    let line_h = (sample.height * 1.12).max(size * 1.38);
    let space_w = frame.measure_text(" ", size).width * weight_scale;
    move |value| {
        let mut total_lines = 0usize;

        for paragraph in value.split('\n') {
            let full = frame.measure_text(paragraph, size);
            if full.width * weight_scale <= safe_w {
                total_lines += 1;
                continue;
            }
            let mut lines = 1usize;
            let mut current_w = 0.0_f32;
            for word in paragraph.split_whitespace() {
                let word_w = frame.measure_text(word, size).width * weight_scale;
                if current_w <= 0.0 {
                    if word_w > safe_w {
                        let extra = (word_w / safe_w).ceil().max(1.0) as usize - 1;
                        lines += extra;
                        current_w = word_w % safe_w;
                    } else {
                        current_w = word_w;
                    }
                } else if current_w + space_w + word_w <= safe_w {
                    current_w += space_w + word_w;
                } else {
                    lines += 1;
                    if word_w > safe_w {
                        let extra = (word_w / safe_w).ceil().max(1.0) as usize - 1;
                        lines += extra;
                        current_w = word_w % safe_w;
                    } else {
                        current_w = word_w;
                    }
                }
            }
            total_lines += lines;
        }

        (total_lines.max(1) as f32) * line_h
    }
}

/// Measures a stable, active-sized layout height for a lyric cue using the real
/// text shaper with bold-advance compensation and word-aware wrapping so
/// multi-line lyrics never overlap the next cue.
fn measure_cue_height(
    cue: &wavora_domain::LyricCue,
    main: &impl Fn(&str) -> f32,
    translation: &impl Fn(&str) -> f32,
) -> f32 {
    let mut h = CUE_ROW_PAD_Y * 2.0;
    let mut blocks = 0usize;
    if let Some(original) = cue.original_text() {
        h += main(&original.text);
        blocks += 1;
    }
    for variant in cue.texts.iter().filter(|text| text.kind != "original") {
        if blocks > 0 {
            h += CUE_INNER_GAP;
        }
        h += translation(&variant.text);
        blocks += 1;
    }
    h.max(40.0)
}

/// Renders cue text with Apple Music typography: bold active emphasis, gentle
/// distance-based depth-of-field falloff, soft vertical edge dissolve, and
/// softer past cues (no hover chrome).
#[allow(
    clippy::too_many_arguments,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub(super) fn lyric_cue_texts(
    frame: &mut Frame,
    cue: &wavora_domain::LyricCue,
    width: f32,
    compact: bool,
    weight: f32,
    dist_ratio: f32,
    edge_fade: f32,
    is_past: bool,
) {
    let p = palette();
    let (main_idle, main_active, trans_idle, trans_active) = if compact {
        (
            MAIN_COMPACT_IDLE_SIZE,
            MAIN_COMPACT_ACTIVE_SIZE,
            TRANS_COMPACT_IDLE_SIZE,
            TRANS_COMPACT_ACTIVE_SIZE,
        )
    } else {
        (
            MAIN_IDLE_SIZE,
            MAIN_ACTIVE_SIZE,
            TRANS_IDLE_SIZE,
            TRANS_ACTIVE_SIZE,
        )
    };

    let falloff = 1.0 - dist_ratio * 0.48;
    let base_main_alpha = if is_past { 78.0 } else { 118.0 } * falloff;
    let base_trans_alpha = if is_past { 54.0 } else { 82.0 } * falloff;

    let main_alpha = (base_main_alpha + (255.0 - base_main_alpha) * weight) * edge_fade;
    let trans_alpha = (base_trans_alpha + (192.0 - base_trans_alpha) * weight) * edge_fade;

    let main_size = super::fonts::roles().scale * (main_idle + (main_active - main_idle) * weight);
    let main_weight = 600.0 + 140.0 * weight;

    if let Some(original) = cue.original_text() {
        frame
            .text(&original.text)
            .size(main_size)
            .weight(main_weight)
            .style(p.stage_style(p.stage_ink(main_alpha.clamp(0.0, 255.0) as u8)))
            .wrap(true)
            .max_width(width)
            .show();
    }

    let trans_size =
        super::fonts::roles().scale * (trans_idle + (trans_active - trans_idle) * weight);
    let trans_color = p.stage_ink(trans_alpha.clamp(0.0, 255.0) as u8);

    for text_variant in cue.texts.iter().filter(|text| text.kind != "original") {
        frame
            .text(&text_variant.text)
            .size(trans_size)
            .weight(500.0)
            .style(p.stage_style(trans_color))
            .wrap(true)
            .max_width(width)
            .show();
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn lyrics_selection_rises_on_ui_time_and_settles_without_audio_updates() {
        use wavora_app::{AppConfig, PersistenceStore};
        use wavora_domain::{LyricCue, LyricsDocument};

        let sandbox = tempfile::tempdir().unwrap();
        let mut app = App::new(
            AppConfig::default(),
            PersistenceStore::in_dir(sandbox.path()),
            &[],
            SharedVisualState::default(),
        )
        .unwrap();
        app.set_lyrics(Some(LyricsDocument {
            cues: (1..=3)
                .map(|i| LyricCue {
                    id: i.to_string(),
                    track_id: "main".into(),
                    start_ms: i * 1000,
                    end_ms: Some((i + 1) * 1000),
                    texts: vec![],
                })
                .collect(),
            ..LyricsDocument::default()
        }));
        let (generation, timings) = app.lyric_timings().unwrap();
        let previous = timings[0];
        let target = timings[1];
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut last = 0.0;
        for ms in [0, 45, 90, 135, 180] {
            // Selecting the same cue midway must preserve the original deadline.
            let selected = (ms == 0 || ms == 90).then_some(1);
            let snap = stream_selection(&mut app, generation, selected, false, at(ms));
            assert_eq!(app.position_ms, 2000);
            assert_eq!(stream_cue_weight(&previous, 2000, snap), 0.0);
            let weight = stream_cue_weight(&target, 2000, snap);
            assert!(weight >= last && weight <= 1.0);
            if ms == 90 {
                assert_eq!(weight, 0.75);
            }
            assert_eq!(kit::take_animations_pending(), ms < 180);
            assert!(kit::take_frame_dirty());
            last = weight;
        }
        assert_eq!(last, 1.0);
        assert_eq!(
            stream_selection(&mut app, generation, Some(1), false, at(200)),
            Some((2000, 1.0))
        );
        assert!(!kit::take_animations_pending());
        assert_eq!(
            stream_selection(&mut app, generation, Some(2), false, at(210)),
            Some((3000, 0.0))
        );
        assert!(kit::take_animations_pending());
        assert_eq!(
            stream_selection(&mut app, generation, Some(0), true, at(230)),
            Some((1000, 1.0))
        );
        assert!(!kit::take_animations_pending());
        app.seek_to_ms(0);
        assert_eq!(
            stream_selection(&mut app, generation, None, false, at(240)),
            None
        );
    }

    #[test]
    fn lyrics_layout_reuses_measurements_and_invalidates_on_metric_changes() {
        let key = LayoutKey {
            generation: 0,
            context: 0,
            language: Language::English,
            width: 500.0,
            compact: false,
            family: optics_ui::FontFamily::Sans,
            font_scale: 1.0,
            display_scale: 1.0,
        };
        let measure = || (vec![40., 60., 80., 40.], Vec::new());
        let layout = CueLayout::cached(key, measure);
        let hit = CueLayout::cached(key, || panic!("unexpected remeasurement"));
        assert!(Rc::ptr_eq(&layout, &hit));
        assert_eq!(layout.visible(45., 180.), 1..3);
        assert_eq!(layout.visible(-80., -20.), 0..0);
        assert_eq!(layout.nearest(45.), 0);
        assert_eq!(layout.nearest(46.), 1);
        assert_eq!(layout.nearest(250.), 3);
        for changed in [
            LayoutKey {
                generation: 1,
                ..key
            },
            LayoutKey { width: 510., ..key },
            LayoutKey {
                compact: true,
                ..key
            },
            LayoutKey {
                font_scale: 1.2,
                ..key
            },
            LayoutKey {
                display_scale: 2.,
                ..key
            },
            LayoutKey {
                family: optics_ui::FontFamily::Serif,
                ..key
            },
            LayoutKey { context: 1, ..key },
        ] {
            let original = CueLayout::cached(key, measure);
            assert!(!Rc::ptr_eq(&original, &CueLayout::cached(changed, measure)));
        }
    }
}

#[cfg(test)]
mod behind_glass_tests {
    use super::*;
    use wavora_visuals::vfx::{AiryDeckConfig, DockDeckConfig, ResolvedSlot};

    #[test]
    fn nocturne_glass_overlay_custom_lyrics_dock_needs_no_behind_glass_capture() {
        let pres = ResolvedPresentation {
            layout: PresentationLayout::Overlay,
            deck: ResolvedSlot {
                style: DeckStyle::Dock(DockDeckConfig::default()),
                placement: None,
            },
            lyrics: ResolvedSlot {
                style: LyricsStyle::Custom,
                placement: None,
            },
        };
        assert!(!presentation_has_behind_glass_ui(1280.0, pres, true, true));
    }

    #[test]
    fn overlay_with_scroll_lyrics_needs_behind_glass_capture_only_when_lyrics_present() {
        let pres = ResolvedPresentation {
            layout: PresentationLayout::Overlay,
            deck: ResolvedSlot {
                style: DeckStyle::Dock(DockDeckConfig::default()),
                placement: None,
            },
            lyrics: ResolvedSlot {
                style: LyricsStyle::Scroll,
                placement: None,
            },
        };
        assert!(presentation_has_behind_glass_ui(1280.0, pres, true, true));
        assert!(!presentation_has_behind_glass_ui(1280.0, pres, false, true));
    }

    #[test]
    fn split_without_native_content_skips_capture() {
        let pres = ResolvedPresentation {
            layout: PresentationLayout::Split,
            deck: ResolvedSlot {
                style: DeckStyle::Hidden,
                placement: None,
            },
            lyrics: ResolvedSlot {
                style: LyricsStyle::Scroll,
                placement: None,
            },
        };
        assert!(!presentation_has_behind_glass_ui(1280.0, pres, false, true));
        assert!(presentation_has_behind_glass_ui(1280.0, pres, true, true));
    }

    #[test]
    fn split_airy_deck_needs_behind_glass_capture() {
        let pres = ResolvedPresentation {
            layout: PresentationLayout::Split,
            deck: ResolvedSlot {
                style: DeckStyle::Airy(AiryDeckConfig::default()),
                placement: None,
            },
            lyrics: ResolvedSlot {
                style: LyricsStyle::Scroll,
                placement: None,
            },
        };
        assert!(presentation_has_behind_glass_ui(1280.0, pres, false, true));
    }
}
