# How to Build, Install, and Run Wavora

This guide covers installing a prebuilt release tarball, building Wavora from
source with statically linked Portico and Optics libraries, and verifying the desktop
install layout.

## Install a Release Tarball

Run `uname -m` to identify your Linux architecture (`x86_64` or `aarch64`).
Download the corresponding `.tar.xz` archive and its matching `.sha256`
file from the [latest release](https://github.com/ming2k/wavora/releases/latest).
The archive includes statically linked Portico and Optics and sidecar read-only font assets.
The system must provide libopus, Vulkan 1.3, Wayland and GStreamer 1.20+ with
an audio sink.

The default interface and lyrics include Latin and Simplified Chinese coverage
from `share/wavora/fonts/`. Under Settings → Interface → Typography, choose an
installed system face (searchable by display name or PostScript name) or import
a local TTF, OTF or TTC file. Imports stay in the application data directory
under `fonts/`. Removing a collection deletes its managed copy and resets all
roles using that file. Resetting typography alone keeps imports. Custom fonts
fall back through bundled Noto Sans SC before host system fonts across both
native UI and VFX lyrics. Distribution packagers may override or unbundle the
font directory via `WAVORA_FONTS_DIR` or by omitting `share/wavora/fonts/` to
rely on system fonts. See [ADR-0018](../adr/0018-typography.md) and
[ADR-0023](../adr/0023-external-font-assets-and-ordered-fallback-lifecycle.md).

For Compose key sequences, install your distribution's XKB Compose tables.
If startup logs `XKB-679`, check for the locale data under
`/usr/share/X11/locale/` or configure `XCOMPOSEFILE` for your locale.

Run these commands in a directory containing only this release. The executable
retains its permissions when extracted. Run `./bin/wavora` from the extracted
directory to start the player without installing it.

```bash
arch=$(uname -m)
sha256sum -c wavora-v*-"$arch"-linux.tar.xz.sha256 &&
  tar -xJf wavora-v*-"$arch"-linux.tar.xz &&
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
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png" \
        "$PREFIX/share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png"
done
install -Dm644 share/metainfo/com.hihusky.wavora.metainfo.xml \
    "$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml"
install -Dm644 share/wavora/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf \
    "$PREFIX/share/wavora/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf"
install -Dm644 share/wavora/fonts/noto-sans-sc/NotoSansSC-Variable.ttf \
    "$PREFIX/share/wavora/fonts/noto-sans-sc/NotoSansSC-Variable.ttf"
install -Dm644 LICENSE "$PREFIX/share/licenses/wavora/LICENSE"
install -Dm644 share/licenses/wavora/cormorant-garamond/OFL.txt \
    "$PREFIX/share/licenses/wavora/cormorant-garamond/OFL.txt"
install -Dm644 share/licenses/wavora/noto-sans-sc/OFL.txt \
    "$PREFIX/share/licenses/wavora/noto-sans-sc/OFL.txt"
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
| Optics shaders | Python 3.11+, curl, tar and xz for the release archive, or `slangc` to compile shaders from Git |
| Graphics & windowing | Vulkan 1.3 (`libvulkan`), Wayland (`libwayland`, `wayland-protocols`, `libxkbcommon`) |
| Text & fonts | `fontconfig`, `freetype2`, `harfbuzz`, `fribidi` |
| Opus decoding | libopus development files (`libopus-dev` on Ubuntu) |
| Audio output | GStreamer 1.20+ (`gstreamer-1.0`, `gstreamer-plugins-base`, `gstreamer-plugins-good`, `gstreamer-pipewire`) |
| System | `libpipewire-0.3`, `libsystemd` |

### Build Wavora

Use a clean checkout without a local Cargo patch. The archive supplies
both the Rust packages and the native libraries with bundled shaders.
Cargo keeps the pinned Git identities in `Cargo.lock`. The following
commands set up that source for every Cargo command in this checkout.

```bash
set -eu
scripts/fetch-optics.py ../wavora-optics
ln -s "$PWD/../wavora-optics/source.toml" .cargo/config.toml
cargo fetch --locked
cargo build --workspace --release --frozen
```

The script checks the SHA-256 pinned in `Cargo.toml` before extracting into
a new directory. To use a local archive, pass `--archive FILE` to the script.
With all registry crates staged, skip `cargo fetch` and build offline.
Leave `OPTICS_SOURCE_DIR` and `OPTICS_BUILD_DIR` unset. Cargo reads the
Rust crates directly from the archive and Meson finds the same source tree.

The archive includes Cargo checksums and each crate names its own workspace.
You can also extract it inside the application directory in a sandbox.
On an upgrade, move the old extraction aside and run the fetch script
again at the same location. To use Git and Slang instead, remove only
the symlink created above. Leave the local development patch in place
in linked worktrees.

Check runtime libraries and create the archive in `target/stage/`. The
script uses `CARGO_TARGET_DIR` when set. It checks runtime dependencies and
static Portico and Optics linkage, unpacks the archive and tests the installed executable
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
| `$PREFIX/share/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | `packaging/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | Raster application icons (`16x16`–`512x512`) |
| `$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml` | `packaging/com.hihusky.wavora.metainfo.xml` | AppStream metadata |
| `$PREFIX/share/wavora/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf` | `assets/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf` | Offline display typeface (optional when unbundled) |
| `$PREFIX/share/wavora/fonts/noto-sans-sc/NotoSansSC-Variable.ttf` | `assets/fonts/noto-sans-sc/NotoSansSC-Variable.ttf` | Offline Latin + Simplified Chinese typeface (optional when unbundled) |
| `$PREFIX/share/licenses/wavora/{cormorant-garamond,noto-sans-sc}/OFL.txt` | `assets/fonts/{cormorant-garamond,noto-sans-sc}/OFL.txt` | SIL Open Font License notices |
