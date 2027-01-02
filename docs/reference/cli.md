# CLI Reference

Use `wavora` to open the lyrics stage, play files, scan directories or
manage the local catalog from the command line.

## Synopsis

```bash
wavora [OPTIONS] [AUDIO_FILE | MUSIC_DIRECTORY | VFX_PACK]...
wavora library --help
wavora playlist --help
```

## Options

| Flag | Description |
|---|---|
| `-h`, `--help` | Show this help. |
| `-V`, `--version` | Show the version. |
| `--play` | Play the selected files or folders immediately. |
| `--enqueue` | Append the selection to the queue without interrupting playback. |
| `--visuals` | Alias for `--lyrics`. |
| `--lyrics` | Opens the lyrics stage on startup. |
| `--check-runtime` | Windows. Load the playback plugins and send silent PCM to a test sink. |
| `--check-graphics` | Windows. Render one Chroma Wave frame offscreen and check for opaque pixels and varying colors. Uses the selected [Direct3D 12 adapter policy](configuration.md#environment-variables). |

Each Windows probe takes the first argument position and exits with a
nonzero status on failure. Test the [interactive desktop](../how-to/build-windows.md#open-the-player)
separately for window behavior and audible playback.

## Positional Arguments

Pass existing local paths or `file://` URIs. On Windows, examples include
`file:///C:/Music/Track%201.flac` and `file://server/share/Track.flac`.
Wavora ignores nonexistent paths.

- `AUDIO_FILE` adds a supported file to the scan. Wavora starts playback
  with the first supported file once it appears in the catalog. The library
  determines the subsequent playback order.
- `MUSIC_DIRECTORY` adds a watched library root and scans it immediately,
  including when the saved scan policy is manual.
- `VFX_PACK` installs a local `.wvfx` archive. Use **Settings → VFX** for
  [other pack formats](visuals.md#installing-packs). External packs render on Linux.

## Examples

Open the lyrics stage:

```bash
wavora --visuals
```

Start playback with a file on launch:

```bash
wavora /path/to/music.flac
```

Scan a music directory:

```bash
wavora ~/Music
```

## Headless commands

The first argument `library` or `playlist` selects command mode. Use
`./library` or `./playlist` for a directory with the same name. Command mode
opens the same local catalog as the player without starting a window, audio
device, or scan. Index your music in Wavora first. A read or preflight against
a missing database fails without initializing it.

Commands return one JSON value on stdout unless exporting M3U8. A trailing
`--json` is optional for JSON commands and cannot be combined with `--m3u8`.
On command failure the exit code is 1 and stderr carries a JSON object with an
`error` string. Help and version are plain text.

| Command after `wavora` | Result |
| --- | --- |
| `library list` | Available tracks with ID, title, artist, album, duration in ms, codec, availability and favorite flag |
| `library search QUERY` | Same fields, case-insensitive substring in title, artist or album |
| `playlist list` | Manual playlists, including UUID, name, description and timestamps |
| `playlist show ID` | Playlist (including description) and ordered items with integer `entry_id`, zero-based `position` and track summary, including missing tracks |
| `playlist create NAME` | New empty playlist with a fresh ID, even for an existing name |
| `playlist rename ID NAME` | Trimmed nonempty name and ID |
| `playlist describe ID DESCRIPTION` | Sets or clears the trimmed description on a manual playlist |
| `playlist add ID TRACK_ID` | Appends once. Returns `added` and a new entry ID or null for an existing membership |
| `playlist move ID ENTRY_ID POSITION` | Moves one occurrence within the current bounds |
| `playlist remove ID ENTRY_ID` | Removes one occurrence and compacts positions |
| `playlist delete ID --yes` | Deletes a manual playlist and its entries. Audio files stay intact |
| `playlist import FILE [--dry-run] [--new-id]` | Creates an ordered playlist from JSON or a UTF-8 `.m3u`/`.m3u8` file |
| `playlist import --stdin [--dry-run] [--new-id]` | Reads JSON from standard input |
| `playlist export ID [--m3u8]` | Writes JSON v1 or UTF-8 M3U8 with absolute local paths |

### JSON v1

```json
{
  "version": 1,
  "name": "Evening",
  "id": "813bce46-c454-4f1c-97b7-5d96d9a787da",
  "description": "Quiet ambient records",
  "tracks": [
    {"id": "d450ca10-1375-452a-b2cb-cf6f4e569bbe"},
    {"artist": "Example Artist", "title": "Night Walk", "album": "Live"}
  ]
}
```

Use real track IDs from the destination catalog. The optional top-level
`id` identifies the playlist. Omitting it — or passing `--new-id` on import —
requests a fresh UUID on every invocation. Reuse a fixed ID to retry a request.
An existing manual playlist with the same trimmed name, trimmed description and
ordered IDs is returned unchanged. Any difference is a conflict. Deleting the
playlist frees that ID for reuse. An export includes its ID; pass `--new-id`
(or remove `id`) to import an independent copy.

The optional `description` field carries local playlist notes. Omitting it or
passing `null` or whitespace normalizes to an empty description. Exports omit
`description` when empty and include it when present so local backups and agent
workflows round-trip without losing descriptions.

Each track is either a UUID reference or an exact, case-sensitive title
and artist pair with optional album. Ambiguous or missing metadata, unknown
fields, unknown versions and unavailable tracks for new playlists fail the
entire import. Order and repeats are significant. Input is limited to 16 MiB.
Names can repeat. System playlists are excluded from command operations.

Preflight reports the candidate ID, trimmed name, trimmed description, count
and resolved `track_ids`. It reserves nothing. Creation checks the resolved IDs
again in the write transaction. On database contention, retry with a fixed ID.
For reproducible results, pin the resolved track IDs before committing.

### M3U and M3U8

The file stem becomes the playlist name. Imports accept UTF-8 `.m3u` and
`.m3u8` files (legacy non-UTF-8 encodings are rejected). Paths may be absolute,
relative to the playlist file, or local file URIs. Comments and blank lines are
ignored. Every file must resolve to indexed local music. Streams are
unsupported. Import assigns a fresh playlist ID. Export writes UTF-8 M3U8 with
absolute local file paths and omits the playlist UUID and description. Use JSON
for local backup, retries or exact identity.

See [creating playlists with an agent](../how-to/playlists.md#creating-playlists-with-an-agent).
