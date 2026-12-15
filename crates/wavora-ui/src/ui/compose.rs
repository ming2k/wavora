//! Wavora-side composition over `optics-ui` primitives.

use super::style::palette;
use crate::ui_widgets::tokens::{radius, space, type_scale};
use optics_ui::patterns::{MenuItem, PopupMenu};
use optics_ui::sys;
use optics_ui::{Color, Frame, Rect, Theme};

/// Stable id of the track row context menu.
pub(crate) const TRACK_MENU_ID: &str = "track-row-menu";

/// Temporarily apply a theme for the duration of a closure, restoring the previous
/// theme afterwards so changes cannot leak into subsequent widgets or frames.
#[allow(clippy::large_types_passed_by_value)]
pub fn with_theme<R>(frame: &mut Frame, theme: Theme, f: impl FnOnce(&mut Frame) -> R) -> R {
    let prev = frame.theme();
    frame.set_theme(theme);
    let result = f(frame);
    frame.set_theme(prev);
    result
}

/// One column of a [`table`]: title and fixed width (0 = flex).
#[derive(Clone, Copy, Debug)]
pub struct TableColumn<'a> {
    pub title: &'a str,
    pub width: f32,
}

/// Options for [`table`].
#[derive(Clone, Copy, Debug)]
pub struct TableOpts {
    pub row_height: f32,
    pub show_header: bool,
    pub viewport_height: Option<f32>,
}

impl Default for TableOpts {
    fn default() -> Self {
        Self {
            row_height: 42.0,
            show_header: true,
            viewport_height: None,
        }
    }
}

/// Interaction result of [`table`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableResult {
    pub clicked: bool,
    pub selected: Option<usize>,
    /// The row whose context menu (secondary click) opened this frame, with
    /// the rectangle it occupied when it was hit.
    pub context_row: Option<(usize, Rect)>,
}

/// A virtualized table composed from `scroll` + interactive `row` + `text`.
#[allow(
    clippy::too_many_arguments,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn table<C, S>(
    frame: &mut Frame,
    id: &str,
    columns: &[TableColumn<'_>],
    row_count: usize,
    opts: TableOpts,
    mut row_selected: S,
    mut cell: C,
) -> TableResult
where
    C: FnMut(usize, usize) -> String,
    S: FnMut(usize) -> bool,
{
    let mut result = TableResult::default();
    let row_height = opts.row_height.max(1.0);

    let gap = frame.theme().gap();
    let row_step = row_height + gap;
    let scroll_y = scroll_offset(frame, id).map_or(0.0, |(_, y)| y).max(0.0);
    let header_offset = if opts.show_header { 30.0 + gap } else { 0.0 };
    let content_y = (scroll_y - header_offset).max(0.0);
    let first_visible = (content_y / row_step).floor() as usize;
    let vh = opts.viewport_height.unwrap_or(800.0).max(40.0);
    let visible_rows = (vh / row_step).ceil() as usize;
    let overscan = 3;
    let start_row = first_visible.saturating_sub(overscan).min(row_count);
    let end_row = (first_visible + visible_rows + overscan).min(row_count);

    let p = palette();
    frame.scroll(id, |frame| {
        if opts.show_header {
            let theme = frame.theme();
            frame
                .row()
                .height(30.0)
                .gap(space::LG)
                .padding_xy(space::MD, 0.0)
                .items_center()
                .show(|frame| {
                    frame.set_theme(theme.with_fg(p.text_tertiary));
                    for column in columns {
                        let (width, flex) = if column.width > 0.0 {
                            (column.width, 0.0)
                        } else {
                            (0.0, 1.0)
                        };
                        frame
                            .row()
                            .width(width)
                            .flex(flex)
                            .items_center()
                            .show(|frame| {
                                frame
                                    .text(column.title)
                                    .size(type_scale::CAPTION)
                                    .weight(600.0)
                                    .show();
                            });
                    }
                    frame.set_theme(theme);
                });
        }
        if row_count > 0 && start_row > 0 {
            let top_spacer = start_row as f32 * row_step - gap;
            if top_spacer > 0.0 {
                frame.spacer(top_spacer);
            }
        }
        let row_id = format!("{id}-row");
        for row in start_row..end_row {
            let selected = row_selected(row);
            frame.push_id_int(i64::try_from(row).unwrap_or(i64::MAX));
            let (response, ()) = frame
                .row()
                .id(&row_id)
                .height(row_height)
                .gap(space::LG)
                .padding_xy(space::MD, 0.0)
                .items_center()
                .bg(if selected {
                    p.surface_selected
                } else {
                    Color::TRANSPARENT
                })
                .corner_radii(radius::MD)
                .show(|frame| {
                    for (column_index, column) in columns.iter().enumerate() {
                        let (width, flex) = if column.width > 0.0 {
                            (column.width, 0.0)
                        } else {
                            (0.0, 1.0)
                        };
                        let text = cell(row, column_index);
                        frame
                            .row()
                            .width(width)
                            .flex(flex)
                            .items_center()
                            .show(|frame| {
                                let color = match (selected, column_index) {
                                    (true, 0) => p.accent_ink,
                                    (_, 0) => p.text,
                                    _ => p.text_secondary,
                                };
                                frame
                                    .text(&text)
                                    .size(type_scale::LABEL)
                                    .weight(if column_index == 0 { 550.0 } else { 400.0 })
                                    .color(color)
                                    .ellipsis()
                                    .show();
                            });
                    }
                });
            if response.clicked {
                result.clicked = true;
                result.selected = Some(row);
            }
            if response.right_clicked {
                result.context_row = Some((row, response.rect));
            }
            frame.pop_id();
        }
        if row_count > 0 && end_row < row_count {
            let bottom_spacer = (row_count - end_row) as f32 * row_step - gap;
            if bottom_spacer > 0.0 {
                frame.spacer(bottom_spacer);
            }
        }
    });
    result
}

/// Previous-frame scroll offset of the scroll area `id`.
#[allow(unsafe_code)]
pub fn scroll_offset(frame: &mut Frame, id: &str) -> Option<(f32, f32)> {
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let found = with_cstr(id, |c_id| {
        let opts = sys::optics_ui_scroll_offset_opts {
            id: c_id.as_ptr(),
            out_x: &raw mut x,
            out_y: &raw mut y,
        };
        // SAFETY: ui is live inside a frame; id and out pointers outlive the call.
        unsafe { sys::optics_ui_scroll_offset(frame.as_raw(), &raw const opts) }
    });
    found.then_some((x, y))
}

/// Sets the scroll offset of the scroll area `id`.
#[allow(unsafe_code)]
pub fn scroll_to(frame: &mut Frame, id: &str, x: f32, y: f32) {
    with_cstr(id, |c_id| {
        let opts = sys::optics_ui_scroll_to_opts {
            id: c_id.as_ptr(),
            x,
            y,
        };
        // SAFETY: ui is live inside a frame; id outlives the call.
        unsafe {
            sys::optics_ui_scroll_to(frame.as_raw(), &raw const opts);
        }
    });
}

/// Whether the pointer is over the absolutely-placed subtree `id`.
#[allow(unsafe_code)]
pub fn place_hovered(frame: &mut Frame, id: &str) -> bool {
    with_cstr(id, |c_id| {
        // SAFETY: ui is live inside a frame; id outlives the call; read-only.
        unsafe { sys::optics_ui_place_hovered(frame.as_raw(), c_id.as_ptr()) }
    })
}

/// Adjust `value` by the wheel scroll while a widget is hovered, clamped
/// to `[min, max]`.
pub fn adjust_float_on_scroll(
    input_scroll_y: f32,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
) -> bool {
    if input_scroll_y.abs() <= f32::EPSILON {
        return false;
    }
    let before = *value;
    *value = (*value + input_scroll_y * step).clamp(min, max);
    (*value - before).abs() > f32::EPSILON
}

/// Passes `value` as a NUL-terminated `&CStr` using a stack buffer when it fits,
/// avoiding per-frame `CString` heap allocations on hot FFI queries.
fn with_cstr<R>(value: &str, f: impl FnOnce(&std::ffi::CStr) -> R) -> R {
    let bytes = value.as_bytes();
    if bytes.len() < 128 && !bytes.contains(&0) {
        let mut stack = [0_u8; 128];
        stack[..bytes.len()].copy_from_slice(bytes);
        if let Ok(cstr) = std::ffi::CStr::from_bytes_until_nul(&stack) {
            return f(cstr);
        }
    }
    let owned = std::ffi::CString::new(value).unwrap_or_default();
    f(&owned)
}

/// One item of a [`context_menu`] popup.
#[derive(Clone, Debug)]
pub struct ContextItem<T: Copy> {
    pub label: String,
    pub icon: Option<sys::optics_ui_icon_id>,
    pub shortcut: Option<String>,
    pub disabled: bool,
    pub data: Option<T>,
}

impl<T: Copy> ContextItem<T> {
    /// An actionable item.
    pub fn action(label: impl Into<String>, data: T) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            disabled: false,
            data: Some(data),
        }
    }

    /// A non-selectable divider.
    pub fn separator() -> Self {
        Self {
            label: String::new(),
            icon: None,
            shortcut: None,
            disabled: true,
            data: None,
        }
    }

    #[must_use]
    pub fn icon(mut self, icon: sys::optics_ui_icon_id) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// A transient popup that returns the payload of the item the user chose.
pub fn context_menu<T: Copy>(
    frame: &mut Frame,
    id: &str,
    anchor: Rect,
    items: &[ContextItem<T>],
) -> Option<T> {
    if items.is_empty() {
        return None;
    }

    let menu_items: Vec<MenuItem> = items
        .iter()
        .map(|item| {
            let mut entry = if item.label.is_empty() && item.data.is_none() {
                MenuItem::separator()
            } else {
                MenuItem::new(item.label.clone())
            };
            if let Some(icon) = item.icon {
                entry = entry.icon(icon);
            }
            if let Some(shortcut) = item.shortcut.as_ref() {
                entry = entry.shortcut(shortcut.clone());
            }
            entry.disabled(item.disabled)
        })
        .collect();

    let chosen = PopupMenu::new(id).show(frame, anchor, &menu_items)?;
    items.get(chosen).and_then(|item| item.data)
}
