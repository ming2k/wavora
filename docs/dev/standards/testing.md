# Automated Testing Standards

This document defines how automated tests are written, organized, and run in
Wavora. Automated tests and compile-free sync guards are Stage 1 of the
[crystallization pipeline](taxonomy.md#5-experience-crystallization-pipeline):
any behavior a machine can verify belongs in code, not in a manual checklist.

---

## 1. Test Runner

The workspace standardizes on [`cargo-nextest`](https://nexte.st/) in local
development and CI, configured in `.config/nextest.toml`:

```bash
cargo install cargo-nextest --locked
cargo nextest run --locked --workspace
```

Use `cargo test --doc --workspace` only when verifying documentation tests.

### Tiered Verification

| Stage | Command | Purpose |
| :--- | :--- | :--- |
| Fast type check | `cargo check -p <crate>` | Rapid feedback during intermediate edits |
| Crate library tests | `cargo nextest run -p <crate> --lib` | Focused unit test validation |
| Targeted test | `cargo nextest run -E 'test(name)'` | Single test or module check |
| Packaging & NFR guards | `bash scripts/check-packaging-sync.sh && bash scripts/check-nfr-sync.sh` | Compile-free drift verification |
| Optics pin discipline | `cargo nextest run --test optics_pin` | Verifies manifest tags and `Cargo.lock` parity |
| Full delivery gate | `cargo nextest run --workspace --all-targets && cargo test --doc --workspace` | Final pre-commit / CI verification |

---

## 2. Test Layout

Tests follow crate boundaries across the 9-crate workspace:

| Scope | Location | Rule |
| :--- | :--- | :--- |
| Crate unit tests | `crates/<crate>/src/*.rs` (`#[cfg(test)] mod tests`) | Inline next to the logic they verify; split to a sibling `tests.rs` when large (e.g., `crates/wavora-ui/src/ui/tests.rs`). |
| Crate integration tests | `crates/<crate>/tests/*.rs` | Public API and cross-file contracts owned by that crate (e.g., `crates/wavora-media/tests/packaging_sync.rs`). |
| Workspace-level tests | `tests/*.rs` | Repository-wide contracts spanning manifests and lockfiles (e.g., `tests/optics_pin.rs`). |

---

## 3. Test Safety & Isolation Rules

1. **Pure Logic First**: Domain rules (`wavora-domain`), audio analysis
   (`wavora-audio-analysis`), WSOLA time-stretching (`wavora-media::stretcher`),
   catalog reconciliation (`wavora-library`), and headless frame scheduling
   (`wavora-app`) must be testable without opening a Wayland window, GPU
   device, or audio hardware output.
2. **Environment & State Isolation**:
   - Never touch user home directories or host XDG paths (`$HOME`,
     `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME`); always isolate
     state under temporary directories.
   - Never hardcode network or IPC ports (bind ephemeral ports if ever needed).
3. **Bounded Channels & Timers**:
   - Never block indefinitely on open channel receives; always bound waits with
     explicit timeouts or non-blocking polls so a broken worker fails loudly
     instead of hanging the suite.
   - Nextest enforces a 15-second slow-test termination limit in
     `.config/nextest.toml`.
4. **Fail, Never Skip**: Missing fixtures or invariants owned by the test must
   fail loudly rather than silently returning early.

---

## 4. Automation Boundary

CI runs formatting (`cargo fmt --all --check`), lints
(`cargo clippy --workspace --all-targets -- -D warnings`), compile-free sync
guards, all `cargo nextest run --profile ci --workspace --all-targets` tests,
doc tests, release build, and static-linking verification (`ldd`).

CI does **not** run:

- Live Wayland compositor window presentation or HiDPI visual inspection;
- Physical audio device output through PipeWire/GStreamer sinks;
- Subjective visual stage aesthetics or real-time 120 Hz cursor smoothness.

Verify those interactively on a Wayland desktop when changing presentation,
audio output, or visual shader/rendering paths.
