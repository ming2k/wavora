# UI Design Language

Wavora's desktop interface is built around **borderless tonal surfaces**,
**Gestalt grouping**, and **Z-axis-only elevation shadows**. Every screen
should feel calm, legible, and physically coherent so the music and album
artwork remain the visual center of gravity.

For the 3D audio-reactive stage, see [Visual Design](visual-design.md). For
lookup tables of semantic roles, Z-bands, and component selection rules, see
the [UI Design Reference](../reference/ui-design.md). For the durable decision
record behind borderless surfaces and Z-axis elevation, see
[ADR-0009](../adr/0009-borderless-tonal-ui-and-elevation.md).

## Typography

Interface, lyrics and stage titles have independent typeface roles.
Use the interface role for controls and ordinary metadata. Lyrics inherit
that role by default. Apply the lyric role during both measurement and
painting, including translations and plain text. Use the stage role for
editorial titles. Preserve the size hierarchy in `tokens::type_scale` and
the active cue emphasis across theme changes.
[ADR-0018](../adr/0018-typography.md) describes coverage and fallback.

## Core Philosophy

### 1. Tonal Surfaces Over Lines

Wavora avoids structural borders, outlines, and hairline dividers. Boxes do
not announce themselves with strokes; they separate themselves through
**deliberate luminance steps** between surfaces:

- The window ground (`canvas`) separates global navigation from the
  appearance, settings and window controls. Content and playback share its
  full width when the queue is closed.
- Navigation and window controls occupy separate rounded groups on
  `canvas`. They share the `surface` role with the content, player and
  queue cards below. Changing pages leaves both groups in place.
- Flat cards (`surface_card`) group controls within a panel. Settings use
  the same card for Interface, Library, SFX and the VFX inspector. In light
  mode, the canvas, panels, cards and floating overlays get progressively
  brighter. Cards stop short of white so overlays remain distinct.
- Search and text fields use `input_fill` above their parent panel or
  `form_surface`. Hover lifts them partway toward the focused tone.
  Focus remains stable when the pointer leaves. Artwork placeholders
  and preview wells retain the deeper `surface_sunken` tone.
- Subtle control fills (`surface_control`) distinguish resting filled buttons,
  dropdowns, segmented tracks, format chips, and nested setting/folder rows.
  These fills are lighter than dark cards and slightly darker than light cards.
  A lighter capsule marks the selected segment in both appearances.
- Thin slider tracks use `surface_selected` for a stronger step from the card.
  The cap increases contrast on hover and the fill uses `accent_ink` to keep
  personalized colors visible in either appearance.
- Floating layers (`surface_raised`) lift above the shell for tooltips,
  popovers, menus, toasts, and modals.

When two adjacent regions belong to the same structural plane, a tonal shift
and generous negative space are cleaner and less visually noisy than a 1 px
border.

### 2. Gestalt Grouping Over Hairline Separators

Hierarchy inside a surface is communicated through Gestalt perception rather
than drawn rules:

- **Common Region**: Related controls share one rounded tonal container
  (such as the player bar, queue card, or segmented control track).
- **Proximity**: Tight spacing binds an item to its label or metadata; wider
  spacing separates distinct sections. Section headers rely on vertical
  rhythm and typography weight rather than horizontal `separator()` lines.
- **Similarity**: Interactive controls of the same role share identical
  corner radii, icon weight, and hover transitions so affordances are
  predictable without extra chrome.
- **Figure–Ground**: Album artwork, active playback tint (`accent_ink` /
  `accent_soft`), and primary transport controls carry the strongest visual
  contrast; secondary chrome recedes quietly.

### 3. Flat in 2D, Soft Shadows Only Across Z-Axis

Drop shadows are strictly forbidden on resting 2D flow panels (navigation, main
content, player bar, queue panel, album cards). Those panels sit on the same
plane and are already separated from `canvas` by clear luminance contrast.

Shadows are reserved exclusively for **floating Z-axis overlays**
(`Band::Tooltip`, `Band::Popup`, `Band::Notify`, `Band::Modal`). When a
floating surface overlaps a nearby tonal layer — especially in light mode
where `surface` and `surface_raised` are close in brightness, or when a
popover straddles the boundary between `surface` and `canvas` — a restrained,
wide-blur, negative-spread shadow provides unmistakable depth separation
**without reintroducing borders**.

## Interaction Principles

- **Quiet Resting State, Clear Interaction Feedback**: Icon-only toolbar
  controls and frameless text triggers stay transparent across rest, hover, and
  press — shifting foreground luminance (or accent tint) and subtle glyph scale
  instead of flashing boxed backgrounds. List and queue rows use
  a soft tonal wash (`hover`) on pointer-over without shifting layout or
  spawning obtrusive side-cards over neighboring content.
- **Discoverable Without Clutter**: Every icon-only control carries a
  localized label exposed through a delayed hover tooltip (after a short
  dwell, with a warm-switch window across neighboring buttons). Tooltips
  dismiss immediately on click or when any popover overlay opens, and anchor
  with automatic edge flipping so bottom-bar controls never clip off-screen.
- **Icon Clarity at Small Sizes**: Every glyph is drawn on a 24×24 grid with
  2-unit round strokes so silhouettes stay unmistakable at 16–20 px. Metaphors
  are chosen for instant recognition without ambiguity (for example, a speech
  bubble with solid quotation marks for lyrics rather than hollow outline
  marks).
- **Zero-Drift Single Source of Truth**: Exact RGB values, spacing scales,
  radii, and shadow parameters live exclusively in code (`Palette` and
  `tokens`). Design documentation defines semantic roles, invariants, and
  decision rules so code and documentation never diverge.
