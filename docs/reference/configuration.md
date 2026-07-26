# Configuration Reference

Wavora stores preferences and state across multiple JSON files. The settings
interface displays the exact path for the current system. Files are replaced
atomically and use private user-only permissions on Unix.

## File locations

Wavora uses three storage files and a SQLite catalog, located in the
platform-native directories. On Linux, these honor the XDG Base Directory
Specification.

The project ID is `io.github.ming2k.Wavora`.

| File | Location | Content |
|---|---|---|
| `config.json` | Platform config dir (`XDG_CONFIG_HOME` on Linux) | User preferences |
| `state.json` | Platform state dir (`XDG_STATE_HOME` on Linux) | Session recovery |
| `favorites.json` | Platform data dir (`XDG_DATA_HOME` on Linux) | User data |
| `library.sqlite3` | Platform data dir (`XDG_DATA_HOME` on Linux) | Music catalog |

## config.json

| Field | Type | Default | Description |
|---|---|---|---|
| `library_roots` | `PathBuf[]` | `[]` | Scanned music directories |
| `volume` | `f32` | `0.72` | Range `0.0`–`1.0` |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `playlist_display` | `enum` | `list` | `list` \| `covers` |
| `visual_stage` | `object` | (See below) | Audio-reactive stage settings |

## state.json

| Field | Type | Default | Description |
|---|---|---|---|
| `recent_uris` | `String[]` | `[]` | Last 40 unique played URIs |
| `last_track_uri` | `String` | `null` | URI of most recently played track |

## favorites.json

| Field | Type | Default | Description |
|---|---|---|---|
| `favorite_uris` | `String[]` | `[]` | Sorted, deduplicated favorite track URIs |

## Corruption recovery

If a JSON file is corrupted, Wavora renames it to `<name>.json.invalid` (or
`<name>.json.invalid.<N>`) and starts with defaults for that specific file.
This prevents a malformed configuration from permanently breaking startup.

## Environment variables

The following environment variables influence behavior on Linux:

| Variable | Description |
|---|---|
| `XDG_CONFIG_HOME` | Overrides the platform configuration directory |
| `XDG_STATE_HOME` | Overrides the platform state directory |
| `XDG_DATA_HOME` | Overrides the platform data directory |

When `language` is set to `system`, Wavora evaluates the following locale
variables in priority order: `LC_ALL`, `LC_MESSAGES`, `LANGUAGE`, and `LANG`.

## Playlist presentation

`playlist_display` controls the selector shown on the Playlists page.

| Value | Behavior |
|-------|----------|
| `list` | Compact dropdown selector and full track table |
| `covers` | Local-artwork card selector and full track table |

The default is `list`. Existing configurations that predate this field receive
that default during normalization. Changing the selector in the interface
updates the preference automatically.

## Visual stage

The stage persists two independent modules. `subject` selects and tunes the
attention-carrying effect; `ambient` owns its procedural material and light
sources. Either `enabled` value can change without resetting the other module.

```json
{
  "visual_stage": {
    "subject": {
      "enabled": true,
      "effect": 0,
      "tuning": {
        "intensity": 1.0,
        "motion": 1.0,
        "depth": 1.0,
        "glow": 0.9
      }
    },
    "ambient": {
      "enabled": true,
      "field": {
        "kind": "none"
      },
      "sources": []
    }
  }
}
```

See the [Visual Reference](visuals.md) for complete ranges, material kinds,
source properties, and migration from pre-version-9 visual keys.
