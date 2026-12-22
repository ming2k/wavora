# Non-Functional Reference

This page lists Wavora's non-functional requirements (NFRs) as verifiable
facts: the constants that enforce them, the files that define those constants,
and the verification criteria a change must preserve. For design rationale,
see [Non-Functional Design](../explanation/nonfunctional-design.md).

**Code is the single source of truth.** When a constant changes, this table
must change in the same commit; `scripts/check-nfr-sync.sh` fails CI and the
pre-commit hook otherwise
([ADR-0001](../adr/0001-code-as-single-source-of-truth.md)).

## Constant Anchors

Every row below is verified two-way by `scripts/check-nfr-sync.sh`: the source
definition must still carry the literal value token, and this table must carry
the matching row.

| Constant | Value | File |
|---|---|---|
| `VISUAL_STAGE_MIN_INTERVAL` | `1.0 / 30.0` | `crates/wavora-app/src/app/mod.rs` |
| `FRAMES_PER_BUFFER` | `1_024` | `crates/wavora-media/src/audio.rs` |
| `SPECTRUM_BANDS` | `32` | `crates/wavora-audio-analysis/src/lib.rs` |
| `SIGNATURE_SECONDS` | `30` | `crates/wavora-media/src/library.rs` |
| `MIN_FUZZY_MATCH_SECONDS` | `20.0` | `crates/wavora-media/src/library.rs` |
| `MIN_FUZZY_MATCH_COVERAGE` | `0.8` | `crates/wavora-media/src/library.rs` |
| `MAX_FUZZY_MATCH_SCORE` | `6.0` | `crates/wavora-media/src/library.rs` |
| `SUPPORTED_AUDIO_EXTENSIONS` | `["aac", "flac", "m4a", "mp3", "oga", "ogg", "wav"]` | `crates/wavora-media/src/library.rs` |
| `SUPPORTED_AUDIO_MIME_TYPES` | `["audio/aac", "audio/flac", "audio/mp4", "audio/mpeg", "audio/ogg", "audio/wav", "audio/x-m4a"]` | `crates/wavora-media/src/library.rs` |

## Format Support

`SUPPORTED_AUDIO_EXTENSIONS` and `SUPPORTED_AUDIO_MIME_TYPES` in `wavora-media`
are the single source of truth for declared audio capabilities. The desktop
entry `MimeType=` line and MIME mapping are guarded against them by
`crates/wavora-media/tests/packaging_sync.rs` and
`scripts/check-packaging-sync.sh`.

| Extension | MIME type(s) |
| :--- | :--- |
| `.aac` | `audio/aac` |
| `.flac` | `audio/flac` |
| `.m4a` | `audio/mp4`, `audio/x-m4a` (legacy alias) |
| `.mp3` | `audio/mpeg` |
| `.oga` / `.ogg` | `audio/ogg` |
| `.wav` | `audio/wav` |
| `.opus` | Not supported — Symphonia 0.5.x has no Opus decoder |

## Performance

- **Visual stage cadence**: Capped at 30 fps (`VISUAL_STAGE_MIN_INTERVAL` in
  `crates/wavora-app/src/app/mod.rs`, mirrored by `NOMINAL_STAGE_DT` in
  `wavora-visuals`) so the visual stage does not starve the desktop compositor
  on shared iGPUs.
- **Presentation follows visible change**: Outside the active visual stage,
  playback presents only when transport state changes, elapsed time crosses a
  1-second boundary (`TRANSPORT_TEXT_QUANTUM_MS`), or the playhead advances by
  at least one logical pixel ([ADR-0007](../adr/0007-presentation-follows-visible-change.md)).
- **Per-frame library budget**: `App::tick` drains scanner/watcher events into
  a batched `LibraryPage` (`crates/wavora-app/src/app/page.rs`) committed in at
  most three catalog operations per frame, with whole-library reload running
  only at session completion ([ADR-0006](../adr/0006-catalog-commit-boundaries.md)).
- **Audio I/O granularity**: Output chunks are 1,024 frames
  (`FRAMES_PER_BUFFER` in `crates/wavora-media/src/audio.rs`), and the
  GStreamer `appsrc` queue bounds Stop/Pause command latency.
- **WSOLA speed control**: Pitch-preserving time-stretching
  (`crates/wavora-media/src/stretcher.rs`, `0.5×`–`2.0×`) runs zero-copy
  passthrough at `1.0×` (`NORMAL_EPSILON = 1e-3`).
- **Scan politeness**: Scan workers demote themselves to background CPU and I/O
  priority (`nice(10)` on POSIX plus `IOPRIO_CLASS_IDLE` on Linux in
  `crates/wavora-media/src/library.rs`).
- **Signature cost bound**: PCM signatures hash at most the first 30 seconds
  (`SIGNATURE_SECONDS`), sized against the `MIN_FUZZY_MATCH_SECONDS = 20.0`
  fuzzy floor.
- **Artwork retrieval**: Content-addressed JPEG thumbnails (256 px max edge,
  BLAKE3-keyed) are persisted in SQLite (`artworks` and `track_artworks`
  tables) and served via concurrent WAL readers
  ([ADR-0003](../adr/0003-persistent-content-addressed-artwork-cache.md)).

## Reliability

- **Persistence**: SQLite WAL journaling (`synchronous = NORMAL`,
  `busy_timeout = 5000`) with versioned `PRAGMA user_version` schema management
  and atomic `0600` JSON preference writes.
- **Identity stability**: Rescans stage temporary candidate UUIDs; a `TrackId`
  is persisted only when reconciliation finds no existing identity
  ([Track Identity Reference](track-identity.md)).
- **Degenerate inputs**: Unsupported extensions are rejected before decode
  (`is_supported_audio`), and corrupt files are skipped without faulting
  playback.
- **Typed error boundaries**: Missing Optics versions
  (`runner::MINIMUM_LINKED_OPTICS`), Vulkan, or GStreamer failures surface as
  typed errors rather than panics.

## Security and Privacy

- **Local-first**: Zero network dependencies (`cargo tree --workspace -e normal`
  contains no HTTP/TLS client). All state stays under XDG directories with no
  telemetry or crash reporting.
- **`unsafe` discipline**: `[lints.rust] unsafe_code = "deny"` across all 9
  workspace crates. The 12 `#[allow(unsafe_code)]` sites are confined to Optics
  FFI edges (`wavora-visuals`, `wavora-ui`) and `demote_scan_thread`
  (`wavora-media`), each with a `SAFETY:` comment.
- **Packaging integrity**: Desktop MIME registration is mechanically pinned to
  `SUPPORTED_AUDIO_MIME_TYPES`, with an explicit regression test rejecting
  `audio/opus`.

## Portability and Internationalization

- **Platform matrix**: Linux with native Wayland, Vulkan 1.3 through Optics
  (statically linked by default in release builds), and GStreamer 1.20+ for
  audio output. X11 is not supported.
- **Internationalization**: UI strings resolve through `wavora-i18n` (English
  and Simplified Chinese); CJK glyphs use system font fallback.
- **Lyrics interoperability**: W3C TTML (`.ttml`) aligned with the Apple Music
  Timed Text profile ([Lyrics Format](lyrics-format.md)).

## Maintainability

- **Workspace layering**: 9 crates with one-way dependency flow from `wavora`
  and `wavora-ui` toward `wavora-app`, domain, media, library, visuals, i18n,
  and audio-analysis ([Workspace Reference](workspace.md)).
- **Drift guards**: Two compile-free sync scripts run in CI (`sync-guards` job)
  and `.githooks/pre-commit`:
  - `scripts/check-packaging-sync.sh` — desktop MIME registration vs. code;
  - `scripts/check-nfr-sync.sh` — this page's Constant Anchors table vs. code.
- **Optics pin discipline**: `tests/optics_pin.rs` asserts that all 4 Optics
  dependencies in `Cargo.toml` share one release tag with `features = ["static"]`
  and that `Cargo.lock` reproduces all 9 Optics packages at that release
  ([ADR-0005](../adr/0005-optics-presentation-adoption-contract.md)).

## Verification

| Aspect | Command |
| :--- | :--- |
| Format claims | `cargo nextest run -p wavora-media --test packaging_sync` |
| NFR constants | `bash scripts/check-nfr-sync.sh` |
| Desktop registration | `bash scripts/check-packaging-sync.sh` |
| Optics pin discipline | `cargo nextest run --test optics_pin` |
| Local-first (no network) | `cargo tree --workspace -e normal` |
| `unsafe` audit | `grep -rn "allow(unsafe_code)" crates src` (12 FFI/syscall sites, all `SAFETY:`-documented) |

If any row above becomes false, that is a release-blocking defect in this page.
