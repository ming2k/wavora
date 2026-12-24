# Wavora

**English** | [简体中文](README-zh.md)

[![CI](https://github.com/ming2k/wavora/actions/workflows/ci.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/ci.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A local-first, visually immersive music player. Native Wayland + Vulkan UI
rendered through the [Optics](https://github.com/ming2k/optics) graphics
stack, with on-device audio decoding and an audio-reactive visual stage.

Scripts and AI agents can [query the local library and create playlists](docs/how-to/playlists.md#creating-playlists-with-an-agent) with `wavora playlist import --stdin`.

## Demo

<!-- Uploaded via GitHub issue comment to obtain a user-attachments URL; placed on its own line for automatic video embedding -->
https://github.com/user-attachments/assets/ef64b155-e253-45b8-aa9d-d9e8a723a622

## Download

[Download the Linux x86-64 executable](https://github.com/ming2k/wavora/releases/latest/download/wavora-x86_64-linux)
and its [SHA-256 checksum](https://github.com/ming2k/wavora/releases/latest/download/wavora-x86_64-linux.sha256).
Run these commands in the download directory.

```bash
sha256sum -c wavora-x86_64-linux.sha256
chmod +x wavora-x86_64-linux
./wavora-x86_64-linux
```

For desktop integration, download the tarball from [Releases](https://github.com/ming2k/wavora/releases).
Each tarball statically links Optics and ships the binary, desktop entry,
icon, and AppStream metadata. To install one (unpack and run inside the
extracted directory):

```bash
# Extract the tarball, then from inside it:
PREFIX=${PREFIX:-$HOME/.local}
install -Dm755 bin/wavora "$PREFIX/bin/wavora"
install -Dm644 share/applications/com.hihusky.wavora.desktop \
    "$PREFIX/share/applications/com.hihusky.wavora.desktop"
install -Dm644 share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg \
    "$PREFIX/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg"
for size in 16 24 32 48 64 128 256; do
    install -Dm644 "share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png" \
        "$PREFIX/share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png"
done
install -Dm644 share/metainfo/com.hihusky.wavora.metainfo.xml \
    "$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml"
```

Override `PREFIX` for a system install (e.g. `PREFIX=/usr/local sudo -E`).
System libopus/Vulkan/Wayland/GStreamer 1.20+ are still required at runtime.

## Build

Requires Rust ≥ 1.92, GCC 15+ (or Clang 19+), Meson ≥ 1.8, Ninja, libclang, Slang (`slangc`), Vulkan 1.3, Wayland, libopus, and GStreamer 1.20+.

```bash
git clone https://github.com/ming2k/wavora.git
cd wavora
cargo build --release --locked
```

Contributors building from a source checkout: see
[Development Setup](docs/dev/setup.md) for the `cargo run` iteration
workflow.

## Run

```bash
cargo run --release -- ~/Music
cargo run --release -- --visuals
```

See the [CLI Reference](docs/reference/cli.md) for all flags and arguments.

## Documentation

[Full documentation](docs/index.md) covers architecture, configuration,
visuals, lyrics, and track identity.

## License

[MIT](LICENSE)
