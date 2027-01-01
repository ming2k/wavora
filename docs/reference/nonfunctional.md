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
| `STAGE_TARGET_HZ` | `60.0` | `crates/wavora-app/src/app/helpers.rs` |
| `POSITION_INTERVAL` | `Duration::from_millis(32)` | `crates/wavora-media/src/audio.rs` |
| `STARTUP_TIMEOUT` | `Duration::from_secs(5)` | `crates/wavora-media/src/audio.rs` |
| `BLOCKS_PER_SECOND` | `50` | `crates/wavora-media/src/audio/analysis.rs` |
| `SPECTRUM_BANDS` | `32` | `crates/wavora-audio-analysis/src/lib.rs` |
| `SIGNATURE_SECONDS` | `30` | `crates/wavora-media/src/library.rs` |
| `MIN_FUZZY_MATCH_SECONDS` | `20.0` | `crates/wavora-media/src/library.rs` |
| `MIN_FUZZY_MATCH_COVERAGE` | `0.8` | `crates/wavora-media/src/library.rs` |
| `MAX_FUZZY_MATCH_SCORE` | `6.0` | `crates/wavora-media/src/library.rs` |
| `SUPPORTED_AUDIO_EXTENSIONS` | `["aac", "flac", "m4a", "mp3", "oga", "ogg", "opus", "wav"]` | `crates/wavora-media/src/library.rs` |
| `SUPPORTED_AUDIO_MIME_TYPES` | `["audio/aac", "audio/flac", "audio/mp4", "audio/mpeg", "audio/ogg", "audio/opus", "audio/wav", "audio/x-m4a"]` | `crates/wavora-media/src/library.rs` |

## Format Support

`SUPPORTED_AUDIO_EXTENSIONS` in `wavora-media` is the single source of
truth for what Wavora claims to open. The .desktop `MimeType=` line and the
MIME mapping are derived from it; `crates/wavora-media/tests/packaging_sync.rs` and
`scripts/check-packaging-sync.sh` fail the build on drift in either
direction. The [Windows packager](../../platforms/windows/scripts/package.py)
generates Open With registrations from the extension list. Check those
entries after installation and removal in a [disposable VM](../../platforms/windows/validation.md).

| Extension | MIME type(s) |
|---|---|
| `.aac` | `audio/aac` |
| `.flac` | `audio/flac` |
| `.m4a` | `audio/mp4`, `audio/x-m4a` (AAC or ALAC) |
| `.mp3` | `audio/mpeg` |
| `.oga` / `.ogg` | `audio/ogg` |
| `.wav` | `audio/wav` |
| `.opus` | `audio/opus`, `audio/ogg` (mono and stereo) |

## Performance

**Rendering.** When the stage is visible the app chooses a whole number
of host frames per update, targeting 60 Hz. Stable host rates of 60, 75,
90, 120, 144, 165 and 240 Hz yield 60, 75, 90, 60, 72, 82.5 and 60 updates
per second. The clock re-evaluates every 24 frames and uses actual elapsed
time. Set `WAVORA_LOG_PRESENTS=1` to log active present-decision intervals
in microseconds (median, p95, p99 and maximum) every five active seconds.
These describe host decisions. The compositor and GPU can still miss frames.

**Library events.** `drain_library_events` drains pending events without
a fixed event limit. `apply_library_events` groups observations at scan
session boundaries so each page shares one catalog reconciliation pass.

**Audio I/O granularity.** Source reads target 20 ms at the decoded
sample rate. A bounded analysis worker processes a rolling 40 ms window
at up to 50 updates per second. A stop command drops the playback pipeline.
See [ADR-0017](../adr/0017-playback-pipeline.md) for the transition conditions
and the counters in Settings → SFX.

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
scans. Playback reports open or decode errors through the UI. The scanner rejects non-audio
extensions before decode (`is_supported_audio`).

**Runtime dependencies.** The binary links libopus and GStreamer. Playback
tests use a GStreamer fake sink. Symphonia handles decoding without
GStreamer decoder plugins.

## Security and Privacy

**Local-first.** Wavora has no telemetry or crash reporting service.
Playback works offline. [User data](configuration.md#file-locations)
resides in per-user directories. Local desktop clients can read media
metadata via MPRIS or Windows media controls.

**Unsafe code.** All workspace packages deny unsafe code by default. Review
local exceptions at the native boundaries, including image dimensions,
buffer lengths and ownership of handles passed to Optics.

**Packaging integrity.** The desktop MIME registration is guarded against
over-claiming. The Opus and ALAC tests decode real containers and verify the sample count before and after seeking.

## Portability and Internationalization

**Platform matrix.** Linux releases use native Wayland, Optics Vulkan 1.3
and GStreamer 1.20 or newer. X11 is unsupported. The [Windows 11 build for x64 and ARM64](../how-to/build-windows.md)
uses Win32, Optics D3D12 and bundled
GStreamer output plugins. See the [validation plan](../../platforms/windows/validation.md)
for checks requiring a desktop and physical devices.

**Internationalization.** Wavora supports English and Simplified Chinese. External packs supply their own names and descriptions. The [offline defaults](../adr/0018-typography.md) cover Latin and Simplified Chinese. Other scripts and emoji can depend on system fallback.

**Data format compatibility.** [Local lyrics](lyrics-format.md) can be
embedded or supplied as TTML or LRC sidecars. Timed formats share a validated
timeline. Plain text has no synthesized timing.

## Maintainability

**Workspace layering.** The binary and its libraries follow the
dependency graph in the [Workspace Reference](workspace.md).

**Drift guards.** Two compile-free sync guards run in CI (`sync-guards` job) and as a pre-commit hook:
- `scripts/check-packaging-sync.sh` — desktop MIME registration, AppStream version and screenshot files;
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
