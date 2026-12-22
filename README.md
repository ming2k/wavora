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

Requires Rust ≥ 1.92, GCC 15+ (or Clang 19+), Meson ≥ 1.8, Ninja, libclang, glslang, Vulkan 1.3, Wayland, and GStreamer 1.20+.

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
