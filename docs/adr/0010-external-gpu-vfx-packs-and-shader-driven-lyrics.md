# ADR-0010: External GPU VFX Packs, Audio-Reactive Shader ABI, and Shader-Driven Timed Lyrics

- **Status**: Accepted
- **Date**: 2026-12-17
- **Scope**: `visuals/wavora-visuals`, `ui/wavora-ui`, `app/wavora-app`, `presentation/optics`, external `wavora-vfx`

## Context

The original vector effects required a player rebuild for every visual change.
Shader authors also needed access to audio features, timed lyrics and frame
history. A pack format lets them distribute effects independently while
Wavora retains control of playback, text shaping and presentation.

## Decision

Use a declarative manifest and GPU compute passes. Wavora owns discovery,
validation, compilation, timing and texture uploads. Optics owns the Vulkan
queue, bindless descriptors and synchronization. The external `wavora-vfx`
repository owns downloadable packs. Wavora ships Chroma Wave so the stage
can start without a pack collection.

The [visual reference](../reference/visuals.md) defines the shader ABI.
[ADR-0015](0015-gpu-particle-pipeline-and-hidpi-vfx-lyrics.md) describes
particle storage and [ADR-0016](0016-unified-vfx-packs-and-internal-multipass-pipeline.md)
defines the pass order within a single selected pack. The renderer queues
dependent dispatches with `optics_gfx_compute_submit`. It retires storage
buffer descriptors after their last submission so in-flight work can finish.

### Timed lyrics

The host shapes text and rasterizes the previous, current and next cues
into semantic textures. Shaders can use the timing and role channels to
highlight syllables, animate translations or seed particles without
implementing font fallback or parsing TTML on the GPU.

### Invariants

- **[INV-VFX-01]** Packs supply data and shaders. The host loads no native
  plug-ins or WASM modules from them.
- **[INV-VFX-02]** Compile WGSL in process with Naga. Check the SPIR-V ABI
  before dispatch, including for cached and precompiled modules. Surface
  active pack failures with diagnostics and recovery controls.
- **[INV-VFX-03]** Record an external activation in
  `$XDG_STATE_HOME/wavora/vfx_pending`. Clear it after three successful
  frame submissions or clean shutdown. Submission does not confirm GPU
  completion. A marker left at startup quarantines that pack and allows
  recovery with Chroma Wave.
- **[INV-VFX-04]** Scale the scene using the configured render scale.
  Keep lyrics and the final overlay at display resolution.
- **[INV-VFX-05]** Keep external packs out of the player's source tree,
  Cargo dependency graph and Git submodules.

## Alternatives and consequences

A general-purpose plug-in runtime would add a second execution environment
and an application API to maintain. External compiler processes would add
runtime toolchain dependencies. In-process WGSL compilation and precompiled
SPIR-V let authors choose their own build tools. The host must maintain a
versioned compiler cache and validate pack interfaces. ABI checks cannot
guarantee that arbitrary shaders finish within a frame budget.
