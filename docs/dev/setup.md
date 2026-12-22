# Development Setup

This page covers building, testing, and iterating on Wavora from a source
checkout. For end-user release installation and static source builds, see
[How to Build, Install, and Run Wavora](../how-to/build-and-run.md).

## Prerequisites

| Dependency | Minimum / Requirement |
| :--- | :--- |
| Rust | 1.92+ (Edition 2024), `rustfmt`, `clippy` |
| `cargo-nextest` | Standard workspace test runner (`cargo install cargo-nextest --locked`) |
| GCC | GCC 15+ (`CC=gcc-15` for Optics `--embed-dir`) |
| Meson & Ninja | Meson 1.8.0+ |
| `pkg-config` | Required by Optics `-sys` crates |
| Graphics & Wayland | Vulkan 1.3 (`libvulkan-dev`, `glslang-tools`), `libwayland-dev`, `wayland-protocols`, `libxkbcommon-dev` |
| Fonts | `fontconfig`, `freetype2`, `harfbuzz`, `fribidi` dev packages |
| Audio & System | GStreamer 1.20+ (`base`, `good`, `pipewire`), `libpipewire-0.3-dev`, `libsystemd-dev` |

Enable the repository's pre-commit hook once per clone so sync guards and
local-patch lockfile protection run automatically:

```bash
git config core.hooksPath .githooks
```

## Optics Graphics Stack

Wavora declares four safe Optics wrappers in `Cargo.toml` (`optics-app`,
`optics-gfx`, `optics-ui`, `optics-window`) pinned to one immutable release
tag with `features = ["static"]`. Together with their `-sys` crates and
`optics-build`, `Cargo.lock` resolves 9 Optics packages at that release
(enforced by `tests/optics_pin.rs`; see
[ADR-0005](../adr/0005-optics-presentation-adoption-contract.md)).

### Canonical Static Build (Primary Worktree)

Build and install the exact Optics tag pinned in `Cargo.toml`:

```bash
OPTICS_TAG=$(grep -oP 'https://github\.com/ming2k/optics",\s*tag\s*=\s*"\K[^"]+' Cargo.toml | head -1)
git clone --depth 1 --branch "$OPTICS_TAG" https://github.com/ming2k/optics.git /tmp/optics
CC=gcc-15 meson setup /tmp/optics/build /tmp/optics \
    --prefix=/usr/local \
    --libdir=lib \
    -Ddefault_library=static \
    -Dexamples=false \
    -Dtests=false
meson compile -C /tmp/optics/build
sudo meson install -C /tmp/optics/build
```

Then build and test Wavora:

```bash
OPTICS_STATIC=1 cargo nextest run --locked --workspace
OPTICS_STATIC=1 cargo build --workspace --release --locked
```

### Dynamic Iteration Against a Sibling Optics Checkout

If you are iterating on Optics alongside Wavora, use a dedicated linked
worktree with `.cargo/optics-local.toml` (`OPTICS_DYNAMIC=1`) so `main` keeps
the canonical `Cargo.lock`. See [Local Optics Worktree](local-worktree.md).

In dynamic development builds, `crates/wavora-ui/build.rs` and
`crates/wavora-visuals/build.rs` relay the `DEP_OPTICS_APP_RS_RPATHS` and
`DEP_OPTICS_GFX_RS_RPATHS` rpaths so binaries and test executables locate the
uninstalled Optics shared libraries without `LD_LIBRARY_PATH`.

## Daily Iteration Loop

```bash
# Fast type check for one crate
cargo check -p wavora-app

# Targeted unit tests
cargo nextest run -p wavora-media --lib

# Run the app in debug mode
cargo run -- ~/Music

# Verify sync guards (no Rust compilation required)
bash scripts/check-packaging-sync.sh
bash scripts/check-nfr-sync.sh

# Full pre-delivery check
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace --all-targets
cargo test --doc --workspace
```

## Contributor Environment Variables

| Variable | Scope | Effect |
| :--- | :--- | :--- |
| `WAVORA_DEV_VIEW` | Debug builds only | Opens a specific view on startup (`home`, `recent`, `library`, `albums`, `favorites`, `playlists`, `folders`, `lyrics`, `visuals`, `settings`) |
| `WAVORA_LOG_PRESENTS` | Any build | When set to anything other than `0`, logs 5-second present counts and effective fps to `stderr` |
| `OPTICS_DEVTOOLS` | Release builds (`DevtoolsMode::Env`) | Set to `1` or `open` to enable Optics DevTools (`Ctrl+Shift+I`) when linked against an Optics built with `-Ddevtools=enabled`; debug builds enable DevTools automatically (`DevtoolsMode::On`) |
| `OPTICS_DYNAMIC` | Build time | Set to `1` in `.cargo/optics-local.toml` to override `features = ["static"]` during sibling-checkout iteration; pass `OPTICS_DYNAMIC=0` to verify static linking |
| `OPTICS_STATIC` | Build time | Set to `1` in CI / canonical release builds to force static Optics linking |

## Common Build and Runtime Errors

### `OpticsTooOld` on startup

Wavora checks `optics_window::version()`, `optics_ui::version()`, and
`optics_gfx::version()` against `runner::MINIMUM_LINKED_OPTICS` (`0.0.96`) at
startup. Rebuild and reinstall Optics at the tag pinned in `Cargo.toml`.

### `tests/optics_pin.rs` fails

`Cargo.lock` must keep `source = "git+https://github.com/ming2k/optics?tag=..."`
for all 9 Optics packages when no local `[patch]` is active. If a local patch
was removed, restore `Cargo.lock` and re-run `cargo nextest run --test optics_pin`.

### Stale sibling Optics build

After pulling new commits in `../optics`, recompile its Meson build tree:

```bash
meson compile -C ../optics/build
```
