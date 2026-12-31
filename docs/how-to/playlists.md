# How to Organize Music with Playlists

## Add a track from its context menu

Right-click the track and hover over **Add to playlist** or click it.
Choose **New Playlist** to create a playlist containing that track, or
click existing playlists to toggle membership. A check marks each playlist
that contains the track. The menu stays open for further changes.

Use Up and Down to move, Right to expand, Enter to choose and Left to
return. Escape closes one level at a time. Click outside to close both.

## Manage playlists

1. Open **Playlists** in the top navigation to browse the cover grid.
2. Select **New Playlist** and enter a name. You can add a short description
   and choose a PNG, JPEG or WebP cover. Press Enter or select **Create**.
   Press Escape to cancel.
3. Select **‹ Playlists** at the upper left or press **Alt + Left** to return
   to the grid. Select a cover or title to open that playlist.
   Open **More playlist actions** (⋯) and choose **Edit description**.
   Clear the text and select **Save** to remove it.
4. Hover over a card with available tracks to slide out the record. Move
   to the middle of the exposed vinyl to reveal **Play**, then click to
   listen from the grid. The bars on the record
   show which playlist is active. Hover over the bars to pause or resume,
   or tab to the control and press Enter. Your queue position is preserved.
   Inside the playlist, **Play all** starts playback. **Shuffle all** starts
   a shuffled queue and sets the player to shuffle mode. **Current queue**
   identifies the source.
   In the detail view, the plus adds the current track. A check means it is already in the playlist.
   Double-click a row to play it. Right-click a row for **Move up**, **Move down**
   or **Remove from playlist**. These actions affect only that occurrence,
   even when the playlist includes the same track several times.
5. Open **More playlist actions** (⋯), select **Change cover** and choose
   an image. Review the square crop. Select **Save cover** to update the detail view and grid.
   Wavora saves a PNG copy and leaves the source image untouched.
6. To delete a playlist, open **More playlist actions** (⋯) and select
   **Delete playlist**. Check the name in the dialog and select **Delete playlist** or **Cancel**. Deleting a playlist leaves
   the audio files untouched.

Custom covers live in `playlist-covers/<playlist-id>.png` beside the catalog.
Use `wavora playlist list` to find the UUID. If you replace that file manually,
restart the player to reload it. A rename preserves the cover. Deleting
a playlist removes its description but leaves the PNG on disk. If you
reuse the same UUID, the image will be visible again. Remove the PNG
manually to discard it. JSON exports preserve playlist descriptions while
omitting custom covers; M3U8 exports omit both.

Choose a regular image file up to 24 MiB and 8192 pixels per side.
Wavora crops the center square and saves it at up to 768 pixels per side.
If saving the cover fails during creation, the playlist already exists.
Retry **Save cover** in the same dialog.

If the custom image is missing or undecodable, Wavora checks the first available
tracks in order. It uses the first embedded front cover or supported
sidecar such as `cover.jpg` or `folder.png`. If none is present, the card
shows initials on a themed sleeve. No artwork or playlist metadata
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
  else {
    version: 1,
    id: $id,
    name: "Evening",
    description: "Quiet ambient records",
    tracks: (.[0:12] | map({id}))
  }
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
wavora playlist export "$id" > evening.backup.json
wavora playlist export "$id" --m3u8 > evening.m3u8
```

To restore a deleted playlist with the same UUID (and reconnect any local
custom cover PNG), re-import `evening.backup.json`. To import an exported
backup as a separate copy while the original still exists, pass `--new-id`.

The running player checks for external changes on its frame tick at most
once per second. A suspended player catches up on a later tick. If the
active playlist is deleted the queue returns to the library.

For precise editing use the occurrence ID from `playlist show`. See the
[command and file format reference](../reference/cli.md#headless-commands).
