# Wavora

**English** | [简体中文](README-zh.md)

[![CI](https://github.com/ming2k/wavora/actions/workflows/ci.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/ci.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Wavora is a local-only music player for **Linux** with native **Wayland** support. It works offline and keeps your library, playlists and listening history on your device.

## Features

- **Extensible visual effects (VFX)** — Visuals respond to the music’s frequency spectrum and loudness in real time. Tune the built-in Chroma Wave effect or [import custom packs](docs/reference/visuals.md#installing-packs) (`.wvfx` or `.zip`) in **Settings → VFX**.
- **Audio effects (SFX)** — Choose a preset or adjust individual bands with the [15-band equalizer (EQ)](docs/reference/configuration.md#equalizer). Set preamp gain and stereo width, or enable peak limiting.
- **Synchronized lyrics** — Follow syllable-by-syllable highlighting, backing vocals and translations from [TTML files](docs/reference/lyrics-format.md).
- **Library** — Wavora watches local folders and keeps playlists and listening history intact when you move or rename files. [Import and export playlists](docs/how-to/playlists.md) in M3U8 or JSON.
- **Playback** — Change speed from 0.5× to 2× without changing pitch. Play FLAC, MP3, WAV, AAC, M4A (AAC or ALAC), Ogg Vorbis and Ogg Opus.

## Download and run

Run `uname -m` and choose the matching Linux archive (`x86_64` or `aarch64`) from the [release assets](https://github.com/ming2k/wavora/releases/latest). Extract it and run `./bin/wavora` from the extracted directory. To scan a music folder on startup, pass its path as an argument.

```bash
./bin/wavora ~/Music
```

Wavora uses system fonts for the interface and lyrics. If Chinese text
appears as boxes, install a font such as Noto Sans CJK SC.
See the [runtime requirements](docs/how-to/build-and-run.md#install-a-release-tarball).

[Documentation](docs/index.md) · [Project governance](docs/governance.md)

## License

[MIT](LICENSE)
