# ADR-0017 Playback, queue transitions and presentation timing

Accepted on 2026-12-24. Retains the audible clock from ADR-0014.

Amends: [ADR-0007](0007-presentation-follows-visible-change.md) for stage scheduling
and [ADR-0013](0013-unified-av-sync-and-zero-hitch-vfx-lyrics.md) for buffering
and position reports.

Extended by: [ADR-0019](0019-mpris.md) for desktop playback control.

Amended by: [ADR-0022](0022-unified-versioned-library-index-and-on-demand-lyrics.md) for on-demand lyric reads without a persistent lyrics cache.

## Decisions

| Problem | Responsibility and decision | Limit or trade-off |
|---|---|---|
| Fixed input frame count | Media reads about 20 ms of source PCM per block and budgets 150 ms of appsrc capacity by bytes per second. | Stretch engines can emit other block lengths. |
| Analysis cost and frequency resolution | The analysis thread shares immutable PCM buffers. A windowed-sinc low-pass filter precedes integer decimation to at most 48 kHz. Analysis uses the latest 40 ms with a 20 ms hop. | A saturated queue drops work and resets filter history across gaps. The playback samples retain their original rate. |
| Playback timing visibility | The sink pad counts forward timestamp gaps over 1 ms and explicit GAP events. GStreamer sink statistics supply dropped buffers where available. Opt-in host logs measure active frame intervals. | Counts span the lifetime of the pipeline. No claim of measuring DAC underruns or GPU completion. |
| Continuous playback | The domain queue selects one successor. A separate worker opens it and decodes its first packet. At unity speed with matching sample rate, channel count and channel mask, the callback can continue at the next PCM frame. | A missing, late, incompatible or actively stretched successor takes the ordinary EOS and reload path. Encoder padding depends on the codec and container. No crossfade is applied. |
| Blocking history and lyric reads | An ordered worker has its own SQLite connection and loads bounded sidecars before taking the WAL writer lock. Every catalog write (including scan batches and `finish_scan`) uses short-lived `BEGIN IMMEDIATE` transactions rather than a scan-wide lock. | Only an external long-running writer can delay history. Sidecar lyrics and playback continue immediately. |
| Uneven high-refresh motion | The stage chooses a whole divisor of measured host cadence and integrates elapsed time. | Some displays render more than 60 updates per second. The app cannot guarantee a physical refresh rate. |
| Container support | Scan, playback and prefetch use the same decoder. Symphonia handles ALAC and the libopus adapter supports mono/stereo Ogg Opus. Multichannel PCM carries a channel mask to GStreamer. | The sink and system mixer determine the final speaker layout. |
| Output visibility | Settings → SFX displays the source, estimated container bitrate, negotiated sink PCM and counters. | Container bitrate includes tags. System mixing, hardware resampling and bit-perfect playback cannot be inferred from sink caps. |

## Playback timing and control sounds

The worker measures position reports and startup stalls with a monotonic
clock. A playhead held at zero for five seconds of playback triggers an
output error. Pausing, loading, seeking or crossing a track boundary resets
the observation window. The [timing constants](../reference/nonfunctional.md#constant-anchors)
also apply when user commands wake the worker early.

The app checks the user's sound preferences. The media worker checks the
current playback state and output backend before playing a sample on a
separate stream. It keeps only the last eligible request in a command batch.
Feedback failures leave the music pipeline running. See
[adjustment sounds](../reference/configuration.md#adjustment-sounds).

## Transition invariants

- The app reserves a monotonically increasing epoch without consuming the
  queue. Queue edits, seeks and mode changes replace that reservation.
- Decoder lookahead may cross a track boundary while the UI is still
  presenting the previous track. PCM timestamps keep increasing. Source
  positions restart at zero and analysis frames carry a generation.
- Only the audible boundary commits the queue. The app checks the reservation
  and current successor before consuming it. A stale handoff triggers a
  normal reload of the new queue decision. Explicit loads supersede old events.
- Bus EOS is authoritative. The fallback requires decoder exhaustion and
  stationary playback. Estimated file duration alone cannot trigger it.

## Verification

Run the media, app, domain and catalog tests with nextest. The regression
fixtures under `crates/wavora-media/tests/fixtures` are 250 ms of stereo
digital silence at 48 kHz, encoded with FFmpeg using `anullsrc` and
`-bitexact` with the libopus and alac encoders. Tests check partial packets,
seek, cancellation, queue order across shuffle cycles, and a single final
EOS for a continuous stream. Recheck with physical outputs after changes to
routing, latency compensation or the sink plug-in.
