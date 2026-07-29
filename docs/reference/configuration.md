# Configuration Reference

Wavora stores preferences and state across multiple JSON files. The settings
interface displays the exact path for the current system. Files are replaced
atomically and use private user-only permissions on Unix.

## File locations

Wavora uses a configuration file, a session-state file, and a SQLite
catalog, located in the platform-native directories. On Linux, these
honor the XDG Base Directory Specification. Older releases also wrote a
`favorites.json`; it is still read for migration but no longer written.

The project ID is `io.github.ming2k.Wavora`.

| File | Location | Content |
|---|---|---|
| `config.json` | Platform config dir (`XDG_CONFIG_HOME` on Linux) | User preferences |
| `state.json` | Platform state dir (`XDG_STATE_HOME` on Linux) | Session recovery (legacy) |
| `library.sqlite3` | Platform data dir (`XDG_DATA_HOME` on Linux) | Music catalog, playlists, favorites, playback state |

Favorites, playlists, and the most-recently-played track live in the
SQLite catalog, not in JSON. See the
[Track Identity Reference](track-identity.md) for how favorites, recent
history, and session recovery are keyed on durable track identities.

## config.json

| Field | Type | Default | Description |
|---|---|---|---|
| `library_roots` | `PathBuf[]` | `[]` | Scanned music directories |
| `volume` | `f32` | `0.72` | Range `0.0`–`1.0` |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `playlist_display` | `enum` | `list` | `list` \| `covers` |
| `visual_stage` | `object` | (See below) | Audio-reactive stage settings |

## state.json (legacy)

| Field | Type | Default | Description |
|---|---|---|---|
| `recent_uris` | `String[]` | `[]` | Up to 40 played URIs; read only for migration |
| `last_track_uri` | `String` | `null` | Last-played URI; read only for migration |

These fields are read from older installs to migrate state into the
catalog. They are not written in the current release. The active
session-recovery and recent-history mechanisms are catalog-keyed; see
the [Track Identity Reference](track-identity.md).

## favorites.json (legacy)

Older releases stored favorite track URIs in a JSON file. Current
releases read this file once to migrate entries into the catalog's
favorites system playlist, then no longer write it. Favorites now live
in `library.sqlite3`; see the
[Track Identity Reference](track-identity.md).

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

`visual_stage` is one persisted object with two independent modules,
`subject` and `ambient`. The full field ranges, material kinds, source
properties, and the pre-version-9 migration are listed in the
[Visual Reference](visuals.md). A representative configuration:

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
