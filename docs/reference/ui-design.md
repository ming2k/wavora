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

## Shell and window frame

The [shell](../../crates/wavora-ui/src/ui/mod.rs) aligns navigation,
content and player with the same leading inset. The queue opens on the
right, keeping the header stationary. Navigation and window controls
use the same height, pill radius and flat `surface` fill.

Home, Songs, Albums, Favorites and Playlists start at the left of the
header. Recently Played is a child of Home and keeps Home selected.
Appearance and Settings sit to the right of the drag area. On compact
windows, move Settings into navigation. When labels no longer fit,
retain localized tooltips on every icon.

Playlists opens the responsive cover grid directly. The available width
determines the column count. Cards stay left-aligned and at most 224 logical
pixels wide even when only one or two playlists exist. Each card has one
click target for the sleeve, record and title. Only visible rows and their
immediate neighbors are built and request artwork. New Playlist opens a
centered modal with a focused name field, optional description and cover preview.
The detail header pairs a subdued record and sleeve with the playlist title,
optional description, track count and total duration. A primary playback pill
sits beside frameless shuffle, add and more controls. Narrow views hide the
cover and collapse the pill to an icon as needed. More playlist actions
contains Edit description, Change cover and Delete playlist. Deletion requires confirmation in a modal naming the playlist.
In Songs, Favorites, Recent and playlist tables, a single click selects
the row and a double click starts playback. Use a tonal background for
selection and accent text for the current track. The context menu and
its playlist submenu temporarily highlight the targeted occurrence.
Keep the expanded row highlighted while the pointer enters its submenu.
Separate the two surfaces by one panel inset when space permits and align
the first child row with its trigger. Pointer entry highlights the row under
the cursor. Keyboard expansion highlights the first enabled child. The submenu opens on
hover, click or Right and flips left when the right edge is constrained.
Checked rows toggle membership without closing the menu.
Hover and press add neutral feedback without changing which track is
selected or playing. Keyboard navigation retains the Optics focus ring.
Album cards lift the cover and caption together on hover. Reserve accent
titles and the three-bar playback indicator for the current track and
its album. The indicator follows transport time, stays still when paused
or motion is reduced, and never schedules its own frames. Artwork-only
queue rows show it on the cover instead of a hover action.

The shell owns the back row on Recently Played, album details and playlist
details. Use a compact left chevron and the localized destination name above
the page content. The button and **Alt + Left** share the same destination.
An album opened from Recently Played returns there. Restore the parent scroll
position and preserve the album filter when returning.

Playlist cards open details from the sleeve, title or disclosure chevron.
For playable cards, hovering or focusing the card slides out the record
and reveals its accent label. Only hovering or focusing the record control
fades in the compact play or pause glyph between the grooves. Keep the
sleeve, caption and hit target fixed.
The record control stays in the tab order and accepts a direct click before
the animation completes. Reduced motion keeps the record still.

The current playlist shows the shared playback bars on the record. Use
accent ink while playing and muted, stationary bars while paused. Fade the
bars out as the action appears. Both gallery and detail controls
preserve the current queue occurrence. Keep detail controls stable when
selecting tracks. Row-specific
move and remove actions live in the track context menu. The root overlay
opens that menu once for each secondary click, in the same ID scope that
renders it.

Home and the collection pages share a content guide. Align section headings,
counts, artwork and first-column labels at `CONTENT_PAD + collection::INSET`.
Card backgrounds and row highlights start at `CONTENT_PAD`. Use `collection::TOP`
above the first heading or toolbar and `collection::TOOLBAR_GAP` below it.

Use the main surface as the boundary for lists and cover grids. Extend the
scroll viewport to the bottom of the surface. Home and collections share
`kit::COLLECTION_SCROLL_INSETS` so the final `CONTENT_PAD` scrolls into view
after the last item. Include this inset in virtual grid scroll limits.

Navigation names the top-level collections.
Songs, Albums, Favorites and Playlists use one compact action row without a repeated
page title. Keep titles for secondary views such as Recently Played and for
individual albums and playlists. When space runs out, shorten the library
summary to the track count, then give the row to search and its action.
Input wells use neutral hover and focus colors independent of artwork.
Set an explicit transparent
background on the inner text editor so its focused fill stays transparent.

Keep column headings above the scrolling track rows whenever the table can
fit the header and at least one full row. The header and body use the same
column widths and padding. Text columns share the available row width after
reserving numeric columns. Songs, Favorites and Recent omit the album column on narrow
cards. Use the content width so opening the queue can also trigger
this layout.

Wavora owns its Wayland frame through `Config::client_side_decorations()`.
Portico skips server decoration negotiation for this window. A preference
alone would let Tessera's borderless policy take ownership and leave
the window without controls. The applied `WindowState::needs_client_frame()`
determines whether to draw them.
Minimize, maximize or restore, and close appear in that order in the
upper-right corner. Use Wavora's themed ghost buttons, localized
tooltips and outline icons. Keep close anchored at the right when
the compositor disables an operation.

The group shares `Band::Chrome` with the lyrics curtain. Paint it before
the backdrop scrim, ignore its actions throughout the transition and
omit it once the curtain is fully open. The stage owns its fullscreen
and collapse targets regardless of the window decoration mode.

Drag the top margin or the open canvas between navigation and the
controls. On the lyrics stage only the top margin remains draggable.
Double-click there to toggle maximization when available. The outer
`space::XS` strips take precedence for resizing a floating window.
[Window controls](../../crates/wavora-ui/src/ui/window_chrome.rs) define
the geometry used for layout and native pointer grabs.
Fullscreen and native frames disable the group and its gestures.
Inactive windows dim the controls without changing their hit targets.

On Wayland, the first touch contact can start a native move or resize.
Right-clicking a draggable area opens the
compositor window menu when available. A tiled divider can still resize.
Exclude only constrained sides from resize hit tests and cursors. A corner
with one constrained side resizes along the remaining axis. Hide the
lyrics fullscreen button and ignore F11 entry when the compositor omits
fullscreen support. Preserve the exit action for an active stage.

Use the applied window state for the lyrics stage. F11 and the fullscreen
button each send one request. Open lyrics only after fullscreen is confirmed.
If the user collapses a fullscreen stage, wait for the window to leave
fullscreen before lowering the curtain. An ignored request leaves the page
unchanged and the same action can be retried immediately. The host reports
no request ID, so after two seconds a later window-manager change no longer
opens or collapses lyrics on behalf of that request.

While the compositor reports `suspended`, continue processing playback,
library and input events on host wakes. Defer artwork uploads, offscreen
stage rendering and animation requests until the window resumes. Optics
forces a full repaint on resume even when the window size stays the same.

### Verify on Windows 11

With Portico 0.0.6, Wavora publishes the visible drag areas and
maximize button in logical pixels. Portico owns Win32 hit testing and
native move, resize and maximize behavior. Wavora keeps keyboard activation
and button painting. Withdraw the native button when lyrics cover it, and
clear all caption targets while a playlist dialog covers the window.
When maximized, the client fills the monitor work area. Restore returns to
the previous normal rectangle. The window should show a single set
of controls. In the [desktop check](../how-to/build-windows.md#open-the-player),
verify hover over maximize with Snap Layouts enabled, drag across monitors
at different scales, restore from maximized and test Alt+Space. Navigation
and settings buttons should remain clickable throughout.

### Verify on Wayland

1. Launch on GNOME Wayland or another compositor without
   `zxdg_decoration_manager_v1`. Check the three controls, drag,
   double-click and edge resize. Repeat with windowed lyrics open.
   On a touchscreen, drag the margin and a resize edge with one finger.
2. On Tessera, change `window_decorations` under `[ui]` from
   `"borderless"` to `"client-side"` and back with Wavora running.
   Check that the same three controls remain visible in both modes.
   With `WAYLAND_DEBUG=client`, the main window should never send
   `get_toplevel_decoration`.
3. At 150% scale, open a new floating window without saved geometry on
   a 1920 × 1200 output. Check that the close button is visible and
   clickable. Toggle fullscreen and confirm the
   group disappears and returns without displacing the lyrics.
4. On an xdg-shell v7 compositor, tile the window and check each constrained
   edge, free divider and corner. Right-click empty header space and then
   a navigation control. Only the former should request a system menu.
5. Hide and restore a playing window. Verify uninterrupted audio and a
   fresh frame with the current playback position on return.
6. On a touchscreen, use one finger to drag the top margin and resize by
   a free corner. Cancel the gesture and verify the next mouse click
   targets the mouse position.
7. Have the compositor decline fullscreen. Check that F11 preserves the
   current page and that retrying after the policy changes opens lyrics.
   Decline an exit as well and check that the stage remains usable.

## Playback bar

Keep equal space on both sides of Play as the window resizes. The track
summary shares the player surface and highlights on hover. Keep Favorite
outside the track details target. Give the artist priority over the album
when space is tight. If only an album is available, use it as the primary
metadata label.

Clicking the track summary opens the centered Track Info popover (`Band::Popup`,
`surface_raised`). Center the cover, title and `Artist · Album` subtitle at the
top so identity metadata never repeats below, followed by a `kit::segmented`
switch between **Details** and **Lyrics**. Place each tab's metadata rows inside
a borderless recessed `surface` well with left-aligned labels, right-aligned
values, and a single-line ellipsized location row with a trailing copy action.
Lyrics inspection reports source origin (embedded tag or external file), format,
sync timing, optional sidecar path, and a virtualized preview using the lyrics
typeface role.

Shuffle and Repeat One flank the transport. Selecting either switches
directly to that mode. Selecting the active mode restores Sequential.
Keep the seek knob diameter fixed because Optics uses it to map pointer
positions to playback time. Emphasize the rail on hover and drag. Leave
wheel input to the surrounding container. Group Volume and Speed together
and leave extra space before Lyrics, Add to Playlist and Queue when possible.

## Surface Hierarchy

| Role (`Palette`) | Plane | Intended Use | Border | Shadow |
| :--- | :--- | :--- | :--- | :--- |
| `canvas` | Ground | Window backdrop behind shell panels | None | None |
| `surface` | 2D Flow | Navigation, window controls, main content, player bar, queue panel | None | None |
| `surface_card` | 2D Flow | Flat groups within a shell panel, including settings cards and the VFX inspector | None | None |
| `surface_sunken` | 2D Flow | Recessed wells inside `surface` (deeper than both `canvas` and `surface` in both appearances): artwork placeholders, VFX preview, dark EQ deck | None | None |
| `surface_control` | 2D Flow | Subtle tonal fill for resting controls inside `surface`: `Tone::Filled` buttons, format chips, nested settings/folder rows | None | None |
| `surface_selected` | 2D Flow | Selected navigation rows and active list items | None | None |
| `hover` | 2D Flow | Subtle pointer-over wash for interactive rows (queue, menus) | None | None |
| `accent_soft` | 2D Flow | Low-emphasis accent fill for active toggles, lossless badges, active queue item | None | None |
| `surface_raised` | Z Overlay | Floating layers: tooltips, popovers, context menus, toasts, modals | None | Z-band shadow |

The palette derives control fills, foregrounds and selected backgrounds from
the VFX accent using CIE L* lightness targets in linear RGB. Use
`primary_fill` with `on_accent` and `selected_fill` with `accent_ink` for
hover and press states. Selected fills are opaque so their contrast stays
consistent across cards and panels. Inputs stay neutral and lighter than their parent surface in both appearances. The light
EQ deck uses `surface_control` with a brighter graph and darker fader rails.

## Settings layout

Order the tabs as **Interface**, **Library**, **SFX** and **VFX**. Open Interface
on first use and keep the selected tab during the session. Each scrolling tab
has its own scroll position. Put language first in Interface, file locations
in Library under Local storage, and the playback and effects reset in SFX.

The content card applies `settings::PAGE_PAD` on the top, left and bottom. Settings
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
| `Band::Base` / `Band::Chrome` | `elevation_flat()` (`Shadow::NONE`) | Shell cards, navigation, queue panel, player bar, album cards | Flat tonal separation against `canvas` |
| `Band::Tooltip` | `elevation_tooltip()` | Delayed icon tooltips | Light ambient lift; `interactive: false`, `transient: false`, auto-flips above bottom edge |
| `Band::Notify` | `elevation_toast(opacity)` | Playback mode/speed toasts, transient status toasts | Light ambient lift scaled smoothly with toast `opacity` |
| `Band::Popup` | `elevation_popover()` | Volume popover, speed picker, playlist picker, track info popover, context menus | Medium lift; `transient: true` |
| `Band::Modal` | `elevation_modal()` | Confirmation dialogs and blocking overlays | Deep lift above dimmed backdrop |

### Lyrics stage artwork

The floating cover in the airy deck uses one downward shadow from
`Palette::elevation_stage_cover`. The stage background supplies ambient
color. Keep the cover edges free of glow so bright artwork cannot wash out
the background or draw a second outline around the image.

Reserve the full square through play and pause so the title, timeline and
transport stay fixed. With reduced motion enabled, keep the artwork at full
size in both states.

## Component Selection Rules

| Need | Use | Avoid |
| :--- | :--- | :--- |
| Player / toolbar icon toggle | `kit::icon_button` or `kit::frameless_icon_button` (auto-registers delayed tooltip) | Raw `frame.icon` without hit target or tooltip |
| Playlist name | `kit::text_field` with an edit glyph, the shared raised input states and a localized clear action | Bare `frame.field` on the modal surface |
| Search in a collection toolbar | `kit::search_field` (neutral `input_fill` pill with brighter hover and focus states and clear `×`) | Hand-rolled `frame.field` containers without focus/clear feedback |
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
