//! Wavora's component kit.
//!
//! Every screen is composed from these pieces so spacing, radii, colour roles
//! and interaction feedback are decided once. Components take presentation
//! data and return interaction results; none of them reads `App`.

use super::compose::with_theme;
use super::icons::{Glyph, Icons};
use super::style::palette;
use crate::artwork::ArtworkTexture;
use crate::ui_widgets::tokens::{collection, control, icon, radius, space, type_scale};
use portico_app::ui::IconId;
use portico_app::ui::motion::{Spring, SpringParams};
use portico_app::ui::{
    Align, Band, Color, Frame, Insets, LayoutOpts, PlaceMode, PlaceOpts, Rect, Response,
    SliderOpts, Style, TextBuf,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(450);
const TOOLTIP_WARM_WINDOW: Duration = Duration::from_millis(300);
const TOOLTIP_GAP: f32 = 6.0;
const TOOLTIP_ID: &str = "##wavora-tooltip";

thread_local! {
    static UI_ANIMATIONS_PENDING: Cell<bool> = const { Cell::new(false) };
    pub(crate) static SLIDER_FOCUSED: Cell<bool> = const { Cell::new(false) };
    static UI_FRAME_DIRTY: Cell<bool> = const { Cell::new(false) };
    static INDICATOR_SPRINGS: RefCell<HashMap<String, IndicatorSpring>> =
        RefCell::new(HashMap::new());
    /// Damped visual positions for hardware-fader sliders, giving weighted
    /// tactile travel when dragging, stepping, resetting, or switching presets.
    static FADER_VISUAL_STATE: RefCell<HashMap<String, (f32, Instant)>> =
        RefCell::new(HashMap::new());
    static FOCUSED_INPUT_ID: RefCell<Option<String>> = const { RefCell::new(None) };
    static SEARCH_FOCUS_REQUESTED: Cell<bool> = const { Cell::new(false) };
    static TOOLTIP_STATE: RefCell<TooltipState> = RefCell::new(TooltipState::default());
}

/// Native Optics slider knob extent (`14.0 px` in `portico-ui`), matched 1:1 by
/// our hardware fader caps so pointer drag tracks the cap with zero parallax.
pub(super) const FADER_CAP_TRAVEL_EXTENT: f32 = 14.0;

/// Configuration for the default app-level hardware-fader sliders
/// ([`slider`] and [`vertical_slider`]).
#[derive(Clone, Copy, Debug)]
pub struct FaderOpts {
    /// Quantization step for keyboard navigation (and pointer drag when
    /// `neutral` is `None`; `0.0` = continuous).
    pub step: f32,
    /// Optional neutral/center datum inside `(min, max)`. When set, the slider
    /// paints a center datum notch, fills bipolarly outward from `neutral`,
    /// and applies a subtle magnetic center detent on pointer drag. When
    /// `None`, the slider fills unipolarly from `min` to the cap.
    pub neutral: Option<f32>,
    /// Whether the current value differs from its default (lights up the
    /// etched cap hairline in `accent_ink`).
    pub active_value: bool,
    /// Whether the control is enabled (dims fill and cap indicator when false).
    pub enabled: bool,
    /// Opaque parent surface color masking Optics' default slider skin.
    pub backdrop: Color,
}

impl FaderOpts {
    /// Unipolar default fader sitting on `backdrop`.
    #[must_use]
    pub const fn unipolar(backdrop: Color) -> Self {
        Self {
            step: 0.0,
            neutral: None,
            active_value: false,
            enabled: true,
            backdrop,
        }
    }
}

/// Applies a center magnetic detent around `neutral`, smoothly remapping the
/// remaining travel on either side so exiting the detent never jumps, then
/// quantizing to `step`.
pub(super) fn apply_magnetic_detent(
    raw: f32,
    neutral: f32,
    min: f32,
    max: f32,
    step: f32,
    detent_radius: f32,
) -> f32 {
    let clamped = raw.clamp(min, max);
    if (clamped - neutral).abs() <= detent_radius {
        return neutral;
    }
    let remapped = if clamped > neutral {
        let edge = neutral + detent_radius;
        let span = (max - edge).max(f32::EPSILON);
        let t = ((clamped - edge) / span).clamp(0.0, 1.0);
        neutral + t * (max - neutral)
    } else {
        let edge = neutral - detent_radius;
        let span = (edge - min).max(f32::EPSILON);
        let t = ((edge - clamped) / span).clamp(0.0, 1.0);
        neutral - t * (neutral - min)
    };
    if step > 0.0 {
        let quantized = neutral + ((remapped - neutral) / step).round() * step;
        quantized.clamp(min, max)
    } else {
        remapped.clamp(min, max)
    }
}

pub(super) fn detent_radius_for_span(span: f32) -> f32 {
    // ~0.85 dB around 0 dB for [-12, +12], ~0.07 around 1.0 for [0.0, 2.0].
    (span * 0.035).max(0.0)
}

/// Direct manipulation lands on the audible detent immediately. Preset
/// changes still ease toward their targets.
pub(super) fn step_fader_visual(key: &str, target: f32, span: f32, direct: bool) -> (f32, bool) {
    let now = Instant::now();
    let eps = (span * 0.0015).max(0.001);
    FADER_VISUAL_STATE.with_borrow_mut(|map| {
        if let Some((visual, last)) = map.get_mut(key) {
            let dt = now
                .saturating_duration_since(*last)
                .as_secs_f32()
                .clamp(1.0 / 240.0, 0.05);
            *last = now;
            let prev = *visual;
            if !direct {
                let rate = 1.0 - (-dt * 28.0).exp();
                *visual += (target - *visual) * rate;
            }
            if direct || (target - *visual).abs() <= eps {
                *visual = target;
                if (prev - target).abs() > f32::EPSILON {
                    mark_frame_dirty();
                }
                (*visual, false)
            } else {
                mark_animation_pending();
                (*visual, true)
            }
        } else {
            map.insert(key.to_owned(), (target, now));
            (target, false)
        }
    })
}

/// Peeks the current damped visual value for `key` without advancing time.
pub(super) fn peek_fader_visual(key: &str, fallback: f32) -> f32 {
    FADER_VISUAL_STATE.with_borrow(|map| map.get(key).map_or(fallback, |(visual, _)| *visual))
}

/// Applies keyboard slider adjustments while preserving `Home`/`End` endpoint
/// jumps and stepping cleanly by `step` for arrow keys without getting trapped
/// inside the pointer magnetic detent.
pub(super) fn quantize_keyboard_slider(
    raw: f32,
    prev: f32,
    neutral: f32,
    min: f32,
    max: f32,
    step: f32,
) -> f32 {
    if step <= 0.0 {
        return raw.clamp(min, max);
    }
    let jump = (raw - prev).abs();
    if (raw - min).abs() <= 0.001 && jump > step * 2.5 {
        return min;
    }
    if (raw - max).abs() <= 0.001 && jump > step * 2.5 {
        return max;
    }
    let dir = (raw - prev).signum();
    let next = prev + dir * step;
    (neutral + ((next - neutral) / step).round() * step).clamp(min, max)
}

#[derive(Clone, Debug, PartialEq)]
struct TooltipTarget {
    id: String,
    label: String,
    rect: Rect,
}

#[derive(Debug, PartialEq)]
enum TooltipDecision {
    Show(TooltipTarget),
    Wait(Duration),
    Hide,
}

#[derive(Default)]
struct TooltipState {
    candidate: Option<TooltipTarget>,
    active_id: Option<String>,
    hover_since: Option<Instant>,
    dismissed_id: Option<String>,
    shown: bool,
    last_shown_at: Option<Instant>,
    scheduled_deadline: Option<Instant>,
}

impl TooltipState {
    fn begin_frame(&mut self) {
        self.candidate = None;
    }

    fn record(&mut self, id: &str, label: &str, rect: Rect, hovered: bool, clicked: bool) {
        if label.trim().is_empty() {
            return;
        }
        if clicked {
            self.dismissed_id = Some(id.to_owned());
            if self.active_id.as_deref() == Some(id) {
                self.active_id = None;
                self.hover_since = None;
                self.shown = false;
                self.scheduled_deadline = None;
            }
        }
        if hovered && rect.w > 0.0 && rect.h > 0.0 {
            self.candidate = Some(TooltipTarget {
                id: id.to_owned(),
                label: label.to_owned(),
                rect,
            });
        }
    }

    fn resolve(&mut self, now: Instant, overlay_open: bool) -> TooltipDecision {
        let Some(target) = self.candidate.take() else {
            if self.shown {
                self.last_shown_at = Some(now);
            }
            self.shown = false;
            self.active_id = None;
            self.hover_since = None;
            self.dismissed_id = None;
            self.scheduled_deadline = None;
            return TooltipDecision::Hide;
        };

        if overlay_open {
            if self.shown {
                self.last_shown_at = Some(now);
            }
            self.shown = false;
            self.active_id = None;
            self.hover_since = None;
            self.scheduled_deadline = None;
            return TooltipDecision::Hide;
        }

        if self.dismissed_id.as_deref() == Some(target.id.as_str()) {
            self.shown = false;
            return TooltipDecision::Hide;
        }
        self.dismissed_id = None;

        if self.active_id.as_deref() != Some(target.id.as_str()) {
            let warm = self.shown
                || self
                    .last_shown_at
                    .is_some_and(|t| now.saturating_duration_since(t) <= TOOLTIP_WARM_WINDOW);
            self.active_id = Some(target.id.clone());
            self.hover_since = Some(if warm {
                now.checked_sub(TOOLTIP_SHOW_DELAY).unwrap_or(now)
            } else {
                now
            });
            self.scheduled_deadline = None;
        }

        let elapsed = now.saturating_duration_since(self.hover_since.unwrap_or(now));
        if elapsed >= TOOLTIP_SHOW_DELAY {
            self.shown = true;
            self.last_shown_at = Some(now);
            self.scheduled_deadline = None;
            TooltipDecision::Show(target)
        } else {
            self.shown = false;
            TooltipDecision::Wait(TOOLTIP_SHOW_DELAY.saturating_sub(elapsed))
        }
    }
}

#[cfg(not(test))]
fn schedule_tooltip_wakeup(deadline: Instant) {
    use std::sync::{Condvar, Mutex, OnceLock};

    static WAKEUP: OnceLock<(Mutex<Option<Instant>>, Condvar)> = OnceLock::new();
    let pair = WAKEUP.get_or_init(|| {
        let state = (Mutex::new(None::<Instant>), Condvar::new());
        let _ = std::thread::Builder::new()
            .name("wavora-tooltip-timer".into())
            .spawn(|| {
                let (lock, cvar) = WAKEUP.wait();
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                loop {
                    let Some(target) = *guard else {
                        guard = cvar
                            .wait(guard)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        continue;
                    };
                    let now = Instant::now();
                    if now >= target {
                        *guard = None;
                        drop(guard);
                        portico_app::Application::request_frame();
                        guard = lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                    } else {
                        let (next, _) = cvar
                            .wait_timeout(guard, target.saturating_duration_since(now))
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard = next;
                    }
                }
            });
        state
    });
    let (lock, cvar) = pair;
    if let Ok(mut guard) = lock.lock() {
        *guard = Some(deadline);
        cvar.notify_one();
    }
}

#[cfg(test)]
fn schedule_tooltip_wakeup(_deadline: Instant) {}

/// Reset per-frame tooltip candidate tracking. Call once at the start of `ui::build`.
pub fn begin_tooltip_frame() {
    TOOLTIP_STATE.with_borrow_mut(TooltipState::begin_frame);
}

/// Immediately hide and clear any active or pending hover tooltip (e.g. while
/// a full-window curtain overlay is actively sliding).
pub fn dismiss_tooltip() {
    TOOLTIP_STATE.with_borrow_mut(|state| {
        state.candidate = None;
        state.active_id = None;
        state.hover_since = None;
        state.shown = false;
        state.scheduled_deadline = None;
    });
}

/// Register a hover tooltip for an interactive control.
pub fn track_tooltip(id: &str, label: &str, rect: Rect, hovered: bool, clicked: bool) {
    TOOLTIP_STATE.with_borrow_mut(|state| state.record(id, label, rect, hovered, clicked));
}

/// Compute the anchored placement rectangle for a tooltip.
///
/// Expands the anchor vertically by [`TOOLTIP_GAP`] on both sides so Optics'
/// `PlaceMode::Anchored` keeps clean breathing room whether the tooltip lands
/// below or flips above. When the anchor sits near the bottom edge of the
/// viewport (such as the player bar), extends the bottom edge to the viewport
/// limit so Optics flips the tooltip cleanly *above* the control instead of
/// crowding the window edge.
fn tooltip_anchor_rect(target: Rect, tooltip_height: f32, viewport_height: f32) -> Rect {
    const BOTTOM_CLEARANCE: f32 = 20.0;
    let top = (target.y - TOOLTIP_GAP).max(0.0);
    let default_height = target.h + TOOLTIP_GAP * 2.0;
    let below_bottom = target.y + target.h + TOOLTIP_GAP + tooltip_height + BOTTOM_CLEARANCE;
    let prefers_above =
        viewport_height > 0.0 && below_bottom > viewport_height && top >= tooltip_height;
    let height = if prefers_above {
        (viewport_height - top).max(default_height)
    } else {
        default_height
    };
    Rect {
        x: target.x,
        y: top,
        w: target.w,
        h: height,
    }
}

/// Paint the active delayed tooltip in Optics `Band::Tooltip`, anchored to the
/// hovered control with automatic edge flipping and viewport clamping.
pub fn render_tooltip(frame: &mut Frame, viewport_height: f32) {
    let now = Instant::now();
    let overlay_open = frame.has_open_overlay();
    let decision = TOOLTIP_STATE.with_borrow_mut(|state| {
        let decision = state.resolve(now, overlay_open);
        if let TooltipDecision::Wait(remaining) = decision {
            let deadline = now + remaining;
            if state
                .scheduled_deadline
                .is_none_or(|prev| prev != deadline && deadline < prev)
            {
                state.scheduled_deadline = Some(deadline);
                schedule_tooltip_wakeup(deadline);
            }
        }
        decision
    });

    if let TooltipDecision::Show(target) = decision {
        let p = palette();
        let pad_x = space::SM;
        let pad_y = 5.0;
        let measured = frame.measure_text(&target.label, type_scale::CAPTION);
        let text_width = measured.width.ceil();
        let tooltip_height = measured.height.ceil() + pad_y * 2.0;
        let anchor_rect = tooltip_anchor_rect(target.rect, tooltip_height, viewport_height);
        frame.place(
            TOOLTIP_ID,
            &PlaceOpts {
                band: Band::Tooltip,
                mode: PlaceMode::Anchored,
                anchor_align: Align::Center,
                rect: anchor_rect,
                transient: false,
                interactive: false,
                layout: LayoutOpts {
                    width: text_width + pad_x * 2.0 + 2.0,
                    padding: Insets::xy(pad_x, pad_y),
                    align: Align::Center,
                    cross: Align::Center,
                    bg: p.surface_raised,
                    corner_radii: radius::SM.into(),
                    shadow: p.elevation_tooltip(),
                    ..LayoutOpts::default()
                },
                ..PlaceOpts::default()
            },
            |frame| {
                frame
                    .text(&target.label)
                    .size(type_scale::CAPTION)
                    .weight(500.0)
                    .color(p.text)
                    .show();
            },
        );
    }
}

/// Whether the input field `id` held keyboard focus on the previous frame.
#[must_use]
pub fn is_input_focused(id: &str) -> bool {
    FOCUSED_INPUT_ID.with_borrow(|slot| slot.as_deref() == Some(id))
}

/// Record whether the input field `id` holds keyboard focus this frame.
pub fn track_input_focus(id: &str, focused: bool) {
    let changed = FOCUSED_INPUT_ID.with_borrow_mut(|slot| {
        if focused {
            if slot.as_deref() == Some(id) {
                false
            } else {
                *slot = Some(id.to_owned());
                true
            }
        } else if slot.as_deref() == Some(id) {
            *slot = None;
            true
        } else {
            false
        }
    });
    if changed {
        mark_animation_pending();
    }
}

/// Ask the library search field to acquire keyboard focus on the next frame.
pub fn request_search_focus() {
    SEARCH_FOCUS_REQUESTED.set(true);
    mark_animation_pending();
}

/// Consume a pending search-focus request.
#[must_use]
pub fn take_search_focus_request() -> bool {
    SEARCH_FOCUS_REQUESTED.replace(false)
}

/// Release keyboard focus from whichever widget currently holds it.
#[allow(unsafe_code)]
pub fn clear_focus(frame: &mut Frame) {
    // SAFETY: `as_raw()` is live inside this frame; 0 is the documented "no widget" id.
    unsafe { portico_app::ui::sys::portico_ui_set_focus(frame.as_raw(), 0) };
    mark_animation_pending();
}

/// Returns whether any UI-owned animation needs another frame, and resets the
/// per-frame latch for the next build.
#[must_use]
pub fn take_animations_pending() -> bool {
    UI_ANIMATIONS_PENDING.replace(false)
}

/// Returns whether any UI-owned surface produced visible pixel changes on this
/// frame (including final settling frames or rebuilt `DisplayList` viewports),
/// and resets the per-frame latch for the next build.
#[must_use]
pub fn take_frame_dirty() -> bool {
    UI_FRAME_DIRTY.replace(false)
}

pub(super) fn mark_animation_pending() {
    UI_ANIMATIONS_PENDING.set(true);
    UI_FRAME_DIRTY.set(true);
}

pub(super) fn mark_frame_dirty() {
    UI_FRAME_DIRTY.set(true);
}

#[derive(Clone, Copy, Debug)]
struct IndicatorSpring {
    left: Spring,
    right: Spring,
    initialized: bool,
    resting: bool,
    last_selected: usize,
    moving_right: bool,
    last_tick: Instant,
}

impl IndicatorSpring {
    /// Leading edge launches briskly with subtle inertial overshoot; trailing
    /// edge carries slightly heavier inertia so the underline stretches
    /// elastically in flight and settles cleanly onto the target tab.
    const LEADING: SpringParams = SpringParams::new(560.0, 0.68);
    const TRAILING: SpringParams = SpringParams::new(340.0, 0.76);
    const VALUE_EPS: f32 = 0.25;
    const VEL_EPS: f32 = 2.0;

    fn new(now: Instant) -> Self {
        Self {
            left: Spring::new(0.0),
            right: Spring::new(0.0),
            initialized: false,
            resting: true,
            last_selected: 0,
            moving_right: true,
            last_tick: now,
        }
    }

    /// Advance the dual-spring indicator toward `[target_left, target_right]`.
    /// Returns `(left, right, still_animating)`.
    fn update(
        &mut self,
        selected: usize,
        target_left: f32,
        target_right: f32,
        now: Instant,
    ) -> (f32, f32, bool) {
        if !self.initialized {
            self.left.snap_to(target_left);
            self.right.snap_to(target_right);
            self.initialized = true;
            self.resting = true;
            self.last_selected = selected;
            self.last_tick = now;
            return (target_left, target_right, false);
        }

        if selected != self.last_selected {
            let current_center = f32::midpoint(self.left.value, self.right.value);
            let target_center = f32::midpoint(target_left, target_right);
            self.moving_right = target_center >= current_center;
            self.last_selected = selected;
            self.resting = false;
        } else if self.resting {
            // Track layout resizes or locale label changes immediately while
            // resting on the same segment instead of wobbling.
            self.left.snap_to(target_left);
            self.right.snap_to(target_right);
            self.last_tick = now;
            return (target_left, target_right, false);
        }

        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f32()
            .min(0.05);
        self.last_tick = now;

        let (left_params, right_params) = if self.moving_right {
            (Self::TRAILING, Self::LEADING)
        } else {
            (Self::LEADING, Self::TRAILING)
        };

        if dt > 0.0 {
            self.left
                .advance_substep(target_left, left_params, dt, 1.0 / 120.0, false);
            self.right
                .advance_substep(target_right, right_params, dt, 1.0 / 120.0, false);
        }

        let settled = self
            .left
            .settled(target_left, Self::VALUE_EPS, Self::VEL_EPS)
            && self
                .right
                .settled(target_right, Self::VALUE_EPS, Self::VEL_EPS);
        if settled {
            self.left.snap_to(target_left);
            self.right.snap_to(target_right);
            self.resting = true;
        }
        (self.left.value, self.right.value, !settled)
    }
}

/// Run `body` with the foreground set to `color` (icons and text inherit it).
pub fn tinted<R>(frame: &mut Frame, color: Color, body: impl FnOnce(&mut Frame) -> R) -> R {
    let theme = frame.theme().with_fg(color);
    with_theme(frame, theme, body)
}

/// A glyph drawn in `color`.
pub fn glyph(frame: &mut Frame, id: IconId, size: f32, color: Color) {
    tinted(frame, color, |frame| frame.icon(id, size));
}

/// Text in a given role colour.
pub fn text(frame: &mut Frame, value: &str, size: f32, color: Color) {
    frame.text(value).size(size).color(color).show();
}

/// Single-line text that ellipsizes inside its box.
pub fn text_clip(frame: &mut Frame, value: &str, size: f32, color: Color) {
    frame.text(value).size(size).color(color).ellipsis().show();
}

/// Bold single-line text that ellipsizes.
pub fn text_strong(frame: &mut Frame, value: &str, size: f32, color: Color) {
    frame
        .text(value)
        .size(size)
        .weight(600.0)
        .color(color)
        .ellipsis()
        .show();
}

/// Push the remaining main-axis space before the next child.
pub fn fill(frame: &mut Frame) {
    frame.flex(1.0);
    frame.spacer(0.0);
}

/// Keep the scrollbar at the panel edge and reveal bottom space at the end.
pub(super) const COLLECTION_SCROLL_INSETS: Insets = Insets {
    right: super::CONTENT_PAD,
    bottom: super::CONTENT_PAD,
    ..Insets::ZERO
};

/// One row for page actions. Navigation already names each collection.
pub fn toolbar<R>(frame: &mut Frame, body: impl FnOnce(&mut Frame) -> R) -> R {
    frame
        .row()
        .height(control::SM)
        .gap(space::SM)
        .padding(Insets {
            right: super::CONTENT_PAD,
            ..Insets::ZERO
        })
        .items_center()
        .show(body)
        .1
}

pub fn back_navigation(frame: &mut Frame, icons: &Icons, label: &str) -> Response {
    toolbar(frame, |frame| {
        let p = palette();
        let motion = frame.motion("page-back");
        let (bg, _) = button_style(p, Tone::Ghost, motion);
        let fg = muted_ink_motion(p.text_secondary, p, motion);
        render_small_button(
            frame,
            "page-back",
            label,
            Some(icons.get(Glyph::ChevronLeft)),
            true,
            bg,
            fg,
        )
    })
}

/// Align toolbar text with the first table cell or cover, keeping the search
/// field free to occupy the full row when the summary is hidden.
pub fn toolbar_leading(frame: &mut Frame, body: impl FnOnce(&mut Frame)) {
    frame
        .row()
        .flex(1.0)
        .padding(Insets {
            left: collection::INSET,
            ..Insets::ZERO
        })
        .items_center()
        .show(body);
}

/// Emphasize the visible count while keeping units and catalog metadata secondary.
pub fn collection_summary(
    frame: &mut Frame,
    width: f32,
    count: usize,
    label: &str,
    extra: Option<&str>,
) {
    let p = palette();
    let number = count.to_string();
    let number_width = frame.measure_text(&number, type_scale::TITLE).width.ceil();
    let remaining = width - number_width - space::XS;
    if remaining < frame.measure_text(label, type_scale::LABEL).width {
        frame
            .text(&format!("{number} {label}"))
            .size(type_scale::LABEL)
            .weight(600.0)
            .color(p.text)
            .flex(1.0)
            .ellipsis()
            .show();
        return;
    }
    let detail = extra
        .map(|extra| format!("{label}  ·  {extra}"))
        .filter(|full| frame.measure_text(full, type_scale::LABEL).width <= remaining);
    frame
        .row()
        .flex(1.0)
        .gap(space::XS)
        .items_center()
        .show(|frame| {
            frame
                .text(&number)
                .size(type_scale::TITLE)
                .weight(700.0)
                .color(p.text)
                .show();
            frame
                .text(detail.as_deref().unwrap_or(label))
                .size(type_scale::LABEL)
                .color(p.text_secondary)
                .flex(1.0)
                .ellipsis()
                .show();
        });
}

/// A section heading with an optional trailing link-style action. Returns
/// whether the action was clicked.
pub fn section_header(frame: &mut Frame, id: &str, title: &str, action: Option<&str>) -> bool {
    let p = palette();
    let mut clicked = false;
    frame
        .row()
        .height(control::SM)
        .padding(Insets {
            left: collection::INSET,
            ..Insets::ZERO
        })
        .gap(space::SM)
        .items_center()
        .show(|frame| {
            frame
                .text(title)
                .size(type_scale::TITLE)
                .weight(650.0)
                .color(p.text)
                .show();
            fill(frame);
            if let Some(action) = action {
                let motion = frame.motion(id);
                let fg = muted_ink_motion(p.text_secondary, p, motion);
                let (response, ()) = frame
                    .row()
                    .id_label(id, action)
                    .height(28.0)
                    .padding_xy(space::SM, 0.0)
                    .items_center()
                    .bg(Color::TRANSPARENT)
                    .show(|frame| {
                        text(frame, action, type_scale::LABEL, fg);
                    });
                clicked = response.clicked;
            }
        });
    clicked
}

/// Visual weight of a button or [`icon_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Frameless icon button (transparent across rest, hover, and press);
    /// text buttons use a hover/press wash.
    Ghost,
    /// Frameless active glyph/label: transparent across rest, hover, and press,
    /// shifting foreground from `accent_ink` to `accent_ink_hover` on hover and
    /// `accent` on press.
    Accent,
    /// Toggled on: accent tint and accent ink.
    Active,
    /// Destructive action requiring confirmation.
    Danger,
    /// Primary action: solid accent fill.
    Primary,
    /// Resting well (sunken surface).
    Filled,
}

fn muted_ink_motion(
    rest: Color,
    p: crate::ui_widgets::Palette,
    motion: portico_app::ui::NodeMotion,
) -> Color {
    rest.lerp(p.text, motion.hover_t)
        .lerp(p.text_secondary, motion.active_t * 0.25)
}

fn accent_ink_motion(p: crate::ui_widgets::Palette, motion: portico_app::ui::NodeMotion) -> Color {
    p.accent_ink
        .lerp(p.accent_ink_hover, motion.hover_t)
        .lerp(p.accent, motion.active_t * 0.30)
}

fn icon_button_style(
    p: crate::ui_widgets::Palette,
    tone: Tone,
    motion: portico_app::ui::NodeMotion,
) -> (Color, Color, f32) {
    match tone {
        Tone::Danger => {
            let (bg, fg) = button_style(p, tone, motion);
            (bg, fg, radius::MD)
        }
        Tone::Ghost => (
            Color::TRANSPARENT,
            muted_ink_motion(p.text_secondary, p, motion),
            radius::MD,
        ),
        Tone::Accent => (Color::TRANSPARENT, accent_ink_motion(p, motion), radius::MD),
        Tone::Active => {
            let bg = p.selected_fill(motion.hover_t, motion.active_t);
            let fg = p.accent_ink.lerp(p.accent_ink_hover, motion.hover_t);
            (bg, fg, radius::MD)
        }
        Tone::Primary => {
            let bg = p.primary_fill(motion.hover_t, motion.active_t);
            (bg, p.on_accent, radius::PILL)
        }
        Tone::Filled => {
            let bg = p
                .surface_control
                .lerp(p.surface_selected, motion.hover_t)
                .lerp(p.pressed, motion.active_t * 0.45);
            (bg, p.text, radius::MD)
        }
    }
}

fn frameless_icon_button_fg(
    p: crate::ui_widgets::Palette,
    active: bool,
    motion: portico_app::ui::NodeMotion,
) -> Color {
    if active {
        accent_ink_motion(p, motion)
    } else {
        muted_ink_motion(p.text_tertiary, p, motion)
    }
}

fn button_style(
    p: crate::ui_widgets::Palette,
    tone: Tone,
    motion: portico_app::ui::NodeMotion,
) -> (Color, Color) {
    match tone {
        Tone::Danger => (
            p.surface_control.lerp(
                p.danger,
                0.12 + motion.hover_t * 0.10 + motion.active_t * 0.06,
            ),
            p.danger,
        ),
        Tone::Ghost => {
            let bg = Color::TRANSPARENT
                .lerp(p.hover, motion.hover_t)
                .lerp(p.pressed, motion.active_t);
            (bg, p.text)
        }
        Tone::Accent => (Color::TRANSPARENT, accent_ink_motion(p, motion)),
        Tone::Active => {
            let bg = p.selected_fill(motion.hover_t, motion.active_t);
            let fg = p.accent_ink.lerp(p.accent_ink_hover, motion.hover_t);
            (bg, fg)
        }
        Tone::Primary => {
            let bg = p.primary_fill(motion.hover_t, motion.active_t);
            (bg, p.on_accent)
        }
        Tone::Filled => {
            let bg = p
                .surface_control
                .lerp(p.surface_selected, motion.hover_t)
                .lerp(p.pressed, motion.active_t * 0.45);
            (bg, p.text)
        }
    }
}

fn render_icon_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: IconId,
    box_size: f32,
    glyph_size: f32,
    bg: Color,
    fg: Color,
    round: f32,
    motion: portico_app::ui::NodeMotion,
) -> Response {
    let drawn_glyph = glyph_size * (1.0 - 0.06 * motion.active_t);
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .width(box_size)
        .height(box_size)
        .items_center()
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(round.min(box_size * 0.5))
        .show(|frame| {
            fill(frame);
            glyph(frame, icon_id, drawn_glyph, fg);
            fill(frame);
        });
    track_tooltip(id, label, response.rect, response.hovered, response.clicked);
    response
}

/// A square or circular icon button.
pub fn icon_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: IconId,
    box_size: f32,
    glyph_size: f32,
    tone: Tone,
) -> Response {
    let motion = frame.motion(id);
    let (bg, fg, round) = icon_button_style(palette(), tone, motion);
    render_icon_button(
        frame, id, label, icon_id, box_size, glyph_size, bg, fg, round, motion,
    )
}

/// A quiet frameless icon button: no background fill on hover or press; instead
/// the glyph shifts smoothly from `text_tertiary` to `text`, or `accent_ink` ->
/// `accent_ink_hover` when `active`.
pub fn frameless_icon_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: IconId,
    box_size: f32,
    glyph_size: f32,
    active: bool,
) -> Response {
    let motion = frame.motion(id);
    let fg = frameless_icon_button_fg(palette(), active, motion);
    render_icon_button(
        frame,
        id,
        label,
        icon_id,
        box_size,
        glyph_size,
        Color::TRANSPARENT,
        fg,
        0.0,
        motion,
    )
}

/// A text button with an optional leading glyph.
///
/// Sizes to its intrinsic content width on the horizontal axis. When placed
/// inside a stretched `column()`, wrap it in a `frame.row()` (or use a
/// non-stretching cross alignment) so it does not expand to the full column
/// width.
pub fn button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    tone: Tone,
) -> Response {
    button_with_min_width(frame, id, label, leading, tone, 0.0)
}

/// Reserve space for changing labels so adjacent actions stay put.
pub fn button_with_min_width(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    tone: Tone,
    min_width: f32,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let (bg, fg) = button_style(p, tone, motion);
    let mut row = frame.row().id_label(id, label);
    if min_width > 0.0 {
        row = row.min_width(min_width).align(Align::Center);
    }
    let (response, ()) = row
        .height(36.0)
        .gap(space::SM)
        .padding_xy(space::LG, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            if let Some(leading) = leading {
                glyph(frame, leading, icon::SM, fg);
            }
            frame
                .text(label)
                .size(type_scale::LABEL)
                .weight(600.0)
                .color(fg)
                .show();
        });
    response
}

/// A compact labelled pill button (`control::SM` height) suited for card-header
/// actions and settings rows where full-size `button()` chrome would feel heavy.
pub fn button_sm(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    tone: Tone,
) -> Response {
    button_sm_enabled(frame, id, label, leading, tone, true)
}

pub fn button_sm_enabled(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    tone: Tone,
    enabled: bool,
) -> Response {
    let p = palette();
    let (bg, fg) = if enabled {
        button_style(p, tone, frame.motion(id))
    } else {
        (p.surface_control, p.text_tertiary)
    };
    render_small_button(frame, id, label, leading, enabled, bg, fg)
}

fn render_small_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    enabled: bool,
    bg: Color,
    fg: Color,
) -> Response {
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .disabled(!enabled)
        .height(control::SM)
        .gap(space::SM)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            if let Some(leading) = leading {
                glyph(frame, leading, icon::SM, fg);
            }
            frame
                .text(label)
                .size(type_scale::LABEL)
                .weight(600.0)
                .color(fg)
                .show();
        });
    response
}

/// A micro labelled pill button (`control::XS` height) for inline utility
/// actions such as per-parameter resets inside popovers and inspector panels.
pub fn button_xs(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<IconId>,
    tone: Tone,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let (bg, fg) = button_style(p, tone, motion);
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .height(control::XS)
        .gap(space::XS)
        .padding_xy(space::SM, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            if let Some(leading) = leading {
                glyph(frame, leading, icon::XS, fg);
            }
            frame
                .text(label)
                .size(type_scale::MICRO)
                .weight(600.0)
                .color(fg)
                .show();
        });
    response
}

pub fn search_field(
    frame: &mut Frame,
    id: &str,
    buf: &mut TextBuf,
    placeholder: &str,
    clear_label: &str,
    icons: &Icons,
    width: f32,
) -> Response {
    text_field(
        frame,
        id,
        buf,
        placeholder,
        clear_label,
        icons,
        Glyph::Search,
        width,
        take_search_focus_request(),
    )
}

/// The outer well owns every surface state. An explicit transparent
/// background also suppresses Optics' default focused text-edit fill.
pub fn text_field(
    frame: &mut Frame,
    id: &str,
    buf: &mut TextBuf,
    placeholder: &str,
    clear_label: &str,
    icons: &Icons,
    leading: Glyph,
    width: f32,
    request_focus: bool,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let focused = request_focus || is_input_focused(id);
    let focus_t = frame.approach(
        &format!("##{id}-focus-t"),
        if focused { 1.0 } else { 0.0 },
        16.0,
    );
    let field_id = format!("##{id}-input");
    let (well, mut field) = frame
        .row()
        .id(id)
        .width(width)
        .height(control::SM)
        .gap(space::XS)
        .padding(Insets {
            left: space::MD,
            right: space::XS,
            ..Insets::ZERO
        })
        .items_center()
        .bg(p.input_fill(focus_t, motion.hover_t))
        .corner_radii(radius::PILL)
        .show(|frame| {
            glyph(
                frame,
                icons.get(leading),
                icon::SM,
                p.text_secondary
                    .lerp(p.text, (motion.hover_t * 0.5).max(focus_t)),
            );
            if request_focus {
                frame.focus(&field_id);
            }
            let input_theme = frame
                .theme()
                .with_accent(p.text_secondary)
                .with_disabled(p.text_secondary);
            let mut field = with_theme(frame, input_theme, |frame| {
                frame
                    .field(&field_id, buf)
                    .flex(1.0)
                    .height(control::SM)
                    .style(
                        Style::new()
                            .with_bg(Color::TRANSPARENT)
                            .with_padding(space::XS),
                    )
                    .placeholder(placeholder)
                    .submit_on_enter(true)
                    .show()
            });
            if !buf.as_str().is_empty()
                && frameless_icon_button(
                    frame,
                    &format!("{id}-clear"),
                    clear_label,
                    icons.get(Glyph::X),
                    control::XS,
                    icon::SM,
                    false,
                )
                .clicked
            {
                buf.set("");
                field.changed = true;
                field.focused = frame.focus(&field_id);
            }
            field
        });
    if well.clicked && !field.focused {
        field.focused = frame.focus(&field_id);
    }
    track_input_focus(id, field.focused);
    field
}

/// Shared underline-indicator segmented control driven by dual inertial springs.
fn underline_segmented(
    frame: &mut Frame,
    id: &str,
    selected: &mut usize,
    items: &[(&str, Option<IconId>)],
    item_height: f32,
    pad_x: f32,
    item_gap: f32,
    text_size: f32,
    text_weight_active: f32,
    track_bg: Color,
    track_radius: f32,
    track_pad_x: f32,
    baseline_color: Option<Color>,
    bottom_pad: f32,
) -> bool {
    let p = palette();
    let mut changed = false;
    let mut rects: Vec<Rect> = Vec::with_capacity(items.len());

    frame
        .column()
        .gap(0.0)
        .padding_xy(track_pad_x, 0.0)
        .bg(track_bg)
        .corner_radii(track_radius)
        .show(|frame| {
            frame.row().gap(item_gap).items_center().show(|frame| {
                for (index, (label, icon_id)) in items.iter().enumerate() {
                    let is_selected = index == *selected;
                    let item_id = format!("{id}-{index}");
                    let motion = frame.motion(&item_id);
                    let label_color = if is_selected {
                        p.text
                    } else {
                        muted_ink_motion(p.text_secondary, p, motion)
                    };
                    let icon_color = if is_selected {
                        p.accent_ink
                    } else {
                        muted_ink_motion(p.text_secondary, p, motion)
                    };
                    let (response, ()) = frame
                        .row()
                        .id_label(&item_id, label)
                        .height(item_height)
                        .gap(6.0)
                        .padding_xy(pad_x, 0.0)
                        .items_center()
                        .bg(Color::TRANSPARENT)
                        .show(|frame| {
                            if let Some(icon_id) = icon_id {
                                glyph(frame, *icon_id, 14.0, icon_color);
                            }
                            frame
                                .text(label)
                                .size(text_size)
                                .weight(if is_selected {
                                    text_weight_active
                                } else {
                                    500.0
                                })
                                .color(label_color)
                                .show();
                        });
                    rects.push(response.rect);
                    if response.clicked && !is_selected {
                        *selected = index;
                        changed = true;
                    }
                }
            });

            let has_layout = rects.first().is_some_and(|r| r.w > 0.0)
                && rects.get(*selected).is_some_and(|r| r.w > 0.0);

            if has_layout {
                let first = rects[0];
                let last = rects[rects.len() - 1];
                let active = rects[*selected];
                let track_w = (last.x + last.w - first.x).max(1.0);
                let rel_x = (active.x - first.x).max(0.0);
                let inset = (active.w * 0.16).clamp(3.0, 8.0);
                let target_left = rel_x + inset;
                let target_right = (rel_x + active.w - inset).max(target_left + 8.0);

                let now = Instant::now();
                let (anim_left, anim_right, animating) = INDICATOR_SPRINGS.with_borrow_mut(|map| {
                    let entry = map
                        .entry(id.to_owned())
                        .or_insert_with(|| IndicatorSpring::new(now));
                    entry.update(*selected, target_left, target_right, now)
                });
                if animating || changed {
                    mark_animation_pending();
                }

                let bar_left = anim_left.clamp(0.0, (track_w - 6.0).max(0.0));
                let bar_right = anim_right.clamp(bar_left + 6.0, track_w.max(bar_left + 6.0));
                let bar_w = (bar_right - bar_left).max(0.0);

                frame
                    .stack()
                    .width(track_w)
                    .height(control::TAB_INDICATOR)
                    .show(|frame| {
                        if let Some(baseline) = baseline_color {
                            frame
                                .row()
                                .width(track_w)
                                .height(control::TAB_INDICATOR)
                                .items_center()
                                .show(|frame| {
                                    frame
                                        .row()
                                        .width(track_w)
                                        .height(1.5)
                                        .bg(baseline)
                                        .corner_radii(radius::PILL)
                                        .show(|_| {});
                                });
                        }
                        frame
                            .row()
                            .width(track_w)
                            .height(control::TAB_INDICATOR)
                            .items_center()
                            .show(|frame| {
                                if bar_left > 0.0 {
                                    frame.spacer(bar_left);
                                }
                                frame
                                    .row()
                                    .width(bar_w)
                                    .height(2.5)
                                    .bg(p.accent)
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                            });
                    });
            } else {
                // First mount frame: reserve indicator height and request one
                // immediate follow-up frame once Optics commits item rects.
                frame.spacer(control::TAB_INDICATOR);
                mark_animation_pending();
            }

            if bottom_pad > 0.0 {
                frame.spacer(bottom_pad);
            }
        });

    changed
}

/// Default app-level horizontal hardware-fader slider: tonal groove,
/// unipolar or bipolar accent fill, and a tactile rounded-rectangular fader cap
/// with an etched center indicator hairline. Never hijacks scroll wheel events.
/// Returns `(changed, animating)`.
pub fn slider(
    frame: &mut Frame,
    slider_label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    width: f32,
    opts: FaderOpts,
) -> (bool, bool) {
    let p = palette();
    let box_h = 22.0_f32;
    let cap_w = FADER_CAP_TRAVEL_EXTENT;
    let cap_h = 18.0_f32;
    let slot_h = 4.0_f32;
    let travel = (width - cap_w).max(1.0);
    let half_cap = cap_w * 0.5;
    let span = (max - min).max(f32::EPSILON);
    let stack_id = format!("{slider_label}-stack");

    let prev_value = *value;
    let mut changed = false;
    let mut animating = false;
    let native_step = if opts.neutral.is_some() {
        0.0
    } else {
        opts.step
    };

    frame
        .row()
        .id(&stack_id)
        .width(width)
        .height(box_h)
        .show(|frame| {
            frame.stack().width(width).height(box_h).show(|frame| {
                // Layer 0: Native Optics horizontal slider (pointer drag,
                // keyboard navigation, focus; never consumes scroll wheel).
                frame.size_next(width, box_h);
                let raw_changed = frame.slider_with(
                    slider_label,
                    value,
                    min,
                    max,
                    &SliderOpts {
                        step: native_step,
                        vertical: false,
                    },
                );
                let resp = frame.response();
                if resp.focused {
                    SLIDER_FOCUSED.set(true);
                }
                let emphasis = resp.hover_t.max(resp.active_t);
                let focus_visible = resp.focus_visible;

                if raw_changed {
                    if let Some(neutral) = opts.neutral {
                        if resp.pressed {
                            *value = apply_magnetic_detent(
                                *value,
                                neutral,
                                min,
                                max,
                                opts.step,
                                detent_radius_for_span(span),
                            );
                        } else {
                            *value = quantize_keyboard_slider(
                                *value, prev_value, neutral, min, max, opts.step,
                            );
                        }
                    }
                    changed = (*value - prev_value).abs() > 0.000_1;
                }

                let (visual_val, is_anim) =
                    step_fader_visual(slider_label, *value, span, raw_changed || resp.pressed);
                animating = is_anim;

                let ratio = ((visual_val - min) / span).clamp(0.0, 1.0);
                let cap_left = ratio * travel;
                let cap_center_x = cap_left + half_cap;

                // Layer 1: Opaque backdrop masking Optics' default slider skin.
                frame
                    .row()
                    .width(width)
                    .height(box_h)
                    .bg(opts.backdrop)
                    .show(|_| {});

                // Layer 2: Optional center neutral datum notch (bipolar mode).
                let anchor_x = if let Some(neutral) = opts.neutral {
                    let neutral_ratio = ((neutral - min) / span).clamp(0.0, 1.0);
                    let neutral_x = neutral_ratio * travel + half_cap;
                    let is_neutral = (*value - neutral).abs() < opts.step.max(0.01) * 0.1;
                    let at_detent = is_neutral && emphasis > 0.15;
                    let notch_color = if at_detent && opts.enabled {
                        p.accent.lerp(p.accent_ink, 0.35)
                    } else {
                        p.console_fader_tick(true)
                    };
                    frame
                        .row()
                        .width(width)
                        .height(box_h)
                        .items_center()
                        .show(|frame| {
                            let left = (neutral_x - 0.5).max(0.0);
                            if left > 0.0 {
                                frame.spacer(left);
                            }
                            frame
                                .row()
                                .width(1.0)
                                .height(12.0)
                                .bg(notch_color)
                                .show(|_| {});
                        });
                    neutral_x
                } else {
                    half_cap
                };

                // Layer 3: Tonal horizontal groove.
                frame
                    .row()
                    .width(width)
                    .height(box_h)
                    .items_center()
                    .show(|frame| {
                        frame.spacer(half_cap);
                        frame
                            .row()
                            .width(travel)
                            .height(slot_h)
                            .bg(p.console_fader_slot())
                            .corner_radii(radius::PILL)
                            .show(|_| {});
                    });

                // Layer 4: Accent fill (center-out when bipolar, left-to-cap
                // when unipolar).
                let fill_left = cap_center_x.min(anchor_x);
                let fill_w = (cap_center_x - anchor_x).abs();
                if fill_w > 0.75 {
                    let fill_color = p.console_fader_fill(opts.enabled, emphasis);
                    frame
                        .row()
                        .width(width)
                        .height(box_h)
                        .items_center()
                        .show(|frame| {
                            if fill_left > 0.0 {
                                frame.spacer(fill_left);
                            }
                            frame
                                .row()
                                .width(fill_w)
                                .height(slot_h)
                                .bg(fill_color)
                                .corner_radii(radius::PILL)
                                .show(|_| {});
                        });
                }

                // Layer 5: Hardware fader cap with vertical center hairline
                // (+ borderless tonal focus halo when keyboard-focused).
                let cap_color = p.console_fader_cap(emphasis);
                let line_color = p.console_fader_cap_line(
                    opts.active_value || focus_visible,
                    opts.enabled,
                    emphasis.max(if focus_visible { 0.8 } else { 0.0 }),
                );
                frame
                    .row()
                    .width(width)
                    .height(box_h)
                    .items_center()
                    .show(|frame| {
                        let halo_pad = if focus_visible { 2.0 } else { 0.0 };
                        let left = (cap_left - halo_pad).max(0.0);
                        if left > 0.0 {
                            frame.spacer(left);
                        }
                        let cap_body = |frame: &mut Frame| {
                            frame
                                .column()
                                .width(cap_w)
                                .height(cap_h)
                                .cross(Align::Center)
                                .bg(cap_color)
                                .corner_radii(radius::XS)
                                .show(|frame| {
                                    fill(frame);
                                    frame
                                        .row()
                                        .width(2.0)
                                        .height(10.0)
                                        .bg(line_color)
                                        .corner_radii(radius::PILL)
                                        .show(|_| {});
                                    fill(frame);
                                });
                        };
                        if focus_visible {
                            frame
                                .row()
                                .padding(halo_pad)
                                .bg(p.console_fader_focus_halo())
                                .corner_radii(radius::SM)
                                .show(cap_body);
                        } else {
                            cap_body(frame);
                        }
                    });
            });
        });

    (changed, animating)
}

/// Default app-level vertical hardware-fader slider (e.g. Volume popover):
/// tonal vertical groove, bottom-to-cap accent fill, and a tactile horizontal
/// fader cap with an etched center indicator hairline.
pub fn vertical_slider(
    frame: &mut Frame,
    slider_label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    height: f32,
    opts: FaderOpts,
) -> bool {
    let p = palette();
    let box_w = 28.0_f32;
    let cap_w = 22.0_f32;
    let cap_h = FADER_CAP_TRAVEL_EXTENT;
    let slot_w = 4.0_f32;
    let travel = (height - cap_h).max(1.0);
    let half_cap = cap_h * 0.5;
    let span = (max - min).max(f32::EPSILON);
    let stack_id = format!("{slider_label}-stack");

    let prev_value = *value;
    let mut changed = false;

    frame
        .row()
        .id(&stack_id)
        .width(box_w)
        .height(height)
        .show(|frame| {
            frame.stack().width(box_w).height(height).show(|frame| {
                // Layer 0: Native Optics vertical slider.
                frame.size_next(box_w, height);
                let raw_changed = frame.slider_with(
                    slider_label,
                    value,
                    min,
                    max,
                    &SliderOpts {
                        step: opts.step,
                        vertical: true,
                    },
                );
                let resp = frame.response();
                if resp.focused {
                    SLIDER_FOCUSED.set(true);
                }
                let emphasis = resp.hover_t.max(resp.active_t);
                let focus_visible = resp.focus_visible;
                if raw_changed {
                    changed = (*value - prev_value).abs() > 0.000_1;
                }

                // Wheel and shortcut changes should track the applied gain immediately.
                let ratio = ((*value - min) / span).clamp(0.0, 1.0);
                let cap_top = (1.0 - ratio) * travel;
                let cap_center_y = cap_top + half_cap;
                let bottom_y = travel + half_cap;

                // Layer 1: Opaque backdrop masking Optics' default slider skin.
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .bg(opts.backdrop)
                    .show(|_| {});

                // Layer 2: Tonal vertical groove.
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .cross(Align::Center)
                    .show(|frame| {
                        frame.spacer(half_cap);
                        frame
                            .row()
                            .width(slot_w)
                            .height(travel)
                            .bg(p.console_fader_slot())
                            .corner_radii(radius::PILL)
                            .show(|_| {});
                    });

                // Layer 3: Bottom-to-cap accent fill.
                let fill_h = (bottom_y - cap_center_y).max(0.0);
                if fill_h > 0.75 {
                    let fill_color = p.console_fader_fill(opts.enabled, emphasis);
                    frame
                        .column()
                        .width(box_w)
                        .height(height)
                        .cross(Align::Center)
                        .show(|frame| {
                            if cap_center_y > 0.0 {
                                frame.spacer(cap_center_y);
                            }
                            frame
                                .row()
                                .width(slot_w)
                                .height(fill_h)
                                .bg(fill_color)
                                .corner_radii(radius::PILL)
                                .show(|_| {});
                        });
                }

                // Layer 4: Tactile horizontal fader cap with etched center
                // indicator hairline (+ keyboard focus halo).
                let cap_color = p.console_fader_cap(emphasis);
                let line_color = p.console_fader_cap_line(
                    opts.active_value || focus_visible,
                    opts.enabled,
                    emphasis.max(if focus_visible { 0.8 } else { 0.0 }),
                );
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .cross(Align::Center)
                    .show(|frame| {
                        let halo_pad = if focus_visible { 2.0 } else { 0.0 };
                        let top = (cap_top - halo_pad).max(0.0);
                        if top > 0.0 {
                            frame.spacer(top);
                        }
                        let cap_body = |frame: &mut Frame| {
                            frame
                                .row()
                                .width(cap_w)
                                .height(cap_h)
                                .items_center()
                                .bg(cap_color)
                                .corner_radii(radius::XS)
                                .show(|frame| {
                                    fill(frame);
                                    frame
                                        .row()
                                        .width(10.0)
                                        .height(2.0)
                                        .bg(line_color)
                                        .corner_radii(radius::PILL)
                                        .show(|_| {});
                                    fill(frame);
                                });
                        };
                        if focus_visible {
                            frame
                                .row()
                                .padding(halo_pad)
                                .bg(p.console_fader_focus_halo())
                                .corner_radii(radius::SM)
                                .show(cap_body);
                        } else {
                            cap_body(frame);
                        }
                    });
            });
        });

    changed
}

/// Configuration for [`segmented_with`].
#[derive(Clone, Copy, Debug)]
pub struct SegmentedOpts {
    /// Fixed outer width of the segmented control. When `Some(w)`, segments
    /// divide the inner track into equal-width cells; when `None`, each
    /// segment hugs its measured label width.
    pub width: Option<f32>,
    /// Height of each segment pill inside the trough.
    pub item_height: f32,
    /// Label typography size.
    pub text_size: f32,
    /// Uniform inset padding between the outer tonal track and the sliding
    /// capsule.
    pub track_pad: f32,
}

impl Default for SegmentedOpts {
    fn default() -> Self {
        let track_pad = 3.0;
        Self {
            width: None,
            // Align outer trough height (`item_height + 2 * track_pad`)
            // exactly with `control::SM` (32 px) so inline segmented controls
            // sit flush beside `button_sm` and other `control::SM` chrome.
            item_height: control::SM - track_pad * 2.0,
            text_size: type_scale::CAPTION,
            track_pad,
        }
    }
}

/// A compact inline segmented control with a tonal pill trough and
/// an elastic dual-spring neutral elevated sliding capsule.
pub fn segmented(frame: &mut Frame, id: &str, selected: &mut usize, labels: &[&str]) -> bool {
    segmented_with(frame, id, selected, labels, SegmentedOpts::default())
}

/// Configurable segmented control supporting fixed equal-width layouts (e.g.
/// Queue header, Settings, Visuals inspector),
/// all sharing a borderless neutral elevated sliding capsule.
pub fn segmented_with(
    frame: &mut Frame,
    id: &str,
    selected: &mut usize,
    labels: &[&str],
    opts: SegmentedOpts,
) -> bool {
    const ITEM_GAP: f32 = 2.0;

    let p = palette();
    if labels.is_empty() {
        return false;
    }
    let active_idx = (*selected).min(labels.len() - 1);
    let pad_x = if labels.len() >= 5 {
        space::SM
    } else {
        space::MD
    };
    let track_pad = opts.track_pad.max(2.0);
    let item_height = opts.item_height.max(20.0);
    let track_bg = p.segmented_track();

    let mut item_widths = Vec::with_capacity(labels.len());
    let mut item_offsets = Vec::with_capacity(labels.len());
    let track_w = if let Some(total_w) = opts.width {
        let inner_w = (total_w - track_pad * 2.0).max(labels.len() as f32 * 16.0);
        let gaps = ITEM_GAP * (labels.len().saturating_sub(1) as f32);
        let cell_w = ((inner_w - gaps) / labels.len() as f32).max(16.0);
        let mut cursor = 0.0_f32;
        for idx in 0..labels.len() {
            if idx > 0 {
                cursor += ITEM_GAP;
            }
            item_offsets.push(cursor);
            item_widths.push(cell_w);
            cursor += cell_w;
        }
        inner_w
    } else {
        for &label in labels {
            let text_w = frame.measure_text(label, opts.text_size).width.ceil();
            let w = (text_w + pad_x * 2.0 + 4.0).max(32.0);
            item_widths.push(w);
        }
        // Keep compact binary toggles (e.g. Off / On, List / Covers)
        // visually symmetrical when both labels are close in width.
        if item_widths.len() == 2 {
            let min_w = item_widths[0].min(item_widths[1]);
            let max_w = item_widths[0].max(item_widths[1]);
            if max_w <= min_w * 1.4 {
                item_widths[0] = max_w;
                item_widths[1] = max_w;
            }
        }
        let mut cursor = 0.0_f32;
        for (idx, &w) in item_widths.iter().enumerate() {
            if idx > 0 {
                cursor += ITEM_GAP;
            }
            item_offsets.push(cursor);
            cursor += w;
        }
        cursor.max(1.0)
    };

    let target_left = item_offsets[active_idx];
    let target_right = target_left + item_widths[active_idx];
    let now = Instant::now();
    let (anim_left, anim_right, animating) = INDICATOR_SPRINGS.with_borrow_mut(|map| {
        let entry = map
            .entry(id.to_owned())
            .or_insert_with(|| IndicatorSpring::new(now));
        entry.update(active_idx, target_left, target_right, now)
    });

    let pill_left = anim_left.clamp(0.0, (track_w - 12.0).max(0.0));
    let pill_right = anim_right.clamp(pill_left + 12.0, track_w.max(pill_left + 12.0));
    let pill_w = (pill_right - pill_left).max(0.0);

    let thumb_bg = p.segmented_thumb();
    let mut changed = false;

    // Outer transparent row keeps content-hugging controls from stretching
    // inside `Align::Stretch` parent columns.
    frame.row().items_center().show(|frame| {
        let mut trough = frame
            .row()
            .padding(track_pad)
            .items_center()
            .bg(track_bg)
            .corner_radii(radius::PILL);
        if let Some(total_w) = opts.width {
            trough = trough.width(total_w);
        }
        trough.show(|frame| {
            frame
                .stack()
                .width(track_w)
                .height(item_height)
                .show(|frame| {
                    // Layer 0: Elastic spring-animated neutral tonal capsule,
                    // lifted cleanly above the tonal track without borders.
                    frame
                        .row()
                        .width(track_w)
                        .height(item_height)
                        .items_center()
                        .show(|frame| {
                            if pill_left > 0.0 {
                                frame.spacer(pill_left);
                            }
                            frame
                                .row()
                                .width(pill_w)
                                .height(item_height)
                                .bg(thumb_bg)
                                .corner_radii(radius::PILL)
                                .show(|_| {});
                        });

                    // Layer 1: Interactive segment labels floating above the
                    // capsule. Inactive items stay quiet at rest and lift their
                    // foreground luminance on hover without drawing competing
                    // background boxes.
                    frame
                        .row()
                        .width(track_w)
                        .height(item_height)
                        .gap(ITEM_GAP)
                        .items_center()
                        .show(|frame| {
                            for (index, &label) in labels.iter().enumerate() {
                                let is_selected = index == active_idx;
                                let item_id = format!("{id}-{index}");
                                let motion = frame.motion(&item_id);
                                let label_color = if is_selected {
                                    p.text
                                } else {
                                    muted_ink_motion(p.text_secondary, p, motion)
                                };
                                let (response, ()) = frame
                                    .row()
                                    .id_label(&item_id, label)
                                    .width(item_widths[index])
                                    .height(item_height)
                                    .items_center()
                                    .corner_radii(radius::PILL)
                                    .show(|frame| {
                                        fill(frame);
                                        frame
                                            .text(label)
                                            .size(opts.text_size)
                                            .weight(if is_selected { 600.0 } else { 500.0 })
                                            .color(label_color)
                                            .show();
                                        fill(frame);
                                    });
                                if response.clicked && !is_selected {
                                    *selected = index;
                                    changed = true;
                                }
                            }
                        });
                });
        });
    });

    if animating || changed {
        mark_animation_pending();
    }

    changed
}

/// A content-hugging page-level underline tab bar with optional leading glyphs
/// and dual-spring inertial indicator motion.
pub fn segmented_tabs(
    frame: &mut Frame,
    id: &str,
    selected: &mut usize,
    items: &[(&str, Option<IconId>)],
    compact: bool,
) -> bool {
    let p = palette();
    let mut changed = false;
    frame.row().items_center().show(|frame| {
        changed = underline_segmented(
            frame,
            id,
            selected,
            items,
            control::TAB_ITEM,
            if compact { space::XS } else { space::MD },
            space::XS,
            type_scale::LABEL,
            650.0,
            Color::TRANSPARENT,
            0.0,
            0.0,
            Some(p.surface_card),
            0.0,
        );
        fill(frame);
    });
    changed
}

/// Square artwork with rounded corners, or a glyph placeholder.
///
/// # Safety contract
/// `texture`, when present, must contain a live `optics_gfx_image` owned by an
/// artwork cache that keeps it alive across this frame's build and render.
pub fn artwork(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    size: f32,
    round: f32,
    placeholder: Glyph,
) {
    let p = palette();
    if let Some(texture) = texture {
        // Scope the leaf image node by its monotonic upload revision so a
        // texture replacement always creates a fresh Optics node and never
        // reuses a stale `cached_dl` under allocator address reuse or 32-bit
        // pointer hash collisions.
        frame.push_id_int(i64::try_from(texture.revision).unwrap_or(i64::MAX));
        // SAFETY: the caller's artwork cache owns the texture for the whole
        // build/paint/render cycle and only replaces it between frames.
        #[allow(unsafe_code)]
        unsafe {
            frame.image_rounded(texture.raw.cast(), size, size, round);
        }
        frame.pop_id();
        return;
    }
    frame
        .column()
        .width(size)
        .height(size)
        .items_center()
        .cross(Align::Center)
        .bg(p.surface_sunken)
        .corner_radii(round)
        .show(|frame| {
            fill(frame);
            glyph(
                frame,
                icons.get(placeholder),
                (size * 0.36).clamp(14.0, 48.0),
                p.text_tertiary,
            );
            fill(frame);
        });
}

/// Decorative transport status, independent of pointer and selection state.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum PlaybackMark {
    #[default]
    None,
    Paused,
    Playing(u64),
}

impl PlaybackMark {
    pub fn when(self, current: bool) -> Self {
        if current { self } else { Self::None }
    }

    fn heights(self, reduced: bool) -> [f32; 3] {
        let rest = [0.50, 1.0, 0.67];
        match self {
            Self::Playing(ms) if !reduced => {
                let phase = f32::from((ms % 4000) as u16) * std::f32::consts::TAU / 4000.0;
                [5.0, 7.0, 4.0].map(|rate| 0.65 + 0.35 * (phase * rate + rate).sin())
            }
            _ => rest,
        }
    }

    pub(super) fn draw(self, frame: &mut Frame, color: Color) {
        let bars = self.heights(frame.reduced_motion());
        frame
            .row()
            .width(icon::XS)
            .height(icon::XS)
            .gap(space::XXS)
            .items_center()
            .align(Align::Center)
            .show(|frame| {
                for height in bars {
                    frame
                        .column()
                        .width(space::XXS)
                        .height(icon::XS * height)
                        .bg(color)
                        .corner_radii(radius::PILL)
                        .empty();
                }
            });
    }
}

/// The status lives inside the title's width budget, so other columns stay put.
pub fn media_title(
    frame: &mut Frame,
    title: &str,
    width: Option<f32>,
    size: f32,
    weight: f32,
    playback: PlaybackMark,
) {
    let p = palette();
    let current = playback != PlaybackMark::None;
    let mut row = frame.row().items_center().gap(space::SM);
    if let Some(width) = width {
        row = row.width(width);
    }
    row.show(|frame| {
        if current && width.is_none_or(|w| w >= icon::XS + space::SM + size) {
            playback.draw(frame, p.accent_ink);
        }
        frame
            .text(title)
            .flex(1.0)
            .size(size)
            .weight(weight)
            .color(if current { p.accent_ink } else { p.text })
            .ellipsis()
            .show();
    });
}

#[derive(Clone, Copy)]
pub enum ArtworkOverlay {
    Action(Glyph, f32, f32),
    Playback(PlaybackMark),
}

/// Square artwork with an optional dimmed scrim and centered overlay glyph
/// (such as a hover play cue). When `texture` is absent and an overlay glyph is
/// active, the resting placeholder glyph is omitted so the two icons never
/// bleed into each other.
pub fn artwork_with_overlay(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    size: f32,
    round: f32,
    placeholder: Glyph,
    overlay: ArtworkOverlay,
) {
    let opacity = match overlay {
        ArtworkOverlay::Action(_, _, t) => t,
        ArtworkOverlay::Playback(PlaybackMark::None) => 0.0,
        ArtworkOverlay::Playback(_) => 1.0,
    };
    if opacity <= 0.01 {
        artwork(frame, icons, texture, size, round, placeholder);
        return;
    }
    let p = palette();
    frame.stack().width(size).height(size).show(|frame| {
        if texture.is_some() {
            artwork(frame, icons, texture, size, round, placeholder);
        } else {
            frame
                .column()
                .width(size)
                .height(size)
                .bg(p.surface_sunken)
                .corner_radii(round)
                .show(|_| {});
        }
        frame
            .column()
            .width(size)
            .height(size)
            .items_center()
            .cross(Align::Center)
            .bg(p.artwork_scrim.with_alpha(0).lerp(p.artwork_scrim, opacity))
            .corner_radii(round)
            .show(|frame| {
                fill(frame);
                match overlay {
                    ArtworkOverlay::Action(kind, size, _) => {
                        let ink = p.on_artwork_scrim;
                        glyph(
                            frame,
                            icons.get(kind),
                            size,
                            ink.with_alpha(0).lerp(ink, opacity),
                        );
                    }
                    ArtworkOverlay::Playback(mark) => mark.draw(frame, p.on_artwork_scrim),
                }
                fill(frame);
            });
    });
}

/// Card height beyond its width, accounting for the inset square cover.
pub const COVER_CARD_CHROME: f32 =
    collection::CARD_PAD_Y * 2.0 + space::SM + control::MD - collection::INSET * 2.0;

/// An artwork card: square cover, title and subtitle under it.
pub fn cover_card(
    frame: &mut Frame,
    id: &str,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    placeholder: Glyph,
    title: &str,
    subtitle: &str,
    width: f32,
    playback: PlaybackMark,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let bg = p
        .surface_card
        .with_alpha(0)
        .lerp(p.surface_card, motion.hover_t)
        .lerp(p.surface_control, motion.active_t);
    let art = (width - collection::INSET * 2.0).max(control::MD);
    let (response, ()) = frame
        .column()
        .id_label(id, title)
        .width(width)
        .gap(space::SM)
        .padding_xy(collection::INSET, collection::CARD_PAD_Y)
        .bg(bg)
        .corner_radii(radius::LG)
        .show(|frame| {
            artwork(frame, icons, texture, art, radius::MD, placeholder);
            frame.column().gap(space::XXS).show(|frame| {
                media_title(frame, title, Some(art), type_scale::LABEL, 600.0, playback);
                frame
                    .text(subtitle)
                    .size(type_scale::CAPTION)
                    .color(p.text_secondary)
                    .width(art)
                    .ellipsis()
                    .show();
            });
        });
    response
}

pub const CARD_PADDING: f32 = space::LG;

/// Scrollable cards put padding inside the scroll area to keep its gutter clear.
pub fn card_surface<'a, 'frame>(
    frame: &'a mut Frame<'frame>,
) -> portico_app::ui::FlexBuilder<'a, 'frame> {
    frame
        .column()
        .cross(Align::Stretch)
        .bg(palette().surface_card)
        .corner_radii(radius::XL)
}

/// A resting card surface for grouped content.
pub fn card<R>(frame: &mut Frame, body: impl FnOnce(&mut Frame) -> R) -> R {
    card_surface(frame)
        .gap(space::MD)
        .padding(CARD_PADDING)
        .show_flat(body)
}

/// An empty-state block: glyph, title, body copy.
pub fn empty_state(
    frame: &mut Frame,
    icons: &Icons,
    glyph_id: Glyph,
    title: Option<&str>,
    body: &str,
    max_width: f32,
) {
    let p = palette();
    frame
        .column()
        .gap(space::MD)
        .padding(Insets {
            top: space::XXL,
            right: space::XXL + super::CONTENT_PAD,
            bottom: space::XXL,
            left: space::XXL,
        })
        .items_center()
        .cross(Align::Center)
        .show(|frame| {
            frame
                .row()
                .width(56.0)
                .height(56.0)
                .items_center()
                .cross(Align::Center)
                .bg(p.accent_soft)
                .corner_radii(radius::PILL)
                .show(|frame| {
                    fill(frame);
                    glyph(frame, icons.get(glyph_id), icon::XL, p.accent_ink);
                    fill(frame);
                });
            if let Some(title) = title {
                frame
                    .text(title)
                    .size(type_scale::TITLE)
                    .weight(650.0)
                    .color(p.text)
                    .show();
            }
            frame
                .text(body)
                .size(type_scale::LABEL)
                .color(p.text_secondary)
                .wrap(true)
                .max_width(max_width)
                .align(Align::Center)
                .show();
        });
}

/// How many fixed-width columns of at least `min` fit `width` with `gap`.
#[must_use]
pub fn columns_for(width: f32, min: f32, gap: f32, max_columns: usize) -> (usize, f32) {
    let columns = (((width + gap) / (min + gap)).floor() as usize).clamp(1, max_columns.max(1));
    let item = ((width - gap * (columns as f32 - 1.0)) / columns as f32).max(1.0);
    (columns, item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn playback_bars_only_move_with_transport_and_motion_enabled() {
        let first = PlaybackMark::Playing(0);
        let next = PlaybackMark::Playing(250);
        assert_ne!(first.heights(false), next.heights(false));
        assert_eq!(first.heights(true), next.heights(true));
        assert_eq!(first.heights(true), PlaybackMark::Paused.heights(false));
        assert_eq!(next.when(false), PlaybackMark::None);
        assert_eq!(next.when(true), next);
    }

    #[test]
    fn columns_fill_the_width_exactly() {
        let (columns, item) = columns_for(1000.0, 160.0, 16.0, 8);
        assert_eq!(columns, 5);
        assert!((item * 5.0 + 16.0 * 4.0 - 1000.0).abs() < 0.01);
        assert_eq!(columns_for(100.0, 160.0, 16.0, 8).0, 1);
    }

    #[test]
    fn underline_spring_snaps_on_first_frame_and_overshoots_then_settles() {
        let t0 = Instant::now();
        let mut spring = IndicatorSpring::new(t0);

        // Initial layout snaps immediately without animating from 0.
        let (l, r, animating) = spring.update(0, 10.0, 70.0, t0);
        assert!((l - 10.0).abs() < 1e-4);
        assert!((r - 70.0).abs() < 1e-4);
        assert!(!animating);

        // Switch right to [110, 190]: leading (right) stretches ahead and overshoots slightly.
        let mut t = t0;
        let mut max_right = 70.0_f32;
        let mut max_width = 60.0_f32;
        let mut settled = false;
        for _ in 0..120 {
            t += Duration::from_millis(16);
            let (cur_l, cur_r, still_moving) = spring.update(1, 110.0, 190.0, t);
            max_right = max_right.max(cur_r);
            max_width = max_width.max(cur_r - cur_l);
            if !still_moving {
                settled = true;
                assert!((cur_l - 110.0).abs() < 1e-3);
                assert!((cur_r - 190.0).abs() < 1e-3);
                break;
            }
        }
        assert!(settled, "spring must settle within 2 seconds");
        assert!(
            max_right > 190.5,
            "underdamped leading edge should exhibit subtle inertial overshoot (got {max_right})"
        );
        assert!(
            max_width > 82.0,
            "asymmetric leading/trailing springs should stretch elastically in flight (got {max_width})"
        );
    }

    #[test]
    fn frameless_tones_stay_transparent_across_rest_hover_and_press() {
        use crate::ui_widgets::{Appearance, Palette};

        let rest = portico_app::ui::NodeMotion::default();
        let hovered = portico_app::ui::NodeMotion {
            hover_t: 1.0,
            active_t: 0.0,
        };
        let pressed = portico_app::ui::NodeMotion {
            hover_t: 1.0,
            active_t: 1.0,
        };

        for appearance in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(appearance, [112, 246, 218]);

            for tone in [Tone::Ghost, Tone::Accent] {
                for motion in [rest, hovered, pressed] {
                    let (fill, _, _) = icon_button_style(p, tone, motion);
                    assert_eq!(fill, Color::TRANSPARENT);
                }
            }

            let (_, rest_ink, _) = icon_button_style(p, Tone::Accent, rest);
            let (_, hover_ink, _) = icon_button_style(p, Tone::Accent, hovered);
            assert_eq!(rest_ink, p.accent_ink);
            assert_eq!(hover_ink, p.accent_ink_hover);
            assert_ne!(rest_ink, hover_ink);

            for motion in [rest, hovered, pressed] {
                let (btn_fill, _) = button_style(p, Tone::Accent, motion);
                assert_eq!(btn_fill, Color::TRANSPARENT);
            }
            let (_, btn_rest_ink) = button_style(p, Tone::Accent, rest);
            let (_, btn_hover_ink) = button_style(p, Tone::Accent, hovered);
            assert_eq!(btn_rest_ink, p.accent_ink);
            assert_eq!(btn_hover_ink, p.accent_ink_hover);

            assert_eq!(frameless_icon_button_fg(p, true, rest), p.accent_ink);
            assert_eq!(
                frameless_icon_button_fg(p, true, hovered),
                p.accent_ink_hover
            );
            assert_eq!(frameless_icon_button_fg(p, false, rest), p.text_tertiary);
            assert_eq!(frameless_icon_button_fg(p, false, hovered), p.text);
        }
    }

    #[test]
    fn tooltip_waits_for_dwell_delay_then_shows_and_warm_switches() {
        let mut state = TooltipState::default();
        let rect_a = Rect {
            x: 100.0,
            y: 500.0,
            w: 36.0,
            h: 36.0,
        };
        let rect_b = Rect {
            x: 140.0,
            y: 500.0,
            w: 36.0,
            h: 36.0,
        };
        let t0 = Instant::now();

        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect_a, true, false);
        assert_eq!(
            state.resolve(t0, false),
            TooltipDecision::Wait(TOOLTIP_SHOW_DELAY)
        );

        let t1 = t0 + Duration::from_millis(200);
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect_a, true, false);
        assert_eq!(
            state.resolve(t1, false),
            TooltipDecision::Wait(Duration::from_millis(250))
        );

        let t2 = t0 + TOOLTIP_SHOW_DELAY;
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect_a, true, false);
        assert_eq!(
            state.resolve(t2, false),
            TooltipDecision::Show(TooltipTarget {
                id: "##lyrics".into(),
                label: "Lyrics".into(),
                rect: rect_a,
            })
        );

        // Moving directly to a neighboring button while warm shows immediately.
        let t3 = t2 + Duration::from_millis(50);
        state.begin_frame();
        state.record("##queue", "Queue", rect_b, true, false);
        assert_eq!(
            state.resolve(t3, false),
            TooltipDecision::Show(TooltipTarget {
                id: "##queue".into(),
                label: "Queue".into(),
                rect: rect_b,
            })
        );

        // Leaving for longer than the warm window resets the dwell timer.
        let t4 = t3 + Duration::from_millis(10);
        state.begin_frame();
        assert_eq!(state.resolve(t4, false), TooltipDecision::Hide);

        let t5 = t4 + TOOLTIP_WARM_WINDOW + Duration::from_millis(50);
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect_a, true, false);
        assert_eq!(
            state.resolve(t5, false),
            TooltipDecision::Wait(TOOLTIP_SHOW_DELAY)
        );
    }

    #[test]
    fn tooltip_hides_on_click_and_when_overlay_is_open() {
        let mut state = TooltipState::default();
        let rect = Rect {
            x: 100.0,
            y: 500.0,
            w: 36.0,
            h: 36.0,
        };
        let t0 = Instant::now();

        // Dwell until visible.
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect, true, false);
        let _ = state.resolve(t0, false);
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect, true, false);
        assert!(matches!(
            state.resolve(t0 + TOOLTIP_SHOW_DELAY, false),
            TooltipDecision::Show(_)
        ));

        // Clicking dismisses until the pointer leaves.
        let t1 = t0 + TOOLTIP_SHOW_DELAY + Duration::from_millis(10);
        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect, true, true);
        assert_eq!(state.resolve(t1, false), TooltipDecision::Hide);

        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect, true, false);
        assert_eq!(
            state.resolve(t1 + TOOLTIP_SHOW_DELAY, false),
            TooltipDecision::Hide
        );

        // Open overlay suppresses tooltips.
        let t2 = t1 + TOOLTIP_SHOW_DELAY + Duration::from_millis(10);
        state.begin_frame();
        assert_eq!(state.resolve(t2, false), TooltipDecision::Hide);

        state.begin_frame();
        state.record("##lyrics", "Lyrics", rect, true, false);
        assert_eq!(
            state.resolve(t2 + Duration::from_millis(10), true),
            TooltipDecision::Hide
        );
    }

    #[test]
    fn tooltip_anchor_rect_flips_above_near_bottom_edge() {
        let viewport_h = 800.0;
        let tooltip_h = 26.0;

        let bottom_btn = Rect {
            x: 700.0,
            y: 736.0,
            w: 36.0,
            h: 36.0,
        };
        let bottom_anchor = tooltip_anchor_rect(bottom_btn, tooltip_h, viewport_h);
        assert!((bottom_anchor.y - (bottom_btn.y - TOOLTIP_GAP)).abs() < f32::EPSILON);
        assert!((bottom_anchor.y + bottom_anchor.h - viewport_h).abs() < f32::EPSILON);

        let top_btn = Rect {
            x: 120.0,
            y: 24.0,
            w: 36.0,
            h: 36.0,
        };
        let top_anchor = tooltip_anchor_rect(top_btn, tooltip_h, viewport_h);
        assert!((top_anchor.y - (top_btn.y - TOOLTIP_GAP)).abs() < f32::EPSILON);
        assert!((top_anchor.h - (top_btn.h + TOOLTIP_GAP * 2.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn track_input_focus_requests_redraw_only_on_transition() {
        let _ = take_animations_pending();

        track_input_focus("library-search", true);
        assert!(is_input_focused("library-search"));
        assert!(take_animations_pending());

        track_input_focus("library-search", true);
        assert!(!take_animations_pending());

        track_input_focus("library-search", false);
        assert!(!is_input_focused("library-search"));
        assert!(take_animations_pending());

        track_input_focus("library-search", false);
        assert!(!take_animations_pending());
    }

    #[test]
    fn search_focus_request_is_consumed_once() {
        let _ = take_search_focus_request();
        assert!(!take_search_focus_request());

        request_search_focus();
        assert!(take_search_focus_request());
        assert!(!take_search_focus_request());
    }

    #[test]
    fn segmented_switches_selection_on_click_and_triggers_spring() {
        use portico_app::ui::{Input, MouseButton, Ui};

        let mut ui = Ui::headless().expect("headless optics ui");
        let size = (320.0, 80.0);
        let labels = ["0.5×", "1×", "2×"];
        let mut selected = 0usize;

        let mut run_frame = |input: &Input, sel: &mut usize| -> bool {
            let mut changed = false;
            ui.frame(input, |frame| {
                changed = segmented(frame, "test-seg", sel, &labels);
            });
            let snap = ui.snapshot().expect("snapshot segmented frame");
            ui.activate(&snap).expect("activate segmented frame");
            changed
        };

        // Frame 1: mount & settle layout.
        let idle = Input::new(size, 1.0 / 60.0);
        assert!(!run_frame(&idle, &mut selected));
        let _ = take_animations_pending();

        // Frame 2-3: press & release over the third segment ("2×", near x=130, y=17).
        let mut press = Input::new(size, 1.0 / 60.0);
        press.set_cursor(130.0, 17.0);
        press.set_mouse_down(MouseButton::Left, true);
        press.set_mouse_pressed(MouseButton::Left, true);
        let _ = run_frame(&press, &mut selected);

        let mut release = Input::new(size, 1.0 / 60.0);
        release.set_cursor(130.0, 17.0);
        release.set_mouse_released(MouseButton::Left, true);
        let changed = run_frame(&release, &mut selected);
        assert!(changed, "clicking third segment should report change");
        assert_eq!(selected, 2, "selected index should advance to 2");
        assert!(
            take_animations_pending(),
            "switching segment must schedule sliding capsule spring frames"
        );
    }

    #[test]
    fn segmented_default_height_aligns_with_control_sm_and_spring_snaps_on_resize() {
        let opts = SegmentedOpts::default();
        assert_eq!(opts.item_height + opts.track_pad * 2.0, control::SM);

        let t0 = Instant::now();
        let mut spring = IndicatorSpring::new(t0);
        // Initial mount snaps cleanly.
        let (l, r, animating) = spring.update(0, 0.0, 50.0, t0);
        assert_eq!((l, r, animating), (0.0, 50.0, false));

        // Resizing while resting on the same segment snaps without wobble.
        let t1 = t0 + Duration::from_millis(16);
        let (l, r, animating) = spring.update(0, 0.0, 80.0, t1);
        assert_eq!((l, r, animating), (0.0, 80.0, false));

        // Switching to a new segment triggers spring motion.
        let t2 = t1 + Duration::from_millis(16);
        let (_, _, animating) = spring.update(1, 82.0, 162.0, t2);
        assert!(animating, "selection change should animate spring");
    }

    #[test]
    fn direct_fader_input_lands_on_the_detent_immediately() {
        let key = "##direct-fader-test";
        step_fader_visual(key, -4.0, 24.0, false);
        let (value, animating) = step_fader_visual(key, 0.0, 24.0, true);
        assert!(value.abs() < f32::EPSILON);
        assert!(!animating);
        assert!(peek_fader_visual(key, -4.0).abs() < f32::EPSILON);
        assert!(step_fader_visual(key, 6.0, 24.0, false).1);
    }

    #[test]
    fn unipolar_fader_slider_responds_to_pointer_drag() {
        use portico_app::ui::{Input, MouseButton, Ui};

        let mut ui = Ui::headless().expect("headless optics ui");
        let size = (240.0, 60.0);
        let mut val = 0.2_f32;
        let bg = palette().surface_sunken;

        let mut run_frame = |input: &Input, v: &mut f32| {
            ui.frame(input, |frame| {
                let _ = slider(
                    frame,
                    "Test##unipolar-fader",
                    v,
                    0.0,
                    1.0,
                    200.0,
                    FaderOpts::unipolar(bg),
                );
            });
            let snap = ui.snapshot().expect("snapshot slider frame");
            ui.activate(&snap).expect("activate slider frame");
        };

        // Frame 1: mount.
        run_frame(&Input::new(size, 1.0 / 60.0), &mut val);

        // Frame 2: press near right side (x=180, y=11) -> value should jump high.
        let mut press = Input::new(size, 1.0 / 60.0);
        press.set_cursor(180.0, 11.0);
        press.set_mouse_down(MouseButton::Left, true);
        press.set_mouse_pressed(MouseButton::Left, true);
        run_frame(&press, &mut val);
        assert!(
            val > 0.75,
            "unipolar kit::slider should track right-side press, got {val}"
        );
    }
}
