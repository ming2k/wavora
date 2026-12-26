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

Wavora builds on the pre-1.0 Optics graphics stack (`optics-app`,
`optics-gfx`, `optics-ui`, `optics-window`). Adopting Optics across a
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
   binding conflicts with `liboptics_app`'s platform-owned `DevtoolsMode`
   policy (`Ctrl+Shift+I` / `Cmd+Option+I`).
5. **Popup transient ownership**: `optics-ui` dismisses transients at
   `optics_ui_end` after the UI tree build completes. Treating application
   state as the sole authority for popup open state causes desynchronized
   menus or orphaned transients.

## Decision Drivers

- Reproduce exact Optics builds deterministically from `Cargo.toml` and
  `Cargo.lock` with static linking by default.
- Fail fast at startup when the linked Optics C libraries differ from the
  headers used for the Rust bindings. A patch release can change a C layout.
- Keep damage localized to actual changed regions and keep transient popup
  ownership authoritative in `optics-ui`.

## Decision Outcome

1. **Single Release Tag & 9-Package Lockfile Parity (`tests/optics_pin.rs`)**:
   - `Cargo.toml` declares the four safe wrappers (`optics-app`,
     `optics-gfx`, `optics-ui`, `optics-window`), all pointing at one
     immutable release tag on `https://github.com/ming2k/optics` with
     `features = ["static"]`. The build dependency `optics-build` shares
     their tag. Its `relay_rpaths` helper handles local dynamic linking for
     the executable and the UI and visuals test binaries.
   - `tests/optics_pin.rs` asserts that all 9 Optics packages (4 wrappers,
     4 `-sys` crates, and `optics-build`) resolve to that exact release in
     `Cargo.lock` and retain their Git source lines when no local `[patch]`
     is active.
2. **Native ABI checks** (`wavora_ui::runner::require_supported_optics`)
   - The release pin and binding versions must meet `MINIMUM_LINKED_OPTICS`.
     Compile-time checks require the window, UI and graphics headers to agree.
   - Before opening a window, Wavora compares the three libraries' full
     version numbers with the bindings. A mismatch in either direction
     returns `UiError::OpticsVersionMismatch`.
3. **Host Canvas & Localized Damage Sets**:
   - The original implementation recorded visual layers via `RecordHost`.
     The [multipass pipeline](0016-unified-vfx-packs-and-internal-multipass-pipeline.md)
     prepares stage textures during UI build. Optics owns window presentation.
   - UI damage sets (`ui.damage_rects`) remain localized for both opened and
     dismissed popups (asserted in `crates/wavora-ui/src/ui/tests.rs`).
4. **DevTools Policy (`runner::devtools_mode`)**:
   - Debug builds use `DevtoolsMode::On`; release builds use
     `DevtoolsMode::Env` (opt-in via `OPTICS_DEVTOOLS=1` or `=open`), leaving
     the shortcut binding to `liboptics_app`.
5. **Materialized Transient Authority (`wavora_ui::ui::menu_ui`)**:
   - `track_row_menu` reconciles `App`'s menu state against
     `frame.place_is_open(TRACK_MENU_ID)`: if Optics dismissed the transient,
     `app.close_track_menu()` clears application state; if Optics still holds
     an orphan open transient, `frame.place_close(TRACK_MENU_ID)` closes it.

## Consequences

### Positive

- CI and distro packagers get reproducible static Optics binaries with zero
  runtime `liboptics_*.so` dependency.
- ABI skew fails immediately with a clear diagnostic error.
- Popup dismissal (Esc, outside click, window focus loss) stays consistent
  without duplicating Optics' dismissal logic.

### Negative / Trade-offs

- Contributors iterating against a sibling `../optics` checkout must use a
  linked worktree with `.cargo/optics-local.toml` (`OPTICS_DYNAMIC=1`) and
  `.githooks/pre-commit` so local lockfile rewrites never leak into commits.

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
  `.github/workflows/ci.yml`
