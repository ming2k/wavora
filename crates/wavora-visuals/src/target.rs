//! Drawing primitives shared by live and recorded canvases.
//!
//! `optics-gfx` exposes two command sinks: a live [`CanvasCommands`] view for an
//! open GPU/CPU pass, and an [`Encoder`] that records an immutable display list.
//! This module gives both the same vocabulary so a visual engine cannot
//! accidentally depend on which one is executing.

use optics_gfx::sys;
use optics_gfx::{CanvasCommands, CornerRadii, Encoder, GradientStop, Image};

/// The drawing operations the visual engines need, independent of whether the
/// destination is a live pass or an immutable display list.
pub trait PaintTarget {
    fn save(&self);
    fn restore(&self);
    fn translate(&self, x: f32, y: f32);
    fn scale(&self, sx: f32, sy: f32);
    fn rotate(&self, radians: f32);
    fn clip_rect(&self, x: f32, y: f32, w: f32, h: f32);
    fn transform(&self, transform: sys::optics_gfx_mat3x2);

    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32);
    fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32);
    #[allow(clippy::too_many_arguments)]
    fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, width: f32);
    fn fill_rect_linear_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        from: (f32, f32),
        to: (f32, f32),
        stops: &[GradientStop],
    );
    fn fill_rect_radial_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        center: (f32, f32),
        radius: f32,
        stops: &[GradientStop],
    );
    fn draw_image(&self, image: &Image, x: f32, y: f32, w: f32, h: f32);
    /// Draw a sub-rectangle of an image under the current transform. Used by
    /// the cover-relief effect, whose cells are affine-mapped one at a time.
    fn draw_image_sub(&self, image: *mut sys::optics_gfx_image, u: f32, v: f32, du: f32, dv: f32);
}

impl PaintTarget for CanvasCommands<'_> {
    fn save(&self) {
        CanvasCommands::save(self);
    }

    fn restore(&self) {
        CanvasCommands::restore(self);
    }

    fn translate(&self, x: f32, y: f32) {
        CanvasCommands::translate(self, x, y);
    }

    fn scale(&self, sx: f32, sy: f32) {
        CanvasCommands::scale(self, sx, sy);
    }

    fn rotate(&self, radians: f32) {
        CanvasCommands::rotate(self, radians);
    }

    fn clip_rect(&self, x: f32, y: f32, w: f32, h: f32) {
        CanvasCommands::clip_rect(self, x, y, w, h);
    }

    fn transform(&self, transform: sys::optics_gfx_mat3x2) {
        // SAFETY: the canvas view is live for the current pass.
        unsafe { sys::optics_gfx_canvas_transform(self.as_raw(), transform) };
    }

    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        CanvasCommands::fill_rect(self, x, y, w, h, color);
    }

    fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        CanvasCommands::fill_rrect(self, x, y, w, h, CornerRadii::uniform(radius), 0.0, color);
    }

    fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, width: f32) {
        CanvasCommands::stroke_rrect(
            self,
            x,
            y,
            w,
            h,
            CornerRadii::uniform(radius),
            0.0,
            color,
            width,
        );
    }

    fn fill_rect_linear_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        from: (f32, f32),
        to: (f32, f32),
        stops: &[GradientStop],
    ) {
        CanvasCommands::fill_rect_linear_gradient(self, rect, from, to, stops);
    }

    fn fill_rect_radial_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        center: (f32, f32),
        radius: f32,
        stops: &[GradientStop],
    ) {
        CanvasCommands::fill_rect_radial_gradient(self, rect, center, radius, stops);
    }

    fn draw_image(&self, image: &Image, x: f32, y: f32, w: f32, h: f32) {
        CanvasCommands::draw_image(self, image, x, y, w, h);
    }

    fn draw_image_sub(&self, image: *mut sys::optics_gfx_image, u: f32, v: f32, du: f32, dv: f32) {
        let (geometry, brush) = image_geometry(image, u, v, du, dv);
        let opts = sys::optics_gfx_canvas_draw_geometry_opts {
            geom: &raw const geometry,
            brush: &raw const brush,
        };
        // SAFETY: the canvas view is live for the current pass and both
        // records outlive the call.
        unsafe {
            sys::optics_gfx_canvas_draw_geometry(self.as_raw(), &raw const opts);
        }
    }
}

impl PaintTarget for Encoder {
    fn save(&self) {
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_save(self.as_raw()) };
    }

    fn restore(&self) {
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_restore(self.as_raw()) };
    }

    fn translate(&self, x: f32, y: f32) {
        let opts = sys::optics_gfx_encoder_translate_opts { x, y };
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_translate(self.as_raw(), &raw const opts) };
    }

    fn scale(&self, sx: f32, sy: f32) {
        let opts = sys::optics_gfx_encoder_scale_opts { sx, sy };
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_scale(self.as_raw(), &raw const opts) };
    }

    fn rotate(&self, radians: f32) {
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_rotate(self.as_raw(), radians) };
    }

    fn clip_rect(&self, x: f32, y: f32, w: f32, h: f32) {
        let rect = sys::optics_gfx_rect { x, y, w, h };
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_clip_rect(self.as_raw(), rect) };
    }

    fn transform(&self, transform: sys::optics_gfx_mat3x2) {
        // SAFETY: the encoder is live for the duration of the record callback.
        unsafe { sys::optics_gfx_encoder_transform(self.as_raw(), transform) };
    }

    fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let geometry = rect_geometry(x, y, w, h, 0.0);
        let brush = solid_brush(color);
        draw_geometry(self, &geometry, &brush);
    }

    fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        let geometry = rrect_geometry(x, y, w, h, radius, 0.0);
        let brush = solid_brush(color);
        draw_geometry(self, &geometry, &brush);
    }

    fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, width: f32) {
        let geometry = rrect_geometry(x, y, w, h, radius, width);
        let brush = solid_brush(color);
        draw_geometry(self, &geometry, &brush);
    }

    fn fill_rect_linear_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        from: (f32, f32),
        to: (f32, f32),
        stops: &[GradientStop],
    ) {
        let geometry = rect_geometry(rect.0, rect.1, rect.2, rect.3, 0.0);
        let brush = gradient_brush(from, to, 0.0, stops, false);
        draw_geometry(self, &geometry, &brush);
    }

    fn fill_rect_radial_gradient(
        &self,
        rect: (f32, f32, f32, f32),
        center: (f32, f32),
        radius: f32,
        stops: &[GradientStop],
    ) {
        let geometry = rect_geometry(rect.0, rect.1, rect.2, rect.3, 0.0);
        let brush = gradient_brush(center, (0.0, 0.0), radius.max(0.0), stops, true);
        draw_geometry(self, &geometry, &brush);
    }

    fn draw_image(&self, image: &Image, x: f32, y: f32, w: f32, h: f32) {
        let src = sys::optics_gfx_rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        let (geometry, brush) = image_geometry(image.as_raw(), src.x, src.y, src.w, src.h);
        let geometry = sys::optics_gfx_geometry {
            __bindgen_anon_1: sys::optics_gfx_geometry__bindgen_ty_1 {
                rect: sys::optics_gfx_geom_rect_data {
                    rect: sys::optics_gfx_rect { x, y, w, h },
                },
            },
            ..geometry
        };
        draw_geometry(self, &geometry, &brush);
    }

    fn draw_image_sub(&self, image: *mut sys::optics_gfx_image, u: f32, v: f32, du: f32, dv: f32) {
        let (geometry, brush) = image_geometry(image, u, v, du, dv);
        draw_geometry(self, &geometry, &brush);
    }
}

fn draw_geometry(
    encoder: &Encoder,
    geometry: &sys::optics_gfx_geometry,
    brush: &sys::optics_gfx_brush,
) {
    let opts = sys::optics_gfx_encoder_draw_geometry_opts {
        geom: geometry,
        brush,
        slot: 0,
        use_slot: false,
    };
    // SAFETY: the encoder is live and both records outlive the call.
    unsafe { sys::optics_gfx_encoder_draw_geometry(encoder.as_raw(), &raw const opts) };
}

fn rect_geometry(x: f32, y: f32, w: f32, h: f32, stroke_width: f32) -> sys::optics_gfx_geometry {
    sys::optics_gfx_geometry {
        kind: sys::optics_gfx_geom_kind::OPTICS_GFX_GEOM_RECT,
        _pad: [0; 3],
        stroke: sys::optics_gfx_stroke_style {
            width: stroke_width,
            ..Default::default()
        },
        __bindgen_anon_1: sys::optics_gfx_geometry__bindgen_ty_1 {
            rect: sys::optics_gfx_geom_rect_data {
                rect: sys::optics_gfx_rect { x, y, w, h },
            },
        },
    }
}

fn rrect_geometry(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    stroke_width: f32,
) -> sys::optics_gfx_geometry {
    sys::optics_gfx_geometry {
        kind: sys::optics_gfx_geom_kind::OPTICS_GFX_GEOM_RRECT,
        _pad: [0; 3],
        stroke: sys::optics_gfx_stroke_style {
            width: stroke_width,
            ..Default::default()
        },
        __bindgen_anon_1: sys::optics_gfx_geometry__bindgen_ty_1 {
            rrect: sys::optics_gfx_geom_rrect_data {
                rect: sys::optics_gfx_rect { x, y, w, h },
                radii: sys::optics_gfx_corner_radii {
                    tl: radius,
                    tr: radius,
                    br: radius,
                    bl: radius,
                },
                curvature: 0.0,
            },
        },
    }
}

fn solid_brush(color: u32) -> sys::optics_gfx_brush {
    sys::optics_gfx_brush {
        kind: sys::optics_gfx_brush_kind::OPTICS_GFX_BRUSH_SOLID,
        blend: sys::optics_gfx_blend_mode::OPTICS_GFX_BLEND_SRC_OVER,
        opacity: 1.0,
        __bindgen_anon_1: sys::optics_gfx_brush__bindgen_ty_1 {
            solid: sys::optics_gfx_brush_solid_data { color },
        },
    }
}

fn gradient_brush(
    start: (f32, f32),
    end: (f32, f32),
    radius: f32,
    stops: &[GradientStop],
    radial: bool,
) -> sys::optics_gfx_brush {
    let mut raw_stops = [sys::optics_gfx_gradient_stop { t: 0.0, color: 0 }; 8];
    let count = stops.len().min(raw_stops.len());
    for (slot, stop) in raw_stops.iter_mut().zip(&stops[..count]) {
        *slot = sys::optics_gfx_gradient_stop {
            t: stop.offset,
            color: stop.color,
        };
    }
    sys::optics_gfx_brush {
        kind: if radial {
            sys::optics_gfx_brush_kind::OPTICS_GFX_BRUSH_RADIAL_GRADIENT
        } else {
            sys::optics_gfx_brush_kind::OPTICS_GFX_BRUSH_LINEAR_GRADIENT
        },
        blend: sys::optics_gfx_blend_mode::OPTICS_GFX_BLEND_SRC_OVER,
        opacity: 1.0,
        __bindgen_anon_1: sys::optics_gfx_brush__bindgen_ty_1 {
            gradient: sys::optics_gfx_brush_gradient_data {
                stops: sys::optics_gfx_gradient_stops {
                    stops: raw_stops,
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                },
                start: sys::optics_gfx_point {
                    x: start.0,
                    y: start.1,
                },
                end: sys::optics_gfx_point { x: end.0, y: end.1 },
                radius,
            },
        },
    }
}

fn image_geometry(
    image: *mut sys::optics_gfx_image,
    u: f32,
    v: f32,
    du: f32,
    dv: f32,
) -> (sys::optics_gfx_geometry, sys::optics_gfx_brush) {
    let geometry = rect_geometry(0.0, 0.0, 1.0, 1.0, 0.0);
    let brush = sys::optics_gfx_brush {
        kind: sys::optics_gfx_brush_kind::OPTICS_GFX_BRUSH_IMAGE_PATTERN,
        blend: sys::optics_gfx_blend_mode::OPTICS_GFX_BLEND_SRC_OVER,
        opacity: 1.0,
        __bindgen_anon_1: sys::optics_gfx_brush__bindgen_ty_1 {
            image: sys::optics_gfx_brush_image_data {
                image,
                sampler: std::ptr::null_mut(),
                src_rect: sys::optics_gfx_rect {
                    x: u,
                    y: v,
                    w: du,
                    h: dv,
                },
                opaque_only: false,
                tint: 0xFFFF_FFFF,
                clip_rect: sys::optics_gfx_rect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                },
                clip_radii: sys::optics_gfx_corner_radii {
                    tl: 0.0,
                    tr: 0.0,
                    br: 0.0,
                    bl: 0.0,
                },
                clip_curvature: 0.0,
            },
        },
    };
    (geometry, brush)
}
