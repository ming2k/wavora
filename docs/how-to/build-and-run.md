# How to Build, Install, and Run Wavora

This guide covers Linux tarballs, source builds with statically linked
Portico and Optics, and desktop installation. For Windows, see the
[Windows 11 build guide](build-windows.md).

## Install a Release Tarball

Run `uname -m` to identify your Linux architecture (`x86_64` or `aarch64`).
Download the corresponding `.tar.xz` archive and its matching `.sha256`
file from the [latest release](https://github.com/ming2k/wavora/releases/latest).
For tag `vX.Y.Z`, choose `wavora-vX.Y.Z-x86_64-linux.tar.xz` or
`wavora-vX.Y.Z-aarch64-linux.tar.xz`. Releases with Windows packages
also include `SHA256SUMS` for all available packages. You only need the
matching archive and its `.sha256` file for the commands below.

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

For desktop integration, run the installer from the extracted directory.
It copies the player, both fonts, licenses, icons, desktop entry and AppStream
metadata. Older archives without the script can still run in place with
`./bin/wavora`. Keep `bin/` and `share/` together when moving the player.

```bash
PREFIX="$HOME/.local" scripts/install.sh
```

Ensure the desktop session has `$HOME/.local/bin` on its `PATH`. For a system
installation, use `PREFIX=/usr/local` with write access to that directory.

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

From a clean checkout with the published Git pins in `Cargo.lock`, run

```bash
scripts/build-release.py
```

This command fetches the pinned Optics release with compiled shaders, verifies
its SHA-256 and resolves Portico through Cargo. It builds the required static
libraries once, then runs Cargo with the lockfile frozen. The generated
configuration and native SDKs stay in `.wavora-sdk/` inside this checkout.
The script leaves `.cargo/config.toml` alone. Running `cargo clean` clears
Cargo outputs and keeps the verified SDK cache available offline.

Use `scripts/build-release.py --offline` to rebuild from the cache. For a
disconnected first build, provide `--offline --archive /path/to/optics-VERSION.tar.xz`
and a Cargo cache containing the locked Portico and registry dependencies.
The script checks the cached sources against the archive on each run.
If it reports changed files, move the affected extraction directory aside
and prepare it again from a trusted archive.

To use Git sources with Slang installed, run
`cargo build --workspace --release --locked` directly. To reuse the
prepared SDKs with other Cargo commands, run

```bash
config=$(scripts/build-release.py --prepare-only)
cargo --config "$config" check --frozen -p wavora
```

Check runtime libraries and create the archive in `target/stage/`. The
script uses `CARGO_TARGET_DIR` when set. It checks runtime dependencies and
static Portico and Optics linkage, unpacks the archive and tests the installed executable
against a temporary catalog. Run it from a checkout without local Optics
patches so the release uses the version in `Cargo.lock`.

```bash
scripts/package-release.sh
```

## Install from Source

After the release build, run the same installer from the repository root.
It reads `$CARGO_TARGET_DIR/release/wavora` (default `target/release/wavora`).
Installation is explicit and works offline.

```bash
PREFIX="$HOME/.local" scripts/install.sh
```

If Cargo manages the executable, use the same absolute prefix for both
steps. The second command installs only the contents of `share/`, leaving
Cargo's binary untouched. Repeat it after upgrades to refresh the assets.

```bash
config=$(scripts/build-release.py --prepare-only)
cargo --config "$config" install --path . --frozen --root "$HOME/.local"
PREFIX="$HOME/.local" scripts/install.sh --assets-only
```

Distribution packagers can stage a complete installation under a temporary
root with `DESTDIR="$PWD/pkg" PREFIX=/usr scripts/install.sh`. The player
locates its fonts relative to the executable when moved to the final prefix.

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

The [Linux installer](../../scripts/install.sh) combines the player,
desktop files and shared assets into the following layout.

| Installed Path | Source in Repository | Purpose |
| :--- | :--- | :--- |
| `$PREFIX/bin/wavora` | `target/release/wavora` | Main application binary |
| `$PREFIX/share/licenses/wavora/LICENSE` | `LICENSE` | Wavora license |
| `$PREFIX/share/applications/com.hihusky.wavora.desktop` | `platforms/linux/com.hihusky.wavora.desktop` | Freedesktop launcher entry and supported audio MIME registrations |
| `$PREFIX/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg` | `assets/brand/wavora-bounce.svg` | Scalable application icon |
| `$PREFIX/share/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | `platforms/linux/icons/hicolor/<size>/apps/com.hihusky.wavora.png` | Raster application icons (`16x16`–`512x512`) |
| `$PREFIX/share/metainfo/com.hihusky.wavora.metainfo.xml` | `platforms/linux/com.hihusky.wavora.metainfo.xml` | AppStream metadata |
| `$PREFIX/share/wavora/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf` | `assets/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf` | Offline display typeface (optional when unbundled) |
| `$PREFIX/share/wavora/fonts/noto-sans-sc/NotoSansSC-Variable.ttf` | `assets/fonts/noto-sans-sc/NotoSansSC-Variable.ttf` | Offline Latin + Simplified Chinese typeface (optional when unbundled) |
| `$PREFIX/share/licenses/wavora/{cormorant-garamond,noto-sans-sc}/OFL.txt` | `assets/fonts/{cormorant-garamond,noto-sans-sc}/OFL.txt` | SIL Open Font License notices |
