//! Client-owned window frame. All coordinates here are surface-local logical pixels.
use super::{
    Band, Frame, Glyph, HEADER_HEIGHT, Icons, Key, Language, PlaceOpts, ROOT_PAD, Rect, control,
    icon_size, kit, palette, radius, space, text,
};
use portico_app::window::{Cursor, ResizeEdge, WindowState};
use std::time::{Duration, Instant};

const BUTTON: f32 = control::SM;
const INSET: f32 = (HEADER_HEIGHT - BUTTON) * 0.5;
const EDGE: f32 = space::XS;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Minimize,
    Maximize,
    Restore,
    Close,
    Move,
    Resize(ResizeEdge),
}

impl Action {
    pub fn apply(self) {
        match self {
            Self::Minimize => portico_app::window::window_minimize(),
            Self::Maximize => portico_app::window::window_maximize(),
            Self::Restore => portico_app::window::window_unmaximize(),
            Self::Close => portico_app::window::window_close(),
            Self::Move => portico_app::window::window_start_move(),
            Self::Resize(edge) => portico_app::window::window_start_resize(edge),
        }
    }
}

/// A compositor can withdraw entry support while a window is fullscreen.
pub(crate) const fn can_toggle_fullscreen(state: WindowState) -> bool {
    state.fullscreen || state.can_fullscreen
}

fn toggle(state: WindowState) -> Action {
    if state.maximized {
        Action::Restore
    } else {
        Action::Maximize
    }
}

fn controls(state: WindowState) -> impl Iterator<Item = (Action, &'static str, Key, Glyph)> {
    [
        state.can_minimize.then_some((
            Action::Minimize,
            "window-minimize",
            Key::WindowMinimize,
            Glyph::WindowMinimize,
        )),
        state.can_maximize.then(|| {
            let (label, glyph) = if state.maximized {
                (Key::WindowRestore, Glyph::WindowRestore)
            } else {
                (Key::WindowMaximize, Glyph::WindowMaximize)
            };
            (toggle(state), "window-maximize", label, glyph)
        }),
        Some((Action::Close, "window-close", Key::WindowClose, Glyph::X)),
    ]
    .into_iter()
    .flatten()
}

/// Reserve a single corner in surface coordinates, independent of the page
/// or the queue animation. The same geometry owns painting and native grabs.
#[derive(Clone, Copy)]
pub(super) struct Cluster {
    pub buttons: Rect,
}

pub(super) fn cluster(state: WindowState, width: f32) -> Option<Cluster> {
    if !state.needs_client_frame() {
        return None;
    }
    let w = controls(state).count() as f32 * BUTTON + INSET * 2.0;
    let buttons = Rect {
        x: (width - ROOT_PAD - w).max(0.0),
        y: ROOT_PAD,
        w,
        h: HEADER_HEIGHT,
    };
    Some(Cluster { buttons })
}

/// The topmost layer determines which parts of the client header are reachable.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Caption {
    #[default]
    Shell,
    Lyrics,
    Modal,
}

impl Caption {
    pub(crate) fn visible(lyrics: bool, modal: bool) -> Self {
        if modal {
            Self::Modal
        } else if lyrics {
            Self::Lyrics
        } else {
            Self::Shell
        }
    }
}

impl Cluster {
    fn drag_regions(self, width: f32, caption: Caption) -> [Rect; 3] {
        if caption == Caption::Modal {
            return [Rect::ZERO; 3];
        }
        let strip = Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: ROOT_PAD,
        };
        if caption == Caption::Lyrics {
            return [strip, Rect::ZERO, Rect::ZERO];
        }
        let header = super::chrome::header(width, Some(self));
        let gap = |x: f32, end: f32| Rect {
            x: x.max(0.0),
            y: ROOT_PAD,
            w: (end - x.max(0.0)).max(0.0),
            h: HEADER_HEIGHT,
        };
        [
            strip,
            gap(header.nav.x + header.nav.w, header.tools_start),
            gap(self.buttons.x - super::GAP, self.buttons.x),
        ]
    }

    fn draggable(self, width: f32, x: f32, y: f32, caption: Caption) -> bool {
        self.drag_regions(width, caption)
            .iter()
            .any(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
    }

    #[cfg(any(test, windows))]
    fn maximize_rect(self, state: WindowState, caption: Caption) -> Option<Rect> {
        if caption != Caption::Shell {
            return None;
        }
        let index = controls(state)
            .position(|(action, ..)| matches!(action, Action::Maximize | Action::Restore))?;
        Some(Rect {
            x: self.buttons.x + INSET + index as f32 * BUTTON,
            y: self.buttons.y + INSET,
            w: BUTTON,
            h: BUTTON,
        })
    }
}

#[cfg(windows)]
pub(crate) fn publish_caption(state: WindowState, width: f32, caption: Caption) {
    use portico_app::window::{CaptionRect, window_set_caption_regions};

    let Some(cluster) = cluster(state, width).filter(|_| caption != Caption::Modal) else {
        window_set_caption_regions(&[], None);
        return;
    };
    let native = |Rect { x, y, w, h }| CaptionRect { x, y, w, h };
    let drag = cluster.drag_regions(width, caption).map(native);
    window_set_caption_regions(&drag, cluster.maximize_rect(state, caption).map(native));
}

pub(super) fn draw(
    frame: &mut Frame,
    icons: &Icons,
    language: Language,
    width: f32,
    state: WindowState,
) -> Option<Action> {
    let rect = cluster(state, width)?.buttons;
    let mut clicked = None;
    frame.place(
        "window-controls",
        &PlaceOpts {
            band: Band::Chrome,
            interactive: true,
            ..PlaceOpts::exact(rect)
        },
        |frame| {
            let opacity = frame.opacity();
            if !state.activated {
                frame.set_opacity(opacity * control::INACTIVE_OPACITY);
            }
            frame
                .row()
                .width(rect.w)
                .height(rect.h)
                .gap(0.0)
                .padding(INSET)
                .bg(palette().surface)
                .corner_radii(radius::PILL)
                .items_center()
                .show(|frame| {
                    for (action, id, key, glyph) in controls(state) {
                        if kit::icon_button(
                            frame,
                            id,
                            text(language, key),
                            icons.get(glyph),
                            BUTTON,
                            icon_size::SM,
                            kit::Tone::Ghost,
                        )
                        .clicked
                        {
                            clicked = Some(action);
                        }
                    }
                });
            frame.set_opacity(opacity);
        },
    );
    clicked
}

fn resize_edge(state: WindowState, (w, h): (f32, f32), (x, y): (f32, f32)) -> Option<ResizeEdge> {
    if !state.needs_client_frame()
        || state.maximized
        || !(0.0..w).contains(&x)
        || !(0.0..h).contains(&y)
    {
        return None;
    }
    let (left, right, top, bottom) = (x < EDGE, x >= w - EDGE, y < EDGE, y >= h - EDGE);
    // Keep the free axis of a corner usable. A tiled divider may still resize.
    let (left, right, top, bottom) = (
        left && !state.constrained.left,
        right && !state.constrained.right,
        top && !state.constrained.top,
        bottom && !state.constrained.bottom,
    );
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (_, true, true, _) => Some(ResizeEdge::TopRight),
        (true, _, _, true) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, _, _, _) => Some(ResizeEdge::Left),
        (_, true, _, _) => Some(ResizeEdge::Right),
        (_, _, true, _) => Some(ResizeEdge::Top),
        (_, _, _, true) => Some(ResizeEdge::Bottom),
        _ => None,
    }
}

pub(crate) fn cursor(state: WindowState, size: (f32, f32), pos: (f32, f32)) -> Cursor {
    match resize_edge(state, size, pos) {
        Some(ResizeEdge::TopLeft | ResizeEdge::BottomRight) => Cursor::ResizeNwse,
        Some(ResizeEdge::TopRight | ResizeEdge::BottomLeft) => Cursor::ResizeNesw,
        Some(ResizeEdge::Left | ResizeEdge::Right) => Cursor::ResizeEw,
        Some(ResizeEdge::Top | ResizeEdge::Bottom) => Cursor::ResizeNs,
        None => Cursor::Default,
    }
}

/// Handle native grabs before the input accumulator can merge a press and release.
/// Win32 handles pointer activation of the published maximize target natively.
#[derive(Default)]
pub(crate) struct Gestures {
    /// Last completed layout, shared with the native hit-test regions.
    pub(crate) caption: std::rc::Rc<std::cell::Cell<Caption>>,
    last_drag_press: Option<(Instant, f32, f32)>,
}

impl Gestures {
    fn press(
        &mut self,
        state: WindowState,
        size: (f32, f32),
        (x, y): (f32, f32),
        now: Instant,
    ) -> Option<Action> {
        let previous = self.last_drag_press.take();
        if let Some(edge) = resize_edge(state, size, (x, y)) {
            return Some(Action::Resize(edge));
        }
        let c = cluster(state, size.0)?;
        if !c.draggable(size.0, x, y, self.caption.get()) {
            return None;
        }
        if state.can_maximize
            && previous.is_some_and(|(time, px, py)| {
                now.duration_since(time) <= DOUBLE_CLICK && (x - px).hypot(y - py) <= space::XS
            })
        {
            return Some(toggle(state));
        }
        self.last_drag_press = Some((now, x, y));
        Some(Action::Move)
    }

    fn menu_target(&self, state: WindowState, size: (f32, f32), pos: (f32, f32)) -> bool {
        state.can_show_window_menu
            && resize_edge(state, size, pos).is_none()
            && cluster(state, size.0)
                .is_some_and(|c| c.draggable(size.0, pos.0, pos.1, self.caption.get()))
    }

    pub(crate) fn on_event(&mut self, event: &portico_app::window::Event) -> bool {
        if let Some(pos) = portico_app::window::event::secondary_press(event) {
            self.last_drag_press = None;
            if let Some(size) = portico_app::window::window_get_geometry()
                && self.menu_target(
                    portico_app::window::window_state(),
                    (size.width as f32, size.height as f32),
                    pos,
                )
            {
                return !portico_app::window::window_show_window_menu(pos.0 as i32, pos.1 as i32);
            }
            return true;
        }
        let Some(pos) = portico_app::window::event::primary_press(event) else {
            return true;
        };
        let Some(size) = portico_app::window::window_get_geometry() else {
            return true;
        };
        if let Some(action) = self.press(
            portico_app::window::window_state(),
            (size.width as f32, size.height as f32),
            pos,
            Instant::now(),
        ) {
            action.apply();
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use portico_app::ui::{Input, MouseButton, Ui};
    use portico_app::window::DecorationMode;

    fn client() -> WindowState {
        WindowState {
            decoration: DecorationMode::Client,
            can_maximize: true,
            can_minimize: true,
            ..WindowState::default()
        }
    }

    #[test]
    fn snap_target_tracks_the_visible_maximize_or_restore_button() {
        for can_minimize in [false, true] {
            for maximized in [false, true] {
                let mut state = WindowState {
                    can_minimize,
                    maximized,
                    ..client()
                };
                let c = cluster(state, 800.0).unwrap();
                let target = c.maximize_rect(state, Caption::Shell).unwrap();
                assert_eq!(
                    target.x + target.w,
                    c.buttons.x + c.buttons.w - INSET - BUTTON
                );
                assert!(!c.draggable(800.0, target.x, target.y, Caption::Shell));
                assert!(c.maximize_rect(state, Caption::Lyrics).is_none());
                state.can_maximize = false;
                assert!(c.maximize_rect(state, Caption::Shell).is_none());
            }
        }
    }

    #[test]
    fn modal_scrim_withdraws_all_caption_targets_until_closed() {
        let state = WindowState {
            can_show_window_menu: true,
            ..client()
        };
        let mut gestures = Gestures::default();
        let size = (800.0, 600.0);
        let cluster = cluster(state, size.0).unwrap();
        for lyrics in [false, true] {
            let caption = Caption::visible(lyrics, true);
            gestures.caption.set(caption);
            assert!(cluster.maximize_rect(state, caption).is_none());
            for pos in [(120.0, 10.0), (680.0, 36.0)] {
                assert!(!gestures.menu_target(state, size, pos));
                assert_eq!(gestures.press(state, size, pos, Instant::now()), None);
            }
        }
        gestures.caption.set(Caption::visible(false, false));
        assert!(gestures.menu_target(state, size, (120.0, 10.0)));
        assert!(
            cluster
                .maximize_rect(state, gestures.caption.get())
                .is_some()
        );
    }

    #[test]
    fn fullscreen_exit_remains_available_without_entry_support() {
        let mut state = WindowState::default();
        assert!(!can_toggle_fullscreen(state));
        state.fullscreen = true;
        assert!(can_toggle_fullscreen(state));
        state.fullscreen = false;
        state.can_fullscreen = true;
        assert!(can_toggle_fullscreen(state));
    }

    #[test]
    fn constraints_remove_only_the_blocked_axis() {
        let size = (640.0, 480.0);
        let mut state = client();
        state.tiled.left = true;
        assert_eq!(
            resize_edge(state, size, (1.0, 1.0)),
            Some(ResizeEdge::TopLeft)
        );
        state.constrained.left = true;
        assert_eq!(cursor(state, size, (1.0, 40.0)), Cursor::Default);
        assert_eq!(resize_edge(state, size, (1.0, 1.0)), Some(ResizeEdge::Top));
        state.constrained.top = true;
        assert_eq!(resize_edge(state, size, (1.0, 1.0)), None);
        assert_eq!(
            resize_edge(state, size, (639.0, 1.0)),
            Some(ResizeEdge::Right)
        );
    }

    #[test]
    fn system_menu_requires_capability_and_empty_header() {
        let gestures = Gestures::default();
        let size = (640.0, 480.0);
        let mut state = client();
        assert!(!gestures.menu_target(state, size, (100.0, 10.0)));
        state.can_show_window_menu = true;
        assert!(gestures.menu_target(state, size, (100.0, 10.0)));
        assert!(!gestures.menu_target(state, size, (100.0, 1.0)));
        assert!(!gestures.menu_target(state, size, (608.0, 36.0)));
        state.fullscreen = true;
        assert!(!gestures.menu_target(state, size, (100.0, 10.0)));
    }

    #[test]
    fn only_client_frames_claim_pointer_grabs() {
        let mut gestures = Gestures::default();
        let now = Instant::now();
        let size = (640.0, 480.0);
        for state in [
            WindowState::default(),
            WindowState {
                decoration: DecorationMode::Native,
                ..client()
            },
            WindowState {
                fullscreen: true,
                ..client()
            },
        ] {
            assert!(cluster(state, size.0).is_none());
            assert_eq!(gestures.press(state, size, (100.0, 10.0), now), None);
            assert_eq!(cursor(state, size, (1.0, 1.0)), Cursor::Default);
        }
        for (pos, edge) in [
            ((1.0, 1.0), ResizeEdge::TopLeft),
            ((639.0, 1.0), ResizeEdge::TopRight),
            ((1.0, 479.0), ResizeEdge::BottomLeft),
            ((639.0, 479.0), ResizeEdge::BottomRight),
            ((320.0, 1.0), ResizeEdge::Top),
            ((320.0, 479.0), ResizeEdge::Bottom),
            ((1.0, 240.0), ResizeEdge::Left),
            ((639.0, 240.0), ResizeEdge::Right),
        ] {
            assert_eq!(
                gestures.press(client(), size, pos, now),
                Some(Action::Resize(edge))
            );
            assert_ne!(cursor(client(), size, pos), Cursor::Default);
            assert_eq!(
                cursor(
                    WindowState {
                        maximized: true,
                        ..client()
                    },
                    size,
                    pos
                ),
                Cursor::Default
            );
        }
        for pos in [
            (-1.0, -1.0),
            (640.0, 40.0),
            (300.0, 200.0),
            (36.0, 36.0),
            (68.0, 36.0),
            (100.0, 36.0),
            (544.0, 36.0),
            (576.0, 36.0),
            (608.0, 36.0),
        ] {
            assert_eq!(gestures.press(client(), size, pos, now), None);
        }
    }

    #[test]
    fn only_empty_header_space_starts_a_move() {
        let mut g = Gestures::default();
        let now = Instant::now();
        let size = (1173.0, 766.0);
        let header = super::super::chrome::header(size.0, cluster(client(), size.0));
        let nav = header.nav;
        let y = nav.y + nav.h * 0.5;
        for x in [nav.x, nav.x + nav.w - 1.0, header.tools_start, 1100.0] {
            assert_eq!(g.press(client(), size, (x, y), now), None);
        }
        for x in [nav.x + nav.w, 780.0, 940.0, 1050.0] {
            assert_eq!(g.press(client(), size, (x, y), now), Some(Action::Move));
        }
        g.caption.set(Caption::Lyrics);
        for x in [40.0, size.0 * 0.5, 940.0, 1030.0] {
            assert_eq!(g.press(client(), size, (x, y), now), None);
        }
    }

    #[test]
    fn double_press_respects_time_distance_and_configured_state() {
        let mut g = Gestures::default();
        let now = Instant::now();
        let size = (640.0, 480.0);
        let pos = (516.0, 32.0);
        assert_eq!(g.press(client(), size, pos, now), Some(Action::Move));
        let later = now + DOUBLE_CLICK * 2;
        assert_eq!(g.press(client(), size, pos, later), Some(Action::Move));
        assert_eq!(
            g.press(client(), size, (522.0, 32.0), later),
            Some(Action::Move)
        );
        assert_eq!(
            g.press(client(), size, (523.0, 32.0), later),
            Some(Action::Maximize)
        );
        let maximized = WindowState {
            maximized: true,
            ..client()
        };
        assert_eq!(g.press(maximized, size, pos, later), Some(Action::Move));
        assert_eq!(g.press(maximized, size, pos, later), Some(Action::Restore));
        let fixed = WindowState {
            can_maximize: false,
            can_minimize: false,
            ..client()
        };
        assert_eq!(controls(fixed).count(), 1);
        let pos = (580.0, 32.0);
        let header = super::super::chrome::header(size.0, cluster(fixed, size.0));
        assert_eq!(
            g.press(fixed, size, (header.tools_start + space::SM, 36.0), later),
            None
        );
        assert_eq!(g.press(fixed, size, pos, later), Some(Action::Move));
        assert_eq!(g.press(fixed, size, pos, later), Some(Action::Move));
    }

    #[test]
    fn window_buttons_receive_real_clicks_at_logical_scale() {
        let mut ui = Ui::headless().unwrap();
        let icons = Icons::register(&mut ui);
        let size = (640.0, 480.0);
        for (state, x, expected) in [
            (client(), 544.0, Action::Minimize),
            (client(), 576.0, Action::Maximize),
            (
                WindowState {
                    maximized: true,
                    ..client()
                },
                576.0,
                Action::Restore,
            ),
            (client(), 608.0, Action::Close),
            (
                WindowState {
                    can_minimize: false,
                    can_maximize: false,
                    ..client()
                },
                608.0,
                Action::Close,
            ),
        ] {
            let mut input = Input::new(size, 1.0 / 60.0);
            input.set_cursor(x, ROOT_PAD + HEADER_HEIGHT / 2.0);
            let mut run = |input: &Input| {
                let mut result = None;
                ui.frame(input, |frame| {
                    kit::begin_tooltip_frame();
                    result = draw(frame, &icons, Language::SimplifiedChinese, size.0, state);
                });
                let snapshot = ui.snapshot().unwrap();
                ui.activate(&snapshot).unwrap();
                result
            };
            assert_eq!(run(&input), None);
            assert_eq!(run(&input), None);
            input.set_mouse_down(MouseButton::Left, true);
            input.set_mouse_pressed(MouseButton::Left, true);
            assert_eq!(run(&input), None);
            let mut release = Input::new(size, 1.0 / 60.0);
            release.set_cursor(x, ROOT_PAD + HEADER_HEIGHT / 2.0);
            release.set_mouse_released(MouseButton::Left, true);
            assert_eq!(run(&release), Some(expected));
        }
        icons.unregister(&mut ui);
    }
}
