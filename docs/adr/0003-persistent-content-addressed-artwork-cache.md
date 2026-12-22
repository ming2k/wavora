---
id: ADR-0003
title: "Persistent Content-Addressed Artwork Thumbnail Cache"
status: superseded
date: 2026-08-28
scope: ui/wavora-ui, media/wavora-media, catalog/wavora-library, storage/cache
superseded_by: ADR-0008
negative_knowledge: true
---

# 0003. Persistent Content-Addressed Artwork Thumbnail Cache

- Status: Superseded by [ADR-0008](0008-xdg-music-discovery-and-cas-artwork-cache.md)
- Date: 2026-08-28
- Deciders: Wavora Maintainers

---

## Context and Problem Statement

Rendering album grids, playlist covers, and track rows requires fast access
to album artwork. Re-opening and decoding embedded cover images or sidecar
files (`cover.jpg`, `folder.png`) from every audio file on each launch causes
redundant disk I/O, repeated JPEG/PNG decoding, and visible cover pop-in when
scrolling large libraries. Furthermore, every track in an album typically
embeds an identical copy of the album cover, multiplying storage cost if
cached per track.

## Decision Drivers

- Sub-millisecond cover retrieval for UI grids and the Visual Stage without
  blocking the Optics host thread.
- Deduplicate identical artwork across tracks in the same album.
- Keep all persistent library state inside the existing SQLite WAL catalog
  with concurrent read access.

## Decision Outcome

1. **Thumbnail Extraction & Hashing (`wavora-media::artwork`)**:
   - `extract_thumbnail(uri)` loads embedded front-cover or sidecar artwork,
     downscales it to `THUMBNAIL_MAX_EDGE = 256` pixels, encodes it as
     `image/jpeg`, and hashes the encoded bytes with BLAKE3
     (`artwork_hash(bytes) -> [u8; 32]`) to produce
     `wavora_domain::ArtworkThumbnail`.
2. **Content-Addressed SQLite Schema (`wavora-library`)**:
   - `artworks (hash BLOB PRIMARY KEY NOT NULL, mime_type TEXT NOT NULL, width INTEGER NOT NULL, height INTEGER NOT NULL, data BLOB NOT NULL)`
     stores each unique thumbnail once via `INSERT OR IGNORE`.
   - `track_artworks (track_id TEXT PRIMARY KEY NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, artwork_hash BLOB NOT NULL REFERENCES artworks(hash) ON DELETE CASCADE)`
     maps tracks to their thumbnail hash via `INSERT OR REPLACE`.
3. **Concurrent WAL Fast-Path (`wavora-ui::artwork`)**:
   - On startup, `configure_artwork_catalog(app.catalog_path())` registers the
     catalog path.
   - The background `ArtworkWorker` opens a read-only WAL `CatalogReader` and
     queries `CatalogReader::artwork_by_uri(&job.uri)` before falling back to
     direct file extraction (`load_artwork`).
   - GPU texture uploads are bounded per frame (`GALLERY_LOOKUPS_PER_FRAME = 8`)
     inside `ArtworkGallery::prepare(device)`.

## Consequences

### Positive

- Identical album covers across 10–20 tracks store one BLOB in `artworks`.
- UI scrolling reads pre-sized thumbnails from SQLite WAL concurrently with
  background scans without touching individual audio files.
- Foreign-key `ON DELETE CASCADE` keeps mappings consistent with track rows.

### Negative / Trade-offs

- `library.sqlite3` grows proportionally to the number of unique albums
  (bounded by 256 px JPEG compression).
- Re-extracting high-resolution covers for full-size display still falls back
  to the source audio/sidecar path when needed.

## Rejected Alternatives & Negative Knowledge

### Loose Files in an XDG Cache Directory (Rejected)

- **Why considered**: Standard filesystem cache layout.
- **Why rejected**: Creates thousands of small files, requires separate
  atomic-write and orphan-cleanup machinery, and loses transactional
  consistency with `tracks` rows in `library.sqlite3`.

### Decode On-Demand Without Persistence (Rejected)

- **Why considered**: Zero disk overhead.
- **Why rejected**: Re-parses audio containers on every cold launch,
  producing noticeable cover pop-in and unnecessary disk I/O on large
  libraries.

## Verification

- `wavora-library` unit tests verifying `artworks` deduplication,
  `track_artworks` mapping, and `CatalogReader::artwork_by_uri` WAL reads.
- `wavora-media::artwork` unit tests for thumbnail scaling and BLAKE3 hashing.
