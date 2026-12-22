# Getting Started with Wavora

This tutorial installs or builds Wavora, scans your first local music
directory, plays a track with pitch-preserving speed control, and opens the
audio-reactive Visual Stage.

## Prerequisites

Wavora runs on Linux under a native Wayland session with Vulkan 1.3 and
GStreamer 1.20+ (plus the PipeWire/ALSA audio sink plugins). X11 is not
supported.

If you are installing a prebuilt tarball from the
[Releases](https://github.com/ming2k/wavora/releases) page, no compiler is
required. If you are building from source, follow
[How to Build, Install, and Run Wavora](../how-to/build-and-run.md) first so
the `wavora` binary is available.

## 1. Launch Wavora with a Music Directory

Pass a local folder containing supported audio files (`.aac`, `.flac`, `.m4a`,
`.mp3`, `.oga`, `.ogg`, or `.wav`):

```bash
wavora ~/Music
```

On first launch, Wavora scans the directory in the background at low CPU and
I/O priority, extracts embedded metadata and album artwork into its local
SQLite catalog (`library.sqlite3`), and watches the folder for live additions,
renames, and deletions.

## 2. Play a Track and Control Playback

Select any track in **Library** to begin playback. While playing:

- Press `Space` to pause or resume.
- Press `Left` or `Right` to step to the previous or next track.
- Press `Up` or `Down` to adjust volume, or `m` to toggle mute.
- Press `f` to toggle Favorite on the current track.
- Press `[` or `]` (or click the speed control in the player bar) to cycle
  pitch-preserving WSOLA playback speed (`0.5×` to `2×`).

## 3. Open the Visual Stage

Click the now-playing card in the player bar (or launch with `wavora --visuals`)
to expand the full-bleed Visual Stage.

- Switch between the 12 bundled visual themes along the bottom theme rail.
  Each theme pairs a subject effect with a tuned ambient light field.
- Open the collapsible fine-tune panel on the theme rail to adjust intensity,
  motion, depth, glow, or ambient light sources for the active theme.
- Press `Esc` once to collapse the fine-tune panel, and `Esc` again to return
  to the library shell.

## 4. Try Synchronized Lyrics

Place a W3C TTML sidecar next to an audio file (for example
`Song.flac.ttml` or `Song.ttml` beside `Song.flac`) and open the **Lyrics**
view (or run `wavora --lyrics`). The repository includes ready-to-play sample
sidecars under `examples/lyrics/`.

## Next Steps

- Read [How to Build, Install, and Run Wavora](../how-to/build-and-run.md) for
  source builds, static Optics linking, and desktop installation.
- Read [How to Organize Music with Playlists](../how-to/playlists.md) to
  create and manage local playlists.
- Read the [CLI & Shortcuts Reference](../reference/cli.md) and
  [Configuration Reference](../reference/configuration.md) for all flags,
  shortcuts, and persisted settings.
- Read [System Architecture](../explanation/system-architecture.md) and
  [Track Identity](../explanation/track-identity.md) to understand how Wavora
  keeps playlists and history intact across file renames and moves.
