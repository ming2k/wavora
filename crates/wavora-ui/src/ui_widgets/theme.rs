//! Wavora's semantic palette and its mapping onto the Optics theme.
//!
//! Product code never writes an RGB literal: it asks the [`Palette`] for a
//! role (`text_secondary`, `surface_raised`, `accent_soft`, …). The palette is
//! resolved once per frame from the user's [`Appearance`] and the accent of
//! the active visual theme, so light/dark and personalization stay in one
//! place.

use portico_app::ui::{Color, Shadow, Style, Theme};
use wavora_app::StageTextEdge;

use super::tokens::{radius, space, type_scale};

/// Slim auto-hiding scrollbar geometry tokens (single source of truth).
pub const SCROLLBAR_WIDTH: f32 = 4.0;
pub const SCROLLBAR_RADIUS: f32 = 2.0;
pub const SCROLLBAR_MIN_THUMB_H: f32 = 40.0;
pub const SCROLLBAR_EDGE_INSET: f32 = space::XS;
pub const SCROLLBAR_CONTENT_GAP: f32 = space::SM;
/// Total trailing horizontal gutter reserved by Optics when a vertical
/// scroll container overflows (`width + edge_inset + content_gap`).
pub const SCROLLBAR_RESERVE: f32 = SCROLLBAR_WIDTH + SCROLLBAR_EDGE_INSET + SCROLLBAR_CONTENT_GAP;

/// Computes the trailing gutter reserved by Optics for an active [`Theme`].
#[must_use]
pub fn scrollbar_reserve(theme: &Theme) -> f32 {
    if theme.scrollbar_width() > 0.0 {
        theme.scrollbar_width() + theme.scrollbar_edge_inset() + theme.scrollbar_content_gap()
    } else {
        0.0
    }
}

/// Which palette the interface paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    fn preset(self) -> Theme {
        match self {
            Self::Light => Theme::light(),
            Self::Dark => Theme::dark(),
        }
    }
}

/// Semantic colour roles for one appearance and accent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub appearance: Appearance,
    live_backdrop: bool,
    text_edge: StageTextEdge,
    /// Window ground the shell panels sit on.
    pub canvas: Color,
    /// Shell panels: the content card and the player card.
    pub surface: Color,
    /// Flat groups of related content within a shell panel.
    pub surface_card: Color,
    /// Floating surfaces: popovers, menus and toasts.
    pub surface_raised: Color,
    /// Recessed wells inside `surface`: search/text inputs and artwork placeholders.
    /// Strictly deeper in luminance than `surface` in both appearances so inputs
    /// separate cleanly without borders.
    pub surface_sunken: Color,
    /// Subtle tonal fill for resting controls inside `surface` (`Tone::Filled`
    /// buttons, chips, nested rows).
    pub surface_control: Color,
    /// Selected navigation row.
    pub surface_selected: Color,
    /// Pointer-over wash for interactive rows and tiles.
    pub hover: Color,
    /// Pressed wash.
    pub pressed: Color,
    /// Hairline separators and control borders.
    pub border: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    /// Solid control fill derived from the active visual theme.
    pub accent: Color,
    /// Accent dark/light enough to read as text or an icon on `surface` and `surface_card`.
    pub accent_ink: Color,
    /// Accent ink shifted for foreground-only hover feedback on active glyphs.
    pub accent_ink_hover: Color,
    /// Content (glyphs, text) drawn on a solid `accent` fill.
    pub on_accent: Color,
    /// Low-emphasis accent tint for active toggles and badges.
    pub accent_soft: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
    /// Elevation cast by floating surfaces.
    pub shadow: Color,
    /// Dark translucent scrim placed over album artwork to dim it behind
    /// overlaid playback glyphs.
    pub artwork_scrim: Color,
    /// High-contrast foreground glyph drawn over [`Self::artwork_scrim`].
    pub on_artwork_scrim: Color,
}

fn rgb(c: [u8; 3]) -> Color {
    Color::rgb(c[0], c[1], c[2])
}

#[cfg(test)]
fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| {
        let v = f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t.clamp(0.0, 1.0);
        v.round().clamp(0.0, 255.0) as u8
    })
}

fn linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(v: f32) -> u8 {
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: [u8; 3]) -> f32 {
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Resolve a CIE L* tone (all UI targets are above L* 8). In linear RGB,
/// scale the seed to preserve chromaticity until a channel hits the gamut
/// boundary, then add neutral light. Achromatic seeds stay achromatic.
fn tone(seed: [u8; 3], lightness: f32) -> [u8; 3] {
    let y = luminance(seed);
    let target = ((lightness + 16.0) / 116.0).powi(3);
    let peak = linear(*seed.iter().max().unwrap());
    let scale = (target / y.max(f32::EPSILON)).min((1.0 - target) / (peak - y).max(f32::EPSILON));
    seed.map(|v| srgb(target + (linear(v) - y) * scale))
}

impl Palette {
    /// Resolve the palette for `appearance` around `accent`.
    #[must_use]
    pub fn new(appearance: Appearance, accent: [u8; 3]) -> Self {
        const INK_DARK: [u8; 3] = [18, 20, 24];
        const INK_LIGHT: [u8; 3] = [255, 255, 255];
        // Opaque selected surfaces have the same contrast on cards and panels.
        let seed = accent;
        let (accent, ink, hover, container) = match appearance {
            Appearance::Light => (tone(seed, 44.0), 35.0, 27.0, 88.0),
            Appearance::Dark => {
                let y = luminance(seed);
                let fill = if y < 0.26 { tone(seed, 58.0) } else { seed };
                (fill, 80.0, 91.0, 23.0)
            }
        };
        let accent_ink = rgb(tone(seed, ink));
        let accent_ink_hover = rgb(tone(seed, hover));
        let accent_soft = rgb(tone(seed, container));
        let on_accent = if contrast(accent, INK_DARK) >= contrast(accent, INK_LIGHT) {
            rgb(INK_DARK)
        } else {
            rgb(INK_LIGHT)
        };
        let preset = appearance.preset();
        match appearance {
            Appearance::Light => {
                let surface = [237, 240, 245];
                Self {
                    appearance,
                    live_backdrop: false,
                    text_edge: StageTextEdge::None,
                    canvas: rgb([224, 229, 236]),
                    surface: rgb(surface),
                    surface_card: rgb([247, 249, 252]),
                    surface_raised: rgb([253, 254, 255]),
                    surface_sunken: rgb([209, 215, 225]),
                    surface_control: rgb([226, 231, 239]),
                    surface_selected: rgb([210, 217, 229]),
                    hover: Color::rgba(20, 24, 32, 12),
                    pressed: Color::rgba(20, 24, 32, 22),
                    border: Color::rgba(20, 24, 32, 22),
                    text: preset.fg(),
                    text_secondary: rgb([79, 87, 103]),
                    text_tertiary: rgb([105, 114, 131]),
                    accent: rgb(accent),
                    accent_ink,
                    accent_ink_hover,
                    on_accent,
                    accent_soft,
                    danger: preset.error(),
                    success: preset.success(),
                    warning: preset.warning(),
                    shadow: Color::rgba(18, 24, 38, 34),
                    artwork_scrim: Color::rgba(0, 0, 0, 140),
                    on_artwork_scrim: Color::rgba(255, 255, 255, 255),
                }
            }
            Appearance::Dark => {
                let surface = [21, 23, 28];
                let card = [30, 33, 40];
                Self {
                    appearance,
                    live_backdrop: false,
                    text_edge: StageTextEdge::None,
                    canvas: preset.surface_sunken().lerp(rgb(surface), 0.35),
                    surface: rgb(surface),
                    surface_card: rgb(card),
                    surface_raised: rgb([30, 33, 40]),
                    surface_sunken: preset.surface_sunken(),
                    surface_control: rgb([39, 43, 52]),
                    surface_selected: rgb([48, 53, 64]),
                    hover: Color::rgba(120, 132, 162, 10),
                    pressed: Color::rgba(120, 132, 162, 18),
                    border: Color::rgba(140, 154, 188, 16),
                    text: preset.fg(),
                    text_secondary: rgb([158, 164, 175]),
                    text_tertiary: rgb([110, 116, 128]),
                    accent: rgb(accent),
                    accent_ink,
                    accent_ink_hover,
                    on_accent,
                    accent_soft,
                    danger: preset.error(),
                    success: preset.success(),
                    warning: preset.warning(),
                    shadow: Color::rgba(0, 0, 0, 150),
                    artwork_scrim: Color::rgba(0, 0, 0, 140),
                    on_artwork_scrim: Color::rgba(255, 255, 255, 255),
                }
            }
        }
    }

    /// Album metadata sits one step below the artist on the same line.
    #[must_use]
    pub fn album_text(&self) -> Color {
        self.text_secondary.lerp(self.text_tertiary, 0.45)
    }

    /// Opaque so the seek track remains legible on both player surfaces.
    #[must_use]
    pub fn seek_track(&self, engagement: f32) -> Color {
        self.surface
            .lerp(self.text_tertiary, 0.9 + 0.1 * engagement)
    }

    /// Neutral fields lift above the panel without inheriting the artwork tint.
    #[must_use]
    pub fn input_fill(&self, focus: f32, hover: f32) -> Color {
        let (rest, focused) = match self.appearance {
            Appearance::Light => (self.surface_card, self.surface_raised),
            Appearance::Dark => (self.surface_control, self.surface_selected),
        };
        rest.lerp(focused, 0.45 * hover).lerp(focused, focus)
    }

    /// Leave headroom for fields inside a floating form.
    #[must_use]
    pub const fn form_surface(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface,
            Appearance::Dark => self.surface_raised,
        }
    }

    /// Flat elevation for 2D flow panels (navigation, main content, player bar,
    /// queue panel, cards): resting panels never cast drop shadows (ADR-0009).
    #[must_use]
    pub const fn elevation_flat(&self) -> Shadow {
        Shadow::NONE
    }

    /// Light ambient shadow for tooltips (`Band::Tooltip`), separating
    /// `surface_raised` from tonally adjacent layers without borders.
    #[must_use]
    pub fn elevation_tooltip(&self) -> Shadow {
        let color = match self.appearance {
            Appearance::Light => Color::rgba(18, 24, 38, 24),
            Appearance::Dark => Color::rgba(0, 0, 0, 110),
        };
        Shadow {
            offset_x: 0.0,
            offset_y: 4.0,
            blur: 14.0,
            spread: -1.0,
            color,
        }
    }

    /// Light ambient shadow for transient toasts (`Band::Notify`), scaled
    /// smoothly with the toast's fade `opacity`.
    #[must_use]
    pub fn elevation_toast(&self, opacity: f32) -> Shadow {
        let base = self.elevation_tooltip();
        let alpha = (f32::from(base.color.a()) * opacity.clamp(0.0, 1.0))
            .round()
            .clamp(0.0, 255.0) as u8;
        Shadow {
            color: base.color.with_alpha(alpha),
            ..base
        }
    }

    /// Medium ambient shadow for floating popovers and context menus
    /// (`Band::Popup`).
    #[must_use]
    pub fn elevation_popover(&self) -> Shadow {
        let color = match self.appearance {
            Appearance::Light => Color::rgba(18, 24, 38, 32),
            Appearance::Dark => Color::rgba(0, 0, 0, 140),
        };
        Shadow {
            offset_x: 0.0,
            offset_y: 8.0,
            blur: 24.0,
            spread: -2.0,
            color,
        }
    }

    /// Deep ambient shadow for modal dialogs (`Band::Modal`).
    #[must_use]
    pub fn elevation_modal(&self) -> Shadow {
        let color = match self.appearance {
            Appearance::Light => Color::rgba(18, 24, 38, 44),
            Appearance::Dark => Color::rgba(0, 0, 0, 175),
        };
        Shadow {
            offset_x: 0.0,
            offset_y: 16.0,
            blur: 40.0,
            spread: -4.0,
            color,
        }
    }

    /// Subtle backdrop scrim drawn over the underlying shell while the
    /// bottom-up Lyrics curtain is rising or lowering (`0.0..=1.0`).
    #[must_use]
    pub fn curtain_scrim(&self, progress: f32) -> Color {
        let t = progress.clamp(0.0, 1.0);
        let max_alpha = match self.appearance {
            Appearance::Light => 36.0,
            Appearance::Dark => 96.0,
        };
        let alpha = (max_alpha * t).round().clamp(0.0, 255.0) as u8;
        Color::rgba(0, 0, 0, alpha)
    }

    /// Opaque stage ground beneath the Lyrics curtain's GPU VFX viewport so
    /// the underlying application shell never bleeds through during the slide.
    #[must_use]
    pub fn curtain_base(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface_card,
            Appearance::Dark => Color::rgb(6, 8, 12),
        }
    }

    /// Dark ink needs higher coverage over a light stage in linear blending.
    #[must_use]
    pub fn stage_ink(&self, alpha: u8) -> Color {
        if self.live_backdrop {
            // Lift quieter lines against the unfiltered shader while preserving
            // both endpoints of the scroll fade.
            let t = f32::from(alpha) / 255.0;
            let coverage = t + 0.6 * t * (1.0 - t);
            return self
                .on_artwork_scrim
                .with_alpha((coverage * 255.0).round() as u8);
        }
        match self.appearance {
            Appearance::Dark => self.on_artwork_scrim.with_alpha(alpha),
            Appearance::Light => {
                let remaining = 1.0 - f32::from(alpha) / 255.0;
                self.text
                    .with_alpha(((1.0 - remaining * remaining) * 255.0).round() as u8)
            }
        }
    }

    /// Scope these foreground roles to native UI on top of live shader pixels.
    #[must_use]
    pub fn over_vfx(mut self, edge: StageTextEdge) -> Self {
        self.text_edge = edge;
        self.live_backdrop = true;
        self.text_tertiary = self.on_artwork_scrim.with_alpha(195);
        self.text_secondary = self.on_artwork_scrim.with_alpha(220);
        self.text = self.on_artwork_scrim;
        self
    }

    fn stage_contour(&self, alpha: u8) -> (f32, Color) {
        use super::tokens::{STAGE_CONTOUR, STAGE_HALO, STAGE_THIN_CONTOUR};
        // Optics composites eight offset glyph masks. Keep each halo sample
        // faint so their overlap gives a soft, translucent edge.
        let (width, opacity) = match self.text_edge {
            StageTextEdge::None => return (0.0, Color::TRANSPARENT),
            StageTextEdge::SoftHalo => (STAGE_HALO, 16),
            StageTextEdge::ThinOutline => (STAGE_THIN_CONTOUR, 96),
            StageTextEdge::HighContrast => (STAGE_CONTOUR, 220),
        };
        let coverage = u8::try_from((u16::from(alpha) * opacity + 127) / 255).unwrap_or(255);
        (width, Color::rgba(6, 8, 12, coverage))
    }

    /// Menus need opaque, neutral feedback over elevated surfaces. Keep the
    /// global washes transparent for controls that paint their own states.
    #[must_use]
    pub fn menu_style(&self) -> Style {
        Style::new()
            .with_bg_hover(self.surface_control.lerp(self.surface_selected, 0.5))
            .with_bg_pressed(self.surface_selected)
    }

    #[must_use]
    pub fn stage_style(&self, ink: Color) -> Style {
        let (width, color) = self.stage_contour(ink.a());
        Style::new()
            .with_fg(ink)
            .with_padding(0.0)
            .with_outline_width(width)
            .with_outline_color(color)
    }

    #[must_use]
    pub fn stage_dock_surface(&self) -> Color {
        if self.live_backdrop {
            rgb([21, 23, 28])
        } else {
            self.surface
        }
    }

    /// Upward-casting Z-axis elevation shadow along the leading top edge of
    /// the Lyrics curtain while it is in flight (`0.0 < progress < 1.0`),
    /// smoothly fading to `Shadow::NONE` once docked flush at `0.0` or `1.0`.
    #[must_use]
    pub fn elevation_curtain(&self, progress: f32) -> Shadow {
        let t = progress.clamp(0.0, 1.0);
        let enter_fade = (t / 0.08).clamp(0.0, 1.0);
        let dock_fade = ((1.0 - t) / 0.12).clamp(0.0, 1.0);
        let intensity = enter_fade.min(dock_fade);
        if intensity <= 0.005 {
            return Shadow::NONE;
        }
        let max_alpha = match self.appearance {
            Appearance::Light => 56.0,
            Appearance::Dark => 155.0,
        };
        let alpha = (max_alpha * intensity).round().clamp(0.0, 255.0) as u8;
        Shadow {
            offset_x: 0.0,
            offset_y: -12.0,
            blur: 36.0,
            spread: -4.0,
            color: Color::rgba(0, 0, 0, alpha),
        }
    }

    /// Dynamic Z-axis drop shadow for floating stage album artwork over the
    /// dark VFX backdrop. Interpolates smoothly with playback `lift` (`0.0`
    /// paused/settled to `1.0` playing/elevated).
    #[must_use]
    pub fn elevation_stage_cover(&self, lift: f32) -> Shadow {
        let t = lift.clamp(0.0, 1.0);
        // Inset the shadow by its vertical offset so it settles below the
        // artwork without framing the top and sides on bright backdrops.
        let offset_y = 6.0 + 4.0 * t;
        let blur = 14.0 + 6.0 * t;
        let spread = -offset_y;
        let alpha = match self.appearance {
            Appearance::Light => 24.0 + 12.0 * t,
            Appearance::Dark => 36.0 + 16.0 * t,
        }
        .round() as u8;
        Shadow {
            offset_x: 0.0,
            offset_y,
            blur,
            spread,
            color: Color::rgba(0, 0, 0, alpha),
        }
    }

    /// Muted foreground label drawn over [`Self::artwork_scrim`] in HUD overlays.
    #[must_use]
    pub fn hud_label(&self) -> Color {
        self.on_artwork_scrim.with_alpha(180)
    }

    /// Subtle translucent meter track drawn over [`Self::artwork_scrim`].
    #[must_use]
    pub fn hud_track(&self) -> Color {
        self.on_artwork_scrim.with_alpha(38)
    }

    /// Crisp peak-hold indicator drawn over [`Self::artwork_scrim`].
    #[must_use]
    pub fn hud_peak(&self) -> Color {
        self.on_artwork_scrim.with_alpha(235)
    }

    /// Translucent trailing-envelope ghost fill derived from a live HUD meter bar color.
    #[must_use]
    pub fn hud_trail(&self, bar: Color) -> Color {
        bar.with_alpha(96)
    }

    /// Live loudness meter fill over [`Self::artwork_scrim`].
    #[must_use]
    pub const fn hud_loudness_bar(&self) -> Color {
        self.accent
    }

    /// Live pitch meter fill over [`Self::artwork_scrim`] (high-luminance mint
    /// tuned for dark translucent scrims in both Light and Dark appearances).
    #[must_use]
    pub fn hud_pitch_bar(&self) -> Color {
        rgb([82, 214, 156])
    }

    /// Live transient/onset meter fill over [`Self::artwork_scrim`] (warm amber
    /// tuned for dark translucent scrims in both Light and Dark appearances).
    #[must_use]
    pub fn hud_onset_bar(&self) -> Color {
        rgb([244, 188, 92])
    }

    // ---- Audio console (Equalizer & Dynamics) ------------------------------

    /// Shared interactive state colors for primary and selected controls.
    #[must_use]
    pub fn primary_fill(&self, hover: f32, pressed: f32) -> Color {
        self.accent
            .lerp(self.accent_ink, hover * 0.35)
            .lerp(self.accent_ink_hover, pressed * 0.45)
    }

    #[must_use]
    pub fn media_fill(&self, selected: bool, hover: f32, pressed: f32) -> Color {
        if selected {
            self.selected_fill(hover, pressed)
        } else {
            self.hover
                .with_alpha(0)
                .lerp(self.hover, hover)
                .lerp(self.pressed, pressed)
        }
    }

    #[must_use]
    pub fn selected_fill(&self, hover: f32, pressed: f32) -> Color {
        self.accent_soft
            .lerp(self.accent_ink, hover * 0.035 + pressed * 0.045)
    }

    #[must_use]
    pub const fn console_deck(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface_control,
            Appearance::Dark => self.surface_sunken,
        }
    }

    /// Acoustic display well for the frequency response graph
    /// and live RTA spectrum backdrop.
    #[must_use]
    pub fn console_display(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface,
            Appearance::Dark => rgb([9, 10, 14]),
        }
    }

    /// Subtle horizontal/vertical reference gridlines inside [`Self::console_display`].
    #[must_use]
    pub fn console_grid(&self) -> Color {
        self.text.with_alpha(match self.appearance {
            Appearance::Light => 42,
            Appearance::Dark => 14,
        })
    }

    /// Center `0 dB` datum line inside [`Self::console_display`].
    #[must_use]
    pub fn console_zero_line(&self) -> Color {
        self.text.with_alpha(match self.appearance {
            Appearance::Light => 88,
            Appearance::Dark => 44,
        })
    }

    /// Primary stroke color for the composite biquad frequency response curve.
    #[must_use]
    pub fn console_curve_core(&self, enabled: bool) -> Color {
        if enabled {
            self.accent_ink
        } else {
            self.text_tertiary
        }
    }

    /// Row luminance encodes relative energy. Coverage softens the top
    /// segment without lighting empty cells or changing hue on transients.
    #[must_use]
    pub fn console_segment(
        &self,
        enabled: bool,
        energy: f32,
        coverage: f32,
        focus: f32,
        emphasis: f32,
    ) -> Color {
        let peak = match self.appearance {
            Appearance::Light => 156.0,
            Appearance::Dark => 110.0,
        };
        let alpha = (24.0 + (peak - 24.0) * energy)
            * coverage
            * (1.0 - 0.25 * focus + 0.55 * emphasis)
            * if enabled { 1.0 } else { 0.5 };
        self.console_curve_core(enabled)
            .with_alpha(alpha.round() as u8)
    }

    #[must_use]
    pub fn console_gain_fill(&self, enabled: bool, distance: f32) -> Color {
        let color = self.console_curve_core(enabled);
        color
            .with_alpha(10)
            .lerp(color.with_alpha(if enabled { 48 } else { 20 }), distance)
    }

    #[must_use]
    pub fn console_guide(&self, enabled: bool, emphasis: f32) -> Color {
        self.console_grid()
            .lerp(self.console_curve_core(enabled).with_alpha(110), emphasis)
    }

    #[must_use]
    pub fn console_node_halo(&self, enabled: bool, emphasis: f32) -> Color {
        let color = self.console_curve_core(enabled);
        color.with_alpha(0).lerp(color.with_alpha(48), emphasis)
    }

    /// Thin tracks need a stronger step from the card than full-size controls.
    #[must_use]
    pub fn console_fader_slot(&self) -> Color {
        match self.appearance {
            Appearance::Light => rgb([169, 179, 195]),
            Appearance::Dark => self.surface_selected,
        }
    }

    /// Keep even pale or very dark personalized accents visible on the track.
    #[must_use]
    pub fn console_fader_fill(&self, enabled: bool, emphasis: f32) -> Color {
        if enabled {
            self.accent_ink
                .lerp(self.accent_ink_hover, emphasis.clamp(0.0, 1.0) * 0.35)
        } else {
            self.text_tertiary.with_alpha(120)
        }
    }

    /// Scale tick marks flanking a console fader groove (`major` = `0 dB` datum).
    #[must_use]
    pub fn console_fader_tick(&self, major: bool) -> Color {
        let alpha = match (self.appearance, major) {
            (Appearance::Light, true) => 132,
            (Appearance::Light, false) => 76,
            (Appearance::Dark, true) => 54,
            (Appearance::Dark, false) => 20,
        };
        self.text.with_alpha(alpha)
    }

    /// Increase contrast with the track as the pointer engages the cap.
    #[must_use]
    pub fn console_fader_cap(&self, emphasis: f32) -> Color {
        // Optics interpolates in linear light, so dark caps need a smaller lift.
        let t = emphasis.clamp(0.0, 1.0);
        let strength = match self.appearance {
            Appearance::Light => 0.72 + 0.16 * t,
            Appearance::Dark => 0.05 + 0.04 * t,
        };
        self.console_fader_slot().lerp(self.text, strength)
    }

    /// Center indicator hairline etched across a console fader cap.
    #[must_use]
    pub fn console_fader_cap_line(
        &self,
        active_value: bool,
        enabled: bool,
        emphasis: f32,
    ) -> Color {
        let t = emphasis.clamp(0.0, 1.0);
        if self.appearance == Appearance::Light {
            return self
                .surface_card
                .with_alpha(if enabled { 255 } else { 165 });
        }
        if !enabled {
            self.text.with_alpha(95)
        } else if active_value || t > 0.05 {
            self.text
        } else {
            self.text.with_alpha(190)
        }
    }

    /// Channel-strip background inside the console, lifting smoothly on
    /// band hover/drag so each vertical fader reads as an active console strip.
    #[must_use]
    pub fn console_strip_bg(&self, emphasis: f32) -> Color {
        let t = emphasis.clamp(0.0, 1.0);
        if t <= 0.001 {
            return self.console_deck();
        }
        let strength = match self.appearance {
            Appearance::Light => 0.55,
            Appearance::Dark => 0.38,
        };
        self.console_deck().lerp(self.surface_raised, t * strength)
    }

    /// Subtle translucent focus halo painted around a console fader cap when
    /// focused via keyboard navigation.
    #[must_use]
    pub fn console_fader_focus_halo(&self) -> Color {
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 56,
            Appearance::Dark => 68,
        })
    }

    /// Use the same resting tone as dropdowns on every settings card.
    #[must_use]
    pub const fn segmented_track(&self) -> Color {
        self.surface_control
    }

    /// A white capsule on light controls and a lighter neutral on dark controls.
    #[must_use]
    pub fn segmented_thumb(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface_raised,
            Appearance::Dark => self.surface_selected.lerp(self.text, 0.035),
        }
    }

    /// The Optics theme every Wavora widget inherits.
    ///
    /// Enables per-container auto-hide overlay scrollbars in Optics so each
    /// scroll area fades in and out independently on its own scroll activity or
    /// track hover without waking sibling or ancestor scrollbars.
    #[must_use]
    pub fn theme(&self) -> Theme {
        let base = self.appearance.preset();
        let thumb = self
            .text
            .with_alpha(if self.appearance == Appearance::Light {
                52
            } else {
                46
            });
        let thumb_hover = self
            .text
            .with_alpha(if self.appearance == Appearance::Light {
                96
            } else {
                92
            });
        base.with_bg(self.surface)
            .with_fg(self.text)
            .with_accent(self.accent)
            .with_border(self.border)
            .with_hover(Color::TRANSPARENT)
            .with_active(Color::TRANSPARENT)
            .with_disabled(self.text_tertiary)
            .with_error(self.danger)
            .with_success(self.success)
            .with_warning(self.warning)
            .with_surface(self.surface)
            .with_surface_sunken(self.surface_sunken)
            .with_surface_elevated(self.surface_raised)
            .with_overlay_shadow(self.elevation_popover())
            .with_font_size(type_scale::BODY)
            .with_corner_radius(radius::MD)
            .with_border_width(0.0)
            .with_scrollbar_width(SCROLLBAR_WIDTH)
            .with_scrollbar_radius(SCROLLBAR_RADIUS)
            .with_scrollbar_min_thumb_h(SCROLLBAR_MIN_THUMB_H)
            .with_scrollbar_edge_inset(SCROLLBAR_EDGE_INSET)
            .with_scrollbar_content_gap(SCROLLBAR_CONTENT_GAP)
            .with_scrollbar_track_color(Color::TRANSPARENT)
            .with_scrollbar_thumb_color(thumb)
            .with_scrollbar_thumb_hover_color(thumb_hover)
            .with_scrollbar_thumb_active_color(self.accent)
            .with_scrollbar_auto_hide(true)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_of(c: Color) -> [u8; 3] {
        [c.r(), c.g(), c.b()]
    }

    #[test]
    fn player_seek_track_separates_surface_and_progress() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [174, 111, 255]);
            assert!(contrast(rgb_of(p.album_text()), rgb_of(p.surface)) >= 4.5);
            for engagement in [0.0, 1.0] {
                let track = rgb_of(p.seek_track(engagement));
                assert!(contrast(track, rgb_of(p.surface)) >= 3.0);
                assert!(contrast(track, rgb_of(p.text)) >= 3.0);
            }
        }
    }

    #[test]
    fn tonal_roles_keep_contrast_through_hover_and_press() {
        for seed in [
            [0; 3],
            [255; 3],
            [1, 1, 2],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 250, 0],
            [174, 111, 255],
            [112, 246, 218],
        ] {
            for appearance in [Appearance::Light, Appearance::Dark] {
                let p = Palette::new(appearance, seed);
                for (hover, press) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
                    let primary = p.primary_fill(hover, press);
                    let selected = p.selected_fill(hover, press);
                    assert!(contrast(rgb_of(primary), rgb_of(p.on_accent)) >= 4.5);
                    for bg in [
                        selected,
                        p.surface_selected,
                        p.console_deck(),
                        p.console_display(),
                    ] {
                        assert!(
                            contrast(rgb_of(bg), rgb_of(p.accent_ink)) >= 4.5,
                            "{appearance:?} {seed:?} {bg:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn light_console_has_distinct_rails_caps_and_readouts() {
        let p = Palette::new(Appearance::Light, [174, 111, 255]);
        let deck = rgb_of(p.console_deck());
        let slot = rgb_of(p.console_fader_slot());
        let cap = rgb_of(p.console_fader_cap(0.0));
        assert!(contrast(deck, slot) >= 1.6);
        assert!(contrast(slot, cap) >= 2.5);
        assert!(contrast(deck, rgb_of(p.text_secondary)) >= 4.5);
        assert!(contrast(cap, rgb_of(p.console_fader_cap_line(true, true, 0.0))) >= 4.5);
        assert_eq!(p.console_strip_bg(0.0), p.console_deck());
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
                for bg in [p.surface, p.surface_card] {
                    let ratio = contrast(rgb_of(p.accent_ink), rgb_of(bg));
                    assert!(
                        ratio >= 4.5,
                        "{appearance:?} {accent:?}: accent ink {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn accent_ink_hover_increases_contrast_in_both_appearances() {
        for accent in [
            [112, 246, 218],
            [255, 214, 90],
            [96, 120, 255],
            [255, 96, 160],
        ] {
            let dark = Palette::new(Appearance::Dark, accent);
            let dark_base_l = luminance(rgb_of(dark.accent_ink));
            let dark_hover_l = luminance(rgb_of(dark.accent_ink_hover));
            assert!(
                dark_hover_l > dark_base_l,
                "Dark {accent:?}: hover luminance {dark_hover_l:.3} should lift above {dark_base_l:.3}"
            );
            assert!(contrast(rgb_of(dark.accent_ink_hover), rgb_of(dark.surface)) >= 4.5);

            let light = Palette::new(Appearance::Light, accent);
            let light_base_l = luminance(rgb_of(light.accent_ink));
            let light_hover_l = luminance(rgb_of(light.accent_ink_hover));
            assert!(
                light_hover_l < light_base_l,
                "Light {accent:?}: hover luminance {light_hover_l:.3} should deepen below {light_base_l:.3}"
            );
            assert!(contrast(rgb_of(light.accent_ink_hover), rgb_of(light.surface)) >= 4.5);
        }
    }

    #[test]
    fn on_accent_picks_the_readable_ink() {
        let light_accent = Palette::new(Appearance::Dark, [112, 246, 218]);
        assert_eq!(rgb_of(light_accent.on_accent), [18, 20, 24]);
        let deep_accent = Palette::new(Appearance::Light, [40, 60, 200]);
        assert_eq!(rgb_of(deep_accent.on_accent), [255, 255, 255]);
    }

    #[test]
    fn fields_lift_above_panels_and_forms_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [174, 111, 255]);
            let rest = p.input_fill(0.0, 0.0);
            let hover = p.input_fill(0.0, 1.0);
            let focus = p.input_fill(1.0, 0.0);
            for parent in [p.surface, p.form_surface()] {
                assert!(luminance(rgb_of(rest)) > luminance(rgb_of(parent)));
            }
            assert!(luminance(rgb_of(hover)) > luminance(rgb_of(rest)));
            assert!(luminance(rgb_of(focus)) > luminance(rgb_of(hover)));
            assert_eq!(focus, p.input_fill(1.0, 1.0));
            for fill in [rest, hover, focus] {
                assert!(contrast(rgb_of(p.text_secondary), rgb_of(fill)) >= 4.5);
            }
        }
    }

    #[test]
    fn stage_contours_protect_glyphs_without_tinting_the_backdrop() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [174, 111, 255]);
            assert_eq!(p.stage_contour(255), (0.0, Color::TRANSPARENT));
            assert!(contrast(rgb_of(p.stage_ink(255)), rgb_of(p.curtain_base())) >= 7.0);
            assert_eq!(
                p.over_vfx(StageTextEdge::default()).stage_contour(255),
                (0.0, Color::TRANSPARENT)
            );
            let halo = p.over_vfx(StageTextEdge::SoftHalo).stage_contour(255);
            let thin = p.over_vfx(StageTextEdge::ThinOutline).stage_contour(255);
            let live = p.over_vfx(StageTextEdge::HighContrast);
            assert!(halo.1.a() > 0 && halo.1.a() < thin.1.a());
            assert!(thin.0 > 0.0 && thin.0 < live.stage_contour(255).0);
            assert_eq!(live.curtain_base(), p.curtain_base());
            assert_eq!(live.stage_contour(0).1.a(), 0);
            assert!(live.stage_contour(100).1.a() < live.stage_contour(255).1.a());
            for frame in [[0; 3], [128; 3], [255; 3]] {
                let edge = composite_linear(frame, live.stage_contour(255).1);
                assert!(contrast(rgb_of(live.stage_ink(255)), edge) >= 4.5);
            }
        }
    }

    #[test]
    fn light_surfaces_leave_room_for_elevation() {
        let p = Palette::new(Appearance::Light, [174, 111, 255]);
        let levels = [
            p.surface_sunken,
            p.canvas,
            p.surface,
            p.surface_card,
            p.surface_raised,
        ];
        for pair in levels.windows(2) {
            assert!(luminance(rgb_of(pair[1])) - luminance(rgb_of(pair[0])) >= 0.035);
        }
        assert!(luminance(rgb_of(p.surface_raised)) < 1.0);
        assert_eq!(p.curtain_base(), p.surface_card);
        assert_eq!(p.stage_ink(255), p.text);
        assert_eq!(p.stage_ink(0).a(), 0);
    }

    #[test]
    fn input_fills_are_independent_of_artwork_accent() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let a = Palette::new(appearance, [112, 246, 218]);
            let b = Palette::new(appearance, [255, 96, 160]);
            for (focus, hover) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0)] {
                assert_eq!(a.input_fill(focus, hover), b.input_fill(focus, hover));
            }
        }
    }

    #[test]
    fn surface_sunken_is_visibly_deeper_than_surface_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let surface_l = luminance(rgb_of(p.surface));
            let sunken_l = luminance(rgb_of(p.surface_sunken));
            let canvas_l = luminance(rgb_of(p.canvas));
            assert!(
                sunken_l < canvas_l && canvas_l < surface_l,
                "{appearance:?}: expected well {sunken_l:.4} < canvas {canvas_l:.4} < panel {surface_l:.4}"
            );
            assert_eq!(p.theme().surface_sunken(), p.surface_sunken);
            // Enforce meaningful per-channel tonal separation so borderless
            // artwork wells never blend into their parent card.
            let channel_delta = rgb_of(p.surface)
                .into_iter()
                .zip(rgb_of(p.surface_sunken))
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap_or(0);
            assert!(
                channel_delta >= 7,
                "{appearance:?}: surface vs surface_sunken channel delta {channel_delta} is too small"
            );
            assert_ne!(
                p.surface_control, p.surface,
                "{appearance:?}: surface_control must separate from surface"
            );
            assert_ne!(
                p.surface_control, p.surface_raised,
                "{appearance:?}: surface_control must separate from surface_raised"
            );
            let raised_control_delta = rgb_of(p.surface_raised)
                .into_iter()
                .zip(rgb_of(p.surface_control))
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap_or(0);
            assert!(
                raised_control_delta >= 7,
                "{appearance:?}: surface_raised vs surface_control channel delta {raised_control_delta} is too small"
            );
            assert!(
                contrast(rgb_of(p.text), rgb_of(p.surface_control)) >= 7.0,
                "{appearance:?}: text must meet 7.0:1 on surface_control"
            );
            assert!(
                contrast(rgb_of(p.text_secondary), rgb_of(p.surface_control)) >= 4.5,
                "{appearance:?}: text_secondary must meet 4.5:1 on surface_control"
            );
        }
    }

    #[test]
    fn flat_cards_separate_from_shell_and_controls() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let card = luminance(rgb_of(p.surface_card));
            assert!(card > luminance(rgb_of(p.surface)));
            let control = luminance(rgb_of(p.surface_control));
            let selected = luminance(rgb_of(p.surface_selected));
            match appearance {
                Appearance::Dark => {
                    assert!(control > card);
                    assert!(selected > control);
                }
                Appearance::Light => {
                    assert!(control < card);
                    assert!(selected < control);
                }
            }
            let control_selected_delta = rgb_of(p.surface_control)
                .into_iter()
                .zip(rgb_of(p.surface_selected))
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap_or(0);
            assert!(
                control_selected_delta >= 7,
                "{appearance:?}: surface_control vs surface_selected channel delta {control_selected_delta} is too small"
            );
            assert!(
                contrast(rgb_of(p.text), rgb_of(p.surface_selected)) >= 7.0,
                "{appearance:?}: text must meet 7.0:1 on surface_selected"
            );
            assert!(
                contrast(rgb_of(p.text_secondary), rgb_of(p.surface_selected)) >= 3.0,
                "{appearance:?}: secondary icon/text must meet 3.0:1 on surface_selected"
            );
        }
    }

    #[test]
    fn body_text_meets_contrast_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            for bg in [p.surface, p.surface_card] {
                assert!(contrast(rgb_of(p.text), rgb_of(bg)) >= 7.0);
                assert!(contrast(rgb_of(p.text_secondary), rgb_of(bg)) >= 4.5);
            }
        }
    }

    #[test]
    fn accent_drives_the_theme_accent() {
        let theme = Palette::new(Appearance::Dark, [112, 246, 218]).theme();
        assert_eq!(theme.accent(), Color::rgba(112, 246, 218, 255));
    }

    #[test]
    fn menu_highlight_separates_from_the_panel_without_changing_global_washes() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let palette = Palette::new(appearance, [112, 246, 218]);
            let style = palette.menu_style().raw();
            assert_eq!(palette.theme().hover(), Color::TRANSPARENT);
            let hover = palette.surface_control.lerp(palette.surface_selected, 0.5);
            assert_eq!(style.bg_hover, hover.raw());
            assert_eq!(style.bg_pressed, palette.surface_selected.raw());
            assert!(contrast(rgb_of(hover), rgb_of(palette.surface_raised)) > 1.15);
            assert!(contrast(rgb_of(hover), rgb_of(palette.text)) >= 4.5);
        }
    }

    #[test]
    fn scrollbar_theme_enables_auto_hide_and_stays_slim() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let palette = Palette::new(appearance, [112, 246, 218]);
            let theme = palette.theme();
            assert_eq!(theme.scrollbar_width(), 4.0);
            assert_eq!(theme.scrollbar_radius(), 2.0);
            assert_eq!(theme.scrollbar_edge_inset(), space::XS);
            assert_eq!(theme.scrollbar_content_gap(), space::SM);

            assert!(theme.scrollbar_auto_hide());
            let raw = theme.raw();
            // Track is always transparent; Optics handles per-container fade.
            assert_eq!(raw.color_scrollbar_track >> 24, 0);
            let thumb_alpha = raw.color_scrollbar_thumb >> 24;
            let hover_alpha = raw.color_scrollbar_thumb_hover >> 24;
            assert!(thumb_alpha > 0 && thumb_alpha < hover_alpha);
        }
    }

    #[test]
    fn artwork_scrim_preserves_contrast_over_extreme_covers() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let alpha = f32::from(p.artwork_scrim.a()) / 255.0;
            assert!(
                alpha > 0.4 && alpha < 0.75,
                "{appearance:?}: artwork_scrim alpha ({alpha:.2}) should visibly dim covers without hiding them"
            );
            let scrim_rgb = rgb_of(p.artwork_scrim);
            let fg_rgb = rgb_of(p.on_artwork_scrim);
            for cover_rgb in [[255, 255, 255], [0, 0, 0]] {
                let composited = mix(cover_rgb, scrim_rgb, alpha);
                assert!(
                    contrast(fg_rgb, composited) >= 4.5,
                    "{appearance:?}: on_artwork_scrim must meet 4.5:1 over cover {cover_rgb:?} (composited {composited:?})"
                );
            }
        }
    }

    /// Composite an RGBA wash over an opaque sRGB ground in linear light,
    /// matching GPU sRGB render-target alpha blending.
    fn composite_linear(ground: [u8; 3], overlay: Color) -> [u8; 3] {
        let s2l = |c: u8| {
            let v = f32::from(c) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let l2s = |v: f32| {
            let s = if v <= 0.003_130_8 {
                12.92 * v
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (s.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        let a = f32::from(overlay.a()) / 255.0;
        let fg = [overlay.r(), overlay.g(), overlay.b()];
        std::array::from_fn(|i| l2s(s2l(ground[i]) * (1.0 - a) + s2l(fg[i]) * a))
    }

    #[test]
    fn media_hover_is_neutral_and_selection_persists_through_press() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let a = Palette::new(appearance, [112, 246, 218]);
            let b = Palette::new(appearance, [160, 80, 230]);
            for (hover, pressed) in [(0., 0.), (0.5, 0.), (1., 0.), (1., 1.)] {
                assert_eq!(
                    a.media_fill(false, hover, pressed),
                    b.media_fill(false, hover, pressed)
                );
                assert_eq!(
                    a.media_fill(true, hover, pressed),
                    a.selected_fill(hover, pressed)
                );
                assert_ne!(
                    a.media_fill(true, hover, pressed),
                    b.media_fill(true, hover, pressed)
                );
            }
            assert_eq!(a.media_fill(false, 1., 0.), a.hover);
            assert_eq!(a.media_fill(false, 1., 1.), a.pressed);
        }
    }

    #[test]
    fn hover_stays_subordinate_to_selected_in_linear_blending() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            for ground in [
                rgb_of(p.surface),
                rgb_of(p.surface_card),
                rgb_of(p.surface_raised),
            ] {
                let hovered = composite_linear(ground, p.hover);
                let pressed = composite_linear(ground, p.pressed);
                let selected = rgb_of(p.surface_selected);

                let g_l = luminance(ground);
                let h_l = luminance(hovered);
                let pr_l = luminance(pressed);
                let s_l = luminance(selected);

                if appearance == Appearance::Dark {
                    assert!(
                        g_l < h_l && h_l < pr_l && h_l < s_l,
                        "Dark {ground:?}: expected resting ({g_l:.4}) < hover ({h_l:.4}) < pressed ({pr_l:.4}) and hover < selected ({s_l:.4})"
                    );
                } else {
                    assert!(
                        g_l > h_l && h_l > pr_l && h_l > s_l,
                        "Light {ground:?}: expected resting ({g_l:.4}) > hover ({h_l:.4}) > pressed ({pr_l:.4}) and hover > selected ({s_l:.4})"
                    );
                }
                assert!(
                    contrast(rgb_of(p.text), hovered) >= 7.0,
                    "{appearance:?}: primary text must meet 7.0:1 on hovered {ground:?}"
                );
                assert!(
                    contrast(rgb_of(p.text_secondary), hovered) >= 4.5,
                    "{appearance:?}: secondary text must meet 4.5:1 on hovered {ground:?}"
                );
            }
        }
    }

    #[test]
    fn hud_meter_roles_layer_cleanly_over_scrim() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(appearance, [112, 246, 218]);
            assert!(p.hud_track().a() < p.hud_trail(p.hud_loudness_bar()).a());
            assert!(p.hud_trail(p.hud_loudness_bar()).a() < p.hud_loudness_bar().a());
            assert!(p.hud_label().a() < p.on_artwork_scrim.a());
            assert!(p.hud_peak().a() >= 220);
            assert_ne!(p.hud_loudness_bar(), p.hud_pitch_bar());
            assert_ne!(p.hud_pitch_bar(), p.hud_onset_bar());
        }
    }

    #[test]
    fn segmented_roles_separate_cleanly_and_meet_contrast() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let track = rgb_of(p.segmented_track());
            let thumb = rgb_of(p.segmented_thumb());
            let active_ink = rgb_of(p.text);

            assert_eq!(track, rgb_of(p.surface_control));
            assert!(contrast(rgb_of(p.text_secondary), track) >= 4.5);
            assert!(luminance(thumb) > luminance(track));
            assert!(contrast(thumb, track) >= 1.12);
            let ratio = contrast(active_ink, thumb);
            assert!(
                ratio >= 7.0,
                "{appearance:?}: segmented active text contrast {ratio:.2}:1 < 7.0:1"
            );
        }
    }

    #[test]
    fn fader_track_cap_and_fill_separate_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            for accent in [[112, 246, 218], [170, 104, 255], [0; 3], [255; 3]] {
                let p = Palette::new(appearance, accent);
                let track = rgb_of(p.console_fader_slot());
                let card = rgb_of(p.surface_card);
                let cap = rgb_of(p.console_fader_cap(0.0));
                let hover = rgb_of(p.console_fader_cap(1.0));
                match appearance {
                    Appearance::Dark => assert!(luminance(track) > luminance(card)),
                    Appearance::Light => assert!(luminance(track) < luminance(card)),
                }
                assert!(contrast(track, card) >= 1.2);
                assert!(contrast(cap, track) >= 1.3);
                assert!(contrast(hover, track) > contrast(cap, track));
                for emphasis in [0.0, 1.0] {
                    let fill = rgb_of(p.console_fader_fill(true, emphasis));
                    assert!(contrast(fill, track) >= 3.0);
                }
            }
        }
    }

    #[test]
    fn console_fader_cap_separates_from_all_parent_surfaces() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let cap = rgb_of(p.console_fader_cap(0.0));
            for (name, bg) in [
                ("surface", rgb_of(p.surface)),
                ("surface_card", rgb_of(p.surface_card)),
                ("surface_raised", rgb_of(p.surface_raised)),
                ("surface_sunken", rgb_of(p.surface_sunken)),
            ] {
                let delta = cap
                    .into_iter()
                    .zip(bg)
                    .map(|(a, b)| a.abs_diff(b))
                    .max()
                    .unwrap_or(0);
                assert!(
                    delta >= 16,
                    "{appearance:?}: console_fader_cap vs {name} channel delta {delta} is too small"
                );
            }
        }
    }
}
