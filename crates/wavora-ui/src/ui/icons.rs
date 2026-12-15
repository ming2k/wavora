//! Wavora Glyphs: the product icon registry.
//!
//! Optics v0.0.88+ carries no format parsers (Optics ADR-0174): Wavora embeds
//! its SVG icon assets at compile time, decodes them into format-agnostic
//! vector commands via [`vector`], and registers them per `optics_ui::Ui`
//! context in [`Icons::register`].
//!
//! Every glyph is named once, in the [`glyphs!`] table below, which generates
//! the [`Glyph`] enum, the embedded sources, and the registration order — so a
//! glyph cannot be declared without an asset, registered twice, or forgotten
//! by `unregister`. The drawing rules live in `assets/icons/README.md` and the
//! geometry in `tools/icons/generate.py`.

mod vector;

use optics_ui::Ui;
use optics_ui::sys::{optics_ui_icon_id, optics_ui_icon_paint};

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
    More => "more": outline,
    Trash => "trash": outline,
    Edit => "edit": outline,
    Refresh => "refresh": outline,
    Sliders => "sliders": outline,
    Grid => "grid": outline,
    List => "list": outline,
    FolderPlus => "folder-plus": outline,
    Drive => "drive": outline,
    Image => "image": outline,
    Sun => "sun": outline,
    Moon => "moon": outline,
    Monitor => "monitor": outline,
    Sidebar => "sidebar": outline,
    Info => "info": outline,
    Alert => "alert": outline,
    Globe => "globe": outline,
    ArrowUp => "arrow-up": outline,
    ArrowDown => "arrow-down": outline,
    External => "external": outline,
    Copy => "copy": outline,
    Palette => "palette": outline,
    /// The brand mark's waveform W.
    Wavora => "wavora": outline,
}

const GLYPH_COUNT: usize = Glyph::ALL.len();
const NONE: optics_ui_icon_id = optics_ui_icon_id::OPTICS_UI_ICON_NONE;

/// Registered glyphs for one `optics_ui::Ui` context.
///
/// `Copy` so frame builders can thread it across nested closures without
/// borrowing conflicts. [`Icons::EMPTY`] resolves every glyph to "no icon".
#[derive(Debug, Clone, Copy)]
pub struct Icons {
    primary: [optics_ui_icon_id; GLYPH_COUNT],
    solid: [optics_ui_icon_id; GLYPH_COUNT],
}

impl Default for Icons {
    fn default() -> Self {
        Self::EMPTY
    }
}

fn register_svg(ui: &mut Ui, svg: &str) -> Option<optics_ui_icon_id> {
    use optics_ui::sys::optics_ui_icon_cmd_kind as K;
    use optics_ui::{Color, IconPath, VectorIcon};

    let decoded = vector::decode(svg).ok()?;
    let mut icon = VectorIcon::new();
    for run in &decoded.runs {
        let start = run.first_cmd as usize;
        let end = start
            .saturating_add(run.count as usize)
            .min(decoded.cmds.len());
        let mut path = IconPath::new();
        for cmd in &decoded.cmds[start..end] {
            let p = cmd.params;
            path = match cmd.kind {
                K::OPTICS_UI_ICON_CMD_MOVE => path.move_to(p[0], p[1]),
                K::OPTICS_UI_ICON_CMD_LINE => path.line_to(p[0], p[1]),
                K::OPTICS_UI_ICON_CMD_QUAD => path.quad_to(p[0], p[1], p[2], p[3]),
                K::OPTICS_UI_ICON_CMD_CUBIC => path.cubic_to(p[0], p[1], p[2], p[3], p[4], p[5]),
                K::OPTICS_UI_ICON_CMD_CLOSE => path.close(),
                K::OPTICS_UI_ICON_CMD_CIRCLE => path.circle(p[0], p[1], p[2]),
                K::OPTICS_UI_ICON_CMD_RECT => path.rect(p[0], p[1], p[2], p[3]),
            };
        }
        let fixed = run.color != 0;
        let color = Color::from_raw(run.color);
        icon = match (run.paint, fixed) {
            (optics_ui_icon_paint::OPTICS_UI_ICON_PAINT_FILL, false) => icon.fill(path),
            (optics_ui_icon_paint::OPTICS_UI_ICON_PAINT_FILL, true) => {
                icon.fill_colored(path, color)
            }
            (_, false) => icon.stroke(path),
            (_, true) => icon.stroke_colored(path, color),
        };
    }
    ui.register_icon(&icon).map(optics_ui::IconId::raw)
}

impl Icons {
    /// An empty table with no registered glyphs.
    pub const EMPTY: Self = Self {
        primary: [NONE; GLYPH_COUNT],
        solid: [NONE; GLYPH_COUNT],
    };

    /// Decode and register every glyph on `ui`.
    #[must_use]
    pub fn register(ui: &mut Ui) -> Self {
        let mut icons = Self::EMPTY;
        for (index, glyph) in Glyph::ALL.iter().enumerate() {
            let (primary, solid) = glyph.sources();
            icons.primary[index] = register_svg(ui, primary).unwrap_or(NONE);
            icons.solid[index] = solid.and_then(|svg| register_svg(ui, svg)).unwrap_or(NONE);
        }
        icons
    }

    /// Release every glyph registered on `ui`.
    pub fn unregister(&self, ui: &mut Ui) {
        for id in self.primary.iter().chain(self.solid.iter()) {
            if *id != NONE {
                ui.unregister_icon(*id);
            }
        }
    }

    /// The glyph's primary form (outline, or solid for filled-only glyphs).
    #[must_use]
    pub fn get(&self, glyph: Glyph) -> optics_ui_icon_id {
        self.primary[glyph as usize]
    }

    /// The glyph's solid form, falling back to the primary one.
    #[must_use]
    pub fn solid(&self, glyph: Glyph) -> optics_ui_icon_id {
        let solid = self.solid[glyph as usize];
        if solid == NONE {
            self.get(glyph)
        } else {
            solid
        }
    }

    /// Solid when `filled` (a selected destination), primary otherwise.
    #[must_use]
    pub fn pick(&self, glyph: Glyph, filled: bool) -> optics_ui_icon_id {
        if filled {
            self.solid(glyph)
        } else {
            self.get(glyph)
        }
    }

    /// Whether `glyph` resolved to a registered icon.
    #[must_use]
    pub fn has(&self, glyph: Glyph) -> bool {
        self.get(glyph) != NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_decodes_and_registers() {
        let mut ui = Ui::headless().expect("headless ui");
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
                assert!(
                    svg.contains(r#"stroke-linecap="round""#)
                        && svg.contains(r#"stroke-linejoin="round""#),
                    "{} must use round caps and joins (Optics strokes round)",
                    glyph.file()
                );
            }
        }
    }

    #[test]
    fn missing_glyphs_resolve_to_no_icon() {
        assert_eq!(Icons::EMPTY.get(Glyph::Play), NONE);
        assert_eq!(Icons::EMPTY.pick(Glyph::Home, true), NONE);
    }
}
