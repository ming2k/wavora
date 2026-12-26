---
id: ADR-0004
title: "DocGov Decoupling, Invariant Realism, and Documentation Topology Modernization"
status: accepted
date: 2026-10-17
scope: architecture/governance, docs/dev, docs/tutorials
superseded_by: null
negative_knowledge: true
---

# 0004. DocGov Decoupling, Invariant Realism, and Documentation Topology Modernization

- Status: Accepted
- Date: 2026-10-17
- Deciders: Wavora Maintainers

---

## Context and Problem Statement

Wavora previously carried an 11-file nested `docs/dev/documentation/`
meta-framework (including a `manifest.json` and a nested `AGENTS.md`). That
machinery added governance overhead without preventing actual drift, blurred
the boundary between contributor documentation and AI agent directives,
omitted the Diátaxis `docs/tutorials/` quadrant, and allowed public
documentation (`docs/reference/nonfunctional.md`,
`docs/explanation/nonfunctional-design.md`) to link directly into internal
`docs/dev/` pages.

## Decision Drivers

- Align Wavora's documentation topology with the pragmatic, flat standards
  proven in sibling Optics/Rust projects (`../tessera`).
- Enforce a strict public/internal link firewall so end-user documentation
  never leaks contributor-internal paths.
- Keep invariant tags (`[INV-*]`) grounded in real automated mechanisms
  (tests, sync guards, or compiler types) rather than prose checklists.
- Decouple developer tooling and AI directives (`AGENTS.md`) from repository
  documentation governance.

## Decision Outcome

1. **Retire `docs/dev/documentation/`**: Replace the nested meta-framework
   with a flat `docs/dev/standards/` suite (`README.md`, `documentation.md`,
   `adr.md`, `testing.md`, `postmortems.md`, `style.md`).
2. **Full Four-Quadrant Diátaxis**: Maintain `docs/tutorials/`,
   `docs/how-to/`, `docs/reference/`, and `docs/explanation/` as the public
   documentation surface, with `docs/dev/` and `docs/adr/` as internal
   contributor surfaces.
3. **Public/Internal Firewall**: Public pages under
   `docs/{tutorials,how-to,reference,explanation}/` must never contain
   relative links into `docs/dev/**`.
4. **Canonical ADR Lifecycle**: Standardize `docs/adr/` on YAML frontmatter
   and five in-place statuses (`draft`, `accepted`, `superseded`,
   `deprecated`, `rejected`).
5. **Invariant Realism & Agent Decoupling**: System invariants are declared
   only in ratified ADRs with concrete enforcement mechanisms (indexed in
   `docs/dev/standards/invariants.md`). `AGENTS.md` is a developer-tooling surface, not
   a documentation governance authority.

## Consequences

### Positive

- Cuts meta-documentation overhead in half while making every standard
  directly actionable.
- Eliminates broken or leaked contributor links from public docs.
- Unifies documentation conventions across the `ming2k` Optics ecosystem.

### Negative / Trade-offs

- Contributors accustomed to `docs/dev/documentation/` must use
  `docs/dev/standards/` and `docs/dev/guides/workflow.md`.

## Rejected Alternatives & Negative Knowledge

### Keep `docs/dev/documentation/manifest.json` (Rejected)

- **Why considered**: Already present in the repository.
- **Why rejected**: Required maintaining 11 meta-docs and a separate JSON
  manifest that no CI check enforced, creating paperwork without catching
  real drift.

## Verification

- Every relative link across `docs/**/*.md` resolves to an existing file.
- Zero public pages under `docs/{tutorials,how-to,reference,explanation}/`
  link into `docs/dev/`.
- `bash scripts/check-nfr-sync.sh` and `bash scripts/check-packaging-sync.sh`
  pass.
