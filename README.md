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
Each tarball statically links Optics and ships an `install.sh`.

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

## Run

```bash
cargo run --release -- ~/Music
cargo run --release -- --visuals --preset=0
```

Flags: `--visuals` `--library` `--playlists` `--lyrics` `--preset=0..10`

## Documentation

[Full documentation](docs/index.md) covers architecture, configuration,
visual reference, and track identity.

## License

[MIT](LICENSE)
