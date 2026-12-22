# How to Organize Music with Playlists

1. Open **Playlists** from the navigation rail, enter a name, and select
   **Create**. This creates the playlist and enters its detail view.
2. Use **List** for a compact playlist selector or **Covers** for a visual
   collection. Cover cards keep the playlist name centered beneath the
   artwork and use a clear hover treatment without repeating local-only
   metadata. Wavora saves this selection as a local preference.
3. Select a playlist to enter its detail level. The header shows a
   lightweight Unix-style path such as `Playlists / Road trip`.
4. Hover the parent segment to reveal an accent underline and select it
   to return to the collection.
5. In the detail view, use the local editing actions to add the playing
   track, remove a selected entry, reorder entries, or delete the
   playlist. Deleting a playlist returns you to the collection. Playback
   remains available from the detail table and persistent player controls.

For a custom cover, place a square PNG in `playlist-covers/<playlist-id>.png`
beside the catalog, under the Wavora data directory. Use `wavora playlist list`
to find the UUID. Restart the player after replacing an image. A rename
preserves the cover. Exported playlists do not include image bytes.

If the custom image is missing or undecodable, Wavora checks the first available
tracks in order. It uses the first embedded front cover or supported
sidecar such as `cover.jpg` or `folder.png`. If none is present, the card
uses a theme-colored Wavora placeholder. No artwork or playlist metadata
is fetched from a network service.

## Creating playlists with an agent

Start with an indexed library. An agent can search without launching the
player. The following example needs Bash, jq and uuidgen. Replace the artist
with one in your library. Run it in a new directory.

```bash
set -euo pipefail
wavora library search "Brian Eno" --json > candidates.json
jq -e --arg id "$(uuidgen)" '
  if length == 0 then error("No matching tracks")
  else {version: 1, id: $id, name: "Evening", tracks: (.[0:12] | map({id}))}
  end' candidates.json > evening.wavora.json
wavora playlist import evening.wavora.json --dry-run
```

Review the order and duration in the candidate list. To commit, run the
following commands with the same saved file. If the process is interrupted,
retry the import without regenerating the file.

```bash
wavora playlist import --stdin < evening.wavora.json
id=$(jq -r .id evening.wavora.json)
wavora playlist show "$id"
wavora playlist export "$id" --m3u8 > evening.m3u8
```

The running player checks for external changes on its frame tick at most
once per second. A suspended player catches up on a later tick. If the
active playlist is deleted the queue returns to the library.

For precise editing use the occurrence ID from `playlist show`. See the
[command and file format reference](../reference/cli.md#headless-commands).
