# ADR-0013: Unified Audible Clock, Lookahead-Aligned A/V Sync, and Zero-Hitch VFX Lyrics

- **Status**: Accepted
- **Date**: 2026-12-22
- **Scope**: `domain/wavora-domain`, `media/wavora-media`, `app/wavora-app`, `visuals/wavora-visuals`, `ui/wavora-ui`
- **Extends**: ADR-0010, ADR-0011

Amended by: [ADR-0017](0017-playback-pipeline.md) for buffering and timing, and [ADR-0027](0027-monotonic-audible-clock-and-adaptive-vfx-lyrics.md) for non-ratcheting monotonic clock gating, multi-cue lookahead, and GPU lyric texture recycling.
The worker now measures the 32 ms position interval with a monotonic clock.
The two-tick cadence below describes the original implementation.

## Context

End-to-end profiling and architectural review of Wavora's playback, SFX (`DspChain`), audio analysis (`wavora-audio-analysis`), and GPU VFX / timed lyrics pipelines revealed four compounding sources of perceived audio-visual lag ("half a beat behind"):

1. **Split Playback Clocks & Divergent Lyric Offset Semantics**:
   - Native 2D lyrics read `App::smooth_position_ms()` (display-rate extrapolated playhead), whereas GPU VFX lyrics (`build_vfx_lyric_frame` and `track_pos_sec`) read the raw `App::position_ms` integer updated only every ~96 ms (6 × 16 ms audio worker ticks), introducing 0–96 ms of staircase lag and jitter.
   - `LyricsDocument::active_cue_indices` applied `doc.offset_ms`, while `build_vfx_lyric_frame` subtracted unshifted `cue.start_ms` / `end_ms`, allowing 2D and GPU lyrics to disagree whenever a `.ttml` sidecar declared a non-zero offset.
2. **Uncompensated Visual Pipeline Latency & Oversized `appsrc` Buffer**:
   - `wavora-analysis` already runs asynchronously ahead of the audio sink inside `appsrc`'s buffer window, but `Playback::analysis_at` popped feature frames at `frame.position_ns <= playhead_ns` with zero compensation for the ~30–45 ms render/compositor/scanout delay between GPU dispatch and photons hitting the eye.
   - `appsrc` buffered ~300 ms of PCM, adding unnecessary sluggishness to real-time SFX (EQ / stereo width / speed) slider feedback.
3. **Coupled Attack & Release Smoothing in `AudioConditioner`**:
   - Scaling both attack and release time constants by the same `tau_scale` (`smoothing = 0.65` → `tau_scale ≈ 1.12`) slowed bass/energy/loudness attack to ~56–90 ms. Human rhythm perception locks onto transient **attack**, while visual fluidity depends on **release**.
4. **Per-Frame Redundant CPU Lyric Rasterization & Non-Rotating GPU Slots**:
   - `VfxManager::render_active_pack` invoked `VfxLyricRasterizer::rasterize` for `prev`, `current`, and `next` on **every rendered frame** (allocating and rasterizing `3 × 1024×256×4 ≈ 3 MB` on the render thread at 60 fps) before `VfxGpuState::update_lyric_texture` checked whether the cue `key` had changed.
   - On cue transitions, `VfxGpuState` compared keys per fixed slot rather than migrating existing GPU textures across `next → curr → prev`, causing unnecessary synchronous GPU image allocations and uploads.

### Rejected Alternatives (Occam's Razor)

- **Whole-Track Lyric Pre-Rasterization**: Pre-rendering all 60–100 cues on track load costs 60–100 MB of memory/VRAM, causes track-switch CPU spikes, and requires full invalidation on font or layout changes. A 3-slot rotating GPU cache with 1-cue asynchronous lookahead achieves the same 0 ms transition latency with a constant 3 MB footprint.
- **Offline Whole-Track Audio Feature Precomputation**: Pre-analyzing source files offline breaks causal consistency between real-time SFX (EQ, stereo width, time-stretch) and VFX visuals, while adding disk cache invalidation complexity. The live `appsrc` lookahead window (~150 ms) already provides ample headroom for asynchronous real-time analysis.
- **Multi-Clock PLL / Kalman Filtering**: Local file playback has no network jitter; a monotonic hardware-anchored `PlaybackClock` with linear extrapolation achieves sub-millisecond display-rate precision.

## Decision

### 1. Single Authoritative Lyric Window & Audible Clock (`INV-SYNC-01`)

- **Domain SSOT**: `LyricsDocument::resolve_lyric_window(position_ms)` in `wavora-domain` is the single source of truth for resolving `prev`, `current`, and `next` cue indices, normalized progress, elapsed/age timings, and next-cue ETA with `doc.offset_ms` applied uniformly. Both 2D and GPU VFX consumers derive from the same semantics.
- **Unified Display-Rate Audible Clock**: `App::smooth_position_ms()` (anchored to the GStreamer hardware playback clock + `PlaybackSpeed`, frozen when paused, re-anchored on live speed changes, and guarded against `≤ 40 ms` backward poll jitter while honoring real seeks immediately) drives **all** visual lyric consumers—both native 2D lyrics and GPU VFX (`build_vfx_lyric_frame` and `iTime.w`).
- **Epoch-Fenced Timeline & Seek Settling**: `AudioController::{load, seek}` return a `#[must_use]` monotonic `timeline_epoch: u64` echoed on `AudioEvent::{Position, EndOfStream}`. `App::handle_audio_event` discards any event with `epoch < self.position_epoch`, preventing buffered pre-seek/pre-load polls or EOS from reverting optimistic UI jumps. On the worker side, consecutive queued `Seek` commands coalesce to the latest target, `Playback::query_position_ms()` returns `Option<u64>` (retaining `held_position_ms` on `None` instead of fabricating `0`), and flushing seeks suppress position emission until GStreamer posts `AsyncDone` (or a 500 ms safety fallback).

### 2. Lookahead-Aligned Audio Analysis & Responsive `appsrc` Budget (`INV-SYNC-02`)

- **Zero-Latency Real-Time SFX**: `DspChain` (Preamp → 10-band IIR Biquad EQ → Mid/Side Width → Zero-Lookahead Soft Limiter) remains strictly real-time and in-place before `appsrc`.
- **Tightened `appsrc` Buffer**: `appsrc` `max-bytes` is reduced from 300 ms to **150 ms** (~7 buffers of 1,024 frames at 44.1/48 kHz), halving real-time SFX/speed control latency while preserving >3× headroom over the 2,048-frame (~46 ms) analysis window.
- **Strict Causality in Analysis Timestamping (Amended by ADR-0014)**: `AnalysisJob` is stamped at the **leading edge (newest sample)** of the analysis window (`source_frame - latency_frames`) rather than its midpoint, and `Playback::analysis_at` defaults to **0 ms speculative visual lead** (strictly `frame.position_ns <= playhead_ns - av_sync_offset_ns * speed`). Because real audio sinks (PipeWire/PulseAudio/DAC) already add ~15–40 ms downstream of `query_position()`, adding midpoint shift (`-21 ms`) + speculative positive lead (`+35 ms`) caused visuals to fire 55–80 ms *before* audible sound, violating human causal perception (ITU-R BT.1359).
- **Higher-Cadence Position Sync**: The audio worker publishes `AudioEvent::Position` every 2 ticks (~32 ms instead of ~96 ms) while playing, keeping the hardware clock anchor tightly bound with negligible CPU overhead.

### 3. Decoupled Attack / Release Perceptual Conditioning (`INV-SYNC-03`)

- In `AudioConditioner` (`crates/wavora-visuals/src/vfx/conditioning.rs`):
  - **Attack** time constants are fast and decoupled from `smoothing` (`onset` near-instant `4 ms`, `bass` `12 ms`, `energy/mid/treble` `15 ms`, `spectrum` `12 ms`, `loudness` `20 ms`), ensuring drum hits and vocal transients register on the exact frame.
  - **`smoothing`** (`0.0..=1.0`) scales **Release** decay and `PitchVisualTracker` melodic glide (`release_tau_scale = 0.25 * 10^smoothing`), preserving silky, flicker-free visual motion without delaying rhythmic impact.

### 4. Zero-Hitch 3-Slot GPU Lyric Reuse & Single-Worker Async Lookahead (`INV-SYNC-04`)

- **GPU Slot Migration & Truthful Residency Flags**: `VfxGpuState` maintains `lyric_slots: [Option<(u64, RawGpuImage)>; 3]`. Whenever active cue keys change, `VfxGpuState::sync_lyric_slot_keys` first migrates any already-resident `RawGpuImage` matching a target `key` across slots (e.g., `next → curr`, `curr → prev`) with zero allocation, zero CPU work, and zero VRAM upload. Shader uniform `i_lyric_flags[0..3]` reports actual GPU residency (`lyric_slot_resident`) so shaders never sample an unready fallback slot as valid text.
- **Prioritized Latest-Wins Background Rasterizer**: `AsyncLyricRasterizer` owns a single persistent background thread (`wavora-lyric-raster`) fed by a latest-wins prioritized mailbox (`current → next → prev`). Rapid timeline scrubbing immediately preempts obsolete cues instead of building a FIFO backlog, and `VfxManager::has_pending_lyric_raster()` keeps frame dispatch armed until in-flight rasters upload (ensuring paused seeks repaint immediately).
  - Bounded memory invariant: at most 3 GPU lyric textures (`3 × 1024×256×4 ≈ 3 MB` VRAM) and 1 worker thread at all times.

## Consequences

- **Audio-Visual Tightness**: Eliminating the 0–96 ms staircase clock, coupling 35 ms visual-pipeline lead with `appsrc` lookahead, and decoupling fast attack from fluid release removes ~120–200 ms of systemic perceptual lag.
- **Render-Thread Efficiency**: Removing per-frame 3 MB CPU lyric rasterization eliminates a major source of frame-time jitter on the Lyrics/VFX stage while keeping memory strictly bounded to 3 textures.
- **Long-Term Evolvability**: Clean separation of concerns across `wavora-domain` (lyric time semantics), `wavora-media` (hardware clock & lookahead analysis), `wavora-visuals` (conditioning & async 3-slot GPU textures), and `wavora-ui` (thin consumer of unified audible time) makes future hardware latency calibration (e.g., per-device Bluetooth offset) a single additive parameter.
