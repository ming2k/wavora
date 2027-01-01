//! Chroma Wave for devices exposing the Optics single-UAV kernel.
//! A fixed transfer budget bounds WARP cost and avoids PSO churn on resize.
//! The shader receives the actual viewport aspect. The canvas scales the image.
use super::conditioning::ConditionedAudio;
use optics_gfx::{Device, Error, Format, Image, StorageKernel};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 288;
const HEADER: usize = 12;
const PIXELS: usize = WIDTH as usize * HEIGHT as usize;
const CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/chroma.dxil"));

pub(super) struct ChromaWave {
    kernel: StorageKernel,
    words: Vec<u32>,
    rgba: Vec<u8>,
    pub(super) image: Image,
}

impl ChromaWave {
    #[allow(unsafe_code)]
    pub(super) fn new(device: &Device) -> Result<Self, Error> {
        // SAFETY: CODE is built from storage.wgsl and the in-tree Chroma Wave.
        // It binds only u0, bounds every pixel by the two immutable dimensions
        // and owns exactly HEADER + WIDTH * HEIGHT words. No pack supplies DXIL.
        let kernel = unsafe { StorageKernel::from_dxil(device, CODE, HEADER + PIXELS) }?;
        let rgba = vec![0; PIXELS * 4];
        let image = Image::from_bytes(device, WIDTH, HEIGHT, Format::Rgba8Unorm, &rgba)?;
        Ok(Self {
            kernel,
            words: vec![0; HEADER + PIXELS],
            rgba,
            image,
        })
    }

    pub(super) fn render(
        &mut self,
        aspect: f32,
        time: f32,
        audio: &ConditionedAudio,
        params: &[f32],
    ) -> Result<(), Error> {
        self.words[..2].copy_from_slice(&[WIDTH, HEIGHT]);
        self.words[2..HEADER].copy_from_slice(
            &[
                aspect,
                time,
                audio.loudness,
                audio.onset,
                audio.bass,
                audio.treble,
                audio.pitch_norm,
                audio.centroid,
                params[0],
                params[1],
            ]
            .map(f32::to_bits),
        );
        self.kernel
            .dispatch(&mut self.words, [WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1])?;
        for (pixel, word) in self.rgba.chunks_exact_mut(4).zip(&self.words[HEADER..]) {
            pixel.copy_from_slice(&word.to_le_bytes());
        }
        self.image.update_region(0, 0, WIDTH, HEIGHT, &self.rgba)
    }
}

pub(super) fn check() -> Result<(), String> {
    let device = Device::new(true, &[], &[], 0).map_err(|e| e.to_string())?;
    if !StorageKernel::supports_dxil(&device) {
        return Err("Optics storage kernels are unsupported on this device".into());
    }
    let mut wave = ChromaWave::new(&device).map_err(|e| e.to_string())?;
    let mut conditioner = super::AudioConditioner::default();
    let audio = conditioner.update(&Default::default(), false, 0.016, Default::default());
    wave.render(1.0, 0.0, &audio, &super::BUILTIN_DEFAULT_PARAMS)
        .map_err(|e| e.to_string())?;
    if wave.rgba.chunks_exact(4).any(|p| p[3] != 255)
        || wave.rgba.chunks_exact(4).all(|p| p == &wave.rgba[..4])
    {
        return Err("D3D12 Chroma Wave returned an invalid frame".into());
    }
    Ok(())
}
