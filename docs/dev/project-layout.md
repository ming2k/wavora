# Project Layout

Wavora uses a flat 9-crate Cargo workspace. Every library package is named
`wavora-<role>` and lives directly under `crates/`; the root package `wavora`
is the minimal binary launcher.

## Source Tree

```text
src/
  main.rs                 binary entry point (-h/-V, delegates to wavora_ui::run)
  lib.rs                  re-exports for workspace integration tests
crates/
  wavora-app              headless App state, config schema/migration, debounced persistence
  wavora-audio-analysis   backend-independent PCM spectrum, pitch, loudness, bands, transients
  wavora-domain           pure domain models: TrackId, PlaybackMode, PlaybackSpeed, ArtworkThumbnail, LyricsDocument
  wavora-i18n             locale resolution and English / Simplified Chinese copy tables
  wavora-library          SQLite WAL catalog, epoch reconciliation, playlists, favorites, history, artworks BLOB cache
  wavora-media            file URIs, Symphonia decode, WSOLA TimeStretcher, GStreamer output, scanner, notify watcher, Chromaprint, thumbnails, TTML loader
  wavora-ui               Optics host loop (runner), GPU artwork cache, page views (ui/), product widgets (ui_widgets/)
  wavora-visuals          bundled visual themes, drifting starfield, subject effects, ambient light fields, optics-gfx renderer
tests/
  optics_pin.rs           enforces Optics release-tag and 9-package Cargo.lock parity (ADR-0005)
assets/
  icons/                  outline and solid SVG icons (+ tools/icons/generate.py)
examples/
  lyrics/                 CC0 audio and W3C TTML sidecar examples
packaging/
  io.github.ming2k.Wavora.desktop
  io.github.ming2k.Wavora.metainfo.xml
  io.github.ming2k.Wavora.svg
scripts/
  check-nfr-sync.sh       two-way guard between code constants and docs/reference/nonfunctional.md
  check-packaging-sync.sh guard between SUPPORTED_AUDIO_MIME_TYPES and .desktop MimeType=
  optics-release-ref.sh   helper script for inspecting Optics git references
```

## Root Configuration Files

| File | Owns |
| :--- | :--- |
| `Cargo.toml` | Workspace members, shared dependencies (pinned Optics tag with `features = ["static"]`), `unsafe_code = "deny"`, pedantic Clippy lints |
| `.config/nextest.toml` | Local (`15s` slow-timeout, 0 retries) and CI (`retries = 1`, `immediate-final`) test profiles |
| `.cargo/optics-local.toml` | Opt-in sibling-Optics `[patch]` and `OPTICS_DYNAMIC=1` template for `wavora-dev` |
| `.githooks/pre-commit` | Runs sync guards and protects `Cargo.lock` when local Optics patches are active |
| `.github/workflows/ci.yml` | `sync-guards` (compile-free) and `verify` (`fmt`, `clippy`, `nextest`, doc tests, release build, static `ldd` check) |

## Ownership Rules

- **Pure domain**: `wavora-domain`, `wavora-audio-analysis`, and `wavora-i18n`
  have zero internal workspace dependencies and zero UI, SQLite, or audio
  backend dependencies.
- **Headless boundary**: `wavora-app` owns all application state machines and
  never depends on `optics-app`, `optics-ui`, or `optics-window`.
- **Presentation boundary**: `wavora-ui` composes `optics-ui` widgets and
  translates UI interactions into `wavora-app` actions. Reusable widget
  mechanics stay in Optics; product styling and tokens live in
  `wavora-ui::ui_widgets`.
- **Single source of truth**: Declared audio extensions and MIME types belong
  to `wavora-media` (`SUPPORTED_AUDIO_EXTENSIONS`,
  `SUPPORTED_AUDIO_MIME_TYPES`); packaging and docs are derived/guarded views.
