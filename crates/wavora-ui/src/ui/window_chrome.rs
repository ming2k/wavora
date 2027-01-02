//! Client-owned window frame. All coordinates here are surface-local logical pixels.
//!
//! Wavora declares its draggable caption strip, maximize snap button, and
//! resize-border thickness through Portico's declarative caption regions
//! (`window_set_caption_regions_with_border`, Portico ADR-0007). Portico owns
//! resize border hit-testing, resize cursors, interactive drag/resize grabs,
//! double-click maximize/restore, and right-click system menus on both Win32
//! and Wayland.
use super::{
    Band, Frame, Glyph, HEADER_HEIGHT, Icons, Key, Language, PlaceOpts, ROOT_PAD, Rect, control,
    icon_size, kit, palette, radius, space, text,
};
use portico_app::window::WindowState;

const BUTTON: f32 = control::SM;
const INSET: f32 = (HEADER_HEIGHT - BUTTON) * 0.5;
const EDGE: f32 = space::XS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Action {
    pub fn apply(self) {
        match self {
            Self::Minimize => portico_app::window::window_minimize(),
            Self::Maximize => portico_app::window::window_maximize(),
            Self::Restore => portico_app::window::window_unmaximize(),
            Self::Close => portico_app::window::window_close(),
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

    #[cfg(test)]
    fn draggable(self, width: f32, x: f32, y: f32, caption: Caption) -> bool {
        self.drag_regions(width, caption)
            .iter()
            .any(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
    }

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

pub(crate) fn publish_caption(state: WindowState, width: f32, caption: Caption) {
    use portico_app::window::{
        CaptionRect, window_clear_caption_regions, window_set_caption_regions_with_border,
    };

    let Some(cluster) = cluster(state, width) else {
        window_clear_caption_regions();
        return;
    };
    if caption == Caption::Modal {
        // Withdraw drag and maximize targets while a modal scrim is active,
        // while keeping the client resize border responsive.
        window_set_caption_regions_with_border(&[], None, EDGE);
        return;
    }
    let native = |Rect { x, y, w, h }| CaptionRect { x, y, w, h };
    let drag = cluster.drag_regions(width, caption).map(native);
    window_set_caption_regions_with_border(
        &drag,
        cluster.maximize_rect(state, caption).map(native),
        EDGE,
    );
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
        let state = client();
        let width = 800.0;
        let cluster = cluster(state, width).unwrap();
        for lyrics in [false, true] {
            let caption = Caption::visible(lyrics, true);
            assert!(cluster.maximize_rect(state, caption).is_none());
            for (x, y) in [(120.0, 10.0), (680.0, 36.0)] {
                assert!(!cluster.draggable(width, x, y, caption));
            }
        }
        let shell = Caption::visible(false, false);
        assert!(cluster.draggable(width, 120.0, 10.0, shell));
        assert!(cluster.maximize_rect(state, shell).is_some());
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
    fn only_client_frames_allocate_a_caption_cluster() {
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
            assert!(cluster(state, 640.0).is_none());
        }
        let fixed = WindowState {
            can_maximize: false,
            can_minimize: false,
            ..client()
        };
        assert_eq!(controls(fixed).count(), 1);
    }

    #[test]
    fn only_empty_header_space_is_draggable() {
        let width = 1173.0;
        let c = cluster(client(), width).unwrap();
        let header = super::super::chrome::header(width, Some(c));
        let nav = header.nav;
        let y = nav.y + nav.h * 0.5;
        for x in [nav.x, nav.x + nav.w - 1.0, header.tools_start, 1100.0] {
            assert!(!c.draggable(width, x, y, Caption::Shell));
        }
        for x in [nav.x + nav.w, 780.0, 940.0, 1050.0] {
            assert!(c.draggable(width, x, y, Caption::Shell));
        }
        for x in [40.0, width * 0.5, 940.0, 1030.0] {
            assert!(!c.draggable(width, x, y, Caption::Lyrics));
        }
        assert!(c.draggable(width, width * 0.5, ROOT_PAD * 0.5, Caption::Lyrics));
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
