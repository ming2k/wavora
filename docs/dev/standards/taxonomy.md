# Documentation Taxonomy & Layout

This document defines the organization, scope boundaries, and classification of
all documentation assets in the Wavora repository.

---

## 1. The Four-Quadrant System (Diátaxis)

Public user-facing documentation in `docs/` follows the Diátaxis architecture:

```text
               PRACTICAL                   THEORETICAL
          ┌─────────────────────────┬─────────────────────────┐
          │  Tutorials              │  How-To Guides          │
LEARNING  │  (Learning-Oriented)    │  (Task-Oriented)        │
          │  `docs/tutorials/`      │  `docs/how-to/`         │
          ├─────────────────────────┼─────────────────────────┤
          │  Reference              │  Explanation            │
WORKING   │  (Information-Oriented) │  (Understanding-Orient) │
          │  `docs/reference/`      │  `docs/explanation/`    │
          └─────────────────────────┴─────────────────────────┘
```

- **`docs/tutorials/`**: Guided walk-throughs taking a new user through their
  first successful build and listening session (e.g., getting started).
- **`docs/how-to/`**: Step-by-step task recipes for specific user goals (e.g.,
  building and installing Wavora, organizing music with playlists).
- **`docs/reference/`**: Austere technical descriptions of interfaces without
  tutorial prose — CLI flags, configuration keys, lyrics schema, visual themes,
  track identity rules, workspace crates, and anchored non-functional constants.
- **`docs/explanation/`**: Architectural deep dives, design rationale, and
  background discussion (e.g., system architecture, track identity, visual
  design, non-functional trade-offs).

---

## 2. Scope Boundaries (Public vs. Internal)

Wavora enforces a strict audience boundary between public consumers and
internal maintainers:

```text
┌─────────────────────────────────────────────────────────────┐
│ Public Surface (Users, Packagers, End Developers)           │
│ `docs/tutorials/`, `how-to/`, `reference/`, `explanation/`  │
└──────────────────────────────┬──────────────────────────────┘
                               │
                               │ Scope Boundary: Public docs must
                               │ NEVER link to internal docs.
                               ▼
┌─────────────────────────────────────────────────────────────┐
│ Internal Surface (Maintainers, Core Contributors)           │
│ `docs/dev/` (setup, local-worktree, layout, workflow,       │
│             invariants, postmortems, standards)             │
│ `docs/adr/` (binding architectural decision records)        │
└─────────────────────────────────────────────────────────────┘
```

1. **Firewall Rule**: Public documentation surfaces
   (`docs/{tutorials,how-to,reference,explanation}/`) must NEVER contain
   relative links pointing into internal spaces (`docs/dev/**`).
2. **Reverse Linking Permitted**: Internal documents may freely link outward to
   public reference, how-to, and explanation guides.
3. **Decision Records Are Internal**: ADRs under `docs/adr/` are contributor
   material; public docs may cite a specific ADR or the
   [ADR index](../../adr/index.md) only when a user-visible rationale or
   contract matters.

---

## 3. Repository Root Whitelist

To keep the repository root clean and clutter-free, only canonical top-level
documentation files belong at the root:

- `README.md` and `README-zh.md`
- `CHANGELOG.md`
- `LICENSE`
- `CONTRIBUTING.md` / `SECURITY.md` (when present)

All other documentation resides inside `docs/`. Developer workspace
configurations, local editor profiles, and AI agent directives (e.g.,
`AGENTS.md`) are tooling surfaces decoupled from the documentation taxonomy
([ADR-0004](../../adr/0004-docgov-decoupling-and-documentation-topology-modernization.md)).

---

## 4. Knowledge Lifecycle

| Temperature | Content | Cadence |
| :--- | :--- | :--- |
| **HOT** | Living ground truth: `README.md`, `docs/{tutorials,how-to,reference,explanation}/`, `docs/dev/`. | Updated in the same change as the code it describes. |
| **WARM** | Active decision contracts: `docs/adr/` (`draft`, `accepted`). | Created or amended upon architectural review. |
| **COLD** | Historical rationale: `superseded`, `deprecated`, and `rejected` ADRs; incident postmortems under `docs/dev/postmortems/`. | Retained in place; retrieved during forensics and refactoring. |

Superseded and rejected records are never deleted and never moved to an
archive directory; their status is recorded in frontmatter. See
[ADR Standards](adr.md) for the in-place lifecycle.

---

## 5. Experience Crystallization Pipeline

Ad-hoc engineering trial-and-error and hard-won debugging lessons must never
linger as unorganized notes. Knowledge flows through four stages:

```text
                   Engineering Findings & Field Lessons
                                     │
           ┌─────────────────────────┼─────────────────────────┐
           ▼                         ▼                         ▼                         ▼
     Stage 1: Code            Stage 2: ADRs             Stage 3: Explanation      Stage 4: Postmortems
   (Mechanisms & Guards)   (Architectural Choice)     (Conceptual Understanding)   (Failure Forensics)
   ─────────────────────   ────────────────────────   ──────────────────────────   ────────────────────
   • Typestate invariants  • Why path A over B        • System architecture        • Timeline & impact
   • Regression tests      • Rejected alternatives    • Identity & visual models   • Detection gaps
   • Sync guard scripts    • Irreversible boundaries  • NFR trade-offs             • Defense-in-depth
```

1. **Stage 1 — Mechanisms Over Documentation (Highest Priority)**:
   Any constraint that can be verified by the Rust compiler, automated tests
   (`cargo nextest run`), or compile-free sync scripts
   (`scripts/check-packaging-sync.sh`, `scripts/check-nfr-sync.sh`) must be
   committed to code.
2. **Stage 2 — Architectural Decisions (`docs/adr/`)**:
   Lessons that reveal trade-offs, dead-ends, or boundary rules belong in the
   governing ADR's context and rejected alternatives.
3. **Stage 3 — System Explanation (`docs/explanation/`)**:
   General pipeline dynamics, reconciliation models, and design principles
   belong in Diátaxis Explanation documents.
4. **Stage 4 — Incident Postmortems (`docs/dev/postmortems/`)**:
   User-facing defects or capability drift incidents are recorded under
   [Postmortem Standards](postmortems.md) so the systemic safeguard is
   traceable.
