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
| [Local Optics Worktree](guides/local-worktree.md) | Developing against a sibling `../optics` checkout via `.cargo/optics-local.toml`, pre-commit hooks, and release promotion |
| [Project Layout](project-layout.md) | 9-crate workspace map, root configuration files, and crate ownership rules |
| [System Invariants](standards/invariants.md) | Invariant admissibility matrix, active `[INV-*]` anchors, and tag discipline |
| [Workflow & Review Gates](guides/workflow.md) | Code-to-documentation trigger matrix, CI/pre-commit mechanical gates, and release hygiene |
| [Postmortems](postmortems/0001-opus-mime-overclaim.md) | Blameless incident analyses and resulting structural safeguards |
