# ADR-0015: True GPU Particle Pipeline and HiDPI Semantic Typography for VFX Packs

- **Status**: Accepted
- **Date**: 2026-12-22
- **Scope**: `visuals/wavora-visuals`, `ui/wavora-ui`, external `wavora-vfx`
- **Extends**: ADR-0010, ADR-0011, ADR-0013
- **Extended by**: [ADR-0027](0027-monotonic-audible-clock-and-adaptive-vfx-lyrics.md) for `i_lyric_durations()` ABI row 15 and vertical auto-fit shaping inside `2048×512`.

## Context

Real-world evaluation of Wavora's first composable GPU lyric pack (`stardust-overlay`, ADR-0011) exposed two fundamental architectural limitations in the v1 VFX pipeline:

1. **Simulated UV Warping Is Not a Particle System**:
   The v1 VFX ABI exposed only per-pixel 2D compute passes (`@workgroup_size(8, 8, 1)`) reading sampled textures (`binding = 0`) and writing an `RGBA8` output image (`binding = 1`). Without persistent GPU storage buffers, `stardust-overlay` had to approximate particle dispersion by hashing a coarse `140×80` screen-space grid and offset-sampling `iLyricPrev` with curl noise. Visually, this tears and smears the lyric bitmap rather than emitting independent physical particles with velocity, curl-noise trajectories, 3D depth, and additive starlight bokeh.
2. **Blurry, Ghosted GPU Typography**:
   Three compounding bottlenecks degraded lyric legibility compared to native UI text:
   - **Low-resolution glyph atlas**: `VfxLyricRasterizer` rendered cues into a fixed `1024×256` RGBA8 texture. Under 3D perspective projection across 1080p/1440p/4K viewports, texels were magnified 1.5×–2.5× with single-mip bilinear filtering.
   - **Downscaled Pass 2 target**: Pass 2 (`Lyrics`) inherited Pass 1 (`Backdrop`)'s `render_scale` (`0.75x` logical pixels), softening every glyph edge and particle before final composition.
   - **Full-frame feedback smearing**: Using `sample_prev_frame(uv + offset)` for particle trails smeared the active, foreground lyric text along with the background, producing persistent dark/bright ghost halos around moving glyphs.

Meanwhile, `optics-gfx` (`OPTICS_GFX_SHADER_ABI = 1`) already exposes bindless storage buffers at `@group(0) @binding(3)` (`OPTICS_GFX_SHADER_BINDING_STORAGE_BUFFER = 3`, `optics_gfx_bindless_register_storage_buffer`) and `naga 29.0.4` natively compiles `binding_array` of read-write storage buffers with atomic operations to SPIR-V—requiring zero changes to `optics-gfx`.

## Decision

Following KISS, Occam's Razor, and strict separation of concerns, we resolve both root causes cleanly at the architecture level without introducing graphics-pass complexity, vertex buffers, or external dependencies.

### 1. Native HiDPI Semantic Lyric Textures (`2048×512`)

- Upgrade `LYRIC_TEX_WIDTH` and `LYRIC_TEX_HEIGHT` in `lyrics_raster.rs` from `1024×256` to **`2048×512`** (2× linear resolution, 4× texels; ~12 MiB total VRAM across the 3 cue slots), scaling font metrics proportionally (`104 px` / `124 px` main, `60 px` translation).
- Preserve the exact premultiplied semantic RGBA8 layout (`A` = coverage, `R/A` = syllable start, `G/A` = syllable end, `B/A` = role). Single-channel SDF is explicitly rejected because it rounds sharp CJK glyph corners, and 3-channel MSDF would conflict with semantic RGB timing channels; `2048×512` coverage achieves native-font fidelity for Latin, CJK, Arabic, and Emoji scripts while remaining < 2 ms off-thread in `AsyncLyricRasterizer` (ADR-0013 `INV-SYNC-04`).

### 2. Full-Resolution Pass 2 (`Lyrics`) Decoupled from Pass 1 (`Backdrop`) Scale

- Pass 1 (`Backdrop` / `Stage`) continues to honor `render_scale` (`0.5..=1.0`) so heavy raymarched or volumetric backdrops stay smooth on integrated GPUs.
- Pass 2 (`Lyrics`) always renders at **full `1.0x` target resolution** (independent of `render_scale`), sampling Pass 1 via `sample_backdrop(uv)`. Heavy backdrops remain fast while typography and subpixel stardust particles render razor-sharp.

### 3. First-Class GPU Particle Pipeline (Pure Compute + Atomic HDR Accumulation)

Rather than adding a second graphics pipeline, vertex input layouts, and render-pass state transitions, we adopt a **pure-compute persistent particle + atomic HDR splatting** architecture using `optics-gfx`'s existing bindless storage buffer slot (`set = 0, binding = 3`):

#### Manifest Contract (`manifest.toml`)
Packs (of any role: `lyrics`, `backdrop`, `stage`, `overlay`) may optionally declare a GPU particle stage:

```toml
[particles]
shader = "particles.wgsl"   # `.wgsl` (built-in) or `.spv` (universal SPIR-V)
count = 16384               # Persistent GPU particle pool (clamped 1024..=65536)
```

#### Push Constant & Bindless ABI Extension (Backward-Compatible)
`VfxPushConstants` grows from 52 to **68 bytes** (well within `OPTICS_GFX_SHADER_PUSH_CONSTANT_BYTES = 160`):
- `particle_buf_handle: u32`: Bindless `@group(0) @binding(3)` handle for the GPU-local persistent particle state buffer (`count × 64 bytes` = `16 × u32` per particle: `pos_age`, `vel_life`, `color`, `extra`).
- `accum_buf_handle: u32`: Bindless `@group(0) @binding(3)` handle for the screen-space HDR RGB fixed-point atomic accumulation buffer (`width × height × 3 × u32`, fixed-point scale `4096.0 = 1.0`).
- `particle_count: u32`: Active particle pool size (`0` when no particle shader is active).
- `lyric_cue_gen: u32`: Monotonic generation counter incremented whenever the active/previous lyric cue rotates, enabling exact single-frame emission triggers without fragile floating-point age heuristics.

#### Execution Flow (Per Frame)
1. **Pass A — Particle Simulation & HDR Splatting (`@workgroup_size(64, 1, 1)`)**:
   Dispatches `ceil(particle_count / 64)` workgroups running `fn main_particle(id: u32)`. Each thread loads its persistent `VfxParticle`, spawns from lit pixels of `iLyricCurrent` / `iLyricPrev` when triggered, integrates 3D velocity/curl-noise/audio forces, projects to screen coordinates, and splats an anti-aliased HDR starlight bokeh disc into `accum_buf` via `atomicAdd`.
2. **Pass B — Main Pixel Composite (`@workgroup_size(8, 8, 1)`)**:
   Runs `fn main_image(frag_coord: vec2<f32>)`. Calls `sample_particles_and_decay(frag_coord, trail_decay)` to read the accumulated HDR particle light **and decay `accum_buf` in-place**—eliminating any separate clear pass and isolating luminous particle trails completely from the foreground typography. Crisp 3D lyrics are then composited cleanly on top with zero `prev_frame` smearing.

#### Unified WGSL Storage Buffer Prelude
Because Vulkan bindless `@group(0) @binding(3)` binds a single descriptor array, the WGSL prelude declares:
```wgsl
struct VfxStorageBuf {
    data: array<atomic<u32>>,
};
@group(0) @binding(3) var<storage, read_write> optics_storage_buffers: binding_array<VfxStorageBuf>;
```
Helper functions (`particle_load`, `particle_store`, `splat_particle_rgb`, `splat_particle_disc`, `sample_particles_and_decay`) encapsulate `bitcast<f32>` and fixed-point scaling so pack authors write clean, idiomatic WGSL without raw bit-packing boilerplate.

## Consequences

- **Zero changes to `optics-gfx`**: Uses `OPTICS_GFX_SHADER_BINDING_STORAGE_BUFFER = 3` and `optics_gfx_compute_dispatch` directly.
- **100% backward compatibility**: Existing v1 `.wgsl` and `.spv` packs without `[particles]` continue to compile and run unmodified.
- **True physical particles + razor-sharp typography**: `stardust-overlay` evolves from a UV-warped bitmap approximation into a genuine 16,384-particle 3D GPU simulation with HDR starlight trails completely decoupled from crisp HiDPI lyrics.
- **Predictable VRAM budget**: At 1080p, `accum_buf` is ~24 MiB (`1920 × 1080 × 12 B`), `particle_buf` (16,384 particles) is 1 MiB, and `2048×512` lyric slots are 12 MiB total—allocated lazily only when a pack declares `[particles]` or `uses_lyrics`.
