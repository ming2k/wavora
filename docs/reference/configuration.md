# Configuration Reference

Wavora stores preferences and catalog state under platform-native XDG
directories. All JSON files are replaced atomically with `fsync` and private
user-only permissions (`0700` directories, `0600` files on Unix).

## File Locations

The application ID is `io.github.ming2k.Wavora`.

| File | Location | Content |
| :--- | :--- | :--- |
| `config.json` | Platform config dir (`XDG_CONFIG_HOME`) | User preferences (`CONFIG_VERSION = 9`) |
| `state.json` | Platform state dir (`XDG_STATE_HOME`) | Legacy session recovery (`STATE_VERSION = 1`, read for migration) |
| `favorites.json` | Platform data dir (`XDG_DATA_HOME`) | Legacy favorites (`USER_DATA_VERSION = 1`, read for migration) |
| `library.sqlite3` | Platform data dir (`XDG_DATA_HOME`) | SQLite WAL catalog: tracks, playlists, favorites, history, artwork cache |

Favorites, playlists, playback history, and last-played track state live in
`library.sqlite3`, keyed by durable `TrackId`. See the
[Track Identity Reference](track-identity.md).

## `config.json`

| Field | Type | Default | Accepted Values / Notes |
| :--- | :--- | :--- | :--- |
| `version` | `u32` | `9` | Schema version (`CONFIG_VERSION`) |
| `library_roots` | `PathBuf[]` | `[]` | Scanned and watched music directories (sorted and deduplicated on load) |
| `volume` | `f32` | `0.72` | Clamped to `0.0..=1.0` |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `playback_speed` | `enum` | `normal` | Pitch-preserving WSOLA speed: `half` (`0.5×`) \| `three-quarters` (`0.75×`) \| `normal` (`1×`) \| `one-and-quarter` (`1.25×`) \| `one-and-half` (`1.5×`) \| `double` (`2×`) |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `playlist_display` | `enum` | `list` | `list` \| `covers` |
| `lazy_visuals` | `bool` | `false` | When `true`, freezes the animated starfield/background while playback is paused |
| `scan_policy` | `enum` | `startup` | `startup` \| `manual` |
| `appearance` | `enum` | `system` | `system` \| `light` \| `dark` |
| `visual_stage` | `object` | Theme `0` (Void) | Bundled theme index, subject layer, and ambient layer; see [Visual Reference](visuals.md) |

Legacy top-level fields (`visual_preset`, `visual_intensity`, `visual_motion`,
`visual_depth`, `visual_glow`, `atmosphere`, `recent_uris`, `favorite_uris`,
`last_track_uri`) are accepted on load for migration and omitted when writing
`config.json`.

## Legacy Migration Files

- **`state.json`**: Older releases stored `recent_uris` (up to 40 URIs) and
  `last_track_uri`. Current releases read them once to migrate into
  `library.sqlite3`.
- **`favorites.json`**: Older releases stored `favorite_uris`. Current releases
  read them once to migrate into the catalog's favorites system playlist.

## Corruption Recovery

If a JSON file fails to parse, Wavora renames it to `<name>.json.invalid` (or
`<name>.json.invalid.<N>`) and falls back to defaults for that file so startup
is never permanently blocked.

## Environment Variables

| Variable | Effect |
| :--- | :--- |
| `XDG_CONFIG_HOME` | Overrides the configuration directory for `config.json` |
| `XDG_STATE_HOME` | Overrides the state directory for legacy `state.json` |
| `XDG_DATA_HOME` | Overrides the data directory for `library.sqlite3` and legacy `favorites.json` |
| `LC_ALL`, `LC_MESSAGES`, `LANGUAGE`, `LANG` | Evaluated in priority order when `language` is `system` |

## Playlist Presentation

`playlist_display` selects the playlist collection layout:

| Value | Behavior |
| :--- | :--- |
| `list` | Compact selector list with full track table |
| `covers` | Local-artwork cover card grid with full track table |

## Visual Stage Example

`visual_stage` persists the selected theme index together with its expanded
`subject` and `ambient` modules. See [Visual Reference](visuals.md) for all
ranges, material kinds, and migration rules.

```json
{
  "visual_stage": {
    "theme": 0,
    "subject": {
      "enabled": true,
      "effect": 3,
      "tuning": {
        "intensity": 1.0,
        "motion": 1.0,
        "depth": 1.0,
        "glow": 1.0
      }
    },
    "ambient": {
      "enabled": true,
      "field": {
        "kind": "nebula"
      },
      "sources": []
    }
  }
}
```
