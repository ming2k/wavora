# Non-Functional Design

This page explains why Wavora's non-functional requirements look the way
they do — the reasoning, the trade-offs, and the failure modes each one
guards against. For exact values, see the
[Non-Functional Reference](../reference/nonfunctional.md); this page never
states numbers that the reference page does not carry.

## Stage timing on high-refresh displays

The built-in shader and external packs share a 60 Hz target. Running the
stage once per display refresh would double the number of GPU submissions
on a 120 Hz display. A small jitter allowance avoids skipping a frame
when a 60 Hz refresh arrives slightly early.

At 144 Hz, a single update spans either two or three display frames.
The scheduler carries fractional time into the next deadline. Animation
uses the actual elapsed interval so those fractions are counted once.
Measure GPU load on the intended hardware with representative packs.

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
with `synchronous = NORMAL` is the standard trade: readers never block the
writer, a crash loses at most recent transactions but never corrupts.
Schema changes go through versioned `PRAGMA user_version` migrations, so
an old binary opening a new catalog fails explicitly instead of
misreading it.

## Why zero network is a requirement, not a preference

Local-first is Wavora's core promise. A single HTTP client anywhere in the
dependency tree converts "local-first" into "local until update". The
requirement is therefore checked structurally: no network crate appears in
`cargo tree --workspace`, and the check is cheap enough to re-run anytime.
Privacy follows for free: no telemetry, no crash reports, nothing leaves
the machine. All state lives under XDG directories.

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
