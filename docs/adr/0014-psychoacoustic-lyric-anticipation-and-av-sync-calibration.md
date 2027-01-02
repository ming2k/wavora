# ADR-0014: Psychoacoustic Lyric Anticipation, Asymmetric Cue Emphasis, and Unified A/V Sync Calibration

- **Status**: Accepted
- **Date**: 2026-12-22
- **Scope**: `media/wavora-media`, `app/wavora-app`, `i18n/wavora-i18n`, `ui/wavora-ui`
- **Extends**: ADR-0013
- **Extended by**: [ADR-0027](0027-monotonic-audible-clock-and-adaptive-vfx-lyrics.md) for monotonic intra-epoch latency clamping and non-ratcheting clock gating during latency lead-in.

## Context

After ADR-0013 eliminated staircase clock jitter and per-frame lyric rasterization stalls, psychoacoustic and perceptual audit of real playback across wired DACs and Bluetooth A2DP headphones identified two remaining sources of perceived lyric/VFX timing mismatch:

1. **2D Lyric Visual Lag on Contiguous Lines**:
   - `App::anchor_lyric_cue_at` returned early whenever any cue was active (`active.first()`), completely bypassing `ANTICIPATION_MS` on contiguous lyrics (where `cue[i].end_ms == cue[i+1].start_ms`, ~80% of vocal tracks). Combined with a critically damped spring of `OMEGA = 9.5` (~410 ms to 90% settle), lines arrived at the optical focal center 250–350 ms after the singer began.
   - `LYRIC_CUE_FADE_MS = 300 ms` applied symmetrically to both attack and release starting *at* `start_ms`, placing the perceptual brightness inflection 150–220 ms late.
2. **Uncompensated `GstPipeWireSink` & Wireless Audio Sink Latency (Bluetooth A2DP / ANC / HDMI)**:
   - `GstPipeWireSink` inherits directly from `GstBaseSink` (not `GstAudioBaseSink`). Empirical measurement on PipeWire 1.6.8 with BlueZ5 A2DP headphones (`EDIFIER W830NB`) confirmed that **both** `pipeline.query_position()` (equals raw `running_time`) and `GST_QUERY_LATENCY` (`min = 0.00 ms`, `render-delay = 0.00 ms`) fail to report the downstream hardware output latency.
   - Meanwhile, PipeWire's live graph (`pw-dump`, ~12 ms) exposes the exact downstream latency directly on Wavora's `Stream/Output/Audio` node (`minNs + minQuantum + minRate`, e.g. `164.85 ms + 21.33 ms = 186.19 ms` on BlueZ5 vs. `~29 ms` on wired ALSA), and `pipewiresink` posts `GST_MESSAGE_LATENCY` on the bus whenever routes or quantums change.
   - Human audio-visual perception (ITU-R BT.1359 Temporal Binding Window) is strongly asymmetric: visual lead (screen ahead of sound) becomes jarring at just ~25–45 ms, whereas slight visual lag (0–45 ms) feels natural and causal.

### Rejected Alternatives (Occam's Razor)

- **Relying on `sink.query(GST_QUERY_LATENCY)` for `pipewiresink`**: Empirically returns `0.00 ms` on live PipeWire + BlueZ5 pipelines, leaving ~186 ms of visual-before-audio lead uncompensated.
- **Hardcoding per-device/Bluetooth lookup tables**: Fragile and unnecessary when PipeWire's live graph (`pw-dump`) already reports per-node BlueZ5 / ALSA / HDMI latency dynamically.
- **Subtracting PipeWire latency on `GstAudioBaseSink` subclasses (`pulsesink`/`alsasink`)**: Those sinks already account for ringbuffer delay inside `query_position()`; restricting the probe to `pipewiresink` avoids double-compensation.
- **Acoustic Microphone Loopback Auto-Calibration**: Requires microphone permissions, fails in noisy environments or with headphones, and adds substantial OS audio capture complexity. Automatic PipeWire graph latency tracking + a single manual trim slider (`av_sync_offset_ms`) covers 100% of devices cleanly.

## Decision

### 1. Psychoacoustic 2D Lyric Anticipation & Asymmetric Emphasis (`INV-SYNC-05`)

- **Universal Eye-Voice Span Anticipation**: `App::anchor_lyric_cue_at(position_ms)` evaluates `lookahead_ms = position_ms + ANTICIPATION_MS * speed` (`220 ms` wall-clock) uniformly for both gapped and contiguous cues, initiating the scroll glide ~220 ms before the next line's vocal onset while still holding the previous cue through longer instrumental gaps.
- **Snappier Focal Seating**: The critically damped scroll spring natural frequency is raised from `9.5` to `12.5 rad/s` (zero overshoot, ~195 ms to 70% travel, ~310 ms to 90%), so incoming lines seat onto the optical focal center right as the first syllable sounds.
- **Asymmetric Cue Emphasis Fade**:
  - `LYRIC_CUE_ATTACK_MS = 90 ms` (perceptual inflection lands within ~45 ms of vocal onset).
  - `LYRIC_CUE_RELEASE_MS = 280 ms` (gentle, unhurried dim-out as completed lines recede).

### 2. Automatic Hardware Output Latency Tracking + Manual Trim (`INV-SYNC-06`)

- **Automatic PipeWire / BlueZ5 Protocol-Aware Latency Compensation & Psychoacoustic Sweet Spot**: `Playback` listens for `gst::MessageType::Latency` (and `StateChanged → Playing`) on the GStreamer bus and—for `pipewiresink`—triggers a deduplicated, non-blocking background probe (`wavora-pw-latency`) of `pw-dump` to read the live downstream `Input` latency (`minNs + minQuantum * quantum / rate + minRate / rate`) and output transport/codec metadata (`device.api`, `api.bluez5.codec`, `node.name`). For Bluetooth and HDMI outputs, Wavora adds a **+35 ms psychoacoustic causal sweet-spot bias** (`PSYCHOACOUSTIC_SWEET_SPOT_NS`) plus protocol-specific unreported DSP headroom (`OutputTransportProfile`):
  - **Wired / ALSA**: `0 ms` total automatic compensation, including built-in speakers and USB DACs. Skip both reported latency and the sweet-spot bias.
  - **HDMI / DisplayPort**: `+20 ms`
  - **Bluetooth Low-Latency (`aptX LL` / `FastStream` / `LC3` / `Opus`)**: `+35 ms`
  - **Bluetooth `aptX` / `aptX HD` / `aptX Adaptive`**: `+70 ms`
  - **Bluetooth `LDAC`**: `+90 ms`
  - **Bluetooth `SBC` / `SBC-XQ` (or unspecified `BlueZ5`)**: `+0 ms`
  - **Bluetooth `AAC`**: `+115 ms`
  An event-driven `PipeWire` monitor (`pw-dump -m -N`, 0% idle CPU, cleanly terminated on `AudioController::drop`) runs from startup and wakes immediately whenever the user hot-switches default audio outputs (Speakers ↔ Bluetooth ↔ HDMI), connects/disconnects a headset, or changes codecs—updating the shared `live_sink_latency_ns` (rounded cleanly to the 10 ms grid, e.g. `220 ms` for SBC) and waking the UI even while paused or idle. The live breakdown (`OutputLatencySnapshot`) is displayed in **Settings → VFX** (`vfx_inspector`) right beside the live VFX preview viewport.
- **Persisted Additive Visual Trim (`AppConfig::av_sync_offset_ms: i32`)**: Default `0 ms`, clamped to `-400..=600 ms` (`10 ms` step), added strictly on top of the auto-detected protocol offset. The asymmetric `-400..+600 ms` range eliminates dead zones: negative advance cannot exceed the physical `appsrc` (150 ms) + auto-latency lookahead horizon, whereas positive delay cleanly covers high-latency Bluetooth/TV/AVR sinks via `pending_analysis`.
  - **Positive (`+N ms`)**: Delay visuals & lyrics further relative to the audio stream.
  - **Negative (`-N ms`)**: Advance visuals & lyrics relative to the audio stream.
- **Single-Source Propagation**:
  - `App::smooth_position_ms()` applies `av_sync_offset_ms * playback_speed` (leaving raw transport `position_ms` / seek bar intact), keeping **2D lyrics**, **GPU VFX lyrics**, and **VFX `iTime.w`** locked to the exact same audible timeline.
  - `AudioController::set_av_sync_offset_ms(i32)` propagates the offset lock-free (`AtomicI32`) to `Playback::analysis_at`, shifting the strictly causal leading-edge feature pop target by `-av_sync_offset_ns * speed` (zero speculative positive lead, so visuals never precede audible sound).
- **Borderless VFX Studio Surface**: Exposed in **Settings → VFX** (`visuals.rs`) alongside the live VFX Viewport Port, explicitly displaying the detected transport/codec profile, auto-applied baseline ms, user additive trim (`-400..+600 ms`), and effective total ms (ADR-0009 compliant).

## Consequences

- Wired listeners get crisp, zero-sluggishness 2D lyric seating and emphasis on both contiguous and gapped songs at `0 ms` default.
- Bluetooth / wireless / HDMI listeners can dial in a single `+100..+250 ms` offset once in Settings → SFX and achieve locked-in synchronization across 2D lyrics, GPU 3D lyrics, and audio-reactive VFX simultaneously.
