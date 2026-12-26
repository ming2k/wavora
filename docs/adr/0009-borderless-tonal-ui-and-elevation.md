# ADR-0009: Borderless Tonal UI, Gestalt Grouping, and Z-Axis-Only Elevation

- **Status**: Accepted
- **Date**: 2026-12-16
- **Scope**: `ui/wavora-ui`, `docs/explanation/design-language.md`, `docs/reference/ui-design.md`

## Context

Wavora's UI previously lacked a formal chrome design language:

1. `Palette::elevation()` and `Palette::elevation_soft()` were hardcoded to
   `Shadow::NONE`, relying on "flat tonal layering and hairline borders".
2. In practice, hairline `1px` borders around tooltips, popovers, and panels
   introduced visual noise and clashed with Wavora's calm tonal-block aesthetic.
3. Removing borders while keeping `Shadow::NONE` everywhere created a second
   problem: when a floating overlay (`surface_raised`) overlaps a tonally
   adjacent layer (especially in light mode where `surface` and
   `surface_raised` are both near-white, or when a tooltip straddles the
   `surface` / `canvas` seam), the overlay loses figure–ground separation.
4. Without written UI rules, individual views drifted (e.g., hardcoded
   semi-transparent RGBA panel fills, horizontal `separator()` rules inside
   panels, and hover cards expanding over neighboring content).

## Decision

Establish Wavora's UI design language around three invariants:

1. **Borderless Tonal Surfaces & Gestalt Grouping in 2D Flow**:
   - Primary panels (navigation, `main_content`, `player_bar`, `queue`) sit on
     `canvas` as borderless `surface` blocks (`radius::XL`) with zero drop
     shadow (`elevation_flat()` / `Shadow::NONE`).
   - Internal grouping relies on spacing (Proximity), shared tonal wells
     (Common Region), and typography weight rather than `frame.separator()`
     hairlines or `1px` box borders.
2. **Restrained Shadows Exclusively Across Z-Axis Overlays**:
   - Floating overlays on `Band::Tooltip`, `Band::Notify`, `Band::Popup`, and
     `Band::Modal` remain borderless (`border_width = 0`) and achieve
     separation from tonally close layers through tiered, wide-blur,
     negative-spread ambient shadows provided by `Palette`:
     - `elevation_tooltip()` / `elevation_toast(opacity)` for tooltips and
       toasts (`Band::Tooltip`, `Band::Notify`)
     - `elevation_popover()` for popovers and context menus (`Band::Popup`)
     - `elevation_modal()` for modal dialogs (`Band::Modal`)
   - Shadow alpha scales monotonically by Z-band depth and is tuned
     separately for light and dark appearances so overlays detach cleanly
     without looking muddy.
3. **Code as Single Source of Truth**:
   - Exact colors, radii, spacing, and shadow numbers live exclusively in
     `theme.rs` and `tokens.rs`, enforced by unit tests.
   - Design philosophy lives in `docs/explanation/design-language.md`, and
     semantic lookup tables live in `docs/reference/ui-design.md`.

## Alternatives Considered

- **Flat + `1px` hairline borders everywhere**: Rejected. Borders add visual
  clutter around tooltips and popovers and undermine the tonal-block identity.
- **No borders and no shadows anywhere**: Rejected. Fails legibility and
  figure–ground separation whenever `surface_raised` overlaps `surface` in
  light mode or crosses panel edges.
- **Shadows on 2D cards as well as overlays**: Rejected. Shadows on resting
  shell cards muddy the `canvas`–`surface` contrast and blur the distinction
  between fixed chrome and transient overlays.

## Consequences

- `Palette` exposes `elevation_flat()`, `elevation_tooltip()`,
  `elevation_toast(opacity)`, `elevation_popover()`, and `elevation_modal()`.
- `Theme::with_overlay_shadow` receives `elevation_popover()` so Optics
  context menus inherit the same borderless soft lift automatically.
- All `wavora-ui` overlays (tooltips, popovers, playlist pickers, toasts)
  apply their matching `Palette` elevation helper and omit borders.
- Panel-level `frame.separator()` dividers are removed in favor of spacing.
