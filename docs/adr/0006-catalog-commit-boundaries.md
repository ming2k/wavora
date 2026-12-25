---
id: ADR-0006
title: "Catalog Commit Boundaries: Scan Scope Sets, Batched Observations, and Bounded Reconciliation Cost"
status: accepted
date: 2026-11-06
scope: catalog/wavora-library, media/wavora-media, app/wavora-app, scanner/events
superseded_by: null
negative_knowledge: true
---

# 0006. Catalog Commit Boundaries: Scan Scope Sets, Batched Observations, and Bounded Reconciliation Cost

- Status: Accepted
- Date: 2026-11-06
- Deciders: Wavora Maintainers
- Extends: [ADR-0002](0002-event-driven-indexing-and-drift-elimination.md)

---

## Context and Problem Statement

During cold scans or large filesystem bursts (such as copying an album or
retagging a directory tree), `wavora-media`'s scanner and `notify` watcher can
emit hundreds or thousands of `LibraryEvent` items in a single UI frame.
Processing each event with an individual SQLite transaction and triggering a
full `reload_library()` query per event scales poorly, stalls the Optics host
thread, and risks tombstoning tracks outside the user's intended scan roots
when multiple directories are scanned together.

## Decision Drivers

- Bound catalog reconciliation and UI projection work per frame regardless of
  event burst size.
- Ensure a multi-root scan commits as one coherent scope so sibling roots do
  not tombstone each other.
- Keep SQLite write transactions batched while still checkpointing large scans
  periodically.

## Decision Outcome

1. **Canonical Scan Scope Sets (`wavora_media::scan::ScanScope`)**:
   - A scan session targets a `ScanScope` — a canonicalized, deduplicated set
     of `ScanRoot` directories committed once per user intent
     (`ScanScope::single`, `ScanScope::from_roots`).
   - `Catalog::begin_scan` opens a logical scan session with a monotonic
     `scan_epoch` without holding an idle SQLite write transaction across
     frames; each batch (`reconcile_batch`, chunked at
     `RECONCILE_BATCH_CHUNK = 96`, `mark_seen_uris`, `set_unavailable`) and
     `Catalog::finish_scan` commit in short-lived `BEGIN IMMEDIATE`
     transactions so concurrent WAL writers (such as playback history and CLI
     playlist edits) never hit `SQLITE_BUSY` during a scan.
   - `Catalog::finish_scan` tombstones (`available = 0`) only records whose
     path falls inside the active `ScanScope` and whose `scan_epoch` was not
     stamped during that session.
2. **Batched Per-Frame `LibraryPage` (`wavora_app::app::page`)**:
   - `App::tick` drains available library events via `drain_library_events()`
     and groups events between session boundaries (`ScanStarted`,
     `ScanFinished`, `Error`) into a `LibraryPage { observations, presences, absences }`.
   - `LibraryPage::commit` executes at most three batched catalog operations
     (`reconcile_batch`, `mark_seen_uris`, `track_ids_for_uris` +
     `set_unavailable`) and applies incremental in-memory projection deltas
     (`apply_written_tracks`, `remove_tracks_by_id`).
   - Whole-library `reload_library()` executes only once at session
     completion (`finish_session`), making per-frame cost constant instead of
     proportional to event count.

### Invariants & Behavioral Boundaries

- `[INV-ARCH-05] Scoped Scan Commitment`: Every scan session covers one
  canonicalized `ScanScope` committed once per user intent; absence
  tombstoning applies strictly within that scope and epoch. Enforced by
  `wavora_media::scan::ScanScope` and `wavora-library` scan tests.
- `[INV-ARCH-06] Bounded Per-Frame Catalog Page`: `App::tick` absorbs
  scanner/watcher bursts through `LibraryPage::commit` in at most three
  batched catalog operations per frame, deferring whole-library reload to
  session completion. Enforced by `wavora_app::app::page::LibraryPage` and
  `wavora-app` unit tests.

## Consequences

### Positive

- Large library scans and watcher bursts keep frame times smooth on the host
  thread.
- Multi-root startup scans never falsely tombstone tracks belonging to
  sibling roots.
- Incremental projection updates make newly discovered tracks visible
  immediately without reloading the entire library on every event.

### Negative / Trade-offs

- Adds explicit session-boundary state handling (`LibraryPage`) in
  `wavora-app` between raw channel drains and catalog mutations.

## Rejected Alternatives & Negative Knowledge

### Per-Event SQLite Commit and Full Reload (Rejected)

- **Why considered**: Simplest event handler loop.
- **Why rejected**: $O(N)$ full-library reloads during a burst of $N$ events
  produces $O(N^2)$ UI-thread work and visibly freezes playback controls.

### Separate Independent Scan Sessions per Root on Startup (Rejected)

- **Why considered**: Reuses single-root scan logic without `ScanScope`.
- **Why rejected**: Overlapping or nested roots cause race conditions between
  epochs and complicate unified scan progress reporting.

## Verification

- `cargo nextest run -p wavora-library --lib`
- `cargo nextest run -p wavora-app --lib`
- `cargo nextest run -p wavora-media --lib`
