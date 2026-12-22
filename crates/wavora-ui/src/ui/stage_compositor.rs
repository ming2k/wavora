//! Offscreen `HiDPI` compositor for full-scene VFX post-processing (ADR-0011).
//!
//! When a composable foreground/post-process overlay (`role = "overlay"`, e.g.
//! `rain-glass`) is active on the Lyrics Curtain, the true physical scene order
//! is:
//!
//! 1. **Pass 1 & 2 (GPU)**: `Backdrop` / `Stage` + optional `GPU Lyrics`
//! 2. **Stage UI Capture (Offscreen `HiDPI` Canvas)**: `Backdrop + GPU Lyrics` +
//!    readability veil + native UI Cover Card, Track Display, and Scrolling
//!    Lyrics
//! 3. **Pass 3 (GPU Post-Process)**: `Foreground Overlay` sampling the full
//!    captured scene at native physical resolution so raindrops / glass /
//!    atmosphere genuinely refract native lyrics and cover art
//! 4. **Interactive HUD Chrome (Main Window Frame)**: Collapse, Fullscreen,
//!    floating Overlay controls, toasts, and tooltips rendered crisp above the
//!    glass
//!
//! All GPU and UI resources are allocated lazily on first use and released
//! deterministically in `on_stop` before Optics tears down the device.

use std::ffi::c_void;

use optics_gfx::{Canvas, CanvasPassOptions, Device, Format, Image, ImageTarget, Surface};
use optics_ui::{Color, CursorHint, Frame, Input, Theme, Ui};

use crate::ui::icons::Icons;

/// Result of one offscreen stage UI capture.
pub(crate) struct StageCaptureResult {
    /// Sampleable `optics_gfx_image*` holding the composited `HiDPI` scene
    /// (`Backdrop + GPU Lyrics + Veil + Native Cover/Track/Lyrics`), valid
    /// until the next capture or resize.
    pub image: *mut c_void,
    /// Physical pixel dimensions `(width, height)` of `image`.
    pub phys_size: (u32, u32),
    /// Device-pixel ratio used to rasterize `image`.
    pub scale: f32,
    /// Cursor hint produced by interactive stage widgets (e.g. `Grabbing`
    /// while drag-seeking lyrics or `Pointer` over Split controls).
    pub cursor_hint: CursorHint,
    /// Whether any widget inside the offscreen stage [`Ui`] has an active
    /// transition/spring animation requiring another frame.
    pub anim_pending: bool,
}

/// Computes clamped physical pixel dimensions for an offscreen stage capture.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn compute_capture_phys_size(
    logical_width: f32,
    logical_height: f32,
    display_scale: f32,
) -> (u32, u32) {
    let scale = if display_scale.is_finite() && display_scale > 0.0 {
        display_scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let w = (logical_width.max(1.0) * scale).round() as u32;
    let h = (logical_height.max(1.0) * scale).round() as u32;
    (w.clamp(32, 4096), h.clamp(32, 4096))
}

/// Translates a window-space [`Input`] into curtain-local coordinates for the
/// offscreen stage [`Ui`].
///
/// When `suppress_pointer` is `true` (e.g. while the curtain is mid-flight or
/// the cursor is targeting floating HUD chrome above the glass), pointer hover
/// and press edges are masked so clicks on floating HUD buttons never bleed
/// into controls behind the glass.
#[must_use]
pub(crate) fn translate_stage_input(
    input: &Input,
    logical_width: f32,
    logical_height: f32,
    sheet_y: f32,
    suppress_pointer: bool,
) -> Input {
    let mut stage_input = input.clone();
    stage_input.set_display_size(logical_width, logical_height);
    if suppress_pointer {
        stage_input.set_cursor(-10_000.0, -10_000.0);
        stage_input.set_mouse_pressed(optics_ui::MouseButton::Left, false);
        stage_input.set_mouse_pressed(optics_ui::MouseButton::Right, false);
        stage_input.set_mouse_pressed(optics_ui::MouseButton::Middle, false);
    } else {
        let (cx, cy) = input.cursor();
        stage_input.set_cursor(cx, cy - sheet_y);
    }
    stage_input
}

/// Owns the offscreen `optics_ui::Ui`, offscreen GPU `Surface`/`Canvas`, and
/// render-target `Image` used to capture the native Lyrics Curtain stage before
/// Pass 3 (`Foreground Overlay`) runs.
///
/// Field drop order is significant: `canvas` drops before `surface`, and all
/// GPU resources drop before `ui` drops.
pub struct StageCompositor {
    canvas: Option<Canvas>,
    surface: Option<Surface>,
    capture_image: Option<Image>,
    phys_width: u32,
    phys_height: u32,
    scale: f32,
    icons: Icons,
    ui: Ui,
}

impl StageCompositor {
    /// Creates a new offscreen stage compositor bound to the host's GPU device.
    #[allow(unsafe_code)]
    pub(crate) fn new(device: &Device) -> Option<Self> {
        let mut ui = unsafe { Ui::with_device(device.as_raw().cast()) }.ok()?;
        let _ = crate::ui::fonts::register_stage_fonts_on(&mut ui);
        let icons = Icons::register(&mut ui);
        Some(Self {
            canvas: None,
            surface: None,
            capture_image: None,
            phys_width: 0,
            phys_height: 0,
            scale: 1.0,
            icons,
            ui,
        })
    }

    /// Releases only the full-screen GPU offscreen targets (`Canvas`, `Surface`,
    /// render-target `Image`) while keeping the lightweight `Ui` and registered
    /// fonts/icons alive for fast reopening of the Lyrics Curtain.
    pub(crate) fn release_targets(&mut self) {
        self.canvas = None;
        self.surface = None;
        self.capture_image = None;
        self.phys_width = 0;
        self.phys_height = 0;
    }

    /// Releases all GPU resources and unregisters icons from the offscreen UI
    /// before Optics tears down the device.
    pub(crate) fn release(&mut self) {
        self.release_targets();
        self.icons.unregister(&mut self.ui);
        self.icons = Icons::EMPTY;
    }

    fn ensure_target(
        &mut self,
        device: &Device,
        phys_w: u32,
        phys_h: u32,
        scale: f32,
    ) -> bool {
        if self.surface.is_none() || self.phys_width != phys_w || self.phys_height != phys_h {
            // Drop in reverse ownership order before recreating at the new extent.
            self.canvas = None;
            self.surface = None;
            self.capture_image = None;

            let Ok(surface) = Surface::offscreen(device, phys_w, phys_h) else {
                return false;
            };
            let Ok(canvas) = Canvas::new(&surface) else {
                return false;
            };
            // `optics_ui::Ui::set_scale(scale)` already emits an
            // `encoder_scale(scale, scale)` transform into the snapshot
            // DisplayList and rasterizes glyphs at `scale`; keep the offscreen
            // Canvas at 1.0 so the scene is never double-scaled (`scale * scale`).
            let Ok(capture_image) = Image::render_target(device, phys_w, phys_h, Format::Rgba8Unorm)
            else {
                return false;
            };

            self.canvas = Some(canvas);
            self.surface = Some(surface);
            self.capture_image = Some(capture_image);
            self.phys_width = phys_w;
            self.phys_height = phys_h;
            self.scale = scale;
            return true;
        }

        self.scale = scale;
        true
    }

    /// Builds the stage UI into the offscreen [`Ui`] context and rasterizes it
    /// into the `HiDPI` render-target [`Image`].
    #[allow(clippy::too_many_arguments, unsafe_code)]
    pub(crate) fn capture(
        &mut self,
        device: &Device,
        input: &Input,
        logical_width: f32,
        logical_height: f32,
        display_scale: f32,
        text_scale: f32,
        language_bcp47: Option<&str>,
        theme: Theme,
        clear_color: Color,
        sheet_y: f32,
        suppress_pointer: bool,
        build: impl for<'f> FnOnce(&mut Frame<'f>, &Icons),
    ) -> Option<StageCaptureResult> {
        let scale = if display_scale.is_finite() && display_scale > 0.0 {
            display_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let (phys_w, phys_h) = compute_capture_phys_size(logical_width, logical_height, scale);
        if !self.ensure_target(device, phys_w, phys_h, scale) {
            return None;
        }

        self.ui.set_scale(scale);
        self.ui.set_text_scale(text_scale);
        self.ui.set_language(language_bcp47);
        self.ui.set_theme(theme);

        let stage_input = translate_stage_input(
            input,
            logical_width,
            logical_height,
            sheet_y,
            suppress_pointer,
        );
        let stage_icons = self.icons;
        self.ui.frame(&stage_input, |stage_frame| {
            build(stage_frame, &stage_icons);
        });
        let cursor_hint = self.ui.cursor_hint();
        let anim_pending = self.ui.anim_pending();

        let snapshot = self.ui.snapshot().ok()?;
        let surface = self.surface.as_mut()?;
        let canvas = self.canvas.as_mut()?;
        let capture_image = self.capture_image.as_mut()?;

        let mut gfx_frame = surface.begin_frame().ok()?;
        let clear = optics_gfx::rgba(
            clear_color.r(),
            clear_color.g(),
            clear_color.b(),
            clear_color.a(),
        );
        let pass_opts = CanvasPassOptions {
            clear: Some(clear),
            damage: Vec::new(),
        };
        let canvas_raw = canvas.as_raw();
        let session = canvas
            .begin_session(
                ImageTarget {
                    frame: &mut gfx_frame,
                    image: capture_image,
                },
                pass_opts,
            )
            .ok()?;
        let submit_res = unsafe { snapshot.submit(canvas_raw.cast()) };
        let end_res = session.end();
        if submit_res.is_err() || end_res.is_err() {
            return None;
        }
        let submitted = gfx_frame.submit().ok()?;
        submitted.present().ok()?;

        let _ = self.ui.activate(&snapshot);

        Some(StageCaptureResult {
            image: capture_image.as_raw().cast::<c_void>(),
            phys_size: (phys_w, phys_h),
            scale,
            cursor_hint,
            anim_pending,
        })
    }
}

impl Drop for StageCompositor {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use optics_ui::MouseButton;

    #[test]
    fn compute_capture_phys_size_scales_and_clamps() {
        assert_eq!(compute_capture_phys_size(1280.0, 800.0, 1.0), (1280, 800));
        assert_eq!(compute_capture_phys_size(1280.0, 800.0, 2.0), (2560, 1600));
        assert_eq!(compute_capture_phys_size(1280.0, 800.0, 1.5), (1920, 1200));
        // Invalid or non-positive scales fall back to 1.0.
        assert_eq!(compute_capture_phys_size(800.0, 600.0, 0.0), (800, 600));
        assert_eq!(
            compute_capture_phys_size(800.0, 600.0, f32::NAN),
            (800, 600)
        );
        // Tiny/huge extents clamp safely to GPU target bounds.
        assert_eq!(compute_capture_phys_size(4.0, 4.0, 1.0), (32, 32));
        assert_eq!(compute_capture_phys_size(3000.0, 3000.0, 2.0), (4096, 4096));
    }

    #[test]
    fn translate_stage_input_offsets_cursor_and_suppresses_when_chrome_targeted() {
        let mut input = Input::new((1400.0, 900.0), 1.0 / 60.0);
        input.set_cursor(420.0, 310.0);
        input.set_mouse_pressed(MouseButton::Left, true);

        let local = translate_stage_input(&input, 1280.0, 800.0, 110.0, false);
        assert_eq!(local.display_size(), (1280.0, 800.0));
        assert_eq!(local.cursor(), (420.0, 200.0));
        assert!(local.mouse_pressed(MouseButton::Left));

        let suppressed = translate_stage_input(&input, 1280.0, 800.0, 110.0, true);
        assert_eq!(suppressed.cursor(), (-10_000.0, -10_000.0));
        assert!(!suppressed.mouse_pressed(MouseButton::Left));
    }
}
