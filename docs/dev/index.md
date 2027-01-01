# Contributor Documentation

[Project governance](../governance.md) · [Engineering standards](standards/README.md) · [Guides](guides/) · [Postmortems](postmortems/)

Contributor-only documentation for Wavora. User-facing material lives under
the public `docs/` sections; see the [documentation index](../index.md).
User-facing documentation under `docs/{tutorials,how-to,reference,explanation}/`
must never link into this directory.

## Pages

| Page | Purpose |
| :--- | :--- |
| [Development Setup](guides/setup.md) | Prerequisites, pinned Optics build, `cargo nextest` loop, dev environment variables, and troubleshooting |
| [Local SDK Development in a Linked Worktree](guides/local-worktree.md) | Workspace layout, SDK overrides, pre-commit hooks and release pins |
| [Windows 11 build guide](../how-to/build-windows.md) | Native UCRT64 builds and candidate checks using three coordinated worktrees |
| [Project Layout](project-layout.md) | Cargo workspace map, root configuration files, and crate ownership rules |
| [System Invariants](standards/invariants.md) | Invariant admissibility matrix, active `[INV-*]` anchors, and tag discipline |
| [Workflow & Review Gates](guides/workflow.md) | Code-to-documentation trigger matrix, CI/pre-commit mechanical gates, and release hygiene |
| [Rehearse or publish a release](guides/workflow.md#release-workflow) | Branch and tag selection, shared release checks, verified artifacts and publication |
| [Postmortems](postmortems/0001-opus-mime-overclaim.md) | Blameless incident analyses and resulting structural safeguards |
