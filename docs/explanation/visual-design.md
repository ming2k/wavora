# Visual Design

The lyrics stage brings the current track, timed text and audio response
together. Playback controls remain available while the visual changes.
The [UI design language](design-language.md) defines the contrast and
elevation of the controls.

## Who draws the stage

The host owns navigation and playback. Linux uses the Vulkan bindless
shader interface. The [Windows release](../how-to/build-windows.md)
uses D3D12 for the UI and built-in Chroma Wave. The build translates
the shared WGSL source to HLSL, compiles it to DXIL and embeds it in the
player. Each update reads back one 512 × 288 image and uploads it to
the canvas. This bounds the transfer size on WARP. The Windows kernel
accepts a single storage buffer. External packs require multiple images
and buffers.

On Linux, each external GPU VFX pack is a
self-contained visual experience with an optional internal multi-pass pipeline
(`entry`, `buffer_a`, `lyrics_pass`, `overlay_pass`, and `[particles]`; see
[ADR-0016](../adr/0016-unified-vfx-packs-and-internal-multipass-pipeline.md)).

The pack declares its macro layout, stage deck style, and lyric slot ownership
in `[presentation]`. When a pack renders its own lyrics or cover (`custom` or
`hidden`), the host suppresses the native counterpart so duplicate covers or
lyric streams never appear.

## Preview and recovery

The **Settings → VFX** tab gives the renderer a bounded preview beside the
controls. Both preview and playback use the same VFX manager and audio
features. The renderer can reduce offscreen resolution while the UI text
and controls stay at display resolution.

**Chroma Wave** runs without external packs on supported backends. When GPU compute is unavailable or an external pack
fails to compile, the stage presents an explicit diagnostic banner with in-app
recovery actions rather than falling back to a 2D renderer.

See the [visual reference](../reference/visuals.md) for pack discovery,
multi-pass pipeline details, configuration, and recovery.
