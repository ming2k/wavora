//! Pure-Rust dual-track VFX shader pipeline (`[INV-VFX-02]`, ADR-0010):
//!
//! 1. **Built-in Source Track (`.wgsl`)**: Wraps user WGSL with the Wavora
//!    Host↔Shader ABI v1 prelude/epilogue, validates via `naga`, compiles to
//!    SPIR-V, and caches the result on disk by `blake3` content hash.
//! 2. **Universal Bytecode Track (`.spv`)**: Accepts precompiled SPIR-V from
//!    any frontend (Slang, HLSL, GLSL, Rust-GPU, WGSL, etc.) and verifies
//!    binary framing, entry point, workgroup size, push-constant budget, and
//!    Optics bindless descriptor contract in-process before GPU submission.
//!    Zero external compiler processes.

use crate::vfx::abi::VfxPushConstants;
use crate::vfx::manifest::{MAX_SHADER_SPIRV_BYTES, VfxShaderAsset};
use naga::ShaderStage;
use naga::back::spv;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Bump whenever the Host↔Shader WGSL prelude or Optics bindless ABI changes so
/// cached SPIR-V artifacts automatically invalidate.
pub const VFX_COMPILER_ABI_VERSION: u32 = 9;

/// Compute workgroup dimensions required for all 2D image VFX passes.
pub const VFX_WORKGROUP_SIZE: [u16; 3] = [8, 8, 1];

/// Compute workgroup dimensions required for 1D GPU particle simulation passes (ADR-0015).
pub const VFX_PARTICLE_WORKGROUP_SIZE: [u16; 3] = [64, 1, 1];

/// SPIR-V magic word (little-endian `0x0723_0203`).
pub const SPIRV_MAGIC: u32 = 0x0723_0203;

/// Compiled, validated SPIR-V compute module ready for `optics-gfx`.
#[derive(Debug, Clone)]
pub struct CompiledVfxShader {
    pub spirv: Vec<u32>,
    pub cache_hash: String,
    pub from_cache: bool,
}

const WGSL_PRELUDE: &str = r"
struct VfxPushConstants {
    out_handle: u32,
    sampler_handle: u32,
    uniforms_handle: u32,
    audio_handle: u32,
    cover_handle: u32,
    prev_frame_handle: u32,
    backdrop_handle: u32,
    lyric_prev_handle: u32,
    lyric_curr_handle: u32,
    lyric_next_handle: u32,
    width: u32,
    height: u32,
    flags: u32,
    particle_buf_handle: u32,
    accum_buf_handle: u32,
    particle_count: u32,
    lyric_cue_gen: u32,
    track_info_handle: u32,
    pass_scale: f32,
};

struct VfxStorageBuf {
    data: array<atomic<u32>>,
};

struct VfxParticle {
    pos_age: vec4<f32>,
    vel_life: vec4<f32>,
    color: vec4<f32>,
    extra: vec4<f32>,
};

var<immediate> vfx_pc: VfxPushConstants;

@group(0) @binding(0) var optics_sampled: binding_array<texture_2d<f32>>;
@group(0) @binding(1) var optics_storage: binding_array<texture_storage_2d<rgba8unorm, write>>;
@group(0) @binding(2) var optics_samplers: binding_array<sampler>;
@group(0) @binding(3) var<storage, read_write> optics_storage_buffers: binding_array<VfxStorageBuf>;

fn vfx_slot(handle: u32) -> u32 {
    return handle & 0x0fffffffu;
}

fn vfx_u_f32(idx: i32) -> f32 {
    let px = textureLoad(optics_sampled[vfx_slot(vfx_pc.uniforms_handle)], vec2<i32>(idx, 0), 0);
    return bitcast<f32>(pack4x8unorm(px));
}

fn vfx_u_vec4(row: i32) -> vec4<f32> {
    let b = row * 4;
    return vec4<f32>(vfx_u_f32(b), vfx_u_f32(b + 1), vfx_u_f32(b + 2), vfx_u_f32(b + 3));
}

fn i_resolution() -> vec4<f32> {
    let w = f32(vfx_pc.width);
    let h = f32(vfx_pc.height);
    return vec4<f32>(w, h, w / max(h, 1.0), vfx_pc.pass_scale);
}
fn i_time() -> vec4<f32> { return vfx_u_vec4(1); }
fn i_loudness() -> vec4<f32> { return vfx_u_vec4(2); }
fn i_loudness_smooth() -> vec4<f32> { return vfx_u_vec4(3); }
fn i_bands() -> vec4<f32> { return vfx_u_vec4(4); }
fn i_pitch() -> vec4<f32> { return vfx_u_vec4(5); }
fn i_accent() -> vec4<f32> { return vfx_u_vec4(6); }
fn i_secondary() -> vec4<f32> { return vfx_u_vec4(7); }
fn i_lyric_timing() -> vec4<f32> { return vfx_u_vec4(8); }
fn i_lyric_flags() -> vec4<f32> { return vfx_u_vec4(9); }
fn i_lyric_aspect() -> vec4<f32> { return vfx_u_vec4(10); }
fn i_params0() -> vec4<f32> { return vfx_u_vec4(11); }
fn i_params1() -> vec4<f32> { return vfx_u_vec4(12); }
fn i_pointer() -> vec4<f32> { return vfx_u_vec4(13); }
fn i_pointer_click() -> vec4<f32> { return vfx_u_vec4(14); }
fn i_lyric_durations() -> vec4<f32> { return vfx_u_vec4(15); }

fn i_particle_count() -> u32 { return vfx_pc.particle_count; }
fn i_lyric_cue_gen() -> u32 { return vfx_pc.lyric_cue_gen; }
fn has_track_info() -> bool { return (vfx_pc.flags & 2u) != 0u; }
fn has_particles() -> bool {
    return vfx_pc.particle_count > 0u
        && vfx_pc.particle_buf_handle != 0xffffffffu
        && vfx_pc.accum_buf_handle != 0xffffffffu;
}

fn vfx_sample(handle: u32, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(
        optics_sampled[vfx_slot(handle)],
        optics_samplers[vfx_slot(vfx_pc.sampler_handle)],
        uv,
        0.0
    );
}

fn sample_audio(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.audio_handle, uv); }
fn sample_cover(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.cover_handle, uv); }
fn sample_prev_frame(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.prev_frame_handle, uv); }
fn sample_backdrop(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.backdrop_handle, uv); }
fn sample_lyric_prev(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.lyric_prev_handle, uv); }
fn sample_lyric_current(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.lyric_curr_handle, uv); }
fn sample_lyric_next(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.lyric_next_handle, uv); }
fn sample_track_info(uv: vec2<f32>) -> vec4<f32> { return vfx_sample(vfx_pc.track_info_handle, uv); }

fn particle_load(id: u32) -> VfxParticle {
    let slot = vfx_slot(vfx_pc.particle_buf_handle);
    let base = id * 16u;
    return VfxParticle(
        vec4<f32>(
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 0u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 1u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 2u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 3u]))
        ),
        vec4<f32>(
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 4u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 5u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 6u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 7u]))
        ),
        vec4<f32>(
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 8u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 9u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 10u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 11u]))
        ),
        vec4<f32>(
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 12u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 13u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 14u])),
            bitcast<f32>(atomicLoad(&optics_storage_buffers[slot].data[base + 15u]))
        )
    );
}

fn particle_store(id: u32, p: VfxParticle) {
    let slot = vfx_slot(vfx_pc.particle_buf_handle);
    let base = id * 16u;
    atomicStore(&optics_storage_buffers[slot].data[base + 0u], bitcast<u32>(p.pos_age.x));
    atomicStore(&optics_storage_buffers[slot].data[base + 1u], bitcast<u32>(p.pos_age.y));
    atomicStore(&optics_storage_buffers[slot].data[base + 2u], bitcast<u32>(p.pos_age.z));
    atomicStore(&optics_storage_buffers[slot].data[base + 3u], bitcast<u32>(p.pos_age.w));
    atomicStore(&optics_storage_buffers[slot].data[base + 4u], bitcast<u32>(p.vel_life.x));
    atomicStore(&optics_storage_buffers[slot].data[base + 5u], bitcast<u32>(p.vel_life.y));
    atomicStore(&optics_storage_buffers[slot].data[base + 6u], bitcast<u32>(p.vel_life.z));
    atomicStore(&optics_storage_buffers[slot].data[base + 7u], bitcast<u32>(p.vel_life.w));
    atomicStore(&optics_storage_buffers[slot].data[base + 8u], bitcast<u32>(p.color.x));
    atomicStore(&optics_storage_buffers[slot].data[base + 9u], bitcast<u32>(p.color.y));
    atomicStore(&optics_storage_buffers[slot].data[base + 10u], bitcast<u32>(p.color.z));
    atomicStore(&optics_storage_buffers[slot].data[base + 11u], bitcast<u32>(p.color.w));
    atomicStore(&optics_storage_buffers[slot].data[base + 12u], bitcast<u32>(p.extra.x));
    atomicStore(&optics_storage_buffers[slot].data[base + 13u], bitcast<u32>(p.extra.y));
    atomicStore(&optics_storage_buffers[slot].data[base + 14u], bitcast<u32>(p.extra.z));
    atomicStore(&optics_storage_buffers[slot].data[base + 15u], bitcast<u32>(p.extra.w));
}

fn splat_particle_rgb(px: i32, py: i32, rgb: vec3<f32>) {
    if (px < 0 || py < 0 || u32(px) >= vfx_pc.width || u32(py) >= vfx_pc.height) {
        return;
    }
    let slot = vfx_slot(vfx_pc.accum_buf_handle);
    let idx = (u32(py) * vfx_pc.width + u32(px)) * 3u;
    let q = vec3<u32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(16.0)) * 4096.0);
    if (q.x > 0u) { atomicAdd(&optics_storage_buffers[slot].data[idx + 0u], q.x); }
    if (q.y > 0u) { atomicAdd(&optics_storage_buffers[slot].data[idx + 1u], q.y); }
    if (q.z > 0u) { atomicAdd(&optics_storage_buffers[slot].data[idx + 2u], q.z); }
}

fn splat_particle_disc(center_px: vec2<f32>, radius_px: f32, rgb: vec3<f32>) {
    let r = clamp(radius_px, 0.55, 6.0);
    let r_i = i32(ceil(r));
    let cx = i32(floor(center_px.x));
    let cy = i32(floor(center_px.y));
    let inv_r2 = 1.0 / max(r * r, 0.25);
    for (var dy = -r_i; dy <= r_i; dy = dy + 1) {
        for (var dx = -r_i; dx <= r_i; dx = dx + 1) {
            let p = vec2<f32>(f32(cx + dx) + 0.5, f32(cy + dy) + 0.5);
            let d = p - center_px;
            let d2 = dot(d, d) * inv_r2;
            if (d2 < 1.0) {
                let soft = (1.0 - d2);
                let w = soft * soft * (0.45 + 0.95 * exp(-d2 * 4.5));
                splat_particle_rgb(cx + dx, cy + dy, rgb * w);
            }
        }
    }
}

fn sample_particles_and_decay(frag_coord: vec2<f32>, trail_decay: f32) -> vec3<f32> {
    if (!has_particles()) {
        return vec3<f32>(0.0);
    }
    let px = u32(frag_coord.x);
    let py = u32(frag_coord.y);
    if (px >= vfx_pc.width || py >= vfx_pc.height) {
        return vec3<f32>(0.0);
    }
    let slot = vfx_slot(vfx_pc.accum_buf_handle);
    let idx = (py * vfx_pc.width + px) * 3u;
    let r_u = atomicLoad(&optics_storage_buffers[slot].data[idx + 0u]);
    let g_u = atomicLoad(&optics_storage_buffers[slot].data[idx + 1u]);
    let b_u = atomicLoad(&optics_storage_buffers[slot].data[idx + 2u]);
    if ((r_u | g_u | b_u) == 0u) {
        return vec3<f32>(0.0);
    }
    let decay = clamp(trail_decay, 0.0, 0.96);
    if (r_u != 0u) { atomicStore(&optics_storage_buffers[slot].data[idx + 0u], u32(f32(r_u) * decay)); }
    if (g_u != 0u) { atomicStore(&optics_storage_buffers[slot].data[idx + 1u], u32(f32(g_u) * decay)); }
    if (b_u != 0u) { atomicStore(&optics_storage_buffers[slot].data[idx + 2u], u32(f32(b_u) * decay)); }
    return vec3<f32>(f32(r_u), f32(g_u), f32(b_u)) * (1.0 / 4096.0);
}
";

const WGSL_EPILOGUE: &str = r"
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= vfx_pc.width || gid.y >= vfx_pc.height) {
        return;
    }
    let frag_coord = vec2<f32>(f32(gid.x) + 0.5, f32(gid.y) + 0.5);
    let col = clamp(main_image(frag_coord), vec4<f32>(0.0), vec4<f32>(1.0));
    textureStore(optics_storage[vfx_slot(vfx_pc.out_handle)], vec2<i32>(i32(gid.x), i32(gid.y)), col);
}
";

const WGSL_PARTICLE_EPILOGUE: &str = r"
@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= vfx_pc.particle_count) {
        return;
    }
    main_particle(gid.x);
}
";

fn vfx_naga_capabilities() -> Capabilities {
    Capabilities::IMMEDIATES
        | Capabilities::TEXTURE_AND_SAMPLER_BINDING_ARRAY
        | Capabilities::STORAGE_TEXTURE_BINDING_ARRAY
        | Capabilities::STORAGE_BUFFER_BINDING_ARRAY
        | Capabilities::TEXTURE_AND_SAMPLER_BINDING_ARRAY_NON_UNIFORM_INDEXING
        | Capabilities::STORAGE_TEXTURE_BINDING_ARRAY_NON_UNIFORM_INDEXING
        | Capabilities::STORAGE_BUFFER_BINDING_ARRAY_NON_UNIFORM_INDEXING
}

/// Prepares either a `.wgsl` source asset or a precompiled `.spv` binary asset
/// into a validated [`CompiledVfxShader`] ready for `optics-gfx`.
///
/// # Errors
/// Returns a human-readable compiler or ABI validation diagnostic on failure.
pub fn prepare_vfx_shader(
    asset: &VfxShaderAsset,
    cache_dir: Option<&Path>,
) -> Result<CompiledVfxShader, String> {
    match asset {
        VfxShaderAsset::Wgsl(source) => compile_vfx_wgsl(source, cache_dir),
        VfxShaderAsset::Spirv(bytes) => validate_vfx_spirv(bytes),
    }
}

/// Prepares a 1D GPU particle simulation shader asset (`.wgsl` or `.spv`,
/// `@workgroup_size(64, 1, 1)`, ADR-0015).
///
/// # Errors
/// Returns a human-readable compiler or ABI validation diagnostic on failure.
pub fn prepare_vfx_particle_shader(
    asset: &VfxShaderAsset,
    cache_dir: Option<&Path>,
) -> Result<CompiledVfxShader, String> {
    match asset {
        VfxShaderAsset::Wgsl(source) => compile_vfx_particle_wgsl(source, cache_dir),
        VfxShaderAsset::Spirv(bytes) => validate_vfx_particle_spirv(bytes),
    }
}

/// Wraps, validates, and compiles a WGSL GPU particle simulation shader into
/// SPIR-V (`fn main_particle(id: u32)`), using `cache_dir` for `blake3` caching.
///
/// # Errors
/// Returns a human-readable compiler or validation diagnostic on failure.
pub fn compile_vfx_particle_wgsl(
    source: &str,
    cache_dir: Option<&Path>,
) -> Result<CompiledVfxShader, String> {
    compile_vfx_wgsl_with_epilogue(
        source,
        WGSL_PARTICLE_EPILOGUE,
        VFX_PARTICLE_WORKGROUP_SIZE,
        cache_dir,
    )
}

/// Wraps, validates, and compiles a WGSL VFX shader into SPIR-V, using
/// `cache_dir` for content-addressed `blake3` caching when provided.
///
/// # Errors
/// Returns a human-readable compiler or validation diagnostic on failure.
pub fn compile_vfx_wgsl(
    source: &str,
    cache_dir: Option<&Path>,
) -> Result<CompiledVfxShader, String> {
    compile_vfx_wgsl_with_epilogue(source, WGSL_EPILOGUE, VFX_WORKGROUP_SIZE, cache_dir)
}

fn compile_vfx_wgsl_with_epilogue(
    source: &str,
    epilogue: &str,
    workgroup: [u16; 3],
    cache_dir: Option<&Path>,
) -> Result<CompiledVfxShader, String> {
    let wrapped = format!("{WGSL_PRELUDE}\n{source}\n{epilogue}");
    let cache_hash = compute_wgsl_cache_hash(&wrapped);

    if let Some(dir) = cache_dir
        && let Some(words) = load_cached_spirv(dir, &cache_hash)
        && validate_spirv_abi_v1(&words, workgroup).is_ok()
    {
        return Ok(CompiledVfxShader {
            spirv: words,
            cache_hash,
            from_cache: true,
        });
    }

    let spirv = compile_wgsl_to_spirv(&wrapped)?;
    validate_spirv_abi_v1(&spirv, workgroup)?;

    if let Some(dir) = cache_dir {
        let _ = store_cached_spirv(dir, &cache_hash, &spirv);
    }

    Ok(CompiledVfxShader {
        spirv,
        cache_hash,
        from_cache: false,
    })
}

/// Validates a precompiled SPIR-V binary against SPIR-V binary framing rules
/// and Wavora's Optics bindless compute ABI v1 contract (`[8, 8, 1]`).
///
/// Works identically for SPIR-V produced by any frontend (Slang, HLSL/DXC,
/// GLSL/glslc, WGSL/naga, Rust-GPU, etc.) with zero external tools.
///
/// # Errors
/// Returns a human-readable validation diagnostic if the bytecode is malformed
/// or violates the Wavora VFX ABI v1 contract.
pub fn validate_vfx_spirv(bytes: &[u8]) -> Result<CompiledVfxShader, String> {
    validate_vfx_spirv_with_workgroup(bytes, VFX_WORKGROUP_SIZE)
}

/// Validates a precompiled 1D particle compute SPIR-V binary (`[64, 1, 1]`).
///
/// # Errors
/// Returns a human-readable validation diagnostic if the bytecode is malformed
/// or violates the Wavora VFX ABI contract.
pub fn validate_vfx_particle_spirv(bytes: &[u8]) -> Result<CompiledVfxShader, String> {
    validate_vfx_spirv_with_workgroup(bytes, VFX_PARTICLE_WORKGROUP_SIZE)
}

fn validate_vfx_spirv_with_workgroup(
    bytes: &[u8],
    expected_workgroup: [u16; 3],
) -> Result<CompiledVfxShader, String> {
    if bytes.len() > MAX_SHADER_SPIRV_BYTES {
        return Err(format!(
            "SPIR-V binary exceeds maximum size ({MAX_SHADER_SPIRV_BYTES} bytes)"
        ));
    }
    let words = bytes_to_spirv_words(bytes).ok_or_else(|| {
        "invalid SPIR-V binary: bad length or missing 0x07230203 magic".to_owned()
    })?;

    validate_spirv_abi_v1(&words, expected_workgroup)?;

    let cache_hash = blake3::hash(bytes).to_hex().to_string();
    Ok(CompiledVfxShader {
        spirv: words,
        cache_hash,
        from_cache: false,
    })
}

fn compile_wgsl_to_spirv(wrapped: &str) -> Result<Vec<u32>, String> {
    let module = naga::front::wgsl::parse_str(wrapped)
        .map_err(|err| format!("WGSL parse error: {}", err.emit_to_string(wrapped)))?;
    let info = Validator::new(ValidationFlags::all(), vfx_naga_capabilities())
        .validate(&module)
        .map_err(|err| format!("WGSL validation failed: {err}"))?;

    let spv_options = spv::Options {
        // Naga 29 decorates function-local particle structs with member
        // offsets. Keep the 1.3 layout rules for these generated modules.
        lang_version: (1, 3),
        flags: spv::WriterFlags::ADJUST_COORDINATE_SPACE | spv::WriterFlags::CLAMP_FRAG_DEPTH,
        ..spv::Options::default()
    };
    let pipeline_options = spv::PipelineOptions {
        shader_stage: ShaderStage::Compute,
        entry_point: "main".to_owned(),
    };
    let mut words = spv::write_vec(&module, &info, &spv_options, Some(&pipeline_options))
        .map_err(|err| format!("SPIR-V codegen failed: {err}"))?;
    declare_bindless_resources(&mut words);
    Ok(words)
}

// Naga 29 emits OpTypeRuntimeArray for bindless resources but omits
// RuntimeDescriptorArray (VUID-StandaloneSpirv-OpTypeRuntimeArray-04680).
// Naga adds the extension when emitting non-uniform indexing, which a
// minimal particle shader can omit. Edit only Naga's own declaration prefix.
fn declare_bindless_resources(words: &mut Vec<u32>) {
    let instruction = (2 << 16) | u32::from(OP_CAPABILITY);
    let mut end = 5;
    let mut has_capability = false;
    while words[end] == instruction {
        has_capability |= words[end + 1] == CAPABILITY_RUNTIME_DESCRIPTOR_ARRAY;
        end += 2;
    }
    if !has_capability {
        words.splice(end..end, [instruction, CAPABILITY_RUNTIME_DESCRIPTOR_ARRAY]);
        end += 2;
    }
    let mut pos = end;
    while words[pos] & 0xffff == u32::from(OP_EXTENSION) {
        let next = pos + (words[pos] >> 16) as usize;
        if decode_spirv_string(&words[pos + 1..next]).as_deref() == Some(DESCRIPTOR_INDEXING) {
            return;
        }
        pos = next;
    }
    let mut name = DESCRIPTOR_INDEXING.as_bytes().to_vec();
    name.resize((name.len() + 1).next_multiple_of(4), 0);
    let length = u32::try_from(1 + name.len() / 4).expect("fixed SPIR-V extension name");
    let header = (length << 16) | u32::from(OP_EXTENSION);
    let operands = name
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes);
    words.splice(end..end, std::iter::once(header).chain(operands));
}

// ---------------------------------------------------------------------------
// Pure-Rust SPIR-V binary framing & Optics Bindless Compute ABI v1 auditor
// ---------------------------------------------------------------------------

const OP_EXTENSION: u16 = 10;
const DESCRIPTOR_INDEXING: &str = "SPV_EXT_descriptor_indexing";
const OP_ENTRY_POINT: u16 = 15;
const OP_EXECUTION_MODE: u16 = 16;
const OP_CAPABILITY: u16 = 17;
const OP_TYPE_INT: u16 = 21;
const OP_TYPE_FLOAT: u16 = 22;
const OP_TYPE_VECTOR: u16 = 23;
const OP_TYPE_MATRIX: u16 = 24;
const OP_TYPE_IMAGE: u16 = 25;
const OP_TYPE_SAMPLER: u16 = 26;
const OP_TYPE_ARRAY: u16 = 28;
const OP_TYPE_RUNTIME_ARRAY: u16 = 29;
const OP_TYPE_STRUCT: u16 = 30;
const OP_TYPE_POINTER: u16 = 32;
const OP_CONSTANT: u16 = 43;
const OP_VARIABLE: u16 = 59;
const OP_DECORATE: u16 = 71;
const OP_MEMBER_DECORATE: u16 = 72;
const OP_EXECUTION_MODE_ID: u16 = 331;

const CAPABILITY_SHADER: u32 = 1;
const CAPABILITY_ADDRESSES: u32 = 4;
const CAPABILITY_KERNEL: u32 = 6;
const CAPABILITY_RAY_QUERY_KHR: u32 = 4472;
const CAPABILITY_RAY_TRACING_KHR: u32 = 4479;
const CAPABILITY_MESH_SHADING_NV: u32 = 5266;
const CAPABILITY_MESH_SHADING_EXT: u32 = 5283;
const CAPABILITY_RUNTIME_DESCRIPTOR_ARRAY: u32 = 5302;
const CAPABILITY_RAY_TRACING_NV: u32 = 5340;
const CAPABILITY_PHYSICAL_STORAGE_BUFFER_ADDRESSES: u32 = 5347;

const EXEC_MODEL_GL_COMPUTE: u32 = 5;
const EXEC_MODE_LOCAL_SIZE: u32 = 17;
const EXEC_MODE_LOCAL_SIZE_ID: u32 = 38;

const DECORATION_ARRAY_STRIDE: u32 = 6;
const DECORATION_BINDING: u32 = 33;
const DECORATION_DESCRIPTOR_SET: u32 = 34;
const DECORATION_OFFSET: u32 = 35;

const STORAGE_CLASS_UNIFORM_CONSTANT: u32 = 0;
const STORAGE_CLASS_INPUT: u32 = 1;
const STORAGE_CLASS_WORKGROUP: u32 = 4;
const STORAGE_CLASS_PRIVATE: u32 = 6;
const STORAGE_CLASS_FUNCTION: u32 = 7;
const STORAGE_CLASS_PUSH_CONSTANT: u32 = 9;
const STORAGE_CLASS_STORAGE_BUFFER: u32 = 12;

const DIM_2D: u32 = 1;
const IMAGE_SAMPLED_WITH_SAMPLER: u32 = 1;
const IMAGE_SAMPLED_STORAGE: u32 = 2;
const IMAGE_FORMAT_UNKNOWN: u32 = 0;
const IMAGE_FORMAT_RGBA8: u32 = 4;

#[derive(Debug, Clone)]
enum SpvType {
    Scalar {
        bytes: u32,
        is_float: bool,
    },
    Vector {
        elem: u32,
        count: u32,
    },
    Matrix {
        col: u32,
        cols: u32,
    },
    Image {
        sampled_type: u32,
        dim: u32,
        arrayed: u32,
        ms: u32,
        sampled: u32,
        format: u32,
    },
    Sampler,
    Array {
        elem: u32,
        len_id: Option<u32>,
    },
    Struct {
        members: Vec<u32>,
    },
    Pointer {
        pointee: u32,
    },
}

struct SpvVar {
    id: u32,
    ptr_type_id: u32,
    storage_class: u32,
}

fn validate_spirv_abi_v1(words: &[u32], expected_workgroup: [u16; 3]) -> Result<(), String> {
    if words.len() < 5 || words[0] != SPIRV_MAGIC {
        return Err("invalid SPIR-V header".to_owned());
    }
    let version = words[1];
    let major = (version >> 16) & 0xff;
    let minor = (version >> 8) & 0xff;
    if major != 1 || minor > 6 || (version & 0xff00_00ff) != 0 {
        return Err(format!(
            "unsupported SPIR-V version {major}.{minor} (expected 1.0..=1.6)"
        ));
    }
    let bound = words[3];
    if bound == 0 {
        return Err("invalid SPIR-V header: ID bound must be non-zero".to_owned());
    }
    if words[4] != 0 {
        return Err("invalid SPIR-V header: schema word must be 0".to_owned());
    }

    let mut has_shader_capability = false;
    let mut runtime_descriptor_array = false;
    let mut descriptor_indexing = minor >= 5;
    let mut main_compute_id: Option<u32> = None;
    let mut local_sizes: HashMap<u32, [u32; 3]> = HashMap::new();
    let mut local_size_ids: HashMap<u32, [u32; 3]> = HashMap::new();
    let mut types: HashMap<u32, SpvType> = HashMap::new();
    let mut constants: HashMap<u32, u32> = HashMap::new();
    let mut vars: Vec<SpvVar> = Vec::new();
    let mut descriptor_sets: HashMap<u32, u32> = HashMap::new();
    let mut bindings: HashMap<u32, u32> = HashMap::new();
    let mut array_strides: HashMap<u32, u32> = HashMap::new();
    let mut member_offsets: HashMap<(u32, u32), u32> = HashMap::new();

    let check_id = |id: u32| -> Result<u32, String> {
        if id == 0 || id >= bound {
            return Err(format!("invalid SPIR-V ID {id} (must be in 1..{bound})"));
        }
        Ok(id)
    };

    let mut pc = 5usize;
    while pc < words.len() {
        let header = words[pc];
        let word_count = (header >> 16) as usize;
        let opcode = (header & 0xffff) as u16;
        if word_count == 0 || pc + word_count > words.len() {
            return Err(format!(
                "truncated or malformed SPIR-V instruction at word offset {pc}"
            ));
        }
        let ops = &words[pc + 1..pc + word_count];

        match opcode {
            OP_EXTENSION if !descriptor_indexing => {
                descriptor_indexing =
                    decode_spirv_string(ops).as_deref() == Some(DESCRIPTOR_INDEXING);
            }
            OP_CAPABILITY if !ops.is_empty() => match ops[0] {
                CAPABILITY_SHADER => has_shader_capability = true,
                CAPABILITY_RUNTIME_DESCRIPTOR_ARRAY => runtime_descriptor_array = true,
                CAPABILITY_ADDRESSES
                | CAPABILITY_KERNEL
                | CAPABILITY_RAY_QUERY_KHR
                | CAPABILITY_RAY_TRACING_KHR
                | CAPABILITY_MESH_SHADING_NV
                | CAPABILITY_MESH_SHADING_EXT
                | CAPABILITY_RAY_TRACING_NV
                | CAPABILITY_PHYSICAL_STORAGE_BUFFER_ADDRESSES => {
                    return Err(format!(
                        "SPIR-V ABI violation: capability {} is disallowed in VFX compute shaders",
                        ops[0]
                    ));
                }
                _ => {}
            },
            OP_ENTRY_POINT if ops.len() >= 3 => {
                let exec_model = ops[0];
                let entry_id = check_id(ops[1])?;
                let name = decode_spirv_string(&ops[2..])
                    .ok_or_else(|| "invalid UTF-8 entry point name in SPIR-V".to_owned())?;
                if exec_model == EXEC_MODEL_GL_COMPUTE && name == "main" {
                    main_compute_id = Some(entry_id);
                }
            }
            OP_EXECUTION_MODE if ops.len() >= 5 && ops[1] == EXEC_MODE_LOCAL_SIZE => {
                local_sizes.insert(check_id(ops[0])?, [ops[2], ops[3], ops[4]]);
            }
            OP_EXECUTION_MODE_ID if ops.len() >= 5 && ops[1] == EXEC_MODE_LOCAL_SIZE_ID => {
                local_size_ids.insert(
                    check_id(ops[0])?,
                    [check_id(ops[2])?, check_id(ops[3])?, check_id(ops[4])?],
                );
            }
            OP_TYPE_INT if ops.len() >= 2 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Scalar {
                        bytes: ops[1] / 8,
                        is_float: false,
                    },
                );
            }
            OP_TYPE_FLOAT if ops.len() >= 2 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Scalar {
                        bytes: ops[1] / 8,
                        is_float: true,
                    },
                );
            }
            OP_TYPE_VECTOR if ops.len() >= 3 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Vector {
                        elem: check_id(ops[1])?,
                        count: ops[2],
                    },
                );
            }
            OP_TYPE_MATRIX if ops.len() >= 3 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Matrix {
                        col: check_id(ops[1])?,
                        cols: ops[2],
                    },
                );
            }
            OP_TYPE_IMAGE if ops.len() >= 8 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Image {
                        sampled_type: check_id(ops[1])?,
                        dim: ops[2],
                        arrayed: ops[4],
                        ms: ops[5],
                        sampled: ops[6],
                        format: ops[7],
                    },
                );
            }
            OP_TYPE_SAMPLER if !ops.is_empty() => {
                types.insert(check_id(ops[0])?, SpvType::Sampler);
            }
            OP_TYPE_ARRAY if ops.len() >= 3 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Array {
                        elem: check_id(ops[1])?,
                        len_id: Some(check_id(ops[2])?),
                    },
                );
            }
            OP_TYPE_RUNTIME_ARRAY if ops.len() >= 2 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Array {
                        elem: check_id(ops[1])?,
                        len_id: None,
                    },
                );
            }
            OP_TYPE_STRUCT if !ops.is_empty() => {
                let mut members = Vec::with_capacity(ops.len() - 1);
                for &m in &ops[1..] {
                    members.push(check_id(m)?);
                }
                types.insert(check_id(ops[0])?, SpvType::Struct { members });
            }
            OP_TYPE_POINTER if ops.len() >= 3 => {
                types.insert(
                    check_id(ops[0])?,
                    SpvType::Pointer {
                        pointee: check_id(ops[2])?,
                    },
                );
            }
            OP_CONSTANT if ops.len() >= 3 => {
                constants.insert(check_id(ops[1])?, ops[2]);
            }
            OP_VARIABLE if ops.len() >= 3 => {
                vars.push(SpvVar {
                    ptr_type_id: check_id(ops[0])?,
                    id: check_id(ops[1])?,
                    storage_class: ops[2],
                });
            }
            OP_DECORATE if ops.len() >= 3 => {
                let target = check_id(ops[0])?;
                match ops[1] {
                    DECORATION_ARRAY_STRIDE => {
                        array_strides.insert(target, ops[2]);
                    }
                    DECORATION_DESCRIPTOR_SET => {
                        descriptor_sets.insert(target, ops[2]);
                    }
                    DECORATION_BINDING => {
                        bindings.insert(target, ops[2]);
                    }
                    _ => {}
                }
            }
            OP_MEMBER_DECORATE if ops.len() >= 4 && ops[2] == DECORATION_OFFSET => {
                member_offsets.insert((check_id(ops[0])?, ops[1]), ops[3]);
            }
            _ => {}
        }

        pc += word_count;
    }

    if !has_shader_capability {
        return Err("SPIR-V ABI violation: missing Shader capability".to_owned());
    }

    let entry_id = main_compute_id.ok_or_else(|| {
        "SPIR-V ABI violation: missing GLCompute entry point named `main`".to_owned()
    })?;

    let expected_wg = [
        u32::from(expected_workgroup[0]),
        u32::from(expected_workgroup[1]),
        u32::from(expected_workgroup[2]),
    ];
    let actual_wg = local_sizes
        .get(&entry_id)
        .copied()
        .or_else(|| {
            let [x_id, y_id, z_id] = local_size_ids.get(&entry_id).copied()?;
            Some([
                *constants.get(&x_id)?,
                *constants.get(&y_id)?,
                *constants.get(&z_id)?,
            ])
        })
        .ok_or_else(|| {
            "SPIR-V ABI violation: missing LocalSize / LocalSizeId execution mode for `main`"
                .to_owned()
        })?;
    if actual_wg != expected_wg {
        return Err(format!(
            "SPIR-V ABI violation: compute workgroup size {actual_wg:?} does not match required {expected_wg:?}"
        ));
    }

    let max_push_bytes = VfxPushConstants::BYTE_SIZE;
    let mut push_constant_count = 0usize;

    for var in &vars {
        match var.storage_class {
            STORAGE_CLASS_PUSH_CONSTANT => {
                push_constant_count += 1;
                if push_constant_count > 1 {
                    return Err(
                        "SPIR-V ABI violation: multiple push-constant blocks are not allowed"
                            .to_owned(),
                    );
                }
                let Some(SpvType::Pointer { pointee }) = types.get(&var.ptr_type_id) else {
                    return Err(
                        "SPIR-V ABI violation: push-constant variable has invalid pointer type"
                            .to_owned(),
                    );
                };
                let Some(byte_size) = spirv_type_byte_size(
                    *pointee,
                    &types,
                    &constants,
                    &array_strides,
                    &member_offsets,
                    0,
                ) else {
                    return Err(
                        "SPIR-V ABI violation: unable to determine push-constant block byte size"
                            .to_owned(),
                    );
                };
                if byte_size == 0 || byte_size > max_push_bytes {
                    return Err(format!(
                        "SPIR-V ABI violation: push-constant size {byte_size} bytes exceeds limit ({max_push_bytes} bytes)"
                    ));
                }
            }
            STORAGE_CLASS_UNIFORM_CONSTANT | STORAGE_CLASS_STORAGE_BUFFER => {
                let set = descriptor_sets.get(&var.id).copied().unwrap_or(0);
                let binding = bindings.get(&var.id).copied().ok_or_else(|| {
                    "SPIR-V ABI violation: resource variable is missing Binding decoration"
                        .to_owned()
                })?;
                if set != 0 {
                    return Err(format!(
                        "SPIR-V ABI violation: descriptor set {set} is not allowed (only set 0 is bound by Optics)"
                    ));
                }
                validate_spirv_bindless_slot(
                    var.ptr_type_id,
                    binding,
                    var.storage_class,
                    &types,
                    runtime_descriptor_array && descriptor_indexing,
                )?;
            }
            STORAGE_CLASS_INPUT
            | STORAGE_CLASS_WORKGROUP
            | STORAGE_CLASS_PRIVATE
            | STORAGE_CLASS_FUNCTION => {}
            other => {
                return Err(format!(
                    "SPIR-V ABI violation: storage class {other} is not supported by Optics bindless ABI v1 (use set 0 bindings 0..=3 and push constants)"
                ));
            }
        }
    }

    Ok(())
}

fn validate_spirv_bindless_slot(
    ptr_type_id: u32,
    slot: u32,
    storage_class: u32,
    types: &HashMap<u32, SpvType>,
    runtime_arrays_allowed: bool,
) -> Result<(), String> {
    let Some(SpvType::Pointer { pointee }) = types.get(&ptr_type_id) else {
        return Err(format!(
            "SPIR-V ABI violation: set 0 binding {slot} has invalid pointer type"
        ));
    };
    let Some(SpvType::Array { elem, len_id }) = types.get(pointee) else {
        return Err(format!(
            "SPIR-V ABI violation: set 0 binding {slot} must be a bindless descriptor array"
        ));
    };
    if len_id.is_none() && !runtime_arrays_allowed {
        return Err(format!(
            "SPIR-V ABI violation: set 0 binding {slot} needs RuntimeDescriptorArray and either SPIR-V 1.5+ or SPV_EXT_descriptor_indexing"
        ));
    }
    match slot {
        0 if storage_class == STORAGE_CLASS_UNIFORM_CONSTANT => match types.get(elem) {
            Some(SpvType::Image {
                sampled_type,
                dim: DIM_2D,
                arrayed: 0,
                ms: 0,
                sampled: IMAGE_SAMPLED_WITH_SAMPLER,
                ..
            }) if matches!(
                types.get(sampled_type),
                Some(SpvType::Scalar { is_float: true, .. })
            ) =>
            {
                Ok(())
            }
            _ => Err(
                "SPIR-V ABI violation: set 0 binding 0 must be a sampled 2D float texture array"
                    .to_owned(),
            ),
        },
        1 if storage_class == STORAGE_CLASS_UNIFORM_CONSTANT => match types.get(elem) {
            Some(SpvType::Image {
                sampled_type,
                dim: DIM_2D,
                arrayed: 0,
                ms: 0,
                sampled: IMAGE_SAMPLED_STORAGE,
                format: IMAGE_FORMAT_RGBA8 | IMAGE_FORMAT_UNKNOWN,
            }) if matches!(
                types.get(sampled_type),
                Some(SpvType::Scalar { is_float: true, .. })
            ) =>
            {
                Ok(())
            }
            _ => Err(
                "SPIR-V ABI violation: set 0 binding 1 must be a storage 2D rgba8 float image array"
                    .to_owned(),
            ),
        },
        2 if storage_class == STORAGE_CLASS_UNIFORM_CONSTANT => match types.get(elem) {
            Some(SpvType::Sampler) => Ok(()),
            _ => Err("SPIR-V ABI violation: set 0 binding 2 must be a sampler array".to_owned()),
        },
        3 if storage_class == STORAGE_CLASS_STORAGE_BUFFER => match types.get(elem) {
            Some(SpvType::Struct { .. }) => Ok(()),
            _ => Err(
                "SPIR-V ABI violation: set 0 binding 3 must be a storage buffer array".to_owned(),
            ),
        },
        _ => Err(format!(
            "SPIR-V ABI violation: unexpected descriptor binding {slot} in set 0 (expected 0..=3)"
        )),
    }
}

fn spirv_type_byte_size(
    type_id: u32,
    types: &HashMap<u32, SpvType>,
    constants: &HashMap<u32, u32>,
    array_strides: &HashMap<u32, u32>,
    member_offsets: &HashMap<(u32, u32), u32>,
    depth: usize,
) -> Option<u32> {
    if depth > 16 {
        return None;
    }
    match types.get(&type_id)? {
        SpvType::Scalar { bytes, .. } => Some(*bytes),
        SpvType::Vector { elem, count } => spirv_type_byte_size(
            *elem,
            types,
            constants,
            array_strides,
            member_offsets,
            depth + 1,
        )?
        .checked_mul(*count),
        SpvType::Matrix { col, cols } => spirv_type_byte_size(
            *col,
            types,
            constants,
            array_strides,
            member_offsets,
            depth + 1,
        )?
        .checked_mul(*cols),
        SpvType::Array {
            elem,
            len_id: Some(len_id),
        } => {
            let len = *constants.get(len_id)?;
            let elem_size = spirv_type_byte_size(
                *elem,
                types,
                constants,
                array_strides,
                member_offsets,
                depth + 1,
            )?;
            let stride = array_strides
                .get(&type_id)
                .copied()
                .unwrap_or(elem_size)
                .max(elem_size);
            stride.checked_mul(len)
        }
        SpvType::Struct { members } => {
            let mut end = 0u32;
            for (idx, &member_ty) in members.iter().enumerate() {
                let idx_u32 = u32::try_from(idx).ok()?;
                let offset = member_offsets
                    .get(&(type_id, idx_u32))
                    .copied()
                    .unwrap_or(end);
                let size = spirv_type_byte_size(
                    member_ty,
                    types,
                    constants,
                    array_strides,
                    member_offsets,
                    depth + 1,
                )?;
                end = end.max(offset.checked_add(size)?);
            }
            Some(end)
        }
        _ => None,
    }
}

fn decode_spirv_string(words: &[u32]) -> Option<String> {
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for &word in words {
        for b in word.to_le_bytes() {
            if b == 0 {
                return String::from_utf8(bytes).ok();
            }
            bytes.push(b);
        }
    }
    None
}

fn bytes_to_spirv_words(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.len() < 20 || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect();
    if words.first().copied() != Some(SPIRV_MAGIC) {
        return None;
    }
    Some(words)
}

fn compute_wgsl_cache_hash(wrapped: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&VFX_COMPILER_ABI_VERSION.to_le_bytes());
    hasher.update(wrapped.as_bytes());
    hasher.finalize().to_hex().to_string()
}

fn cache_path(cache_dir: &Path, hash: &str) -> std::path::PathBuf {
    let shard = hash.get(0..2).unwrap_or("00");
    cache_dir.join(shard).join(format!("{hash}.spv"))
}

fn load_cached_spirv(cache_dir: &Path, hash: &str) -> Option<Vec<u32>> {
    let path = cache_path(cache_dir, hash);
    let bytes = fs::read(path).ok()?;
    bytes_to_spirv_words(&bytes)
}

fn store_cached_spirv(cache_dir: &Path, hash: &str, words: &[u32]) -> std::io::Result<()> {
    let path = cache_path(cache_dir, hash);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for &word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let tmp = path.with_extension("spv.tmp");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}
