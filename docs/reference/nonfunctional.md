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

Every row is verified two-way by `scripts/check-nfr-sync.sh`: the source
definition must still carry the value, and this table must still carry the
row. `value` is the literal token as it appears in source.

| Constant | Value | File |
|---|---|---|
| `VISUAL_STAGE_MIN_INTERVAL` | `1.0 / 30.0` | `crates/wavora-app/src/app/mod.rs` |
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
MIME mapping are derived from it; `tests/packaging_sync.rs` and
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

**Rendering.** The audio-reactive visual stage is capped at 30 fps
(`VISUAL_STAGE_MIN_INTERVAL` in `crates/wavora-app/src/app/mod.rs`). The stage is the only
surface that redraws the whole window continuously while audio plays;
without the cap a playing stage ran at 60 fps with the render engine
93-99% busy and the 120 Hz desktop cursor visibly stuttering. 30 fps is
imperceptible for ambient music visuals.

**Per-frame library budget.** Library work surfaced in a frame is capped so
a bursting scan cannot stall a frame; track reconciliations share one
batched catalog pass (`handle_scan_batch` in `src/app/library.rs`).

**Audio I/O granularity.** Output chunks are 1,024 frames
(`FRAMES_PER_BUFFER`, audio.rs:18); the appsrc queue holds one second of
interleaved f32 PCM, which directly bounds Stop/Pause command latency
(audio.rs:527-532).

**Scan politeness.** Scan workers drop to background CPU and I/O priority:
`nice(10)` on POSIX plus `IOPRIO_CLASS_IDLE` on Linux (library.rs:317-340).
The startup cold scan may use every core, but must not compete with
foreground work.

**Signature cost bound.** PCM signatures hash at most the first 30 seconds
of decoded audio (`SIGNATURE_SECONDS`), a 3× decode/FFT reduction over the
earlier 90-second window, sized against the fuzzy matcher's
`MIN_FUZZY_MATCH_SECONDS = 20.0` floor with headroom.

## Reliability

**Persistence.** The catalog is SQLite with WAL journaling and
`synchronous = NORMAL` (wavora-library/src/lib.rs:113-115); schema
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

**unsafe policy.** `unsafe_code = "deny"` in all 8 workspace crates; the
only `#[allow(unsafe_code)]` sites are FFI edges, each with a `SAFETY:`
comment (for example library.rs:327 for `libc::nice`); 7 sites as of
this writing.

**Packaging integrity.** The desktop MIME registration is guarded against
over-claiming; `audio/opus` is explicitly rejected by regression test.

## Portability and Internationalization

**Platform matrix.** Linux with native Wayland; Vulkan 1.3 through Optics;
GStreamer 1.20 or newer for output (see README for the build matrix). X11
is not supported.

**Internationalization.** UI strings go through `wavora-i18n`
(`Language::resolve` + `system_language`), with zh-CN fully covered. CJK
glyph coverage comes from font fallback, not bundled fonts.

**Data format compatibility.** Synchronized lyrics use the W3C TTML
standard (`.ttml`) with Apple Music timed text profile compatibility.

## Maintainability

**Workspace layering.** 8 crates with one dependency direction: core ←
library/media/i18n/analysis ← ui/visuals ← app (see
[Workspace Reference](workspace.md)).

**Drift guards.** Two compile-free sync guards run in CI before any
Rust build (`sync-guards` job) and as a pre-commit hook:
- `scripts/check-packaging-sync.sh` — desktop MIME registration vs code;
- `scripts/check-nfr-sync.sh` — this page's Constant Anchors table vs code.

**Documentation governance.** Three routing gates (time/audience/cognitive
mode) route every document to exactly one location; see
[docs/dev/documentation/](../dev/documentation/routing.md).

## Verification

| Aspect | How verified |
|---|---|
| Format claims | `cargo test -p wavora-media --test packaging_sync` |
| NFR constants | `bash scripts/check-nfr-sync.sh` |
| Desktop registration | `bash scripts/check-packaging-sync.sh` |
| Local-first (no network) | `cargo tree --workspace -e normal` grep |
| unsafe discipline | `grep -r "allow(unsafe_code)" crates src \| wc -l` ≤ 9, all FFI with SAFETY |

If a row above becomes false, that is a release-blocking bug in this page.
