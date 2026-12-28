//! Minimal raw-image blit helper for recording GPU VFX compute outputs into an
//! `optics_gfx::Encoder` display list.

use optics_gfx::{Encoder, sys};

/// Record a stage image with its corner clip in image-local coordinates.
pub(crate) fn draw_raw_image(
    encoder: &Encoder,
    image: *mut sys::optics_gfx_image,
    w: f32,
    h: f32,
    radii: [f32; 4],
) {
    let rect = sys::optics_gfx_rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    let [tl, tr, br, bl] = radii;
    let geometry = sys::optics_gfx_geometry {
        kind: sys::optics_gfx_geom_kind::OPTICS_GFX_GEOM_RECT,
        _pad: [0; 3],
        stroke: sys::optics_gfx_stroke_style {
            width: 0.0,
            ..Default::default()
        },
        __bindgen_anon_1: sys::optics_gfx_geometry__bindgen_ty_1 {
            rect: sys::optics_gfx_geom_rect_data { rect },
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
                clip_rect: if radii.iter().any(|&r| r > 0.0) {
                    rect
                } else {
                    sys::optics_gfx_rect::default()
                },
                clip_radii: sys::optics_gfx_corner_radii { tl, tr, br, bl },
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
