use optics_ui::{Align, Color, Frame};

use super::tokens::{radius, space, type_scale};

/// The inspector floats over the Visual Stage, which is always dark, so its
/// surfaces are white washes rather than palette roles.
const SECTION_SURFACE: u8 = 10;
const NOTE_SURFACE: u8 = 6;

pub fn inspector_section<R>(
    frame: &mut Frame,
    title: &str,
    body: impl FnOnce(&mut Frame) -> R,
) -> R {
    frame
        .column()
        .gap(space::MD)
        .padding(space::XL)
        .cross(Align::Stretch)
        .bg(Color::rgba(255, 255, 255, SECTION_SURFACE))
        .corner_radii(radius::LG)
        .show_flat(|frame| {
            frame
                .text(title)
                .size(type_scale::CAPTION)
                .weight(600.0)
                .show();
            body(frame)
        })
}

/// Add a quiet subgroup label inside an inspector section.
pub fn inspector_group(frame: &mut Frame, title: &str) {
    frame.spacer(space::XXS);
    frame.text(title).size(type_scale::MICRO).show();
}

/// Draw a labelled inspector slider with a consistent numeric readout.
pub fn inspector_slider(
    frame: &mut Frame,
    label: &str,
    id: &str,
    value: &mut f32,
    min: f32,
    max: f32,
) -> bool {
    let readout = format!("{value:.2}");
    frame
        .row()
        .height(18.0)
        .gap(space::SM)
        .items_center()
        .show(|frame| {
            frame.text(label).size(type_scale::CAPTION).show();
            frame.flex(1.0);
            frame.spacer(0.0);
            frame.text(&readout).size(type_scale::MICRO).show();
        });
    frame.slider(id, value, min, max)
}

/// Draw low-emphasis explanatory copy below inspector controls.
pub fn inspector_note(frame: &mut Frame, copy: &str, available_width: f32) {
    frame
        .column()
        .padding(space::LG)
        .cross(Align::Stretch)
        .bg(Color::rgba(255, 255, 255, NOTE_SURFACE))
        .corner_radii(radius::MD)
        .show(|frame| {
            frame
                .text(copy)
                .size(type_scale::CAPTION)
                .wrap(true)
                .max_width((available_width - 48.0).max(120.0))
                .show();
        });
}
