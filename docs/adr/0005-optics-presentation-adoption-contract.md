---
id: ADR-0005
title: "Optics Presentation Adoption: Pin Discipline, Damage Sets, and Transient Ownership"
status: accepted
date: 2026-11-14
scope: ui/wavora-ui, app/wavora-app, presentation/optics
superseded_by: null
negative_knowledge: true
---

# 0005. Optics Presentation Adoption: Pin Discipline, Damage Sets, and Transient Ownership

- Status: Accepted
- Date: 2026-11-14
- Deciders: Wavora Maintainers

---

## Context and Problem Statement

Wavora builds on the pre-1.0 Portico and Optics graphics stack (`portico-app`,
`optics-gfx`, `portico-ui`, `portico-window`). Adopting Optics across a
9-crate Rust workspace exposed five recurring integration hazards:

1. **Lockfile & tag drift**: A local `[patch]` or partial version bump could
   strip Git `source =` lines from `Cargo.lock` or mix wrapper and `-sys`
   versions, breaking `--locked` CI and packager builds.
2. **ABI skew between Rust bindings and linked C libraries**: `Cargo.toml`
   pins the Rust wrappers, whereas `pkg-config` locates the native C archives
   or shared libraries. An older system Optics library could pass link time and
   read options structs at the wrong offsets at runtime (for example, after
   Optics `v0.0.96` replaced `optics_app_opts.inspector` with the `devtools`
   policy enum).
3. **Host canvas and localized damage**: Unbounded full-surface redraws defeat
   compositor damage tracking, especially when opening or dismissing transient
   popups.
4. **DevTools activation policy**: Hardcoding an inspector boolean or key
   binding conflicts with `libportico_app`'s platform-owned `DevtoolsMode`
   policy (`Ctrl+Shift+I` / `Cmd+Option+I`).
5. **Popup transient ownership**: `portico-ui` dismisses transients at
   `portico_ui_end` after the UI tree build completes. Treating application
   state as the sole authority for popup open state causes desynchronized
   menus or orphaned transients.

## Decision Drivers

- Reproduce exact Optics builds deterministically from `Cargo.toml` and
  `Cargo.lock` with static linking by default.
- Fail fast at startup when the linked Optics C libraries differ from the
  headers used for the Rust bindings. A patch release can change a C layout.
- Keep damage localized to actual changed regions and keep transient popup
  ownership authoritative in `portico-ui`.

## Decision Outcome

1. **Paired SDK pins** (`tests/optics_pin.rs`)
   - The UI consumes the window, UI and gfx re-exports of one pinned
     `portico-app` release. `optics-gfx` and `optics-build` use the exact Git
     revision selected by Portico. This keeps GPU handles identical across
     callbacks. `portico-app` and `optics-gfx` request static linking.
   - The lockfile contains eight Portico and three Optics packages. Local
     patches replace each SDK as a unit. `optics_build::relay_rpaths` passes
     shared library paths to the executable and test binaries.
2. **Native ABI checks** (`wavora_ui::runner::require_supported_graphics`)
   - The Portico window and UI headers agree at compile time. Optics has
     an independent minimum version.
   - Startup checks the app, window, UI and gfx libraries against the
     corresponding SDK headers. Any patch mismatch returns
     `UiError::GraphicsVersionMismatch`.
3. **Host Canvas & Localized Damage Sets**:
   - The original implementation recorded visual layers via `RecordHost`.
     The [multipass pipeline](0016-unified-vfx-packs-and-internal-multipass-pipeline.md)
     prepares stage textures during UI build. Portico owns window presentation.
   - UI damage sets (`ui.damage_rects`) remain localized for both opened and
     dismissed popups (asserted in `crates/wavora-ui/src/ui/tests.rs`).
4. **DevTools Policy (`runner::devtools_mode`)**:
   - Debug builds use `DevtoolsMode::On`; release builds use
     `DevtoolsMode::Env` (opt-in via `PORTICO_DEVTOOLS=1` or `=open`), leaving
     the shortcut binding to `libportico_app`.
5. **Materialized Transient Authority (`wavora_ui::ui::menu_ui`)**:
   - `track_row_menu` reconciles `App`'s menu state against
     `frame.place_is_open(TRACK_MENU_ID)`: if Portico dismissed the transient,
     `app.close_track_menu()` clears application state; if Portico still holds
     an orphan open transient, `frame.place_close(TRACK_MENU_ID)` closes it.

## Consequences

### Positive

- CI and distro packagers get reproducible static builds of both SDKs with zero
  runtime `liboptics_*.so` or `libportico_*.so` dependency.
- ABI skew fails immediately with a clear diagnostic error.
- Popup dismissal (Esc, outside click, window focus loss) stays consistent
  without duplicating Portico's dismissal logic.

### Negative / Trade-offs

- Contributors iterating against a local framework checkout must use a
  linked worktree with Cargo overrides matching the host's SDK paths
  (`OPTICS_DYNAMIC=1`) and `.githooks/pre-commit` so local lockfile
  rewrites never leak into commits.

## Rejected Alternatives & Negative Knowledge

### Pin Optics to `branch = "main"` (Rejected)

- **Why considered**: Convenient during rapid co-development.
- **Why rejected**: Breaks reproducible builds and allows upstream Optics
  changes to silently break Wavora checkouts.

### Rely Only on `pkg-config` Version Checks at Build Time (Rejected)

- **Why considered**: Avoids a startup version check.
- **Why rejected**: In dynamic development builds, runtime `LD_LIBRARY_PATH`
  or stale rpaths can still load an older `.so` than the headers compiled
  against.

## Verification

- `cargo nextest run --locked --test optics_pin`
- `cargo nextest run -p wavora-ui --lib` (damage-rect and transient tests in
  `crates/wavora-ui/src/ui/tests.rs`)
- CI `ldd target/release/wavora` static-link verification in
  `.github/workflows/linux.yml`
