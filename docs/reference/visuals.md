# Visual Reference

Wavora includes one built-in GPU effect, **Chroma Wave** (流光渐变).
On Linux, choose an external effect in **Settings → VFX**. The stage
reports unavailable compute or compilation failures with a diagnostic.

On [Windows 11](../how-to/build-windows.md), Optics 0.0.144 runs the
built-in effect on Direct3D 12 hardware or WARP. Chroma Wave uses a
512 × 288 image scaled to the viewport. The shader receives the viewport
aspect ratio. **Audio Response** and **Glow** control the effect in both
views. External packs require Linux. On Windows, the player ignores
an external pack saved in the configuration and uses Chroma Wave.

Chroma Wave uses the same shader in Settings and on the lyrics stage.
Quiet passages retain a visible gradient and ring. The Settings preview
and lyrics stage both show the shader directly. Native lyrics and track
labels have no outline by default. In **Settings → Interface → General → Stage text
edges**, select Off, Soft halo, Thin or High contrast. The preference applies
across live effects. Transport icons remain unoutlined. Custom GPU lyrics
are styled by the pack.
The stage background follows the shell appearance when no shader is
available. During a slide, dimming applies only to the shell behind the stage.

## Effect frame rate

**Settings → VFX → Effect frame rate** controls background animation on the
lyrics stage and in the settings preview.

| Mode | Playing | Paused or stopped |
|---|---|---|
| Smooth | Normal | Normal |
| Balanced (default) | Normal | 15 fps |
| Eco | 30 fps | Still |

Normal cadence follows the display refresh rate and the stage frame clock.
Input, seeking, lyric updates and transitions can trigger earlier redraws.

On Windows, the executable contains the compiled Chroma Wave shader.
On Linux, Wavora prepares the selected shader at startup. Opening the stage
immediately can still require waiting for compilation. Leaving the stage and preview
releases the viewport textures and keeps compiled pipelines for reuse.
While rendering, Wavora checks unpacked packs for changes at most twice per
second. To load an edited archive, rescan, reinstall or reselect the pack.

## Installing packs

Linux supports three ways to install external VFX packs.

- **In-app import (recommended)**: In **Settings → VFX**, use the toolbar
  actions to **Import VFX pack (`.wvfx`/`.zip`)**, **Import VFX folder**,
  **Open VFX folder**, **Uninstall** a user-installed pack, or **Rescan**.
  Packs are validated (manifest + all declared WGSL/SPIR-V passes) before
  atomic installation into `$XDG_DATA_HOME/wavora/vfx/`.
- **Command line**: Pass one or more `.wvfx` files directly to Wavora
  (for example `wavora ./aurora.wvfx`) to validate, install, and activate
  them on launch.
- **Manual placement**: Place each pack directory or `.wvfx`/`.zip` archive
  under `$XDG_DATA_HOME/wavora/vfx/` (normally `~/.local/share/wavora/vfx/`)
  and click **Rescan**. `.wvfx` archives are stored as-is without unpacking
  and read directly from memory on load.

Each pack has a root `manifest.toml` and a shader entry file.

### Supported shader formats

Wavora uses a dual-track shader pipeline with zero external compiler
dependencies:

| Extension | Track | Notes |
|---|---|---|
| `.wgsl` | Built-in source language | Compiled and validated in-process via `naga` with automatic Wavora prelude/epilogue wrapping and `blake3` SPIR-V disk caching. |
| `.spv` | Universal SPIR-V bytecode | Produced by any frontend (Slang, HLSL, GLSL, Rust-GPU, WGSL, etc.) targeting `abi = 1`. Validated in-process against the Optics bindless compute ABI (`GLCompute` entry `main`, workgroup `[8, 8, 1]` for images or `[64, 1, 1]` for particles, `set = 0` bindings `0..=3`, push constants `<= 76` bytes). |

### Universal SPIR-V ABI v1 contract (Slang / HLSL / GLSL / Rust-GPU)

Any precompiled `.spv` compute shader targeting `abi = 1` must satisfy:

- **Stage & entry point**: `GLCompute`, entry point named `main`, `LocalSize` / `LocalSizeId` = `(8, 8, 1)` for image passes or `(64, 1, 1)` for particle simulation.
- Runtime-sized descriptor arrays require `OpCapability RuntimeDescriptorArray`.
  Modules targeting SPIR-V before 1.5 also need `SPV_EXT_descriptor_indexing`.
  A runtime-sized data array inside a storage buffer is independent of this rule.
- **Descriptor set `0` (Optics bindless heap)**:
  - `binding = 0`: `Texture2D<float4>[]` — sampled 2D float texture array (`VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE`).
  - `binding = 1`: `RWTexture2D<float4>[]` (`rgba8`) — storage 2D image array (`VK_DESCRIPTOR_TYPE_STORAGE_IMAGE`).
  - `binding = 2`: `SamplerState[]` — sampler array (`VK_DESCRIPTOR_TYPE_SAMPLER`).
  - `binding = 3`: `RWStructuredBuffer<uint>[]` — storage buffer array (`VK_DESCRIPTOR_TYPE_STORAGE_BUFFER`) used by optional `[particles]` pools and HDR atomic splat accumulators.
- **Push constants (`<= 76` bytes, 18 × `uint32_t` followed by one `float`)**:
  `out_handle`, `sampler_handle`, `uniforms_handle`, `audio_handle`, `cover_handle`, `prev_frame_handle`, `backdrop_handle`, `lyric_prev_handle`, `lyric_curr_handle`, `lyric_next_handle`, `width`, `height`, `flags`, `particle_buf_handle`, `accum_buf_handle`, `particle_count`, `lyric_cue_gen`, `track_info_handle`, `pass_scale`.
  The final float at byte offset 72 supplies `i_resolution().w` for each pass.
  It carries the render scale for the scene and the display scale for lyrics and overlays.
  Mask every bindless handle with `handle & 0x0fffffffu` before indexing `set = 0`.
  `flags` bit `0` (`1u`) indicates a valid `backdrop_handle`; bit `1` (`2u`) indicates a resident `track_info_handle`.
- **Uniform texture (`uniforms_handle`)**: `64 × 1` `RGBA8_UNORM` texture storing 16 `vec4<f32>` rows (`i_resolution`, `i_time`, `i_loudness`, `i_loudness_smooth`, `i_bands`, `i_pitch`, `i_accent`, `i_secondary`, `i_lyric_timing`, `i_lyric_flags`, `i_lyric_aspect`, `i_params0`, `i_params1`, `i_pointer`, `i_pointer_click`, `i_lyric_durations`) as exact IEEE-754 little-endian `f32` bits packed into each pixel's 4 bytes (`pack4x8unorm` → `bitcast<f32>`).
  - `i_pointer`: `(norm_x, norm_y, is_hover_01, is_down_01)` relative to the active VFX viewport (`[0.0, 1.0]`, occluded by floating stage chrome).
  - `i_pointer_click`: `(click_norm_x, click_norm_y, click_count, click_age_sec)` updated on drag-free clicks (`<= 8` px travel) and reset on pack switch.
  - `i_lyric_durations`: `(prev_duration_sec, current_duration_sec, next_duration_sec, playback_speed)` carrying each slot's active duration in source-timeline seconds and the live playback speed multiplier (`0.5..=2.0`) so shaders can adapt entrance, reveal, and dissolution curves to rapid cues and speed changes while remaining backward-compatible with rows `0..14`.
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
    float pass_scale;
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

On Linux, Wavora queues the feedback pass, particle
simulation and their consuming image pass in dependency order. A lyrics
pass owns its particle simulation when present. The overlay queues after
the scene. Optics limits outstanding compute batches to eight and defers
descriptor reuse until the GPU finishes. Wavora advances the feedback
targets only after a successful submission.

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
| `pack_params` | Saved slider values by pack ID (`__builtin__` stores Chroma Wave's `[Audio Response, Glow]` in `0.2..=1.6`, default `[1.0, 0.85]`) |

Packs may also declare per-pack defaults under `[conditioning]` in `manifest.toml` (`smoothing`, `spectrum_tilt`, `spectrum_spatial_smooth`, `onset_sensitivity`).

## Recovery

Wavora caches compiled WGSL SPIR-V under `$XDG_CACHE_HOME/wavora/vfx-spirv`
and crash-sentinel state under `$XDG_STATE_HOME/wavora/`.
Compiler ABI version 9 targets SPIR-V 1.3 and invalidates older WGSL
cache entries. The loader checks the ABI of cached modules and rebuilds
invalid entries from WGSL. It rejects incompatible precompiled packs.

- **Crash quarantine**: If startup detects an interrupted pack activation
  (fewer than three successfully submitted frames), Wavora quarantines the recorded pack ID,
  falls back to **Chroma Wave**, and shows a localized startup toast.
  Quarantined packs are marked in the effect picker and can be recovered
  in-app with **Clear quarantine & retry** (or automatically cleared by
  re-installing/updating the pack).
- **Structured failure latching & diagnostics**: Invalid packs skipped during
  discovery appear in the **Settings → VFX** diagnostics card rather than
  vanishing silently. Active pack failures (`Manifest`, `ShaderCompile`,
  `GpuPipeline`, `RuntimeDispatch`, `Quarantined`, `Missing`) latch until
  hot-reload detects a file change or the user clicks **Retry**, avoiding
  per-frame recompilation loops.
- **Consistent stage degradation**: Both **Settings → VFX** and the **Lyrics
  Curtain** share the same load state: if Pass 3 (`overlay_pass`) fails,
  Pass 1+2 continue rendering; if the full effect fails, the Lyrics Curtain
  restores native scrolling lyrics and the Airy deck and emits a single
  localized notice toast.

Actual GPU output and frame rate depend on the driver and hardware.
