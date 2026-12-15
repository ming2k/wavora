//! Wavora's semantic palette and its mapping onto the Optics theme.
//!
//! Product code never writes an RGB literal: it asks the [`Palette`] for a
//! role (`text_secondary`, `surface_raised`, `accent_soft`, …). The palette is
//! resolved once per frame from the user's [`Appearance`] and the accent of
//! the active visual theme, so light/dark and personalization stay in one
//! place.

use optics_ui::{Color, Shadow, Theme};

use super::tokens::{radius, type_scale};

/// Which palette the interface paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

/// Semantic colour roles for one appearance and accent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub appearance: Appearance,
    /// Window ground the shell panels sit on.
    pub canvas: Color,
    /// Shell panels: the content card and the player card.
    pub surface: Color,
    /// Floating surfaces: popovers, menus, toasts, raised cards.
    pub surface_raised: Color,
    /// Wells: tiles, fields, chips, artwork placeholders.
    pub surface_sunken: Color,
    /// Selected navigation tile / row.
    pub surface_selected: Color,
    /// Navigation tiles resting on the canvas (one step off it).
    pub tile: Color,
    /// The selected navigation tile.
    pub tile_selected: Color,
    /// Pointer-over wash for interactive rows and tiles.
    pub hover: Color,
    /// Pressed wash.
    pub pressed: Color,
    /// Hairline separators and control borders.
    pub border: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    /// The personalization accent (from the active visual theme).
    pub accent: Color,
    /// Accent dark/light enough to read as text or an icon on `surface`.
    pub accent_ink: Color,
    /// Content (glyphs, text) drawn on a solid `accent` fill.
    pub on_accent: Color,
    /// Low-emphasis accent tint for active toggles and badges.
    pub accent_soft: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
    /// Elevation cast by floating surfaces.
    pub shadow: Color,
}

fn rgb(c: [u8; 3]) -> Color {
    Color::rgba(c[0], c[1], c[2], 255)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| {
        let v = f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t.clamp(0.0, 1.0);
        v.round().clamp(0.0, 255.0) as u8
    })
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: [u8; 3]) -> f32 {
    let channel = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Shift `accent` toward `toward` until it reaches `ratio` against `ground`.
fn ink_for(accent: [u8; 3], ground: [u8; 3], toward: [u8; 3], ratio: f32) -> [u8; 3] {
    let mut t = 0.0;
    let mut ink = accent;
    while contrast(ink, ground) < ratio && t < 1.0 {
        t += 0.05;
        ink = mix(accent, toward, t);
    }
    ink
}

impl Palette {
    /// Resolve the palette for `appearance` around `accent`.
    #[must_use]
    pub fn new(appearance: Appearance, accent: [u8; 3]) -> Self {
        const INK_DARK: [u8; 3] = [18, 20, 24];
        const INK_LIGHT: [u8; 3] = [255, 255, 255];
        let on_accent = if contrast(accent, INK_DARK) >= contrast(accent, INK_LIGHT) {
            rgb(INK_DARK)
        } else {
            rgb(INK_LIGHT)
        };
        match appearance {
            Appearance::Light => {
                let surface = [248, 249, 251];
                Self {
                    appearance,
                    canvas: rgb([236, 238, 241]),
                    surface: rgb(surface),
                    surface_raised: rgb([255, 255, 255]),
                    surface_sunken: rgb([238, 240, 243]),
                    surface_selected: rgb([224, 227, 232]),
                    tile: rgb([225, 228, 233]),
                    tile_selected: rgb([210, 214, 221]),
                    hover: Color::rgba(20, 24, 32, 12),
                    pressed: Color::rgba(20, 24, 32, 22),
                    border: Color::rgba(20, 24, 32, 22),
                    text: rgb([28, 31, 37]),
                    text_secondary: rgb([96, 102, 114]),
                    text_tertiary: rgb([140, 146, 157]),
                    accent: rgb(accent),
                    accent_ink: rgb(ink_for(accent, surface, [0, 0, 0], 4.5)),
                    on_accent,
                    accent_soft: Color::rgba(accent[0], accent[1], accent[2], 46),
                    danger: rgb([214, 52, 72]),
                    success: rgb([22, 150, 96]),
                    warning: rgb([186, 120, 12]),
                    shadow: Color::rgba(18, 24, 38, 34),
                }
            }
            Appearance::Dark => {
                let surface = [21, 23, 28];
                Self {
                    appearance,
                    canvas: rgb([11, 12, 15]),
                    surface: rgb(surface),
                    surface_raised: rgb([30, 33, 40]),
                    surface_sunken: rgb([28, 31, 37]),
                    surface_selected: rgb([40, 44, 52]),
                    tile: rgb([25, 27, 33]),
                    tile_selected: rgb([42, 46, 55]),
                    hover: Color::rgba(255, 255, 255, 12),
                    pressed: Color::rgba(255, 255, 255, 22),
                    border: Color::rgba(255, 255, 255, 18),
                    text: rgb([236, 238, 242]),
                    text_secondary: rgb([158, 164, 175]),
                    text_tertiary: rgb([110, 116, 128]),
                    accent: rgb(accent),
                    accent_ink: rgb(ink_for(accent, surface, [255, 255, 255], 4.5)),
                    on_accent,
                    accent_soft: Color::rgba(accent[0], accent[1], accent[2], 34),
                    danger: rgb([255, 99, 118]),
                    success: rgb([82, 214, 156]),
                    warning: rgb([244, 188, 92]),
                    shadow: Color::rgba(0, 0, 0, 150),
                }
            }
        }
    }

    /// The one elevation every floating surface casts.
    #[must_use]
    pub fn elevation(&self) -> Shadow {
        Shadow::new(0.0, 10.0, 30.0, 0.0, self.shadow)
    }

    /// A softer elevation for resting shell panels.
    #[must_use]
    pub fn elevation_soft(&self) -> Shadow {
        let alpha = if self.appearance == Appearance::Light {
            14
        } else {
            90
        };
        Shadow::new(0.0, 2.0, 10.0, 0.0, self.shadow.with_alpha(alpha))
    }

    /// The Optics theme every Wavora widget inherits.
    #[must_use]
    pub fn theme(&self) -> Theme {
        let base = match self.appearance {
            Appearance::Light => Theme::light(),
            Appearance::Dark => Theme::dark(),
        };
        let thumb = self
            .text
            .with_alpha(if self.appearance == Appearance::Light {
                60
            } else {
                54
            });
        base.with_bg(self.surface)
            .with_fg(self.text)
            .with_accent(self.accent)
            .with_border(self.border)
            .with_hover(self.hover)
            .with_active(self.pressed)
            .with_disabled(self.text_tertiary)
            .with_error(self.danger)
            .with_success(self.success)
            .with_warning(self.warning)
            .with_surface(self.surface)
            .with_surface_sunken(self.surface_sunken)
            .with_surface_elevated(self.surface_raised)
            .with_overlay_shadow(self.elevation())
            .with_font_size(type_scale::BODY)
            .with_corner_radius(radius::MD)
            .with_border_width(0.0)
            .with_scrollbar_width(6.0)
            .with_scrollbar_radius(3.0)
            .with_scrollbar_min_thumb_h(40.0)
            .with_scrollbar_track_color(Color::TRANSPARENT)
            .with_scrollbar_thumb_color(thumb)
            .with_scrollbar_thumb_hover_color(self.text.with_alpha(110))
            .with_scrollbar_thumb_active_color(self.accent)
            .with_slider_track_color(self.text.with_alpha(
                if self.appearance == Appearance::Light {
                    34
                } else {
                    40
                },
            ))
            .with_slider_fill_color(self.text)
            .with_slider_knob_color(self.text)
    }
}

/// Build the Wavora theme around a caller-provided accent (dark appearance).
///
/// Kept for callers that only need an Optics theme; new code should build a
/// [`Palette`] and call [`Palette::theme`].
#[must_use]
pub fn theme(accent: [u8; 3]) -> Theme {
    Palette::new(Appearance::Dark, accent).theme()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_of(c: Color) -> [u8; 3] {
        [c.r(), c.g(), c.b()]
    }

    #[test]
    fn accent_ink_reads_on_both_surfaces() {
        for accent in [
            [112, 246, 218],
            [255, 214, 90],
            [96, 120, 255],
            [255, 96, 160],
        ] {
            for appearance in [Appearance::Light, Appearance::Dark] {
                let p = Palette::new(appearance, accent);
                let ratio = contrast(rgb_of(p.accent_ink), rgb_of(p.surface));
                assert!(
                    ratio >= 4.5,
                    "{appearance:?} {accent:?}: accent ink {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn on_accent_picks_the_readable_ink() {
        let light_accent = Palette::new(Appearance::Light, [112, 246, 218]);
        assert_eq!(rgb_of(light_accent.on_accent), [18, 20, 24]);
        let deep_accent = Palette::new(Appearance::Light, [40, 60, 200]);
        assert_eq!(rgb_of(deep_accent.on_accent), [255, 255, 255]);
    }

    #[test]
    fn body_text_meets_contrast_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            assert!(contrast(rgb_of(p.text), rgb_of(p.surface)) >= 7.0);
            assert!(contrast(rgb_of(p.text_secondary), rgb_of(p.surface)) >= 4.5);
        }
    }

    #[test]
    fn accent_drives_the_theme_accent() {
        let theme = Palette::new(Appearance::Dark, [112, 246, 218]).theme();
        assert_eq!(theme.accent(), Color::rgba(112, 246, 218, 255));
    }
}
