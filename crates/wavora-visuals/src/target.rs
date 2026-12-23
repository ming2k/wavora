//! Minimal raw-image blit helper for recording GPU VFX compute outputs into an
//! `optics_gfx::Encoder` display list.

use optics_gfx::{Encoder, sys};

/// Draws a raw `optics_gfx_image` handle across `(x, y, w, h)` into `encoder`.
pub(crate) fn draw_raw_image(
    encoder: &Encoder,
    image: *mut sys::optics_gfx_image,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let geometry = sys::optics_gfx_geometry {
        kind: sys::optics_gfx_geom_kind::OPTICS_GFX_GEOM_RECT,
        _pad: [0; 3],
        stroke: sys::optics_gfx_stroke_style {
            width: 0.0,
            ..Default::default()
        },
        __bindgen_anon_1: sys::optics_gfx_geometry__bindgen_ty_1 {
            rect: sys::optics_gfx_geom_rect_data {
                rect: sys::optics_gfx_rect { x, y, w, h },
            },
        },
    };
    let brush = sys::optics_gfx_brush {
        kind: sys::optics_gfx_brush_kind::OPTICS_GFX_BRUSH_IMAGE_PATTERN,
        blend: sys::optics_gfx_blend_mode::OPTICS_GFX_BLEND_SRC_OVER,
        opacity: 1.0,
        __bindgen_anon_1: sys::optics_gfx_brush__bindgen_ty_1 {
            image: sys::optics_gfx_brush_image_data {
                image,
                sampler: std::ptr::null_mut(),
                src_rect: sys::optics_gfx_rect {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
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
    let opts = sys::optics_gfx_encoder_draw_geometry_opts {
        geom: &raw const geometry,
        brush: &raw const brush,
        slot: 0,
        use_slot: false,
    };
    // SAFETY: the encoder is live and both records outlive the call.
    unsafe { sys::optics_gfx_encoder_draw_geometry(encoder.as_raw(), &raw const opts) };
}
