# Wavora Glyphs

The product icon set. Every glyph is original, drawn for Wavora, and generated
from one source: [`tools/icons/generate.py`](../../tools/icons/generate.py).
Edit a glyph there, run `python3 tools/icons/generate.py`, and commit both the
script and the regenerated SVGs. The Rust registry
([`crates/wavora-ui/src/ui/icons.rs`](../../crates/wavora-ui/src/ui/icons.rs))
embeds these files at compile time and names each one exactly once in its
`glyphs!` table.

## Why the rules look like this

Optics renders icons from vector commands in a 24×24 box. It ignores the SVG
`stroke-width`: every stroke is drawn at `2 × (size / 24)` logical pixels with
round caps and joins, and fills use the non-zero rule. The drawing rules below
are what makes a glyph look the same in a browser preview and in the app.

## Drawing rules

| Rule | Value |
|---|---|
| Canvas | `viewBox="0 0 24 24"` |
| Live area | 20 × 20, 2 units of padding (ink stays inside `2..22`) |
| Stroke | 2 units, `stroke-linecap="round"`, `stroke-linejoin="round"` |
| Keyline circle | r = 9 (ink to r = 10) |
| Keyline square | 18 × 18 at (3, 3), corner radius 2–3 |
| Paint | `currentColor` only; the widget supplies the colour |
| Features | `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `g` with `transform`. No `style`, masks, clips, filters or gradients. |

### Outline and solid forms

- **Outline** glyphs (`outline/`) are pure strokes. Every glyph has one, except
  the transport controls, which only exist filled.
- **Solid** glyphs (`solid/`) mark the *selected* destination (and filled-only
  transport controls). They are drawn as pure fills (`fill="currentColor"`, no
  stroke on filled silhouettes) sized directly to match the outline extents.
  Counters (the hole in a disc, the hands of a clock, the hub of a gear) are
  reverse-wound (CCW) sub-paths cut out cleanly under the non-zero fill rule.
  Only open line segments in mixed glyphs (`music`, `playlist`) carry an
  explicit 2-unit round stroke.

Only destinations carry a solid form: Home, Songs (`music`), Albums (`album`),
Stage, Favorites (`heart`), Recent (`clock`), Folders (`folder`), Playlists,
and Settings. Toggles (shuffle, repeat, lyrics, queue) show their state with
the accent tint instead of a second glyph.

## The set

| Group | Glyphs |
|---|---|
| Destinations | `home` `music` `album` `stage` `heart` `clock` `folder` `playlist` `settings` |
| Player | `play` `pause` `skip-back` `skip-forward` `shuffle` `repeat` `repeat-one` `volume-high` `volume-low` `volume-mute` `lyrics` `queue` `speed` `waveform` `disc-play` |
| Library | `artist` `drive` `folder-plus` `playlist-plus` `image` |
| Actions | `search` `plus` `x` `check` `chevron-left` `chevron-right` `chevron-down` `chevron-up` `more` `trash` `edit` `refresh` `rotate-ccw` `sliders` `arrow-up` `arrow-down` `external` `copy` |
| Interface | `sun` `moon` `monitor` `info` `alert` `globe` `palette` `maximize` `minimize` |
| Window | `window-minimize` `window-maximize` `window-restore` |
| Brand | `wavora` — the logo's waveform W on the glyph grid |

The Linux installer uses [the shared Bounce mark](../brand/wavora-bounce.svg)
for its scalable icon. The [16–32 px exports](../../platforms/linux/icons/hicolor/)
use [the small-size variant](../brand/wavora-bounce-small.svg).
After updating the 16–256 px PNGs, run
`python3 platforms/windows/scripts/icon.py` from the repository root to regenerate [wavora.ico](../../platforms/windows/wavora.ico)
for the executable and installer. Add `--check` to verify the icon without
writing it.

## Checks

`cargo nextest run -p wavora-ui` decodes and registers every glyph through the
same lowering the app uses, asserts that each declared solid form registered,
that no glyph doubles fill and stroke on the same geometry, that cutout counters
are wound opposite to their outer silhouette, and that every asset is on the
24-unit grid with round caps and joins on strokes.
