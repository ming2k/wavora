# Visual Reference

This page lists the bundled visual themes, the subject effects they wrap, and
the shared visual behavior. For the design principles behind the stage, use
[Visual Design](../explanation/visual-design.md).

## Stage Properties

| Property | Current value or behavior |
|----------|---------------------------|
| Stage base | Near-black `#020406` floor under a night gradient peaking at `#06090F`, with the drifting starfield |
| Layout | Immersive full-bleed stage: the GPU viewport tiles the whole content area from the player-bar upward; a floating status card, horizontal theme rail, and collapsible fine-tune panel stack over its bottom edge |
| Content-page background | A single static night gradient — no starfield, no effects, no time-driven pixels. Effects exist only inside the Visual Stage viewport |
| Navigation | The stage has no nav entry: it is entered through the now-playing card (which also collapses it) or `--view visuals`, and closed with its × button or Esc |
| Coordinate system | Full-window logical pixels on content pages; local logical pixels in the stage |
| View continuity | The same renderer, palette, animation phase, tuning, and audio state persist across views |
| Theme | One bundled scene: subject effect, its authored tuning, and a matching ambient field. Selecting a theme applies the set together |
| Subject | The theme's primary effect layer; pure themes disable it and keep only the starfield |
| Ambient | The theme's composable light field (up to four sources); editable per theme after activation |
| Ambient coordinates | Normalized window coordinates; values outside `0..=1` place centers beyond the window |
| Theme switching | Applies the whole bundled scene, resets light-source selection, and preserves playback state |
| Perception pipeline | Spectrum, pitch, loudness, bands, and transient envelopes keep updating whenever audio plays, regardless of page — presentation is gated to the stage, awareness is not |
| Stage reveal | Opening the page expands the stage bottom-up from the player area over ~0.45 s; Esc collapses the fine-tune panel first, then leaves the page |
| Feature input | Spectrum, pitch, loudness, low/mid/high bands, and transients from each PCM buffer |
| Temporal response | Time-based attack and release smoothing |
| Paused response | On the stage, envelopes decay instead of freezing the final feature frame and the starfield keeps drifting (the "freeze animated background" setting opts out); off the stage nothing animates at all |
| Localization | Theme names, descriptions, controls, and metrics come from `wavora-i18n` |

The floating fine-tune panel (toggle on the theme rail) exposes the active
theme's response tuning and its ambient light field. Themes own the scene;
the panel only adjusts the current theme's response and light sources, so a
theme switch always reads as one coherent, authored set.

## Bundled Visual Themes

| Index | Name | Subject effect | Bundled ambience |
|-------|------|----------------|------------------|
| `0` | Clear Night | none — pure starfield | none |
| `1` | Veil | Particle Veil | soft teal lobe |
| `2` | Ember Tunnel | Pulse Tunnel | warm ember lobe |
| `3` | Orbit | Orbital Core | ocean veil lobe |
| `4` | Void | Spectral Void | violet nebula lobe |
| `5` | Vinyl | Vinyl Halo | golden ember lobe |
| `6` | Star River | Star River | neutral haze lobe |
| `7` | Prism | Prism Ribbons | magenta nebula lobe |
| `8` | Bloom | Luminous Bloom | neutral haze lobe |
| `9` | Ripple | Ripple Field | neutral haze lobe |
| `10` | Terrain | Particle Terrain | sunset ember lobe |
| `11` | Cover Relief | Cover Relief | neutral haze lobe |

`Clear Night` is the default: subject and ambience off, leaving the drifting
starfield as the entire show — the clean, pure backdrop.

## Built-in Subject Effects

| Index | Name | Primary visual model |
|-------|------|----------------------|
| `0` | Particle Veil | Perspective particle curtain, depth dust, and three-band streamlines |
| `1` | Pulse Tunnel | Depth tunnel |
| `2` | Orbital Core | Frequency orbits |
| `3` | Spectral Void | Eclipse |
| `4` | Vinyl Halo | Vinyl grooves |
| `5` | Star River | Three-band flow field |
| `6` | Prism Ribbons | Layered sampled-spectrum ribbons with depth particles |
| `7` | Luminous Bloom | Radial spectrum petals driven by pitch and transients |
| `8` | Ripple Field | Canvas-native point surface adapted from the Optics ripple model |
| `9` | Particle Terrain | Projected traveling-ridge heightfield adapted from the Optics terrain model |
| `10` | Cover Relief | Album artwork UV tiles projected across audio-reactive cuboid columns |

The subject registry stores each effect's palette and render function together.
Adding an effect therefore requires one registry entry and one renderer, not a
second stage-level dispatch table.

## Theme Tuning

| Configuration path | Default | Accepted range |
|--------------------|---------|----------------|
| `visual_stage.theme` | `0` (Clear Night) | `0`–`11` (normalized to the theme rail) |
| `visual_stage.subject.enabled` | theme-authored | Boolean |
| `visual_stage.subject.effect` | theme-authored | `0`–`10` (normalized to the effect registry) |
| `visual_stage.subject.tuning.intensity` | `1.0` | `0.45`–`1.75` |
| `visual_stage.subject.tuning.motion` | `1.0` | `0.35`–`1.65` |
| `visual_stage.subject.tuning.depth` | `1.0` | `0.50`–`1.50` |
| `visual_stage.subject.tuning.glow` | `1.0` | `0.25`–`1.50` |

The application normalizes values to these ranges and persists the theme
selection atomically with the expanded scene.

## Ambient Layer

Ambient light is persisted as `visual_stage.ambient` and authored per theme.
Activating a theme installs that theme's bundled field; the fine-tune panel
then edits the active field in place until another theme is chosen.

Each source contains:

| Property | Accepted value or behavior |
|----------|----------------------------|
| `x`, `y` | Normalized position, safely bounded to `-4.0..=5.0`; the UI exposes `-2.0..=3.0` |
| `radius` | `0.05..=2.0` effective window widths |
| `shape` | `circle`, `oval`, or `beam`; independent from falloff and material |
| `aspect` | `1.0..=4.0` long-axis multiplier for oval and beam sources |
| `rotation` | `-0.5..=0.5` turns for oval and beam direction |
| `intensity` | `0.0..=2.0`, multiplied by the shared glow tuning |
| `palette` | Follow the active subject effect or use a custom HSL-derived ramp |
| `falloff` | `diffuse`, `focused`, or `halo` |
| `drift` | Independent circular drift amplitude, `0.0..=0.18` |
| `phase` | Independent normalized animation phase |
| `audio_response` | `none`, `energy`, `bass`, `mid`, `treble`, or `onset` |
| `audio_scale` | `0.0..=0.8` additional radius at full response |
| `audio_intensity` | `0.0..=1.5` additional brightness at full response |

An optional material renders between the base color and immediate sources:

| Property | Accepted value or behavior |
|----------|----------------------------|
| `kind` | `none`, `watercolor`, `caustics`, `aurora`, or `nebula` |
| `intensity` | `0.0..=1.5` |
| `scale` | `0.45..=2.2` procedural feature scale |
| `motion` | `0.0..=1.0` overscan drift amount |
| `palette` | Follow the active subject effect or use a custom HSL-derived ramp |
| `seed` | Stable deterministic material variation |

Only an individual source lobe's intersecting radius is submitted to Flux, so
a source beyond the window has no fill cost when its light cannot reach the
visible scene. Circle sources use one lobe. Oval and beam sources use a fixed,
bounded nine-lobe approximation so anisotropic light can respond to audio
without per-frame texture generation or upload.

The render snapshot shares ambient data across viewport clones and replaces it
only when a setting changes. Material textures use a bounded 512-pixel long
edge and a 224-pixel minimum short edge. They are cached by material settings,
relevant source geometry, palette, and target aspect ratio; animation moves an
overscanned texture instead of regenerating it.

## Cover Relief Projection

Cover Relief divides the current square artwork into a 10×10 UV grid. Each UV
tile is mapped through an affine transform onto the top face of one projected
cuboid. With zero response, the 100 faces are coplanar and reconstruct the
complete cover. Spectrum bands, bass, and onset lift individual cuboids while
the same UV pieces remain attached, producing a fragmented album-art relief
rather than 100 duplicated covers. Two shaded side faces provide thickness.
Tracks without artwork use the active subject palette as a deterministic
fallback.

The artwork cache retains the Flux image for the full paint call. The visual
snapshot carries only a temporary non-owning handle, so artwork ownership and
decoding remain in the media/UI boundary rather than the reusable renderer.

## Configuration Migration

Configuration version 9 stores the theme index plus both expanded modules
under `visual_stage`. Older top-level `visual_preset`, `visual_intensity`,
`visual_motion`, `visual_depth`, `visual_glow`, and `atmosphere` values are
migrated during normalization. The former `visual_stage.lighting` key is
accepted as an alias for `visual_stage.ambient`. Legacy
`composition_visible` becomes `visual_stage.subject.enabled`, preserving an
atmosphere-only setup as an ambient-only setup.

Pre-theme scenes migrate onto the bundled theme rail: an active subject
adopts the theme wrapping its effect (and that theme's authored ambience),
while a subject-less scene keeps its ambience and reads through the
starfield as the pure default. An explicitly persisted non-zero theme is
never re-migrated, so customized scenes survive upgrades verbatim.

## Application Background Presentation

Outside the visual page the shell draws one static night gradient and nothing
else: the starfield, subject effects, and light fields are the stage's show,
not the app chrome's. A static shell also lets the host declare fully-idle
frames and settle to its quiescent cadence when nothing but the audio analysis
is running. Entering the visual page expands the stage viewport bottom-up from
the player area; leaving it (or collapsing the show) repaints the shell once so
no stage pixels linger. The audio perception pipeline — spectrum, pitch,
loudness, bands, transient envelopes, meter ballistics — keeps running behind
every page so the stage resumes mid-song with correct envelopes.

Content panels, navigation, and playback controls own their contrast through
dark translucent surfaces. This keeps visual identity in one renderer and
readability policy in the UI layer.

## Particle Veil Mapping

| Input | Visual response |
|-------|-----------------|
| Pitch | Folding speed |
| Midrange energy | Surface undulation |
| Spectral centroid | Streamline steering |
| Bass energy | Curvature and particle size |
| Transients | Curvature and particle size |
| Low/mid/high bands | Three-band streamlines |

Particle Veil uses perspective projection. Its stage coordinates remain in
logical pixels and do not depend on the window device scale, including on a
2× HiDPI display.
