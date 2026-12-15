//! Wavora's component kit.
//!
//! Every screen is composed from these pieces so spacing, radii, colour roles
//! and interaction feedback are decided once. Components take presentation
//! data and return interaction results; none of them reads `App`.

use super::compose::with_theme;
use super::icons::{Glyph, Icons};
use super::style::palette;
use crate::ui_widgets::tokens::{control, icon, radius, space, type_scale};
use optics_ui::sys::optics_ui_icon_id;
use optics_ui::{Align, Color, Frame, Response};
use std::ffi::c_void;

/// Run `body` with the foreground set to `color` (icons and text inherit it).
pub fn tinted<R>(frame: &mut Frame, color: Color, body: impl FnOnce(&mut Frame) -> R) -> R {
    let theme = frame.theme().with_fg(color);
    with_theme(frame, theme, body)
}

/// A glyph drawn in `color`.
pub fn glyph(frame: &mut Frame, id: optics_ui_icon_id, size: f32, color: Color) {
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

/// A page header: title, optional subtitle, and trailing content.
pub fn page_header(
    frame: &mut Frame,
    title: &str,
    subtitle: Option<&str>,
    trailing: impl FnOnce(&mut Frame),
) {
    let p = palette();
    frame.row().gap(space::MD).items_center().show(|frame| {
        frame.column().flex(1.0).gap(space::XS).show(|frame| {
            frame
                .text(title)
                .size(type_scale::DISPLAY)
                .weight(700.0)
                .color(p.text)
                .ellipsis()
                .show();
            if let Some(subtitle) = subtitle {
                text_clip(frame, subtitle, type_scale::LABEL, p.text_secondary);
            }
        });
        trailing(frame);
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
                let (response, ()) = frame
                    .row()
                    .id_label(id, action)
                    .height(28.0)
                    .padding_xy(space::SM, 0.0)
                    .items_center()
                    .corner_radii(radius::SM)
                    .show(|frame| text(frame, action, type_scale::LABEL, p.text_secondary));
                clicked = response.clicked;
            }
        });
    clicked
}

/// Visual weight of an [`icon_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Transparent at rest; neutral wash on hover.
    Ghost,
    /// Toggled on: accent tint and accent ink.
    Active,
    /// Primary action: solid accent fill.
    Primary,
    /// Resting well (sunken surface).
    Filled,
}

/// A square or circular icon button.
pub fn icon_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: optics_ui_icon_id,
    box_size: f32,
    glyph_size: f32,
    tone: Tone,
) -> Response {
    let p = palette();
    let (bg, fg, round) = match tone {
        Tone::Ghost => (Color::TRANSPARENT, p.text, radius::MD),
        Tone::Active => (p.accent_soft, p.accent_ink, radius::MD),
        Tone::Primary => (p.accent, p.on_accent, radius::PILL),
        Tone::Filled => (p.surface_sunken, p.text, radius::MD),
    };
    let round = round.min(box_size * 0.5);
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .width(box_size)
        .height(box_size)
        .items_center()
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(round)
        .show(|frame| {
            fill(frame);
            glyph(frame, icon_id, glyph_size, fg);
            fill(frame);
        });
    response
}

/// A text button with an optional leading glyph.
pub fn button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    leading: Option<optics_ui_icon_id>,
    tone: Tone,
) -> Response {
    let p = palette();
    let (bg, fg) = match tone {
        Tone::Ghost => (Color::TRANSPARENT, p.text),
        Tone::Active => (p.accent_soft, p.accent_ink),
        Tone::Primary => (p.accent, p.on_accent),
        Tone::Filled => (p.surface_sunken, p.text),
    };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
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

/// A small status chip (codec, counts, scan state).
pub fn chip(
    frame: &mut Frame,
    label: &str,
    leading: Option<optics_ui_icon_id>,
    fg: Color,
    bg: Color,
) {
    frame
        .row()
        .height(22.0)
        .gap(space::XS)
        .padding_xy(space::SM, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            if let Some(leading) = leading {
                glyph(frame, leading, 12.0, fg);
            }
            frame
                .text(label)
                .size(type_scale::MICRO)
                .weight(650.0)
                .color(fg)
                .show();
        });
}

/// Square artwork with rounded corners, or a glyph placeholder.
///
/// # Safety contract
/// `texture`, when present, must be a live `optics_gfx_image` owned by an
/// artwork cache that keeps it alive across this frame's build and render.
pub fn artwork(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<*mut c_void>,
    size: f32,
    round: f32,
    placeholder: Glyph,
) {
    let p = palette();
    if let Some(texture) = texture {
        // SAFETY: the caller's artwork cache owns the texture for the whole
        // build/paint/render cycle and only replaces it between frames.
        #[allow(unsafe_code)]
        unsafe {
            frame.image_rounded(texture.cast(), size, size, round);
        }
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

/// One row of a navigation list (sidebar destinations, settings sections).
pub fn nav_row(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: optics_ui_icon_id,
    selected: bool,
    trailing: Option<&str>,
) -> Response {
    let p = palette();
    let fg = if selected { p.text } else { p.text_secondary };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .height(control::MD)
        .gap(space::MD)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(if selected {
            p.surface_selected
        } else {
            Color::TRANSPARENT
        })
        .corner_radii(radius::MD)
        .show(|frame| {
            glyph(frame, icon_id, icon::MD, fg);
            frame
                .text(label)
                .size(type_scale::BODY)
                .weight(if selected { 600.0 } else { 500.0 })
                .color(fg)
                .flex(1.0)
                .ellipsis()
                .show();
            if let Some(trailing) = trailing {
                text(frame, trailing, type_scale::CAPTION, p.text_tertiary);
            }
        });
    response
}

/// A large destination tile (the sidebar's 2×2 grid).
pub fn nav_tile(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: optics_ui_icon_id,
    selected: bool,
    width: f32,
) -> Response {
    let p = palette();
    let fg = if selected { p.text } else { p.text_secondary };
    let (response, ()) = frame
        .column()
        .id_label(id, label)
        .width(width)
        .height(64.0)
        .gap(space::XS)
        .items_center()
        .cross(Align::Center)
        .bg(if selected { p.tile_selected } else { p.tile })
        .corner_radii(radius::MD)
        .show(|frame| {
            fill(frame);
            glyph(frame, icon_id, icon::LG, fg);
            frame
                .text(label)
                .size(type_scale::CAPTION)
                .weight(if selected { 650.0 } else { 550.0 })
                .color(fg)
                .show();
            fill(frame);
        });
    response
}

/// A quick-action tile: glyph well, title, hint, trailing glyph.
pub fn action_tile(
    frame: &mut Frame,
    id: &str,
    icons: &Icons,
    leading: Glyph,
    title: &str,
    hint: &str,
    width: f32,
) -> Response {
    let p = palette();
    let (response, ()) = frame
        .row()
        .id_label(id, title)
        .width(width)
        .height(64.0)
        .gap(space::MD)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(p.surface_raised)
        .corner_radii(radius::LG)
        .shadow(p.elevation_soft())
        .show(|frame| {
            frame
                .row()
                .width(40.0)
                .height(40.0)
                .items_center()
                .cross(Align::Center)
                .bg(p.accent_soft)
                .corner_radii(radius::MD)
                .show(|frame| {
                    fill(frame);
                    glyph(frame, icons.get(leading), icon::MD, p.accent_ink);
                    fill(frame);
                });
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                text_strong(frame, title, type_scale::BODY, p.text);
                text_clip(frame, hint, type_scale::CAPTION, p.text_secondary);
            });
            glyph(
                frame,
                icons.get(Glyph::ChevronRight),
                icon::SM,
                p.text_tertiary,
            );
        });
    response
}

/// An artwork card: square cover, title and subtitle under it.
#[allow(clippy::too_many_arguments)]
pub fn cover_card(
    frame: &mut Frame,
    id: &str,
    icons: &Icons,
    texture: Option<*mut c_void>,
    placeholder: Glyph,
    title: &str,
    subtitle: &str,
    width: f32,
) -> Response {
    let p = palette();
    let art = (width - space::SM * 2.0).max(40.0);
    let (response, ()) = frame
        .column()
        .id_label(id, title)
        .width(width)
        .gap(space::SM)
        .padding(space::SM)
        .corner_radii(radius::LG)
        .show(|frame| {
            artwork(frame, icons, texture, art, radius::MD, placeholder);
            frame.column().gap(space::XXS).show(|frame| {
                frame
                    .text(title)
                    .size(type_scale::LABEL)
                    .weight(600.0)
                    .color(p.text)
                    .width(art)
                    .ellipsis()
                    .show();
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

/// A compact list row with a thumbnail, title and subtitle.
#[allow(clippy::too_many_arguments)]
pub fn media_row(
    frame: &mut Frame,
    id: &str,
    icons: &Icons,
    texture: Option<*mut c_void>,
    placeholder: Glyph,
    title: &str,
    subtitle: Option<&str>,
    selected: bool,
) -> Response {
    let p = palette();
    let (response, ()) = frame
        .row()
        .id_label(id, title)
        .height(52.0)
        .gap(space::MD)
        .padding_xy(space::SM, 0.0)
        .items_center()
        .bg(if selected {
            p.surface_selected
        } else {
            Color::TRANSPARENT
        })
        .corner_radii(radius::MD)
        .show(|frame| {
            artwork(frame, icons, texture, 40.0, radius::SM, placeholder);
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                text_strong(
                    frame,
                    title,
                    type_scale::LABEL,
                    if selected { p.accent_ink } else { p.text },
                );
                if let Some(subtitle) = subtitle {
                    text_clip(frame, subtitle, type_scale::CAPTION, p.text_secondary);
                }
            });
        });
    response
}

/// A resting card surface for grouped content.
pub fn card<R>(frame: &mut Frame, body: impl FnOnce(&mut Frame) -> R) -> R {
    let p = palette();
    frame
        .column()
        .gap(space::MD)
        .padding(space::LG)
        .cross(Align::Stretch)
        .bg(p.surface_raised)
        .corner_radii(radius::LG)
        .shadow(p.elevation_soft())
        .show_flat(body)
}

/// An empty-state block: glyph, title, body copy.
pub fn empty_state(
    frame: &mut Frame,
    icons: &Icons,
    glyph_id: Glyph,
    title: &str,
    body: &str,
    max_width: f32,
) {
    let p = palette();
    frame
        .column()
        .gap(space::MD)
        .padding(space::XXL)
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
            frame
                .text(title)
                .size(type_scale::TITLE)
                .weight(650.0)
                .color(p.text)
                .show();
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
    use super::columns_for;

    #[test]
    fn columns_fill_the_width_exactly() {
        let (columns, item) = columns_for(1000.0, 160.0, 16.0, 8);
        assert_eq!(columns, 5);
        assert!((item * 5.0 + 16.0 * 4.0 - 1000.0).abs() < 0.01);
        assert_eq!(columns_for(100.0, 160.0, 16.0, 8).0, 1);
    }
}
