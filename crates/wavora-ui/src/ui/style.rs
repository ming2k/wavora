//! The frame's resolved palette.
//!
//! The palette is ambient for the whole build, like the Optics theme it
//! drives: `build` resolves it once from the appearance preference and the
//! active visual theme's accent and installs it here, and every component
//! reads roles from [`palette`] instead of carrying colour literals.

use std::cell::Cell;

use crate::ui_widgets::{Appearance, Palette};
use wavora_app::{App, AppearancePreference};
use wavora_visuals::visual_themes;

thread_local! {
    static PALETTE: Cell<Palette> = Cell::new(Palette::new(Appearance::Dark, [112, 246, 218]));
    static SYSTEM_DARK: Cell<bool> = const { Cell::new(true) };
}

/// The palette resolved for the frame being built.
#[must_use]
pub fn palette() -> Palette {
    PALETTE.get()
}

pub(super) fn install(palette: Palette) {
    PALETTE.set(palette);
}

/// Record the desktop's colour-scheme preference (the runner queries it at
/// start-up and whenever the portal reports a change).
pub fn set_system_prefers_dark(dark: bool) {
    SYSTEM_DARK.set(dark);
}

/// Resolve the user's appearance preference against the desktop.
#[must_use]
pub fn resolve_appearance(preference: AppearancePreference) -> Appearance {
    match preference {
        AppearancePreference::Light => Appearance::Light,
        AppearancePreference::Dark => Appearance::Dark,
        AppearancePreference::System => {
            if SYSTEM_DARK.get() {
                Appearance::Dark
            } else {
                Appearance::Light
            }
        }
    }
}

/// Accent RGB of the active bundled visual theme.
#[must_use]
pub fn theme_accent(theme_index: usize) -> [u8; 3] {
    let themes = visual_themes();
    themes[theme_index % themes.len()].preset().accent
}

/// The palette `app` paints with this frame.
#[must_use]
pub fn palette_for(app: &App) -> Palette {
    palette_for_accent(app, None)
}

/// The palette `app` paints with this frame, honoring an active VFX pack's
/// signature accent color when declared.
#[must_use]
pub fn palette_for_accent(app: &App, vfx_accent: Option<[u8; 3]>) -> Palette {
    Palette::new(
        resolve_appearance(app.appearance()),
        vfx_accent.unwrap_or_else(|| theme_accent(app.visual_stage.theme)),
    )
}
