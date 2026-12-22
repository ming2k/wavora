# Visual Reference

This page lists the bundled visual themes, the subject effects they wrap, and
the shared visual behavior. For the design principles behind the stage, see
[Visual Design](../explanation/visual-design.md).

## Stage Properties

| Property | Current Value or Behavior |
| :--- | :--- |
| Stage base | Near-black `#020406` floor under a night gradient peaking at `#06090F`, with the drifting starfield |
| Layout | Immersive full-bleed stage: the GPU viewport tiles the whole content area above the player bar; a floating status card, horizontal theme rail, and collapsible fine-tune panel stack over its bottom edge |
| Content-page background | Static night gradient — no starfield, no effects, no time-driven pixels; effects render only inside the Visual Stage viewport |
| Navigation | Entered through the now-playing card (which also collapses it) or `--visuals`, and closed with its `×` button or `Esc` |
| Coordinate system | Full-window logical pixels on content pages; local logical pixels in the stage |
| View continuity | The same renderer, palette, animation phase, tuning, and audio state persist across views |
| Theme | One bundled scene: subject effect, authored tuning, and matching ambient field |
| Subject | The theme's primary effect layer; `Clear Night` disables it and keeps only the starfield |
| Ambient | Composable light field (up to 4 sources); editable per theme after activation |
| Ambient coordinates | Normalized window coordinates; values outside `0..=1` place centers beyond the window |
| Theme switching | Applies the bundled scene, resets light-source selection, and preserves playback state |
| Perception pipeline | Spectrum, pitch, loudness, bands, and transient envelopes keep updating whenever audio plays, regardless of active page |
| Stage reveal | Opening the page expands the stage bottom-up from the player area over ~0.45 s; `Esc` collapses the fine-tune panel first, then leaves the stage |
| Feature input | Spectrum (`SPECTRUM_BANDS = 32`), pitch, loudness, low/mid/high bands, and transients from each PCM buffer |
| Temporal response | Time-based attack and release smoothing |
| Paused response | On the stage, envelopes decay instead of freezing the final frame and the starfield keeps drifting (`lazy_visuals: true` opts out); off the stage nothing animates |
| Localization | Theme names, descriptions, controls, and metrics resolve through `wavora-i18n` |

The floating fine-tune panel (toggled from the theme rail) adjusts the active
theme's response tuning and ambient light field in place without altering
other themes.

## Bundled Visual Themes

Defined in `wavora_visuals::visual_themes()` in rail order:

| Index | Name | Subject Effect | Bundled Ambience |
| :--- | :--- | :--- | :--- |
| `0` | Void (default) | Spectral Void (`3`) | Violet nebula lobe |
| `1` | Clear Night | None — pure starfield | None |
| `2` | Veil | Particle Veil (`0`) | Soft teal lobe |
| `3` | Ember Tunnel | Pulse Tunnel (`1`, intensity/motion `1.1`) | Warm ember lobe |
| `4` | Orbit | Orbital Core (`2`) | Ocean veil lobe |
| `5` | Vinyl | Vinyl Halo (`4`) | Golden ember lobe |
| `6` | Star River | Star River (`5`) | Neutral haze lobe |
| `7` | Prism | Prism Ribbons (`6`) | Magenta nebula lobe |
| `8` | Bloom | Luminous Bloom (`7`) | Neutral haze lobe |
| `9` | Ripple | Ripple Field (`8`) | Neutral haze lobe |
| `10` | Terrain | Particle Terrain (`9`) | Sunset ember lobe |
| `11` | Cover Relief | Cover Relief (`10`) | Neutral haze lobe |

`Void` (`DEFAULT_VISUAL_THEME = 0`) is the default theme: Wavora's product
chrome keys off its violet accent. `Clear Night` (`1`) disables both subject
and ambience, leaving the drifting starfield alone.

## Built-in Subject Effects

| Index | Name | Primary Visual Model |
| :--- | :--- | :--- |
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

The subject registry pairs each effect's palette with its render function so
adding an effect requires one registry entry and one renderer.

## Theme Tuning

| Configuration Path | Default | Accepted Range |
| :--- | :--- | :--- |
| `visual_stage.theme` | `0` (Void) | `0`–`11` (normalized to the theme rail) |
| `visual_stage.subject.enabled` | Theme-authored | Boolean |
| `visual_stage.subject.effect` | Theme-authored | `0`–`10` (wraps modulo 11) |
| `visual_stage.subject.tuning.intensity` | `1.0` | `0.45`–`1.75` |
| `visual_stage.subject.tuning.motion` | `1.0` | `0.35`–`1.65` |
| `visual_stage.subject.tuning.depth` | `1.0` | `0.50`–`1.50` |
| `visual_stage.subject.tuning.glow` | `1.0` | `0.25`–`1.50` |

Values are normalized on load and persisted atomically with the expanded scene.

## Ambient Layer

Ambient light is persisted as `visual_stage.ambient` (up to
`MAX_LIGHT_SOURCES = 4` sources). Activating a theme installs that theme's
bundled field; the fine-tune panel edits the active field in place until
another theme is chosen.

Each source contains:

| Property | Accepted Value or Behavior |
| :--- | :--- |
| `x`, `y` | Normalized position, bounded to `-4.0..=5.0` (UI exposes `-2.0..=3.0`) |
| `radius` | `0.05..=2.0` effective window widths |
| `shape` | `circle`, `oval`, or `beam`; independent from falloff and material |
| `aspect` | `1.0..=4.0` long-axis multiplier for oval and beam sources |
| `rotation` | `-0.5..=0.5` turns for oval and beam direction |
| `intensity` | `0.0..=2.0`, multiplied by shared glow tuning |
| `palette` | `preset` (follow active subject) or `custom` (HSL-derived ramp) |
| `falloff` | `diffuse`, `focused`, or `halo` |
| `drift` | Independent circular drift amplitude, `0.0..=0.18` |
| `phase` | Independent normalized animation phase |
| `audio_response` | `none`, `energy`, `bass`, `mid`, `treble`, or `onset` |
| `audio_scale` | `0.0..=0.8` additional radius at full response |
| `audio_intensity` | `0.0..=1.5` additional brightness at full response |

An optional procedural material renders between the base color and immediate
sources:

| Property | Accepted Value or Behavior |
| :--- | :--- |
| `kind` | `none`, `watercolor`, `caustics`, `aurora`, or `nebula` |
| `intensity` | `0.0..=1.5` |
| `scale` | `0.45..=2.2` procedural feature scale |
| `motion` | `0.0..=1.0` overscan drift amount |
| `palette` | `preset` or `custom` |
| `seed` | Stable deterministic material variation |

Only an individual source lobe's intersecting radius is submitted to
`optics-gfx`, so off-screen sources incur zero fill cost when out of reach.
Circle sources use one lobe; oval and beam sources use a bounded nine-lobe
approximation to avoid per-frame texture uploads.

Material textures use a bounded 512-pixel long edge and a 224-pixel minimum
short edge, cached by material settings, source geometry, palette, and aspect
ratio; animation pans an overscanned texture rather than regenerating it.

## Cover Relief Projection

Cover Relief divides the current square artwork into a 10×10 UV grid. Each UV
tile maps through an affine transform onto the top face of one projected
cuboid. At zero response, the 100 faces are coplanar and reconstruct the cover.
Spectrum bands, bass, and onset lift individual cuboids while keeping their UV
pieces attached; two shaded side faces provide thickness. Tracks without
artwork fall back deterministically to the active subject palette.

The artwork cache retains the `optics-gfx` image for the full paint call; the
visual snapshot carries only a temporary non-owning handle so artwork decoding
and ownership stay outside `wavora-visuals`.

## Configuration Migration

Configuration version 9 stores `visual_stage.theme` plus both expanded modules.
Legacy top-level `visual_preset`, `visual_intensity`, `visual_motion`,
`visual_depth`, `visual_glow`, and `atmosphere` fields migrate during
normalization. Former `visual_stage.lighting` and `visual_stage.light` keys are
accepted as serde aliases for `visual_stage.ambient`; `visual_stage.focus` is
accepted as an alias for `visual_stage.subject`.

## Application Background Presentation

Outside the Visual Stage, the shell draws one static night gradient and nothing
else, allowing the host to declare static frames and settle to quiescent
cadence ([ADR-0007](../adr/0007-presentation-follows-visible-change.md)). The
audio perception pipeline keeps running behind every page so opening the stage
mid-song resumes with live envelopes.

## Particle Veil Mapping

| Input | Visual Response |
| :--- | :--- |
| Pitch | Folding speed |
| Midrange energy | Surface undulation |
| Spectral centroid | Streamline steering |
| Bass energy | Curvature and particle size |
| Transients | Curvature and particle size |
| Low/mid/high bands | Three-band streamlines |

Particle Veil uses perspective projection in logical pixels, independent of
window device scale (including 2× HiDPI displays).
