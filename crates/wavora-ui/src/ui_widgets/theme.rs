//! Wavora's semantic palette and its mapping onto the Optics theme.
//!
//! Product code never writes an RGB literal: it asks the [`Palette`] for a
//! role (`text_secondary`, `surface_raised`, `accent_soft`, …). The palette is
//! resolved once per frame from the user's [`Appearance`] and the accent of
//! the active visual theme, so light/dark and personalization stay in one
//! place.

use optics_ui::{Color, Shadow, Theme};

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
    /// Recessed wells inside `surface`: search/text inputs and artwork placeholders.
    /// Strictly deeper in luminance than `surface` in both appearances so inputs
    /// separate cleanly without borders.
    pub surface_sunken: Color,
    /// Subtle tonal fill for resting controls inside `surface` (`Tone::Filled`
    /// buttons, chips, nested rows).
    pub surface_control: Color,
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
                let accent_ink = ink_for(accent, surface, [0, 0, 0], 4.5);
                Self {
                    appearance,
                    canvas: rgb([236, 238, 241]),
                    surface: rgb(surface),
                    surface_raised: rgb([255, 255, 255]),
                    surface_sunken: rgb([234, 237, 242]),
                    surface_control: rgb([238, 240, 244]),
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
                    accent_ink: rgb(accent_ink),
                    accent_ink_hover: rgb(mix(accent_ink, [0, 0, 0], 0.24)),
                    on_accent,
                    accent_soft: Color::rgba(accent[0], accent[1], accent[2], 46),
                    danger: rgb([214, 52, 72]),
                    success: rgb([22, 150, 96]),
                    warning: rgb([186, 120, 12]),
                    shadow: Color::rgba(18, 24, 38, 34),
                    artwork_scrim: Color::rgba(0, 0, 0, 140),
                    on_artwork_scrim: Color::rgba(255, 255, 255, 255),
                }
            }
            Appearance::Dark => {
                let surface = [21, 23, 28];
                let accent_ink = ink_for(accent, surface, [255, 255, 255], 4.5);
                Self {
                    appearance,
                    canvas: rgb([11, 12, 15]),
                    surface: rgb(surface),
                    surface_raised: rgb([30, 33, 40]),
                    surface_sunken: rgb([14, 15, 19]),
                    surface_control: rgb([39, 43, 52]),
                    surface_selected: rgb([48, 53, 64]),
                    tile: rgb([25, 27, 33]),
                    tile_selected: rgb([42, 46, 55]),
                    hover: Color::rgba(120, 132, 162, 10),
                    pressed: Color::rgba(120, 132, 162, 18),
                    border: Color::rgba(140, 154, 188, 16),
                    text: rgb([236, 238, 242]),
                    text_secondary: rgb([158, 164, 175]),
                    text_tertiary: rgb([110, 116, 128]),
                    accent: rgb(accent),
                    accent_ink: rgb(accent_ink),
                    accent_ink_hover: rgb(mix(accent_ink, [255, 255, 255], 0.28)),
                    on_accent,
                    accent_soft: Color::rgba(accent[0], accent[1], accent[2], 34),
                    danger: rgb([255, 99, 118]),
                    success: rgb([82, 214, 156]),
                    warning: rgb([244, 188, 92]),
                    shadow: Color::rgba(0, 0, 0, 150),
                    artwork_scrim: Color::rgba(0, 0, 0, 140),
                    on_artwork_scrim: Color::rgba(255, 255, 255, 255),
                }
            }
        }
    }

    /// Subtle tonal shift for an unfocused recessed input well on pointer-over.
    #[must_use]
    pub fn surface_sunken_hover(&self) -> Color {
        match self.appearance {
            Appearance::Light => rgb([229, 233, 239]),
            Appearance::Dark => rgb([17, 19, 24]),
        }
    }

    /// Subtle accent-tinted well fill when a recessed input holds keyboard focus,
    /// providing unmistakable borderless focus feedback (ADR-0009).
    #[must_use]
    pub fn surface_sunken_focus(&self) -> Color {
        let base = [
            self.surface_sunken.r(),
            self.surface_sunken.g(),
            self.surface_sunken.b(),
        ];
        let accent = [self.accent.r(), self.accent.g(), self.accent.b()];
        let blend = match self.appearance {
            Appearance::Light => 0.08,
            Appearance::Dark => 0.11,
        };
        rgb(mix(base, accent, blend))
    }

    /// Flat elevation for 2D flow panels (sidebar, main content, player bar,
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
            Appearance::Light => 64.0,
            Appearance::Dark => 96.0,
        };
        let alpha = (max_alpha * t).round().clamp(0.0, 255.0) as u8;
        Color::rgba(0, 0, 0, alpha)
    }

    /// Opaque stage ground beneath the Lyrics curtain's GPU VFX viewport so
    /// the underlying application shell never bleeds through during the slide.
    #[must_use]
    pub fn curtain_base(&self) -> Color {
        Color::rgb(6, 8, 12)
    }

    /// Translucent readability veil layered between the GPU VFX viewport and
    /// 2D Lyrics typography when the active VFX pack does not own the stage.
    #[must_use]
    pub fn curtain_veil(&self) -> Color {
        Color::rgba(6, 8, 12, 226)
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
        let offset_y = 10.0 + 6.0 * t;
        let blur = 26.0 + 14.0 * t;
        let spread = -2.0 - 2.0 * t;
        let alpha = (135.0 + 45.0 * t).round().clamp(0.0, 255.0) as u8;
        Shadow {
            offset_x: 0.0,
            offset_y,
            blur,
            spread,
            color: Color::rgba(0, 0, 0, alpha),
        }
    }

    /// Directional ambient edge bloom for one side of the floating stage album
    /// artwork. `edge` carries `[r, g, b, intensity]` sampled from that edge;
    /// dark/black edges (`intensity == 0`) return `Shadow::NONE` so they never
    /// cast muddy gray halos. Negative spread keeps each edge's glow cleanly
    /// localized to its own side without bleeding across opposite edges.
    #[must_use]
    pub fn stage_cover_edge_glow(&self, edge: [u8; 4], dir: (f32, f32), lift: f32) -> Shadow {
        let intensity = edge[3];
        if intensity == 0 {
            return Shadow::NONE;
        }
        let t = lift.clamp(0.0, 1.0);
        let strength = f32::from(intensity) / 255.0;
        let alpha = (strength * (14.0 + 10.0 * t)).round().clamp(0.0, 255.0) as u8;
        if alpha == 0 {
            return Shadow::NONE;
        }
        let reach = 4.0 + 2.0 * t;
        let blur = 16.0 + 6.0 * t;
        Shadow {
            offset_x: dir.0 * reach,
            offset_y: dir.1 * reach,
            blur,
            spread: -8.0,
            color: Color::rgba(edge[0], edge[1], edge[2], alpha),
        }
    }

    /// Default overlay elevation (popovers and menus).
    #[must_use]
    pub fn elevation(&self) -> Shadow {
        self.elevation_popover()
    }

    /// Subtle elevation for lightweight overlays (tooltips and toasts).
    #[must_use]
    pub fn elevation_soft(&self) -> Shadow {
        self.elevation_tooltip()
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

    /// Deep recessed acoustic display well for the frequency response graph
    /// and live RTA spectrum backdrop.
    #[must_use]
    pub fn console_display(&self) -> Color {
        match self.appearance {
            Appearance::Light => rgb([226, 230, 237]),
            Appearance::Dark => rgb([9, 10, 14]),
        }
    }

    /// Subtle horizontal/vertical reference gridlines inside [`Self::console_display`].
    #[must_use]
    pub fn console_grid(&self) -> Color {
        self.text.with_alpha(match self.appearance {
            Appearance::Light => 18,
            Appearance::Dark => 14,
        })
    }

    /// Center `0 dB` datum line inside [`Self::console_display`].
    #[must_use]
    pub fn console_zero_line(&self) -> Color {
        self.text.with_alpha(match self.appearance {
            Appearance::Light => 48,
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

    /// Soft atmospheric halo painted beneath the active frequency response curve.
    #[must_use]
    pub fn console_curve_glow(&self, enabled: bool) -> Color {
        if !enabled {
            return Color::TRANSPARENT;
        }
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 36,
            Appearance::Dark => 52,
        })
    }

    /// Upper (curve-adjacent) translucent area fill between the curve and `0 dB`.
    #[must_use]
    pub fn console_curve_fill_near(&self, enabled: bool) -> Color {
        if !enabled {
            return self.text_tertiary.with_alpha(20);
        }
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 40,
            Appearance::Dark => 48,
        })
    }

    /// Lower (datum-adjacent) translucent area fill fading toward the `0 dB` baseline.
    #[must_use]
    pub fn console_curve_fill_far(&self, enabled: bool) -> Color {
        if !enabled {
            return self.text_tertiary.with_alpha(8);
        }
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 12,
            Appearance::Dark => 14,
        })
    }

    /// Ambient live real-time audio spectrum (RTA) bar fill behind the EQ curve.
    #[must_use]
    pub fn console_rta_bar(&self, enabled: bool) -> Color {
        if !enabled {
            return self.text_tertiary.with_alpha(18);
        }
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 26,
            Appearance::Dark => 30,
        })
    }

    /// Milled recessed groove for a console fader track.
    #[must_use]
    pub fn console_fader_slot(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.text.with_alpha(28),
            Appearance::Dark => rgb([7, 8, 11]),
        }
    }

    /// Scale tick marks flanking a console fader groove (`major` = `0 dB` datum).
    #[must_use]
    pub fn console_fader_tick(&self, major: bool) -> Color {
        let alpha = match (self.appearance, major) {
            (Appearance::Light, true) => 62,
            (Appearance::Light, false) => 24,
            (Appearance::Dark, true) => 54,
            (Appearance::Dark, false) => 20,
        };
        self.text.with_alpha(alpha)
    }

    /// Tactile rounded-rectangular console fader cap surface.
    ///
    /// Tuned to maintain clear tonal separation from `surface_raised`,
    /// `surface`, and `surface_sunken` in both appearances.
    #[must_use]
    pub fn console_fader_cap(&self, emphasis: f32) -> Color {
        let t = emphasis.clamp(0.0, 1.0);
        match self.appearance {
            Appearance::Light => rgb([214, 219, 228]).lerp(rgb([196, 203, 215]), t),
            Appearance::Dark => rgb([46, 51, 62]).lerp(rgb([64, 71, 86]), t),
        }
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
        if enabled && (active_value || t > 0.05) {
            self.accent_ink.lerp(self.accent_ink_hover, t * 0.5)
        } else {
            self.text_secondary
                .with_alpha(if enabled { 170 } else { 95 })
        }
    }

    /// Channel-strip background inside `surface_sunken`, lifting smoothly on
    /// band hover/drag so each vertical fader reads as an active console strip.
    #[must_use]
    pub fn console_strip_bg(&self, emphasis: f32) -> Color {
        let t = emphasis.clamp(0.0, 1.0);
        if t <= 0.001 {
            return self.surface_sunken;
        }
        let strength = match self.appearance {
            Appearance::Light => 0.55,
            Appearance::Dark => 0.38,
        };
        self.surface_sunken.lerp(self.surface_raised, t * strength)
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

    /// Mid-stop translucent area fill between the response curve and `0 dB`.
    #[must_use]
    pub fn console_curve_fill_mid(&self, enabled: bool) -> Color {
        if !enabled {
            return self.text_tertiary.with_alpha(13);
        }
        self.accent.with_alpha(match self.appearance {
            Appearance::Light => 24,
            Appearance::Dark => 28,
        })
    }

    /// Hardware status LED core color (Limiter / active indicator).
    #[must_use]
    pub fn console_led(&self, active: bool) -> Color {
        if active {
            self.accent_ink
        } else {
            self.text_tertiary.with_alpha(72)
        }
    }

    /// Subtle ambient halo ring around an illuminated hardware status LED.
    #[must_use]
    pub fn console_led_glow(&self, active: bool) -> Color {
        if active {
            self.accent.with_alpha(match self.appearance {
                Appearance::Light => 46,
                Appearance::Dark => 56,
            })
        } else {
            Color::TRANSPARENT
        }
    }

    // ---- Segmented control (recessed pill trough + neutral sliding capsule) -

    /// Recessed tonal trough behind a segmented control (`kit::segmented`),
    /// sitting deeper than both `surface` and `surface_raised` in both
    /// appearances so the control reads as a cohesive milled well without
    /// borders.
    #[must_use]
    pub const fn segmented_track(&self) -> Color {
        self.surface_sunken
    }

    /// Deeper recessed trough for segmented controls resting directly on a
    /// `surface_sunken` panel (such as the Visuals inspector), keeping clear
    /// figure–ground separation in both appearances.
    #[must_use]
    pub fn segmented_track_on_sunken(&self) -> Color {
        match self.appearance {
            Appearance::Light => rgb([220, 224, 232]),
            Appearance::Dark => rgb([9, 10, 14]),
        }
    }

    /// Neutral elevated sliding capsule fill for the active segment, lifted
    /// cleanly above [`Self::segmented_track`] purely through semantic tonal
    /// luminance without borders, glow rims, or accent tinting (ADR-0009).
    #[must_use]
    pub const fn segmented_thumb(&self) -> Color {
        match self.appearance {
            Appearance::Light => self.surface_raised,
            Appearance::Dark => self.surface_selected,
        }
    }

    /// The Optics theme every Wavora widget inherits.
    ///
    /// Enables per-container auto-hide overlay scrollbars in Optics so each
    /// scroll area fades in and out independently on its own scroll activity or
    /// track hover without waking sibling or ancestor scrollbars.
    #[must_use]
    pub fn theme(&self) -> Theme {
        let base = match self.appearance {
            Appearance::Light => Theme::light(),
            Appearance::Dark => Theme::dark(),
        };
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
        let light_accent = Palette::new(Appearance::Light, [112, 246, 218]);
        assert_eq!(rgb_of(light_accent.on_accent), [18, 20, 24]);
        let deep_accent = Palette::new(Appearance::Light, [40, 60, 200]);
        assert_eq!(rgb_of(deep_accent.on_accent), [255, 255, 255]);
    }

    #[test]
    fn surface_sunken_is_visibly_deeper_than_surface_in_both_appearances() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let surface_l = luminance(rgb_of(p.surface));
            let sunken_l = luminance(rgb_of(p.surface_sunken));
            assert!(
                sunken_l < surface_l,
                "{appearance:?}: surface_sunken ({sunken_l:.4}) must be deeper than surface ({surface_l:.4})"
            );
            // Enforce meaningful per-channel tonal separation so borderless
            // input wells never blend into their parent card.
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
                p.surface_sunken,
                p.surface_sunken_hover(),
                "{appearance:?}: hover well must differ from resting surface_sunken"
            );
            assert_ne!(
                p.surface_sunken,
                p.surface_sunken_focus(),
                "{appearance:?}: focus well must differ from resting surface_sunken"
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
    fn hover_stays_subordinate_to_selected_in_linear_blending() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            for ground in [rgb_of(p.surface), rgb_of(p.surface_raised)] {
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
            let sunken_track = rgb_of(p.segmented_track_on_sunken());
            let thumb = rgb_of(p.segmented_thumb());
            let active_ink = rgb_of(p.text);

            assert_ne!(track, thumb);
            assert!(
                luminance(sunken_track) < luminance(rgb_of(p.surface_sunken)),
                "{appearance:?}: segmented_track_on_sunken must be deeper than surface_sunken"
            );
            assert!(
                luminance(thumb) > luminance(track),
                "{appearance:?}: segmented thumb must lift above recessed track"
            );
            let ratio = contrast(active_ink, thumb);
            assert!(
                ratio >= 7.0,
                "{appearance:?}: segmented active text contrast {ratio:.2}:1 < 7.0:1"
            );
        }
    }

    #[test]
    fn console_fader_cap_separates_from_all_parent_surfaces() {
        for appearance in [Appearance::Light, Appearance::Dark] {
            let p = Palette::new(appearance, [112, 246, 218]);
            let cap = rgb_of(p.console_fader_cap(0.0));
            for (name, bg) in [
                ("surface", rgb_of(p.surface)),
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
