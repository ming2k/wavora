---
id: ADR-0007
title: "Presentation Follows Visible Change, Not Transport State"
status: accepted
date: 2026-11-06
scope: app/wavora-app, ui/wavora-ui, presentation/optics
superseded_by: null
negative_knowledge: true
---

# 0007. Presentation Follows Visible Change, Not Transport State

- Status: Accepted
- Date: 2026-11-06
- Deciders: Wavora Maintainers

---

Amended by: [ADR-0017](0017-playback-pipeline.md) for stage cadence.
The original 30 fps gate below is historical. `StageClock` now targets
60 Hz using whole host frames. See the [performance reference](../reference/nonfunctional.md#performance)
for measured intervals and the current logging format.

## Context and Problem Statement

In an earlier presentation loop, an active audio transport (`Playing`)
requested an unconditional frame present on every display refresh (60–120 Hz)
even when the user was browsing a static content page (Library, Albums,
Playlists, Settings). On shared iGPUs, presenting 60–120 full frames per
second just to redraw an unchanged track list wasted GPU power and caused
visible cursor stutter, even though the only visible changes on a content page
during playback are the 1-second elapsed-time counter and the quantized
timeline playhead.

## Decision Drivers

- Eliminate redundant GPU presents during ordinary background listening.
- Keep elapsed-time labels and the timeline playhead visually crisp with zero
  cumulative drift.
- Cap continuous Visual Stage rendering at 30 fps
  (`VISUAL_STAGE_MIN_INTERVAL = 1.0 / 30.0`).
- Keep presentation scheduling pure and unit-testable in headless `wavora-app`.

## Decision Outcome

1. **Pure Presentation Decision (`wavora_app::app::frame`)**:
   - `FrameSignals::decision()` returns one of three explicit outcomes:
     - `PresentationDecision::Present` — visible state changed; draw and
       present normally.
     - `PresentationDecision::SkipRender` — animation clock is streaming (for
       example, waiting for the next 30 fps stage tick or next quantized
       transport tick), but nothing visible changed this vblank; call
       `portico_window::request_frame_skip_render()`.
     - `PresentationDecision::MarkStatic` — no animation or visible change is
       active; call `portico_window::record_mark_static()` so the host settles
       to quiescence.
2. **Quantized Transport Cadence (`App::update_transport_advance`)**:
   - During playback outside the Visual Stage, a present is due only when:
     - `transport_changed` (play/pause/track switch/seek);
     - elapsed-time text crosses a 1-second boundary
       (`TRANSPORT_TEXT_QUANTUM_MS = 1_000`); or
     - the playhead advances by at least one logical pixel
       (`knob_quantum_ms = ceil(duration_ms / timeline_width_px)`), measured
       against `presented_position_ms` to avoid drift.
   - `App::timeline_ratio()` quantizes `seek_ratio` to the logical pixel grid
     so sub-pixel position deltas produce zero UI damage.
3. **30 fps Visual Stage Gate (`App::tick`)**:
   - When the Visual Stage is active, `dt` accumulates in
     `visual_accumulator` and ticks `visual.update(...)` only when
     `>= VISUAL_STAGE_MIN_INTERVAL` (`1.0 / 30.0`), setting a one-shot
     `visual_frame_changed` flag.
4. **Host Integration (`wavora_ui::runner`)**:
   - Re-arms `request_animation_frame()` only when `streaming` is true, then
     dispatches `PresentationDecision` directly to Optics. Setting
     `WAVORA_LOG_PRESENTS=1` logs 5-second present counts and effective fps
     for live verification.

### Invariants & Behavioral Boundaries

- `[INV-ARCH-07] Presentation Follows Visible Change`: An active audio
  transport must not force an unconditional present on every display refresh;
  presents occur only on visible state change, quantized transport ticks
  (1 s text or ≥ 1 logical-pixel playhead movement), or a 30 fps Visual Stage
  tick. Enforced by `FrameSignals::decision()` and `App::update_transport_advance`
  unit tests in `crates/wavora-app/src/app/`.

## Consequences

### Positive

- Content-page playback drops from 60–120 presents/sec to ~1–2 presents/sec
  (depending on track duration and timeline width), eliminating iGPU
  contention and cursor stutter.
- Visual Stage rendering stays bounded at 30 fps without affecting audio
  analysis responsiveness.
- Idle paused screens settle to 0 presents/sec (`MarkStatic`).

### Negative / Trade-offs

- Any new animated UI element must explicitly signal its animation state into
  `FrameSignals` so it is not skipped on static frames.

## Rejected Alternatives & Negative Knowledge

### Unconditional `request_animation_frame` While `Playing` (Rejected)

- **Why considered**: Trivial host loop implementation.
- **Why rejected**: Forces 60–120 Hz presents on static library pages,
  saturating shared iGPUs and stuttering the desktop cursor.

### Timer-Only 1 Hz Polling During Playback (Rejected)

- **Why considered**: Caps content-page presents at 1 fps.
- **Why rejected**: Causes visible playhead jumps on short tracks where the
  playhead moves multiple logical pixels per second, and delays response to
  user seeks or track transitions.

## Verification

- `cargo nextest run -p wavora-app --lib` (frame decision and quantized
  transport advance tests in `crates/wavora-app/src/app/`)
- `bash scripts/check-nfr-sync.sh` (verifies `STAGE_TARGET_HZ`)
- Interactive check: `WAVORA_LOG_PRESENTS=1 cargo run -- ~/Music`
