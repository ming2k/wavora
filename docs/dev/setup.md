# Development Setup

This page covers the development build workflow. For the
quick-start commands shown to end users, see
[README](../../README.md).

## Prerequisites

| Dependency | Minimum version |
|------------|-----------------|
| Rust | 1.92 |
| meson | any recent release |
| Vulkan | 1.3 |
| Wayland | development headers |
| GStreamer | 1.20 |
| pkg-config | any |

## Optics Graphics Stack

Wavora depends on the Optics C libraries (`iris`, `lens`, `flux`).
The Rust `-sys` crates locate them through `pkg-config` at build
time. There are two ways to make the libraries visible.

### System install

Build and install Optics into a system prefix so `pkg-config`
finds the `.pc` files automatically:

```bash
git clone https://github.com/ming2k/optics.git && cd optics
meson setup build --prefix=/usr/local \
    -Ddefault_library=static -Dexamples=false
meson compile -C build && sudo meson install -C build
```

After this step, `pkg-config --libs iris` succeeds without extra
environment variables.

### Development build (no install)

Build Optics without installing it. Point `PKG_CONFIG_PATH` at
the meson uninstalled `.pc` directory so `pkg-config` can still
resolve the libraries:

```bash
git clone https://github.com/ming2k/optics.git && cd optics
meson setup build -Dexamples=false
meson compile -C build
```

Then set the environment variable when building Wavora:

```bash
PKG_CONFIG_PATH=../optics/build/meson-uninstalled cargo build --release
```

The `meson-uninstalled/` directory contains `.pc` files that
reference headers and libraries inside the build tree directly.

To avoid repeating the variable on every invocation, export it in
the shell session:

```bash
export PKG_CONFIG_PATH="/path/to/optics/build/meson-uninstalled${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
```

## Building Wavora

With Optics visible to `pkg-config`, build and run:

```bash
cargo build --release
cargo run --release -- ~/Music
```

## Common Errors

### `Package 'iris' not found` / `Package 'lens' not found`

`pkg-config` cannot locate the Optics `.pc` files. Either install
Optics system-wide or set `PKG_CONFIG_PATH` as described above.

Verify the fix:

```bash
pkg-config --libs iris lens flux
```

### Stale build tree after Optics update

After pulling new Optics commits, recompile the build tree:

```bash
cd ../optics && meson compile -C build
```

If the meson configuration changed, reconfigure first:

```bash
meson setup build --reconfigure -Dexamples=false
meson compile -C build
```
