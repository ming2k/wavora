# Visual Reference

Wavora includes one GPU effect, **Chroma Wave** (流光渐变). Choose an
external effect in **Settings → VFX**. The canvas fallback uses a night
gradient, stars and a light that responds to audio energy.

## Installing packs

Place each pack directory, `.wvfx` file or `.zip` file under
`$XDG_DATA_HOME/wavora/vfx/` (normally `~/.local/share/wavora/vfx/`).
Each pack has a root `manifest.toml` and a shader entry file. Use the
rescan control after adding packs.

### Supported shader formats

Wavora uses a dual-track shader pipeline with zero external compiler
dependencies:

| Extension | Track | Notes |
|---|---|---|
| `.wgsl` | Built-in source language | Compiled and validated in-process via `naga` with automatic Wavora prelude/epilogue wrapping and `blake3` SPIR-V disk caching. |
| `.spv` | Universal SPIR-V bytecode | Produced by any frontend (Slang, HLSL, GLSL, Rust-GPU, WGSL, etc.) targeting `abi = 1`. Validated in-process against the Optics bindless compute ABI (`GLCompute` entry `main`, workgroup `[8, 8, 1]`, `set = 0` bindings `0..=3`, push constants `<= 72` bytes). |

### Universal SPIR-V ABI v1 contract (Slang / HLSL / GLSL / Rust-GPU)

Any precompiled `.spv` compute shader targeting `abi = 1` must satisfy:

- **Stage & entry point**: `GLCompute`, entry point named `main`, `LocalSize` / `LocalSizeId` = `(8, 8, 1)`.
- **Descriptor set `0` (Optics bindless heap)**:
  - `binding = 0`: `Texture2D<float4>[]` — sampled 2D float texture array (`VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE`).
  - `binding = 1`: `RWTexture2D<float4>[]` (`rgba8`) — storage 2D image array (`VK_DESCRIPTOR_TYPE_STORAGE_IMAGE`).
  - `binding = 2`: `SamplerState[]` — sampler array (`VK_DESCRIPTOR_TYPE_SAMPLER`).
  - `binding = 3`: `RWStructuredBuffer<uint>[]` — storage buffer array (`VK_DESCRIPTOR_TYPE_STORAGE_BUFFER`) used by optional `[particles]` pools and HDR atomic splat accumulators.
- **Push constants (`<= 72` bytes, 18 × `uint32_t`)**:
  `out_handle`, `sampler_handle`, `uniforms_handle`, `audio_handle`, `cover_handle`, `prev_frame_handle`, `backdrop_handle`, `lyric_prev_handle`, `lyric_curr_handle`, `lyric_next_handle`, `width`, `height`, `flags`, `particle_buf_handle`, `accum_buf_handle`, `particle_count`, `lyric_cue_gen`, `track_info_handle`.
  Mask every bindless handle with `handle & 0x0fffffffu` before indexing `set = 0`.
  `flags` bit `0` (`1u`) indicates a valid `backdrop_handle`; bit `1` (`2u`) indicates a resident `track_info_handle`.
- **Uniform texture (`uniforms_handle`)**: `60 × 1` `RGBA8_UNORM` texture storing 15 `vec4<f32>` rows (`i_resolution`, `i_time`, `i_loudness`, `i_loudness_smooth`, `i_bands`, `i_pitch`, `i_accent`, `i_secondary`, `i_lyric_timing`, `i_lyric_flags`, `i_lyric_aspect`, `i_params0`, `i_params1`, `i_pointer`, `i_pointer_click`) as exact IEEE-754 little-endian `f32` bits packed into each pixel's 4 bytes (`pack4x8unorm` → `bitcast<f32>`).
  - `i_pointer`: `(norm_x, norm_y, is_hover_01, is_down_01)` relative to the active VFX viewport (`[0.0, 1.0]`, occluded by floating stage chrome).
  - `i_pointer_click`: `(click_norm_x, click_norm_y, click_count, click_age_sec)` updated on drag-free clicks (`<= 8` px travel) and reset on pack switch.
- **Track metadata texture (`track_info_handle`, WGSL `sample_track_info(uv)` / `has_track_info()`)**: `1024 × 682` `RGBA8_UNORM` semantic atlas rasterized off-thread per track (`R` = premultiplied title coverage, `G` = artist coverage, `B` = album coverage, `A` = combined anti-aliased glyph coverage).
- **Audio texture (`audio_handle`)**: `32 × 2` `RGBA8_UNORM` (row 0 = 32-band conditioned spectrum, row 1 = waveform).

Minimal **Slang** example (`slangc main.slang -target spirv -profile spirv_1_3 -stage compute -entry main -o main.spv`):

```hlsl
struct VfxPushConstants {
    uint out_handle, sampler_handle, uniforms_handle, audio_handle;
    uint cover_handle, prev_frame_handle, backdrop_handle;
    uint lyric_prev_handle, lyric_curr_handle, lyric_next_handle;
    uint width, height, flags;
    uint particle_buf_handle, accum_buf_handle, particle_count, lyric_cue_gen;
    uint track_info_handle;
};

[[vk::push_constant]] ConstantBuffer<VfxPushConstants> vfx_pc;
[[vk::binding(0, 0)]] Texture2D<float4> optics_sampled[];
[[vk::binding(1, 0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> optics_storage[];
[[vk::binding(2, 0)]] SamplerState optics_samplers[];

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 gid : SV_DispatchThreadID) {
    if (gid.x >= vfx_pc.width || gid.y >= vfx_pc.height) return;
    float2 uv = (float2(gid.xy) + 0.5) / float2(vfx_pc.width, vfx_pc.height);
    float4 col = float4(uv.x, uv.y, 0.5, 1.0);
    optics_storage[NonUniformResourceIndex(vfx_pc.out_handle & 0x0fffffffu)][gid.xy] = col;
}
```

## Multi-pass packs and discovery

Each pack is a self-contained visual experience placed directly under
`$XDG_DATA_HOME/wavora/vfx/` (either `<pack-id>/manifest.toml` or
`<pack-id>.wvfx`). A pack's `manifest.toml` may declare internal GPU passes:

| Field | Pass | Notes |
|---|---|---|
| `entry` | Pass 1 (required) | Primary scene / backdrop shader rendered at `display_scale * render_scale` |
| `buffer_a` | Optional Pass 1 pre-pass | Ping-pong feedback / simulation pass feeding `sample_prev_frame(uv)` |
| `lyrics_pass` | Optional Pass 2 (`HiDPI`) | GPU 3D / particle lyrics sampling Pass 1 via `sample_backdrop(uv)` and `iLyric*` |
| `overlay_pass` | Optional Pass 3 (`HiDPI`) | Full-scene foreground/post-process sampling Pass 1+2 + native UI via `sample_backdrop(uv)` |
| `[particles]` | Optional 1D compute pass | Persistent GPU particle pool (`binding = 3`) with HDR atomic splat accumulator |

For duplicate IDs, the development directory `WAVORA_VFX_DIR` takes precedence
over user packs, which take precedence over packs in explicitly configured
`XDG_DATA_DIRS` roots.

## Presentation and configuration

The manifest's `[presentation]` section declares macro layout (`split`,
`overlay`, `cinema`), a built-in stage `deck` (`airy` | `dock` | `custom` |
`hidden`), and a `lyrics` slot (`scroll` | `custom` | `hidden`), each with
optional placement (`align_x`, `align_y`, `offset_x`, `offset_y`, `max_width`).

- `[presentation.deck]` with `style = "airy"` (default in `split`): borderless
  canvas-blended deck with private options `cover` (`true`), `track` (`true`),
  `progress` (`true`), `controls` (`true`), and `serif` (`true`).
- `[presentation.deck]` with `style = "dock"` (default in `overlay`):
  translucent floating dock bar with private options `cover` (`true`),
  `track` (`true`), `progress` (`true`), `controls` (`true`), and `opacity`
  (`0.82`, clamped to `0.2..=1.0`). Packs whose shader already showcases the
  album cover (such as `vinyl-halo` or `holo-card`) can opt out with
  `cover = false`. During fullscreen idle auto-hide, floating `dock` decks
  collapse and converge smoothly toward their anchor edge.
- `[presentation.deck]` controls host UI chrome only and never alters shader
  inputs, cover textures (`sample_cover`), or GPU passes.

The following keys live under `vfx` in [config.json](configuration.md).

| Key | Meaning |
|---|---|
| `active_pack_id` | Active unified pack ID, or `null` for Chroma Wave |
| `render_scale` | Offscreen scale from 0.25 to 1.0, initially 0.75 |
| `smoothing` | Audio envelope smoothing from 0.0 to 1.0, initially 0.65 |
| `spectrum_tilt` | 1/f spectral tilt compensation from 0.0 to 1.5, initially 0.65 |
| `spectrum_spatial_smooth` | 3-tap spatial spectrum smoothing from 0.0 to 0.8, initially 0.44 |
| `onset_sensitivity` | Transient onset impulse multiplier from 0.2 to 2.0, initially 1.0 |
| `pack_params` | Saved slider values by pack ID |

Packs may also declare per-pack defaults under `[conditioning]` in `manifest.toml` (`smoothing`, `spectrum_tilt`, `spectrum_spatial_smooth`, `onset_sensitivity`).

`visual_stage` holds the expanded built-in scene. The only current theme
and subject effect index is 0. Tuning values are clamped on load.

| Subject tuning | Minimum | Default | Maximum |
|---|---:|---:|---:|
| `intensity` | 0.45 | 1.0 | 1.75 |
| `motion` | 0.35 | 1.0 | 1.65 |
| `depth` | 0.50 | 1.0 | 1.50 |
| `glow` | 0.25 | 1.0 | 1.50 |

## Recovery

Wavora caches compiled shader data under `$XDG_CACHE_HOME/wavora/vfx-spirv`.
If startup detects an interrupted pack activation, it quarantines the
recorded ID. Missing or quarantined packs leave the built-in effect
available. A shader compilation check verifies the shader source. Actual
GPU output and frame rate depend on the driver and hardware.
