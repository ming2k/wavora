# How to Organize Music with Playlists

1. Open **Playlists** in the top navigation to browse the cover grid.
2. Select **New Playlist** and enter a name. You can add a short description
   and choose a PNG, JPEG or WebP cover. Press Enter or select **Create**.
   Press Escape to cancel.
3. Select **Back to playlists** above the title to return to the collection.
   Select a cover to open that playlist. The pencil opens **Edit description**.
   Clear the text and select **Save** to remove it.
4. Select **Play** to start the playlist. **Current queue** means the playlist
   is the playback source. Use the same button to pause and resume.
   The plus adds the current track. A check means it is already in the playlist.
   Double-click a row to play it. Right-click a row for **Move up**, **Move down**
   or **Remove from playlist**. These actions affect only that occurrence,
   even when the playlist includes the same track several times.
5. Select **Change cover** in the detail view, choose an image and review the
   square crop. Select **Save cover** to update the detail view and grid.
   Wavora saves a PNG copy and leaves the source image untouched.
6. To delete a playlist, select the trash icon. Check the name in the dialog
   and select **Delete playlist** or **Cancel**. Deleting a playlist leaves
   the audio files untouched.

Custom covers live in `playlist-covers/<playlist-id>.png` beside the catalog.
Use `wavora playlist list` to find the UUID. If you replace that file manually,
restart the player to reload it. A rename preserves the cover. Deleting
a playlist removes its description but leaves the PNG on disk. If you
reuse the same UUID, the image will be visible again. Remove the PNG
manually to discard it. Playlist exports omit descriptions and covers.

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
