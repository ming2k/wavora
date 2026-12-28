//! Wavora-side composition over `optics-ui` primitives.

use super::kit::{self, PlaybackMark};
use super::style::palette;
use crate::ui_widgets::tokens::{collection, radius, space, track_table, type_scale};
use optics_ui::patterns::{MenuItem, PopupMenu};
use optics_ui::sys;
use optics_ui::{Frame, IconId, Insets, Rect, Theme};

/// Stable id of the track row context menu.
pub(crate) const TRACK_MENU_ID: &str = "track-row-menu";
/// Stable id of the track row "add to playlist" picker popup.
pub(crate) const PLAYLIST_PICKER_ID: &str = "track-playlist-picker";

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
    pub right_pressed: bool,
    pub show_header: bool,
    pub title_column: usize,
    pub viewport_width: Option<f32>,
    pub viewport_height: Option<f32>,
}

impl Default for TableOpts {
    fn default() -> Self {
        Self {
            right_pressed: false,
            show_header: true,
            title_column: 0,
            viewport_width: None,
            viewport_height: None,
        }
    }
}

/// Resolves exact pixel widths for every column so fixed and flex columns
/// always fit within `row_width` without collapsing flex columns or
/// overflowing the viewport.
pub(crate) fn resolve_column_widths(
    columns: &[TableColumn<'_>],
    row_width: f32,
    padding_x: f32,
    col_gap: f32,
) -> Vec<f32> {
    if columns.is_empty() {
        return Vec::new();
    }
    let total_gaps = col_gap * (columns.len().saturating_sub(1) as f32);
    let inner_width = (row_width - 2.0 * padding_x - total_gaps).max(0.0);
    let fixed_sum: f32 = columns
        .iter()
        .filter(|col| col.width > 0.0)
        .map(|col| col.width)
        .sum();
    let flex_count = columns.iter().filter(|col| col.width <= 0.0).count();

    if flex_count == 0 {
        let scale = if fixed_sum > inner_width && fixed_sum > 0.0 {
            inner_width / fixed_sum
        } else {
            1.0
        };
        return columns
            .iter()
            .map(|col| (col.width * scale).max(1.0))
            .collect();
    }

    let min_flex_total = (flex_count as f32 * 140.0).min(inner_width * 0.45);
    let (fixed_scale, flex_width) = if fixed_sum + min_flex_total <= inner_width {
        (1.0, (inner_width - fixed_sum) / flex_count as f32)
    } else {
        let available_fixed = (inner_width - min_flex_total).max(0.0);
        let scale = if fixed_sum > 0.0 {
            available_fixed / fixed_sum
        } else {
            1.0
        };
        (scale, min_flex_total / flex_count as f32)
    };

    columns
        .iter()
        .map(|col| {
            if col.width > 0.0 {
                (col.width * fixed_scale).max(1.0)
            } else {
                flex_width.max(1.0)
            }
        })
        .collect()
}

/// Playback and pointer selection are independent.
#[derive(Clone, Copy, Default)]
pub struct RowState {
    pub playback: PlaybackMark,
    pub selected: bool,
}

/// Interaction result of [`table`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableResult {
    pub clicked: bool,
    pub selected: Option<usize>,
    /// The row hit by a secondary press or release this frame, with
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
    mut row_state: S,
    mut cell: C,
) -> TableResult
where
    C: FnMut(usize, usize) -> String,
    S: FnMut(usize) -> RowState,
{
    let mut result = TableResult::default();
    let row_height = track_table::ROW_HEIGHT;

    let gap = track_table::ROW_GAP;
    let row_step = row_height + gap;
    let p = palette();
    let row_width = (opts.viewport_width.unwrap_or(800.0) - super::CONTENT_PAD).max(1.0);
    let col_widths = resolve_column_widths(columns, row_width, collection::INSET, space::LG);
    let height = opts.viewport_height.unwrap_or(800.0);
    let header_space = track_table::HEADER_HEIGHT + gap;
    let show_header = opts.show_header && height >= header_space + row_height;
    let body_height = if show_header {
        height - header_space
    } else {
        height
    };
    // Keep the column labels in normal flow. Only data rows participate in
    // scrolling, so the virtual row offsets start at the first track.
    // The scroll area inherits its child spacing from the theme. Keep it in
    // sync with the virtual offsets, including the overscan spacers.
    with_theme(frame, frame.theme().with_gap(gap), |frame| {
        frame.column().gap(gap).show(|frame| {
            if show_header {
                let header_theme = frame.theme().with_fg(p.text_tertiary);
                frame
                    .row()
                    .width(row_width)
                    .height(track_table::HEADER_HEIGHT)
                    .gap(space::LG)
                    .padding_xy(collection::INSET, 0.0)
                    .items_center()
                    .show(|frame| {
                        with_theme(frame, header_theme, |frame| {
                            for (column, &col_width) in columns.iter().zip(&col_widths) {
                                frame.row().width(col_width).items_center().show(|frame| {
                                    frame
                                        .text(column.title)
                                        .width(col_width)
                                        .max_width(col_width)
                                        .size(type_scale::CAPTION)
                                        .weight(600.0)
                                        .ellipsis()
                                        .show();
                                });
                            }
                        });
                    });
            }
            let scroll_y = frame.scroll_offset(id).map_or(0.0, |(_, y)| y).max(0.0);
            let first_visible = (scroll_y / row_step).floor() as usize;
            let visible_rows = (body_height / row_step).ceil() as usize;
            let overscan = 3;
            let start_row = first_visible.saturating_sub(overscan).min(row_count);
            let end_row = (first_visible + visible_rows + overscan).min(row_count);

            frame
                .scroll_area(id)
                .width(opts.viewport_width.unwrap_or(800.0))
                .height(body_height)
                .padding_insets(Insets {
                    top: 0.0,
                    right: super::CONTENT_PAD,
                    bottom: 0.0,
                    left: 0.0,
                })
                .show(|frame| {
                    if row_count > 0 && start_row > 0 {
                        let top_spacer = start_row as f32 * row_step - gap;
                        if top_spacer > 0.0 {
                            frame.spacer(top_spacer);
                        }
                    }
                    let row_id = format!("{id}-row");
                    for row in start_row..end_row {
                        let state = row_state(row);
                        frame.push_id_int(i64::try_from(row).unwrap_or(i64::MAX));
                        let motion = frame.motion(&row_id);
                        let bg = p.media_fill(state.selected, motion.hover_t, motion.active_t);
                        let title = cell(row, opts.title_column);
                        let (response, ()) = frame
                            .row()
                            .id_label(&row_id, &title)
                            .width(row_width)
                            .height(row_height)
                            .gap(space::LG)
                            .padding_xy(collection::INSET, 0.0)
                            .items_center()
                            .bg(bg)
                            .corner_radii(radius::MD)
                            .show(|frame| {
                                for (column_index, &col_width) in col_widths.iter().enumerate() {
                                    if column_index == opts.title_column {
                                        kit::media_title(
                                            frame,
                                            &title,
                                            Some(col_width),
                                            type_scale::LABEL,
                                            550.0,
                                            state.playback,
                                        );
                                        continue;
                                    }
                                    let text = cell(row, column_index);
                                    frame.row().width(col_width).items_center().show(|frame| {
                                        frame
                                            .text(&text)
                                            .width(col_width)
                                            .max_width(col_width)
                                            .size(type_scale::LABEL)
                                            .color(p.text_secondary)
                                            .ellipsis()
                                            .show();
                                    });
                                }
                            });
                        // The caller commits selection after this row has been painted.
                        if response.clicked {
                            super::kit::mark_animation_pending();
                            result.clicked = true;
                            result.selected = Some(row);
                        }
                        if response.right_clicked || (opts.right_pressed && response.hovered) {
                            kit::mark_animation_pending();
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
        });
    });
    result
}

/// Whether the pointer is over the absolutely-placed subtree `id`.
#[allow(unsafe_code)]
pub fn place_hovered(frame: &mut Frame, id: &std::ffi::CStr) -> bool {
    // SAFETY: the frame and the NUL-terminated ID both outlive this query.
    unsafe { sys::optics_ui_place_hovered(frame.as_raw(), id.as_ptr()) }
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

/// One item of a [`context_menu`] popup.
#[derive(Clone, Debug)]
pub struct ContextItem<T: Copy> {
    pub label: String,
    pub icon: Option<IconId>,
    pub shortcut: Option<String>,
    pub disabled: bool,
    pub data: T,
}

impl<T: Copy> ContextItem<T> {
    /// An actionable item.
    pub fn action(label: impl Into<String>, data: T) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            disabled: false,
            data,
        }
    }

    #[must_use]
    pub fn icon(mut self, icon: IconId) -> Self {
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
            let mut entry = MenuItem::new(item.label.clone());
            if let Some(icon) = item.icon {
                entry = entry.icon(icon);
            }
            if let Some(shortcut) = item.shortcut.as_ref() {
                entry = entry.shortcut(shortcut.clone());
            }
            entry.disabled(item.disabled)
        })
        .collect();

    let chosen =
        PopupMenu::new(id)
            .width(track_table::MENU_WIDTH)
            .show(frame, anchor, &menu_items)?;
    items.get(chosen).map(|item| item.data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_column_widths_give_flex_column_positive_space_and_never_overflow() {
        let columns = [
            TableColumn {
                title: "Title",
                width: 0.0,
            },
            TableColumn {
                title: "Artist",
                width: 220.0,
            },
            TableColumn {
                title: "Album",
                width: 230.0,
            },
            TableColumn {
                title: "Duration",
                width: 70.0,
            },
        ];

        // Wide viewport: fixed columns keep exact width, flex column gets the remainder.
        let wide = resolve_column_widths(&columns, 960.0, 12.0, 16.0);
        assert_eq!(wide.len(), 4);
        assert!((wide[1] - 220.0).abs() < 0.01);
        assert!((wide[2] - 230.0).abs() < 0.01);
        assert!((wide[3] - 70.0).abs() < 0.01);
        assert!((wide[0] - (960.0 - 24.0 - 48.0 - 520.0)).abs() < 0.01);

        // Narrow viewport: fixed columns scale down so Title never collapses to 0.
        let narrow = resolve_column_widths(&columns, 420.0, 12.0, 16.0);
        assert!(narrow[0] >= 100.0, "flex column collapsed: {narrow:?}");
        let total: f32 = narrow.iter().sum::<f32>() + 24.0 + 48.0;
        assert!(
            total <= 420.1,
            "columns overflowed narrow viewport: {total} > 420"
        );
    }
}
