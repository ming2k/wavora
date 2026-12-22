# Visual Design

Wavora treats playback as an optional, immersive visual stage rather than a
constantly animated dashboard. The visual system pairs dark, high-contrast
surfaces with restrained, audio-responsive motion while keeping core playback
controls predictable and quiescent when the stage is closed.

For bundled themes, subject effects, tuning ranges, and exact rendering rules,
see the [Visual Reference](../reference/visuals.md).

## Full-Bleed Stage vs. Quiet Shell

Wavora separates the everyday library shell from the Visual Stage:

- **Content pages** (Home, Recent, Library, Albums, Favorites, Playlists,
  Folders, Lyrics, Settings) sit on a single static night gradient — no
  starfield, no continuous animation, and no time-driven background pixels.
  This keeps text contrast crisp and lets the host skip redundant frames
  during ordinary listening
  ([ADR-0007](../adr/0007-presentation-follows-visible-change.md)).
- **The Visual Stage** expands bottom-up from the player bar to fill the
  content area above the persistent playback console. A floating status card,
  horizontal theme rail, and collapsible fine-tune panel sit along its bottom
  edge so the stage remains unobstructed while controls stay within reach.

Even when the Visual Stage is closed, the audio perception pipeline continues
updating spectrum, pitch, loudness, bands, and transient envelopes in the
background so opening the stage mid-track resumes immediately with live
envelopes.

## Bundled Themes, Subject, and Ambient Modules

Each bundled theme pairs a **subject effect** (the primary attention-carrying
layer) with authored response tuning and a matching **ambient light field**
beneath it. Selecting a theme applies the whole coherent set; opening the
fine-tune panel edits the active theme's tuning and light sources in place.

Keeping subject and ambient modules independent allows any combination —
the pure drifting starfield (`Clear Night`), an ambient-only listening space,
a clean subject, or both together — without one layer clobbering the other.

Ambient source positions use explicit normalized controls in the fine-tune
panel rather than an ad-hoc drag overlay, keeping input hit-testing owned
strictly by `optics-ui`.

## Material and Contrast

The stage starts from a near-black floor (`#020406` to `#06090F`) and reserves
brighter accents for spatial light and interaction feedback. The default theme
(`Void`) establishes Wavora's signature violet accent across product chrome.
Floating cards, popups, and inspector panels preserve legibility through
opaque or tightly controlled dark surfaces rather than washing text out with
broad light gradients.

## Legible Audio Response

Audio features map consistently to spatial motion: frequency regions, pitch,
loudness, and transients drive folding speed, curvature, particle scale, and
depth without turning every transient into visual noise. Time-based attack and
release smoothing preserves beat impact while allowing envelopes to decay
naturally during pause instead of freezing abruptly (unless the user opts into
`lazy_visuals`).

## Localization and Performance

All theme names, descriptions, and controls resolve through `wavora-i18n`;
`wavora-visuals` contains no user-facing copy. Stage rendering is capped at
30 fps (`VISUAL_STAGE_MIN_INTERVAL`), uses logical-pixel coordinates
independent of HiDPI scale, and caches procedural material textures so
animation pans an overscanned texture rather than regenerating it every frame.
