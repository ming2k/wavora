# Non-Functional Reference

This page lists Wavora's non-functional requirements (NFRs) as verifiable
facts: the constants that enforce them, the files that define those
constants, and the acceptance criteria a change must keep true. It is the
lookup companion to [Non-Functional Design](../explanation/nonfunctional-design.md),
which explains why each requirement exists.

The rule that governs this page: **code is the single source of truth**. A
number stated here exists because a constant in source defines it. When a
constant changes, this page must change in the same commit;
`scripts/check-nfr-sync.sh` fails the build otherwise (see
[ADR-0001](../adr/0001-code-as-single-source-of-truth.md)).

## Constant Anchors

The NFR guard checks numeric values against the listed Rust constants.
The packaging guard checks MIME registrations against the media crate.

| Constant | Value | File |
|---|---|---|
| `VISUAL_STAGE_MIN_INTERVAL` | `1.0 / 60.0` | `crates/wavora-app/src/app/mod.rs` |
| `FRAMES_PER_BUFFER` | `1_024` | crates/wavora-media/src/audio.rs |
| `SPECTRUM_BANDS` | `32` | crates/wavora-audio-analysis/src/lib.rs |
| `SIGNATURE_SECONDS` | `30` | crates/wavora-media/src/library.rs |
| `MIN_FUZZY_MATCH_SECONDS` | `20.0` | crates/wavora-media/src/library.rs |
| `MIN_FUZZY_MATCH_COVERAGE` | `0.8` | crates/wavora-media/src/library.rs |
| `MAX_FUZZY_MATCH_SCORE` | `6.0` | crates/wavora-media/src/library.rs |
| `SUPPORTED_AUDIO_EXTENSIONS` | `["aac", "flac", "m4a", "mp3", "oga", "ogg", "wav"]` | crates/wavora-media/src/library.rs |
| `SUPPORTED_AUDIO_MIME_TYPES` | `["audio/aac", "audio/flac", "audio/mp4", "audio/mpeg", "audio/ogg", "audio/wav", "audio/x-m4a"]` | crates/wavora-media/src/library.rs |

## Format Support

`SUPPORTED_AUDIO_EXTENSIONS` in `wavora-media` is the single source of
truth for what Wavora claims to open. The .desktop `MimeType=` line and the
MIME mapping are derived from it; `crates/wavora-media/tests/packaging_sync.rs` and
`scripts/check-packaging-sync.sh` fail the build on drift in either
direction.

| Extension | MIME type(s) |
|---|---|
| `.aac` | `audio/aac` |
| `.flac` | `audio/flac` |
| `.m4a` | `audio/mp4`, `audio/x-m4a` (legacy alias) |
| `.mp3` | `audio/mpeg` |
| `.oga` / `.ogg` | `audio/ogg` |
| `.wav` | `audio/wav` |
| `.opus` | not supported — symphonia 0.5.x has no Opus decoder |

## Performance

**Rendering.** The stage targets 60 updates per second with 1 ms of
scheduling tolerance. The clock carries timing error between frames and
passes only the time since the previous tick to the renderer. The
`visual_stage_gate_preserves_elapsed_time_at_different_refresh_rates` test
checks cadence and accumulated time. GPU throughput depends on hardware,
resolution, render scale and the selected pack.

**Library events.** `drain_library_events` drains pending events without
a fixed event limit. `apply_library_events` groups observations at scan
session boundaries so each page shares one catalog reconciliation pass.

**Audio I/O granularity.** The media crate submits buffers of 1,024 frames
(`FRAMES_PER_BUFFER`). A stop command drops the playback pipeline.

**Scan politeness.** Scan workers drop to background CPU and I/O priority:
`nice(10)` on POSIX plus `IOPRIO_CLASS_IDLE` on Linux (the media crate).
The startup cold scan may use every core, but must not compete with
foreground work.

**Signature cost bound.** PCM signatures hash at most the first 30 seconds
of decoded audio (`SIGNATURE_SECONDS`), a 3× decode/FFT reduction over the
earlier 90-second window, sized against the fuzzy matcher's
`MIN_FUZZY_MATCH_SECONDS = 20.0` floor with headroom.

## Reliability

**Persistence.** The catalog is SQLite with WAL journaling and
`synchronous = NORMAL` (`wavora-library`); schema
migrations are versioned through `PRAGMA user_version`.

**Identity stability.** Rescans stage temporary UUIDs; a `TrackId` becomes
persistent only when reconciliation finds no existing identity
([Track Identity](track-identity.md)), so library UUIDs do not churn.

**Degenerate inputs.** Corrupt or unsupported files are skipped during
scans; playback never faults on them. The scanner rejects non-audio
extensions before decode (`is_supported_audio`).

**Env absence.** Missing Optics/Vulkan/GStreamer plugin situations surface
as typed errors, not panics. GStreamer is optional for decode tests
(controller_decodes_plays_and_analyses_wav_without_gstreamer_decoder_plugins).

## Security and Privacy

**Local-first.** Zero network dependencies (verified: `cargo tree
--workspace` contains no HTTP/TLS client). All state lives under XDG
directories; nothing leaves the machine. No telemetry, no crash reporting.

**Unsafe code.** All nine packages deny unsafe code by default. Review
local exceptions at the native boundaries, including image dimensions,
buffer lengths and ownership of handles passed to Optics.

**Packaging integrity.** The desktop MIME registration is guarded against
over-claiming; `audio/opus` is explicitly rejected by regression test.

## Portability and Internationalization

**Platform matrix.** Linux with native Wayland; Vulkan 1.3 through Optics;
GStreamer 1.20 or newer for output (see README for the build matrix). X11
is not supported.

**Internationalization.** Wavora supports English and Simplified Chinese. External packs supply their own names and descriptions. CJK
glyph coverage comes from font fallback, not bundled fonts.

**Data format compatibility.** Synchronized lyrics use the W3C TTML
standard (`.ttml`) with Apple Music timed text profile compatibility.

## Maintainability

**Workspace layering.** The binary and eight library crates follow the
dependency graph in the [Workspace Reference](workspace.md).

**Drift guards.** Two compile-free sync guards run in CI (`sync-guards` job) and as a pre-commit hook:
- `scripts/check-packaging-sync.sh` — desktop MIME registration vs code;
- `scripts/check-nfr-sync.sh` — this page's Constant Anchors table vs code.

**Documentation governance.** Three routing gates (time/audience/cognitive
mode) route every document to exactly one location; see
[ADR-0004](../adr/0004-docgov-decoupling-and-documentation-topology-modernization.md).

## Verification

| Aspect | How verified |
|---|---|
| Format claims | `cargo nextest run -p wavora-media --test packaging_sync` |
| NFR constants | `bash scripts/check-nfr-sync.sh` |
| Desktop registration | `bash scripts/check-packaging-sync.sh` |
| Local-first (no network) | `cargo tree --workspace -e normal` grep |
| Unsafe boundaries | Review `rg 'allow\(unsafe_code\)' crates src` and the surrounding native calls |
