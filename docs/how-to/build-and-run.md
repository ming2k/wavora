# How to Build, Install, and Run Wavora

This guide covers installing a prebuilt release tarball, building Wavora from
source with statically linked Optics libraries, and verifying the desktop
install layout.

## Install a Release Tarball

Run `uname -m` to identify your Linux architecture (`x86_64` or `aarch64`).
Download the corresponding `.tar.gz` archive and its matching `.sha256`
file from the [latest release](https://github.com/ming2k/wavora/releases/latest).
The archive includes statically linked Optics. The system must provide
libopus, Vulkan 1.3, Wayland and GStreamer 1.20+ with an audio sink.

The interface and lyrics rely on system font coverage. If Chinese lyrics
render as boxes, run `fc-list :lang=zh family`. An empty result means
Fontconfig cannot find a Chinese font. Install a family such as Noto Sans
CJK SC (`fonts-noto-cjk` on Ubuntu) and restart Wavora.

For Compose key sequences, install your distribution's XKB Compose tables.
If startup logs `XKB-679`, check for the locale data under
`/usr/share/X11/locale/` or configure `XCOMPOSEFILE` for your locale.

Run these commands in a directory containing only this release. The executable
retains its permissions when extracted. Run `./bin/wavora` from the extracted
directory to start the player without installing it.

```bash
arch=$(uname -m)
sha256sum -c wavora-v*-"$arch"-linux.tar.gz.sha256 &&
  tar -xzf wavora-v*-"$arch"-linux.tar.gz &&
  cd wavora-v*-"$arch"-linux
```

For desktop integration, run the following from the extracted directory.

```bash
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
install -Dm644 LICENSE "$PREFIX/share/licenses/wavora/LICENSE"
install -Dm644 share/licenses/wavora/cormorant-garamond/OFL.txt \
    "$PREFIX/share/licenses/wavora/cormorant-garamond/OFL.txt"
```

Ensure `$PREFIX/bin` is on the desktop session's `PATH` so the launcher
can find Wavora. For a system-wide installation, set `PREFIX=/usr/local`
before running the block with write access to that directory.

## Build from Source

### Prerequisites

| Dependency | Requirement |
| :--- | :--- |
| Rust | 1.92 or later (Edition 2024) |
| C/C++ compiler | GCC 15+ or Clang 19+ (required by Optics `--embed-dir` build) |
| `libclang` | Required by `bindgen` for Optics FFI generation |
| Meson & Ninja | Meson 1.8.0 or later |
| `pkg-config` | Required to locate Optics and system libraries |
| Optics shaders | Python 3.11+, curl, xz and sha256sum for the release archive, or `slangc` to compile shaders from Git |
| Graphics & windowing | Vulkan 1.3 (`libvulkan`), Wayland (`libwayland`, `wayland-protocols`, `libxkbcommon`) |
| Text & fonts | `fontconfig`, `freetype2`, `harfbuzz`, `fribidi` |
| Opus decoding | libopus development files (`libopus-dev` on Ubuntu) |
| Audio output | GStreamer 1.20+ (`gstreamer-1.0`, `gstreamer-plugins-base`, `gstreamer-plugins-good`, `gstreamer-pipewire`) |
| System | `libpipewire-0.3`, `libsystemd` |

### Build Wavora

Cargo fetches the pinned Optics Rust bindings from Git. Meson builds the
native libraries and Wavora links them statically. To build without Slang,
run the following from the Wavora project root. Choose a new directory for
the Optics source archive. The script verifies its SHA-256 before extraction.

```bash
mkdir -p target
scripts/fetch-optics.sh target/optics
export OPTICS_SOURCE_DIR="$PWD/target/optics"
cargo build --workspace --release --locked
```

Reuse that directory for subsequent builds of the same Optics version.
After a version change, fetch the new archive into a fresh directory.
If you already have `slangc` on PATH, leave `OPTICS_SOURCE_DIR` unset to
compile the built-in shaders directly from the pinned Git checkout.

Check runtime libraries and create the archive in `target/stage/`. The
script uses `CARGO_TARGET_DIR` when set. It checks runtime dependencies and
static Optics linkage, unpacks the archive and tests the installed executable
against a temporary catalog. Run it from a checkout without local Optics
patches so the release uses the version in `Cargo.lock`.

```bash
scripts/package-release.sh
```

## Run Wavora

```bash
# Scan a directory on startup
target/release/wavora ~/Music

# Open directly into the Visual Stage
target/release/wavora --visuals

# Start playback with an audio file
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
| `$PREFIX/share/applications/com.hihusky.wavora.desktop` | `packaging/com.hihusky.wavora.desktop` | Freedesktop launcher entry and supported audio MIME registrations |
| `$PREFIX/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg` | `packaging/com.hihusky.wavora.svg` | Scalable application icon |
| `$PREFIX/share/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | `packaging/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | Raster application icons (`16x16`–`256x256`) |
| `$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml` | `packaging/com.hihusky.wavora.metainfo.xml` | AppStream metadata |
