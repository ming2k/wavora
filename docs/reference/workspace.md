# Workspace Reference

This page lists the 9 workspace crates, their dependency direction, and runtime
ownership boundaries. For the conceptual model behind these boundaries, see
[System Architecture](../explanation/system-architecture.md).

## Dependency Direction

```text
wavora (binary)
  ├─> wavora-ui
  │    ├─> wavora-app (headless business logic)
  │    │    ├─> wavora-domain
  │    │    ├─> wavora-i18n
  │    │    ├─> wavora-library ──> wavora-domain
  │    │    │                  └─> wavora-media
  │    │    ├─> wavora-media ──> wavora-domain
  │    │    │                └─> wavora-audio-analysis
  │    │    └─> wavora-visuals ──> wavora-audio-analysis
  │    ├─> optics-app / optics-window / optics-ui / optics-gfx
  │    └─> wavora-visuals
  ├─> wavora-app
  └─> optics-app
```

Dependencies point from the binary launcher and presentation crate toward
headless application state, domain models, and service crates. `wavora-app`
has zero UI framework dependencies, keeping playback, catalog, queue, and
frame-scheduling logic testable without a window or GPU.

## Crates

| Crate | Responsibility |
| :--- | :--- |
| `wavora` | Minimal binary launcher (`src/main.rs`), `-h`/`-V` handling, delegates to `wavora_ui::run()` |
| `wavora-ui` | Optics window loop (`runner`), artwork GPU cache (`artwork`), page composition (`ui/`), and product design tokens/widgets (`ui_widgets/`) |
| `wavora-app` | Headless `App` state (`app/`), configuration schema and migration (`config`), and debounced atomic persistence (`persistence`) |
| `wavora-domain` | Pure domain types: `TrackId`, playback queue and mode/speed semantics (`PlaybackMode`, `PlaybackSpeed`), `ArtworkThumbnail`, lyrics document and timing validation |
| `wavora-audio-analysis` | Backend-independent PCM spectrum (`SPECTRUM_BANDS = 32`), pitch, loudness, frequency bands, and transient extraction |
| `wavora-i18n` | System-locale resolution, language preferences, and English / Simplified Chinese copy tables |
| `wavora-library` | SQLite WAL catalog (`library.sqlite3`), epoch-based reconciliation, content-addressed `artworks` BLOB cache, favorites, history, tombstones, and playlists |
| `wavora-media` | File URIs (`uri`), Symphonia decoding and GStreamer output (`audio`), pitch-preserving WSOLA time-stretcher (`stretcher`), async scanning (`library`, `scan`), `notify` filesystem watcher (`watcher`), Chromaprint fingerprinting, thumbnail extraction (`artwork`), and bounded TTML sidecar loading (`lyrics`) |
| `wavora-visuals` | Bundled visual themes, drifting starfield, subject effects, ambient light fields, perceptual envelopes, and `optics-gfx` rendering |

## Headless and UI Separation

| Layer | Modules & Responsibilities |
| :--- | :--- |
| `wavora-app` (headless) | `app/{albums, frame, helpers, library, lifecycle, lyrics, menu, mod, page, persist, playback, playlists, queue, toast, visual}`, `config`, `persistence` |
| `wavora-ui` (presentation) | `runner`, `artwork`, `ui/{albums, chrome, compose, folders, home, icons, kit, library, lyrics, menu_ui, mod, player, playlists, queue, recent, settings, shared, style, tests, visuals}`, `ui_widgets/{inspector, mod, theme, tokens}` |
| `wavora` (launcher) | `src/main.rs` — prints version/help and calls `wavora_ui::run()` |

## Runtime Boundaries

| Boundary | Owns | Must Not Access |
| :--- | :--- | :--- |
| Optics host thread | `optics-ui` tree, input, `App` state, command dispatch, presentation gating | Decoder internals and filesystem traversal |
| Audio worker | Symphonia decoder, WSOLA `TimeStretcher`, GStreamer output pipeline, seek coordination, audio-feature production | UI, `optics-gfx`, and `App` locks |
| Library & watcher workers | Streaming scan (`ScanScope`), `notify` watcher (300 ms debounce), metadata, duration, PCM signature, Chromaprint, thumbnail extraction | UI and `optics-gfx` |
| Artwork worker | `CatalogReader` WAL fast-path lookup and fallback decode for thumbnails | Blocking UI host thread |
| Media catalog | Track identity, `scan_epoch`, availability, playlists, favorites, history, `artworks` cache | UI layout and audio-output state |
| `optics-gfx` record callback | Lightweight visual-state snapshot (`RecordHost`) | Application-state locks and `wavora-media` |
| Audio analysis | PCM feature frames and transient history | Decoder, GStreamer, and UI types |

## Optics Integration Contract

The Optics dependency has two halves with separate contracts
([ADR-0005](../adr/0005-optics-presentation-adoption-contract.md)):

1. **Rust bindings**: Pinned to one immutable release tag in `Cargo.toml`
   (`optics-app`, `optics-gfx`, `optics-ui`, `optics-window`, each with
   `features = ["static"]`) and reproduced across all 9 Optics packages in
   `Cargo.lock` (asserted by `tests/optics_pin.rs`).
2. **Linked C libraries**: Located via `pkg-config` at build time and verified
   at startup against `runner::MINIMUM_LINKED_OPTICS` (`0.0.96`).

Optics owns reusable widget mechanics (`optics-ui`), clipping/replay
(`optics-gfx`), and Wayland scroll normalization (`optics-window`).
`wavora-ui::ui_widgets` composes product variants on top of Optics primitives
without duplicating interaction, accessibility, or layout engines.

## Localization Boundary

User-facing copy resolves through `wavora-i18n`. `wavora-visuals` carries
effect/theme definitions and palettes with zero user-facing prose.
