# System Architecture

Wavora separates user interaction, audio decoding, library indexing,
persistence, and GPU rendering across Rust channels and the Portico desktop
stack. Playback history and lyric reads run off the host thread. The
application coordinates subsystems through typed commands, batched pages, and
small immutable snapshots rather than shared mutable locks.

For exact crate responsibilities and dependency edges, see the
[Workspace Reference](../reference/workspace.md).

## Boundary Model

The interface runs on the Portico host thread. It owns headless `App` state
(`wavora-app`), builds the `portico-ui` tree (`wavora-ui`), and dispatches
commands to dedicated workers. Platform-specific integrations are inverted via
`wavora-platform`, `wavora-media::AudioOutputDriver`, and
`wavora-visuals::vfx::VfxGpuBackend`, with concrete OS crates isolated under
`platforms/<os>/crates/` and wired at the `wavora` binary composition root
([ADR-0025](../adr/0025-platform-isolation-and-dip-boundaries.md)). Linux
uses [MPRIS](../adr/0019-mpris.md) (`wavora-platform-linux`) and Windows uses
[SMTC](../../platforms/windows/validation.md) (`wavora-platform-windows`). Both
adapters publish transport snapshots and forward commands to the host thread.
Headless commands never register a player. The Windows session attaches
to Wavora's active window after a track is selected. The UI thread rejects
seek requests for a superseded selection.

[Platform packaging](../../platforms/README.md) belongs to Wavora. Portico
owns window events, native frame behavior and DPI handling. Optics owns
graphics devices and shader dispatch. See the
[Windows build guide](../how-to/build-windows.md) for graphics support,
adapter selection and compatible SDK versions. The [desktop integration
proposal](../adr/0024-desktop-platform-integration.md) records the trade-offs.

An ordered worker writes history and loads local lyrics. The app resolves history against current track metadata and ignores
lyrics for superseded requests. `App::tick` batches scan observations by
session boundary.

```text
user input ──> App state (wavora-app) ──> audio worker ──> stretcher & DSP ──> GStreamer output
                    │                          │
                    │                          └─> audio features (wavora-audio-analysis)
                    │                                      │
                    ├─> SQLite catalog                     └─> visual snapshot
                    │    ▲                                            │
                    │    └── batched observations                     └─> GPU stage renderer
                    │             ▲
                    ├─> scanner and watcher workers ──> artwork cache
                    ├─> playback I/O worker ──> history and local lyrics
                    └─> settings writer ──> atomic JSON preferences
```

This separation keeps ownership unambiguous: the interface does not touch
decoders or filesystem walks, the audio worker does not touch UI or
`optics-gfx`, and `wavora-visuals` has zero dependency on `wavora-media`.

## Playback, Time-Stretching, DSP, and Analysis

The scanner, player and preroll worker share a Symphonia decoder. It uses
libopus for mono and stereo Ogg Opus and produces interleaved floating-point
PCM. GStreamer handles output and requires no codec plugins for these files.
Windows prefers shared WASAPI and reports output device failures. The
[device checks](../../platforms/windows/validation.md) cover endpoint changes.
Decoded PCM passes through the selectable time-stretcher
(`wavora-media::stretcher`: Music phase vocoder, Speech WSOLA, or Tape
varispeed; zero-copy passthrough at `1.0×`) and real-time DSP effects chain
(`wavora-media::dsp`: 15-band equalizer, stereo width, and soft-knee limiter),
then branches to:

1. **Audio analysis** (`wavora-audio-analysis`), extracting 32-band spectrum,
   pitch, loudness, low/mid/high bands, and transients. Seeking clears
   transient history so discontinuities never trigger false beats.
2. **Native output**, pushing PCM into GStreamer (`appsrc`) for format
   conversion, resampling, volume control, and PipeWire/ALSA output.

The playback queue stores durable `TrackId` values and playlist entry IDs.
Each occurrence keeps its own identity when a playlist is reordered.
The application loads entries and tracks together when a playlist opens.
Closing the detail view releases those rows while the queue keeps its source.
Row menus and selection follow the entry ID across edits. The [continuation protocol](../adr/0017-playback-pipeline.md)
prepares one successor and commits the queue at its audible boundary.

The media layer evaluates TTML and LRC sidecars alongside embedded tags.
It ranks valid candidates by timing precision, format and source.
`wavora-domain` validates the shared timeline. Plain text stays scrollable
without entering the synchronized renderer. See the
[Lyrics Format](../reference/lyrics-format.md).

## Reactive Library, Identity, and Artwork Cache

Library indexing combines a cancellable streaming scanner (`ScanScope`) with a
kernel-driven filesystem watcher (`notify`, 300 ms trailing debounce, zero
polling when idle). Both emit events drained by `App::tick` into a batched
`LibraryPage` to avoid a separate catalog transaction for each observation
([ADR-0006](../adr/0006-catalog-commit-boundaries.md)).

Paths, filenames, and embedded tags are treated as mutable observations;
playlists, favorites, history, and startup selection anchor to immutable
`TrackId` records reconciled via exact PCM signatures and guarded Chromaprint
fallback ([Track Identity](track-identity.md)). Missing files remain as
unavailable tombstones (`scan_epoch` reconciliation) so relationships stay
visible and repairable.

The scanner hashes the original encoded artwork bytes with BLAKE3 before
decoding. It stores 384 px square JPEG thumbnails in a regenerable cache under
`artwork/<ab>/<hash>.jpg`, while the SQLite catalog
records only the `tracks.artwork_hash` reference
([ADR-0008](../adr/0008-xdg-music-discovery-and-cas-artwork-cache.md)). The UI
artwork worker reads cached thumbnails directly from disk without re-opening
audio files. The playlist grid requests textures for the rows it builds,
allowing the gallery to evict off-screen covers.

## Presentation and Rendering

Wavora's host loop follows **presentation follows visible change**
([ADR-0007](../adr/0007-presentation-follows-visible-change.md)):

- On content pages (Home, Recently Played, Songs, Albums, Favorites,
  Playlists and Settings), surfaces use flat tonal `Palette::canvas` / `surface` roles
  (supporting both Light and Dark appearances per
  [ADR-0009](../adr/0009-borderless-tonal-ui-and-elevation.md)). Active
  playback presents only when transport state changes, elapsed-time text
  crosses a 1-second boundary, or the playhead moves by at least one logical
  pixel; idle frames mark themselves static or skip rendering.
- On the full-bleed Visual Stage (Lyrics Curtain), `App::tick` publishes a
  lightweight visual snapshot every whole number of host frames
  selected by the [stage clock](../adr/0017-playback-pipeline.md).
  During the UI build, `StageHost` supplies the renderer with the visual
  state, current cover, timing and input. Effects that process the full scene
  use `StageCompositor` to capture the stage UI before the final GPU pass.

General-purpose UI mechanics belong to Portico and Optics (`portico-ui`, `optics-gfx`,
`portico-window`). `wavora-ui` composes product pages (`ui/`) and design tokens
(`ui_widgets/`) on top of Portico while `wavora-app` owns all headless state
machines.

## Persistence

Two storage backends (plus a regenerable cache) serve distinct lifetimes:

- **SQLite WAL (`library.sqlite3`)**: Durable catalog, track identities,
  playlists, favorites, and playback history.
- **CAS artwork cache (`artwork/`)**: Regenerable
  384 px content-addressed JPEG cover thumbnails keyed by BLAKE3 hash.
- **Atomic JSON (`config.json`)**: User preferences written via temp-file +
  `fsync` + rename with automatic corruption recovery and `0600` permissions on Unix.

See the [Configuration Reference](../reference/configuration.md) for paths,
defaults and recovery behavior.
