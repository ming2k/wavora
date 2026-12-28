---
id: ADR-0022
title: "Unified Versioned Library Index, Automatic Backfill, and On-Demand Lyrics"
status: accepted
date: 2026-12-28
scope: catalog/wavora-library, media/wavora-media, app/wavora-app, ui/wavora-ui
superseded_by: null
negative_knowledge: true
---

# 0022. Unified Versioned Library Index, Automatic Backfill, and On-Demand Lyrics

- Status: Accepted
- Date: 2026-12-28
- Deciders: Wavora Maintainers
- Supersedes: [ADR-0020](0020-versioned-indexes.md)
- Amends: [ADR-0002](0002-event-driven-indexing-and-drift-elimination.md), [ADR-0008](0008-xdg-music-discovery-and-cas-artwork-cache.md), and [ADR-0017](0017-playback-pipeline.md)

---

## Context and Problem Statement

Shipping [ADR-0020](0020-versioned-indexes.md) exposed two structural mismatches
between the persistence architecture and Wavora's actual product surface:

1. **Premature Persistent Lyrics Index (`lyrics-v1.sqlite3`).** Wavora has no
   library-wide lyrics full-text search or track-list lyrics badges; lyrics are
   consumed exclusively for the currently selected track and its MPRIS
   projection. Yet maintaining a separate SQLite database, background worker
   thread (`wavora-lyrics-index`), per-track `source_key` stat-hashing, negative
   caching, orphan pruning, and a dedicated **Settings → Library → Lyrics index
   → Clear and rebuild** control duplicated tens of megabytes of existing local
   `.ttml` / `.lrc` sidecars into expanded JSON BLOBs for zero library-level
   query benefit while reading a single track's lyrics directly off the UI
   thread takes only a few milliseconds.
2. **Fragmented Index Rebuild & Incomplete Automatic Upgrade Backfill.**
   Exposing only a lyrics-specific rebuild left users with no way to rebuild
   the actual library index (metadata tags, container properties, and disk cover
   thumbnails) when external files changed without advancing audio `mtime` (for
   example, replacing a folder `cover.jpg`) or when cache corruption occurred.
   Meanwhile, `tracks.metadata_version` existed in schema v3, but:
   - Users on `ScanPolicy::Manual` never triggered automatic metadata backfill
     after upgrading to a release that added new indexed columns or parser
     improvements.
   - Disk artwork thumbnails under `$XDG_CACHE_HOME/wavora/artwork/` had no
     format-version guard, so future thumbnail format/size changes would silently
     hit old JPEGs.
   - Legacy pre-ADR-0008 `artwork` / `artwork_variant` BLOB tables could remain
     physically inside older `library.sqlite3` files (over 150 MiB of dead
     storage) without reclamation.

## Decision Drivers

- **KISS & Occam's Razor:** Keep one library worker, one SQLite catalog, and one
  per-track index versioning truth. Never persist derived caches that have no
  whole-library consumer.
- **Zero-Loss Durability:** Rebuilding the library index must never destroy
  immutable `TrackId`s, playlists, favorites, playback history, or expensive
  decoded PCM/Chromaprint identity evidence for unchanged audio.
- **Automatic Convergence Across Upgrades and Interruptions:** Adding new
  indexed fields or interrupting a manual rebuild must self-heal automatically
  on the next launch, including under `ScanPolicy::Manual`.
- **Clean Separation of Sync vs. Rebuild:** Keep fast incremental **Folder sync**
  distinct from full derived **Library index** rebuild.

## Decision Outcome

### 1. On-Demand Lyrics (Retire Persistent Lyrics Cache)

- Remove `LyricsCache`, `LyricsIndex`, `lyrics-v1.sqlite3`, `LYRICS_INDEX_VERSION`,
  `lyrics_source_key`, the `wavora-lyrics-index` worker thread, and the
  Settings → Lyrics index UI card.
- `PlaybackIo` (`wavora-history` worker) reads lyrics directly on demand via
  `wavora_media::load_lyrics` (checking sidecars, then embedded tags via
  `lofty` with cover-art decoding disabled), validating TTML media bindings
  against `duration_ms` and `Catalog::audio_signature(track_id)`.
- The active track's parsed `CurrentLyrics` remains resident in `App` memory
  for the duration of playback and refreshes automatically on track switches,
  sheet opens when absent, and completed index rebuilds.
- Startup runs a best-effort cleanup removing retired `lyrics-v1.sqlite3*` files
  from `$XDG_CACHE_HOME/wavora/`.

### 2. Unified Per-Track Versioned Index & Automatic System Backfill

Use `tracks.metadata_version` (`METADATA_INDEX_VERSION`) and
`tracks.acoustic_fingerprint_algorithm` (`ACOUSTIC_FINGERPRINT_ALGORITHM`) as
the single source of truth for index freshness via
`CachedAudioEvidence::needs_index_refresh()`:

- **Schema Migration & Dead-Table Reclamation (`SCHEMA_VERSION = 4`):**
  - `CatalogReader` accepts read-only connections on schemas `v2..=v4`.
  - Writable opens atomically upgrade `v2 -> v3 -> v4`: adding
    `tracks.metadata_version` (default `1`), dropping any retired pre-ADR-0008
    SQLite artwork tables (`artwork_variant`, `artwork`, `track_artworks`,
    `artworks`), and running best-effort `VACUUM` + `PRAGMA wal_checkpoint(TRUNCATE)`
    immediately after committing when legacy artwork tables were present.
- **Versioned Artwork Disk Cache (`ARTWORK_CACHE_VERSION`):**
  - `ArtworkDiskCache::ensure_format_version()` stamps `.format-version` in
    `$XDG_CACHE_HOME/wavora/artwork/`. Existing v1 caches without a marker are
    preserved in place; future version mismatches automatically clear stale
    thumbnails before regeneration.
- **System-Level Automatic Backfill (All Scan Policies):**
  - At startup, `App::new` inspects the loaded `audio_evidence_cache` for any
    available track where `needs_index_refresh()` is true (caused either by a
    release bumping `METADATA_INDEX_VERSION` / `ACOUSTIC_FINGERPRINT_ALGORITHM`,
    or by an interrupted manual rebuild leaving `metadata_version = 0`).
  - Under `ScanPolicy::Startup`, the normal root + loose-track startup scan
    refreshes stale rows through `EvidenceLookup::RefreshMetadata` (skipping
    30-second PCM decoding and Chromaprint recomputation when audio bytes are
    unchanged).
  - Under `ScanPolicy::Manual`, Wavora still respects manual folder discovery
    (no directory walks, no tombstoning), while automatically queueing a
    targeted `LibraryScanner::refresh_tracks(stale_paths)` pass for only the
    stale catalog rows so schema upgrades and interrupted rebuilds converge
    without user intervention.

### 3. Unified Manual Rebuild (`App::rebuild_library_index`)

Replace the retired lyrics rebuild card with a unified **Library index → Rebuild
index** control alongside **Folder sync** inside Settings → Library → Library
scanning:

1. Atomically mark all available catalog rows stale via
   `Catalog::invalidate_metadata_index()` (`UPDATE tracks SET metadata_version = 0 WHERE available = 1`), preserving `TrackId`s, playlists, favorites, playback
   history, and decoded PCM/Chromaprint evidence.
2. Reload `audio_evidence_cache` into `LibraryScanner`, queue
   `LibraryScanner::clear_artwork_cache()` ahead of scans in FIFO order, and
   bump `App::artwork_generation()`.
3. Reconcile all configured roots and loose tracks through the normal scanner
   pipeline (which hits `EvidenceLookup::RefreshMetadata` for unchanged files,
   re-probing metadata and rebuilding 384 px thumbnails without re-decoding PCM).
4. Because progress commits per bounded `LibraryPage` chunk with
   `metadata_version = METADATA_INDEX_VERSION`, closing Wavora mid-rebuild leaves
   only unfinished rows at `0`; the next startup automatically resumes just
   those remaining rows via the automatic backfill path above — with no separate
   rebuild-state table.
5. On completion across all queued rebuild commands (signalled by the FIFO
   `LibraryCommand::FinishIndexRebuild` → `LibraryEvent::IndexRebuildCompleted`
   barrier so concurrently added folders or watcher batches cannot race with
   completion), run `Catalog::maintenance_checkpoint()` (`PRAGMA optimize; PRAGMA wal_checkpoint(PASSIVE)`),
   bump `artwork_generation` so `wavora-ui` clears `RESOLVED_HASHES` and
   invalidates `ArtworkCache` / `ArtworkGallery` safely (preserving Optics'
   pointer-ABA invariant), and call `refresh_current_lyrics()`.

### Invariants & Behavioral Boundaries

- `[INV-INDEX-01] Durable User State Isolation`: `invalidate_metadata_index` and
  `rebuild_library_index` never delete `tracks` rows, reassign `TrackId`s, or
  mutate playlists, favorites, playback history, or unchanged PCM/Chromaprint
  evidence.
- `[INV-INDEX-02] Convergent Per-Track Backfill`: Any available track with
  `metadata_version != METADATA_INDEX_VERSION` or stale acoustic fingerprint
  algorithm automatically refreshes on startup under both `ScanPolicy::Startup`
  and `ScanPolicy::Manual` without discovering unimported files in manual mode.
- `[INV-INDEX-03] Zero Persistent Lyrics Cache`: Wavora never creates or writes
  a persistent lyrics database; lyric resolution runs purely on demand on the
  playback I/O worker.

## Consequences

### Positive

- Eliminates an entire background thread, a second SQLite WAL database, 30+ MiB
  of redundant serialized JSON, and a confusing lyrics-only rebuild workflow.
- External sidecar and embedded lyric edits take effect immediately on track
  selection or lyrics refresh with zero cache invalidation bugs.
- Future catalog columns (`year`, `genre`, `track_number`, `replaygain`, etc.)
  backfill cleanly across all scan policies by bumping `SCHEMA_VERSION` and
  `METADATA_INDEX_VERSION`, reusing expensive PCM/Chromaprint evidence.
- Existing databases carrying retired pre-ADR-0008 artwork BLOB tables compact
  automatically from >150 MiB to a few megabytes with zero data loss.
- Replacing folder artwork (`cover.jpg`) or fixing corrupted thumbnails now
  updates live in the UI after clicking **Rebuild index** without restarting.

### Negative / Trade-offs

- Switching tracks reads and parses the selected track's sidecar or embedded
  header directly (~1–5 ms on local storage, asynchronous on `PlaybackIo`).
  High-latency network mounts may observe slightly longer lyric load latency
  than a warm disk cache; this is acceptable until Wavora introduces whole-library
  lyrics search or track-list lyric indicators.
- Manual index rebuild clears cached disk thumbnails upfront, so tracks on
  temporarily offline drives regenerate thumbnails lazily once reconnected.

## Rejected Alternatives & Negative Knowledge

### Retain Persistent `lyrics-v1.sqlite3` Cache (ADR-0020) (Rejected)
- **Why considered**: Avoids re-parsing tags/sidecars on repeated track loads.
- **Why rejected**: Without whole-library lyrics search or list badges, caching
  every track's parsed timeline as JSON duplicates disk sidecars, adds a
  dedicated worker thread and database lifecycle, and forces users to manage a
  separate lyrics rebuild UI.

### Drop and Recreate `library.sqlite3` on Rebuild (Rejected)
- **Why considered**: Simplest possible "rebuild database" implementation.
- **Why rejected**: Destroys irreplaceable user data (playlists, favorites,
  playback history, durable `TrackId`s) and forces multi-minute full-library
  30-second PCM decoding and Chromaprint recomputation.

### Separate `rebuild_pending` Flag Table for Resumption (Rejected)
- **Why considered**: Explicit durable flag for interrupted manual rebuilds.
- **Why rejected**: Redundant once `tracks.metadata_version = 0` encodes per-row
  pending state directly; unifying automatic upgrade backfill and interrupted
  rebuild resumption eliminates an entire class of state-machine drift.

## Verification

- `wavora-library`: `migrates_v2_without_resetting_identity_history_or_audio_evidence`,
  `migrates_v3_drops_legacy_artwork_tables_and_reclaims_space`, and
  `invalidate_metadata_index_marks_only_available_tracks_and_preserves_user_data`.
- `wavora-media`: `disk_cache_clears_and_tracks_format_version` and
  `reuses_signature_only_for_an_unchanged_file_observation`.
- `wavora-app`: `index_rebuild_tests` covering manual-mode automatic stale
  backfill, full manual rebuild (metadata + artwork cache + live lyrics refresh),
  interrupted rebuild resumption, and retired `lyrics-v1.sqlite3*` cleanup.
- `wavora-ui`: `artwork` invalidation tests preserving Optics pointer-ABA
  invariants and `settings` rebuild status formatting tests.
