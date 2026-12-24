# ADR-0010: External GPU VFX Packs, Audio-Reactive Shader ABI, and Shader-Driven Timed Lyrics

- **Status**: Accepted
- **Date**: 2026-12-17
- **Scope**: `visuals/wavora-visuals`, `ui/wavora-ui`, `app/wavora-app`, `presentation/optics`, external `wavora-vfx`

## Context

Wavora's Visual Stage currently renders 11 built-in audio-reactive effects in `crates/wavora-visuals/src/lib.rs` (4,300+ lines of Rust) through `optics-gfx`'s 2D vector `PaintTarget` (`fill_rect`, `fill_rrect`, gradients, affine image sub-rects). This architecture creates four structural limitations as Wavora evolves:

1. **2D Canvas Ceiling**: Expressive GPU-native visual styles (volumetric fog, raymarching, fluid advection, chromatic bloom, 3D perspective lyrics, particle dispersion) are impractical or CPU-bound when emulated with 2D vector draw calls.
2. **Repository Pollution & Compile-Time Coupling**: Adding new visual styles requires writing Rust inside the main Wavora repository and recompiling the player binary. Scaling to dozens or hundreds of community visual styles inside `wavora` would bloat the codebase, review surface, and binary size.
3. **Underutilized Perceptual & Timed-Text Signals**: `wavora-audio-analysis` already computes rich real-time perceptual features (`energy`, `loudness_db`, `rms`, `peak`, `bass`, `mid`, `treble`, `pitch_hz`, `pitch_confidence`, `spectral_centroid_hz`, `dominant_frequency_hz`, `spectral_flux`, `onset`, and 32-band logarithmic `spectrum`), and Wavora's W3C TTML engine already models syllable-level `LyricSegment` timing, multi-agent roles, and translations. Today, timed lyrics are restricted to flat 2D UI overlays and cannot participate in GPU visual effects (e.g., 3D spatial typography or post-vocal particle dispersion).
4. **Risk of Over-Engineering Plugin Runtimes**: Introducing a general-purpose WASM runtime (`wasmtime`/`wasmer`) to host visual shader plugins would add 10–30+ MiB of binary weight, FFI/ABI maintenance, and a mandatory compiler toolchain for effect authors—even though GPU shaders are already portable, sandboxed, hot-reloadable artifacts.

## Decision

Following KISS, Occam's Razor, and strict separation of concerns, we establish a **pure data-driven GPU VFX Pack architecture** decoupled across three repositories, with a single stable Host↔Shader ABI (v1) that exposes both full audio perception and semantic timed-lyric textures.

### 1. Three-Repository Ownership Boundary (`optics` / `wavora` / `wavora-vfx`)

| Repository | Responsibility | Explicit Non-Goals |
| :--- | :--- | :--- |
| **`optics` (`optics-gfx`)** | Exposes a minimal, domain-agnostic **Custom Fullscreen Fragment Shader Pass** primitive: accepts validated SPIR-V bytes, a `std140` uniform buffer, and bounded 2D texture/sampler bindings; renders into either the active pass or an offscreen `Image` target (with optional ping-pong feedback). | Zero knowledge of audio, lyrics, `manifest.toml`, `naga`, or VFX packs. |
| **`wavora` (Host)** | Owns the VFX Pack v1 specification, XDG runtime discovery, dual-track shader pipeline (built-in pure-Rust `naga` `.wgsl` → SPIR-V compiler with `blake3` disk cache + universal `.spv` binary ABI v1 validator, zero external compiler subprocesses), hot-reload watcher, audio-feature normalization/smoothing, TTML lyric-to-texture rasterization, and crash-safe fallback. | Never vendors bulk VFX assets; never depends on `wavora-vfx` via Cargo or git submodules. Legacy hardcoded 2D canvas effects are removed; `wavora-visuals` ships one built-in GPU default (`Chroma Wave` in WGSL) and a minimal 2D canvas fallback. |
| **`wavora-vfx` (External Asset Repo)** | Pure asset repository containing community and first-party VFX packs (`effects/<id>/`), previews, pack scripts (`.wvfx` zip archives), and a catalog `index.json`. | Zero Rust dependency on `wavora`; authors edit `.wgsl` directly with live hot-reload or compile any language (Slang, HLSL, GLSL, Rust-GPU) to `.spv` against ABI v1. |

### 2. XDG Discovery, Content-Addressed SPIR-V Cache, and Dev Hot-Reload

Consistent with ADR-0008's strict XDG data/cache separation:

- **Installed VFX Packs (`$XDG_DATA_HOME/wavora/vfx/`)**: Wavora scans subdirectories and `.wvfx` (standard ZIP) archives at startup and on refresh.
- **Development Override (`WAVORA_VFX_DIR`)**: Optional environment variable pointing directly to a local checkout (e.g., `WAVORA_VFX_DIR=../wavora-vfx/effects`). When set, Wavora watches shader and manifest files and hot-reloads the active effect on save without restarting playback.
- **Dual-Track Shader Pipeline (`.wgsl` + `.spv`)**:
  - **Built-in Source Track (`.wgsl`)**: WGSL is the sole built-in high-level shader language, parsed, validated, and lowered to SPIR-V in-process via `naga` (pure Rust, zero external tools). Compiled SPIR-V is cached under `$XDG_CACHE_HOME/wavora/vfx-spirv/<ab>/<blake3_hex>.spv` keyed by `(compiler_abi_version, wrapped_source)`.
  - **Universal Bytecode Track (`.spv`)**: Authors using Slang, HLSL, GLSL, Rust-GPU, or any other frontend may compile to SPIR-V targeting VFX ABI v1 (`abi = 1`) and ship `.spv` directly. Wavora validates binary framing, `GLCompute` `main` entry point, `[8, 8, 1]` workgroup size, push-constant budget, and Optics bindless descriptor bindings (`set = 0, binding = 0..=2`) in-process before GPU submission.

### 3. VFX Pack v1 Format

Each pack is a self-contained directory (or `.wvfx` ZIP archive with the same root layout):

```text
<pack-id>/
├── manifest.toml     # Metadata, ABI version, capabilities, pass graph, optional parameter sliders
├── main.wgsl         # Entry shader (`.wgsl` built-in source or `.spv` universal SPIR-V bytecode)
├── buffer_a.wgsl     # Optional feedback / pre-pass shader (`.wgsl` or `.spv`)
└── preview.webp      # Optional thumbnail for the stage picker
```

Key `manifest.toml` fields:

```toml
schema = 1
abi = 1                      # Host↔Shader ABI version (defaults to 1)
id = "lyric-stardust-3d"
name = "Lyric Stardust 3D"
author = "..."
license = "MIT"
entry = "main.wgsl"          # `.wgsl` (built-in) or `.spv` (universal SPIR-V)
uses_lyrics = true           # false = background-only; true = full stage takeover
uses_feedback = true         # allocates ping-pong iPrevFrame offscreen target
default_scale = 0.75         # offscreen render scale hint (0.5 | 0.75 | 1.0)

[[params]]                   # up to 8 host-rendered fine-tune sliders -> u_params[0..8]
id = "dispersion"
label = "Particle Drift"
default = 0.6
min = 0.0
max = 1.0
```

Two stage integration modes coexist seamlessly:
- **Background Mode (`uses_lyrics = false`, default)**: Shader renders the stage backdrop; Wavora's native UI renders timed lyrics above it. Enables immediate, near-zero-effort porting of existing Shadertoy / ISF audio visualizers.
- **Full Stage Mode (`uses_lyrics = true`)**: Wavora suppresses its default 2D lyric overlay and supplies live semantic lyric textures to the shader, enabling 3D spatial typography, syllable-reactive lighting, and post-vocal particle dispersion fused directly with the background scene.

### 4. Host↔Shader ABI v1 (Uniforms & Texture Slots)

To keep authoring effortless (aligned with Shadertoy conventions) while exposing Wavora's full perceptual and lyric richness, all VFX shaders bind one fixed `std140` uniform block (`binding = 0`) and six fixed texture slots (`bindings = 1..6`, bound to deterministic 1x1 transparent/black fallback textures when unused):

#### Uniform Block (`VfxUniforms`, `std140`, `binding = 0`)

| Field | Type | Semantics |
| :--- | :--- | :--- |
| `iResolution` | `vec4` | `(width_px, height_px, aspect_ratio, render_scale)` |
| `iTime` | `vec4` | `(elapsed_sec, dt_sec, float(frame_index), track_pos_sec)` |
| `iLoudness` | `vec4` | `(energy_01, loudness_norm_01, rms, peak)` — instant values |
| `iLoudnessSmooth` | `vec4` | `(energy_smooth, loudness_smooth, onset_01, spectral_flux)` |
| `iBands` | `vec4` | `(bass, mid, treble, dominant_freq_norm_01)` |
| `iPitch` | `vec4` | `(pitch_hz, pitch_midi_norm_01, pitch_confidence_01, centroid_norm_01)` |
| `iAccent` | `vec4` | Active theme/cover primary accent `(r, g, b, 1.0)` in linear RGB |
| `iSecondary` | `vec4` | Active theme/cover secondary accent `(r, g, b, 1.0)` in linear RGB |
| `iLyricTiming` | `vec4` | `(current_progress_01, current_age_sec, prev_age_sec, next_eta_sec)` |
| `iLyricFlags` | `vec4` | `(has_prev, has_current, has_next, transition_alpha_01)` |
| `iLyricAspect` | `vec4` | `(prev_aspect, current_aspect, next_aspect, is_playing_01)` |
| `iParams0` | `vec4` | User-tuned parameter sliders `0..3` |
| `iParams1` | `vec4` | User-tuned parameter sliders `4..7` |

Notes on perceptual normalization:
- `pitch_midi_norm_01` maps `pitch_hz` logarithmically across human musical range (e.g., `C2 ≈ 65.4 Hz` to `C7 ≈ 2093 Hz` → `0.0..1.0`), paired with `pitch_confidence_01` so shaders cleanly attenuate pitch-driven motion during percussion or silence.
- `loudness_norm_01` maps `loudness_db` (`-60 dBFS..0 dBFS`) linearly to `0.0..1.0`.
- When playback is paused, envelopes decay smoothly rather than freezing, matching Wavora's stage continuity contract (and honoring "freeze animated background").

#### Texture Slots (`bindings = 1..6`)

| Binding | Name | Format / Layout |
| :--- | :--- | :--- |
| `1` | `iAudio` | `32 x 2` `R16F`/`R8` texture: row 0 = 32-band logarithmic spectrum (`SPECTRUM_BANDS`), row 1 = downsampled mono PCM waveform (Shadertoy-compatible layout). |
| `2` | `iCover` | Current track's square album artwork texture (from ADR-0008 CAS cache). |
| `3` | `iPrevFrame` | Ping-pong previous frame RGBA texture (valid when `uses_feedback = true`; enables trails, fluid advection, and particle fade). |
| `4` | `iLyricPrev` | Semantic lyric texture for the most recently completed TTML cue. |
| `5` | `iLyricCurrent` | Semantic lyric texture for the active TTML cue. |
| `6` | `iLyricNext` | Semantic lyric texture for the upcoming TTML cue. |

### 5. Shader-Controllable Timed Lyrics via Semantic Lyric Textures

Font shaping, CJK/Emoji fallback, bidirectional layout, and W3C TTML parsing remain strictly in the Rust host. Whenever the active cue changes, the host rasterizes `Prev`, `Current`, and `Next` cues once onto offscreen RGBA8 textures (zero per-frame text re-rasterization):

- **Encoding**: Each `LyricSegment` (word/syllable span from TTML) is drawn with premultiplied color where:
  - `A` = crisp anti-aliased glyph coverage (`0.0..1.0`).
  - `R / A` = normalized segment start time within the cue (`0.0..1.0`).
  - `G / A` = normalized segment end time within the cue (`0.0..1.0`).
  - `B / A` = semantic role (`0.0` = lead vocal, `0.5` = translation, `1.0` = backing vocal).
- **Capabilities unlocked in pure Fragment Shaders (zero WASM)**:
  - **3D Typography**: Ray-plane intersection or perspective homography places `iLyricPrev`, `iLyricCurrent`, and `iLyricNext` at distinct 3D depths/tilts, driven by `iPitch` and `iLoudnessSmooth.z` (`onset`).
  - **Syllable-Accurate Animation**: Comparing `iLyricTiming.x` (`current_progress_01`) against `(R/A, G/A)` lets shaders highlight, glow, elevate, or **begin dispersing each individual word into particles the exact moment it finishes being sung**.
  - **Post-Cue Particle Dispersion**: Combining `iLyricPrev`, `iLyricTiming.z` (`prev_age_sec`), curl/simplex noise advection, `iPrevFrame` feedback trails, `iLoudness` (wind force), and `iPitch` (drift color/velocity) yields fluid stardust/smoke dissolution in a pure fragment shader.
  - **Future Compute Extension (Additive)**: If `optics-gfx` later adds compute/instanced passes, true GPU-simulated particle emitters can seed directly from `iLyricPrev` without altering the v1 pack structure.

### 6. Safety, Performance, and Architectural Invariants

- **`[INV-VFX-01]` Zero-WASM, Data-Only Packs**: VFX packs contain only declarative manifests, shader source code, and static assets. No native libraries or WASM binaries are loaded.
- **`[INV-VFX-02]` Validated Compilation Before GPU Submission**: Every external shader is parsed and validated by `naga` (rejecting out-of-contract bindings, invalid types, or malformed SPIR-V) before reaching `optics-gfx`. Compile errors surface as non-fatal diagnostics and fall back to the active safe theme.
- **`[INV-VFX-03]` Crash / GPU-TDR Safe-Mode Sentinel**: Before activating an external VFX pack, Wavora writes a pending sentinel under `$XDG_STATE_HOME/wavora/vfx_pending` and clears it after 3 successful presented frames. If a buggy or infinite-loop shader triggers a GPU driver reset or crash, the next startup detects the sentinel, quarantines that pack ID, and selects the built-in `Chroma Wave` pack.
- **`[INV-VFX-04]` Bounded GPU Budget via Offscreen Scaling**: External shaders render into an offscreen target scaled by user/pack `render_scale` (`0.5x`, `0.75x`, `1.0x`) and composite onto the stage, preserving smooth frame pacing on integrated GPUs and high-DPI displays.
- **`[INV-VFX-05]` Strict Repository Isolation**: `wavora` never embeds external VFX packs as source assets, Cargo dependencies, or git submodules.

## Alternatives Considered

- **WASM Plugins (`wasmtime` / `wasmer`) Hosting Shaders**: Rejected under Occam's Razor. Adds 10–30+ MiB binary bloat, ABI/FFI maintenance, and a mandatory compiler toolchain for authors, while providing no benefit for GPU-bound visual styles or GPU-driven 3D/particle lyrics. Shaders are already cross-platform, validated, hot-reloadable artifacts. If Wavora ever introduces non-visual plugins (e.g., DSP, metadata scrapers), WASM can be evaluated independently for that domain.
- **Bundling New Effects Inside `crates/wavora-visuals`**: Rejected. Perpetuates repository pollution, couples visual style iteration to Rust recompilation, and hits the 2D `PaintTarget` expressiveness ceiling.
- **CPU-Side Glyph/Particle Geometry Export to Shaders**: Rejected for v1. Exporting per-glyph vertex meshes or CPU particle arrays adds complex host↔GPU buffer synchronization for every font/CJK script. Premultiplied semantic lyric textures (`A` = coverage, `RGB/A` = TTML timing + role) reuse the host's exact font stack with zero per-frame text layout cost.
- **External GLSL/Slang Subprocess Compilers in Host**: Rejected (amended 2026-12-22). Spawning external `glslc`/`glslangValidator` or bundling C++ `libslang` breaks zero-dependency portability or bloats the player binary. Instead, Wavora adopts a clean dual-track model: `.wgsl` is the sole built-in source language (compiled in-process via pure-Rust `naga`), while `.spv` is the universal bytecode format validated in-process against ABI v1—giving authors complete frontend freedom (Slang, HLSL, GLSL, Rust-GPU) with zero host bloat.

## Consequences

- **Zero-Modification Integration with `optics-gfx`**: Uses `optics-gfx`'s existing bindless compute pipeline (`OPTICS_GFX_SHADER_ABI = 1`, `set = 0` bindings `0..2`), `optics_gfx_oneshot_run`, and `OPTICS_GFX_IMAGE_USAGE_COMPUTE_WRITE` ping-pong targets directly, requiring zero changes to the pinned `optics` release (ADR-0005).
- **New Lightweight Loader in `wavora-visuals`**: Uses `naga` (pure-Rust WGSL frontend + SPIR-V backend), a pure-Rust SPIR-V ABI v1 auditor for `.spv` packs, `cosmic-text` (host-side TTML semantic lyric rasterization), and a compact `vfx` module for XDG discovery, `blake3` SPIR-V caching, hot-reload, and sentinel crash recovery—with zero external compiler subprocesses.
- **Clean External Ecosystem (`../wavora-vfx`)**: Visual style development moves completely out of the `wavora` repository. Two reference packs—one pure audio-reactive background (`uses_lyrics = false`) and one 3D lyric + particle dispersion stage (`uses_lyrics = true`)—will validate the v1 ABI end-to-end before scaling out the library.
- **Future Store Compatibility**: Because packs are self-contained `.wvfx` archives with declarative `manifest.toml` metadata, Wavora can later support one-click browsing and installation from `wavora-vfx`'s `index.json` without changing the runtime loader.
