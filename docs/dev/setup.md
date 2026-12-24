# Development Setup

## Build from a clean checkout

Use Rust 1.92 or newer, GCC 15 or Clang 19 with C23 `#embed`, Meson 1.8+,
Ninja, pkg-config, libclang and Slang (`slangc`). Install development packages for
Vulkan, Wayland, XKB, libopus, GStreamer, PipeWire, systemd and the font stack.
The [CI workflow](../../.github/workflows/ci.yml) lists Ubuntu packages.
Install cargo-nextest for unit and integration tests.

```bash
cargo check -p wavora --locked
cargo run --locked -- --help
cargo run --locked -- ~/Music
```

The GUI needs a Wayland session, Vulkan 1.3 and GStreamer 1.20+ with an
audio sink. The headless playlist and library commands use the same local
catalog. See the [CLI reference](../reference/cli.md).

## Optics source and linking

Cargo fetches the locked Optics tag and builds its native static archives
using Meson. The system Vulkan loader, Wayland and GStreamer remain runtime
dependencies. A separate system installation of Optics is unnecessary.

When changing Optics itself, follow the [linked worktree guide](local-worktree.md).
That mode patches Cargo to the sibling checkout and uses its shared libraries.
A local lockfile contains path packages. Keep it out of release commits.
An unexpected path in `cargo tree -i optics-gfx` usually means a local patch
is still active. If the linked libraries are stale, rebuild the matching
sibling Meson tree before restarting Wavora.

If xkbcommon reports a missing Compose file, check that the system
provides Compose data for the current locale. The window can open even
when composed character input is unavailable.

## Verification

During development, limit checks to the affected crate, for example
`cargo nextest run -p wavora-app --lib`. Before shipping, use the unpatched
checkout and the committed lockfile.

```bash
scripts/optics-release-ref.sh
scripts/check-packaging-sync.sh
scripts/check-nfr-sync.sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --workspace --locked --all-targets
cargo test --doc --workspace --locked
cargo build --workspace --release --locked
scripts/package-release.sh
```

The packaging script checks ELF dependencies, extracts the archive and runs
the packaged executable with `--version`. It writes a versioned desktop
archive and matching SHA-256 file under `target/stage/`. Pass a release tag
to check it against the binary version. The release job rejects extra files
and verifies the downloaded archive before publishing.

On a Wayland desktop, verify playback, seek, pause, timed lyrics, fullscreen
transitions and GPU effects. Set `WAVORA_VFX_DIR` to a pack collection
before testing to include its shaders in the compilation checks.
