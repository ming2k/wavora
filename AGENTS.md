# Repository Instructions

## Testing Rules & AI Behavioral Boundaries
- **Runner Tool**: Always use `cargo nextest run` instead of `cargo test` for unit and integration tests. Use `cargo test --doc` only when verifying documentation tests.
- **Tiered Verification (Do Not Over-test)**:
  - During intermediate edits, use `cargo check -p <crate>` for fast type checking, or `cargo nextest run -p <crate> --lib` / `cargo nextest run -E 'test(name)'` for targeted test validation.
  - Run full workspace tests (`cargo nextest run --workspace`) ONLY at the final delivery stage of a task.
- **Async Test Safety**:
  - Never write unbounded `rx.recv().await` on open channels. Always wrap with `tokio::time::timeout` or use non-blocking `try_recv()` to prevent infinite hangs/deadlocks.
  - Always use `#[tokio::test(start_paused = true)]` for tests involving timers, timeouts, or sleep to advance virtual time instantly.
- **Environment & State Isolation**:
  - Never hardcode ports (always bind to `:0` for ephemeral ports).
  - Never touch user home or global state paths; always isolate using `tempfile::tempdir()` and local sandbox roots.

## UI Design Language Guardrails
Follow Wavora's UI design system ([Design Language](docs/explanation/design-language.md), [UI Design Reference](docs/reference/ui-design.md), [ADR-0009](docs/adr/0009-borderless-tonal-ui-and-elevation.md)):
- **Borderless Tonal Surfaces**: Never add structural `1px` borders or `frame.separator()` lines inside panels; distinguish regions via `Palette` luminance roles (`canvas` / `surface` / `surface_sunken` / `surface_raised`) and Gestalt spacing.
- **Z-Axis-Only Shadows**: Resting 2D flow panels (`Band::Base` / `Band::Chrome`) must remain flat (`Shadow::NONE`). Floating Z-axis overlays (`Band::Tooltip`, `Band::Notify`, `Band::Popup`, `Band::Modal`) must use the matching `Palette` elevation helper (`elevation_tooltip`, `elevation_toast`, `elevation_popover`, `elevation_modal`) without borders.
- **Single Source of Truth**: Never hardcode RGB literals or shadow numbers in view modules; resolve every color, radius, spacing, and shadow from `theme.rs` and `tokens.rs`.
- **Discoverable Icon Controls**: Every icon-only control must register its localized label with `kit::track_tooltip` (automatic via `kit::icon_button` and `kit::frameless_icon_button`).
- **Sliders Never Hijack Scroll**: Sliders respond only to pointer drag, track click, and keyboard arrows when focused—never to scroll wheel events. Scroll wheel input always belongs to enclosing scroll containers (explicit wheel-to-adjust is reserved strictly for non-scrolling, app-level anchored chrome controls such as the player bar volume popover or playback speed pill).
