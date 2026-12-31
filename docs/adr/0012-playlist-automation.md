# ADR-0012 — Local playlist automation

Accepted on 2026-12-20. Applies to the binary, catalog, application and queue.

Amended by: [ADR-0020](0020-versioned-indexes.md) for the v2 to v3 catalog upgrade.

Note (2026-12-28): JSON v1 adds the optional `description` field for lossless
local backup and agent round-trips (omitted on export when empty and included
in UUID retry equality checks), CLI import adds `--new-id` plus UTF-8 `.m3u`
alongside `.m3u8`, and `playlist describe` manages descriptions from the CLI.
Multi-format playlist import stays in the CLI rather than the GUI `New Playlist`
dialog.

## Decision

Keep one authoritative SQLite catalog. A playlist owns its name and an
ordered sequence of occurrences. Each occurrence points to a stable TrackId.
Multiple occurrences can refer to the same recording. Missing files retain
their identity. Keep the existing v2 storage layout. Reject unknown schema
versions because resetting an unfamiliar catalog destroys user data.

| Responsibility | Owner and rationale |
| --- | --- |
| Shell and exchange formats | The binary dispatches before GUI startup. JSON v1 supports structured input, optional playlist descriptions, exact metadata resolution and UUIDs for local backup and agent automation. Local UTF-8 M3U/M3U8 handles path-based interchange with other players from the CLI. |
| Validation and mutation | The catalog owns manual/system boundaries, ordered creation, duplicate policy, position changes and transactions. GUI and CLI single additions skip duplicates. Explicit sequences preserve repeats. |
| Retry semantics | The caller may supply the playlist UUID. Compare the trimmed name, trimmed description and ordered track IDs, including repeats. Equal requests succeed without rewriting entries. Divergent requests fail, preserving subsequent edits. An omitted ID or explicit `--new-id` always creates a new identity. |
| Presentation | The app checks the same connection's SQLite data version on ticks, invalidates memberships and refreshes previews, selection and queue after an external commit. Polling is throttled and does not force animation. |
| Playback | The domain maps current position and histories by occurrence ID during playlist changes. When an occurrence disappears, prefer another occurrence of the same track, then the first remaining track. |
| Recovery | Read-only preflight and export use a reader. Creation validates availability and writes metadata plus entries in one immediate write transaction. No partial playlist survives an insertion failure. |

## Alternatives and limits

- Direct SQL from an agent would expose migration details and bypass validation.
  A second writable file store needs conflict resolution and move tracking.
  JSON and M3U8 are exchange documents only.
- CLI and standard streams work with ordinary scripts and agents. A daemon,
  HTTP or MCP endpoint would add lifecycle and access-control work without
  a current consumer requiring a persistent connection.
- The command surface supports manual CRUD, explicit ordering, import and
  export. Exact metadata matches fail on ambiguity. Fuzzy substitution could
  select a different recording. Availability is the last indexed state.
- No automatic replacement by name. Names are mutable and nonunique. A UUID
  identifies a live playlist, not a durable request ledger after deletion.
- Playlist descriptions are optional local metadata. A writable v2 catalog
  creates the adjunct `playlist_descriptions` table if missing. Existing
  playlists without a row have no description, and read-only CLI queries treat
  legacy v2 catalogs without that table as empty descriptions. The playlist
  UUID is the primary key and deletion cascades. JSON v1 carries optional
  `description` (omitted when empty on export) and includes the trimmed
  description in UUID retry equality checks so local backups and agent scripts
  round-trip without losing descriptions. Custom cover images remain outside
  the JSON format (local PNG files reconnect automatically when restoring
  under the same UUID). Derived covers remain the fallback, and unrecognized
  JSON fields are still rejected.
- Smart playlists need rule evaluation, update triggers and a decision about
  manual edits. Agents can generate explicit snapshots today. Revisit rules
  when continuous refresh is a product requirement.
- SQLite serializes writers. A long scan may delay or reject a write. A fixed
  UUID allows a safe retry after contention. Preflight cannot reserve matches.
  Changes become visible on a subsequent GUI tick, with no background wakeup.
  Any external catalog commit can trigger a playlist refresh. Cover queries
  limit returned URIs to the existing preview budget.

See the [CLI contract](../reference/cli.md#headless-commands) and
[agent workflow](../how-to/playlists.md#creating-playlists-with-an-agent).
