# Visual Design

The lyrics stage brings the current track, timed text and audio response
together. Playback controls remain available while the visual changes.
The [UI design language](design-language.md) defines the contrast and
elevation of the controls.

## Who draws the stage

The host owns navigation and playback. Each external GPU VFX pack is a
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

**Chroma Wave** ships built into the application so the stage works out of the
box without external packs. When GPU compute is unavailable or an external pack
fails to compile, the stage presents an explicit diagnostic banner with in-app
recovery actions rather than falling back to a 2D renderer.

See the [visual reference](../reference/visuals.md) for pack discovery,
multi-pass pipeline details, configuration, and recovery.
