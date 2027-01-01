# Project Layout

Wavora uses a flat Cargo workspace. Every library package is named
`wavora-<role>` and lives directly under `crates/`; the root package `wavora`
is the minimal binary launcher.

## Source Tree

```text
src/
  main.rs                 binary entry point (-h/-V, delegates to cli or wavora_ui::run)
  windows.rs              bundled GStreamer plugin and scanner discovery on Windows
  cli.rs                  headless `library` and `playlist` CLI dispatcher
  lib.rs                  re-exports for workspace integration tests
crates/
  wavora-app              headless App state, ordered playback I/O, config schema, debounced persistence
  wavora-audio-analysis   backend-independent PCM spectrum, pitch, loudness, bands, transients
  wavora-domain           pure domain models: TrackId, PlaybackMode, PlaybackSpeed, TimeStretchMode, AudioEffects, EqualizerPreset, ArtworkThumbnail, LyricsDocument
  wavora-fonts            bundled assets, managed font catalog and semantic typography roles
  wavora-i18n             locale resolution and English / Simplified Chinese copy tables
  wavora-library          SQLite WAL catalog, epoch reconciliation, playlists, favorites, history, artwork_hash references
  wavora-media            file URIs, Symphonia/libopus decode, queue preroll, multi-mode stretcher (Music/Speech/Tape), real-time DSP (dsp.rs), GStreamer output, PipeWire/BlueZ5 latency tracking, scanner, notify watcher, Chromaprint, thumbnails, sidecar and embedded lyric selection
  wavora-platform         desktop media sessions (Linux MPRIS and Windows SMTC), OS directory opening
  wavora-ui               Portico host loop (runner), artwork worker and GPU texture caches, page views & product widgets (ui/, ui/kit.rs), theme & design tokens (ui_widgets/)
  wavora-visuals          unified GPU VFX pack runtime (vfx/), built-in Chroma Wave shader, optics-gfx renderer
tests/
  optics_pin.rs           enforces SDK pin and 11-package Cargo.lock parity (ADR-0005)
  playlist_cli.rs         end-to-end tests for headless library and playlist CLI commands
assets/
  brand/                  Bounce brand mark SVGs (full and small-size variants)
  fonts/                  bundled UI/display font assets (`noto-sans-sc`, `cormorant-garamond`)
  icons/                  outline and solid SVG icons (+ tools/icons/generate.py)
  screenshots/            shared screenshots referenced by Linux AppStream metadata
examples/
  lyrics/                 CC0 audio and W3C TTML sidecar examples
platforms/
  linux/                  launcher, AppStream metadata and raster application icons
  windows/                Win32 resources, Inno Setup, native build, packaging and validation
scripts/
  assemble-release.sh     verifies the Linux and Windows packages and creates SHA256SUMS
  build-release.py        prepares the pinned SDKs and builds the Linux player
  install.sh              installs the Linux executable and sidecar assets
  check-nfr-sync.sh       two-way guard between code constants and docs/reference/nonfunctional.md
  check-packaging-sync.sh guard between SUPPORTED_AUDIO_MIME_TYPES and .desktop MimeType=
  package-release.sh      checks native dependencies and stages the verified Linux binary
```

## Root Configuration Files

| File | Owns |
| :--- | :--- |
| `Cargo.toml` | Workspace members, shared dependencies (pinned Portico and Optics releases with `features = ["static"]`), `unsafe_code = "deny"`, pedantic Clippy lints |
| `.config/nextest.toml` | Local (`15s` slow-timeout, 0 retries) and CI (`retries = 1`, `immediate-final`) test profiles |
| `.cargo/local.toml.example` | Shared SDK overrides for Windows builds and the [Linux development worktree](guides/local-worktree.md#linux-development-build) |
| `.githooks/pre-commit` | Runs sync guards and protects `Cargo.lock` when local SDK patches are active |
| `.github/workflows/checks.yml` | Formatting, workflow lint, packaging, icons and documentation consistency |
| `.github/workflows/linux.yml` | Native x86_64 and aarch64 builds (`clippy`, `nextest`, doc tests, release build, ELF checks and packaged CLI smoke test) |
| `.github/workflows/windows.yml` | Native x86_64 and aarch64 builds, tests and packaging with fresh VM installation checks on release or request |
| `.github/workflows/release.yml` | [Release workflow](guides/workflow.md#release-workflow) for one commit, six packages and a shared SHA-256 manifest |

## Ownership Rules

- **Pure domain**: `wavora-domain`, `wavora-audio-analysis`, and `wavora-i18n`
  have zero internal workspace dependencies and zero UI, SQLite, or audio
  backend dependencies.
- **Headless boundary**: `wavora-app` owns all application state machines and
  never depends on `portico-app`, `portico-ui`, or `portico-window`.
- **Desktop integration** lives in `wavora-platform`. Packaging and test
  assets live under [platforms/](../../platforms/README.md). VM orchestration
  stays outside the player repository.
- **Presentation boundary**: `wavora-ui` composes `portico-ui` widgets and
  translates UI interactions into `wavora-app` actions. Reusable widget
  mechanics stay in Portico; product styling and tokens live in
  `wavora-ui::ui_widgets` (`theme.rs`, `tokens.rs`) and product component
  recipes live in `wavora-ui::ui::kit`.
- **Single source of truth**: Declared audio extensions and MIME types belong
  to `wavora-media` (`SUPPORTED_AUDIO_EXTENSIONS`,
  `SUPPORTED_AUDIO_MIME_TYPES`); packaging and docs are derived/guarded views.
