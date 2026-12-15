# Non-Functional Design

This page explains why Wavora's non-functional requirements look the way
they do — the reasoning, the trade-offs, and the failure modes each one
guards against. For exact values, see the
[Non-Functional Reference](../reference/nonfunctional.md); this page never
states numbers that the reference page does not carry.

## Why the stage runs at 30 fps, not the display rate

The audio-reactive stage is the only surface that redraws the whole window
continuously while audio plays. Measured on the reference machine, letting
it run at the display's 60 Hz meant the render engine sat 93-99% busy —
a load the desktop compositor competes for on a shared iGPU — and the
120 Hz cursor visibly stuttered. Capping at 30 fps halves that pressure
while remaining imperceptible for ambient music visuals. The cap is a
constant (`VISUAL_STAGE_MIN_INTERVAL`) with the measurement recorded next
to it, so a future change must consciously argue with the data rather than
silently delete the cap.

The wider principle: **performance numbers in this codebase are constants
with recorded motivation, not folklore**. Reversing one requires updating
both the constant and the recorded rationale in the same commit, which
`scripts/check-nfr-sync.sh` enforces mechanically.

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

## Why `unsafe_code = "deny"` everywhere

The codebase is almost entirely safe Rust; the exceptions are FFI edges
into Optics (and one `libc::nice` call). Denying `unsafe` workspace-wide
with explicit, `SAFETY:`-commented allows at those edges keeps the unsafe
surface countable — nine sites — and reviewable line by line. A new
`allow(unsafe_code)` is a review event, not an accident.

## Why documentation routing has three gates

Documentation drifts when it has no enforced home. The three gates (time,
audience, cognitive mode — see
[docs/dev/documentation/routing.md](../dev/documentation/routing.md))
assign every document exactly one location based on what it *is*, not who
wrote it. The non-functional docs follow the split: the reference page is
a lookup table subject to mechanical sync checking; this page is prose
that explains reasoning and may go stale only at the speed of human
re-reading, never silently contradicting the reference page.
