# ADR-0016: Unified Self-Contained VFX Packs, Internal Multi-Pass Pipelines, and Interactive Stage ABI

- **Status**: Accepted
- **Date**: 2026-12-22
- **Scope**: `visuals/wavora-visuals`, `ui/wavora-ui`, `app/wavora-app`, external `wavora-vfx`
- **Supersedes (in part)**: ADR-0011 (replaces user-facing 3-layer `Backdrop` / `Lyrics` / `Overlay` pack splitting and XDG role subdirectories; retains ADR-0011's declarative `[presentation]` contract and full-scene HiDPI post-processing pipeline)

## Context

ADR-0011 introduced a user-facing 3-layer composition model (`Background Effect` + `Lyrics Layer` + `Foreground Overlay`) backed by XDG role-tiered directories (`backdrop/`, `lyrics/`, `overlay/`, `stage/`). In practice, building cohesive art-directed visual experiences such as **Holo Card** (an interactive 3D holographic collector card with `presentation.lyrics = "hidden"`), **Vinyl Halo**, **Stardust Lyrics**, and **Rain on Window** exposed three structural flaws with exposing separate layer dropdowns to end users:

1. **Visual Themes Are Cohesive Whole-Stage Designs**: Composition, focal hierarchy, cover presentation, whether lyrics belong on screen, and whether glass refraction enhances or blurs the subject are tightly coupled artistic decisions. Allowing arbitrary user-assembled layer stacks produces broken collisions (e.g., 3D lyrics overlapping a centered 3D card, or Settings still showing a Lyrics Layer picker when the active pack hides lyrics).
2. **Unnecessary Cognitive & Maintenance Overhead**: Users want to pick **one** complete visual effect, not act as a compositor across three dropdowns (`active_pack_id`, `active_lyrics_id`, `active_overlay_id`) with three separate parameter banks.
3. **Multi-Pass Execution Is an Internal Pack Detail, Not a User-Facing Taxonomy**: Keeping the GPU's 3-pass pipeline (`Pass 1 Scene` → `Pass 2 HiDPI Lyrics/Particles` → `Stage UI Capture` → `Pass 3 HiDPI Full-Scene Overlay`) inside a single pack's `manifest.toml` preserves 100% of the visual power (including full-scene rain-on-window refraction and HiDPI GPU particle lyrics) with zero user-facing layer fragmentation.

## Decision

Following KISS and Occam's Razor, we break clean from the 3-layer user-facing pack model:

### 1. Single Unified VFX Pack Concept

- Every VFX pack is a complete, self-contained visual experience selected from **one** unified **Visual Effect** picker in Settings → VFX.
- `VfxRole` (`Backdrop` / `Lyrics` / `Overlay` / `Stage`) is removed.
- `VfxConfig` persists a single `active_pack_id: Option<String>` (alongside `render_scale`, audio conditioning, and `pack_params`); legacy `active_lyrics_id` and `active_overlay_id` keys in older `config.json` files are ignored gracefully on load via `#[serde(default)]`.
- Discovery scans flat packs (`<root>/<pack-id>/manifest.toml` and `<root>/<pack-id>.wvfx`) under `WAVORA_VFX_DIR`, `$XDG_DATA_HOME/wavora/vfx/`, and `$XDG_DATA_DIRS/wavora/vfx/` (with 1-level subdirectory traversal for organizational folders without assigning roles).

### 2. Internal Declarative Multi-Pass Pipeline in `manifest.toml`

A single pack may declare any combination of GPU stages:

```toml
schema = 1
id = "rain-glass"
name = "Rain on Window"
entry = "main.wgsl"            # Pass 1: primary scene / backdrop (rendered at display_scale * render_scale)
buffer_a = "buffer_a.wgsl"     # Optional Pass 1 pre-pass / ping-pong feedback
lyrics_pass = "lyrics.wgsl"    # Optional Pass 2: HiDPI GPU lyrics (implies presentation.lyrics = "custom")
overlay_pass = "overlay.wgsl"  # Optional Pass 3: HiDPI full-scene post-process over backdrop + native UI

[particles]                    # Optional persistent GPU particle simulation (ADR-0015)
shader = "particles.wgsl"
count = 4096
```

- All passes inside a pack share one `[[params]]` bank, one `[presentation]` contract, one `[conditioning]` block, one signature `accent`/`secondary` palette, and one hot-reload stamp.
- Pass 1 renders at physical HiDPI resolution (`display_scale * render_scale`, clamped to `32..=3840 × 2160`) so crisp 3D subjects and typography stay razor-sharp on high-DPI displays.

### 3. Interactive Pointer & Track Metadata Extensions (ABI v1 Backward-Compatible)

To support interactive 3D subjects (such as mouse-tracking, click-to-flip holographic cards displaying song metadata on the back):

- **`VfxUniforms`** expands from 13 to 15 `vec4<f32>` rows (`60 × 1` `RGBA8_UNORM`), preserving offsets `0..12`:
  - Row 13 (`i_pointer()`): `(norm_x, norm_y, is_hover_01, is_down_01)` relative to the active VFX viewport, automatically occluded by floating stage chrome and active lyrics drags.
  - Row 14 (`i_pointer_click()`): `(click_norm_x, click_norm_y, click_count, click_age_sec)` with drag-free click filtering (`<= 8 px` travel), pack-switch reset, and paused-mode settle frames (`1.5 s`).
- **`VfxPushConstants`** appends `track_info_handle: u32` at byte offset 68 and `flags` bit `1` (`2u` = `has_track_info()`), exposing `sample_track_info(uv)` backed by a single-worker off-thread `1024 × 682` `RGBA8_UNORM` semantic atlas (`R` = title, `G` = artist, `B` = album, `A` = combined anti-aliased coverage).

The final field `pass_scale: f32` brings the block to 76 bytes. Each dispatch
supplies its own dimensions and scale so WGSL passes share one uniform
upload. Precompiled SPIR-V passes can read resolution from the uniform
texture, so the host updates it when the pass dimensions change. See the
[shader ABI](../reference/visuals.md) for the field order.

## Consequences

- **Drastically Simpler Runtime & UI**: Eliminates three-way layer state machines, cross-layer presentation merging, and two redundant inspector dropdowns (~700 lines removed across `wavora-visuals` and `wavora-ui`).
- **Cohesive Out-of-the-Box Presets**: `Stardust Lyrics` (`entry` + `lyrics_pass` + `[particles]`), `Rain on Window` (`entry` + `overlay_pass`), `Holo Card`, `Vinyl Halo`, and `Aurora` each work with a single click and zero incompatible layer combinations.
- **Zero Regression in GPU Capabilities**: Full-scene HiDPI post-process refraction (`StageCompositor` + Pass 3) and HiDPI GPU particle lyrics (Pass 2 + `[particles]`) remain first-class capabilities inside any pack's manifest.
