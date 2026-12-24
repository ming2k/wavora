# Configuration Reference

Wavora stores user preferences in `config.json` and durable library state in
`library.sqlite3`. The settings interface displays the exact path for the
current system. Files are replaced atomically and use private user-only
permissions on Unix.

## File locations

Wavora uses a JSON configuration file, a SQLite catalog, and a regenerable
artwork cache, located in the platform-native directories. On Linux, these
honor the XDG Base Directory Specification. The catalog owns durable track
relationships.

The project ID is `com.hihusky.wavora`.

| File | Location | Content |
|---|---|---|
| `config.json` | Platform config dir (`XDG_CONFIG_HOME` on Linux) | User preferences |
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
| `volume_preview` | `bool` | `true` | Play a short reference sound at the adjusted volume |
| `fader_preview` | `bool` | `true` | Play a tick when adjusting EQ bands, preamp or stereo width |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `playlist_display` | `enum` | `list` | `list` \| `covers` |
| `scan_policy` | `enum` | `startup` | `startup` or `manual` |
| `appearance` | `enum` | `system` | `system`, `light` or `dark` |
| `playback_speed` | `enum` | `normal` | `half`, `three-quarters`, `normal`, `one-and-quarter`, `one-and-half`, `double` |
| `time_stretch_mode` | `enum` | `music` | `music` (phase vocoder) \| `speech` (WSOLA) \| `tape` (varispeed) |
| `audio_effects` | `object` | Bypassed flat EQ | Master enable switch, 15-band equalizer (`preset`, `preamp_db`, `bands_db`), `stereo_width` (`0.0`–`2.0`), and soft-knee `limiter` |
| `av_sync_offset_ms` | `i32` | `0` | Manual A/V & lyric sync calibration offset in milliseconds (`-400`–`600`) |
| `vfx` | `object` | Built-in shader | `active_pack_id`, `render_scale`, `smoothing`, `spectrum_tilt`, `spectrum_spatial_smooth`, `onset_sensitivity`, and per-pack `pack_params` (including built-in `__builtin__` tuning) |

## Corruption recovery

If `config.json` is corrupted, Wavora renames it to `config.json.invalid` (or
`config.json.invalid.<N>`) and starts with default preferences. This prevents
a malformed configuration from permanently breaking startup.

## Environment variables

The following environment variables influence behavior on Linux:

| Variable | Description |
|---|---|
| `XDG_CONFIG_HOME` | Overrides the platform configuration directory |
| `XDG_STATE_HOME` | Overrides the platform state directory (VFX crash sentinel) |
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

The default is `list`. Changing the selector in the interface updates the
preference automatically.

## Adjustment sounds

While paused or stopped, both previews follow the player volume. Faders
use a distinct tick at neutral (0 dB or 100% stereo width). During playback,
only the volume preview can play, and only with a shared PipeWire or PulseAudio
output. Both previews stay silent while muted or buffering. Buttons, including
mute and unmute, are silent.

## Equalizer

`audio_effects.equalizer` stores 15 two-thirds-octave peaking band gains
(`-12.0` to `+12.0` dB) in ascending frequency order from 25 Hz to 16 kHz,
alongside the active `preset` and `preamp_db`.

## Visual effects

`vfx` stores the active GPU VFX pack selection, audio conditioning, render
scale, and per-pack parameters (including the built-in **Chroma Wave**
sliders under `pack_params["__builtin__"]`). See the
[visual reference](visuals.md).
