# Non-Functional Design

This page explains why Wavora's non-functional requirements look the way
they do — the reasoning, the trade-offs, and the failure modes each one
guards against. For exact values, see the
[Non-Functional Reference](../reference/nonfunctional.md); this page never
states numbers that the reference page does not carry.

## Stage timing on high-refresh displays

The stage follows the measured host cadence. A fixed 60 Hz deadline on
a 144 Hz display alternated between two and three display frames. A whole
stride of two gives evenly spaced 72 Hz updates on that display. Hysteresis
limits changes near a threshold. Actual elapsed time drives motion even
when a frame arrives late. Measure GPU load with representative packs.

## Why the format list lives in code and nothing else

Wavora once shipped a desktop integration that claimed `audio/opus` while
the decoder stack (symphonia 0.5.x) had no Opus decoder — a promise to
every file manager on the system that the app could not keep. The
architectural response is not "be careful next time" but structural: the
set of supported formats is one constant in `wavora-media`
(`SUPPORTED_AUDIO_EXTENSIONS`), and every surface that must agree with it
is either derived from it or guarded against it:

- the .desktop `MimeType=` line (guarded by `packaging_sync` tests and a
  compile-free shell script);
- the MIME mapping (`mime_types_for_extension`, guarded by unit tests);
- the reference documentation (guarded by the anchor table).

Adding a format is therefore a mechanical procedure: extend the constant,
extend the MIME mapping, regenerate the desktop line, update the reference
table. Forgetting a step fails CI. This is
[ADR-0001](../adr/0001-code-as-single-source-of-truth.md).

## Why the scanner hashes 30 seconds, not the whole file

The PCM signature exists to reconnect moved/renamed files to their
durable identity, not to identify content absolutely. The fuzzy matcher
needs at least `MIN_FUZZY_MATCH_SECONDS` (20.0 s) of comparable audio at
0.8 coverage; 30 seconds leaves real headroom while cutting decode and FFT
work per cold-scanned file by 3× versus the earlier 90-second window.
Cold scans are the one workload that saturates every core at startup, so
the window directly bounds user-visible startup latency. The scanner also
drops its workers to background CPU and I/O priority (`nice(10)` +
`IOPRIO_CLASS_IDLE`) so politeness does not depend on scheduling luck.

## Why persistence is SQLite with WAL

The catalog is the durability boundary: identities, playlists, and play
history must survive crashes without fsync-per-write cost. WAL journaling
with `synchronous = NORMAL` lets readers see committed snapshots during
writes. A power loss can discard recent commits. Wavora checks
`PRAGMA user_version` before using the catalog and rejects unsupported
versions. Optional v2 metadata can live in additional tables when existing
readers can ignore them, as described in [ADR-0012](../adr/0012-playlist-automation.md).

## Offline playback and desktop integration

Wavora keeps its catalog and preferences in [per-user directories](../reference/configuration.md#file-locations)
and requires no network service for playback. The player has no telemetry
or crash reporting client. Desktop media controls expose information about
the selected track to the local session. Linux MPRIS also publishes
[plain-text lyrics](../reference/lyrics-format.md#desktop-lyrics-over-mpris).
Fetching build dependencies and accessing a user-selected network share
can still require a network connection.

## Native boundaries

The workspace denies unsafe code by default. Optics calls need explicit
exceptions where Rust hands a pointer to the native API. For example,
the GPU image descriptor has no byte count, so the Rust wrapper checks
the size of an RGBA8 image before passing the buffer to Optics.

## Why documentation routing has three gates

Documentation drifts when it has no enforced home. The three gates (time,
audience, cognitive mode — see
[ADR-0004](../adr/0004-docgov-decoupling-and-documentation-topology-modernization.md))
assign every document exactly one location based on what it *is*, not who
wrote it. The non-functional docs follow the split: the reference page is
a lookup table subject to mechanical sync checking; this page is prose
that explains reasoning and may go stale only at the speed of human
re-reading, never silently contradicting the reference page.
