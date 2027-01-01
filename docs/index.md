# Wavora Documentation

Wavora is a local-first music player for Linux and Windows 11 (x64 and ARM64), written in Rust on the
[Portico](https://github.com/formastack/portico) and [Optics](https://github.com/formastack/optics) graphics stack, with durable
library identities, embedded and sidecar lyrics, pitch-preserving playback speed
control, and an audio-reactive visual stage. Start with the
[README](../README.md) for the project overview and release downloads.

## Sections

| Section | Purpose |
| :--- | :--- |
| [Tutorials](tutorials/01-getting-started.md) | Learning-oriented step-by-step walkthroughs |
| [How-to guides](how-to/index.md) | Task-oriented instructions for daily use and installation |
| [Explanation](explanation/index.md) | Architecture, identity model, and design rationale |
| [Reference](reference/index.md) | CLI, configuration, lyrics, visuals, workspace, and NFR tables |
| [Architecture Decision Records](adr/index.md) | Durable technical decisions and invariants |
| [Contributor docs](dev/index.md) | Setup, local framework worktrees, layout, workflow, and standards |

## Orientation

- First-time walkthrough: read
  [Getting Started with Wavora](tutorials/01-getting-started.md).
- [Install or build for Linux](how-to/build-and-run.md).
- [Install, build or test Wavora on Windows 11](how-to/build-windows.md).
- Organizing local music collections: read
  [How to Organize Music with Playlists](how-to/playlists.md).
- New to the architecture: read
  [System Architecture](explanation/system-architecture.md), then
  [Track Identity](explanation/track-identity.md) and
  [Visual Design](explanation/visual-design.md).
- Looking up flags or headless commands: read the
  [CLI Reference](reference/cli.md).
- Looking up persisted preferences or XDG paths: read the
  [Configuration Reference](reference/configuration.md).
- Authoring synchronized sidecar lyrics: read the
  [Lyrics Format Reference](reference/lyrics-format.md).
- Looking up the built-in shader, external GPU VFX packs, and tuning ranges: read the
  [Visual Reference](reference/visuals.md).
- Checking supported audio formats, constants, and NFR guards: read the
  [Non-Functional Reference](reference/nonfunctional.md).
- Setting up a contributor checkout or developing alongside Optics: read
  [Development Setup](dev/guides/setup.md) and
  [Local SDK Development in a Linked Worktree](dev/guides/local-worktree.md).
- Looking for why a structural choice was made: scan the
  [ADR index](adr/index.md).
