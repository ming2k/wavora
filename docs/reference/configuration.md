# Configuration Reference

Wavora stores user preferences in `config.json` and durable library state in
`library.sqlite3`. The settings interface displays the exact path for the
current system. Wavora replaces the JSON file atomically and commits catalog
updates through SQLite transactions. On Unix, both files use private permissions.

## File locations

Wavora uses a JSON configuration file, a SQLite catalog, and a regenerable
artwork cache, located in the platform-native directories. On Linux, these
honor the XDG Base Directory Specification. The catalog owns durable track
relationships.

The project ID is `com.hihusky.wavora`. Windows uses per-user application
directories chosen by `ProjectDirs`. Extracting the portable ZIP leaves the
default data locations unchanged. Check Settings for the actual paths on
that machine. The following table lists the Linux defaults.

| File | Location | Content |
|---|---|---|
| `config.json` | `$XDG_CONFIG_HOME/wavora/` | User preferences |
| `library.sqlite3` | `$XDG_DATA_HOME/wavora/` | Music catalog, playlists, favorites, playback state |
| `playlist-covers/<playlist-id>.png` | `$XDG_DATA_HOME/wavora/` | Custom playlist covers, stored separately from the catalog |
| `fonts/<digest>` | `$XDG_DATA_HOME/wavora/` | Imported font files named by BLAKE3 digest |
| `artwork/<ab>/<hash>.jpg` | `$XDG_CACHE_HOME/wavora/` | Regenerable content-addressed thumbnails up to 384px per side |

Favorites, playlists, and the most-recently-played track live in the
SQLite catalog, not in JSON. See the
[Track Identity Reference](track-identity.md) for how favorites, recent
history, and session recovery are keyed on durable track identities.

## config.json

| Field | Type | Default | Description |
|---|---|---|---|
| `version` | `u32` | `11` | Configuration schema version |
| `library_roots` | `PathBuf[]` | `[]` | Scanned directories, seeded once from the default music folder on first launch without explicit media paths |
| `default_music_root_seeded` | `bool` | `false` | Records whether first-launch default music directory discovery has run |
| `volume` | `f32` | `0.72` | Range `0.0`–`1.0` |
| `volume_preview` | `bool` | `true` | Play a short reference sound at the adjusted volume |
| `fader_preview` | `bool` | `true` | Play a tick when adjusting EQ bands, preamp or stereo width |
| `playback_mode` | `enum` | `sequential` | `sequential` \| `repeat-one` \| `shuffle` |
| `language` | `enum` | `system` | `system` \| `english` \| `simplified-chinese` |
| `scan_policy` | `enum` | `startup` | `startup` or `manual` |
| `appearance` | `enum` | `system` | `system`, `light` or `dark` |
| `typography` | `object` | Bundled interface, inherited lyrics, display stage | Font sources and independent interface and lyric scales (below) |
| `playback_speed` | `enum` | `normal` | `half`, `three-quarters`, `normal`, `one-and-quarter`, `one-and-half`, `double` |
| `time_stretch_mode` | `enum` | `music` | `music` (phase vocoder) \| `speech` (WSOLA) \| `tape` (varispeed) |
| `audio_effects` | `object` | Bypassed flat EQ | Master enable switch, 15-band equalizer (`preset`, `preamp_db`, `bands_db`), `stereo_width` (`0.0`–`2.0`), and soft-knee `limiter` |
| `av_sync_offset_ms` | `i32` | `0` | Manual A/V & lyric sync calibration offset in milliseconds (`-400`–`600`) |
| `vfx` | `object` | Built-in shader | `active_pack_id`, `render_scale`, `smoothing`, `spectrum_tilt`, `spectrum_spatial_smooth`, `onset_sensitivity`, and per-pack `pack_params` (including built-in `__builtin__` tuning) |

The `typography` object defaults to the following values.

```json
{
  "interface": "bundled",
  "lyrics": "interface",
  "stage": "display",
  "interface_percent": 100,
  "lyrics_percent": 100
}
```

Each role accepts `"bundled"` (Noto Sans SC), `"display"` (Cormorant Garamond),
`"system"`, `{"installed":"PostScriptName"}` or
`{"imported":{"digest":"<64 lowercase hex digits>","index":0}}`.
Lyrics and stage can inherit `"interface"`. Interface scale is clamped to
90–110% and lyric scale to 80–120%. Missing fonts fall back to Noto Sans SC
while retaining the saved choice. See [ADR-0018](../adr/0018-typography.md).

When `scan_policy` is `manual`, Wavora skips the automatic startup scan of
saved folders and loose tracks. Folder watches, explicitly supplied paths,
**Rescan library**, **Rebuild index**, and automatic metadata backfills for
stale catalog index versions remain active. The retired `playlist_display`
preference is ignored and disappears on the next save.

## Recovery and version compatibility

If a newer Wavora release wrote a higher `config.json` version, the player stops
before opening the catalog and leaves the configuration untouched. Open it
with a release that understands that version.

Catalog compatibility is checked separately. Wavora initializes a new
database at schema v4. The first writable open upgrades v2 or v3 in a
transaction, dropping any retired SQLite artwork BLOB tables and reclaiming
their space via `VACUUM`. Read-only commands can still read v2 and v3 without
migrating them. Older v2/v3-only releases cannot open an upgraded catalog.
Wavora rejects other nonzero versions, including v1.
Keep the original database and use a compatible release to access it.
For a backup, close Wavora and copy the whole data directory, including
`playlist-covers/` and `fonts/`. Playlist exports omit local descriptions and images.

If `config.json` is corrupted, Wavora renames it to `config.json.invalid` (or
`config.json.invalid.<N>`) and starts with default preferences. This prevents
a malformed configuration from permanently breaking startup.

## Environment variables

For a desktop test, set `WAVORA_SANDBOX` to an **absolute** directory.
The GUI stores its preferences, catalog, artwork cache and VFX state under
that directory and skips default music folder discovery. Relative values
are ignored. The headless `library` and `playlist` commands still open the
default catalog. The variable does not isolate Windows installer registry
changes. Use [a disposable guest](../../platforms/windows/validation.md)
for setup tests.

On Windows, set `OPTICS_GFX_D3D12_WARP` before starting Wavora.
The value applies to the whole Direct3D 12 device, including Chroma Wave.

| Value | Adapter selection |
|---|---|
| `auto` | Wavora default. Try hardware first, then WARP if no compatible hardware adapter is found. |
| `0` | Require compatible hardware. |
| `1` | Force [software rendering with WARP](../how-to/build-windows.md#software-rendering-in-a-vm). |

The [desktop test helper](../how-to/build-windows.md#open-the-player)
defaults to `1` for repeatability. Set `auto` explicitly to reproduce
normal launch behavior. Adapter enumeration errors, driver failures and
allocation failures can still prevent device creation in automatic mode.

The following variables apply to Linux.

| Variable | Description |
|---|---|
| `XDG_CONFIG_HOME` | Overrides the platform configuration directory |
| `XDG_STATE_HOME` | Overrides the platform state directory (VFX crash sentinel) |
| `XDG_DATA_HOME` | Overrides the platform data directory |
| `XDG_CACHE_HOME` | Overrides the platform cache directory (cover thumbnails and compiled `vfx-spirv` cache) |
| `WAVORA_VFX_DIR` | Extra visual pack root with highest priority |
| `XDG_DATA_DIRS` | Additional system visual pack roots |
| `XDG_MUSIC_DIR` | Default user music directory discovered once on first launch (`~/.config/user-dirs.dirs`) |

With `language` set to `system`, Wavora first uses the locale supplied by
Portico. If unavailable, it uses the first nonempty value from `LC_ALL`,
`LC_MESSAGES`, `LANGUAGE` and `LANG`, in that order.

## Adjustment sounds

The volume slider, wheel and arrow keys adjust volume in steps of one
percentage point. Hold an arrow key to repeat. A focused fader handles
arrow keys locally.

Both previews follow the player volume while paused or stopped. Faders
use a distinct tick at neutral (0 dB or 100% stereo width). During playback,
previews require shared PipeWire or PulseAudio output on Linux, or shared
WASAPI output on Windows. Both previews stay silent while muted or
buffering. Buttons, including mute and unmute, are silent.

## Equalizer

`audio_effects.equalizer` stores 15 two-thirds-octave peaking band gains
(`-12.0` to `+12.0` dB) in ascending frequency order from 25 Hz to 16 kHz,
alongside the active `preset` and `preamp_db`.

## Visual effects

`vfx` stores the active GPU VFX pack selection, audio conditioning, render
scale, and per-pack parameters (including the built-in **Chroma Wave**
sliders under `pack_params["__builtin__"]`). See the
[visual reference](visuals.md).
