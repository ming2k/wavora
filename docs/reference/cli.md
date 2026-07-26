# CLI Reference

The `wavora` command-line interface accepts flags to open specific
views, configure visual effects, and accepts file or directory paths to
queue audio or scan for music.

## Synopsis

```bash
wavora [OPTIONS] [AUDIO_FILE | MUSIC_DIRECTORY]...
```

## Options

| Flag | Description |
|---|---|
| `-h`, `--help` | Show this help. |
| `-V`, `--version` | Show the version. |
| `--visuals` | Opens Visuals view on startup. |
| `--library` | Opens Library view on startup. |
| `--playlists` | Opens Playlists view on startup. |
| `--lyrics` | Opens Lyrics view on startup. |
| `--preset=<N>` | Selects subject effect preset (wraps modulo 11). |

## Positional Arguments

- `AUDIO_FILE`: Path or `file://` URI to an audio file. Must exist on
  disk. Queued for playback.
- `MUSIC_DIRECTORY`: Path or `file://` URI to a directory. Must exist
  on disk. Scanned for music.

## Examples

Open the visuals view directly:

```bash
wavora --visuals
```

Queue an audio file for playback on startup:

```bash
wavora /path/to/music.flac
```

Scan a directory for music and select a visual preset:

```bash
wavora --preset=4 ~/Music
```
