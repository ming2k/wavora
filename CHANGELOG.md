# Changelog

All notable changes to Wavora are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.38] - 2027-01-02

### Added

- Windows 11 ARM64 joins x64 with an installer and a portable ZIP.
- Play or enqueue files and folders from Windows Explorer or with
  `--play` and `--enqueue`. Windows forwards selections to the running player.

### Changed

- Use Portico 0.0.9 and Optics 0.0.144. Windows ARM64 software rendering
  uses the corrected Direct3D 12 shader path.
- Move Linux and Windows desktop services into separate crates. Both platforms
  now use Portico for title bar hit testing, focus and frame scheduling.
- Provide cue durations and playback speed to lyric effects. Prefetch upcoming
  cues and reuse GPU textures when lyrics change quickly.

### Fixed

- Keep the playhead and synchronized lyrics steady while playback starts,
  resumes or waits for a delayed audio output.
- Improve transitions between overlapping lyric lines and fit dense multiline
  lyrics to the available texture height.
- Keep the Watched folders buttons visible when resizing Settings or switching tabs.
- Fix Windows build checks for configuration writes and startup documentation.
- Make lyrics feedback tests wait for the requested state when background
  playback sends separate notifications for lyrics and history.

## [0.0.37] - 2027-01-02 (tag only)

The Linux ARM64 release check stopped when a lyrics test mistook a queued
background notification for completion of a manual refresh.

## [0.0.36] - 2027-01-02 (tag only)

### Fixed

- Fix the Windows build by compiling the parent-directory sync only on Unix.
  All platforms still flush the temporary configuration file before replacing
  the saved settings.

## [0.0.35] - 2027-01-02 (tag only)

### Added

- Build and verify Windows ARM64 installers and portable archives alongside x64 packages.
- Play or enqueue selected audio files and folders from Windows Explorer
  or with `--play` and `--enqueue`. Windows forwards requests to the running player.

### Changed

- Update Portico to 0.0.8 and keep Optics at 0.0.143.

### Fixed

- Keep both Watched folders actions visible when resizing Settings or switching tabs.

## [0.0.33] - 2027-01-01

### Added

- Render the built-in Chroma Wave effect on Windows in Settings and on
  the lyrics stage. The D3D12 path runs a bundled shader and supports
  `--check-graphics` for an offscreen frame check. External visual
  effects still require Linux.

### Changed

- Update Portico to 0.0.7 and Optics to 0.0.143. On Windows, try Direct3D
  12 hardware first and fall back to WARP when no compatible adapter
  is available. Set `OPTICS_GFX_D3D12_WARP=0` to require hardware or
  `1` to force software rendering.

## [0.0.32] - 2027-01-01

### Added

- Build a Linux release without Slang using `scripts/build-release.py`.
  A prepared checkout also supports offline builds.
- Install the player, fonts and desktop files together with
  `PREFIX=/path scripts/install.sh` from a source build or release archive.
- Add Windows 11 x64 to the same release as Linux. Choose a per-user
  installer or a portable ZIP. Both are unsigned by default. See the
  [Windows guide](docs/how-to/build-windows.md) for verification.
- Add Windows media controls, shared WASAPI playback, Windows file URI
  handling and device error recovery.
- Draw the Windows title bar in Wavora using Portico 0.0.6 for native
  hit testing, resizing and window placement. Optics 0.0.142 renders the
  interface on Direct3D 12. Windows packages do not include Chroma Wave
  or support external visual effects.

### Changed

- Prepare Linux x86_64 and aarch64 archives, Windows Setup and the
  portable ZIP from the same tagged commit for a single GitHub release.
  Keep Linux `.sha256` files and add `SHA256SUMS` for all four packages.
  Manual [release runs](docs/dev/guides/workflow.md#release-workflow)
  default to a dry run. Publication requires both platforms and the
  Windows installation check to pass.
- The Windows desktop launcher now opens Coastline with synchronized lyrics for audible playback checks.
- Move desktop media sessions into `wavora-platform`. Linux retains MPRIS.
- Group packaging by target under `platforms/` and keep shared screenshots
  in `assets/screenshots/`.

### Fixed

- On Windows, keep the initial window within the
  available desktop and restore its position and size after maximizing.
  A playlist dialog also blocks the caption controls underneath it.

## [0.0.31] - 2026-12-31

### Added

- Edit playlist descriptions with `wavora playlist describe` and keep them
  when exporting and importing JSON.
- Import UTF-8 `.m3u` files alongside `.m3u8`. Use `--new-id` to import
  an exported playlist as an independent copy.

### Changed

- Load bundled fonts from the release archive’s `share/wavora/fonts`
  directory. Keep it alongside `bin` when moving the player.
- Apply ordered font fallback to the interface, lyrics and visual stage,
  and release unused font registrations when switching fonts.
- Run the desktop UI on Portico 0.0.1 with Optics 0.0.138 graphics and text.
  Startup now reports the required version of each mismatched native library.

## [0.0.30] - 2026-12-28

### Added

- Inspect track details and lyrics in the redesigned Track Info popover,
  including lyrics source, format, sync precision, sidecar location,
  reload and copy actions, and a scrollable preview.
- Rebuild the full library index and artwork thumbnail cache from
  Library settings without losing playlists, favorites or playback history.

### Changed

- Load lyrics on demand instead of maintaining a separate SQLite lyrics
  cache, so edited sidecar or embedded lyrics take effect immediately.
- Upgrade the catalog to schema v4 with automatic per-track index
  backfill across scan policies, format-versioned artwork thumbnails and
  automatic cleanup of retired legacy artwork tables.

## [0.0.29] - 2026-12-28

### Added

- Create a playlist or toggle a track’s membership in several playlists
  from its context menu. Play, pause or resume directly from the grid.
- Rebuild the lyrics index from Library settings. Unfinished rebuilds
  resume on the next launch.
- Choose stage text edges and set the effect frame rate to Smooth,
  Balanced or Eco. Balanced limits paused animations to 15 fps.

### Changed

- Library scans check for lyrics even when audio metadata is unchanged.
  Playback checks again for newly added sidecars.
- The first writable open upgrades the catalog from schema v2 to v3.
  Older versions that only support v2 cannot open the upgraded catalog.
- Update Optics to v0.0.134.

## [0.0.28] - 2026-12-28

### Added

- Read embedded lyrics and LRC sidecars alongside TTML. Follow timed words
  and lines or scroll through plain text.
- Choose interface, lyric and stage fonts from bundled, installed or imported
  faces. Noto Sans SC provides offline Simplified Chinese support.
- Control playback over MPRIS from the desktop session. Clients can read
  track metadata, the local file URI and cached cover URI.

### Fixed

- Late audio position updates can no longer move the playhead away from
  the end of a finished queue.

## [0.0.27] - 2026-12-28

### Changed

- Dragging the playback timeline previews the target time. Playback seeks
  once on release, and switching tracks cancels the pending seek.
- Opening lyrics for a song without a matching file now shows where to
  put its `.ttml` file.

### Fixed

- Collection scrollbars align with panel edges, and track lists keep
  space below the last song.

## [0.0.26] - 2026-12-28

### Added

- Manual playlists support local descriptions and custom covers. The
  track menu can move or remove a single occurrence of a repeated song.

### Changed

- Volume adjustments use one percentage point per step. Unmuting restores
  low volumes, including 1%. Fader previews can play alongside music on
  shared PipeWire and PulseAudio outputs.

### Fixed

- Playlist details read descriptions and tracks from one catalog snapshot.
- Artwork loading bounds file reads and crops panoramic images before
  resizing. Cache cleanup skips linked directories and unrelated dotfiles.

## [0.0.25] - 2026-12-28

### Fixed

- Text input stays in the main window while lyrics effects are active.

### Changed

- Recessed fields and status colors now follow the light and dark presets
  in Optics v0.0.132.
- Linux packages now include a 512×512 application icon.

## [0.0.24] - 2026-12-28

### Changed

- AppStream now uses smaller JPEG screenshots for all five views. Packaging
  checks verify the screenshot files and the current release entry.
- Wavora now uses Optics v0.0.131. CI and [archive builds](docs/how-to/build-and-run.md#build-wavora)
  use one verified download for the Rust bindings, native libraries and
  shaders. Cargo uses the checksums bundled with Optics. The locked build
  can run offline after fetching registry crates.

## [0.0.23] - 2026-12-27

### Added

- Native Linux ARM64 (`aarch64`) builds now run the same tests and
  packaging checks as x86-64. Releases include an archive and SHA-256
  checksum for each architecture.

### Changed

- Empty Favorites now explains how to save songs. Select **Browse songs**
  to return to Songs with your search intact.
- Wavora now uses Optics v0.0.129. CI and release builds use its verified
  source archive with bundled shaders. The [source build guide](docs/how-to/build-and-run.md#build-wavora)
  explains how to build without installing Slang.

## [0.0.22] - 2026-12-26

### Changed

- Navigation now starts in the upper-left corner, leaving the full width
  for music and playback. Open Recently Played from Home.
- The Playlists page opens a responsive cover grid. Select New Playlist to name
  and create a playlist. Only visible rows and nearby cards request covers.
  Track lists load when you open a playlist.
- The lyrics tutorial now uses Coastline, a 24-second instrumental with
  timed English and Chinese captions.

### Fixed

- Playing a repeated song from its context menu starts at the chosen
  occurrence. Selection follows that entry when other rows change.
- Directories passed at launch are scanned even in manual scan mode.
- Wavora leaves configuration files from newer schemas intact. A successful
  save on exit clears the error from a previous failed write.
- English track, album and artist counts now use singular labels for one item.
- Release builds use Optics v0.0.128. Wayland touch drags now use the
  active contact for native moves and resizes. Window controls respect
  compositor restrictions and suspended windows defer GPU work.
- Linux visual effects queue dependent compute passes together and defer
  reuse of particle buffer descriptors until the GPU finishes.
- Wavora now draws its own window controls on Wayland, including on
  GNOME and in Tessera's borderless mode. It supports dragging,
  double-clicking to maximize or restore, and resizing from the edges.
  The controls stay in the upper-right corner across pages. The
  lyrics curtain and fullscreen mode hide them.
- Lyrics stage fullscreen transitions now wait for compositor confirmation
  before opening or collapsing the curtain, and external fullscreen exits
  restore the previous page.

## [0.0.21] - 2026-12-26

### Added

- AppStream screenshots, brand colors, and repository links for Flathub
  and Linux software centers.

### Fixed

- Audio output selection now verifies that a live PipeWire socket is
  reachable before choosing `pipewiresink`, allowing clean PulseAudio
  fallback inside Flatpak sandboxes and PulseAudio-only environments.
- Catalog scans now commit batches in short-lived `BEGIN IMMEDIATE`
  transactions and load sidecar lyrics before taking the SQLite write
  lock, preventing `SQLITE_BUSY` contention with playback history and
  CLI playlist edits during active scans.
- Updated the `Cargo.lock` Optics `v0.0.122` commit pin to match the
  published Git tag and preserved existing `<release>` metadata in
  `scripts/package-release.sh`.

## [0.0.20] - 2026-12-24

### Added

- Independent settings for volume previews and equalizer, preamp and
  stereo width adjustment sounds. Both default to enabled.

### Fixed

- Rapid control changes during playback startup can no longer trigger
  an early audio output timeout.

## [0.0.19] - 2026-12-24

### Changed

- Simplified the English and Chinese READMEs with a feature overview,
  a quick start for the Linux archive and links to installation, keyboard
  shortcuts and CLI documentation.

## [0.0.18] - 2026-12-24

### Changed

- Linux x86-64 releases now provide one desktop archive and its SHA-256
  checksum. Extract the archive and run `bin/wavora` directly. Desktop
  integration files and licenses are included.
- The release job verifies that the packaged executable matches the build,
  runs it from the extracted archive and rejects unexpected release files.

### Removed

- The separate executable and its checksum are no longer published.
  Update scripts using `releases/latest/download/wavora-x86_64-linux` to
  fetch the versioned archive. The [v0.0.17 assets](https://github.com/ming2k/wavora/releases/tag/v0.0.17)
  remain available at their version-specific URLs.

## [0.0.17] - 2026-12-24

### Added

- Download the Linux x86-64 executable directly from GitHub Releases.
  The executable and desktop archive each have a SHA-256 checksum.

### Fixed

- Keep the preamp and stereo-width sliders aligned when Latin and CJK
  fallback fonts have different line heights.
- Install Noto CJK fonts on CI runners for Chinese text rendering tests.

This release includes the changes below from the untagged 0.0.16 build.

## [0.0.16] - 2026-12-24 (unreleased)

### Added

- Play mono and stereo Ogg Opus and ALAC in M4A files. Linux builds and
  installations now require libopus.
- Inspect the source format, negotiated sink format and playback counters
  in Settings → SFX.

### Changed

- Prepare the next queue entry during playback. Compatible tracks can
  share an output stream at normal speed. Other transitions reload at EOS.
- Read sidecar lyrics and update listening history on an ordered worker.
- Adapt visual stage updates to the host refresh rate and discard stale
  spectrum frames after seeks.

### Fixed

- Install the Slang compiler required by Optics v0.0.122 on Linux CI
  runners and check the release ELF for shared Optics dependencies.
- Package the binary verified by CI and write the release version into
  the AppStream release list.

## [0.0.15] - 2026-12-24

### Fixed

- Unified lyric cue end-time resolution in `LyricsDocument::effective_cue_end_ms`
  (explicit `end_ms` → latest timed segment end capped by next same-track cue →
  next same-track cue start → `DEFAULT_CUE_FALLBACK_DURATION_MS`) so open-ended
  cues expire deterministically and multi-track cues do not truncate each other.
- Fixed `LyricsDocument::resolve_lyric_window` so `current` prefers the active
  main track, `prev` selects the most recently ended cue, and `next` never
  returns an already-ended or already-active overlapping cue.

### Changed

- Updated Optics graphics stack pin and runtime minimum version floor to
  `v0.0.122`.

## [0.0.14] - 2026-12-23

### Changed

- Migrated desktop application ID, packaging metadata, icons, and platform
  directories from `io.github.ming2k.Wavora` to `com.hihusky.wavora`, and
  bundled hicolor PNG icons (`16x16`–`256x256`) alongside the scalable SVG.
- Unified workspace lint configuration (`[workspace.lints]`) across crates
  and tightened Symphonia Cargo features to the supported audio codecs.

### Removed

- Removed legacy procedural 2D/3D visual engine modules (`fallback_2d`,
  `material`, `scene`) in favor of the unified WGSL/VFX shader pipeline.
- Removed legacy `visual_stage` configuration fields and obsolete
  `state.json` / `favorites.json` migration paths.

## [0.0.13] - 2026-12-23

### Added

- Added in-app VFX pack management in **Settings → VFX** to import `.wvfx`/`.zip`
  archives or pack folders, open the VFX directory, uninstall user-installed
  packs, and rescan with pre-install manifest and WGSL/SPIR-V validation.
- Added command-line `.wvfx` argument routing (for example `wavora ./pack.wvfx`)
  to validate, install, and activate visual effect packs on launch.
- Added structured VFX failure latching (`Manifest`, `ShaderCompile`,
  `GpuPipeline`, `RuntimeDispatch`, `Quarantined`, `Missing`), an in-app
  diagnostics card for skipped invalid packs, recovery actions (**Retry**,
  **Clear quarantine & retry**, **Use default**), and localized startup and
  fallback toast notices in English and Simplified Chinese.

### Changed

- Aligned Lyrics Curtain degradation with **Settings → VFX** so full effect
  failures restore native scrolling lyrics and the Airy deck with a single
  localized notice toast instead of failing silently.
- Adjusted Bluetooth SBC automatic A/V sync headroom from `100 ms` to `0 ms`
  and updated visual, configuration, and A/V sync documentation.

## [0.0.12] - 2026-12-23

### Changed

- Upgraded the audio equalizer from 10 to 15 two-thirds-octave peaking bands
  (`25 Hz`–`16 kHz`) with configuration schema version 11 and automatic
  logarithmic dB migration from 10-band settings while preserving custom edits
  and preamp values.
- Expanded `wavora-audio-analysis` to 38 analyzer frequency bins (`20 Hz`–`20 kHz`)
  including sub-bass and upper-treble measurements while preserving the 32-band
  visual spectrum order and exposing the analysis sample rate.
- Redesigned the Equalizer analyzer view with a shared logarithmic frequency
  axis, continuous response curve including preamp gain, 28-row segmented
  spectrum plot, and responsive two-group deck layout.

### Added

- Added brand SVG artwork (`assets/brand/wavora-bounce.svg` and
  `assets/brand/wavora-bounce-small.svg`) and updated architecture,
  configuration, and UI design documentation for the 15-band equalizer.

## [0.0.11] - 2026-12-23

### Changed

- Refined Settings, Equalizer, Lyrics, Folders, and Visuals views with unified
  surface cards, clearer section headings, and cleaner responsive layouts.
- Improved audio seeking and command coalescing so rapid seek/playback updates
  settle cleanly without audio pipeline glitches, and isolated cross-crate
  audio tests behind the `wavora-media` `test-audio` feature.
- Enabled cover art by default in the visual stage dock deck configuration and
  preserved saved A/V sync offset defaults (`-400..=600 ms`).
- Consolidated build, architecture, and development documentation and removed
  stale inspector widget and cross-repository doc files.

## [0.0.10] - 2026-12-23

### Fixed

- Stage animation now counts elapsed time once on high-refresh displays.
  Cursor motion and controls continue updating between stage frames.
- Late frames no longer cause large jumps in meter and light intensity.
- Reloading the default theme preserves edited lighting and tuning.
- The GPU image wrapper rejects incomplete RGBA8 buffers before upload.
- Removed the `audio/opus` claim from the desktop integration: the
  decoder stack has no Opus decoder, so file managers offered an
  "Open with Wavora" action that always failed.
- Corrected the track-identity reference: the PCM signature window is 30
  seconds (`SIGNATURE_SECONDS`), not the previously documented 90.

### Added

- Headless library queries and transactional playlist imports and exports.
- Unified GPU VFX packs with internal multi-pass pipelines and a built-in Chroma Wave shader.
- First-launch music discovery and a content-addressed artwork cache.

- `wavora_media::SUPPORTED_AUDIO_EXTENSIONS`,
  `SUPPORTED_AUDIO_MIME_TYPES`, and `mime_types_for_extension` as the
  single source of truth for format claims.
- Drift guards: `packaging_sync` integration tests,
  `scripts/check-packaging-sync.sh`, `scripts/check-nfr-sync.sh`, a
  compile-free `sync-guards` CI job, and pre-commit wiring
  (ADR-0001; postmortem 0001).
- [Non-Functional Reference](docs/reference/nonfunctional.md) and
  [Non-Functional Design](docs/explanation/nonfunctional-design.md).

### Changed

- The visual stage targets 60 updates per second. The built-in fallback
  uses softer ambient lighting. External packs replace the numbered
  effects and the `--preset` selector.
- Release builds use the locked Optics v0.0.120 source for native archives
  and Rust wrappers. Packaging waits for CI verification.

## [0.0.9] - 2026-07-29

### Fixed

- Repinned the Optics Rust bindings from commit `03ddb1c5` to `8fa0a0c`
  (Optics `v0.0.3`). The older commit's `iris`-rs wrapper predates the
  `iris_app_config` `start`/`stop` and `iris_file_dialog_opts`
  `directory_only`/`filters`/`initial_uri` fields that ship in the
  released `v0.0.3` C headers, so `iris-sys`'s bindgen saw the new fields
  while the wrapper did not initialize them — failing with
  `E0063: missing fields` against any installed Optics 0.0.x.

## [0.0.8] - 2026-07-29

### Fixed

- Restored the six Optics `source =` lines in `Cargo.lock` that were dropped
  in 0.0.7. Without them, `cargo build --locked` (as used by distro
  packagers and CI without a local `[patch]` override) could not reproduce
  the git dependencies and failed with "cannot update the lock file". The
  workspace `Cargo.toml` still pins Optics to commit `03ddb1c5`; the
  committed lock now records that source again, matching the 0.0.1–0.0.6
  behavior.

## [0.0.7] - 2026-07-29

### Changed

- Replaced `packaging/io.github.ming2k.Wavora.svg` with the new
  magenta→cyan audio-spectrum app icon; reframed as a transparent rounded
  tile with symmetric ~5% margins. Artwork paths unchanged.
- Removed `packaging/install-release.sh`. The release tarball no longer
  ships an `install.sh`; README documents the four `install -D` commands
  instead. The `.desktop` entry, icon, and AppStream metainfo stay in the
  tarball and are the source of truth for distro/Flatpak packagers.
- Added `TryExec=wavora` to the desktop entry so launchers hide it when
  the binary is absent.

## [0.0.6] - 2026-07-20

### Fixed

- `lens.pc` landed in `lib/x86_64-linux-gnu/pkgconfig/` (Debian multiarch
  default) but `PKG_CONFIG_PATH` pointed at `lib/pkgconfig/`. Added
  `--libdir=lib` to the meson setup so the install path matches.

## [0.0.5] - 2026-07-20

### Fixed

- Optics adds `--embed-dir` to embed SPIR-V shaders via C23 `#embed`
  (`libs/flux/meson.build:99`), which requires GCC 15+. The CI runner's
  default GCC 13 rejected the flag. Both workflows now install `gcc-15`
  from `ppa:ubuntu-toolchain-r/test` and set `CC=gcc-15` for the meson
  build.

## [0.0.4] - 2026-07-20

### Fixed

- CI built Optics with meson 1.3.2 (Ubuntu 24.04 apt) which rejected
  `import('wayland')` — stabilized only in meson 1.8.0. The workflows now
  `sudo pip3 install 'meson>=1.8.0'` to `/usr/local/bin`, shadowing the
  apt version via PATH ordering.

## [0.0.3] - 2026-07-20

### Fixed

- CI failed to build Optics: `fribidi` was missing (required by flux-text
  for bidirectional text shaping). Both workflows now install
  `libfribidi-dev`.

### Changed

- Simplified `packaging/`: removed `install.sh` (duplicated README build
  steps) and `wavora-launcher` (only set `LD_LIBRARY_PATH`, a no-op for
  static-linked releases). The binary now ships directly at `bin/wavora`.
- The release workflow injects the AppStream `<release>` version from
  the git tag, so version bumps only touch `Cargo.toml` + `CHANGELOG.md`.

## [0.0.2] - 2026-07-20

### Changed

- Rewrote README as a concise quick-start (~45 lines) with an inline
  demo video rendered from `docs/media/demo.mp4`.
- Added `README.zh.md` (Simplified Chinese) with a language toggle.

### Fixed

- CI failed to build Optics because `glslangValidator` was missing on
  the Ubuntu 24.04 runner. Both workflows now install `glslang-tools`,
  which provides the SPIR-V shader compiler Optics uses at build time.

## [0.0.1] - 2026-07-20

First public release. Wavora is a local-first, visually immersive music
player built on the Optics graphics stack (Iris / Lens / Flux) with native
Wayland + Vulkan rendering.

### Added

- Local audio playback for FLAC, MP3, M4A/AAC, Ogg Vorbis, and WAV via
  Symphonia + Rodio, routed through GStreamer to PipeWire, PulseAudio, or
  ALSA — no GStreamer codec plugins required for the common formats.
- Audio-reactive visual stage with eleven modular subject effects plus
  independent ambient materials, driven by a 32-band spectrum, pitch,
  loudness, low/mid/high bands, transients, and current-track artwork.
- Separate playback, media-scanning, and rendering paths to avoid
  blocking UI frames.
- Durable local library with atomic configuration writes and startup
  restoration of the most recent track, favorites, volume, and visual
  stage; corrupt configuration is backed up and recovered automatically.
- Durable local playlists backed by immutable track IDs; exact matching
  preserves moves and metadata edits, while guarded acoustic matching
  can reconnect one unambiguous re-encoded missing track.
- Queue-aware sequential, repeat-one, and shuffle playback; shuffle
  visits every queue entry before beginning another cycle.
- Synchronized multi-track lyrics with translations, transliterations,
  timed text segments, and optional media binding through validated
  `.wlyric.json` sidecars.
- Virtualized track table with a fixed header, visible scrollbar, and
  Wayland-conventional scrolling direction.
- System-language detection with settings to force English or
  Simplified Chinese; UI localized in both.
- Self-contained release pipeline: CI builds Optics statically and
  links libiris/liblens/libflux into a single binary; release tarball
  ships with a desktop entry, icon, AppStream metadata, and installer.
- Rust bindings (flux, lens, iris) consumed as git dependencies pinned
  to a specific Optics commit, so any consumer can build without a
  sibling Optics checkout.

[Unreleased]: https://github.com/ming2k/wavora/compare/v0.0.38...HEAD
[0.0.38]: https://github.com/ming2k/wavora/releases/tag/v0.0.38
[0.0.37]: https://github.com/ming2k/wavora/tree/v0.0.37
[0.0.36]: https://github.com/ming2k/wavora/tree/v0.0.36
[0.0.35]: https://github.com/ming2k/wavora/tree/v0.0.35
[0.0.33]: https://github.com/ming2k/wavora/releases/tag/v0.0.33
[0.0.32]: https://github.com/ming2k/wavora/releases/tag/v0.0.32
[0.0.31]: https://github.com/ming2k/wavora/releases/tag/v0.0.31
[0.0.30]: https://github.com/ming2k/wavora/releases/tag/v0.0.30
[0.0.29]: https://github.com/ming2k/wavora/releases/tag/v0.0.29
[0.0.28]: https://github.com/ming2k/wavora/releases/tag/v0.0.28
[0.0.27]: https://github.com/ming2k/wavora/releases/tag/v0.0.27
[0.0.26]: https://github.com/ming2k/wavora/releases/tag/v0.0.26
[0.0.25]: https://github.com/ming2k/wavora/releases/tag/v0.0.25
[0.0.24]: https://github.com/ming2k/wavora/releases/tag/v0.0.24
[0.0.23]: https://github.com/ming2k/wavora/releases/tag/v0.0.23
[0.0.22]: https://github.com/ming2k/wavora/releases/tag/v0.0.22
[0.0.21]: https://github.com/ming2k/wavora/releases/tag/v0.0.21
[0.0.20]: https://github.com/ming2k/wavora/releases/tag/v0.0.20
[0.0.19]: https://github.com/ming2k/wavora/releases/tag/v0.0.19
[0.0.18]: https://github.com/ming2k/wavora/releases/tag/v0.0.18
[0.0.17]: https://github.com/ming2k/wavora/releases/tag/v0.0.17
[0.0.16]: https://github.com/ming2k/wavora/commit/f79ab53fc01a11379caeeb0713d60d9c7fba68ec
[0.0.15]: https://github.com/ming2k/wavora/releases/tag/v0.0.15
[0.0.14]: https://github.com/ming2k/wavora/releases/tag/v0.0.14
[0.0.13]: https://github.com/ming2k/wavora/releases/tag/v0.0.13
[0.0.12]: https://github.com/ming2k/wavora/releases/tag/v0.0.12
[0.0.11]: https://github.com/ming2k/wavora/releases/tag/v0.0.11
[0.0.10]: https://github.com/ming2k/wavora/releases/tag/v0.0.10
[0.0.9]: https://github.com/ming2k/wavora/releases/tag/v0.0.9
[0.0.8]: https://github.com/ming2k/wavora/releases/tag/v0.0.8
[0.0.7]: https://github.com/ming2k/wavora/releases/tag/v0.0.7
[0.0.6]: https://github.com/ming2k/wavora/releases/tag/v0.0.6
[0.0.5]: https://github.com/ming2k/wavora/releases/tag/v0.0.5
[0.0.4]: https://github.com/ming2k/wavora/releases/tag/v0.0.4
[0.0.3]: https://github.com/ming2k/wavora/releases/tag/v0.0.3
[0.0.2]: https://github.com/ming2k/wavora/releases/tag/v0.0.2
[0.0.1]: https://github.com/ming2k/wavora/releases/tag/v0.0.1
