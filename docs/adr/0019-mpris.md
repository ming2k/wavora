---
id: ADR-0019
title: "Linux desktop playback control over MPRIS"
status: accepted
date: 2026-12-28
scope: domain/wavora-domain, media/wavora-media, app/wavora-app, ui/wavora-ui
superseded_by: null
negative_knowledge: true
---

# 0019. Linux desktop playback control over MPRIS

- Status: Accepted
- Date: 2026-12-28
- Extends: [ADR-0017](0017-playback-pipeline.md)

## Context and Problem Statement

Desktop shells, media keys and command-line clients need to discover each
running player, observe its current selection and control it while the window
is idle. A queue can contain multiple occurrences of one file. The audio
worker can still have events in flight when a remote client changes selection.

## Decision Drivers

Keep queue selection, history, persistence and the output clock consistent
across local and remote actions. Keep bus traffic off the rendering and audio
paths. A missing session bus must leave local playback usable.

## Decision Outcome

The Linux GUI runner owns one `wavora_platform::Session`, exported from
the MPRIS adapter. Each process registers
`org.mpris.MediaPlayer2.wavora.instance<PID>` on the session bus at
`/org/mpris/MediaPlayer2`. The [root](https://specifications.freedesktop.org/mpris/latest/MediaPlayer2_Interface.html)
and [Player](https://specifications.freedesktop.org/mpris/latest/Player_Interface.html)
interfaces use `mpris-server` and its zbus runtime. CLI operations and headless
`App` instances never register. Shutdown cancels the worker and joins it.

### Invariants & Behavioral Boundaries

- The adapter holds a snapshot and a bounded command sender. Only the event
  loop mutates `App`. A request wakes the loop, which drains audio events
  before dispatching commands. The queue holds 32 requests. Saturation fails
  immediately. After two seconds the caller times out and queued requests
  whose receivers have closed are skipped. Acknowledgement means the app
  processed the command. Audio state still follows worker events.
- `PlaybackQueue` owns skip capabilities, including shuffle history and the
  distinction between repeat-one and an explicit skip. Remote Previous
  always navigates. The local restart-after-four-seconds gesture stays local.
  Inactive skips select silently and load on Play. Seeking requires a loaded
  track with known duration. Stop advances the generation so old audio
  events cannot restart the transport.
- The object path combines the catalog UUID and selection generation.
  SetPosition checks the live path and range again at dispatch. Seek clamps
  negative targets to zero and delegates past-end targets to Next.
- `TransportClock` supplies the raw output timeline in milliseconds.
  The adapter converts to signed microseconds. Normal advancement updates
  the read snapshot silently. A changed seek generation emits Seeked.
  A single pending wake coalesces state changes for slow bus consumers.
- Metadata includes the current file URI and, when present, a local
  [cached cover](0008-xdg-music-discovery-and-cas-artwork-cache.md).
  Clients with session bus access can read these paths and control playback.
  The interface accepts no arbitrary URIs or library edits.

### Lyrics in track metadata

Use [`xesam:asText`](https://wiki.freedesktop.org/Specifications/mpris-spec/metadata/)
for the complete readable text of the selected source. Session bus clients
can read it even when the lyrics view is closed.

- `LyricsContent::plain_text` preserves plain paragraphs and projects timed
  cues in validated order. Original vocal lines include backing voices and
  repeats. Explicit translations, romanizations, marks and tags stay out.
  Unlabelled simultaneous lines retain their source order.
- The playback worker prepares `CurrentLyrics` once per load, pairing source,
  origin, track and shared text. The app checks both track and request serial
  before installing it. A same-track refresh retains the previous result
  until a replacement, absence or failure is known.
- The adapter shares the immutable string across snapshots. Changes to the
  exported text trigger a Metadata update. Scrolling, highlighting, seeking
  and refreshing identical text produce no lyric notifications.
- Omit empty, NUL-containing or oversized text. Wavora caps this field at
  256 KiB of UTF-8 because clients receive the full metadata map on updates.
  This local budget leaves in-app lyrics and the source size limit intact.

## Consequences

### Positive

Clients share the same playback engine and settings as the GUI. Concurrent
instances have distinct names. Reading Position needs no periodic D-Bus
broadcasts or extra render loop.

### Negative / Trade-offs

- Buffering maps to Playing. Volume clamps to 0–1. Rate zero pauses and
  in-range values select the nearest supported speed from 0.5× to 2×.
- Shuffle and repeat-one remain mutually exclusive. Playlist looping is
  unsupported. Selecting either mode clears the other.
- Window management, Quit, OpenUri, TrackList and Playlists are outside this
  transport interface. A failed bus connection requires a new GUI session
  to register again.

## Rejected Alternatives & Negative Knowledge

| Alternative | Benefit | Reason rejected |
|---|---|---|
| Attach D-Bus directly to the audio controller | Short dispatch path | Bypasses queue reservations, history, preferences and selection checks. |
| Bind the service to every App | Simple automatic startup | Headless tests and background jobs could publish players. |
| Implement D-Bus signatures manually | Full introspection control | Duplicates standard property types and signal encoding provided by the typed server. |
| Forward keyboard shortcuts | Shares input handlers | Toggle cannot represent idempotent Play and Pause. Local Previous can restart a track. |
| Poll and publish position | Simple periodic synchronization | Wakes idle processes and violates the Position signal contract. |
| Send LRC or a changing active line in `xesam:asText` | Some clients could show timed lines | Consumers expect readable text. Per-line updates repeatedly transmit unrelated metadata. |
| Add a private synchronized lyrics interface | Can preserve segment timing | No current consumer requires a second protocol or its versioning cost. |

## Verification

Unit tests in [the MPRIS adapter](../../platforms/linux/crates/wavora-platform-linux/src/mpris/tests.rs) cover stale positions, bounds,
silent navigation and cached artwork. CI runs the wire test separately on both architectures. To reproduce it locally, use
`dbus-run-session`, `gdbus`, Bash and GNU timeout installed.

```sh
dbus-run-session -- env WAVORA_PRIVATE_BUS=1 cargo nextest run -p wavora-platform-linux --lib --run-ignored only -E 'test(mpris::tests::private_bus)'
```

The test creates a temporary catalog and two WAVs, uses the test audio sink,
waits for event-loop wakeups, exercises methods and writable properties,
checks repeated LRC lines in `xesam:asText`, verifies removal on skip,
observes PropertiesChanged and Seeked, then checks name release.
