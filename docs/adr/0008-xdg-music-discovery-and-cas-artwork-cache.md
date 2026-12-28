# ADR-0008: XDG User Music Discovery, Content-Addressed Disk Artwork Cache, and Single-Probe Media Ingestion

- Status: Accepted
- Date: 2026-12-16
- Deciders: maintainer
- Supersedes: ADR-0003
- Amended by: [ADR-0022](0022-unified-versioned-library-index-and-on-demand-lyrics.md) for schema v4 legacy artwork table reclamation and format-versioned artwork cache invalidation

> Compatibility note for current releases. The v1 upgrade described below
> is historical. The [current catalog contract](../reference/configuration.md#recovery-and-version-compatibility)
> requires v2 for existing databases.

## Context

Wavora's initial library ingestion and artwork caching design revealed three structural defects as the catalog and UI matured:

1. **No First-Run XDG Music Discovery.** `PersistenceStore::discover()` honored the XDG Base Directory Specification (`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`) via `directories::ProjectDirs`, but `AppConfig::default()` left `library_roots` empty and never consulted the XDG User Directories specification (`XDG_MUSIC_DIR`, via `directories::UserDirs::audio_dir()`). Launching Wavora on a desktop with an existing `~/Music` library landed on an empty Home screen requiring manual folder selection.
2. **Artwork BLOBs Coupled to the Primary User-Data Database (ADR-0003).** Storing JPEG thumbnail BLOBs inside `library.sqlite3` (`XDG_DATA_HOME`) violated XDG data/cache separation and caused four concrete problems:
   - *Mixed durability semantics*: playlists, favorites, and listening history are irreplaceable user data (`XDG_DATA_HOME`), whereas cover thumbnails are regenerable derived cache (`XDG_CACHE_HOME`).
   - *Database bloat and page-cache pollution*: large binary payloads inflated `library.sqlite3`, amplified WAL write volume during scans, and evicted hot metadata pages from SQLite's cache.
   - *No orphan garbage collection*: removing tracks or replacing covers left unreferenced BLOBs behind without reclamation.
   - *Resolution mismatch*: thumbnails were stored at `256px` while the now-playing surface (`320px`) and album gallery (`384px`) required higher resolution, causing visible upscaling blur and wasted Lanczos3 passes.
3. **Redundant Per-File Probes and Duplicate Album-Art Encoding.** During scanning, `scan_path` opened each audio file up to three times (once for `rodio` duration/PCM, once for `symphonia` tags, and a third time for `symphonia` embedded artwork) and decoded/re-encoded cover art for every track even when every track in an album shared identical raw cover bytes.

## Decision

Following KISS and Occam's Razor, we adopt a clean separation of concerns across configuration, durable catalog state, regenerable disk cache, and media ingestion:

### 1. One-Shot XDG User Music Discovery

- `AppConfig` gains a single boolean guard: `default_music_root_seeded: bool` (default `false`).
- During normal startup (when no explicit CLI paths were passed) and while `default_music_root_seeded` is `false`:
  1. Resolve the platform's default music directory by honoring the `XDG_MUSIC_DIR` environment variable first, then falling back to `directories::UserDirs::new().and_then(|u| u.audio_dir())` (which parses `~/.config/user-dirs.dirs` on Linux and falls back to `~/Music`).
  2. If the directory exists and is readable, canonicalize it, add it to `config.library_roots`, and scan/watch it automatically.
  3. Persist `default_music_root_seeded = true` regardless of whether a directory was found.
- Existing configurations with non-empty `library_roots` automatically normalize `default_music_root_seeded = true` so upgrades never inject unwanted roots.
- If a user later removes the seeded music directory in Settings, the guard remains `true` and Wavora will never re-add it.

### 2. XDG-Separated Content-Addressed Artwork Cache (Superseding ADR-0003)

- **Primary Catalog (`$XDG_DATA_HOME/wavora/library.sqlite3`)**:
  - Remove the `artworks` and `track_artworks` tables entirely (`SCHEMA_VERSION = 2`).
  - Store `artwork_hash BLOB CHECK(artwork_hash IS NULL OR length(artwork_hash) = 32)` directly as a column on `tracks`, eliminating `LEFT JOIN track_artworks` from every catalog query.
- **Derived Disk Cache (`$XDG_CACHE_HOME/wavora/artwork/<ab>/<blake3_hex>.jpg`)**:
  - Store cover thumbnails as content-addressed **square** JPEG files (max edge `384px`, quality `85`, downscaled via `FilterType::Triangle`) sharded into 256 two-hex-character subdirectories under `XDG_CACHE_HOME`. Because cached thumbnails are already square and bounded to `384px`, the UI decodes them straight to RGBA and uploads to the GPU with **zero runtime CPU resize** (the GPU sampler handles downscaling for `256px` / `320px` / `384px` slots).
  - Hash the **raw source artwork bytes** (`blake3`) before decoding: when a file is already present at `<ab>/<hash>.jpg`, image decoding and JPEG encoding are skipped completely (album-level deduplication at zero CPU cost).
  - Writes are lock-free and crash-safe via private (`0700`/`0600`) temp-file creation in the shard directory followed by atomic `rename`.
  - Reads are lock-free `fs::read` lookups executed across a 2–4 thread MPMC `ArtworkWorker` pool, each holding a concurrent SQLite WAL `CatalogReader`.
  - **Bounded LRU GPU Texture Cache**: `ArtworkGallery` retains up to `128` uploaded GPU textures across view transitions (cancelling off-screen in-flight decodes without dropping ready textures), making Home ↔ Albums ↔ Recent ↔ Playlists navigation instantaneous.
  - **Self-healing**: if `~/.cache` is cleared externally or a cached file is truncated/corrupted on disk, the UI artwork worker evicts the broken entry, falls back to `load_artwork(uri)`, decodes the cover, remembers `uri -> hash` in memory, and backfills the `384px` square CAS entry.
  - **Generation-guarded garbage collection**: after a scan session completes, the background scanner prunes any cached file whose hash is no longer referenced by an available track in `tracks` (and removes empty shard directories), guarded by a monotonic `scan_generation` counter so a prune queued after one root finishes can never race with a subsequent queued scan.

### 3. Single-Probe Media Ingestion

- Consolidate container tag reading, container duration extraction (`n_frames / sample_rate`), and embedded artwork extraction into a single `symphonia` format probe per file (`probe_media_metadata`).
- Fall back to `rodio::Decoder::total_duration()` only when container headers omit frame counts, and skip opening `rodio::Decoder` entirely on moved-file fast paths when container duration is already known.
- Remove `ArtworkThumbnail` from `wavora-domain` and raw thumbnail payloads from `ScannedTrack`; scanner-to-app events carry only the 32-byte `artwork_hash`.

## Alternatives Considered

- **Retain SQLite BLOBs in `library.sqlite3` (ADR-0003).** Rejected: mixes regenerable cache into user data, bloats backups, pollutes SQLite's page cache, and requires `VACUUM` for reclamation.
- **Dedicated Cache SQLite Database (`$XDG_CACHE_HOME/wavora/artwork-cache.sqlite3`).** Considered: cleanly separates cache from user data and enables SQL-based LRU caps, but introduces a second database lifecycle (schema, WAL/checkpoint, connection management, `incremental_vacuum`) for a workload where typical music libraries have only hundreds to a few thousand unique album covers. Rejected in favor of a zero-lock POSIX CAS directory under Occam's Razor.
- **Prompting the User Before Importing `XDG_MUSIC_DIR`.** Rejected: adds unnecessary UI state, localization surface, and friction for a read-only, non-destructive scan of the user's standard music folder.

## Consequences

- **Out-of-the-Box First Launch:** Users with an existing XDG music directory see their library populate automatically without manual setup, while explicit removals remain respected permanently.
- **Lean, Fast Primary Catalog:** `library.sqlite3` stays small (megabytes even for large libraries) and track queries drop all artwork joins.
- **Crisp, Instant Covers Across All UI Surfaces:** Square `384px` CAS JPEGs cover `256px`, `320px`, and `384px` textures with zero runtime CPU resizing, parallel decoding, and an LRU GPU texture cache that makes view switching instantaneous.
- **Lower Scan I/O and CPU:** Single-probe extraction eliminates redundant file opens, and raw-byte BLAKE3 deduplication avoids decoding/encoding the same album cover across tracks.
- **Lossless v1 → v2 Catalog Upgrade:** Upgrading from `SCHEMA_VERSION = 1` migrates in place inside a single transaction—adding `tracks.artwork_hash`, dropping `track_artworks` and `artworks`, invalidating `modified_ns` only for tracks that previously had covers so the next scan backfills their 384px CAS entries, preserving all playlists, favorites, and playback history, and running `VACUUM` to reclaim freed BLOB pages immediately.
