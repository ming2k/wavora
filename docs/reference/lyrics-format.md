# Wavora Timed Lyrics (W3C TTML)

Wavora adopts the **W3C Timed Text Markup Language (TTML)** standard as its canonical
sidecar format for synchronized lyrics. Wavora's implementation is directly aligned
with the **Apple Music Timed Text / Syllable Lyrics profile**, providing support
for syllable-level word timing, multiple vocal tracks (lead and backing vocals),
and multi-language translations without relying on proprietary formats.

Its canonical filename suffix is `.ttml`.

## File discovery

For an audio track such as `Signal.flac`, Wavora checks sidecar files in the following order:

1. `Signal.flac.ttml` (collision-safe form, prioritizes full filename)
2. `Signal.ttml` (stem form)

The first existing file is loaded. Files must use UTF-8 and must not exceed 4 MiB.

## Architecture

Wavora decodes standard TTML documents directly into its high-performance in-memory
domain representation (`LyricsDocument`). This decouples external industry-standard
exchange formats from internal GPU-accelerated rendering and analysis.

```text
┌────────────────────────────────────────┐
│  W3C TTML File (.ttml / Apple Music)   │
└───────────────────┬────────────────────┘
                    │ quick-xml TTML parser
                    ▼
┌────────────────────────────────────────┐
│  Wavora In-Memory Timed Text Model     │
│  - Logical Tracks (Lead, Backing)      │
│  - Timed Cues (start_ms, end_ms)       │
│  - Text Variants (original, translated)│
│  - Word Segments (karaoke animation)   │
└───────────────────┬────────────────────┘
                    │
                    ▼
┌────────────────────────────────────────┐
│  Active-Cue Calculation & UI Rendering │
└────────────────────────────────────────┘
```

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
