# UI Design Reference

Lookup specification for Wavora's UI design language. Exact numeric values
(RGB channels, pixel sizes, blur radii) live exclusively in code as the
single source of truth:

- Semantic palette and elevation shadows: `crates/wavora-ui/src/ui_widgets/theme.rs`
- Spacing, radii, icon sizes, and type scale: `crates/wavora-ui/src/ui_widgets/tokens.rs`
- Shared components and tooltip engine: `crates/wavora-ui/src/ui/kit.rs`
- Product icon sources: `tools/icons/generate.py` and `assets/icons/README.md`

For the design philosophy behind these rules, see
[UI Design Language](../explanation/design-language.md) and
[ADR-0009](../adr/0009-borderless-tonal-ui-and-elevation.md).

## Surface Hierarchy

| Role (`Palette`) | Plane | Intended Use | Border | Shadow |
| :--- | :--- | :--- | :--- | :--- |
| `canvas` | Ground | Window backdrop behind shell panels | None | None |
| `surface` | 2D Flow | Primary shell cards: sidebar, main content, player bar, queue panel | None | None |
| `surface_card` | 2D Flow | Flat groups within a shell panel, including settings cards and the VFX inspector | None | None |
| `surface_sunken` | 2D Flow | Recessed wells inside `surface` (strictly deeper than `surface` in both appearances): search/text inputs, artwork placeholders, VFX preview, EQ deck | None | None |
| `surface_control` | 2D Flow | Subtle tonal fill for resting controls inside `surface`: `Tone::Filled` buttons, format chips, nested settings/folder rows | None | None |
| `surface_selected` | 2D Flow | Selected navigation rows and active list items | None | None |
| `tile` / `tile_selected` | 2D Flow | Sidebar destination tiles resting directly on `surface` | None | None |
| `hover` | 2D Flow | Subtle pointer-over wash for interactive rows (queue, menus) | None | None |
| `accent_soft` | 2D Flow | Low-emphasis accent fill for active toggles, lossless badges, active queue item | None | None |
| `surface_raised` | Z Overlay | Floating layers: tooltips, popovers, context menus, toasts, modals | None | Z-band shadow |

## Settings layout

The shell applies `settings::PAGE_PAD` on the top, left and bottom. Settings
reserves the same space on the right for every tab. Scrolling pages place
the scrollbar in this margin. The VFX studio fits inside the content width
and scrolls only its inspector.

Use `kit::card` for grouped settings. When the card itself scrolls, use
`kit::card_surface` and apply `kit::CARD_PADDING` inside the scroll area
so that the scrollbar has room without shifting the controls.

Use text headings and align preference labels with the card content. Reserve
icons for navigation, actions and meaningful status. Stack preference controls
under their labels in narrow windows.

The SFX card groups the parameters governed by the effects switch and reset.
Below the EQ bands, preamp and stereo width share equal, bounded track
widths. The labelled limiter switch wraps first, then the two tracks stack.
Faders show their current value above the track and
label both endpoints and the neutral position below it. Clicking a changed
value restores its neutral setting. Playback speed and processing mode live
in a separate card because they remain active when effects are bypassed.
Their segmented controls sit side by side when both groups fit. Width limits
in `tokens::control` keep choices close together on wide screens.

### Equalizer analyzer

The response curve, frequency guides and faders share one logarithmic axis.
Each of the 15 faders spans two thirds of an octave. Five flat columns
surround each center, with the middle column on the guide. Narrow decks
stack two complete groups of eight and seven faders with their own plots.

The 28 rows show relative spectrum energy. Interpolate the 38 measurements
in `wavora_audio_analysis::ANALYZER_FREQUENCIES` on the log axis. Only the
top segment of each column has fractional coverage. Empty cells stay hidden.

The dB scale applies to the continuous response curve including preamp gain.
Use the analysis sample rate when known and 48 kHz for an unloaded preview.
Hover, drag and keyboard focus link a fader to its guide and response node.
Keep the response visible when playback pauses and let only the spectrum fade.

## Z-Axis Elevation Scale

2D flow containers (`Band::Base`, `Band::Chrome`) always use `Shadow::NONE`.
Floating overlays use the semantic `Palette` elevation helper matching their
Optics Z-band:

| Optics Band | Palette Helper | Surfaces | Behavior |
| :--- | :--- | :--- | :--- |
| `Band::Base` / `Band::Chrome` | `elevation_flat()` (`Shadow::NONE`) | Shell cards, sidebar, queue panel, player bar, album cards | Flat tonal separation against `canvas` |
| `Band::Tooltip` | `elevation_tooltip()` | Delayed icon tooltips | Light ambient lift; `interactive: false`, `transient: false`, auto-flips above bottom edge |
| `Band::Notify` | `elevation_toast(opacity)` | Playback mode/speed toasts, transient status toasts | Light ambient lift scaled smoothly with toast `opacity` |
| `Band::Popup` | `elevation_popover()` | Volume popover, speed picker, playlist picker, track info popover, context menus | Medium lift; `transient: true` |
| `Band::Modal` | `elevation_modal()` | Confirmation dialogs and blocking overlays | Deep lift above dimmed backdrop |

## Component Selection Rules

| Need | Use | Avoid |
| :--- | :--- | :--- |
| Player / toolbar icon toggle | `kit::icon_button` or `kit::frameless_icon_button` (auto-registers delayed tooltip) | Raw `frame.icon` without hit target or tooltip |
| Search input inside a page header | `kit::search_field` (recessed `surface_sunken` pill with focus/hover tint, result badge, clear `×`) | Hand-rolled `frame.field` containers without focus/clear feedback |
| Mode switch inside a card (e.g. Queue `Up next` / `History`, Settings) | `kit::segmented` (`surface_control` track + lighter neutral sliding capsule with quiet text-only hover) | Ad-hoc text links, bordered pill buttons, glow rims, or underline-inside-pill hybrids |
| Page-level tab bar | `kit::segmented_tabs` | Manual underlines or hairline divider bars |
| General app-level slider (Settings, VFX, Volume, EQ) | `kit::slider` / `kit::vertical_slider` (tonal track + contrast-adjusted accent fill + tactile cap with a center mark) | Raw `frame.slider` (reserve custom scrub bars strictly for playback timelines such as player bar & lyrics stage) |
| Section separation inside a panel | Vertical spacing (`space::MD` / `space::LG`) and typography weight | `frame.separator()` horizontal lines |
| Artwork thumbnail | `kit::artwork` | Manual `frame.image` with negative-gap overlays |
| Auxiliary info for icon-only controls | `kit::track_tooltip` (450 ms dwell, 300 ms warm switch, auto-flip) | Instant tooltips (`box.tooltip`), bordered tooltips, or wide hover cards overlapping main content |

## Do / Don't Checklist

| Do | Don't |
| :--- | :--- |
| Separate shell panels using `canvas` vs `surface` and `radius::XL` | Hardcode semi-transparent dark RGBA backgrounds on panels |
| Use `Palette` elevation helpers on floating Z-band surfaces | Add `1px` borders around tooltips, popovers, or cards |
| Group related elements with spacing and shared tonal containers | Insert `frame.separator()` lines between headers and lists |
| Keep hover feedback in-place (row wash + trailing play glyph) | Spawn hover cards that cover adjacent panels or overlay icons onto text |
| Register every icon-only control's localized label for tooltip | Leave ambiguous icon-only controls without hover text |
| Keep all RGB colors and shadow constants inside `theme.rs` | Write raw `Color::rgba(...)` literals in view modules |
| Let scroll wheel events flow uninterrupted to enclosing scroll containers | Bind mouse-wheel / trackpad scroll to sliders or inline controls inside scrollable views |
