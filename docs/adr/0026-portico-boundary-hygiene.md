---
id: ADR-0026
title: "Portico framework boundary hygiene and safe primitive adoption"
status: accepted
date: 2027-01-02
scope: wavora, wavora-platform, wavora-ui, platforms/windows
superseded_by: null
negative_knowledge: true
---

# 0026. Portico framework boundary hygiene and safe primitive adoption

- Status: Accepted
- Date: 2027-01-02
- Deciders: Wavora Maintainers
- Extends: [ADR-0024](0024-desktop-platform-integration.md), [ADR-0025](0025-platform-isolation-and-dip-boundaries.md)

---

## Context and Problem Statement

An architectural audit of the boundary between Wavora and its underlying native
application framework (`portico`, specifically Portico ADR-0007 and ADR-0008)
identified eight concrete boundary violations where Wavora was compensating for
missing framework mechanisms with workarounds, duplicated platform logic, or raw
FFI `unsafe` calls:

1. **Duplicate CSD gesture state machine on Wayland**: `wavora-ui` maintained a
   full `window_chrome::Gestures` `.on_event` interceptor (resize borders, edge
   cursors, double-click maximize/restore, right-click window menu, and drag
   detection) solely because Portico's caption regions originally applied only to
   Win32.
2. **Win32 AUMID & active-window polling workarounds**: `wavora-platform-windows`
   called `SetCurrentProcessExplicitAppUserModelID` itself and polled
   `GetActiveWindow()` / `GetWindowThreadProcessId()` inside `Session::publish`
   because Portico did not apply `Config::app_id` on Win32 or expose the created
   `HWND` via `StartHost`.
3. **Global scrollbar theme mutation (`0.0001` px hack)**: Opening the immersive
   Lyrics curtain overwrote the entire frame theme's `scrollbar_width` to
   `0.0001` and forced transparent scrollbar colors/auto-hide off because
   Portico lacked a per-scroll-area `ScrollbarPolicy::Hidden` primitive.
4. **Opaque backdrop masking on custom faders**: `kit::slider`,
   `kit::vertical_slider`, and `equalizer::console_vertical_fader` painted an
   opaque `opts.backdrop` rectangle on top of Portico's default slider skin and
   hardcoded `FADER_CAP_TRAVEL_EXTENT = 14.0` because Portico lacked
   `SliderOpts::{knob_size, custom_paint}`.
5. **Image node-churn ABA workaround**: `kit::artwork` wrapped every cover image
   in `frame.push_id_int(texture.revision)` and raw `unsafe frame.image_rounded`
   because Portico lacked an `ImageBuilder::revision(u64)` content key.
6. **Rogue tooltip OS thread & thread-local focus mirrors**: `kit.rs` spawned a
   dedicated `wavora-tooltip-timer` OS thread + `Condvar` instead of using
   Portico's `schedule_wake_ms`, and maintained `SLIDER_FOCUSED` /
   `FOCUSED_INPUT_ID` thread-locals instead of querying Portico's authoritative
   focus state (`frame.focused_role()` / `frame.is_focused()`).
7. **Raw `unsafe` FFI escapes in `wavora-ui`**: Seven `#[allow(unsafe_code)]`
   blocks bypassed `wavora-ui`'s `unsafe_code = "deny"` lint to call
   `portico_ui_set_focus`, `portico_ui_text_scale`, `portico_ui_place_hovered`,
   `frame.image_rounded`, `Ui::with_device`, and `Snapshot::submit`.
8. **Duplicated ABI checker and Optics build-script coupling**: `runner.rs`
   hand-rolled a 4-library ABI check instead of delegating to Portico, while
   `wavora-ui/build.rs` and root `build.rs` depended on `optics-build` solely to
   relay Portico's rpaths.

## Decision Drivers

- **Mechanism in Portico, Policy in Wavora**: Portico owns generic OS/windowing
  mechanisms, safe Rust wrappers, and UI interaction/layout primitives; Wavora
  owns its music-domain workflows, bespoke visual design system, and product
  composition.
- **Zero workaround debt (Break Clean)**: Once Portico provides the proper
  mechanism (Portico ADR-0007 and ADR-0008), Wavora removes the workaround
  completely rather than carrying compatibility shims or dual paths.
- **KISS and Occam's Razor**: Adopt only Portico primitives that genuinely
  eliminate complexity or duplication; keep superior domain/ecosystem tools
  where Wavora's needs diverge from Portico's generic abstractions.
- **Zero `unsafe` in presentation code**: `wavora-ui` should uphold
  `unsafe_code = "deny"` without module-level opt-outs.

## Decision Outcome

Wavora adopts the Portico ADR-0007 and ADR-0008 boundary contracts across
`wavora-platform`, `wavora-platform-windows`, `wavora-ui`, and root build
configuration:

1. **Unified declarative CSD via Portico**:
   - `window_chrome.rs` deletes `Gestures`, `resize_edge`, `cursor`,
     `DOUBLE_CLICK`, and `Action::{Move, Resize}`.
   - `window_chrome::publish_caption` publishes client drag rects, maximize
     button rect, and resize border width (`EDGE`) via
     `portico_app::window::window_set_caption_regions_with_border` (and
     `window_clear_caption_regions` when client decorations are inactive).
   - `runner.rs` removes `.on_event(...)` CSD interception and manual resize
     edge cursor tracking; Portico handles resize cursors, interactive
     resize/move, double-click maximize/restore, and right-click system menus
     uniformly on Win32 and Wayland.
2. **Explicit native surface handoff for platform adapters**:
   - `wavora_platform` adds OS-neutral `NativeWindowHandle` (`Win32`, `Wayland`,
     `Other`) and a default no-op `MediaSession::attach_window(&mut self, window)`.
   - `runner.rs` reads `host.native_surface()` inside `.on_start` and forwards
     the handle to the active `MediaSession` without OS `#[cfg]` checks.
   - `wavora-platform-windows` deletes `SetCurrentProcessExplicitAppUserModelID`
     (delegated to Portico `Config::app_id`) and `GetActiveWindow` /
     `GetWindowThreadProcessId` polling, attaching SMTC directly to the
     supplied `HWND` on Portico's documented Win32 COM STA UI thread.
3. **Per-scroll-area `ScrollbarPolicy::Hidden`**:
   - `ui/mod.rs` deletes the global `.with_scrollbar_width(0.0001)` frame theme
     mutation when the Lyrics curtain opens.
   - `ui/lyrics.rs` applies `.scrollbar(ScrollbarPolicy::Hidden)` directly to
     the timed and plain lyrics scroll areas.
4. **Custom-painted faders without opaque backdrop masking**:
   - `kit::FaderOpts` drops `backdrop: Color`; `equalizer::console_vertical_fader`
     drops its `backdrop` parameter.
   - All custom hardware faders use `frame.slider_response(...)` with
     `SliderOpts { knob_size, custom_paint: true, .. }`, eliminating opaque
     backdrop masks while preserving exact knob travel alignment, accessibility
     semantics, and scroll-wheel non-hijacking.
5. **Safe `ArtworkTexture` and revision-keyed image rendering**:
   - `ArtworkTexture` wraps `Rc<portico_app::gfx::Image>` paired with a
     monotonic `revision: u64`.
   - `kit::artwork` renders through `frame.picture(texture.image()).revision(texture.revision).size(size, size).corner_radius(round).show()`,
     removing `unsafe frame.image_rounded` and `frame.push_id_int(revision)`
     node churn.
6. **Event-loop-native tooltip wakeup and authoritative focus queries**:
   - `kit.rs` deletes the `wavora-tooltip-timer` OS thread and `Condvar`,
     recording the remaining hover-dwell delay for `runner.rs` to fold into
     `portico_app::window::schedule_wake_ms`.
   - `kit.rs` deletes `SLIDER_FOCUSED` and `FOCUSED_INPUT_ID`; `runner.rs` and
     `ui/mod.rs` query `frame.focused_role()` (`A11yRole::Slider`,
     `A11yRole::TextField | A11yRole::TextArea`) directly, and `kit::text_field`
     queries `frame.is_focused(...)` and clears focus via `frame.clear_focus()`.
7. **Zero-`unsafe` UI & compositor integration**:
   - `stage_compositor.rs` and `ui/tests.rs` adopt safe `Ui::with_device(device)`
     and `Snapshot::submit(&session)`.
   - `ui/mod.rs` adopts `frame.text_scale()`, `player.rs` adopts
     `frame.place_hovered(...)`, and `compose::place_hovered` is deleted.
   - `ui/settings/typography.rs` normalizes URI decoding to
     `wavora_media::file_uri_to_path` matching every other UI screen.
8. **Framework ABI verification, unified `FramePolicy`, and `portico-build`**:
   - `runner.rs` delegates native library ABI verification to
     `portico_app::verify_abi()` and replaces separate static/skip calls with
     `portico_app::window::set_frame_policy(FramePolicy::{Present, Skip, Static})`.
   - `wavora-ui/build.rs` and root `build.rs` switch from `optics-build` to
     `portico-build::relay_deps(...)`, reserving `optics-build` exclusively for
     crates that directly link `optics-gfx` (`wavora-visuals`,
     `wavora-platform-*`).

### Invariants & Behavioral Boundaries

- `[INV-PORTICO-01]` **Zero `unsafe` in `wavora-ui`**: `crates/wavora-ui`
  compiles with `unsafe_code = "deny"` and zero `#[allow(unsafe_code)]`
  overrides across all production and test modules.
- `[INV-PORTICO-02]` **No app-side CSD gesture loop or OS HWND polling**:
  `wavora-ui` declares CSD regions via `window_set_caption_regions_with_border`
  with no `.on_event` CSD gesture handler, and `wavora-platform-windows` binds
  SMTC exclusively to the handle delivered via `MediaSession::attach_window`.

## Consequences

### Positive
- Eliminates all seven `#[allow(unsafe_code)]` blocks in `wavora-ui`, one
  always-live background OS thread (`wavora-tooltip-timer`), two focus-mirror
  thread-locals, and ~200 lines of duplicated CSD gesture logic.
- Restores single-source ownership: Portico owns cross-platform window
  mechanics and safe FFI invariants; Wavora owns domain logic, visual identity,
  and platform-specific desktop integrations.
- Windows SMTC attaches reliably even when Wavora launches unfocused or
  minimized, with zero `GetActiveWindow` polling or duplicate AUMID setup.
- Custom sliders work over translucent or tonal surfaces without needing an
  opaque parent-backdrop color parameter.

### Negative / Trade-offs
- Portico 0.0.9 is the first release with the ADR-0007 and ADR-0008 APIs
  used here. Pin the app and build crates together and match the native SDK,
  as described in [ADR-0024](0024-desktop-platform-integration.md).

## Rejected Alternatives & Negative Knowledge

### Migrate Wavora playback from GStreamer to `portico-audio` (Rejected)
- **Why considered**: Portico ships a lightweight audio output library.
- **Why rejected**: Wavora requires Gapless decoding across FLAC/ALAC/Opus/MP3/AAC,
  real-time 15-band parametric EQ, stereo-width DSP, ReplayGain, PipeWire/BlueZ5
  latency introspection, and WASAPI exclusive/shared recovery. Rebuilding a
  media pipeline on a raw PCM sink would violate KISS and introduce massive
  maintenance burden.

### Migrate Wavora XDG/config paths from `directories` to `portico-platform::AppDirs` (Rejected)
- **Why considered**: Portico exposes cross-platform application directory lookup.
- **Why rejected**: `wavora-app` and `wavora-media` are pure Rust headless
  crates with zero C/Portico linkage, allowing fast CLI/library tests without
  native build artifacts. Linking `portico-platform` into core crates would
  break that isolation for zero benefit over `directories`.

### Adopt Portico `patterns.h` widgets for Wavora's visual chrome (Rejected)
- **Why considered**: Portico provides pre-composed dialogs, tabs, and menus.
- **Why rejected**: Per [ADR-0009](0009-borderless-tonal-ui-and-elevation.md),
  Wavora maintains a bespoke borderless tonal design system. Portico follows
  Mechanism-over-Policy: `patterns.h` is optional convenience for tools, never a
  mandatory styling layer.

### Push Wavora's tooltip hover-dwell choreography into `portico_ui_theme` (Rejected)
- **Why considered**: Eliminating Wavora's tooltip timer thread initially raised
  the question of moving warm-window dwell scheduling into Portico.
- **Why rejected**: Tooltip choreography (450 ms dwell, 300 ms warm-switch
  window, bottom-edge clearance flipping, curtain dismissal) is product UX
  policy. Keeping the small pure state machine in Wavora and driving its wakeup
  through Portico's existing `schedule_wake_ms` timer removes the OS thread
  without bloating Portico's theme struct.

## Verification

- `bash scripts/check-platform-isolation.sh` verifies `[INV-PLAT-01]` and
  `[INV-PLAT-02]` remain intact with zero OS `#[cfg]` leakage in `wavora-ui`.
- `cargo clippy --workspace --all-targets -- -D warnings` enforces
  `unsafe_code = "deny"` across `wavora-ui` (`[INV-PORTICO-01]`).
- `cargo nextest run --workspace` verifies `tests/optics_pin.rs`, ABI checks,
  tooltip wake scheduling, hidden lyrics scrollbars, custom-painted faders,
  focused-role shortcut gating, and caption geometry unit tests.
