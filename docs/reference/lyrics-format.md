# Lyrics in Wavora

Wavora reads local lyrics in the background when a track loads. Audio files
are opened read-only. No network lookup, tag writing or library rescan is needed.

## Sources

| Location | Recognized input |
| --- | --- |
| Beside `Signal.flac` | `Signal.flac.ttml`, `Signal.ttml`, `Signal.flac.lrc`, `Signal.lrc` |
| FLAC, Ogg Vorbis and Opus | Vorbis comments named `LYRICS`, `SYNCEDLYRICS`, `UNSYNCEDLYRICS` or `LYRICS_TTML` |
| MP3 | ID3v2 `USLT`, `SYLT` and user text frames with the lyric names above |
| M4A (AAC or ALAC) | MP4 `©lyr` |

Text fields can hold plain text, LRC, Enhanced LRC or TTML. Wavora detects
timing from the payload, even for `USLT`. The custom `LYRICS_TTML` field
specifically requires TTML. Sidecars use UTF-8. Each sidecar or decoded text
candidate is limited to 4 MiB. ID3 SYLT supports millisecond and MPEG frame
clocks, Latin-1, UTF-8 and UTF-16. Line breaks separate lines, and multiple
timestamps within a line define segments.

## Selection and playback

Each candidate must pass parsing, timeline validation and applicable media
binding checks. A failure leaves the remaining candidates eligible. Wavora
keeps diagnostics for rejected candidates and reports a load error if none
succeed. A missing lyric is distinct from a broken one.

1. Prefer timed segments, then timed lines, then plain text.
2. At equal precision, prefer TTML for its vocal tracks and translations.
3. On a further tie, prefer a sidecar, then the full audio filename over
   the stem. Equivalent embedded candidates keep their tag order.

The media layer supplies `LyricsContent` and source information. Timed
formats share one `LyricsDocument`, playback clock and GPU lyric window.
Click a timed line to seek, or drag and release to select the centered line.
Plain text preserves paragraphs and scrolls freely without generating
timestamps, active lines, seeks or synchronized shader input.

## Indexing and refresh

Scans check lyrics in the background even when audio metadata is unchanged.
The default startup scan fills missing or outdated entries. Manual mode waits
for a scan, a watched audio change or playback. Playback rechecks all candidate
paths, so adding a higher-priority sidecar also invalidates a previous result.

Use **Settings → Library → Lyrics index → Clear and rebuild** when an old
result survives a normal scan. Wavora clears the [local index](configuration.md#file-locations),
including cached searches that found no lyrics. It then checks all available
catalog tracks in the background, including individually imported files.
The current track refreshes when the sweep finishes. Audio files, sidecars,
favorites, playlists and play counts stay intact.

The indexed count includes confirmed absences. Skipped tracks could not be
read or cached reliably and remain eligible for later scans. If Wavora closes
during a rebuild, the next launch resumes the requested work even in manual
scan mode. Entries already committed with matching source keys are reused.

## Desktop lyrics over MPRIS

On Linux, clients on your session bus can read the selected track’s lyrics
even when the lyrics view is closed. With Wavora running, use this command
after the lyrics load.

```sh
playerctl -p wavora metadata xesam:asText
```

The field contains plain text. Timed tracks include original lines in playback
order, including backing vocals and repeats. Explicitly tagged translations
and romanizations are excluded. Wavora keeps unlabelled parallel lines.
Desktop clients decide whether to display the text.

The field is absent while a new track loads, when no usable lyrics exist,
or when the complete text exceeds Wavora’s 256 KiB export limit.
The in-app lyrics view still uses the full selected source.
See [ADR-0019](../adr/0019-mpris.md).

## LRC and Enhanced LRC

```text
[ti:Sea breeze]
[offset:+100]
[00:01.20][00:05.20]Repeated line
[00:08.00]<00:08.00>Sea <00:08.50>breeze<00:09.00>
[00:10.00]
```

Fractions have one to three decimal places. A positive LRC offset advances
lyrics in milliseconds. Multiple leading timestamps repeat a line. An empty
timed line ends the previous line for an instrumental break. Simultaneous
lines remain separate. Inline timestamps are absolute. A final empty marker
closes the last segment. Missing ends use the next line or a four-second
fallback at the end of the timeline.

## TTML

Wavora reads a subset of W3C TTML and Apple Music timed text, including
timed spans, backing vocals and translations.

## Complete examples

Run `wavora --lyrics examples/lyrics/Coastline.flac` from the repository
root. This 24-second instrumental was generated with OpenAI Sound for
Wavora. Its TTML sidecar uses eight lines of original bilingual captions
to demonstrate word highlighting and translation without a vocal track.

- `Shenandoah.mp3` and its TTML sidecar demonstrate a longer vocal recording.
- `Signal.flac.ttml` is a parser fixture for multiple agents, background
  vocals and translations. It has no accompanying audio.

### Minimal document

```xml
<?xml version="1.0" encoding="utf-8"?>
<tt xmlns="http://www.w3.org/ns/ttml"
    xmlns:ttm="http://www.w3.org/ns/ttml#metadata"
    xml:lang="en">
  <head>
    <metadata>
      <ttm:title>Song Title</ttm:title>
      <ttm:agent xml:id="v1" type="person" role="main">
        <ttm:name>Artist Name</ttm:name>
      </ttm:agent>
    </metadata>
  </head>
  <body>
    <div>
      <p begin="00:00:01.200" end="00:00:04.500" ttm:agent="v1">
        <span begin="00:00:01.200" end="00:00:02.000">First </span>
        <span begin="00:00:02.000" end="00:00:04.500">line</span>
      </p>
    </div>
  </body>
</tt>
```

## Profile mapping reference

| TTML Element / Attribute | Wavora Semantic Mapping | Description |
|--------------------------|-------------------------|-------------|
| `<tt xml:lang="...">` | `doc_lang` | Default document language. |
| `<ttm:title>` | `metadata.title` | Track title. |
| `<ttm:agent xml:id="..." role="...">` | `LyricTrack` | Vocalist / performer track. Roles: `main`, `background`. |
| `<ttm:copyright>` | `metadata.rights.copyright` | Copyright and licensing statement. |
| `<itunes:duration>` or `<ttm:duration>` | `media.duration_ms` | Media edit duration binding (1500 ms tolerance). |
| `<p begin="..." end="...">` | `LyricCue` | A timed line cue. |
| `<p ttm:agent="...">` | `cue.track_id` | Routes cue to the declared agent/track. |
| `<span begin="..." end="...">` | `LyricSegment` | Syllable / word-level timing segment for animated playback. |
| `<span ttm:role="x-bg">` | Background vocal cue | Secondary vocal part rendered with distinct styling. |
| `<p xml:lang="...">` | `LyricText (translation)` | Translated text variant associated with matching timestamps. |

## Timestamps

Timestamps accept standard W3C TTML formats:
- **Clock time**: `HH:MM:SS.mmm` (e.g. `00:01:23.456`) or `MM:SS.mmm` (e.g. `01:23.456`)
- **Metric offsets**: `12.345s`, `12345ms`, `2m`, `1h`
