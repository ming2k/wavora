---
id: ADR-0002
title: "Event-Driven Reactive Indexing and Comprehensive Drift Elimination"
status: accepted
date: 2026-08-27
scope: catalog/wavora-library, media/wavora-media, scanner/events
superseded_by: null
negative_knowledge: true
---

# 0002. Event-Driven Reactive Indexing and Comprehensive Drift Elimination

- Status: Accepted
- Date: 2026-08-27
- Deciders: Wavora Maintainers
- Extended by: [ADR-0006](0006-catalog-commit-boundaries.md) — canonical `ScanScope` sets and bounded per-frame `LibraryPage` commits

- Amended by: [ADR-0020](0020-versioned-indexes.md) (superseded) and [ADR-0022](0022-unified-versioned-library-index-and-on-demand-lyrics.md) for schema migration, per-track index versions, and unified index rebuilds

## Context

Wavora's catalog architecture maintains a dual-storage model: local files on
the host filesystem represent the physical source of audio media, while an
embedded SQLite database maintains a queryable projection of track metadata,
playlists, playback statistics, and user state indexed by immutable `TrackId`
records.

A comprehensive audit of the scanning and reconciliation pipeline revealed
structural failure modes and blind spots where the database projection drifts
from the filesystem, causing silent data loss, ghost records, and identity
severance:

1. **The Rename / Move Cache Blackhole.** In `wavora-media::library::scan_path`,
   when a file is renamed or moved within the same filesystem, its
   `(device, inode)` hits `AudioEvidenceCache::lookup`. Because evidence is
   present, `scan_path` short-circuits and emits
   `LibraryEvent::TrackUnchanged { uri: new_uri }`. However, in the catalog,
   `mark_seen_uri(new_uri)` executes `SELECT id FROM tracks WHERE uri = ?1`.
   Because the database still stores `old_uri`, the query returns `None`,
   leaving the record unmarked in `scan.seen`. Upon `finish_scan()`, the
   original record is marked `available = 0` (tombstoned), while the new path
   was never reconciled. A simple rename on disk causes the track to
   permanently vanish from the active library.
2. **Absence of Runtime Filesystem Awareness.** Wavora possesses no filesystem
   event watcher. When files are added, deleted, renamed, or retagged while the
   application is running, the catalog remains completely blind to these
   mutations until an explicit manual rescan or cold restart. Under
   `ScanPolicy::Manual`, cold startup skips library root scans entirely,
   prolonging drift indefinitely.
3. **No Just-In-Time (JIT) Access Validation.** When a file is removed externally
   and subsequently played by the user, playback fails inside Symphonia with a
   generic `AudioError::PlaybackFailed` toast. The catalog neither detects nor
   records the unavailability; the missing track remains marked as available
   in the UI and playlist queues.
4. **Heavyweight Tag Updates Preventing Routine Reconciliation.** The scanner
   invalidates evidence cache entries using `(size_bytes, modified_ns)`.
   Modifying an embedded ID3 or Vorbis comment tag alters file size and
   timestamp without changing decoded audio. Because the scanner does not
   differentiate container metadata changes from audio stream changes, retagged
   files are forced through full 30-second PCM decoding and Chromaprint
   fingerprint generation. For libraries with tens of thousands of tracks,
   reconciliation is computationally prohibitive, discouraging automatic
   background verification.
5. **Tombstone Pollution and Inode Recycling.** `Catalog::audio_evidence_cache()`
   loads all rows from `tracks` without filtering `WHERE available = 1`. Inode
   numbers recycled by the filesystem (common on Linux ext4/btrfs when files are
   deleted and recreated) collide with stale tombstones in the evidence cache,
   erroneously assigning historical signatures to unrelated new files.
6. **Scan Interruption Split-Brain.** The catalog commits bulk scans in batches
   of 500 (`CHECKPOINT_EVERY_TRACKS`). If a scan is cancelled, killed, or
   aborts midway, newly discovered tracks remain committed, but `finish_scan()`
   never executes. Missing or moved tracks are never marked unavailable,
   leaving duplicate or orphaned records across restarts.
7. **Canonicalization / Symlink Prefix Divergence.** `scan_path` canonicalizes
   paths to absolute targets, whereas `finish_scan` determines scope via
   `path.starts_with(&scan.root)`. When a library root is configured as or
   contains a symbolic link, canonicalized child paths fail the prefix check,
   causing `finish_scan` to misidentify active files as missing.

## Decision

We adopt an uncompromised, long-term, event-driven reactive indexing
architecture that eliminates drift by treating the filesystem as the physical
truth, isolating database projections into an eventually-consistent materialized
view, and establishing three continuous self-healing defensive rings.

### 1. Architectural Invariants

- **Single Direction of Physical Truth:** The filesystem is the sole authority
  for the existence, location, and byte content of audio files. The catalog is a
  derived materialized index and state repository. Database operations never
  alter or delete audio files.
- **TrackId Durability:** `TrackId` represents the logical track entity in the
  user's library. Renames, moves across directories or filesystems, lossless tag
  modifications, and minor transcoding must preserve `TrackId` and its
  associated playlists, history, and favorites.
- **Zero Silent Vanishing:** A track present on disk matching supported formats
  must appear in the active catalog. A file moved on disk must update its URI
  and path without being tombstoned.

### 2. Three-Tier Self-Healing Pipeline

```text
[ External Filesystem Events ]
              │
              ▼
    ┌──────────────────┐
    │ Tier 1: Watcher  │  (Fast-Path: notify crate + 300ms debounce)
    │                  │  Incremental Create / Modify / Delete / Rename
    └─────────┬────────┘
              │
    ┌─────────▼────────┐
    │ Tier 2: JIT Gate │  (Access-Path: microsecond stat() check)
    │                  │  On Play / Playlist Load: instant auto-tombstone
    └─────────┬────────┘
              │
    ┌─────────▼────────┐
    │ Tier 3: Epoch    │  (Slow-Path: Generation-based atomic sweep)
    │   Reconciliation │  Cold start / periodic sync without split-brain
    └──────────────────┘
```

#### Tier 1: Real-Time Event-Driven Fast Path (Filesystem Watcher)

1. Introduce an asynchronous filesystem watcher service in `wavora-media`
   backed by the platform-native implementation via the `notify` crate.
2. The watcher monitors all paths in `config.library_roots` recursively.
3. Events are buffered through a **300ms trailing debounce window** to prevent
   reading partial files during multi-step write/rename operations performed by
   taggers and download tools.
4. Debounced events are mapped to granular operations:
   - **Create / Modify:** Dispatched to the tiered evidence pipeline.
   - **Remove:** Immediately transitions the path's catalog record to
     `available = 0` and broadcasts a removal delta to the UI.
   - **Rename / Move:** Paired via cookie or sequential event analysis into an
     atomic `Move(old_path, new_path)` command that updates `uri` and `path`
     directly in the database, preserving `TrackId` in sub-millisecond latency.

#### Tier 2: Just-In-Time (JIT) Access Validation

1. Before dispatching any playback request to the audio worker, `App::play_track`
   executes a synchronous, non-blocking `std::fs::metadata(&track.path)` check.
2. If the file is missing or inaccessible:
   - The operation aborts before invoking decoder initialization.
   - The catalog executes `UPDATE tracks SET available = 0 WHERE id = ?1`.
   - The track row in the UI transitions to a disabled/missing state.
   - The user receives an informative toast indicating the target path is
     unreachable, rather than a cryptic decoder stream failure.
3. When rendering playlist views, tracks whose files have become unavailable are
   visually badged as missing without corrupting the playlist ordering.

#### Tier 3: Generation-Based Atomic Reconciliation (Epoch Sweeper)

1. Replace the volatile in-memory `HashSet<TrackId> seen` session with an
   atomic **Scan Generation Counter (`scan_epoch: u64`)** stored in the
   database schema.
2. When a scan commences on a root:
   - The catalog increments `scan_epoch = current_epoch + 1`.
   - As each track is ingested or confirmed unchanged, the database sets
     `scan_epoch = current_epoch` and `available = 1`.
3. When the scan concludes:
   - A single atomic query identifies missing tracks:
     ```sql
     UPDATE tracks
     SET available = 0, updated_at_ms = :now
     WHERE path LIKE :root_prefix
       AND scan_epoch < :current_epoch
       AND available = 1;
     ```
4. **Crash and Interruption Resilience:** If a scan is aborted or interrupted,
   the final epoch transition query is never executed. Partially scanned tracks
   remain safely stamped with the new epoch; previously existing tracks remain
   `available = 1` until a complete sweep cleanly verifies absence. Split-brain
   ghost states are eliminated.

### 3. Three-Tier Decoupled Evidence Pipeline (L0 / L1 / L2)

To allow high-frequency background reconciliation without computational
penalties, observation is separated into three distinct strata:

| Tier | Name | Extracted Fields | Cost | Frequency | Trigger |
|---|---|---|---|---|---|
| **L0** | Physical Identity | `device`, `inode`, `size_bytes`, `modified_ns` | ~1 µs (`stat`) | Continuous / Every scan | Baseline directory traversal |
| **L1** | Container Metadata | Container tags (title, artist, album, track number, year) | ~0.5 ms (header probe) | On L0 modification | Size or mtime changed, or new file |
| **L2** | Audio Evidence | 30s BLAKE3 PCM signature, Chromaprint fingerprint | ~50-100 ms (decode) | On L1/L0 failure | First ingestion, or ambiguous relocation |

```text
File Discovered
      │
      ├─► L0 Match (exact path + inode + size + mtime)?
      │     └─► YES: Skip decoding and tag parsing entirely. Mark seen.
      │
      ├─► L1 Check (header parse only):
      │     Has audio container format changed or is size/tag different?
      │     └─► Read metadata tags directly via symphonia probe (NO PCM decode).
      │     └─► Update title / artist / album in SQLite.
      │
      └─► L2 Check (Deep PCM decode):
            Triggered ONLY when:
            a) File is newly introduced without matching inode/path;
            b) Reconnecting an unlinked tombstone record across filesystems.
```

### 4. Deterministic Identity Reconnection Without Short-Circuits

1. In `wavora-media`, when `cached_audio_evidence` matches via `(device, inode)`
   but the candidate path differs from the cached path:
   - The scanner **must not** emit `LibraryEvent::TrackUnchanged`.
   - The scanner parses L1 metadata from the new path, attaches the cached L2
     signatures (avoiding PCM re-decoding), and emits
     `LibraryEvent::Track(Box::new(scanned))`.
2. `Catalog::reconcile` processes the observation through Priority 2:
   ```sql
   SELECT id FROM tracks
   WHERE device = ?1 AND inode = ?2 AND audio_signature = ?3
   ```
3. Upon matching, the catalog updates `path`, `uri`, and L1 tags in-place,
   retaining the primary `TrackId` and clearing tombstone flags.

### 5. Tombstone Isolation and Hygiene

1. `Catalog::audio_evidence_cache()` must strictly query:
   ```sql
   SELECT path, device, inode, size_bytes, modified_ns, audio_signature,
          acoustic_fingerprint_algorithm, acoustic_fingerprint
   FROM tracks
   WHERE available = 1
   ORDER BY updated_at_ms DESC;
   ```
2. Tombstoned records (`available = 0`) are permanently excluded from the
   active in-memory evidence cache, immunizing the scanner against inode
   recycling collisions.
3. Tombstones participate strictly in secondary fallback queries
   (Priority 3 / 4) during explicit reconciliation queries.
4. Tombstones without references in `playlist_items` or `playback_history` are
   automatically reaped after 30 days via `reap_stale_tombstones()`.

### 6. Path Canonicalization and Root Normalization

All root comparisons within scanner routines and catalog SQL queries must
operate on canonical paths (`path.canonicalize()`). Both `scan.root` and track
paths are stored and matched as resolved, absolute, normalized paths, ensuring
symbolic link directories evaluate consistently under prefix queries.

### 7. Zero-Polling Kernel Event Reactor

The filesystem watcher avoids any fixed-interval sleep loops (`thread::sleep`).
The worker loop calculates the earliest debounce deadline across all pending
paths and blocks via `crossbeam_channel::select!` directly on the OS kernel
notification channel with that dynamic deadline. When the queue is empty, the
thread suspends indefinitely with zero CPU wakeups until the next kernel event
arrives.

### 8. Single-Writer Multi-Reader (WAL) Concurrency

The catalog persistence model enforces SQLite Write-Ahead Logging (WAL)
concurrency:
- The writer connection maintains exclusive transactional modification rights
  with `busy_timeout = 5000` and `journal_mode = WAL`.
- Readers instantiate dedicated `CatalogReader` handles with
  `SQLITE_OPEN_READ_ONLY` and `query_only = ON`. Readers execute queries
  concurrently against WAL committed snapshots without acquiring write locks or
  blocking writer transactions.
- Legacy multi-step schema migrations are eliminated: the canonical schema is
  established directly at `SCHEMA_VERSION = 1` with all core columns and
  indexes initialized in a single transaction.

## Alternatives Considered

- **Stateless Re-scan on Startup (No SQLite Database).** Scan and parse the
  entire directory structure into memory on every application launch. Rejected:
  parsing ID3 tags and probing formats for libraries of 50,000 tracks requires
  30–90 seconds of continuous disk I/O, prevents sub-second startup, and
  precludes storing play history and custom playlists independent of file tags.
- **Managed Library Storage (iTunes / Music.app Model).** Assume exclusive
  ownership of the filesystem hierarchy by copying files into a rigid
  `/Artist/Album/Track` structure and forbidding external modification.
  Rejected: fundamentally incompatible with Wavora's design principles, which
  respect existing user directory structures and external management workflows.
- **Polling-Only Sweep (No OS Watcher).** Rely solely on periodic background
  directory walks every N minutes. Rejected: introduces an unavoidable latency
  window where user file moves result in playback errors, while generating
  pointless continuous disk access on battery-powered mobile/laptop devices.

## Consequences

- **Zero User-Perceived Drift:** External file modifications, additions,
  renames, and deletions reflect in the user interface within 500ms via the
  debounced filesystem watcher.
- **Robust Reconnection:** Renaming albums, moving folders across the same
  filesystem, or retagging songs no longer causes tracks to disappear or
  disconnect from playlists.
- **Drastically Reduced CPU/IO Profile:** Separating L1 tag parsing from L2
  PCM decoding allows 10,000 modified tags to be reconciled in seconds without
  spiking CPU usage or triggering audio decoding threads.
- **Clean Invalidation and Failure Modes:** Aborted scans leave the library in a
  provably consistent epoch; missing files are gracefully handled at the UI
  boundary upon access.
- **Dependencies:** Adds a direct dependency on the `notify` crate in
  `wavora-media` (or workspace dependencies).

## Compliance

This ADR follows the repository [ADR Standards](../dev/standards/adr.md):
durable architectural decision, status `accepted` (implemented via
`wavora_media::watcher::LibraryWatcher`, `scan_epoch` in `wavora-library`,
and `CachedAudioEvidence`), registered in [ADR Index](index.md).
