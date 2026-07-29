# Development Setup

This page covers building and running Wavora from a source checkout. The
Optics install path follows from which track you want:

- **Development loop** — build Optics once, then iterate with `cargo run`
  without reinstalling or setting environment variables each time. This is
  the default workflow for contributors.
- **Release build** — produce a static binary matching the artifacts in
  [Releases](https://github.com/ming2k/wavora/releases). This path mirrors
  the end-user commands in [README](../../README.md).

For the quick-start commands shown to end users, see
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

Wavora depends on the Optics C libraries (`iris`, `lens`, `flux`). The
Rust `-sys` crates locate them through `pkg-config` at build time. There
are two ways to make the libraries visible.

### System install

Build and install Optics into a system prefix so `pkg-config` finds the
`.pc` files automatically. Use this for a global install, or for release
builds:

```bash
git clone https://github.com/ming2k/optics.git && cd optics
meson setup build --prefix=/usr/local \
    -Ddefault_library=static -Dexamples=false
meson compile -C build && sudo meson install -C build
```

After this step, `pkg-config --libs iris` succeeds without extra
environment variables.

### Development build (no install)

Build Optics without installing it. This is the recommended path for the
development loop, because the local checkout can drive both the Wavora
build and the optics crates themselves:

```bash
git clone https://github.com/ming2k/optics.git && cd optics
meson setup build -Dexamples=false
meson compile -C build
```

The `meson-uninstalled/` directory inside the build tree contains `.pc`
files that reference headers and libraries in place, so `pkg-config`
resolves them without an install step.

## Development Loop

With the development build of Optics in place, a one-time Cargo
configuration makes the loop frictionless: `cargo run` then needs no
environment variables and no `sudo meson install`.

### Cargo configuration

Copy the example config and point `PKG_CONFIG_PATH` at the meson
uninstalled directory:

```bash
cp .cargo/config.toml.example .cargo/config.toml
```

Edit `.cargo/config.toml` and set `PKG_CONFIG_PATH` to the absolute path
of the `meson-uninstalled` directory in your Optics build tree:

```toml
[env]
PKG_CONFIG_PATH = "/path/to/optics/build/meson-uninstalled"
```

`.cargo/config.toml` is gitignored because it holds machine-specific
paths. The example file also contains an optional `[patch]` block that
overrides the optics crates pinned in `Cargo.toml` with the local
checkout; enable it when editing Optics alongside Wavora.

### Committing `Cargo.lock`

The committed `Cargo.lock` must keep a `source =` line on every Optics
package (`flux`, `flux-sys`, `lens`, `lens-sys`, `iris`, `iris-sys`).
Without it, `cargo build --locked` — used by distro packagers, CI, and
any consumer that does not have the local `[patch]` override — cannot
reproduce the git dependencies and fails.

A local `[patch]` override does not remove those lines on its own, but
regenerating the lock while it is active can. Before committing
`Cargo.lock` after touching the patch block, verify the six sources are
present:

```bash
grep -c 'source = "git+https://github.com/ming2k/optics' Cargo.lock
```

This must print `6`. If it prints `0`, regenerate the lock with the
`[patch]` block removed, then commit it.

### Run

```bash
cargo run -- ~/Music
cargo run -- --visuals --preset=0
```

No `--release` is needed for everyday iteration. Add `--release` only
when working on performance-sensitive paths such as the visual stage,
where the optimized build behaves differently.

### Runtime library resolution

`build.rs` relays the rpath that the `iris` safe wrapper crate publishes
through its `links = "iris_rs"` metadata. The rpath points at the meson
build tree, so the dynamic loader finds `libiris`, `liblens`, and
`libflux` without `LD_LIBRARY_PATH` or an install step. This applies only
to dynamic development builds; static release builds are self-contained.

## Release Build

For a static binary matching the shipped artifacts, use the system
install of Optics above together with the static link flag:

```bash
PKG_CONFIG_ALL_STATIC=1 cargo build --release --locked
```

This mirrors the commands in [README](../../README.md).

## Common Errors

### `Package 'iris' not found` / `Package 'lens' not found`

`pkg-config` cannot locate the Optics `.pc` files. Either install Optics
system-wide or set `PKG_CONFIG_PATH` in `.cargo/config.toml` as described
above.

Verify the fix:

```bash
pkg-config --libs iris lens flux
```

### `error while loading shared libraries: libiris.so`

The dev binary cannot find the Optics libraries at runtime. The rpath
from `build.rs` was not applied — usually because Optics was built in a
tree other than the one the `iris` crate reported, or the build tree
moved. Rebuild Wavora from the checkout adjacent to `../optics`:

```bash
cargo build
```

If the checkout lives elsewhere, rebuild Optics where `build.rs` can
discover it, or fall back to the system install path.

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
