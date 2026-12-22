//! Offline curated typeface registration for Wavora's artistic stages
//! (powered by Optics ADR-0208).

use optics_ui::{FontFaceDesc, FontFamily, Ui};
use std::cell::Cell;

const CORMORANT_GARAMOND_UPRIGHT: &[u8] =
    include_bytes!("../../../../assets/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf");

thread_local! {
    static STAGE_DISPLAY_FONT: Cell<FontFamily> = const { Cell::new(FontFamily::Serif) };
}

/// Registers Wavora's offline bundled editorial display font (`Cormorant Garamond`,
/// OFL 1.1 variable `wght` TTF) on `ui` with automatic `FontFamily::Serif`
/// CJK/system fallback, updating the main stage font slot.
pub fn register_stage_fonts(ui: &mut Ui) -> FontFamily {
    let family = register_stage_fonts_on(ui);
    STAGE_DISPLAY_FONT.with(|slot| slot.set(family));
    family
}

/// Registers the same bundled editorial display font on an auxiliary [`Ui`]
/// context (e.g. `StageCompositor`) without mutating the main window's
/// `STAGE_DISPLAY_FONT` thread-local handle.
pub fn register_stage_fonts_on(ui: &mut Ui) -> FontFamily {
    let faces = [FontFaceDesc::new(CORMORANT_GARAMOND_UPRIGHT)];
    ui.register_font_family(&faces, FontFamily::Serif)
        .unwrap_or(FontFamily::Serif)
}

/// Resets the thread-local stage font handle back to the built-in serif fallback
/// when the `Ui` context tears down.
pub fn reset_stage_fonts() {
    STAGE_DISPLAY_FONT.with(|slot| slot.set(FontFamily::Serif));
}

/// Active display typeface for the immersive Lyrics / Visual stage.
#[must_use]
pub fn stage_display_font() -> FontFamily {
    STAGE_DISPLAY_FONT.with(Cell::get)
}
