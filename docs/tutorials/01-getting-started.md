# Getting Started with Wavora

This tutorial installs or builds Wavora, scans your first local music
directory, plays a track with pitch-preserving speed control, and opens the
audio-reactive Visual Stage.

This walkthrough uses Linux. For Windows 11, start with
[Build and test Wavora on Windows 11](../how-to/build-windows.md).

## Prerequisites

Wavora runs on Linux under a native Wayland session with libopus, Vulkan 1.3 and
GStreamer 1.20+ (plus the PipeWire/ALSA audio sink plugins). X11 is not
supported.

If you are installing a prebuilt tarball from the
[Releases](https://github.com/ming2k/wavora/releases) page, no compiler is
required. If you are building from source, follow
[How to Build, Install, and Run Wavora](../how-to/build-and-run.md) first so
the `wavora` binary is available.

## 1. Launch Wavora with a Music Directory

Pass a local folder containing supported audio files (`.aac`, `.flac`, `.m4a`,
`.mp3`, `.oga`, `.ogg`, `.opus`, or `.wav`):

```bash
wavora ~/Music
```

On first launch, Wavora scans the directory in the background at low CPU and
I/O priority, extracts embedded metadata into its local SQLite catalog
(`library.sqlite3`), caches 384 px content-addressed album artwork thumbnails
under `$XDG_CACHE_HOME/wavora/artwork/`, and watches the folder for live
additions, renames, and deletions.

## 2. Play a Track and Control Playback

Choose **Songs** in the top navigation and double-click a track to play it.
Right-click a song and choose **Add to favorites**. When **Favorites** is
empty, select **Browse songs** to return to Songs with your search intact.
In **Albums**, press `Ctrl+F` to search by album title or artist, including
artists credited on individual tracks of a compilation. Press `Esc` in
the search box to clear the filter. The album search is independent of Songs.
In **Favorites**, `Ctrl+F` searches favorites when the list has songs.
Elsewhere, including an empty Favorites page, it searches Songs.
`Ctrl+K` always searches Songs.
Press `Ctrl+O` to add files.
Open **Settings → SFX**
to compare the source and output sample rates. The output describes the
GStreamer sink. Your system mixer may process the signal further.

While playing:

- Press `Space` to pause or resume.
- Press `Left` or `Right` to step to the previous or next track.
- Press `Up` or `Down` to adjust volume, or `m` to toggle mute.
- Press `f` to toggle Favorite on the current track.
- Press `[` or `]` (or click the speed control in the player bar) to cycle
  playback speed (`0.5×` to `2×`, defaulting to pitch-preserving phase-vocoder
  `Music` mode; `Speech` WSOLA and `Tape` varispeed modes are selectable in
  **Settings → SFX**).

## 3. Open the Visual Stage

Click the **Lyrics** button in the player bar
or launch with `wavora --visuals` / `wavora --lyrics` to expand the full-bleed
Visual Stage. (Clicking the now-playing card in the player bar opens the
floating **Track Info** popover.)

- Wavora ships with the built-in **Chroma Wave** GPU shader.
- Open **Settings → VFX** to preview, select, and tune external GPU VFX packs
  or adjust render scale and audio conditioning.
- Press `F11` to toggle fullscreen. Press `Esc` to leave fullscreen or close
  the stage.

## 4. Try Synchronized Lyrics

Open a song with [embedded lyrics](../reference/lyrics-format.md) or place
`Song.flac.ttml` or `Song.lrc` beside `Song.flac`. Open the **Lyrics**
view (or run `wavora --lyrics`). From the repository root, try the instrumental demo with
timed English and Chinese captions.

```bash
wavora --lyrics examples/lyrics/Coastline.flac
```

## Next Steps

- Read [How to Build, Install, and Run Wavora](../how-to/build-and-run.md) for
  source builds, static Optics linking, and desktop installation.
- Read [How to Organize Music with Playlists](../how-to/playlists.md) to
  create and manage local playlists.
- Read the [CLI Reference](../reference/cli.md) and
  [Configuration Reference](../reference/configuration.md) for all flags,
  headless commands, and persisted settings.
- Read [System Architecture](../explanation/system-architecture.md) and
  [Track Identity](../explanation/track-identity.md) to understand how Wavora
  keeps playlists and history intact across file renames and moves.
