//! Procedural 2D fallback material texture generator and background worker cache.
//!
//! Generates offscreen RGBA8 fBm material fields (`Watercolor`, `Caustics`,
//! `Aurora`, `Nebula`) on a dedicated worker thread so the paint callback only
//! stages GPU uploads when pixels finish.

use crate::fallback_2d::{custom_light_palette, hash01};
use crate::{
    AmbientLayer, LightMaterial, LightMaterialKind, LightPalette, LightSource, LightSourceShape,
    VisualPreset,
};
use optics_gfx::{Device, Format, Image};
use std::ffi::c_void;
use std::sync::Arc;

pub(crate) const MATERIAL_OVERSCAN: f32 = 0.10;
const MATERIAL_LONG_EDGE: u32 = 512;
const MATERIAL_SHORT_EDGE_MIN: u32 = 224;

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn material_texture_dimensions(logical_width: f32, logical_height: f32) -> (u32, u32) {
    let aspect = (logical_width.max(1.0) / logical_height.max(1.0)).clamp(0.35, 2.85);
    if aspect >= 1.0 {
        let height = ((MATERIAL_LONG_EDGE as f32 / aspect).round() as u32)
            .clamp(MATERIAL_SHORT_EDGE_MIN, MATERIAL_LONG_EDGE);
        (MATERIAL_LONG_EDGE, height)
    } else {
        let width = ((MATERIAL_LONG_EDGE as f32 * aspect).round() as u32)
            .clamp(MATERIAL_SHORT_EDGE_MIN, MATERIAL_LONG_EDGE);
        (width, MATERIAL_LONG_EDGE)
    }
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn generate_material_texture(key: &MaterialTextureKey) -> Vec<u8> {
    let pixel_count = (key.width as usize).saturating_mul(key.height as usize);
    let mut pixels = vec![0_u8; pixel_count.saturating_mul(4)];
    if key.field.kind == LightMaterialKind::None {
        return pixels;
    }
    let inverse_width = 1.0 / key.width.max(1) as f32;
    let inverse_height = 1.0 / key.height.max(1) as f32;
    let span = 1.0 + MATERIAL_OVERSCAN * 2.0;
    for y in 0..key.height {
        let scene_y = (y as f32 + 0.5).mul_add(inverse_height * span, -MATERIAL_OVERSCAN);
        for x in 0..key.width {
            let scene_x = (x as f32 + 0.5).mul_add(inverse_width * span, -MATERIAL_OVERSCAN);
            let pixel = match key.field.kind {
                LightMaterialKind::None => [0, 0, 0, 0],
                LightMaterialKind::Watercolor => watercolor_pixel(key, scene_x, scene_y),
                LightMaterialKind::Caustics => caustics_pixel(key, scene_x, scene_y),
                LightMaterialKind::Aurora => aurora_pixel(key, scene_x, scene_y),
                LightMaterialKind::Nebula => nebula_pixel(key, scene_x, scene_y),
            };
            let offset = ((y as usize) * (key.width as usize) + x as usize) * 4;
            pixels[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    pixels
}

fn material_palette(key: &MaterialTextureKey) -> ([u8; 3], [u8; 3]) {
    match key.field.palette {
        LightPalette::Preset => (key.preset_accent, key.preset_secondary),
        LightPalette::Custom => custom_light_palette(key.field.hue, key.field.saturation),
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn watercolor_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let height_in_widths = 1.0 / aspect;
    let scale = key.field.scale;
    let warp_x = (fbm(scene_x * 2.1 * scale, scene_y * 2.1 * scale, key.field.seed) - 0.5) * 0.15;
    let warp_y = (fbm(
        scene_x * 2.3 * scale + 9.7,
        scene_y * 2.3 * scale - 4.1,
        key.field.seed ^ 0xA341_316C,
    ) - 0.5)
        * 0.15;

    let fallback_anchors = [
        MaterialAnchor::from(&LightSource::added(0)),
        MaterialAnchor::from(&LightSource::added(1)),
    ];
    let anchors: &[MaterialAnchor] = if key.anchors.is_empty() {
        &fallback_anchors
    } else {
        &key.anchors
    };
    let mut alpha_union = 0.0_f32;
    let mut colour_sum = [0.0_f32; 3];
    let mut colour_weight = 0.0_f32;
    for (index, anchor) in anchors.iter().enumerate() {
        let radius = anchor.radius * 0.92_f32.min(height_in_widths * 1.7);
        for pigment_index in 0_u32..2 {
            let pigment_phase = anchor.phase.mul_add(
                std::f32::consts::TAU,
                index as f32 * 0.73 + pigment_index as f32 * 2.71,
            );
            let centre_x = anchor.x + pigment_phase.cos() * radius * 0.16;
            let centre_y = anchor.y + pigment_phase.sin() * radius * 0.13 / height_in_widths;
            let dx = scene_x + warp_x - centre_x;
            let dy = (scene_y + warp_y - centre_y) * height_in_widths;
            let rotation = anchor.rotation * std::f32::consts::TAU;
            let local_x = rotation.cos().mul_add(dx, rotation.sin() * dy);
            let local_y = (-rotation.sin()).mul_add(dx, rotation.cos() * dy);
            let radius = radius.max(0.025);
            let distance = match anchor.shape {
                LightSourceShape::Circle => local_x.hypot(local_y) / radius,
                LightSourceShape::Oval => (local_x / anchor.aspect).hypot(local_y) / radius,
                LightSourceShape::Beam => {
                    let longitudinal = local_x.abs() / (radius * anchor.aspect);
                    let lateral = local_y.abs() / radius;
                    (longitudinal.powi(4) + lateral.powi(4)).powf(0.25)
                }
            };
            let pigment_slot = (index as u32).wrapping_mul(2) + pigment_index;
            let edge_noise = fbm(
                scene_x * 5.4 * scale + pigment_slot as f32 * 3.7,
                scene_y * 5.4 * scale - pigment_slot as f32 * 2.9,
                key.field.seed ^ pigment_slot.wrapping_mul(0x9E37_79B9),
            );
            let boundary = 1.02 - distance + (edge_noise - 0.5) * 0.58;
            let wash = smoothstep(0.0, 0.72, boundary);
            if wash <= f32::EPSILON {
                continue;
            }
            let granulation = 0.62
                + fbm(
                    scene_x * 23.0 * scale,
                    scene_y * 23.0 * scale,
                    key.field.seed ^ 0xC801_3EA4 ^ pigment_slot,
                ) * 0.38;
            let tide = scene_x
                .mul_add(17.0, scene_y * 11.0 + pigment_slot as f32 * 1.7)
                .sin()
                * 0.5
                + 0.5;
            let density = wash.powf(0.78) * granulation * (0.82 + tide * 0.18);
            let source_alpha = (density * 0.17 * key.field.intensity).clamp(0.0, 0.38);
            alpha_union = 1.0 - (1.0 - alpha_union) * (1.0 - source_alpha);
            let pigment = if pigment_index == 0 {
                mix_rgb(primary, secondary, edge_noise * 0.22)
            } else {
                mix_rgb(secondary, primary, edge_noise * 0.18)
            };
            for channel in 0..3 {
                colour_sum[channel] += f32::from(pigment[channel]) * density;
            }
            colour_weight += density;
        }
    }
    if colour_weight <= f32::EPSILON {
        return [0, 0, 0, 0];
    }
    let colour = colour_sum.map(|channel| (channel / colour_weight).round().clamp(0.0, 255.0));
    premultiplied_pixel(colour, alpha_union)
}

#[allow(clippy::cast_precision_loss)]
fn caustics_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let scale = key.field.scale;
    let x = scene_x * aspect * 7.5 * scale;
    let y = scene_y * 7.5 * scale;
    let warp = fbm(x * 0.24, y * 0.24, key.field.seed) - 0.5;
    let wave = (x * 1.37 + warp * 2.1).sin()
        + (y * 1.83 - warp * 1.7).sin()
        + ((x + y) * 0.91 + warp).sin();
    let cross_wave = (x.mul_add(0.73, -y * 1.19) + warp * 2.6).sin()
        + (x.mul_add(1.11, y * 0.58) - warp * 1.4).sin();
    let ridge = (-wave.abs() * 4.6).exp().powf(1.5);
    let cross_ridge = (-cross_wave.abs() * 5.8).exp().powf(1.8);
    let shimmer = (ridge * 0.72 + cross_ridge * 0.54).clamp(0.0, 1.0);
    let grain = 0.76
        + fbm(
            scene_x * 31.0 * scale,
            scene_y * 31.0 * scale,
            key.field.seed ^ 0xAD90_7A1D,
        ) * 0.24;
    let alpha = ((shimmer - 0.08).max(0.0) * grain * 0.23 * key.field.intensity).clamp(0.0, 0.38);
    let colour = mix_rgb(primary, secondary, (warp + 0.5).clamp(0.0, 1.0));
    premultiplied_pixel(
        colour.map(|channel| f32::from(channel.saturating_add(18))),
        alpha,
    )
}

#[allow(clippy::cast_precision_loss)]
fn aurora_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let scale = key.field.scale;
    let x = scene_x * aspect * scale;
    let y = scene_y * scale;
    let warp = fbm(x * 1.7, y * 0.72, key.field.seed) - 0.5;
    let fine_warp = fbm(x * 4.8 + 7.3, y * 1.4 - 2.1, key.field.seed ^ 0x6C8E_9CF5) - 0.5;
    let curtain = (x * 5.2 + warp * 2.8 + fine_warp * 0.9).sin();
    let second_curtain = (x * 3.4 - warp * 2.1 + 1.7).sin();
    let crest = 0.42 + curtain * 0.14 + second_curtain * 0.06;
    let distance = (y - crest).abs();
    let ribbon = (-distance * distance * 34.0).exp();
    let tail = ((y - crest) * 3.2).clamp(0.0, 1.0);
    let striation = 0.58 + (x * 28.0 + fine_warp * 5.0).sin().abs() * 0.42;
    let alpha = ribbon * (1.0 - tail * 0.44) * striation * 0.26 * key.field.intensity;
    let colour = mix_rgb(
        primary,
        secondary,
        (scene_x * 0.45 + warp + 0.5).rem_euclid(1.0),
    );
    premultiplied_pixel(colour.map(f32::from), alpha.clamp(0.0, 0.42))
}

fn nebula_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let scale = key.field.scale;
    let broad = fbm(scene_x * 2.2 * scale, scene_y * 2.2 * scale, key.field.seed);
    let folds = fbm(
        scene_x * 5.1 * scale + broad * 1.6,
        scene_y * 4.7 * scale - broad * 1.2,
        key.field.seed ^ 0xB529_7A4D,
    );
    let grain = fbm(
        scene_x * 17.0 * scale,
        scene_y * 17.0 * scale,
        key.field.seed ^ 0x68E3_1DA4,
    );
    let density = smoothstep(0.43, 0.78, broad * 0.66 + folds * 0.44) * (0.72 + grain * 0.28);
    let alpha = density.powf(1.22) * 0.24 * key.field.intensity;
    let colour = mix_rgb(
        primary,
        secondary,
        (folds * 0.74 + grain * 0.26).clamp(0.0, 1.0),
    );
    premultiplied_pixel(colour.map(f32::from), alpha.clamp(0.0, 0.40))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mix_rgb(first: [u8; 3], second: [u8; 3], amount: f32) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|index| {
        f32::from(first[index])
            .mul_add(1.0 - amount, f32::from(second[index]) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn premultiplied_pixel(colour: [f32; 3], alpha: f32) -> [u8; 4] {
    let alpha = alpha.clamp(0.0, 1.0);
    let alpha_u8 = (alpha * 255.0).round() as u8;
    let channels = colour.map(|channel| (channel.clamp(0.0, 255.0) * alpha).round() as u8);
    [channels[0], channels[1], channels[2], alpha_u8]
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let normalized = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    normalized * normalized * (3.0 - 2.0 * normalized)
}

fn fbm(mut x: f32, mut y: f32, seed: u32) -> f32 {
    let mut value = 0.0;
    let mut amplitude = 0.54;
    let mut normalization = 0.0;
    for octave in 0_u32..4 {
        value += value_noise(x, y, seed ^ octave.wrapping_mul(0x68BC_21EB)) * amplitude;
        normalization += amplitude;
        x = x.mul_add(1.97, 0.37);
        y = y.mul_add(2.03, -0.29);
        amplitude *= 0.48;
    }
    value / normalization
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let sample = |px: i32, py: i32| {
        let mixed = (px as u32)
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add((py as u32).wrapping_mul(0x85EB_CA6B))
            ^ seed;
        hash01(mixed)
    };
    let top = sample(x0, y0).mul_add(1.0 - sx, sample(x0 + 1, y0) * sx);
    let bottom = sample(x0, y0 + 1).mul_add(1.0 - sx, sample(x0 + 1, y0 + 1) * sx);
    top.mul_add(1.0 - sy, bottom * sy)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MaterialAnchor {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub shape: LightSourceShape,
    pub aspect: f32,
    pub rotation: f32,
    pub phase: f32,
}

impl From<&LightSource> for MaterialAnchor {
    fn from(source: &LightSource) -> Self {
        Self {
            x: source.x,
            y: source.y,
            radius: source.radius,
            shape: source.shape,
            aspect: source.aspect,
            rotation: source.rotation,
            phase: source.phase,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MaterialTextureKey {
    pub width: u32,
    pub height: u32,
    pub field: LightMaterial,
    pub anchors: Vec<MaterialAnchor>,
    pub preset_accent: [u8; 3],
    pub preset_secondary: [u8; 3],
}

#[derive(Default)]
pub(crate) struct MaterialTextureCache {
    device: Option<*mut c_void>,
    key: Option<MaterialTextureKey>,
    pub image: Option<Image>,
    pub revision: u64,
    /// Pixels for the current key that have not been uploaded yet.
    pub pending_upload: Option<(MaterialTextureKey, Vec<u8>)>,
    /// Background job in flight for a key that is not yet current.
    pub generating: Option<MaterialTextureJob>,
}

/// Shared state between the UI thread (submitting/cancelling jobs) and the
/// single material generator thread.
pub(crate) struct MaterialTextureJob {
    key: MaterialTextureKey,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    completed: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

static MATERIAL_THREAD: std::sync::OnceLock<crossbeam_channel::Sender<MaterialTextureRequest>> =
    std::sync::OnceLock::new();

static MATERIAL_WAKEUP: std::sync::OnceLock<Arc<dyn Fn() + Send + Sync>> =
    std::sync::OnceLock::new();

/// Registers a thread-safe wakeup callback invoked whenever the background
/// material worker finishes generating a procedural backdrop texture.
pub fn set_material_wakeup_callback<F>(callback: F)
where
    F: Fn() + Send + Sync + 'static,
{
    let _ = MATERIAL_WAKEUP.set(Arc::new(callback));
}

struct MaterialTextureRequest {
    key: MaterialTextureKey,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    completed: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

/// Lazily starts the material generator thread. One thread serves both the
/// shell and stage caches; each holds at most one in-flight job.
fn material_worker() -> &'static crossbeam_channel::Sender<MaterialTextureRequest> {
    MATERIAL_THREAD.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded::<MaterialTextureRequest>();
        std::thread::Builder::new()
            .name("wavora-materials".to_owned())
            .spawn(move || {
                for request in rx {
                    if request.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        continue;
                    }
                    let pixels = generate_material_texture(&request.key);
                    if !request.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        *request
                            .completed
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pixels);
                        if let Some(wakeup) = MATERIAL_WAKEUP.get() {
                            wakeup();
                        }
                    }
                }
            })
            .expect("spawn material texture worker");
        tx
    })
}

impl MaterialTextureCache {
    /// Ensures the texture for `key` exists (or is being generated) and
    /// uploads any finished pixels on the UI build thread.
    #[allow(unsafe_code)]
    pub(crate) fn prepare(
        &mut self,
        device_raw: *mut c_void,
        ambient: &AmbientLayer,
        preset: VisualPreset,
        logical_width: f32,
        logical_height: f32,
    ) {
        if !ambient.enabled || ambient.field.kind == LightMaterialKind::None {
            self.clear();
            return;
        }
        let (width, height) = material_texture_dimensions(logical_width, logical_height);
        let mut texture_field = ambient.field.clone();
        // Motion only changes the destination transform and never invalidates
        // the generated pixels.
        texture_field.motion = 0.0;
        let (preset_accent, preset_secondary) = if texture_field.palette == LightPalette::Preset {
            (preset.accent, preset.secondary)
        } else {
            ([0; 3], [0; 3])
        };
        let key = MaterialTextureKey {
            width,
            height,
            field: texture_field,
            anchors: if matches!(ambient.field.kind, LightMaterialKind::Watercolor) {
                ambient.sources.iter().map(MaterialAnchor::from).collect()
            } else {
                Vec::new()
            },
            preset_accent,
            preset_secondary,
        };
        let current = self.device == Some(device_raw) && self.key.as_ref() == Some(&key);
        if !current {
            if let Some(job) = self.generating.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if self.image.take().is_some() {
                self.revision = self.revision.wrapping_add(1);
            }
            self.pending_upload = None;
            self.key = Some(key.clone());
            self.device = Some(device_raw);
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let completed = Arc::new(std::sync::Mutex::new(None));
            let job = MaterialTextureJob {
                key: key.clone(),
                cancel: Arc::clone(&cancel),
                completed: Arc::clone(&completed),
            };
            let _ = material_worker().send(MaterialTextureRequest {
                key,
                cancel,
                completed,
            });
            self.generating = Some(job);
            return;
        }
        if let Some(job) = self.generating.as_ref() {
            let done = job
                .completed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(pixels) = done {
                self.pending_upload = Some((job.key.clone(), pixels));
                self.generating = None;
            }
        }
        if let Some((key, pixels)) = self
            .pending_upload
            .take()
            .filter(|(key, _)| self.key.as_ref() == Some(key) && self.device == Some(device_raw))
        {
            // SAFETY: Iris owns this device. Uploaded Images retain
            // their own device reference, matching the application's
            // artwork cache model.
            let device = unsafe { Device::borrow_raw(device_raw.cast()) };
            if let Ok(image) =
                Image::from_bytes(&device, key.width, key.height, Format::Rgba8Unorm, &pixels)
            {
                self.image = Some(image);
                self.revision = self.revision.wrapping_add(1);
            } else {
                self.key = None;
                self.device = None;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        if let Some(job) = self.generating.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if self.image.take().is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
        self.key = None;
        self.device = None;
        self.pending_upload = None;
    }
}
