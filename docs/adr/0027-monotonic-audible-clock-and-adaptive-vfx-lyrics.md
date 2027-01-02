---
id: ADR-0027
title: "Non-Ratcheting Monotonic Audible Clock and Cadence-Adaptive VFX Lyrics"
status: accepted
date: 2027-01-02
scope: domain/wavora-domain, media/wavora-media, app/wavora-app, visuals/wavora-visuals, ui/wavora-ui, platforms/linux, external/wavora-vfx
superseded_by: null
negative_knowledge: true
---

# 0027. Non-Ratcheting Monotonic Audible Clock and Cadence-Adaptive VFX Lyrics

- Status: Accepted
- Date: 2027-01-02
- Deciders: Wavora Maintainers
- Amends: [ADR-0013](0013-unified-av-sync-and-zero-hitch-vfx-lyrics.md)
- Extends: [ADR-0014](0014-psychoacoustic-lyric-anticipation-and-av-sync-calibration.md), [ADR-0015](0015-gpu-particle-pipeline-and-hidpi-vfx-lyrics.md)

---

## Context and Problem Statement

Real-world playback with PipeWire / Bluetooth A2DP latency compensation (ADR-0014) and shader-driven GPU lyrics (`nocturne-glass`, ADR-0015 / ADR-0016) exposed two systemic architectural defects:

1. **Startup, Seek, and Latency-Drain Clock Sawtooth Oscillation**:
   - `wavora-media` emits `AudioEvent::State::Playing` immediately after async `pipeline.set_state(Playing)`, while `Playback::audible_position_ns()` remains pinned at `0` (or the seek target) throughout GStreamer preroll and the downstream `sink_latency_ns` drain window (`220–340 ms` on Bluetooth A2DP). Furthermore, an asynchronous `pw-dump` latency update raising `sink_latency_ns` mid-stream could momentarily reduce `audible_position_ns()`.
   - Meanwhile, `wavora-app`'s `App::handle_audio_event` used `self.position_ms` simultaneously as the **hardware extrapolation anchor** and the **monotonic display floor**, guarding backward jitter `<= BACKWARD_JITTER_GUARD_MS (40 ms)` by writing the unverified wall-clock extrapolation back into `self.position_ms` and resetting `position_synced_at = now`.
   - Because `POSITION_INTERVAL (32 ms) < BACKWARD_JITTER_GUARD_MS (40 ms)`, repeated stationary polls (`position_ms == 0`) produced a closed-loop positive-feedback sawtooth (`0 → 32 → 64 → 0 → 32 → 64 → 0` every ~64 ms, or up to `250 ms → 0` on stalled polls / post-seek settle). Any early first lyric cue (`start_ms ≈ 0`) received oscillating `current_age_sec`, causing repeated size, position, and opacity pulsing until audible audio cleared the latency window.

2. **Rapid-Cadence and Multi-Line Breakdown in GPU VFX Lyrics**:
   - `VfxUniforms` exposed `(current_progress, current_age, prev_age, next_eta)` without cue durations or playback speed, forcing shaders like `nocturne-glass` to hardcode fixed animation windows (`ENTER_DUR = 0.46 s`, `DISSOLVE_DUR = 1.50 s`, `next_ease ∈ [0.14 s, 0.60 s]`). Under rapid cues (`150–400 ms`), active cues never reached full size before teleporting into `prev`, `prev` popped out mid-dissolve, `next` remained invisible or alpha-popped, and particle pools saturated into clutter.
   - `LyricIndex::window` resolved `prev` by `end_ms` rather than `active_until_ms`, causing same-track overlapping cues to vanish between handoff and `end_ms`.
   - `AsyncLyricRasterizer` staged only 1-cue lookahead (`[prev, current, next]`), evicting completed cues immediately on fast advances, while `VfxGpuState::update_lyric_texture` destroyed and recreated 4 MiB Vulkan images on every cue rotation rather than recycling matching-extent textures.
   - `VfxLyricRasterizer::rasterize` shaped text at a fixed font size (`104 / 124 px`) inside `2048 × 512` without vertical overflow fitting, clipping 4+ line cues and causing adjacent 3D planes to collide.

## Decision Drivers

- **Strict Clock Causality & Monotonicity**: Consumers (2D lyrics, GPU VFX shaders, MPRIS, SMTC) must observe a rock-solid monotonic audible clock with zero speculative drift before audible audio begins and zero ratcheting sawtooth on jitter or stalls.
- **Clean Responsibility Boundaries**: Host owns clock truth, multi-cue lookahead, non-clipping atlas fitting, and cue duration metadata; VFX shaders own presentation choreography and cadence-adaptive motion curves.
- **KISS & Backward Compatibility**: Preserve existing ABI v1 rows `0..14` verbatim for precompiled `.spv` shaders while adding duration/speed semantics cleanly in row `15`.

## Decision Outcome

### 1. Separated Hardware Anchor & Display Floor Monotonic Clock (`wavora-media` + `wavora-app`)

- **Intra-Epoch Monotonic Audible Reporting (`wavora-media`)**: Within a single playback epoch, `audio_worker` clamps live `position_ms` against `active.held_position_ms` (reset only on `Load`, `Seek`, or `cross_boundary`), so mid-stream increases in `sink_latency_ns` pause audible advancement cleanly instead of jumping backward.
- **Non-Ratcheting `TransportClock` (`wavora-app`)**:
  - `App` tracks the authoritative hardware anchor (`position_ms`, `position_synced_at`), an explicit `clock_advancing: bool` gate, and a separate `clock_floor_ms: u64` display watermark.
  - `clock_advancing` starts `false` on `Load` (non-continued), `Seek`, `Stop`, and resume-from-pause, and flips to `true` only when a hardware `AudioEvent::Position` poll reports strictly forward progress (`position_ms > prev_anchor`) — or immediately on gapless `AudioEvent::Continued`, where the sink clock is already live.
  - When a stationary poll (`position_ms == prev_anchor`) arrives during preroll, sink-latency drain, or a mid-track stall, `clock_advancing` drops to `false` without mutating the hardware anchor, while `clock_floor_ms = displayed_before.max(position_ms)` prevents any backward display jump even across stalls exceeding `BACKWARD_JITTER_GUARD_MS`.
  - When minor backward poll jitter (`prev_anchor - position_ms <= BACKWARD_JITTER_GUARD_MS`) occurs during steady playback, `position_ms` still updates to the true hardware value while `clock_floor_ms` holds the display value smoothly until the true clock catches up — eliminating anchor ratcheting completely. Only genuine backward seeks (`> BACKWARD_JITTER_GUARD_MS` or explicit `seek_to_ms`) reset `clock_floor_ms`.

### 2. Active-Handoff Domain Window & Additive `i_lyric_durations()` ABI (`wavora-domain`, `wavora-visuals`, `wavora-ui`, `platforms/linux`)

- **`LyricIndex::window` (`wavora-domain`)**:
  - Resolves `prev` and `prev_age_sec` from cues deactivated at `active_until_ms <= pos` (preserving `end_ms` for 2D fade `transitioning()`), ensuring seamless `prev_age_sec = 0.0` handoff even for overlapping same-track cues.
  - Skips zero-active-span cues (`active_until_ms == start_ms`) when selecting `next` and lookahead cues.
  - Populates `prev_duration_sec`, `current_duration_sec`, and `next_duration_sec` (`(active_until_ms - start_ms) * 0.001`) directly on `LyricWindow`, and exposes `LyricIndex::lookahead_after` for multi-cue prefetching.
- **Backward-Compatible Uniform Row 15 (`VFX_UNIFORM_VEC4_COUNT = 16`, `VFX_COMPILER_ABI_VERSION = 9`)**:
  - Appends `i_lyric_durations: [f32; 4]` = `(prev_duration_sec, current_duration_sec, next_duration_sec, playback_speed)` as row 15 of the `64 × 1` `RGBA8_UNORM` uniform texture, exposed in WGSL via `fn i_lyric_durations() -> vec4<f32>`. Existing rows `0..14` (`0..59` texels) remain bit-identical.
- **Vertical Auto-Fit Shaping & Bounded Multi-Cue Lookahead (`wavora-visuals`, `wavora-ui`, `wavora-platform-linux`)**:
  - `VfxLyricRasterizer::rasterize` preserves full `124 / 104 px` sizing for standard 1–2 line cues (single pass) and uses exact 5-step binary search down to an absolute `36 px` floor whenever total block height exceeds `LYRIC_TEX_HEIGHT - 48.0`, preserving maximum legibility with zero bottom clipping even at `130%` typography scale.
  - `build_vfx_lyric_frame` retains a bounded `Arc` slot cache and populates up to 2 extra upcoming cues (`VfxLyricFrame::lookahead`, total 3-cue lookahead: `next`, `next+1`, `next+2`).
  - `AsyncLyricRasterizer::sync_window` tracks the actively executing worker key (`working`) and rebuilds the pending queue in strict `current → next → prev → lookahead` priority order on every frame (eliminating priority inversion when a queued lookahead cue becomes `current`), with staging strictly bounded to active + lookahead keys (`<= 5` cues).
  - `VfxManager` resets persistent GPU particle pools on track metadata or lyric-document generation switches even when `track_pos_sec` delta is `< 150 ms`.
  - `VfxGpuState` recycles evicted `(2048, 512)` `RawGpuImage` objects in a bounded 3-image pool and updates pixel data in place via `upload_all`, eliminating per-cue Vulkan image allocation churn under rapid lyric bursts.

### 3. Cadence-Adaptive Choreography in `nocturne-glass` (`wavora-vfx`)

- **Opening Zero-Start Stability**: When a cue is active from track start (`has_prev == 0` and `track_pos_sec - current_age_sec < 0.02`), `lyrics.wgsl` places it directly in its settled active frame rather than faking a rise from the `next` slot it never occupied.
- **Speed- and Duration-Adaptive Motion Curves**: `lyrics.wgsl` and `particles.wgsl` convert `i_lyric_timing` and `i_lyric_durations` to wall-clock seconds via `playback_speed` and scale `enter_dur`, `next_ease`, `dissolve_dur`, upward clearance `rise`, and particle lifespan/spawn rate smoothly to fit the active cue cadence. Normal songs retain the original lush `0.42 s` entrance and `1.50 s` organic dissolution; rapid cues complete entrance before handoff and finish dissolving cleanly before `prev` slot reuse.

### Invariants & Behavioral Boundaries

- `[INV-SYNC-07] Non-Ratcheting Monotonic Audible Clock`: Within a single playback epoch, `wavora-media` never emits a decreasing audible `position_ms`, and `wavora-app`'s `TransportClock` separates its authoritative hardware anchor from its display floor while gating extrapolation on observed hardware advancement (`clock_advancing`), preventing startup/seek/latency-drain/stall sawtooth oscillation. Verified by unit tests in `wavora-media::audio` and `wavora-app::app::lyrics`.
- `[INV-SYNC-08] Bounded Multi-Cue VFX Lyric Lookahead & Adaptive Duration ABI`: `LyricIndex::window` reports active-slot durations and `active_until_ms` handoff; `VfxUniforms` exposes `i_lyric_durations()` at row 15 without shifting rows `0..14`; `VfxLyricRasterizer` fits dense cues vertically inside `2048 × 512`; `AsyncLyricRasterizer` prefetches bounded multi-cue lookahead; and `VfxGpuState` recycles matching GPU lyric textures in place. Verified by tests in `wavora-domain`, `wavora-visuals`, `wavora-ui`, and `wavora-platform-linux`.

## Consequences

### Positive
- Eliminates startup, post-seek, Bluetooth latency-drain, and underrun clock sawtooth across all consumers (GPU VFX lyrics, 2D lyrics, MPRIS, SMTC).
- Rapid-fire lyrics (150–400 ms per cue) and playback speeds (`0.5×..2.0×`) animate smoothly without unfinished entrance teleports, mid-air dissolve pops, invisible `next` cues, blank raster frames, or Vulkan texture churn.
- Dense 4+ line lyrics never clip vertically out of the `2048 × 512` semantic atlas.

### Negative / Trade-offs
- Transient CPU staging memory during rapid playback increases from at most 3 cues (`12 MiB`) to at most 5 cues (`20 MiB`), strictly evicted on seek/track change; GPU VRAM remains fixed at 3 textures (`12 MiB`).
- Bumping `VFX_COMPILER_ABI_VERSION` from `8` to `9` performs a one-time WGSL SPIR-V cache rebuild on first run.

## Rejected Alternatives & Negative Knowledge

### Alternative A: Delaying `PlaybackState::Playing` Until Audible Audio Clears `sink_latency_ns` (Rejected)
- **Why considered**: Keeping `App` in `Buffering` during preroll and Bluetooth latency would stop extrapolation without changing `TransportClock`.
- **Why rejected**: It delays Play/Pause icon feedback and `request_playback_io` lyric loading by 220–340 ms on Bluetooth, and still fails to prevent ratcheting sawtooth during mid-track stalls, post-seek Bluetooth drain, or dynamic latency changes. Separating transport state from `clock_advancing` solves all four cases cleanly.

### Alternative B: Stateful Particle-Buffer Hack Inside `nocturne-glass` to Smooth Broken Clocks (Rejected)
- **Why considered**: Storing per-cue monotonic timers in `particles.wgsl` storage buffers could mask non-monotonic host timestamps.
- **Why rejected**: Violates single source of truth — every VFX pack and native 2D lyrics would remain broken on a sawtoothing host clock. Fixing the clock once in `wavora-media` + `wavora-app` fixes every consumer permanently.

### Alternative C: Whole-Track Pre-Rasterization or Per-Slot Texture Arrays > 3 on GPU (Rejected)
- **Why considered**: Expanding GPU lyric slots from 3 to 6+ or pre-rasterizing the entire lyric document would eliminate lookahead misses and allow overlapping dissolving lines.
- **Why rejected**: Whole-track rasterization bloats memory (`60–100+ cues × 4 MiB = 240–400 MiB`), spikes CPU on track load, and complicates font-change invalidation. Expanding GPU bindless push-constant slots would break ABI v1 `.spv` compatibility. Bounded 3-cue CPU lookahead + GPU texture recycling + duration-adaptive dissolve solves rapid lyrics cleanly within `12 MiB` fixed VRAM and full ABI v1 compatibility.

## Verification

- `cargo nextest run --workspace` (including new regression tests in `wavora-domain`, `wavora-media`, `wavora-app`, `wavora-visuals`, `wavora-ui`, `wavora-platform-linux`)
- `cargo test --doc`
- `scripts/check-nfr-sync.sh`, `scripts/check-packaging-sync.sh`, `scripts/check-platform-isolation.sh`
- Recompile & pack `nocturne-glass` in `/data/projects/wavora-vfx` and validate all WGSL passes through `compile_pack_shaders`.
