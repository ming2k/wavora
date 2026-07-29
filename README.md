# Wavora

**English** | [简体中文](README-zh.md)

[![CI](https://github.com/ming2k/wavora/actions/workflows/ci.yml/badge.svg)](https://github.com/ming2k/wavora/actions/workflows/ci.yml)
[![Release](https://github.com/ming2k/wavora/actions/workflows/release.yml/badge.svg)](https://github.com/ming2k/wavora/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A local-first, visually immersive music player. Native Wayland + Vulkan UI
rendered through the [Optics](https://github.com/ming2k/optics) graphics
stack, with on-device audio decoding and an audio-reactive visual stage.

## Demo

<!-- 视频通过 GitHub issue 评论框上传，得到 user-attachments 链接，单独成行即可自动嵌入 -->
https://github.com/user-attachments/assets/ef64b155-e253-45b8-aa9d-d9e8a723a622

## Download

Prebuilt binaries are on the [Releases](https://github.com/ming2k/wavora/releases) page.
Each tarball statically links Optics and ships the binary, desktop entry,
icon, and AppStream metadata. To install one (unpack and run inside the
extracted directory):

```bash
# Extract the tarball, then from inside it:
PREFIX=${PREFIX:-$HOME/.local}
install -Dm755 bin/wavora "$PREFIX/bin/wavora"
install -Dm644 share/applications/io.github.ming2k.Wavora.desktop \
    "$PREFIX/share/applications/io.github.ming2k.Wavora.desktop"
install -Dm644 share/icons/hicolor/scalable/apps/io.github.ming2k.Wavora.svg \
    "$PREFIX/share/icons/hicolor/scalable/apps/io.github.ming2k.Wavora.svg"
install -Dm644 share/metainfo/io.github.ming2k.Wavora.metainfo.xml \
    "$PREFIX/share/metainfo/io.github.ming2k.Wavora.metainfo.xml"
```

Override `PREFIX` for a system install (e.g. `PREFIX=/usr/local sudo -E`).
System Vulkan/Wayland/GStreamer 1.20+ are still required at runtime.

## Build

Requires Rust ≥ 1.92, meson, Vulkan 1.3, Wayland, and GStreamer 1.20+.

```bash
# 1. Build and install Optics (one-time)
git clone https://github.com/ming2k/optics.git && cd optics
meson setup build --prefix=/usr/local -Ddefault_library=static -Dexamples=false
meson compile -C build && sudo meson install -C build

# 2. Build Wavora
cd .. && git clone https://github.com/ming2k/wavora.git && cd wavora
PKG_CONFIG_ALL_STATIC=1 cargo build --release
```

Contributors building from a source checkout: see
[Development Setup](docs/dev/setup.md) for the `cargo run` iteration
workflow.

## Run

```bash
cargo run --release -- ~/Music
cargo run --release -- --visuals --preset=0
```

See the [CLI Reference](docs/reference/cli.md) for all flags and arguments.

## Documentation

[Full documentation](docs/index.md) covers architecture, configuration,
visuals, lyrics, and track identity.

## License

[MIT](LICENSE)
