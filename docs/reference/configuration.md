# Configuration Reference

Wavora stores preferences and state across multiple JSON files. The settings
interface displays the exact path for the current system. Files are replaced
atomically and use private user-only permissions on Unix.

## File locations

Wavora uses a configuration file, a session-state file, and a SQLite
catalog, located in the platform-native directories. On Linux, these
honor the XDG Base Directory Specification. The JSON writer saves each file independently. The catalog owns durable track relationships.

The project ID is `io.github.ming2k.Wavora`.

| File | Location | Content |
|---|---|---|
| `config.json` | Platform config dir (`XDG_CONFIG_HOME` on Linux) | User preferences |
| `state.json` | Platform state dir (`XDG_STATE_HOME` on Linux) | Session recovery (legacy) |
| `favorites.json` | Platform data dir | Legacy favorite URIs for migration |
| `library.sqlite3` | Platform data dir (`XDG_DATA_HOME` on Linux) | Music catalog, playlists, favorites, playback state |
| `artwork/<ab>/<hash>.jpg` | Platform cache dir (`XDG_CACHE_HOME` on Linux) | Regenerable 384px square content-addressed cover thumbnails |

Favorites, playlists, and the most-recently-played track live in the
SQLite catalog, not in JSON. See the
[Track Identity Reference](track-identity.md) for how favorites, recent
history, and session recovery are keyed on durable track identities.

## config.json

| Field | Type | Default | Description |
|---|---|---|---|
| `version` | `u32` | `11` | Configuration schema version |
| `library_roots` | `PathBuf[]` | `[]` | Scanned music directories (seeded once from `XDG_MUSIC_DIR` on first launch) |
| `default_music_root_seeded` | `bool` | `false` | Records whether first-launch default music directory discovery has run |
| `volume` | `f32` | `0.72` | Range `0.0`–`1.0` |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `playlist_display` | `enum` | `list` | `list` \| `covers` |
| `scan_policy` | `enum` | `startup` | `startup` or `manual` |
| `appearance` | `enum` | `system` | `system`, `light` or `dark` |
| `playback_speed` | `enum` | `normal` | `half`, `three-quarters`, `normal`, `one-and-quarter`, `one-and-half`, `double` |
| `time_stretch_mode` | `enum` | `music` | `music` (phase vocoder) \| `speech` (WSOLA) \| `tape` (varispeed) |
| `audio_effects` | `object` | Bypassed flat EQ | Master enable switch, 15-band equalizer (`preset`, `preamp_db`, `bands_db`), `stereo_width` (`0.0`–`2.0`), and soft-knee `limiter` |
| `av_sync_offset_ms` | `i32` | `0` | Manual A/V & lyric sync calibration offset in milliseconds (`-400`–`600`) |
| `vfx` | `object` | Built-in shader | `active_pack_id`, `render_scale`, `smoothing`, `spectrum_tilt`, `spectrum_spatial_smooth`, `onset_sensitivity`, and per-pack `pack_params` |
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
| `XDG_CACHE_HOME` | Overrides the platform cache directory (cover thumbnails and compiled `vfx-spirv` cache) |
| `WAVORA_VFX_DIR` | Extra visual pack root with highest priority |
| `XDG_DATA_DIRS` | Additional system visual pack roots |
| `XDG_MUSIC_DIR` | Default user music directory discovered once on first launch (`~/.config/user-dirs.dirs`) |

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

## Equalizer migration

Version 11 saves 15 gains in ascending frequency order. Older 10-element
arrays are interpolated in dB on the logarithmic frequency axis. The lowest
saved gain extends to 25 Hz. Custom status and saved preamp values survive
migration. Reapplying a factory preset selects its updated headroom trim.

The new filter bank uses two-thirds-octave peaking filters throughout,
including the two end bands that previously used shelves. Migrated controls
preserve the shape of the settings. The resulting sound can change near
the ends of the spectrum and where neighboring filters overlap.

## Visual stage

Configuration version 10 stores the expanded subject and ambient settings
in `visual_stage`. Versions before 9 migrate to the bundled theme. Later
versions keep user tuning even when a retired theme index maps to zero.
The separate `vfx` object stores the GPU selection and parameters. See the
[visual reference](visuals.md).
