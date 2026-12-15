# Changelog

All notable changes to Wavora are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Pause now pins the progress bar at the pause point instead of snapping
  it back to the start: Paused/Stopped re-report the last known playhead
  instead of zero.
- Cursor and chrome motion no longer stutter while the stage animates:
  `animation_pending` no longer gates the host cadence on the 30 fps
  stage-tick flag, so hover highlights, toasts, and the queue panel
  animate at the display rate (off-tick frames still skip the paint).
- The ambient halo no longer swells when frames run late: perceptual
  envelopes and meter ballistics clamp their smoothing dt to the nominal
  stage interval, breaking the feedback loop where jitter made peaks ride
  at full level (visually larger halo) and the larger halo cost more fill
  (more lag).

### Fixed

- Removed the `audio/opus` claim from the desktop integration: the
  decoder stack has no Opus decoder, so file managers offered an
  "Open with Wavora" action that always failed.
- Corrected the track-identity reference: the PCM signature window is 30
  seconds (`SIGNATURE_SECONDS`), not the previously documented 90.

### Added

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

- Lowered the default ambient brightness by roughly 30% for a darker,
  more atmospheric stage: the night base gradient now sits in the 2–6/255
  band (peaking at `#06090F` instead of `#090D15`), lobe peak alphas for
  the diffuse/focused/halo falloffs were reduced in step, and the vignette
  edge darkening was deepened from 118 to 132. The former defaults were
  calibrated to survive the content-panel scrims, which the unmasked stage
  viewport does not carry, leaving the scene reading as a backlit panel
  rather than glow from darkness. Existing `config.json` files are
  unaffected; the glow slider (0.25–1.50) retains full brightening
  headroom above the new baseline.
- Contained the ambient light footprint: the default source radius
  dropped from 0.48 to 0.32 window widths (the Add-action slots from
  0.48/0.42 to 0.32/0.28), and every falloff profile now decays to zero
  at 0.72 of its radius instead of trailing to the bounding edge. A
  half-window-radius pool with a full-length tail read as broad ambient
  wash rather than light in a dark room; the visible pool is now roughly
  half its former diameter. The radius slider (0.05–2.0) is unchanged.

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
- Added `README-zh.md` (Simplified Chinese) with a language toggle.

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

[Unreleased]: https://github.com/ming2k/wavora/compare/v0.0.9...HEAD
[0.0.9]: https://github.com/ming2k/wavora/releases/tag/v0.0.9
[0.0.8]: https://github.com/ming2k/wavora/releases/tag/v0.0.8
[0.0.7]: https://github.com/ming2k/wavora/releases/tag/v0.0.7
[0.0.6]: https://github.com/ming2k/wavora/releases/tag/v0.0.6
[0.0.5]: https://github.com/ming2k/wavora/releases/tag/v0.0.5
[0.0.4]: https://github.com/ming2k/wavora/releases/tag/v0.0.4
[0.0.3]: https://github.com/ming2k/wavora/releases/tag/v0.0.3
[0.0.2]: https://github.com/ming2k/wavora/releases/tag/v0.0.2
[0.0.1]: https://github.com/ming2k/wavora/releases/tag/v0.0.1
