# ADR-0018 Offline typography and user font selection

Accepted on 2026-12-28. Extends [ADR-0013](0013-unified-av-sync-and-zero-hitch-vfx-lyrics.md)
and [ADR-0016](0016-unified-vfx-packs-and-internal-multipass-pipeline.md).
Amended by [ADR-0023](0023-external-font-assets-and-ordered-fallback-lifecycle.md).

## Context

Host defaults changed wrapping between machines. A machine without Chinese
fonts could show missing glyphs even in Settings. The stage previously
registered its own display face and relied on matching registration order
across two independent Optics contexts. The shader rasterizer used system sans.

## Decisions and alternatives

| Question | Decision and cost |
|---|---|
| Default text | Bundle the unmodified Noto Sans SC variable font. One face covers Latin, digits and Simplified Chinese, including offline startup. The asset adds about 17 MiB before compression. A subset covering only interface strings would omit arbitrary track names and lyrics. |
| Inter and a separate monospace face | Omit both. Optics 0.0.132 chooses a single face by weight and style, then falls back to a generic system family. Adding Inter as primary would reintroduce the Chinese dependency. No dedicated code editor warrants a second monospace asset. |
| Artistic text | Keep Cormorant Garamond for editorial stage titles and shader metadata. Both renderers switch the entire title line to Noto Sans SC for Han text to keep one baseline. Plain and timed lyrics inherit the interface face unless overridden. |
| Local choice | Each role accepts bundled faces, system sans, an installed face by PostScript name or an imported face. Lyrics and stage can follow the interface. Interface self-reference normalizes to the bundled face. A missing source temporarily falls back to Noto Sans SC and retains the preference. |
| Scale and emphasis | Apply interface scale at 90–110% and lyric scale independently at 80–120%. Fixed controls and the shader atlas limit useful ranges. Keep the active cue weight animation and translation hierarchy. Arbitrary weight, leading and variable axes would need matching measurement, wrapping and texture bounds in both engines. No such controls or additional preset format are introduced. |
| Regional forms | SC targets the supported Chinese locale. Users can select appropriate JP, KR or TC faces. Missing glyphs in custom faces and emoji use engine and system fallback. No per-script picker until both engines can honor ordered fallback without splitting shaping clusters. Identical rasterization across backends is outside this contract. |

## Ownership and lifecycle

- `wavora-fonts` owns stable selections, validation, discovery and immutable
  font bytes. Imports use a bounded read (64 MiB, up to 64 faces), a temporary
  file in the managed directory and atomic publication. The identifier is a
  BLAKE3 digest plus collection index. Only a validated digest forms a file
  name. Reopening verifies content. Removal affects all faces from one copy.
- `wavora-app` persists normalized preferences independently of theme, language
  and VFX packs. Old configurations inherit defaults. Reset keeps managed files.
- `wavora-ui` resolves changes before drawing, scans installed faces on demand,
  and caches Optics registrations separately for each context. Scopes restore
  the enclosing role handles after nested capture. Optics copies registrations
  and retains at most 16 families until teardown. Failed registrations fall
  back with a warning. Restarting gives the saved selection fresh slots.
- `wavora-visuals` binds collection faces to private names in the raster
  worker. Changing effective stage or lyric sources or lyric scale discards
  the old mailbox and invalidates metadata and all three lyric slots, even
  for unchanged cue keys. The shader ABI and playback clock stay unchanged.

## Distribution

[Google Fonts upstream](https://github.com/google/fonts/tree/main/ofl/notosanssc)
supplies `NotoSansSC[wght].ttf` (SHA-256
`a3041811a78c361b1de50f953c805e0244951c21c5bd412f7232ef0d899af0da`).
Keep each OFL notice alongside its font and in release archives. Imported
and host fonts remain local and are never included in packs.
