# Development Setup

For Windows, follow the [Windows build guide](../../how-to/build-windows.md)
and [Windows CI instructions](../../../platforms/windows/ci.md).
The steps below target Linux.

## Build from a clean checkout

Use Rust 1.92 or newer, GCC 15 or Clang 19 with C23 `#embed`, Meson 1.8+,
Ninja, pkg-config, Python 3.11+ and libclang. For Optics, choose the verified source
archive or install `slangc` to compile from Git. Install development packages for
Vulkan, Wayland, XKB, libopus, GStreamer, PipeWire, systemd and the font stack.
The [Linux workflow](../../../.github/workflows/linux.yml) lists Ubuntu packages.
Install cargo-nextest for unit and integration tests. See the
[Linux build guide](../../how-to/build-and-run.md#build-wavora) to reproduce the CI build.

```bash
config=$(scripts/build-release.py --prepare-only)
cargo --config "$config" check -p wavora --frozen
cargo --config "$config" run --frozen -- --help
cargo --config "$config" run --frozen -- ~/Music
```

The GUI needs a Wayland session, Vulkan 1.3 and GStreamer 1.20+ with an
audio sink. The headless playlist and library commands use the same local
catalog. See the [CLI reference](../../reference/cli.md).

## Portico and Optics sources and linking

CI runs `scripts/build-release.py --prepare-only`, repeats it offline and
uses the generated Cargo configuration for all jobs in that checkout.
Portico 0.0.7 pins Optics 0.0.143 in its graphics workspace. Wavora uses
the same Optics Git revision for the Rust bindings and native Meson build.
The lockfile records three Optics packages and eight Portico packages.
The release script builds one static SDK for all Portico bindings with
audio and gamepad support disabled. It verifies the matching Optics
source archive with precompiled shaders and Cargo checksums, so the
Linux build needs no local Slang installation. GitHub's automatic source
snapshots lack those shaders. Keep `scripts/fetch-optics.py` in sync with
Optics' `tools/prepare-source.py` (MIT) when the archive format changes.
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
config=$(scripts/build-release.py --prepare-only)
cargo --config "$config" clippy --frozen --workspace --all-targets -- -D warnings
cargo nextest run --config "$config" --workspace --frozen --profile ci --all-targets
cargo --config "$config" test --doc --workspace --frozen
scripts/build-release.py --offline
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
The [Release workflow](workflow.md#release-workflow) combines both Linux
archives and their individual checksums with Windows x64 and ARM64 installers and
portable ZIPs from the same commit. It verifies all six packages, including
the Windows installation check, before publication. Use a manual dry run
to rehearse the whole process without publishing.

On a Wayland desktop, verify playback, seek, pause, timed lyrics, fullscreen
transitions and GPU effects. Set `WAVORA_VFX_DIR` to a pack collection
before testing to include its shaders in the compilation checks.
On a Vulkan host, set `OPTICS_TEST_REQUIRE_GPU=1` so the compute test fails
if it cannot create a device. With the sibling packs checked out, run

```bash
OPTICS_TEST_REQUIRE_GPU=1 WAVORA_VFX_DIR="$PWD/../wavora-vfx/effects" \
  cargo nextest run --locked -p wavora-visuals --lib
```
