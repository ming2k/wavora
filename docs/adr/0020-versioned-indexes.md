---
id: ADR-0020
title: "Per-track index versions and rebuildable lyrics"
status: superseded
date: 2026-12-28
scope: catalog/wavora-library, media/wavora-media, app/wavora-app
superseded_by: ADR-0022
negative_knowledge: true
---

# 0020. Per-track index versions and rebuildable lyrics

- Status: Superseded by [ADR-0022](0022-unified-versioned-library-index-and-on-demand-lyrics.md)
- Date: 2026-12-28
- Amends: [ADR-0002](0002-event-driven-indexing-and-drift-elimination.md) and [ADR-0012](0012-playlist-automation.md) for catalog upgrades
- Extends: [ADR-0017](0017-playback-pipeline.md) for lyric reads

## Context and Problem Statement

An unchanged audio file can acquire a sidecar or become readable by a new
embedded lyric parser. The audio scanner legitimately skips tag and PCM work
for that file. A user may skip releases or close the application after any
individual observation. A release flag cannot describe which work survived.

## Decision Drivers

- Preserve track identity, history, playlists and expensive audio evidence.
- Keep scan and cache writes off the playback path to the audio device.
- Respect manual scans and support playback before background work finishes.
- Keep cache maintenance independent of catalog change notifications.

## Decision Outcome

Version each independently computed result at its commit boundary.

| Owner | Version and action |
|---|---|
| Catalog | `SCHEMA_VERSION` governs physical layout. A writer upgrades v2 to v3 atomically. Read-only access to v2 stays available. Unknown versions fail closed. |
| Media scanner | `METADATA_INDEX_VERSION` covers the single tag and artwork probe. v2 rows already contain projection 1. A mismatch refreshes the probe with reusable PCM and Chromaprint evidence. |
| Audio identity | Keep the existing acoustic algorithm version and PCM binding protocol. Changing identity semantics requires a dedicated compatibility decision. |
| Lyrics | Bump `LYRICS_INDEX_VERSION` for discovery, ranking, parsing, binding or serialization changes. Missing and mismatched entries require discovery. |

After a successful page commit, `LibraryPage` schedules both written and
unchanged URIs. `LyricsIndex` coalesces requests and resolves committed
identities through a read-only catalog connection on a low-priority worker.
Startup follows the configured scan policy. The ordered playback worker
can fill a missing entry independently. Both use the same selection function.
Only playback publishes `CurrentLyrics` and handles history.

`LyricsCache` stores a single JSON result per TrackId in a private SQLite WAL
database under the cache directory. The filename versions its storage layout.
A row contains the projection version, a source key and the selected content,
format and origin, or JSON null for a confirmed absence. The key covers URI,
duration, PCM signature and file observations for audio and every sidecar slot,
including absent slots. Recheck the key before writing. Publish all fields in
one statement. Interrupted upgrades resume by checking each observed track.
Prune identities removed from the catalog in bounded pages at startup.

An explicit **Clear and rebuild** request clears the lyrics table and sets
a pending request in the same cache transaction. The worker reads available
tracks in keyset pages and releases each catalog snapshot before file I/O.
A restart resumes the pending sweep using per-track keys, including in manual
mode. The request is removed after traversal. It carries no version or claim
about individual results. The playback worker then refreshes the current
selection without recording a play.

### Invariants & Behavioral Boundaries

- A warm scan tests the key without decoding the payload. Playback validates
  cached timelines and media bindings. A cache miss uses the source files.
- Failed reads, uncertain file observations and partially successful searches
  with diagnostics stay retryable. A usable fallback can still be displayed.
- A cache write never advances a scan epoch, records a play or changes
  catalog `data_version`. No global completion flag is required.

## Consequences

### Positive

Upgrading lyric support can backfill existing tracks without decoding PCM,
reassigning IDs or reloading playlist views. A user can remove the cache
while Wavora is closed without losing durable library data.

### Negative / Trade-offs

Cold scans can read tags for every track. Warm scans still stat candidates.
Filesystems that preserve all observed metadata across a rewrite can hide
a change. Concurrent cold playback and backfill may duplicate a read.
Entries larger than 16 MiB after serialization bypass persistence. Unavailable
cache storage degrades to source loading. Playback keeps its current snapshot
until another load. This design provides no live sidecar edit subscription.

## Rejected Alternatives & Negative Knowledge

| Alternative | Benefit | Reason rejected |
|---|---|---|
| Release flag or global completed version | Minimal state | Skipped releases and interrupted scans lose work. |
| Rebuild the whole catalog | Simple control flow | Recomputes PCM and puts user relationships at risk. |
| Separate versions for every tag and artwork field | Fine-grained invalidation | They share a probe and commit. Separate counters would still trigger the same work. |
| Persist lyrics in the main catalog | Foreign-key cleanup | Every background write competes with history and signals external playlist changes. |
| Playback-only parsing or an in-memory LRU | No cache database | Repeats tag reads after restart and leaves unplayed tracks unindexed. |
| Eager parsing inside audio reconciliation | One scan lifecycle | Delays availability and misses independently changing sidecars on unchanged paths. |

## Verification

`migrates_v2_without_resetting_identity_history_or_audio_evidence` exercises
read-only access, migration and reopening. `reuses_signature_only_for_an_unchanged_file_observation`
checks independently stale metadata. Tests matching `lyrics_cache` and
`lyrics_index` cover persistence, invalidation, binding inputs, corrupt rows,
pruning, negative results, fallback and catalog isolation.
