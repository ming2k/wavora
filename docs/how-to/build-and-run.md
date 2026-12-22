# How to Build, Install, and Run Wavora

This guide covers installing a prebuilt release tarball, building Wavora from
source with statically linked Optics libraries, and verifying the desktop
install layout.

## Install a Release Tarball

Download the latest archive from the
[Releases](https://github.com/ming2k/wavora/releases) page. Release tarballs
statically link the Optics graphics libraries; system Vulkan 1.3, Wayland, and
GStreamer 1.20+ runtime libraries are still required.

Unpack the tarball and run the install commands from inside the extracted
directory:

```bash
PREFIX=${PREFIX:-$HOME/.local}
install -Dm755 bin/wavora "$PREFIX/bin/wavora"
install -Dm644 share/applications/io.github.ming2k.Wavora.desktop \
    "$PREFIX/share/applications/io.github.ming2k.Wavora.desktop"
install -Dm644 share/icons/hicolor/scalable/apps/io.github.ming2k.Wavora.svg \
    "$PREFIX/share/icons/hicolor/scalable/apps/io.github.ming2k.Wavora.svg"
install -Dm644 share/metainfo/io.github.ming2k.Wavora.metainfo.xml \
    "$PREFIX/share/metainfo/io.github.ming2k.Wavora.metainfo.xml"
```

For a system-wide installation, override `PREFIX` (for example
`PREFIX=/usr/local sudo -E`).

## Build from Source

### Prerequisites

| Dependency | Requirement |
| :--- | :--- |
| Rust | 1.92 or later (Edition 2024) |
| C/C++ compiler | GCC 15+ (required by Optics `--embed-dir` build) |
| Meson & Ninja | Meson 1.8.0 or later |
| `pkg-config` | Required to locate Optics and system libraries |
| Graphics & windowing | Vulkan 1.3 (`libvulkan`, `glslang-tools`), Wayland (`libwayland`, `wayland-protocols`, `libxkbcommon`) |
| Text & fonts | `fontconfig`, `freetype2`, `harfbuzz`, `fribidi` |
| Audio output | GStreamer 1.20+ (`gstreamer-1.0`, `gstreamer-plugins-base`, `gstreamer-plugins-good`, `gstreamer-pipewire`) |
| System | `libpipewire-0.3`, `libsystemd` |

### Build Wavora

Cargo automatically fetches the pinned Optics release tag from `Cargo.toml`
and builds its native static archives via Meson (`features = ["static"]`). A
separate system installation of Optics is not required.

Build the locked release binary:

```bash
cargo build --workspace --release --locked
```

Confirm that no Optics shared library is required at runtime:

```bash
ldd target/release/wavora | grep -E 'liboptics_.*\.so' || echo "OK: statically linked"
```

## Run Wavora

```bash
# Scan a directory on startup
target/release/wavora ~/Music

# Open directly into the Visual Stage
target/release/wavora --visuals

# Queue one or more audio files
target/release/wavora /path/to/track.flac
```

See the [CLI Reference](../reference/cli.md) for every flag and headless
command.

## Install Manifest

The files below make up a complete desktop installation and match the source
paths under `packaging/`:

| Installed Path | Source in Repository | Purpose |
| :--- | :--- | :--- |
| `$PREFIX/bin/wavora` | `target/release/wavora` | Main application binary |
| `$PREFIX/share/applications/io.github.ming2k.Wavora.desktop` | `packaging/io.github.ming2k.Wavora.desktop` | Freedesktop launcher entry and supported audio MIME registrations |
| `$PREFIX/share/icons/hicolor/scalable/apps/io.github.ming2k.Wavora.svg` | `packaging/io.github.ming2k.Wavora.svg` | Scalable application icon |
| `$PREFIX/share/metainfo/io.github.ming2k.Wavora.metainfo.xml` | `packaging/io.github.ming2k.Wavora.metainfo.xml` | AppStream metadata |
