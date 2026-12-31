# Operational Workflows & Review Gates

This document defines Wavora's code-to-documentation trigger matrix,
mechanical CI/pre-commit gates, and release hygiene.

---

## 1. Code-to-Documentation Trigger Matrix

When a source change lands, update the matching documentation in the same
commit:

| Code / System Change | Required Documentation Surface |
| :--- | :--- |
| **CLI flag or subcommand** | `docs/reference/cli.md` |
| **Keyboard shortcut** | `docs/tutorials/01-getting-started.md` |
| **Persisted `AppConfig` key or default** | `docs/reference/configuration.md` |
| **Supported audio format or MIME type** | `packaging/com.hihusky.wavora.desktop`, `docs/reference/nonfunctional.md` (guarded by `check-packaging-sync.sh`) |
| **Anchored NFR constant** | `docs/reference/nonfunctional.md` (guarded by `check-nfr-sync.sh`) |
| **Visual theme, subject effect, or tuning range** | `docs/reference/visuals.md` (+ `docs/explanation/visual-design.md` if principles change) |
| **TTML lyrics parsing or validation rule** | `docs/reference/lyrics-format.md` |
| **Track reconciliation or catalog schema change** | `docs/reference/track-identity.md` (+ `docs/explanation/track-identity.md` if model changes) |
| **Workspace crate or dependency boundary change** | `docs/reference/workspace.md`, `docs/dev/project-layout.md`, and an ADR under `docs/adr/` |
| **Graphics SDK pin or build/worktree change** | `docs/dev/guides/setup.md`, `docs/dev/guides/local-worktree.md`, `docs/how-to/build-and-run.md` |
| **New user-visible workflow or capability** | `CHANGELOG.md`, matching `docs/how-to/` guide, and `docs/tutorials/01-getting-started.md` when first-run flow changes |
| **User-facing defect or capability drift incident** | Postmortem under `docs/dev/postmortems/` following [Postmortem Standards](../standards/postmortems.md) |
| **New `[INV-*]` invariant tag** | Declaring ADR + [System Invariants](../standards/invariants.md) |

---

## 2. Pull Request Review Gates

### Gate A: Mechanical Gates

CI runs these checks. The pre-commit hook also checks packaging and NFR anchors.

| Check | Command | Covers |
| :--- | :--- | :--- |
| Packaging sync | `bash scripts/check-packaging-sync.sh` | Desktop MIME types, leading AppStream version and screenshot URLs (Python 3.11+) |
| NFR anchor sync | `bash scripts/check-nfr-sync.sh` | `docs/reference/nonfunctional.md` Constant Anchors match source (compile-free) |
| Icon sync | Regenerate SVGs in a temporary directory and compare both variants | Generated glyphs match checked-in assets |
| Formatting | `cargo fmt --all --check` | Rust formatting across the workspace |
| Lints | `cargo clippy --locked --workspace --all-targets -- -D warnings` | Pedantic Clippy + `unsafe_code = "deny"` |
| Graphics SDK pins | `cargo nextest run --locked --test optics_pin` | Paired releases, `features = ["static"]`, 11-package lockfile parity |
| Unit & integration tests | `cargo nextest run --locked --profile ci --workspace --all-targets` | Full workspace test suite |
| Desktop controls | [Private D-Bus test](../../adr/0019-mpris.md#verification) | MPRIS methods, signals and name release in an isolated session |
| Doc tests | `cargo test --doc --locked --workspace` | Inline Rust documentation examples |
| Release build & static link | `cargo build --workspace --release --locked` + `scripts/package-release.sh` | Checks native libraries, verifies the release tag when supplied and packages the tested binary |

### Gate B: Reasoning Gates (Reviewer-Verified)

- [ ] Any new ADR meets the decision criteria ([ADR Standards](../standards/adr.md))
      and documents rejected alternatives.
- [ ] Every declared `[INV-*]` tag names a real enforcement mechanism
      ([System Invariants](../standards/invariants.md)).
- [ ] Documentation moved in sync with code per the trigger matrix above.
- [ ] Public documentation (`docs/{tutorials,how-to,reference,explanation}/`)
      contains zero relative links into `docs/dev/**`
      ([Documentation contracts](../standards/documentation.md)).

---

## 3. Commit and Release Hygiene

1. **Commit messages**: Use concise scoped messages (`feat(media): ...`,
   `fix(ui): ...`, `docs(reference): ...`, `build: adopt Optics vX.Y.Z`).
2. **Canonical lockfile**: Resolve and verify release and dependency
   updates in a checkout without `.cargo/config.toml`. Run
   `cargo nextest run --locked --test optics_pin` there and stage that
   checkout’s lockfile with the manifest changes.
3. **Changelog**: Record user-visible changes in `CHANGELOG.md` under
   `## [Unreleased]`.
