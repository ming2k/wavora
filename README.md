# Wavora

**English** | [简体中文](README.zh.md)

[![Checks](https://github.com/ming2k/wavora/actions/workflows/checks.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/checks.yml)
[![Linux](https://github.com/ming2k/wavora/actions/workflows/linux.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/linux.yml)
[![Windows](https://github.com/ming2k/wavora/actions/workflows/windows.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/windows.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Wavora is a local music player for **Linux (Wayland)** and **Windows 11 x64 and ARM64**. It works offline and keeps your library, playlists and listening history on your device.

## Features

- **Visual effects** — Tune Chroma Wave in **Settings → VFX** and watch it respond to the music on the lyrics stage. On Linux, you can also [import custom packs](docs/reference/visuals.md#installing-packs) (`.wvfx` or `.zip`).
- **Audio effects (SFX)** — Choose a preset or adjust individual bands with the [15-band equalizer (EQ)](docs/reference/configuration.md#equalizer). Set preamp gain and stereo width, or enable peak limiting.
- **[Lyrics](docs/reference/lyrics-format.md)** — Read embedded lyrics or matching TTML and LRC files. Follow timed lines and word highlights, or scroll through plain text.
- **Library** — Wavora watches local folders and keeps playlists and listening history intact when you move or rename files. [Import and export playlists](docs/how-to/playlists.md) in M3U8 or JSON.
- **Playback** — Change speed from 0.5× to 2× without changing pitch. Play FLAC, MP3, WAV, AAC, M4A (AAC or ALAC), Ogg Vorbis and Ogg Opus.
- **Desktop controls** — Use Windows media controls or an MPRIS-compatible Linux desktop. On Linux, try `playerctl -p wavora play-pause`. The session bus exposes current track details, the local file URI, cached cover art and [plain-text lyrics](docs/reference/lyrics-format.md#desktop-lyrics-over-mpris). [Supported MPRIS controls and limits](docs/adr/0019-mpris.md)

## Downloads

Choose a version on [GitHub Releases](https://github.com/ming2k/wavora/releases).
Linux and Windows packages share one release tag, `vX.Y.Z`.
Older releases may omit Windows ARM64 or offer only Linux archives.

| Platform | File | Use |
|---|---|---|
| Linux x86-64 | `wavora-vX.Y.Z-x86_64-linux.tar.xz` | Extract and run or install |
| Linux ARM64 | `wavora-vX.Y.Z-aarch64-linux.tar.xz` | Extract and run or install |
| Windows 11 x64 | `Wavora-X.Y.Z-x64-Setup.exe` | Install for the current user |
| Windows 11 x64 | `Wavora-X.Y.Z-x64-Portable.zip` | Run from an extracted folder |
| Windows 11 ARM64 | `Wavora-X.Y.Z-arm64-Setup.exe` | Install for the current user |
| Windows 11 ARM64 | `Wavora-X.Y.Z-arm64-Portable.zip` | Run from an extracted folder |

`SHA256SUMS` covers all six packages. Each Linux archive also has its own
`.sha256` file. Windows packages are **unsigned by default**.

### Linux

Run `uname -m` to identify your architecture. [Verify and extract the archive](docs/how-to/build-and-run.md#install-a-release-tarball).
Run `./bin/wavora` in the extracted directory. To scan a music folder on
startup, pass its path as an argument.

```bash
./bin/wavora ~/Music
```

If the extracted directory contains `scripts/install.sh`, run
`PREFIX="$HOME/.local" scripts/install.sh` to install the player, fonts and
desktop entry. To [build from source](docs/how-to/build-and-run.md#build-wavora)
without Slang, use `scripts/build-release.py` to fetch and verify the bundled shaders.

Wavora includes Noto Sans SC and Cormorant Garamond. In Settings → Interface →
Typography, choose installed fonts or import a TTF, OTF or TTC file. Other
scripts and emoji may require system fonts.
See the [runtime requirements](docs/how-to/build-and-run.md#install-a-release-tarball).

### Windows 11 x64 and ARM64

[Verify your download](docs/how-to/build-windows.md#download-and-run) before
running Setup or extracting the entire ZIP and opening `Wavora\bin\wavora.exe`.
Keep the runtime DLLs, plugins and fonts together. The player executable
depends on them and is never a separate download.

Wavora draws its own title bar and renders the interface with Direct3D 12.
With Optics 0.0.143, Wavora also renders Chroma Wave and tries
[software rendering with WARP](docs/how-to/build-windows.md#software-rendering-in-a-vm)
when no compatible hardware adapter is available. See the
[version comparison](docs/how-to/build-windows.md#choose-the-source-set)
if you use Wavora 0.0.32.

[Documentation](docs/index.md) · [Project governance](docs/governance.md)

## License

[MIT](LICENSE)
