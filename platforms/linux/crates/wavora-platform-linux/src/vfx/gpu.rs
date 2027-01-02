//! Safe RAII wrapper over Optics GFX's bindless compute pipeline (`OPTICS_GFX_SHADER_ABI = 1`)
//! and ordered GPU submission for external VFX packs (ADR-0010).

#![allow(unsafe_code)]

use optics_gfx::{Device, Format, sys};
use std::ffi::c_void;
use std::ptr;
use wavora_visuals::vfx::{
    VFX_ACCUM_CHANNELS, VFX_AUDIO_TEX_HEIGHT, VFX_AUDIO_TEX_WIDTH, VFX_FLAG_HAS_BACKDROP,
    VFX_FLAG_HAS_TRACK_INFO, VFX_PARTICLE_STRIDE_WORDS, VFX_PARTICLE_WORKGROUP_SIZE,
    VFX_UNIFORM_TEX_WIDTH, VFX_WORKGROUP_SIZE, VfxPushConstants, VfxUniforms,
};

/// Mirrors `OPTICS_GFX_BINDLESS_INVALID` (`UINT32_C(0xffffffff)`) in
/// `<optics/gfx/core.h>` (not emitted by bindgen because of `UINT32_C`).
const OPTICS_GFX_BINDLESS_INVALID: u32 = u32::MAX;

/// Thin RAII owner for a raw `optics_gfx_image` created with custom usage flags
/// (such as `OPTICS_GFX_IMAGE_USAGE_COMPUTE_WRITE`).
pub struct RawGpuImage {
    raw: *mut sys::optics_gfx_image,
    width: u32,
    height: u32,
}

fn validate_rgba8(width: u32, height: u32, data: &[u8]) -> Result<(), String> {
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if bytes == Some(data.len()) && !data.is_empty() {
        Ok(())
    } else {
        Err(format!("invalid RGBA8 buffer for {width}×{height} image"))
    }
}

#[test]
fn rgba8_requires_a_complete_image_before_ffi() {
    assert!(validate_rgba8(2, 1, &[0; 8]).is_ok());
    assert!(validate_rgba8(2, 1, &[0; 7]).is_err());
    assert!(validate_rgba8(0, 1, &[]).is_err());
    assert!(validate_rgba8(u32::MAX, u32::MAX, &[0; 4]).is_err());
}

impl RawGpuImage {
    fn create(
        device: &Device,
        width: u32,
        height: u32,
        usage: sys::optics_gfx_image_usage,
        initial_data: Option<&[u8]>,
    ) -> Result<Self, String> {
        // The native creation descriptor carries a pointer without a length.
        if let Some(bytes) = initial_data {
            validate_rgba8(width, height, bytes)?;
        }
        let mut raw = ptr::null_mut();
        let desc = sys::optics_gfx_image_desc {
            type_: sys::optics_gfx_struct_type::OPTICS_GFX_TYPE_IMAGE_DESC,
            next: ptr::null(),
            width,
            height,
            format: Format::Rgba8Unorm.as_raw(),
            usage,
            initial_data: initial_data.map_or(ptr::null(), |b| b.as_ptr().cast::<c_void>()),
        };
        let res =
            unsafe { sys::optics_gfx_image_create(device.as_raw(), &raw const desc, &raw mut raw) };
        if res != sys::optics_gfx_result::OPTICS_GFX_OK || raw.is_null() {
            return Err(format!("optics_gfx_image_create failed ({res:?})"));
        }
        Ok(Self { raw, width, height })
    }

    /// Uploads full-image RGBA8 bytes into this image.
    ///
    /// # Errors
    /// Returns the graphics backend error if the upload fails.
    pub fn upload_all(&self, bytes: &[u8]) -> Result<(), String> {
        validate_rgba8(self.width, self.height, bytes)?;
        let opts = sys::optics_gfx_image_update_region_opts {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
            data: bytes.as_ptr().cast::<c_void>(),
            row_bytes: 0,
            bytes: bytes.len(),
            premultiply: false,
        };
        let res = unsafe { sys::optics_gfx_image_update_region(self.raw, &raw const opts) };
        if res != sys::optics_gfx_result::OPTICS_GFX_OK {
            return Err(format!("optics_gfx_image_update_region failed ({res:?})"));
        }
        Ok(())
    }

    /// Sampled bindless handle (`binding = 0`).
    #[must_use]
    pub fn sampled_handle(&self) -> u32 {
        unsafe { sys::optics_gfx_image_bindless_handle(self.raw) }
    }

    /// Compute-storage bindless handle (`binding = 1`).
    #[must_use]
    pub fn storage_handle(&self) -> u32 {
        unsafe { sys::optics_gfx_image_bindless_storage_handle(self.raw) }
    }

    /// Raw pointer for drawing through `optics-gfx` canvas commands.
    #[must_use]
    pub fn as_raw(&self) -> *mut sys::optics_gfx_image {
        self.raw
    }

    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

impl Drop for RawGpuImage {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { sys::optics_gfx_image_release(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// RAII owner for a GPU-local `optics_gfx_buffer` registered in Optics's
/// bindless storage-buffer heap (`@group(0) @binding(3)`, ADR-0015).
struct RawGpuStorageBuffer {
    device: *mut sys::optics_gfx_device,
    raw: *mut sys::optics_gfx_buffer,
    handle: u32,
}

impl RawGpuStorageBuffer {
    fn create_zeroed(device: &Device, byte_len: usize) -> Result<Self, String> {
        if byte_len == 0 {
            return Err("storage buffer size must be non-zero".to_owned());
        }
        let zeros = vec![0_u8; byte_len];
        let desc = sys::optics_gfx_buffer_desc {
            type_: sys::optics_gfx_struct_type::OPTICS_GFX_TYPE_BUFFER_DESC,
            next: ptr::null(),
            size: byte_len,
            usage: sys::optics_gfx_buffer_usage::OPTICS_GFX_BUFFER_USAGE_STORAGE as u32,
            location: sys::optics_gfx_buffer_location::OPTICS_GFX_BUFFER_GPU_LOCAL,
            device_address: false,
            initial_data: zeros.as_ptr().cast::<c_void>(),
        };
        let mut raw = ptr::null_mut();
        let res = unsafe {
            sys::optics_gfx_buffer_create(device.as_raw(), &raw const desc, &raw mut raw)
        };
        if res != sys::optics_gfx_result::OPTICS_GFX_OK || raw.is_null() {
            return Err(format!("optics_gfx_buffer_create failed ({res:?})"));
        }

        let reg_desc = sys::optics_gfx_bindless_storage_buffer_desc {
            type_: sys::optics_gfx_struct_type::OPTICS_GFX_TYPE_BINDLESS_STORAGE_BUFFER_DESC,
            next: ptr::null(),
            buffer: raw,
            offset: 0,
            range: byte_len as u64,
        };
        let mut handle = OPTICS_GFX_BINDLESS_INVALID;
        let reg_res = unsafe {
            sys::optics_gfx_bindless_register_storage_buffer(
                device.as_raw(),
                &raw const reg_desc,
                &raw mut handle,
            )
        };
        if reg_res != sys::optics_gfx_result::OPTICS_GFX_OK || handle == OPTICS_GFX_BINDLESS_INVALID
        {
            unsafe { sys::optics_gfx_buffer_release(raw) };
            return Err(format!(
                "optics_gfx_bindless_register_storage_buffer failed ({reg_res:?})"
            ));
        }

        Ok(Self {
            device: device.as_raw(),
            raw,
            handle,
        })
    }

    #[must_use]
    const fn handle(&self) -> u32 {
        self.handle
    }
}

impl Drop for RawGpuStorageBuffer {
    fn drop(&mut self) {
        if self.handle != OPTICS_GFX_BINDLESS_INVALID && !self.device.is_null() {
            // The graphics queue may still reference this descriptor after
            // submission. Retire its slot before dropping the buffer owner.
            unsafe {
                sys::optics_gfx_bindless_retire(self.device, self.handle);
            };
            self.handle = OPTICS_GFX_BINDLESS_INVALID;
        }
        if !self.raw.is_null() {
            unsafe { sys::optics_gfx_buffer_release(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Persistent GPU particle simulation pipeline + state/accumulation buffers
/// attached to a VFX pass (ADR-0015).
struct ParticlePassState {
    pipeline: VfxComputePipeline,
    particle_count: u32,
    particle_buf: RawGpuStorageBuffer,
    accum_buf: Option<(u32, u32, RawGpuStorageBuffer)>,
}

impl ParticlePassState {
    fn create(device: &Device, spirv: &[u32], particle_count: u32) -> Result<Self, String> {
        let pipeline = VfxComputePipeline::from_spirv(device, spirv)?;
        let byte_len = (particle_count as usize)
            .checked_mul(VFX_PARTICLE_STRIDE_WORDS as usize)
            .and_then(|w| w.checked_mul(4))
            .ok_or_else(|| "particle buffer size overflow".to_owned())?;
        let particle_buf = RawGpuStorageBuffer::create_zeroed(device, byte_len)?;
        Ok(Self {
            pipeline,
            particle_count,
            particle_buf,
            accum_buf: None,
        })
    }

    fn ensure_accum(
        &mut self,
        device: &Device,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u32), String> {
        let needs_alloc = self
            .accum_buf
            .as_ref()
            .is_none_or(|(w, h, _)| *w != width || *h != height);
        if needs_alloc {
            let byte_len = (width as usize)
                .checked_mul(height as usize)
                .and_then(|px| px.checked_mul(VFX_ACCUM_CHANNELS as usize))
                .and_then(|ch| ch.checked_mul(4))
                .ok_or_else(|| "particle accum buffer size overflow".to_owned())?;
            let buf = RawGpuStorageBuffer::create_zeroed(device, byte_len)?;
            self.accum_buf = Some((width, height, buf));
        }
        let accum_handle = self
            .accum_buf
            .as_ref()
            .map_or(OPTICS_GFX_BINDLESS_INVALID, |(_, _, b)| b.handle());
        Ok((
            self.particle_buf.handle(),
            accum_handle,
            self.particle_count,
        ))
    }

    fn reset_accum(&mut self) {
        self.accum_buf = None;
    }

    fn clear_state(&mut self, device: &Device) -> Result<(), String> {
        let byte_len = (self.particle_count as usize)
            .checked_mul(VFX_PARTICLE_STRIDE_WORDS as usize)
            .and_then(|w| w.checked_mul(4))
            .ok_or_else(|| "particle buffer size overflow".to_owned())?;
        self.particle_buf = RawGpuStorageBuffer::create_zeroed(device, byte_len)?;
        self.accum_buf = None;
        Ok(())
    }
}

/// RAII wrapper around an `optics_gfx_compute_pipeline` built from validated SPIR-V.
pub struct VfxComputePipeline {
    pipeline: *mut sys::optics_gfx_compute_pipeline,
}

impl VfxComputePipeline {
    /// Creates an Optics bindless compute pipeline from SPIR-V words.
    ///
    /// # Errors
    /// Returns a diagnostic string if module or pipeline creation fails.
    pub fn from_spirv(device: &Device, spirv: &[u32]) -> Result<Self, String> {
        let pipe_desc = sys::optics_gfx_compute_pipeline_desc {
            type_: sys::optics_gfx_struct_type::OPTICS_GFX_TYPE_COMPUTE_PIPELINE_DESC,
            next: ptr::null(),
            spirv: spirv.as_ptr(),
            spirv_word_count: spirv.len(),
            entry_point: c"main".as_ptr(),
            push_constant_bytes: VfxPushConstants::BYTE_SIZE,
        };
        let mut pipeline = ptr::null_mut();
        let pipe_res = unsafe {
            sys::optics_gfx_compute_pipeline_create(
                device.as_raw(),
                &raw const pipe_desc,
                &raw mut pipeline,
            )
        };

        if pipe_res != sys::optics_gfx_result::OPTICS_GFX_OK || pipeline.is_null() {
            return Err(format!(
                "optics_gfx_compute_pipeline_create failed ({pipe_res:?})"
            ));
        }

        Ok(Self { pipeline })
    }

    fn image(&self, push: VfxPushConstants) -> ComputePass<'_> {
        ComputePass {
            pipeline: self,
            groups: [
                push.width.div_ceil(u32::from(VFX_WORKGROUP_SIZE[0])).max(1),
                push.height
                    .div_ceil(u32::from(VFX_WORKGROUP_SIZE[1]))
                    .max(1),
            ],
            push,
        }
    }

    fn particles(&self, push: VfxPushConstants) -> ComputePass<'_> {
        ComputePass {
            pipeline: self,
            groups: [
                push.particle_count
                    .div_ceil(u32::from(VFX_PARTICLE_WORKGROUP_SIZE[0]))
                    .max(1),
                1,
            ],
            push,
        }
    }
}

/// Own the constants until Optics has recorded all commands. A scene pass
/// can depend on both a feedback texture and a particle simulation.
struct ComputePass<'a> {
    pipeline: &'a VfxComputePipeline,
    push: VfxPushConstants,
    groups: [u32; 2],
}

impl ComputePass<'_> {
    fn descriptor(&self) -> sys::optics_gfx_compute_dispatch_opts {
        sys::optics_gfx_compute_dispatch_opts {
            cmd: ptr::null_mut(),
            pipeline: self.pipeline.pipeline,
            push_constants: ptr::from_ref(&self.push).cast(),
            push_bytes: VfxPushConstants::BYTE_SIZE,
            group_x: self.groups[0],
            group_y: self.groups[1],
            group_z: 1,
        }
    }

    fn submit(&self, feedback: Option<&Self>, particles: Option<&Self>) -> Result<(), String> {
        let output = self.descriptor();
        // Fill backwards so the final image is always the last dispatch and
        // missing inputs cost no allocation or dummy dispatch.
        let mut batch = [output; 3];
        let mut start = 2;
        for pass in [particles, feedback].into_iter().flatten() {
            start -= 1;
            batch[start] = pass.descriptor();
        }
        let batch = &batch[start..];
        // SAFETY: Every pipeline and push block lives through this call.
        // Optics copies constants into the command buffer and orders the
        // batch with uploads and subsequent graphics queue submissions.
        let result = unsafe { sys::optics_gfx_compute_submit(batch.as_ptr(), batch.len()) };
        if result != sys::optics_gfx_result::OPTICS_GFX_OK {
            return Err(format!("optics_gfx_compute_submit failed ({result:?})"));
        }
        Ok(())
    }
}

impl Drop for VfxComputePipeline {
    fn drop(&mut self) {
        if !self.pipeline.is_null() {
            unsafe { sys::optics_gfx_compute_pipeline_release(self.pipeline) };
            self.pipeline = ptr::null_mut();
        }
    }
}

/// Double-buffered compute render target with explicit first-frame validity
/// tracking so `sample_prev_frame` never reads uninitialized VRAM on frame 0
/// or immediately after a resize / pack switch.
#[derive(Default)]
struct PingPongTarget {
    a: Option<RawGpuImage>,
    b: Option<RawGpuImage>,
    flip: bool,
    prev_valid: bool,
}

impl PingPongTarget {
    fn reset(&mut self) {
        self.a = None;
        self.b = None;
        self.flip = false;
        self.prev_valid = false;
    }

    fn ensure(&mut self, device: &Device, width: u32, height: u32) -> Result<(), String> {
        if self
            .a
            .as_ref()
            .is_none_or(|img| img.size() != (width, height))
        {
            let usage = sys::optics_gfx_image_usage::OPTICS_GFX_IMAGE_USAGE_COMPUTE_WRITE;
            // Keep the previous pair intact if either allocation fails.
            let a = RawGpuImage::create(device, width, height, usage, None)?;
            let b = RawGpuImage::create(device, width, height, usage, None)?;
            self.a = Some(a);
            self.b = Some(b);
            self.flip = false;
            self.prev_valid = false;
        }
        Ok(())
    }

    fn current_and_prev(&self, fallback: u32, label: &str) -> Result<(&RawGpuImage, u32), String> {
        let (prev, curr) = if self.flip {
            (self.b.as_ref(), self.a.as_ref())
        } else {
            (self.a.as_ref(), self.b.as_ref())
        };
        let curr = curr.ok_or_else(|| format!("missing {label} VFX target"))?;
        let prev_handle = if self.prev_valid {
            prev.map_or(fallback, RawGpuImage::sampled_handle)
        } else {
            fallback
        };
        Ok((curr, prev_handle))
    }

    fn advance(&mut self) {
        self.flip = !self.flip;
        self.prev_valid = true;
    }
}

/// GPU resources owned by the active external VFX pack (uniform texture, audio
/// texture, ping-pong compute outputs, lyric textures, and compiled pipelines).
pub struct VfxGpuState {
    uniforms_image: RawGpuImage,
    last_uniforms_bytes: Option<[u8; (VFX_UNIFORM_TEX_WIDTH * 4) as usize]>,
    audio_image: RawGpuImage,
    last_audio_bytes: Option<[u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize]>,
    fallback_image: RawGpuImage,
    output: PingPongTarget,
    buffer_a: PingPongTarget,
    overlay: PingPongTarget,
    post: PingPongTarget,
    lyric_slots: [Option<(u64, RawGpuImage)>; 3],
    /// Bounded pool (at most 3) of evicted lyric textures reused in place via
    /// `upload_all` to avoid per-cue Vulkan image creation/destruction churn
    /// under rapid lyric updates (ADR-0027 `INV-SYNC-08`).
    recycled_lyric_images: Vec<RawGpuImage>,
    track_info_slot: Option<(u64, RawGpuImage)>,
    main_pipeline: Option<VfxComputePipeline>,
    buffer_a_pipeline: Option<VfxComputePipeline>,
    primary_particles: Option<ParticlePassState>,
    lyrics_pipeline: Option<VfxComputePipeline>,
    lyrics_particles: Option<ParticlePassState>,
    overlay_pipeline: Option<VfxComputePipeline>,
    per_pass_uniform_upload: bool,
    active_pack_id: Option<String>,
}

impl VfxGpuState {
    /// Allocates device-resident shared textures (`iUniforms`, `iAudio`, `1x1`
    /// fallback).
    ///
    /// # Errors
    /// Returns a diagnostic if Optics image creation fails.
    pub fn new(device: &Device) -> Result<Self, String> {
        let zero_uniforms = [0_u8; (VFX_UNIFORM_TEX_WIDTH * 4) as usize];
        let zero_audio = [0_u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize];
        let zero_pixel = [0_u8; 4];

        let sampled_usage = sys::optics_gfx_image_usage::OPTICS_GFX_IMAGE_USAGE_SAMPLED;
        let uniforms_image = RawGpuImage::create(
            device,
            VFX_UNIFORM_TEX_WIDTH,
            1,
            sampled_usage,
            Some(&zero_uniforms),
        )?;
        let audio_image = RawGpuImage::create(
            device,
            VFX_AUDIO_TEX_WIDTH,
            VFX_AUDIO_TEX_HEIGHT,
            sampled_usage,
            Some(&zero_audio),
        )?;
        let fallback_image = RawGpuImage::create(device, 1, 1, sampled_usage, Some(&zero_pixel))?;

        Ok(Self {
            uniforms_image,
            last_uniforms_bytes: None,
            audio_image,
            last_audio_bytes: None,
            fallback_image,
            output: PingPongTarget::default(),
            buffer_a: PingPongTarget::default(),
            overlay: PingPongTarget::default(),
            post: PingPongTarget::default(),
            lyric_slots: [None, None, None],
            recycled_lyric_images: Vec::new(),
            track_info_slot: None,
            main_pipeline: None,
            buffer_a_pipeline: None,
            primary_particles: None,
            lyrics_pipeline: None,
            lyrics_particles: None,
            overlay_pipeline: None,
            per_pass_uniform_upload: false,
            active_pack_id: None,
        })
    }

    /// Installs all compiled SPIR-V pipeline stages belonging to a single
    /// unified VFX pack (Pass 1 `entry` + optional `buffer_a`, optional Pass 2
    /// `HiDPI` `lyrics_pass`, optional Pass 3 `HiDPI` `overlay_pass`, and
    /// optional `[particles]` simulation).
    ///
    /// # Errors
    /// Returns a diagnostic if pipeline creation fails.
    #[allow(clippy::too_many_arguments)]
    pub fn set_pack_pipelines(
        &mut self,
        device: &Device,
        pack_id: &str,
        main_spirv: &[u32],
        buffer_a_spirv: Option<&[u32]>,
        lyrics_spirv: Option<&[u32]>,
        overlay_spirv: Option<&[u32]>,
        particles: Option<(&[u32], u32)>,
        per_pass_uniform_upload: bool,
    ) -> Result<(), String> {
        let main = VfxComputePipeline::from_spirv(device, main_spirv)?;
        let buffer_a = match buffer_a_spirv {
            Some(spv) => Some(VfxComputePipeline::from_spirv(device, spv)?),
            None => None,
        };
        let lyrics = match lyrics_spirv {
            Some(spv) => Some(VfxComputePipeline::from_spirv(device, spv)?),
            None => None,
        };
        let overlay = match overlay_spirv {
            Some(spv) => Some(VfxComputePipeline::from_spirv(device, spv)?),
            None => None,
        };
        let particle_state = match particles {
            Some((spv, count)) => Some(ParticlePassState::create(device, spv, count)?),
            None => None,
        };
        let (primary_particles, lyrics_particles) = if lyrics.is_some() {
            (None, particle_state)
        } else {
            (particle_state, None)
        };
        self.main_pipeline = Some(main);
        self.buffer_a_pipeline = buffer_a;
        self.lyrics_pipeline = lyrics;
        self.overlay_pipeline = overlay;
        self.primary_particles = primary_particles;
        self.lyrics_particles = lyrics_particles;
        self.per_pass_uniform_upload = per_pass_uniform_upload;
        self.active_pack_id = Some(pack_id.to_owned());
        if self.overlay_pipeline.is_none() {
            self.post = PingPongTarget::default();
        }
        self.reset_targets();
        Ok(())
    }

    /// Clears all installed pack pipelines and resets ping-pong targets.
    pub fn clear_pack_pipelines(&mut self) {
        self.main_pipeline = None;
        self.buffer_a_pipeline = None;
        self.lyrics_pipeline = None;
        self.overlay_pipeline = None;
        self.primary_particles = None;
        self.lyrics_particles = None;
        self.per_pass_uniform_upload = false;
        self.active_pack_id = None;
        self.post = PingPongTarget::default();
        self.reset_targets();
    }

    pub(super) fn reset_targets(&mut self) {
        self.output.reset();
        self.buffer_a.reset();
        if let Some(p) = &mut self.primary_particles {
            p.reset_accum();
        }
        self.overlay.reset();
        if let Some(p) = &mut self.lyrics_particles {
            p.reset_accum();
        }
        self.post.reset();
        self.recycled_lyric_images.clear();
    }

    /// Clears all active GPU particle pools and HDR accumulators (e.g., on
    /// track switch or non-contiguous timeline seek so stale particles vanish).
    pub fn reset_particles(&mut self, device: &Device) {
        if let Some(p) = &mut self.primary_particles {
            let _ = p.clear_state(device);
        }
        if let Some(p) = &mut self.lyrics_particles {
            let _ = p.clear_state(device);
        }
    }

    #[must_use]
    pub fn active_pack_id(&self) -> Option<&str> {
        self.active_pack_id.as_deref()
    }

    #[must_use]
    pub fn has_overlay_pipeline(&self) -> bool {
        self.overlay_pipeline.is_some()
    }

    /// Migrates already-resident lyric textures into their target
    /// `{0=prev, 1=curr, 2=next}` slots by matching `CueKey` (e.g. `next → curr`,
    /// `curr → prev`) with zero allocation or VRAM upload, recycling any
    /// evicted image handles into the bounded reuse pool (ADR-0013 `INV-SYNC-04`,
    /// ADR-0027 `INV-SYNC-08`).
    ///
    /// Returns `[bool; 3]` indicating which slots already hold the desired key
    /// (or are intentionally empty when `desired_keys[i]` is `None`).
    pub fn sync_lyric_slot_keys(&mut self, desired_keys: [Option<u64>; 3]) -> [bool; 3] {
        migrate_lyric_slots_with_pool(
            &mut self.lyric_slots,
            desired_keys,
            &mut self.recycled_lyric_images,
        )
    }

    pub(super) fn invalidate_text(&mut self) {
        for slot in &mut self.lyric_slots {
            if let Some((_, img)) = slot.take()
                && self.recycled_lyric_images.len() < 3
            {
                self.recycled_lyric_images.push(img);
            }
        }
        self.track_info_slot = None;
    }

    /// Whether slot `0=prev, 1=curr, 2=next` currently holds an uploaded GPU
    /// lyric texture (false while awaiting asynchronous rasterization).
    #[must_use]
    pub fn lyric_slot_resident(&self, slot: usize) -> bool {
        self.lyric_slots.get(slot).is_some_and(Option::is_some)
    }

    /// Whether the track metadata texture is resident and matches `key`.
    #[must_use]
    pub fn track_info_matches(&self, key: Option<u64>) -> bool {
        match (key, &self.track_info_slot) {
            (None, None) => true,
            (Some(k), Some((existing, _))) => *existing == k,
            _ => false,
        }
    }

    /// Uploads a rasterized track metadata texture only when its `key` changes.
    ///
    /// # Errors
    /// Returns an error if the texture cannot be created.
    pub fn update_track_info_texture(
        &mut self,
        device: &Device,
        track_key: Option<u64>,
        size: (u32, u32),
        rgba: Option<&[u8]>,
    ) -> Result<(), String> {
        match (track_key, rgba) {
            (Some(key), Some(bytes)) if size.0 > 0 && size.1 > 0 => {
                if self
                    .track_info_slot
                    .as_ref()
                    .is_some_and(|(k, img)| *k == key && img.size() == size)
                {
                    return Ok(());
                }
                let img = RawGpuImage::create(
                    device,
                    size.0,
                    size.1,
                    sys::optics_gfx_image_usage::OPTICS_GFX_IMAGE_USAGE_SAMPLED,
                    Some(bytes),
                )?;
                self.track_info_slot = Some((key, img));
            }
            _ => {
                self.track_info_slot = None;
            }
        }
        Ok(())
    }

    /// Uploads a rasterized semantic lyric texture for slot `0=prev, 1=curr, 2=next`
    /// only when its `key` changes, reusing matching-size GPU images in place
    /// via `upload_all` whenever available (ADR-0027 `INV-SYNC-08`).
    ///
    /// # Errors
    /// Returns an error if the texture cannot be created or updated.
    pub fn update_lyric_texture(
        &mut self,
        device: &Device,
        slot: usize,
        cue_key: Option<u64>,
        size: (u32, u32),
        rgba: Option<&[u8]>,
    ) -> Result<(), String> {
        if slot >= self.lyric_slots.len() {
            return Ok(());
        }
        match (cue_key, rgba) {
            (Some(key), Some(bytes)) if size.0 > 0 && size.1 > 0 => {
                if self.lyric_slots[slot]
                    .as_ref()
                    .is_some_and(|(k, img)| *k == key && img.size() == size)
                {
                    return Ok(());
                }
                if let Some((slot_key, img)) = self.lyric_slots[slot].as_mut()
                    && img.size() == size
                {
                    img.upload_all(bytes)?;
                    *slot_key = key;
                    return Ok(());
                }
                if let Some(pos) = self
                    .recycled_lyric_images
                    .iter()
                    .position(|img| img.size() == size)
                {
                    let img = self.recycled_lyric_images.swap_remove(pos);
                    img.upload_all(bytes)?;
                    if let Some((_, old)) = self.lyric_slots[slot].replace((key, img))
                        && self.recycled_lyric_images.len() < 3
                    {
                        self.recycled_lyric_images.push(old);
                    }
                    return Ok(());
                }
                let img = RawGpuImage::create(
                    device,
                    size.0,
                    size.1,
                    sys::optics_gfx_image_usage::OPTICS_GFX_IMAGE_USAGE_SAMPLED,
                    Some(bytes),
                )?;
                if let Some((_, old)) = self.lyric_slots[slot].replace((key, img))
                    && self.recycled_lyric_images.len() < 3
                {
                    self.recycled_lyric_images.push(old);
                }
            }
            _ => {
                if let Some((_, old)) = self.lyric_slots[slot].take()
                    && self.recycled_lyric_images.len() < 3
                {
                    self.recycled_lyric_images.push(old);
                }
            }
        }
        Ok(())
    }

    /// Executes the active VFX compute pipeline(s) for this frame and returns
    /// the raw `optics_gfx_image` handle containing the freshly rendered frame.
    ///
    /// # Errors
    /// Returns a diagnostic if target allocation, upload, or dispatch fails.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        device: &Device,
        backdrop_size: (u32, u32),
        lyrics_size: (u32, u32),
        uniforms: &VfxUniforms,
        lyrics_uniforms: &VfxUniforms,
        overlay_uniforms: Option<&VfxUniforms>,
        audio_rgba: &[u8],
        cover_image: Option<*mut c_void>,
        lyric_cue_gen: u32,
    ) -> Result<*mut sys::optics_gfx_image, String> {
        let scene_img = self.render_scene_frame(
            device,
            backdrop_size,
            lyrics_size,
            uniforms,
            lyrics_uniforms,
            audio_rgba,
            cover_image,
            lyric_cue_gen,
        )?;
        if self.overlay_pipeline.is_some() {
            let ov_u = overlay_uniforms.unwrap_or(lyrics_uniforms);
            let (ov_w, ov_h) = if self.lyrics_pipeline.is_some() {
                lyrics_size
            } else {
                backdrop_size
            };
            // Match Lyrics Curtain degradation: if Pass 3 overlay dispatch
            // fails, preserve the already-rendered Pass 1+2 scene image.
            if let Ok(post_img) = self.render_overlay_pass(
                device,
                ov_w,
                ov_h,
                ov_u,
                scene_img,
                cover_image,
                lyric_cue_gen,
            ) {
                return Ok(post_img);
            }
        }
        Ok(scene_img)
    }

    fn upload_uniforms_if_changed(&mut self, uniforms: &VfxUniforms) -> Result<(), String> {
        let bytes = uniforms.to_rgba8_bytes();
        if self.last_uniforms_bytes.as_ref() == Some(&bytes) {
            return Ok(());
        }
        self.uniforms_image.upload_all(&bytes)?;
        self.last_uniforms_bytes = Some(bytes);
        Ok(())
    }

    fn upload_audio_if_changed(&mut self, audio_rgba: &[u8]) -> Result<(), String> {
        let expected = (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize;
        if audio_rgba.len() == expected
            && self
                .last_audio_bytes
                .as_ref()
                .is_some_and(|prev| prev.as_slice() == audio_rgba)
        {
            return Ok(());
        }
        self.audio_image.upload_all(audio_rgba)?;
        if let Ok(arr) = audio_rgba.try_into() {
            self.last_audio_bytes = Some(arr);
        }
        Ok(())
    }

    /// Executes Pass 1 (`Backdrop` / `Stage`) and optional Pass 2 (`Lyrics`)
    /// without running Pass 3 (`Overlay`). Pass 2 renders at full `lyrics_size`
    /// (decoupled from Pass 1's `render_scale`, ADR-0015) so typography and
    /// GPU particles remain razor-sharp.
    ///
    /// # Errors
    /// Returns a diagnostic if target allocation, upload, or dispatch fails.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_frame(
        &mut self,
        device: &Device,
        backdrop_size: (u32, u32),
        lyrics_size: (u32, u32),
        uniforms: &VfxUniforms,
        lyrics_uniforms: &VfxUniforms,
        audio_rgba: &[u8],
        cover_image: Option<*mut c_void>,
        lyric_cue_gen: u32,
    ) -> Result<*mut sys::optics_gfx_image, String> {
        let width = backdrop_size.0.clamp(16, 4096);
        let height = backdrop_size.1.clamp(16, 4096);
        let l_width = lyrics_size.0.clamp(16, 4096);
        let l_height = lyrics_size.1.clamp(16, 4096);
        self.ensure_scene_targets(device, width, height, l_width, l_height)?;

        self.upload_uniforms_if_changed(uniforms)?;
        self.upload_audio_if_changed(audio_rgba)?;

        let sampler_handle =
            unsafe { sys::optics_gfx_device_default_sampler_handle(device.as_raw()) };
        if sampler_handle == OPTICS_GFX_BINDLESS_INVALID {
            return Err("optics_gfx_device_default_sampler_handle returned INVALID".to_owned());
        }

        let fallback = self.fallback_image.sampled_handle();
        let cover_handle = Self::resolve_image_handle(cover_image, fallback);

        let (curr_target, prev_frame_handle) = self.output.current_and_prev(fallback, "current")?;

        let lyric_prev_handle = self.lyric_slots[0]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let lyric_curr_handle = self.lyric_slots[1]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let lyric_next_handle = self.lyric_slots[2]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let (track_info_handle, track_info_flag) = match &self.track_info_slot {
            Some((_, img)) => (img.sampled_handle(), VFX_FLAG_HAS_TRACK_INFO),
            None => (fallback, 0),
        };

        let mut backdrop_handle = fallback;
        let mut final_image: Option<*mut sys::optics_gfx_image> = None;

        if self.main_pipeline.is_some() {
            let mut main_prev_handle = prev_frame_handle;
            let feedback = if let Some(buffer_a) = &self.buffer_a_pipeline {
                let (curr_buf_a, buf_a_prev_handle) =
                    self.buffer_a.current_and_prev(fallback, "buffer_a")?;
                let buf_a_push = VfxPushConstants {
                    out_handle: curr_buf_a.storage_handle(),
                    sampler_handle,
                    uniforms_handle: self.uniforms_image.sampled_handle(),
                    audio_handle: self.audio_image.sampled_handle(),
                    cover_handle,
                    prev_frame_handle: buf_a_prev_handle,
                    backdrop_handle: fallback,
                    lyric_prev_handle,
                    lyric_curr_handle,
                    lyric_next_handle,
                    width,
                    height,
                    flags: track_info_flag,
                    particle_buf_handle: OPTICS_GFX_BINDLESS_INVALID,
                    accum_buf_handle: OPTICS_GFX_BINDLESS_INVALID,
                    particle_count: 0,
                    lyric_cue_gen,
                    track_info_handle,
                    pass_scale: uniforms.i_resolution[3],
                };
                main_prev_handle = curr_buf_a.sampled_handle();
                Some(buffer_a.image(buf_a_push))
            } else {
                None
            };

            let (p_buf, a_buf, p_count, simulation) =
                if let Some(particles) = &mut self.primary_particles {
                    let (pb, ab, pc) = particles.ensure_accum(device, width, height)?;
                    let p_push = VfxPushConstants {
                        out_handle: curr_target.storage_handle(),
                        sampler_handle,
                        uniforms_handle: self.uniforms_image.sampled_handle(),
                        audio_handle: self.audio_image.sampled_handle(),
                        cover_handle,
                        prev_frame_handle: main_prev_handle,
                        backdrop_handle: fallback,
                        lyric_prev_handle,
                        lyric_curr_handle,
                        lyric_next_handle,
                        width,
                        height,
                        flags: track_info_flag,
                        particle_buf_handle: pb,
                        accum_buf_handle: ab,
                        particle_count: pc,
                        lyric_cue_gen,
                        track_info_handle,
                        pass_scale: uniforms.i_resolution[3],
                    };
                    (pb, ab, pc, Some(particles.pipeline.particles(p_push)))
                } else {
                    (
                        OPTICS_GFX_BINDLESS_INVALID,
                        OPTICS_GFX_BINDLESS_INVALID,
                        0,
                        None,
                    )
                };

            if let Some(main) = &self.main_pipeline {
                let push = VfxPushConstants {
                    out_handle: curr_target.storage_handle(),
                    sampler_handle,
                    uniforms_handle: self.uniforms_image.sampled_handle(),
                    audio_handle: self.audio_image.sampled_handle(),
                    cover_handle,
                    prev_frame_handle: main_prev_handle,
                    backdrop_handle: fallback,
                    lyric_prev_handle,
                    lyric_curr_handle,
                    lyric_next_handle,
                    width,
                    height,
                    flags: track_info_flag,
                    particle_buf_handle: p_buf,
                    accum_buf_handle: a_buf,
                    particle_count: p_count,
                    lyric_cue_gen,
                    track_info_handle,
                    pass_scale: uniforms.i_resolution[3],
                };
                main.image(push)
                    .submit(feedback.as_ref(), simulation.as_ref())?;
                if feedback.is_some() {
                    self.buffer_a.advance();
                }
                backdrop_handle = curr_target.sampled_handle();
                final_image = Some(curr_target.as_raw());
                self.output.advance();
            }
        }

        if self.lyrics_pipeline.is_some() {
            // WGSL passes read `i_resolution()` directly from push constants
            // (`width`, `height`, `pass_scale`), avoiding a second synchronous
            // GPU uniform upload per frame. Only precompiled `.spv` passes
            // that may read `i_resolution` from `uniforms_image` re-upload.
            if self.per_pass_uniform_upload {
                self.upload_uniforms_if_changed(lyrics_uniforms)?;
            }
            let (curr_ov, ov_prev_handle) =
                self.overlay.current_and_prev(fallback, "lyrics overlay")?;
            let flags = (if self.main_pipeline.is_some() {
                VFX_FLAG_HAS_BACKDROP
            } else {
                0
            }) | track_info_flag;

            let (p_buf, a_buf, p_count, simulation) =
                if let Some(particles) = &mut self.lyrics_particles {
                    let (pb, ab, pc) = particles.ensure_accum(device, l_width, l_height)?;
                    let p_push = VfxPushConstants {
                        out_handle: curr_ov.storage_handle(),
                        sampler_handle,
                        uniforms_handle: self.uniforms_image.sampled_handle(),
                        audio_handle: self.audio_image.sampled_handle(),
                        cover_handle,
                        prev_frame_handle: ov_prev_handle,
                        backdrop_handle,
                        lyric_prev_handle,
                        lyric_curr_handle,
                        lyric_next_handle,
                        width: l_width,
                        height: l_height,
                        flags,
                        particle_buf_handle: pb,
                        accum_buf_handle: ab,
                        particle_count: pc,
                        lyric_cue_gen,
                        track_info_handle,
                        pass_scale: lyrics_uniforms.i_resolution[3],
                    };
                    (pb, ab, pc, Some(particles.pipeline.particles(p_push)))
                } else {
                    (
                        OPTICS_GFX_BINDLESS_INVALID,
                        OPTICS_GFX_BINDLESS_INVALID,
                        0,
                        None,
                    )
                };

            if let Some(lyrics_pipe) = &self.lyrics_pipeline {
                let push = VfxPushConstants {
                    out_handle: curr_ov.storage_handle(),
                    sampler_handle,
                    uniforms_handle: self.uniforms_image.sampled_handle(),
                    audio_handle: self.audio_image.sampled_handle(),
                    cover_handle,
                    prev_frame_handle: ov_prev_handle,
                    backdrop_handle,
                    lyric_prev_handle,
                    lyric_curr_handle,
                    lyric_next_handle,
                    width: l_width,
                    height: l_height,
                    flags,
                    particle_buf_handle: p_buf,
                    accum_buf_handle: a_buf,
                    particle_count: p_count,
                    lyric_cue_gen,
                    track_info_handle,
                    pass_scale: lyrics_uniforms.i_resolution[3],
                };
                lyrics_pipe.image(push).submit(None, simulation.as_ref())?;
                final_image = Some(curr_ov.as_raw());
                self.overlay.advance();
            }
        }

        final_image.ok_or_else(|| "no active VFX scene compute pipeline".to_owned())
    }

    /// Executes Pass 3 (`Overlay`) over an arbitrary sampled `backdrop_image`
    /// (either Pass 1+2's GPU output or an offscreen full-scene UI capture) at
    /// `(width, height)`.
    ///
    /// # Errors
    /// Returns a diagnostic if no overlay pipeline is installed or dispatch fails.
    #[allow(clippy::too_many_arguments)]
    pub fn render_overlay_pass(
        &mut self,
        device: &Device,
        width: u32,
        height: u32,
        overlay_uniforms: &VfxUniforms,
        backdrop_image: *mut sys::optics_gfx_image,
        cover_image: Option<*mut c_void>,
        lyric_cue_gen: u32,
    ) -> Result<*mut sys::optics_gfx_image, String> {
        if self.overlay_pipeline.is_none() {
            return Err("no active VFX overlay compute pipeline".to_owned());
        }
        let width = width.clamp(16, 4096);
        let height = height.clamp(16, 4096);
        self.ensure_post_target(device, width, height)?;

        if self.per_pass_uniform_upload || self.last_uniforms_bytes.is_none() {
            self.upload_uniforms_if_changed(overlay_uniforms)?;
        }

        let sampler_handle =
            unsafe { sys::optics_gfx_device_default_sampler_handle(device.as_raw()) };
        if sampler_handle == OPTICS_GFX_BINDLESS_INVALID {
            return Err("optics_gfx_device_default_sampler_handle returned INVALID".to_owned());
        }

        let fallback = self.fallback_image.sampled_handle();
        let cover_handle = Self::resolve_image_handle(cover_image, fallback);
        let backdrop_handle = Self::resolve_image_handle(
            (!backdrop_image.is_null()).then_some(backdrop_image.cast::<c_void>()),
            fallback,
        );
        let has_backdrop = u32::from(backdrop_handle != fallback);

        let lyric_prev_handle = self.lyric_slots[0]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let lyric_curr_handle = self.lyric_slots[1]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let lyric_next_handle = self.lyric_slots[2]
            .as_ref()
            .map_or(fallback, |(_, img)| img.sampled_handle());
        let (track_info_handle, track_info_flag) = match &self.track_info_slot {
            Some((_, img)) => (img.sampled_handle(), VFX_FLAG_HAS_TRACK_INFO),
            None => (fallback, 0),
        };
        let overlay_flags = (if has_backdrop != 0 {
            VFX_FLAG_HAS_BACKDROP
        } else {
            0
        }) | track_info_flag;

        let (curr_post, post_prev_handle) = self.post.current_and_prev(fallback, "post overlay")?;
        let push = VfxPushConstants {
            out_handle: curr_post.storage_handle(),
            sampler_handle,
            uniforms_handle: self.uniforms_image.sampled_handle(),
            audio_handle: self.audio_image.sampled_handle(),
            cover_handle,
            prev_frame_handle: post_prev_handle,
            backdrop_handle,
            lyric_prev_handle,
            lyric_curr_handle,
            lyric_next_handle,
            width,
            height,
            flags: overlay_flags,
            particle_buf_handle: OPTICS_GFX_BINDLESS_INVALID,
            accum_buf_handle: OPTICS_GFX_BINDLESS_INVALID,
            particle_count: 0,
            lyric_cue_gen,
            track_info_handle,
            pass_scale: overlay_uniforms.i_resolution[3],
        };
        let Some(overlay_pipe) = &self.overlay_pipeline else {
            return Err("no active VFX overlay compute pipeline".to_owned());
        };
        overlay_pipe.image(push).submit(None, None)?;
        let out = curr_post.as_raw();
        self.post.advance();
        Ok(out)
    }

    fn resolve_image_handle(image: Option<*mut c_void>, fallback: u32) -> u32 {
        image
            .and_then(|ptr| {
                let raw = ptr.cast::<sys::optics_gfx_image>();
                if raw.is_null() {
                    None
                } else {
                    let h = unsafe { sys::optics_gfx_image_bindless_handle(raw) };
                    (h != OPTICS_GFX_BINDLESS_INVALID).then_some(h)
                }
            })
            .unwrap_or(fallback)
    }

    fn ensure_scene_targets(
        &mut self,
        device: &Device,
        width: u32,
        height: u32,
        lyrics_width: u32,
        lyrics_height: u32,
    ) -> Result<(), String> {
        self.output.ensure(device, width, height)?;
        if self.buffer_a_pipeline.is_some() {
            self.buffer_a.ensure(device, width, height)?;
        }
        if self.lyrics_pipeline.is_some() {
            self.overlay.ensure(device, lyrics_width, lyrics_height)?;
        }
        Ok(())
    }

    fn ensure_post_target(
        &mut self,
        device: &Device,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        self.post.ensure(device, width, height)
    }
}

#[test]
fn compute_batches_survive_resize_and_pack_replacement() {
    use wavora_visuals::vfx::{compile_vfx_particle_wgsl, compile_vfx_wgsl};

    let device = match Device::new(true, &[], &[], 0) {
        Ok(device) => device,
        Err(error) => {
            assert!(
                std::env::var("OPTICS_TEST_REQUIRE_GPU").as_deref() != Ok("1"),
                "required GPU unavailable: {error:?}"
            );
            eprintln!("skipping VFX compute test without GPU: {error:?}");
            return;
        }
    };
    let image = compile_vfx_wgsl(
        r"fn main_image(px: vec2<f32>) -> vec4<f32> {
            let uv = px / i_resolution().xy;
            let p = sample_particles_and_decay(px, 0.85);
            return sample_prev_frame(uv) + sample_backdrop(uv) + vec4<f32>(p, 1.0);
        }",
        None,
    )
    .unwrap();
    let sim = compile_vfx_particle_wgsl(
        r"fn main_particle(id: u32) {
            var particle = particle_load(id);
            particle.pos_age.x += 0.1;
            particle_store(id, particle);
            splat_particle_disc(vec2<f32>(8.0), 1.0, vec3<f32>(0.125));
        }",
        None,
    )
    .unwrap();
    let mut gpu = VfxGpuState::new(&device).unwrap();
    let mut audio = [0_u8; (VFX_AUDIO_TEX_WIDTH * VFX_AUDIO_TEX_HEIGHT * 4) as usize];
    let mut uniforms = VfxUniforms::default();
    let lyrics = VfxUniforms::default();
    // Exercise both attachment points for particles. Odd sizes and 65
    // particles also exercise partially populated workgroups.
    for with_lyrics in [false, true] {
        gpu.set_pack_pipelines(
            &device,
            "test",
            &image.spirv,
            Some(&image.spirv),
            with_lyrics.then_some(&image.spirv),
            Some(&image.spirv),
            Some((&sim.spirv, 65)),
            with_lyrics,
        )
        .unwrap();
        for i in 0..16_u8 {
            let size = 17 + u32::from(i / 4);
            audio[0] = i;
            uniforms.i_time[0] = f32::from(i);
            let output = gpu
                .render_frame(
                    &device,
                    (size, 19),
                    (size * 2, 39),
                    &uniforms,
                    &lyrics,
                    None,
                    &audio,
                    None,
                    u32::from(i),
                )
                .unwrap();
            // An overlay failure quietly falls back to the scene. Require
            // the newly rendered post target, including after each resize.
            let expected = if i % 2 == 0 { &gpu.post.b } else { &gpu.post.a };
            assert_eq!(output, expected.as_ref().unwrap().as_raw());
            assert_eq!(gpu.buffer_a.flip, gpu.output.flip);
            assert_eq!(gpu.overlay.prev_valid, with_lyrics);
            if i % 4 == 2 {
                gpu.reset_particles(&device);
            }
        }
    }
    gpu.clear_pack_pipelines();
}

/// Migrates existing keyed resources across `{0=prev, 1=curr, 2=next}` slots
/// in O(1) without reallocating or re-uploading matching keys, pushing any
/// evicted resources into `recycled` (bounded to at most 3 entries) for
/// in-place reuse.
pub(crate) fn migrate_lyric_slots_with_pool<T>(
    slots: &mut [Option<(u64, T)>; 3],
    desired_keys: [Option<u64>; 3],
    recycled: &mut Vec<T>,
) -> [bool; 3] {
    let mut pool = [slots[0].take(), slots[1].take(), slots[2].take()];
    let mut satisfied = [false; 3];
    for (slot_idx, desired) in desired_keys.into_iter().enumerate() {
        let Some(key) = desired else {
            satisfied[slot_idx] = true;
            continue;
        };
        if let Some(found) = pool
            .iter_mut()
            .find(|entry| entry.as_ref().is_some_and(|(k, _)| *k == key))
            .and_then(Option::take)
        {
            slots[slot_idx] = Some(found);
            satisfied[slot_idx] = true;
        }
    }
    for leftover in pool.into_iter().flatten() {
        if recycled.len() < 3 {
            recycled.push(leftover.1);
        }
    }
    satisfied
}

#[test]
fn migrate_lyric_slots_rotates_handles_zero_copy_and_recycles_evicted_textures() {
    let mut slots: [Option<(u64, &'static str)>; 3] = [
        Some((10, "tex10")),
        Some((11, "tex11")),
        Some((12, "tex12")),
    ];
    let mut recycled = Vec::new();

    // Cue advances by 1: prev=11, curr=12, next=13. tex10 is recycled for reuse.
    let hits =
        migrate_lyric_slots_with_pool(&mut slots, [Some(11), Some(12), Some(13)], &mut recycled);
    assert_eq!(hits, [true, true, false]);
    assert_eq!(slots[0], Some((11, "tex11")));
    assert_eq!(slots[1], Some((12, "tex12")));
    assert_eq!(slots[2], None);
    assert_eq!(recycled, vec!["tex10"]);

    // Steady-state frame with identical keys: all 3 hit with zero work.
    slots[2] = Some((13, "tex13"));
    let steady =
        migrate_lyric_slots_with_pool(&mut slots, [Some(11), Some(12), Some(13)], &mut recycled);
    assert_eq!(steady, [true, true, true]);
    assert_eq!(slots[0], Some((11, "tex11")));
    assert_eq!(slots[1], Some((12, "tex12")));
    assert_eq!(slots[2], Some((13, "tex13")));
    assert_eq!(recycled, vec!["tex10"]);

    // Clearing all slots bounds the recycle pool to at most 3 images.
    let cleared = migrate_lyric_slots_with_pool(&mut slots, [None, None, None], &mut recycled);
    assert_eq!(cleared, [true, true, true]);
    assert_eq!(recycled.len(), 3);
}

#[test]
fn rapid_lyric_rotations_recycle_gpu_images_in_place() {
    let device = match Device::new(true, &[], &[], 0) {
        Ok(device) => device,
        Err(error) => {
            assert!(
                std::env::var("OPTICS_TEST_REQUIRE_GPU").as_deref() != Ok("1"),
                "required GPU unavailable: {error:?}"
            );
            eprintln!("skipping GPU lyric recycle test without GPU: {error:?}");
            return;
        }
    };
    let mut gpu = VfxGpuState::new(&device).unwrap();
    let rgba = vec![128_u8; 64 * 16 * 4];
    let mut seen_ptrs = std::collections::HashSet::new();

    // Populate all 3 slots initially (keys 1, 2, 3).
    assert_eq!(
        gpu.sync_lyric_slot_keys([Some(1), Some(2), Some(3)]),
        [false, false, false]
    );
    for (slot, key) in [(0, 1), (1, 2), (2, 3)] {
        gpu.update_lyric_texture(&device, slot, Some(key), (64, 16), Some(&rgba))
            .unwrap();
        seen_ptrs.insert(gpu.lyric_slots[slot].as_ref().unwrap().1.as_raw() as usize);
    }
    assert_eq!(seen_ptrs.len(), 3);

    // Advance rapidly through 12 cues: every rotation must reuse the original
    // 3 RawGpuImage instances in place via `upload_all` without fresh creates.
    for next_key in 4_u64..=15 {
        let hits =
            gpu.sync_lyric_slot_keys([Some(next_key - 2), Some(next_key - 1), Some(next_key)]);
        assert_eq!(hits, [true, true, false]);
        gpu.update_lyric_texture(&device, 2, Some(next_key), (64, 16), Some(&rgba))
            .unwrap();
        let ptr = gpu.lyric_slots[2].as_ref().unwrap().1.as_raw() as usize;
        assert!(
            seen_ptrs.contains(&ptr),
            "expected recycled GPU image handle on cue {next_key}"
        );
    }
}
