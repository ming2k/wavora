# ADR-0011: Composable VFX Layers, XDG Role Hierarchy, and Declarative Stage Chrome

- **Status**: Superseded in part by [ADR-0016](0016-unified-vfx-packs-and-internal-multipass-pipeline.md) (declarative `[presentation]` and full-scene HiDPI post-processing remain active; user-facing 3-layer splitting and XDG role directories are replaced by unified self-contained multi-pass packs)
- **Date**: 2026-12-17
- **Scope**: `visuals/wavora-visuals`, `ui/wavora-ui`, `app/wavora-app`, external `wavora-vfx`
- **Extends**: ADR-0010

## Context

ADR-0010 introduced external GPU VFX packs with a single boolean (`uses_lyrics = true | false`). Once real packs (`Vinyl Halo`, `Orbital Core`, `Lyric Stardust 3D`) were exercised inside Wavora's Lyrics and Settings → Visuals Studio views, three architectural gaps emerged:

1. **Coarse Stage Ownership**: A single `uses_lyrics` boolean cannot express that `Vinyl Halo` already integrates the album cover (`iCover`) inside the shader (making the host's left-column cover card redundant), or that a 3D lyric stage wants a minimal floating title/transport bar rather than a 40%-width sidebar blocking the center of the viewport.
2. **Non-Composable Background & Lyric Effects**: Bundling background visuals and lyric visuals into monolithic packs prevents users from pairing any background shader (e.g., `Aurora Pitch Wave` or `Pulse Tunnel`) with any lyric shader (e.g., `Stardust 3D` particle dispersion).
3. **Flat Pack Directory**: Dropping all packs into one flat folder makes it hard for users and pack authors to distinguish background shaders, composable lyric overlays, and full-stage scenes at a glance.

## Decision

Following KISS and Occam's Razor, we extend ADR-0010 with three minimal, orthogonal abstractions:

### 1. XDG Role-Tiered Directory Hierarchy

Installed packs follow the XDG Base Directory Specification (`$XDG_DATA_HOME/wavora/vfx/`, optional read-only `$XDG_DATA_DIRS/wavora/vfx/`, and dev override `WAVORA_VFX_DIR`), organized into one directory per effect role:

```text
$XDG_DATA_HOME/wavora/vfx/
├── backdrop/   # Pure background shaders (may integrate iCover, e.g. vinyl-halo)
├── lyrics/     # Composable GPU lyric overlays (sample_backdrop + iLyricPrev/Current/Next)
├── overlay/    # Composable foreground/post-process atmosphere (e.g. rain-glass refracting backdrop + lyrics)
└── stage/      # Unified full-stage scenes (deeply coupled backdrop + lyrics + cover)
```

- Directory membership (`backdrop/`, `lyrics/`, `overlay/`, `stage/`) automatically determines the pack's `role` when `manifest.toml` omits it.
- Flat packs directly inside `vfx/` remain supported (defaulting to `role = "backdrop"`, or `"stage"` when legacy `uses_lyrics = true`).

### 2. Declarative `[presentation]` Contract in `manifest.toml`

Packs declare how Wavora's immersive Lyrics / VFX surface should present host elements using an orthogonal `[presentation]` table with visual-semantic style values (`custom` = rendered by the pack itself, `hidden` = intentionally omitted) and optional per-slot placement (`align_x`, `align_y`, `offset_x`, `offset_y`, `max_width`):

```toml
role = "backdrop"     # "backdrop" | "lyrics" | "overlay" | "stage"

[presentation]
layout   = "overlay"  # "split" | "overlay" | "cinema"
cover    = "custom"   # "card" | "custom" | "hidden"
track    = "compact"  # "display" | "compact" | "custom" | "hidden"
controls = "pill"     # "zen" | "pill" | "minimal" | "custom" | "hidden"
lyrics   = "scroll"   # "scroll" | "custom" | "hidden"
```

- Any slot (`cover`, `track`, `controls`, `lyrics`) may be written either as a shorthand style string (participating in the cohesive layout group) or as an expanded table (`[presentation.controls]`) with its own `align_x`, `align_y`, `offset_x`, `offset_y`, and `max_width` to detach and anchor independently.
- `[presentation]` is strictly author-owned inside each pack's `manifest.toml` (not user-overridable in Settings → Visuals), preserving each preset's intended composition and preventing cross-pack layout drift.

### 3. Full-Scene Composable Execution (`Backdrop` → `GPU Lyrics` → `Stage UI Capture` → `Overlay` → `HUD Chrome`)

- `VfxPushConstants` carries `backdrop_handle: u32` (52 bytes total, well within Optics's 160-byte push-constant guarantee) and exposes `sample_backdrop(uv)` in the WGSL prelude (and `backdrop_handle` in the SPIR-V ABI v1 push-constant struct).
- `VfxManager` orchestrates up to three composable GPU passes with independent ping-pong targets (`output_a/b`, `overlay_a/b`, `post_a/b`) and independent per-layer `[[params]]` slider storage:
  - **Pass 1 (`Backdrop` or `Stage`, or built-in GPU `Chroma Wave`)**: renders the primary scene into `output_a/b`.
  - **Pass 2 (`Lyrics`, optional)**: reads Pass 1 via `sample_backdrop(uv)`, renders GPU 3D/particle lyrics into `overlay_a/b`, and advances `backdrop_handle` to the composed result.
  - **Stage UI Capture (Lyrics Curtain when Pass 3 is active)**: `StageCompositor` (`wavora-ui`) renders the Pass 1+2 scene, readability veil, native Cover Art Card, Track Display, and Native Scrolling Lyrics into an offscreen HiDPI `OPTICS_GFX_IMAGE_USAGE_RENDER_TARGET` image at physical display resolution.
  - **Pass 3 (`Overlay`, optional)**: reads the full composed scene (`Backdrop + GPU Lyrics + Native Cover/Track/Lyrics` on the Lyrics Curtain, or `Backdrop + GPU Lyrics` in the Settings → Visuals preview) via `sample_backdrop(uv)` at native HiDPI resolution and renders foreground/post-process atmosphere (e.g., `rain-glass` genuinely refracting both background artwork and native scrolling lyrics) into `post_a/b`.
  - **Floating HUD Chrome**: Collapse, Fullscreen, floating Overlay controls, toasts, and tooltips remain crisp above the glass in the main window frame.

### 4. Explicit Tonal Failure State (No Legacy 2D Stage Fallback)

- `VisualRenderer::prepare_and_record_stage_with_vfx` never silently falls back to the legacy 2D vector `Clear Night` renderer when GPU compilation or dispatch fails.
- Instead, it returns `None` while preserving `VfxManager::last_error()`:
  - In **Settings → Visuals** (`vfx_port.rs`), the preview viewport renders a borderless tonal status card (`vfx_unavailable_state`, ADR-0009) displaying the exact shader/runtime diagnostic.
  - On the **Lyrics Curtain** (`ui/mod.rs`), if GPU VFX is unavailable, Wavora gracefully restores native 2D lyrics and cover art over the opaque tonal curtain ground so lyrics never go blank.

## Consequences

- `Vinyl Halo` declares `layout = "overlay"` and `cover = "custom"` under `[presentation]`, eliminating duplicate album covers on the Lyrics stage while keeping unified stage-language transport controls.
- Any community background shader (including Shadertoy ports) can immediately pair with GPU 3D / particle-dispersing lyrics and foreground atmosphere overlays (`rain-glass`) without modifying any shader.
- `../wavora-vfx/effects/` mirrors `$XDG_DATA_HOME/wavora/vfx/` 1:1 (`backdrop/`, `lyrics/`, `overlay/`, `stage/`).
