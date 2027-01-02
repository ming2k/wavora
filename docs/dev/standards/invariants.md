# System Invariants & Constraint Governance

This document defines how invariants are categorized, declared, and enforced
in Wavora so invariant tags stay high-signal architectural anchors rather than
ceremonial comments.

---

## 1. Core Principle: Mechanisms Over Exhortations

> **If a rule has neither a compiler-level proof, a sync guard, nor an
> automated test assertion, it is NOT an invariant — it is an aspiration.**

---

## 2. Constraint Admissibility Matrix

| Category | Definition & Scope | Identifier Policy | Mandatory Enforcement Mechanism |
| :--- | :--- | :--- | :--- |
| **System Invariant** | Non-negotiable structural red-lines with cross-boundary blast radius (capability truth, scan commit boundaries, presentation cadence). | Declared once as `[INV-<DOMAIN>-NN]` in the establishing ADR. | Automated test (`cargo nextest run`), compile-free sync script, or compiler type boundary |
| **Domain Contract** | State-machine rules within a single crate (e.g., queue transitions, WSOLA passthrough, TTML timestamp validation). | No `INV-` tag; expressed as named Rust types. | `enum` variants, private fields, unit tests |
| **Design Specification** | Visual tokens, palette accents, layout spacing, theme presets. | No `INV-` tag; expressed as design constants. | `wavora-ui::ui_widgets::tokens`, `wavora-visuals` |
| **Implementation Note** | Localized edge-case guards or platform workarounds. | No `INV-` tag; concise code comment. | Targeted regression test |

---

## 3. Active System Invariants

| Tag | Establishing ADR | Constraint | Enforcement Mechanism |
| :--- | :--- | :--- | :--- |
| `[INV-MEDIA-01]` | [ADR-0001](../../adr/0001-code-as-single-source-of-truth.md) | Code constants in `wavora-media` (`SUPPORTED_AUDIO_EXTENSIONS`, `SUPPORTED_AUDIO_MIME_TYPES`) and NFR constants are the single source of truth for declared capabilities and anchored limits. | `crates/wavora-media/tests/packaging_sync.rs`, `scripts/check-packaging-sync.sh`, `scripts/check-nfr-sync.sh` |
| `[INV-ARCH-05]` | [ADR-0006](../../adr/0006-catalog-commit-boundaries.md) | A scan session covers one canonicalized `ScanScope` set committed once per user intent; absence tombstoning is scoped strictly to that session's epoch and roots. | `wavora-media::scan::ScanScope`, `Catalog::begin_scan` / `finish_scan` tests in `wavora-library` |
| `[INV-ARCH-06]` | [ADR-0006](../../adr/0006-catalog-commit-boundaries.md) | `App::tick` drains scanner/watcher bursts into a batched `LibraryPage` (up to three batched write calls per page); whole-library reload occurs only at session completion. | `wavora-app::app::page::LibraryPage` and unit tests in `wavora-app` |
| `[INV-ARCH-07]` | [ADR-0007](../../adr/0007-presentation-follows-visible-change.md) | Active playback presents only on visible change (transport state change, 1 s text quantum, ≥ 1 logical-pixel playhead step, or a stage update aligned to host cadence), never unconditionally per display refresh. | `FrameSignals::decision()` and `App::update_transport_advance` tests in `wavora-app::app::frame` |
| `[INV-VFX-01..05]` | [ADR-0010](../../adr/0010-external-gpu-vfx-packs-and-shader-driven-lyrics.md) | External VFX packs are strictly validated (WGSL via `naga` / SPIR-V ABI v1), sandboxed to pack roots, compiled off-thread with crash-sentinel quarantine, and validated at activation. Missing or quarantined saved selections use Chroma Wave at startup. Active pack failures retain diagnostics for retry. | `wavora-visuals::vfx` compiler, manifest, sentinel, and manager tests |
| `[INV-SYNC-01..08]` | [ADR-0013](../../adr/0013-unified-av-sync-and-zero-hitch-vfx-lyrics.md), [ADR-0014](../../adr/0014-psychoacoustic-lyric-anticipation-and-av-sync-calibration.md), [ADR-0027](../../adr/0027-monotonic-audible-clock-and-adaptive-vfx-lyrics.md) | Single non-ratcheting monotonic audible clock with PipeWire/BlueZ5 latency compensation, uniform psychoacoustic lyric anticipation, manual `av_sync_offset_ms` calibration, `i_lyric_durations()` ABI row 15, vertical auto-fit lyric shaping, bounded multi-cue lookahead, and in-place GPU lyric texture recycling. | `wavora-domain`, `wavora-media::audio`, `wavora-app::app::lyrics`, `wavora-visuals::vfx`, `wavora-ui`, and `wavora-platform-linux` tests |
| `[INV-PLAT-01..02]` | [ADR-0025](../../adr/0025-platform-isolation-and-dip-boundaries.md) | Core crates and `src/` remain free of inline OS `#[cfg]` branching outside allowlisted boundaries (`wavora-os/src/sys/`, `src/platform.rs`, root `build.rs`, tests); the `wavora` binary links only the active target's `platforms/<os>/crates/wavora-platform-<os>` crate. | `scripts/check-platform-isolation.sh`, Cargo target-gated dependencies, `.github/CODEOWNERS` |

---

## 4. Tag Discipline

1. **One Declaration Site**: Each `[INV-<DOMAIN>-NN]` tag is declared once in
   the `### Invariants & Behavioral Boundaries` section of its establishing
   ADR
   ([ADR-0004](../../adr/0004-docgov-decoupling-and-documentation-topology-modernization.md)).
2. **No Pseudo-Invariants**: Do not mint `INV-` tags for UI styling, spacing,
   or transient flags.
3. **In-Place Lifecycle**: When an invariant is superseded, record the
   replacement in the successor ADR rather than reusing the tag number.
