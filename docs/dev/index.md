# Contributor Documentation

Contributor documentation covers repository maintenance and project-internal
workflows. User-facing pages must not link into this directory.

- [Development Setup](setup.md) covers prerequisites, the Optics
  setup options, the `cargo run` development loop, the release build,
  and common build errors.
- [Cross-Repository Development](cross-repository-development.md) covers
  the long-lived `dev` worktree that patches Wavora against a sibling
  Optics checkout while `main` keeps the canonical pinned dependency graph.
- [Documentation Governance](documentation/index.md) defines documentation
  routing, writing style, update rules, and review requirements.
