//! 2D Optics canvas fallback renderer (night gradient, drifting starfield,
//! procedural ambient material field, light lobes, and horizon glow).

use crate::VisualState;
use crate::material::MATERIAL_OVERSCAN;
use crate::scene::{
    LightAudioResponse, LightFalloff, LightMaterialKind, LightPalette, LightSource,
    LightSourceShape, SUBJECT_EFFECTS, VisualPreset, finite_or,
};
use crate::target::PaintTarget;
use optics_gfx::{GradientStop, Image, rgba};
use std::sync::LazyLock;
use wavora_audio_analysis::{AudioFeatures, SPECTRUM_BANDS};

#[cfg(test)]
pub(crate) fn paint_scene(canvas: &mut dyn PaintTarget, state: &VisualState) {
    paint_scene_with_materials(canvas, state, None);
}

pub(crate) fn paint_scene_with_materials(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    stage_material: Option<&Image>,
) {
    let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
    draw_app_backdrop_with_material(canvas, state, preset, None);
    if let Some(viewport) = state.viewport.filter(|viewport| viewport.is_visible()) {
        let mut local = state.clone();
        local.width = viewport.width;
        local.height = viewport.height;
        local.viewport = None;
        canvas.save();
        canvas.clip_rect(viewport.x, viewport.y, viewport.width, viewport.height);
        canvas.translate(viewport.x, viewport.y);
        draw_stage_with_material(canvas, &local, preset, stage_material);
        canvas.restore();
    }
}

#[cfg(test)]
pub(crate) fn draw_stage(canvas: &mut dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    draw_stage_with_material(canvas, state, preset, None);
}

pub(crate) fn draw_stage_with_material(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    material: Option<&Image>,
) {
    draw_backdrop_with_material(canvas, state, preset, material);
    if state.subject_enabled {
        preset.draw(canvas, state);
    }
    draw_transition(canvas, state, preset);
}

#[cfg(test)]
pub(crate) fn draw_app_backdrop(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
) {
    draw_app_backdrop_with_material(canvas, state, preset, None);
}

fn draw_app_backdrop_with_material(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    _preset: VisualPreset,
    _material: Option<&Image>,
) {
    draw_night_gradient(canvas, state.width, state.height);
}

/// The shared night gradient: deep enough that stage light reads as glow
/// from darkness, while the resting app stays a quiet dark room.
fn draw_night_gradient(canvas: &mut dyn PaintTarget, width: f32, height: f32) {
    if width < 1.0 || height < 1.0 {
        return;
    }
    canvas.fill_rect_linear_gradient(
        (0.0, 0.0, width, height),
        (0.0, 0.0),
        (width, height),
        &[
            GradientStop::new(0.0, rgba(4, 6, 10, 255)),
            GradientStop::new(0.52, rgba(6, 9, 15, 255)),
            GradientStop::new(1.0, rgba(2, 4, 6, 255)),
        ],
    );
}

#[cfg(test)]
pub(crate) fn draw_backdrop(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
) {
    draw_backdrop_with_material(canvas, state, preset, None);
}

fn draw_backdrop_with_material(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    material: Option<&Image>,
) {
    draw_night_gradient(canvas, state.width, state.height);
    draw_drifting_stars(canvas, state, preset);
    if let Some(material) = material {
        draw_material_field(canvas, state, material);
    }
    draw_ambient(canvas, state, preset);
}

#[derive(Clone, Copy)]
struct StarSeed {
    heading: f32,
    rate: f32,
    origin_x: f32,
    band: f32,
}

#[allow(clippy::cast_possible_truncation)]
static STAR_SEEDS: LazyLock<[StarSeed; 260]> = LazyLock::new(|| {
    let mut seeds = [StarSeed {
        heading: 0.0,
        rate: 0.0,
        origin_x: 0.0,
        band: 0.0,
    }; 260];
    for (i, seed) in seeds.iter_mut().enumerate() {
        let star_index = i as u32;
        seed.heading = hash01(star_index.wrapping_mul(31).wrapping_add(7));
        seed.rate = hash01(star_index.wrapping_mul(73).wrapping_add(11));
        seed.origin_x = hash01(star_index.wrapping_mul(97).wrapping_add(29));
        seed.band = hash01(star_index.wrapping_mul(41).wrapping_add(53));
    }
    seeds
});

/// The always-on star layer of the default fallback backdrop.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn draw_drifting_stars(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
) {
    let (width, height) = (state.width, state.height);
    if width < 2.0 || height < 2.0 {
        return;
    }
    let area = width * height;
    let star_count = ((area / 12_000.0).round() as u32).clamp(24, 260);
    let reactive_from = star_count.saturating_sub(star_count / 6);
    let clock = state.elapsed;
    for (star_index, seed) in STAR_SEEDS[..star_count as usize].iter().enumerate() {
        let star_index = star_index as u32;
        let heading_seed = seed.heading;
        let rate_seed = seed.rate;
        let origin_x_seed = seed.origin_x;
        let band_seed = seed.band;
        let depth_band = star_index % 3;
        let drift_speed = match depth_band {
            0 => 1.6,
            1 => 3.1,
            _ => 5.2,
        };
        let core_radius = match depth_band {
            0 => 0.7,
            1 => 1.05,
            _ => 1.45,
        };
        let floor_alpha = match depth_band {
            0 => 26.0,
            1 => 42.0,
            _ => 62.0,
        };
        let heading = f64::from(heading_seed) * std::f64::consts::TAU;
        let travel = clock * drift_speed * (0.35 + f64::from(rate_seed) * 0.65);
        let drift_x = (f64::from(origin_x_seed) * f64::from(width) + heading.cos() * travel)
            .rem_euclid(f64::from(width)) as f32;
        let drift_y = (f64::from(band_seed) * f64::from(height) + heading.sin() * travel)
            .rem_euclid(f64::from(height)) as f32;
        let bob_phase = phase_rad(
            clock,
            0.22 + f64::from(heading_seed) * 0.2,
            f64::from(rate_seed) * std::f64::consts::TAU,
        );
        let x = drift_x + bob_phase.cos() * 6.0;
        let y = drift_y + bob_phase.sin() * 9.0;
        let twinkle_phase = phase_rad(
            clock,
            0.55 + f64::from(rate_seed) * 0.9,
            f64::from(origin_x_seed) * std::f64::consts::TAU,
        );
        let twinkle = (twinkle_phase.sin() * 0.5 + 0.5).powf(1.6);
        let reactive = star_index >= reactive_from;
        let band = spectrum_at(&state.features.spectrum, band_seed);
        let swell = if reactive {
            band * 0.9 + state.features.onset * 0.35
        } else {
            0.0
        };
        let alpha = (floor_alpha * (0.35 + twinkle * 0.65) + swell * 70.0).min(150.0);
        let radius = core_radius + twinkle * 0.7 + swell * 1.4;
        let (red, green, blue) = if reactive && state.subject_enabled {
            (
                preset.accent[0].min(235),
                preset.accent[1].min(235),
                preset.accent[2].min(235),
            )
        } else {
            (205, 220, 232)
        };
        dot(
            canvas,
            x,
            y,
            radius,
            rgba(red, green, blue, alpha_u8(alpha)),
        );
    }
}

/// Reduces a continuous `f64` clock into a single trigonometric phase in
/// `[0, TAU)` *after* multiplying by `rate`, preserving both continuity across
/// arbitrary non-integer rates and full `f32` precision over multi-week runs.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn phase_rad(elapsed: f64, rate: f64, offset: f64) -> f32 {
    (elapsed * rate + offset).rem_euclid(std::f64::consts::TAU) as f32
}

fn draw_material_field(canvas: &mut dyn PaintTarget, state: &VisualState, material: &Image) {
    let field = &state.ambient.field;
    let margin = MATERIAL_OVERSCAN;
    let phase = f32::from(u16::try_from(field.seed & 0xffff).unwrap_or_default())
        / f32::from(u16::MAX)
        * std::f32::consts::TAU;
    let speed = match field.kind {
        LightMaterialKind::Watercolor => 0.025,
        LightMaterialKind::Caustics => 0.070,
        LightMaterialKind::Aurora => 0.042,
        LightMaterialKind::Nebula => 0.018,
        LightMaterialKind::None => 0.0,
    };
    let travel = field.motion * margin * 0.34;
    let angle = phase_rad(state.elapsed, speed, f64::from(phase));
    let offset_x = angle.cos() * state.width * travel;
    let offset_y = angle.sin() * state.height * travel;
    canvas.draw_image(
        material,
        -state.width * margin + offset_x,
        -state.height * margin + offset_y,
        state.width * (1.0 + margin * 2.0),
        state.height * (1.0 + margin * 2.0),
    );
}

fn draw_ambient(canvas: &mut dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    if !state.ambient.enabled {
        return;
    }

    for source in &state.ambient.sources {
        draw_light_source(canvas, state, preset, source);
    }
    let (width, height) = (state.width, state.height);
    let radius = width.hypot(height) * 0.62;
    canvas.fill_rect_radial_gradient(
        (0.0, 0.0, width, height),
        (width * 0.5, height * 0.46),
        radius,
        &[
            GradientStop::new(0.0, rgba(0, 0, 0, 0)),
            GradientStop::new(0.55, rgba(0, 0, 0, 0)),
            GradientStop::new(1.0, rgba(0, 0, 0, 132)),
        ],
    );
}

fn draw_light_source(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    source: &LightSource,
) {
    let (width, height) = (state.width, state.height);
    let phase = f64::from(source.phase) * std::f64::consts::TAU;
    let drift_angle = phase_rad(state.elapsed, 0.07 + f64::from(source.phase) * 0.09, phase);
    let drift_radius = width.min(height) * source.drift;
    let center = (
        width.mul_add(source.x, drift_angle.cos() * drift_radius),
        height.mul_add(source.y, drift_angle.sin() * drift_radius),
    );
    let audio_drive = light_audio_drive(&state.features, source.audio_response);
    let radius = light_source_radius(width, height, source.radius)
        * audio_drive.mul_add(source.audio_scale, 1.0);
    if radius <= f32::EPSILON {
        return;
    }

    let (primary, secondary) = match source.palette {
        LightPalette::Preset => (preset.accent, preset.secondary),
        LightPalette::Custom => custom_light_palette(source.hue, source.saturation),
    };
    let strength =
        source.intensity * state.tuning.glow * audio_drive.mul_add(source.audio_intensity, 1.0);
    let rotation = source.rotation * std::f32::consts::TAU;
    let axis = (rotation.cos(), rotation.sin());
    let axis_span = radius * (source.aspect - 1.0);

    match source.shape {
        LightSourceShape::Circle => draw_light_lobe(
            canvas,
            (width, height),
            center,
            radius,
            strength,
            primary,
            secondary,
            source.falloff,
        ),
        LightSourceShape::Oval if axis_span <= radius * 0.01 => draw_light_lobe(
            canvas,
            (width, height),
            center,
            radius,
            strength,
            primary,
            secondary,
            source.falloff,
        ),
        LightSourceShape::Oval => {
            for index in 0_u16..5 {
                let unit = f32::from(index) / 4.0;
                let position = unit.mul_add(1.84, -0.92);
                let cross_section = (1.0 - position * position).max(0.0).sqrt();
                let lobe_center = (
                    center.0 + axis.0 * axis_span * position,
                    center.1 + axis.1 * axis_span * position,
                );
                draw_light_lobe(
                    canvas,
                    (width, height),
                    lobe_center,
                    radius * cross_section.max(0.22),
                    strength * 0.72,
                    primary,
                    secondary,
                    source.falloff,
                );
            }
        }
        LightSourceShape::Beam => {
            for index in 0_u16..5 {
                let position = (f32::from(index) / 4.0).mul_add(2.0, -1.0);
                let lobe_center = (
                    center.0 + axis.0 * axis_span * position,
                    center.1 + axis.1 * axis_span * position,
                );
                draw_light_lobe(
                    canvas,
                    (width, height),
                    lobe_center,
                    radius,
                    strength * 0.62,
                    primary,
                    secondary,
                    source.falloff,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_light_lobe(
    canvas: &mut dyn PaintTarget,
    viewport: (f32, f32),
    center: (f32, f32),
    radius: f32,
    strength: f32,
    primary: [u8; 3],
    secondary: [u8; 3],
    falloff: LightFalloff,
) {
    let left = (center.0 - radius).max(0.0);
    let top = (center.1 - radius).max(0.0);
    let right = (center.0 + radius).min(viewport.0);
    let bottom = (center.1 + radius).min(viewport.1);
    if radius <= f32::EPSILON || strength <= f32::EPSILON || right <= left || bottom <= top {
        return;
    }

    let diffuse = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(58.0 * strength))),
            GradientStop::new(0.27, color(secondary, alpha_u8(31.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let focused = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(92.0 * strength))),
            GradientStop::new(0.17, color(primary, alpha_u8(64.0 * strength))),
            GradientStop::new(0.42, color(secondary, alpha_u8(24.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let halo = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(8.0 * strength))),
            GradientStop::new(0.16, color(secondary, alpha_u8(22.0 * strength))),
            GradientStop::new(0.33, color(primary, alpha_u8(67.0 * strength))),
            GradientStop::new(0.52, color(secondary, alpha_u8(21.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let stops: &[GradientStop] = match falloff {
        LightFalloff::Diffuse => &diffuse(),
        LightFalloff::Focused => &focused(),
        LightFalloff::Halo => &halo(),
    };
    canvas.fill_rect_radial_gradient(
        (left, top, right - left, bottom - top),
        center,
        radius,
        stops,
    );
}

pub(crate) fn light_source_radius(width: f32, height: f32, source_radius: f32) -> f32 {
    width.min(height * 1.7) * source_radius
}

pub(crate) fn light_audio_drive(features: &AudioFeatures, response: LightAudioResponse) -> f32 {
    let value = match response {
        LightAudioResponse::None => 0.0,
        LightAudioResponse::Energy => features.energy,
        LightAudioResponse::Bass => features.bass,
        LightAudioResponse::Mid => features.mid,
        LightAudioResponse::Treble => features.treble,
        LightAudioResponse::Onset => features.onset,
    };
    finite_or(value, 0.0).clamp(0.0, 1.0)
}

pub(crate) fn custom_light_palette(hue: f32, saturation: f32) -> ([u8; 3], [u8; 3]) {
    (
        hsl_to_rgb(hue, saturation, 0.68),
        hsl_to_rgb((hue + 0.08).rem_euclid(1.0), saturation * 0.82, 0.52),
    )
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    let hue = finite_or(hue, 0.0).rem_euclid(1.0);
    let saturation = finite_or(saturation, 0.0).clamp(0.0, 1.0);
    let lightness = finite_or(lightness, 0.0).clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue * 6.0;
    let secondary = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (red, green, blue) = match sector.floor() as u8 {
        0 => (chroma, secondary, 0.0),
        1 => (secondary, chroma, 0.0),
        2 => (0.0, chroma, secondary),
        3 => (0.0, secondary, chroma),
        4 => (secondary, 0.0, chroma),
        _ => (chroma, 0.0, secondary),
    };
    let match_value = lightness - chroma * 0.5;
    [red, green, blue]
        .map(|channel| ((channel + match_value) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn fill_bounded_radial_gradient(
    canvas: &mut dyn PaintTarget,
    bounds: (f32, f32),
    center: (f32, f32),
    radius: f32,
    stops: &[GradientStop],
) {
    let left = (center.0 - radius).max(0.0);
    let top = (center.1 - radius).max(0.0);
    let right = (center.0 + radius).min(bounds.0);
    let bottom = (center.1 + radius).min(bounds.1);
    if right <= left || bottom <= top {
        return;
    }
    canvas.fill_rect_radial_gradient(
        (left, top, right - left, bottom - top),
        center,
        radius,
        stops,
    );
}

pub(crate) fn draw_ambient_horizon(
    canvas: &mut dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
) {
    let width = state.width;
    let height = state.height;
    let energy = (state.features.energy * state.tuning.intensity).clamp(0.0, 1.4);
    let glow = state.tuning.glow.clamp(0.2, 1.6);
    let breath = phase_rad(state.elapsed, 0.45, 0.0).sin() * 0.04;
    let radius = width.min(height) * (0.28 + energy * 0.16 + breath);
    let center = (width * 0.5, height * (0.48 - energy * 0.03));
    fill_bounded_radial_gradient(
        canvas,
        (width, height),
        center,
        radius.max(16.0),
        &[
            GradientStop::new(
                0.0,
                color(preset.accent, alpha_u8((24.0 + energy * 48.0) * glow)),
            ),
            GradientStop::new(
                0.45,
                color(preset.secondary, alpha_u8((12.0 + energy * 24.0) * glow)),
            ),
            GradientStop::new(1.0, color(preset.accent, 0)),
        ],
    );
}

fn draw_transition(canvas: &mut dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    if state.transition <= 0.0 {
        return;
    }
    let wave = (state.transition * std::f32::consts::PI).sin().max(0.0);
    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (state.width * 0.55, state.height * 0.43),
        state.width.min(state.height) * (0.18 + wave * 0.55),
        &[
            GradientStop::new(0.0, color(preset.accent, alpha_u8(wave * 52.0))),
            GradientStop::new(0.45, color(preset.secondary, alpha_u8(wave * 22.0))),
            GradientStop::new(1.0, color(preset.accent, 0)),
        ],
    );
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn spectrum_at(spectrum: &[f32; SPECTRUM_BANDS], normalized: f32) -> f32 {
    let scaled = normalized.clamp(0.0, 1.0) * (SPECTRUM_BANDS - 1) as f32;
    let lower = scaled.floor() as usize;
    let upper = (lower + 1).min(SPECTRUM_BANDS - 1);
    let blend = scaled - lower as f32;
    spectrum[lower] * (1.0 - blend) + spectrum[upper] * blend
}

fn color(rgb: [u8; 3], alpha: u8) -> u32 {
    rgba(rgb[0], rgb[1], rgb[2], alpha)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn alpha_u8(alpha: f32) -> u8 {
    alpha.round().clamp(0.0, 255.0) as u8
}

fn dot(canvas: &mut dyn PaintTarget, x: f32, y: f32, size: f32, color: u32) {
    if size > 0.0 && x.is_finite() && y.is_finite() {
        canvas.fill_rect(x - size * 0.5, y - size * 0.5, size, size, color);
    }
}

pub(crate) fn hash01(mut value: u32) -> f32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^= value >> 16;
    let high = u16::try_from(value >> 16).unwrap_or_default();
    f32::from(high) / f32::from(u16::MAX)
}
