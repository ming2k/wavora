//! Wavora Glyphs: the product icon registry.
//!
//! Optics v0.0.88+ carries no format parsers (Optics ADR-0174): Wavora embeds
//! its SVG icon assets at compile time, decodes them into format-agnostic
//! vector commands via [`vector`], and registers them per `portico_app::ui::Ui`
//! context in [`Icons::register`].
//!
//! Every glyph is named once, in the [`glyphs!`] table below, which generates
//! the [`Glyph`] enum, the embedded sources, and the registration order — so a
//! glyph cannot be declared without an asset, registered twice, or forgotten
//! by `unregister`. The drawing rules live in `assets/icons/README.md` and the
//! geometry in `tools/icons/generate.py`.

mod vector;

use portico_app::ui::{IconId, UiContext};

macro_rules! asset {
    (outline, $file:literal) => {
        include_str!(concat!("../../../../assets/icons/outline/", $file, ".svg"))
    };
    (solid, $file:literal) => {
        include_str!(concat!("../../../../assets/icons/solid/", $file, ".svg"))
    };
}

/// `(primary, solid)` sources for one glyph. A glyph drawn only filled
/// (transport controls) uses its solid file as the primary form.
macro_rules! sources {
    ($file:literal, outline) => {
        (asset!(outline, $file), None)
    };
    ($file:literal, solid) => {
        (asset!(solid, $file), None)
    };
    ($file:literal, outline + solid) => {
        (asset!(outline, $file), Some(asset!(solid, $file)))
    };
}

macro_rules! glyphs {
    ($( $(#[$doc:meta])* $variant:ident => $file:literal : $kind:ident $(+ $more:ident)? ),+ $(,)?) => {
        /// A named icon in the Wavora Glyphs set.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Glyph {
            $($(#[$doc])* $variant),+
        }

        impl Glyph {
            /// Every glyph, in registration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Asset file stem under `assets/icons/{outline,solid}/`.
            #[must_use]
            pub const fn file(self) -> &'static str {
                match self {
                    $(Self::$variant => $file),+
                }
            }

            const fn sources(self) -> (&'static str, Option<&'static str>) {
                match self {
                    $(Self::$variant => sources!($file, $kind $(+ $more)?)),+
                }
            }
        }
    };
}

glyphs! {
    // Destinations
    Home => "home": outline + solid,
    /// Songs: the full local catalogue.
    Music => "music": outline + solid,
    Album => "album": outline + solid,
    /// The Visual Stage.
    Stage => "stage": outline + solid,
    Heart => "heart": outline + solid,
    Clock => "clock": outline + solid,
    /// Watched library folders: where offline music lives.
    Folder => "folder": outline + solid,
    Artist => "artist": outline,
    Playlist => "playlist": outline + solid,
    Settings => "settings": outline + solid,
    // Player
    Play => "play": solid,
    Pause => "pause": solid,
    SkipBack => "skip-back": solid,
    SkipForward => "skip-forward": solid,
    Shuffle => "shuffle": outline,
    Repeat => "repeat": outline,
    RepeatOne => "repeat-one": outline,
    VolumeHigh => "volume-high": outline,
    VolumeLow => "volume-low": outline,
    VolumeMute => "volume-mute": outline,
    Lyrics => "lyrics": outline,
    Queue => "queue": outline,
    Speed => "speed": outline,
    Waveform => "waveform": outline,
    DiscPlay => "disc-play": outline,
    // Actions
    Search => "search": outline,
    Plus => "plus": outline,
    X => "x": outline,
    Check => "check": outline,
    ChevronLeft => "chevron-left": outline,
    ChevronRight => "chevron-right": outline,
    ChevronDown => "chevron-down": outline,
    ChevronUp => "chevron-up": outline,
    More => "more": outline,
    Trash => "trash": outline,
    Edit => "edit": outline,
    Refresh => "refresh": outline,
    RotateCcw => "rotate-ccw": outline,
    Sliders => "sliders": outline,
    FolderPlus => "folder-plus": outline,
    PlaylistPlus => "playlist-plus": outline,
    Image => "image": outline,
    Sun => "sun": outline,
    Moon => "moon": outline,
    Monitor => "monitor": outline,
    Info => "info": outline,
    Alert => "alert": outline,
    Globe => "globe": outline,
    ArrowUp => "arrow-up": outline,
    ArrowDown => "arrow-down": outline,
    External => "external": outline,
    Maximize => "maximize": outline,
    Minimize => "minimize": outline,
    WindowMinimize => "window-minimize": outline,
    WindowMaximize => "window-maximize": outline,
    WindowRestore => "window-restore": outline,
    Copy => "copy": outline,
    Palette => "palette": outline,
    /// The brand mark's waveform W.
    Wavora => "wavora": outline,
}

const GLYPH_COUNT: usize = Glyph::ALL.len();

/// Registered glyphs for one `portico_app::ui::Ui` context.
///
/// `Copy` so frame builders can thread it across nested closures without
/// borrowing conflicts. [`Icons::EMPTY`] resolves every glyph to "no icon".
#[derive(Debug, Clone, Copy)]
pub struct Icons {
    primary: [IconId; GLYPH_COUNT],
    solid: [IconId; GLYPH_COUNT],
}

impl Default for Icons {
    fn default() -> Self {
        Self::EMPTY
    }
}

fn register_svg(ui: &mut UiContext<'_>, svg: &str) -> Option<IconId> {
    let decoded = vector::decode(svg).ok()?;
    ui.register_icon(&decoded.to_vector_icon())
}

impl Icons {
    /// An empty table with no registered glyphs.
    pub const EMPTY: Self = Self {
        primary: [IconId::NONE; GLYPH_COUNT],
        solid: [IconId::NONE; GLYPH_COUNT],
    };

    /// Decode and register every glyph on `ui`.
    #[must_use]
    pub fn register(ui: &mut UiContext<'_>) -> Self {
        let mut icons = Self::EMPTY;
        for (index, glyph) in Glyph::ALL.iter().enumerate() {
            let (primary, solid) = glyph.sources();
            icons.primary[index] = register_svg(ui, primary).unwrap_or(IconId::NONE);
            icons.solid[index] = solid
                .and_then(|svg| register_svg(ui, svg))
                .unwrap_or(IconId::NONE);
        }
        icons
    }

    /// Release every glyph registered on `ui`.
    pub fn unregister(&self, ui: &mut UiContext<'_>) {
        for id in self.primary.iter().chain(self.solid.iter()) {
            if !id.is_none() {
                ui.unregister_icon(*id);
            }
        }
    }

    /// The glyph's primary form (outline, or solid for filled-only glyphs).
    #[must_use]
    pub fn get(&self, glyph: Glyph) -> IconId {
        self.primary[glyph as usize]
    }

    /// The glyph's solid form, falling back to the primary one.
    #[must_use]
    pub fn solid(&self, glyph: Glyph) -> IconId {
        let solid = self.solid[glyph as usize];
        if solid.is_none() {
            self.get(glyph)
        } else {
            solid
        }
    }

    /// Solid when `filled` (a selected destination), primary otherwise.
    #[must_use]
    pub fn pick(&self, glyph: Glyph, filled: bool) -> IconId {
        if filled {
            self.solid(glyph)
        } else {
            self.get(glyph)
        }
    }

    /// Whether `glyph` resolved to a registered icon.
    #[must_use]
    pub fn has(&self, glyph: Glyph) -> bool {
        !self.get(glyph).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_decodes_and_registers() {
        let mut ui = portico_app::ui::Ui::headless().expect("headless ui");
        let icons = Icons::register(&mut ui);
        for glyph in Glyph::ALL {
            assert!(icons.has(*glyph), "{} failed to register", glyph.file());
            if glyph.sources().1.is_some() {
                assert_ne!(
                    icons.solid(*glyph),
                    icons.get(*glyph),
                    "{} declares a solid form that did not register",
                    glyph.file()
                );
            }
        }
        icons.unregister(&mut ui);
    }

    #[test]
    fn every_asset_follows_the_grid() {
        for glyph in Glyph::ALL {
            let (primary, solid) = glyph.sources();
            for svg in std::iter::once(primary).chain(solid) {
                assert!(
                    svg.contains(r#"viewBox="0 0 24 24""#),
                    "{} must be drawn on the 24-unit grid",
                    glyph.file()
                );
                let root = svg.lines().next().unwrap_or("");
                if root.contains(r#"fill="currentColor""#) {
                    assert!(
                        !root.contains("stroke="),
                        "{} solid root must be pure fill without stroke doubling",
                        glyph.file()
                    );
                }
                if svg.contains(r#"stroke="currentColor""#) {
                    assert!(
                        svg.contains(r#"stroke-linecap="round""#)
                            && svg.contains(r#"stroke-linejoin="round""#),
                        "{} strokes must use round caps and joins (Optics strokes round)",
                        glyph.file()
                    );
                }
            }
        }
    }

    #[test]
    fn missing_glyphs_resolve_to_no_icon() {
        assert_eq!(Icons::EMPTY.get(Glyph::Play), IconId::NONE);
        assert_eq!(Icons::EMPTY.pick(Glyph::Home, true), IconId::NONE);
    }

    #[test]
    fn decoded_icons_have_no_fill_stroke_doubling_and_stay_in_canvas() {
        use vector::PathCmd;

        let cmd_bits = |c: &PathCmd| match *c {
            PathCmd::Move(x, y) => (0u8, [x.to_bits(), y.to_bits(), 0, 0, 0, 0]),
            PathCmd::Line(x, y) => (1u8, [x.to_bits(), y.to_bits(), 0, 0, 0, 0]),
            PathCmd::Quad(cx, cy, x, y) => (
                2u8,
                [cx.to_bits(), cy.to_bits(), x.to_bits(), y.to_bits(), 0, 0],
            ),
            PathCmd::Cubic(c1x, c1y, c2x, c2y, x, y) => (
                3u8,
                [
                    c1x.to_bits(),
                    c1y.to_bits(),
                    c2x.to_bits(),
                    c2y.to_bits(),
                    x.to_bits(),
                    y.to_bits(),
                ],
            ),
            PathCmd::Close => (4u8, [0; 6]),
            PathCmd::Circle(cx, cy, r) => (5u8, [cx.to_bits(), cy.to_bits(), r.to_bits(), 0, 0, 0]),
            PathCmd::Rect(x, y, w, h) => (
                6u8,
                [x.to_bits(), y.to_bits(), w.to_bits(), h.to_bits(), 0, 0],
            ),
        };

        for glyph in Glyph::ALL {
            let (primary, solid) = glyph.sources();
            for svg in std::iter::once(primary).chain(solid) {
                let decoded = vector::decode(svg).expect("valid glyph svg");
                for (i, run) in decoded.runs.iter().enumerate() {
                    for &cmd in &run.cmds {
                        let coords: &[f32] = match cmd {
                            PathCmd::Move(x, y) | PathCmd::Line(x, y) => &[x, y],
                            PathCmd::Quad(cx, cy, x, y) => &[cx, cy, x, y],
                            PathCmd::Rect(x, y, w, h) => &[x, y, w, h],
                            PathCmd::Cubic(c1x, c1y, c2x, c2y, x, y) => &[c1x, c1y, c2x, c2y, x, y],
                            PathCmd::Circle(cx, cy, r) => &[cx, cy, r],
                            PathCmd::Close => &[],
                        };
                        for &p in coords {
                            assert!(p.is_finite(), "{} has non-finite coord", glyph.file());
                        }
                        let endpoint = match cmd {
                            PathCmd::Move(x, y)
                            | PathCmd::Line(x, y)
                            | PathCmd::Quad(_, _, x, y)
                            | PathCmd::Cubic(_, _, _, _, x, y) => Some((x, y)),
                            _ => None,
                        };
                        if let Some((x, y)) = endpoint {
                            assert!(
                                (0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y),
                                "{} endpoint ({x}, {y}) outside 24x24 canvas",
                                glyph.file()
                            );
                        }
                    }
                    // No geometry may be emitted twice with both FILL and STROKE.
                    for other in &decoded.runs[i + 1..] {
                        if other.paint != run.paint && other.cmds.len() == run.cmds.len() {
                            let same = run
                                .cmds
                                .iter()
                                .zip(&other.cmds)
                                .all(|(a, b)| cmd_bits(a) == cmd_bits(b));
                            assert!(
                                !same,
                                "{} doubles FILL and STROKE on the same geometry",
                                glyph.file()
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn solid_cutout_glyphs_have_opposite_winding_counters() {
        use vector::{PaintMode, PathCmd};

        let signed_area = |pts: &[(f64, f64)]| -> f64 {
            let mut sum = 0.0;
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                sum += x0 * y1 - x1 * y0;
            }
            sum * 0.5
        };

        for glyph in [Glyph::Album, Glyph::Clock, Glyph::Settings] {
            let svg = glyph.sources().1.expect("solid svg");
            let decoded = vector::decode(svg).expect("valid solid svg");
            assert_eq!(
                decoded.runs.len(),
                1,
                "{} solid should be a single fill run",
                glyph.file()
            );
            assert_eq!(
                decoded.runs[0].paint,
                PaintMode::Fill,
                "{} solid must be pure fill",
                glyph.file()
            );

            let mut areas = Vec::new();
            let mut contour: Vec<(f64, f64)> = Vec::new();
            let mut cur = (0.0f64, 0.0f64);
            for &cmd in &decoded.runs[0].cmds {
                match cmd {
                    PathCmd::Move(x, y) => {
                        if contour.len() >= 3 {
                            areas.push(signed_area(&contour));
                        }
                        contour.clear();
                        cur = (f64::from(x), f64::from(y));
                        contour.push(cur);
                    }
                    PathCmd::Line(x, y) => {
                        cur = (f64::from(x), f64::from(y));
                        contour.push(cur);
                    }
                    PathCmd::Quad(x1, y1, x2, y2) => {
                        let (x1, y1) = (f64::from(x1), f64::from(y1));
                        let (x2, y2) = (f64::from(x2), f64::from(y2));
                        for step in 1..=8 {
                            let t = f64::from(step) / 8.0;
                            let mt = 1.0 - t;
                            let x = mt * mt * cur.0 + 2.0 * mt * t * x1 + t * t * x2;
                            let y = mt * mt * cur.1 + 2.0 * mt * t * y1 + t * t * y2;
                            contour.push((x, y));
                        }
                        cur = (x2, y2);
                    }
                    PathCmd::Cubic(x1, y1, x2, y2, x3, y3) => {
                        let (x1, y1) = (f64::from(x1), f64::from(y1));
                        let (x2, y2) = (f64::from(x2), f64::from(y2));
                        let (x3, y3) = (f64::from(x3), f64::from(y3));
                        for step in 1..=8 {
                            let t = f64::from(step) / 8.0;
                            let mt = 1.0 - t;
                            let x = mt * mt * mt * cur.0
                                + 3.0 * mt * mt * t * x1
                                + 3.0 * mt * t * t * x2
                                + t * t * t * x3;
                            let y = mt * mt * mt * cur.1
                                + 3.0 * mt * mt * t * y1
                                + 3.0 * mt * t * t * y2
                                + t * t * t * y3;
                            contour.push((x, y));
                        }
                        cur = (x3, y3);
                    }
                    PathCmd::Close => {
                        if contour.len() >= 3 {
                            areas.push(signed_area(&contour));
                        }
                        contour.clear();
                    }
                    PathCmd::Circle(..) | PathCmd::Rect(..) => {}
                }
            }
            assert_eq!(
                areas.len(),
                2,
                "{} solid should have outer + counter sub-paths, got {areas:?}",
                glyph.file()
            );
            assert!(
                areas[0] > 0.0 && areas[1] < 0.0,
                "{} solid outer must be CW (>0) and counter CCW (<0), got {areas:?}",
                glyph.file()
            );
        }
    }

    #[test]
    fn translucent_svg_color_lowers_to_straight_srgb() {
        let svg = r##"<svg viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" fill="#7884a2" fill-opacity="0.2"/></svg>"##;
        let decoded = vector::decode(svg).expect("decode translucent svg");
        assert_eq!(decoded.runs.len(), 1);
        assert_eq!(
            decoded.runs[0].color,
            vector::RunColor::Fixed(portico_app::ui::Color::rgba(0x78, 0x84, 0xa2, 51))
        );
    }
}
