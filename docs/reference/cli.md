# CLI & Shortcuts Reference

The `wavora` command-line interface accepts startup view/preset flags and
audio file or music directory paths.

## Synopsis

```bash
wavora [OPTIONS] [AUDIO_FILE | MUSIC_DIRECTORY]...
```

## Options

| Flag | Description |
| :--- | :--- |
| `-h`, `--help` | Print usage and exit (when passed as the first argument). |
| `-V`, `--version` | Print `wavora <version>` and exit (when passed as the first argument). |
| `--visuals` | Open the Visual Stage on startup. |
| `--lyrics` | Open the Lyrics view on startup. |
| `--preset=<N>` | Select subject effect preset `N` (wraps modulo 11) and activate its matching bundled visual theme on startup. |

## Positional Arguments

- `AUDIO_FILE`: Path or `file://` URI to an existing audio file. Queued for
  playback on startup.
- `MUSIC_DIRECTORY`: Path or `file://` URI to an existing directory. Scanned
  for supported music files on startup.

## Keyboard Shortcuts

Transport and stage shortcuts active in the Wavora window
(`wavora_ui::runner::shortcut_action`):

| Key | Action |
| :--- | :--- |
| `Space` | Play / pause |
| `Left` | Previous track |
| `Right` | Next track |
| `Up` | Volume up |
| `Down` | Volume down |
| `m` | Toggle mute |
| `f` | Toggle favorite on the current track |
| `[` | Step playback speed down (`2×` → `1.5×` → `1.25×` → `1×` → `0.75×` → `0.5×`) |
| `]` | Step playback speed up (`0.5×` → `0.75×` → `1×` → `1.25×` → `1.5×` → `2×`) |
| `Esc` | Collapse the Visual Stage fine-tune panel, or leave the Visual Stage |

## Examples

Open the Visual Stage directly with effect preset `3`:

```bash
wavora --visuals --preset=3
```

Queue an audio file for playback on startup:

```bash
wavora /path/to/music.flac
```

Scan a music directory on startup:

```bash
wavora ~/Music
```
