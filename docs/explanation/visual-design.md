# Visual Design

The lyrics stage brings the current track, timed text and audio response
together. Playback controls remain available while the visual changes.
The [UI design language](design-language.md) defines the contrast and
elevation of the controls.

## Who draws the stage

The host owns navigation and playback. A background shader can supply the
scene while the host lays out the lyrics. A separate lyric shader can use
the rendered background and three timed lyric textures. A unified stage
pack owns the composition when those elements need to move together.

The pack declares whether it draws the cover and lyrics. The UI uses this
information to avoid showing a second cover or lyric stream. The user can
adjust the position of the controls independently of the shader.

## Preview and fallback

The **Settings → VFX** tab gives the renderer a bounded preview beside the
controls. Both preview and playback use the same VFX manager and audio
features. The renderer can reduce offscreen resolution while the UI text
and controls stay at display resolution.

Chroma Wave ships with the application. The independent canvas renderer
can draw a starfield and a soft horizon when the GPU effect is unavailable.
This keeps the stage usable without an installed pack.

See the [visual reference](../reference/visuals.md) for paths, roles,
configuration and recovery.
