# Workspace Reference

This page lists the current crate responsibilities, dependency direction, and
runtime boundaries. For the design model behind these boundaries, use
[System Architecture](../explanation/system-architecture.md).

## Dependency Direction

```text
wavora (binary)
  ├─> CLI uses wavora-app storage discovery, wavora-library, wavora-domain and wavora-media
  └─> wavora-ui
       ├─> wavora-app (headless business logic)
       │    ├─> wavora-domain
       │    ├─> wavora-fonts
       │    ├─> wavora-i18n
       │    ├─> wavora-library ──> wavora-domain
       │    │                  └─> wavora-media
       │    ├─> wavora-media ──> wavora-domain
       │    │                └─> wavora-audio-analysis
       │    └─> wavora-visuals ──> wavora-domain
       │                       ├─> wavora-fonts
       │                       ├─> wavora-audio-analysis
       │                       └─> optics-gfx
       ├─> wavora-domain, wavora-fonts, wavora-i18n, wavora-library, wavora-media
       ├─> wavora-visuals
       └─> Optics host / UI / gfx (`optics-app`, `optics-window`, `optics-ui`, `optics-gfx`)
```

Dependencies point from the binary launcher and interface layer toward headless
application state, domain models, and service crates. Headless business logic
(`wavora-app`) is strictly decoupled from presentation rendering (`wavora-ui`),
and pure domain aggregates live in `wavora-domain` rather than an ambiguous "core" crate.

## Crates

| Crate | Responsibility |
|-------|----------------|
| `wavora` | GUI launcher, headless command dispatch and playlist exchange formats |
| `wavora-app` | Headless application state, player orchestration, catalog coordination, queue operations, and persistence |
| `wavora-ui` | Presentation surfaces, page composition, theme tokens, product widgets, Optics window loop and MPRIS session |
| `wavora-fonts` | Offline font assets, system discovery, managed imports and role resolution shared by both renderers |
| `wavora-domain` | Pure domain models: track identity, playback queue and mode semantics, audio effects & equalizer schema, lyrics schema and timing validation |
| `wavora-audio-analysis` | Backend-independent PCM spectrum, pitch, loudness, band, and transient features |
| `wavora-i18n` | System-locale resolution, language preferences, keys, and localized copy tables |
| `wavora-library` | SQLite catalog, media identity, fingerprint-based reconciliation, favorites, history, missing-file records, and playlists |
| `wavora-media` | File URIs, asynchronous scanning, bounded cover decoding and thumbnail storage, audio decoding, real-time DSP effects chain, acoustic fingerprint generation, embedded and sidecar lyric parsing, analysis scheduling, and native output |
| `wavora-visuals` | Built-in `Chroma Wave` GPU shader, VFX pack discovery, shader compilation, lyric textures, audio conditioning, and Optics GFX composition |

## Headless and UI Separation

The workspace cleanly splits UI presentation and business logic:

| Layer | Responsibility |
|-------|----------------|
| `wavora-app` (headless) | The `App` state type, split by concern (`lifecycle`, `frame`, `playback`, `playback_io`, `library`, `albums`, `playlists`, `queue`, `lyrics`, `menu`, `page`, `visual`, `toast`, `persist`, `helpers`), configuration schema (`config`), background debounced persistence writer (`persistence`), and abstract action dispatch |
| `wavora-ui` (presentation) | Page composition and product widgets (`ui/`: `chrome`, `window_chrome`, `home`, `recent`, `library`, `albums`, `folders`, `playlists`, `lyrics`, `visuals`, `equalizer`, `settings`, `queue`, `player`, `kit`, `compose`, `menu_ui`, `icons`, `fonts`, `shared`, `stage_compositor`, `style`, `vfx_port`), palette and design tokens (`ui_widgets/`: `theme`, `tokens`), artwork image caches (`artwork`), and Optics window lifecycle runner (`runner`) |
| `wavora` (launcher) | Dispatches headless commands through `cli` and launches `wavora_ui::run()` for desktop use |

## Runtime Boundaries

| Boundary | Owns | Must not access |
|----------|------|-----------------|
| Optics host thread | `optics-ui` UI, input, application state, and command dispatch | Decoder internals and filesystem traversal |
| Audio worker | Decoder, output pipeline, seek coordination, and audible transition timing | UI, gfx, and application-state locks |
| Preroll worker | Open and prime one compatible successor | Output device and queue cursor |
| Playback I/O worker | Ordered history updates on its own SQLite connection and lyric selection and validation | Queue selection and output timing |
| Library worker | Streaming traversal, metadata, duration, and PCM-signature observations | UI and gfx |
| Media catalog | Track identity, availability, playlists, favorites, history, and restart selection | UI layout and audio-output state |
| Visual renderer | GPU resources, scene passes and stage textures prepared during UI build | Decoder state and catalog writes |
| Audio analysis | PCM feature frames and transient history | Decoder, GStreamer, and UI types |

The application owns playback queue source and cursor state. `wavora-domain`
owns queue transitions. The app reserves a successor without moving the
cursor. At the audible boundary it checks the reservation and the current
queue before accepting a `Continued` event. If preparation fails, normal
end-of-stream processing selects the next track.

Loads, seeks and reservations receive distinct epochs. The app accepts
position, diagnostics, analysis and end-of-stream events only for the
active timeline. A seek keeps pending state changes for the same load
valid. See [ADR-0017](../adr/0017-playback-pipeline.md).

## Media and Catalog Behavior

- Scans are cancellable and stream results as they become available.
- New tracks reuse one Symphonia probe for metadata and PCM evidence. A rename with matching file identity reuses the cached signatures.
- Duration comes from the decoded media rather than a filename or extension.
- PCM signatures are cached and exclude mutable embedded tags.
- Catalog foreign keys are enabled, playlist ordering is transactional, and
  SQLite uses write-ahead logging.
- Catalog files use private filesystem permissions.
- Missing media remains in the catalog as unavailable records.
- Acoustic fingerprints are used for track reconciliation when files move or
  tags change.
- `config.json` stores user preferences atomically; durable track state
  (favorites, playlists, history, and session recovery) lives in
  `library.sqlite3`.

The exact identity and matching rules are listed in the
[Track Identity Reference](track-identity.md).

## Interface Boundaries

| Capability | Owner |
|------------|-------|
| Table cell, row virtualization, and clipping primitives | `optics-ui` |
| Nested-clip replay and drawing primitives | `optics-gfx` |
| Wayland physical-to-logical scroll-axis conversion | `optics-window` |
| Wavora palette and design tokens | `ui_widgets` (`theme.rs`, `tokens.rs`) |
| Reusable product widget recipes | `ui/kit.rs` (in-tree) |
| Player visual orchestration and visual-stage state | Wavora |
| Track-table content and product interaction state | Wavora |

The Visual Stage (Lyrics Curtain) renders full-bleed across the window. The
stage compositor receives the window's HiDPI `display_scale`, scaling Pass 1
(background/simulation) by `display_scale * render_scale` while keeping Pass 2
(behind-glass UI) and Pass 3 (composited foreground / shader lyrics) at
physical HiDPI resolution (ADR-0015 / ADR-0016).

Optics remains the owner of reusable widget mechanics. `ui_widgets` defines
the semantic palette and design tokens, and `ui/kit.rs` combines Optics
primitives into product-specific recipes without duplicating interaction,
accessibility, layout, or animation implementations. Components accept
presentation props and return interaction results; they do not borrow the
application's `App` state. Page modules resolve localized copy and translate
component results into domain actions.

The manifest pins all Optics wrappers and `optics-build` to one tag. The lockfile resolves
the wrappers, native bindings and build helper together. Cargo builds
the native static libraries from the checkout or from the matching
[Optics source archive](../how-to/build-and-run.md#build-wavora) with bundled shaders. The sibling development
checkout can use dynamic libraries. The release pin and selected bindings
must meet `MINIMUM_LINKED_OPTICS`. The window, UI and graphics headers
must match at compile time. At startup their native libraries must match
the bindings down to the patch version because C layouts can change in a
pre-1.0 patch release. The release pin test also checks that every Optics
package in the lockfile shares one version and source revision.

## Localization Boundary

The shared English and Simplified Chinese catalog lives in `wavora-i18n`.
`builtin_theme_text` supplies the bundled shader name and subtitle.
External packs provide their own metadata. The default language follows
the system locale.
