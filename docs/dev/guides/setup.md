# Development Setup

## Build from a clean checkout

Use Rust 1.92 or newer, GCC 15 or Clang 19 with C23 `#embed`, Meson 1.8+,
Ninja, pkg-config, Python 3.11+ and libclang. For Optics, choose the verified source
archive or install `slangc` to compile from Git. Install development packages for
Vulkan, Wayland, XKB, libopus, GStreamer, PipeWire, systemd and the font stack.
The [CI workflow](../../../.github/workflows/ci.yml) lists Ubuntu packages.
Install cargo-nextest for unit and integration tests. To reproduce the CI
build without Slang, follow the [archive setup](../../how-to/build-and-run.md#build-wavora).

```bash
cargo check -p wavora --locked
cargo run --locked -- --help
cargo run --locked -- ~/Music
```

The GUI needs a Wayland session, Vulkan 1.3 and GStreamer 1.20+ with an
audio sink. The headless playlist and library commands use the same local
catalog. See the [CLI reference](../../reference/cli.md).

## Portico and Optics sources and linking

CI runs `scripts/fetch-optics.py` once and configures Cargo source replacement.
The frozen build reads all three Optics packages and the native Meson project
from the same verified archive. Cargo fetches the eight Portico packages
from the Git release pinned in the lockfile. The script requires the Cargo checksums
shipped with each Optics crate. GitHub's automatic snapshots lack bundled shaders.
The system Vulkan loader, Wayland and GStreamer remain runtime
dependencies. A separate system installation of Optics is unnecessary.

When changing either framework, follow the [linked worktree guide](local-worktree.md).
That mode patches Cargo to both local checkouts and uses their shared libraries.
A local lockfile contains path packages. Keep it out of release commits.
An unexpected path in `cargo tree -i optics-gfx` usually means a local patch
is still active. If the linked libraries are stale, rebuild the matching
sibling Meson tree before restarting Wavora.

If xkbcommon reports a missing Compose file, check that the system
provides Compose data for the current locale. The window can open even
when composed character input is unavailable.

For a debug build, set `WAVORA_DEV_VIEW` to `home`, `library`, `recent`,
`albums`, `favorites`, `playlists`, `settings`, `lyrics` or `stage` to open
that route directly. Set `WAVORA_LOG_PRESENTS=1` to record frame decisions.

## Verification

During development, limit checks to the affected crate, for example
`cargo nextest run -p wavora-app --lib`. Before shipping, use the unpatched
checkout and the committed lockfile.

```bash
scripts/check-packaging-sync.sh
scripts/check-nfr-sync.sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --workspace --locked --profile ci --all-targets
cargo test --doc --workspace --locked
cargo build --workspace --release --locked
scripts/package-release.sh
```

CI also runs the [MPRIS wire test](../../adr/0019-mpris.md#verification) on a private bus.
CI uses native x86-64 and ARM64 Ubuntu runners with Clang 19 and Mesa
software Vulkan. Both runners require the compute test to create a device.
The packaging script checks that the ELF machine matches `uname -m`,
checks dependencies, extracts the archive and runs
the packaged executable with `--version` and `--help`. It creates and reads
a playlist in an isolated catalog. The archive and checksum go to
`$CARGO_TARGET_DIR/stage/` (default `target/stage/`) or `WAVORA_STAGE_DIR`
when set. Pass a release tag to check it against the binary version.
The release job requires both `wavora-<tag>-x86_64-linux.tar.xz` and
`wavora-<tag>-aarch64-linux.tar.xz` and their matching SHA-256 files.
It checks both archives and rejects extra files before publishing.

On a Wayland desktop, verify playback, seek, pause, timed lyrics, fullscreen
transitions and GPU effects. Set `WAVORA_VFX_DIR` to a pack collection
before testing to include its shaders in the compilation checks.
On a Vulkan host, set `OPTICS_TEST_REQUIRE_GPU=1` so the compute test fails
if it cannot create a device. With the sibling packs checked out, run

```bash
OPTICS_TEST_REQUIRE_GPU=1 WAVORA_VFX_DIR="$PWD/../wavora-vfx/effects" \
  cargo nextest run --locked -p wavora-visuals --lib
```
