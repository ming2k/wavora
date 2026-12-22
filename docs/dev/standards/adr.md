# Architectural Decision Records (ADR) Standards

This document establishes the qualification criteria, lifecycle progression,
frontmatter schema, and canonical template for Architectural Decision Records
(ADRs) in Wavora.

---

## 1. Intent & Qualification (The 3-Question Test)

To prevent ADR inflation and maintain a high-signal log, author an ADR only if
a proposal meets **at least two** of these criteria:

1. **High Reversal Cost**: Would reversing this decision require multi-week
   refactoring or breaking migration paths?
2. **Cross-Boundary Blast Radius**: Does it alter subsystem boundaries, crate
   dependency policy, persistence schema, presentation contracts, or
   non-functional budgets?
3. **Generates Binding Red-Lines**: Does it establish hard structural
   boundaries that contributors must follow?

### Anti-Patterns to Reject

- **The Triviality Smear**: Authoring ADRs for routine implementation choices
  (e.g., choosing a helper function signature or local widget layout).
- **The Ephemeral Workaround**: Recording temporary bug fixes or environment
  hacks.
- **The Toothless Declaration**: Vague prose lacking enforceable constraints or
  clear behavioral boundaries.
- **The Post-Hoc Justification**: Authoring an ADR after code is merged with
  zero genuine consideration of discarded alternatives.

---

## 2. In-Place Lifecycle & Frontmatter Schema

ADRs evolve strictly in-place through YAML frontmatter transitions. Files are
never physically moved to an `archive/` directory:

```text
       [ draft ] ───► [ accepted ] ───► [ superseded ]
           │               │
           │               └──────────► [ deprecated ]
           └───► [ rejected ]
```

Exactly five statuses exist. No other term — *Proposed*, *Adopted*,
*Implemented*, *Retired*, *Obsolete* — is a valid status, in the frontmatter,
the body, or the index:

| Status | Meaning | Use when |
| :--- | :--- | :--- |
| `draft` | Proposal under active deliberation; not yet binding. | The decision is still being argued. A draft that ships is promoted to `accepted`; one that is abandoned becomes `rejected`. |
| `accepted` | Ratified contract binding on the repository. | The decision describes the tree as it is. Partial drift is recorded with an `Amended by:` or `Note:` line, not by a status change. |
| `superseded` | Formally replaced by a later record in this registry. | A later ADR takes over the decision. `superseded_by: ADR-NNNN` is mandatory. |
| `deprecated` | Retired without an in-registry replacement. | The subsystem it governed was removed, or the decision moved to another repository. |
| `rejected` | Discarded alternative preserved for negative knowledge. | The proposal was declined or descoped and nothing it describes was built. |

### Frontmatter Schema

```yaml
---
id: ADR-NNNN
title: "[Title of Decision]"
status: accepted # [draft | accepted | superseded | deprecated | rejected]
date: YYYY-MM-DD
scope: catalog/wavora-library, app/wavora-app
superseded_by: null # e.g., ADR-0010 (mandatory when status is superseded)
negative_knowledge: true
---
```

`id`, `title`, `status`, and `date` are mandatory on every record. `scope` is
recommended for records that touch more than one crate. `superseded_by` is
required whenever `status: superseded` and must be `null` otherwise.

---

## 3. Status Line & Lineage Convention

The frontmatter is the machine-readable source of truth; the body repeats the
status for readers in one `- Status:` line, and `docs/adr/index.md` repeats it
in the record's row. All three start with the same capitalized status word:

| Frontmatter | Body `- Status:` line | `index.md` status cell |
| :--- | :--- | :--- |
| `draft` | `Draft` | `Draft` |
| `accepted` | `Accepted` | `Accepted` |
| `superseded` | `Superseded by [ADR-NNNN](NNNN-slug.md)` | `Superseded by [NNNN](NNNN-slug.md)` |
| `deprecated` | `Deprecated — reason` | `Deprecated — short reason` |
| `rejected` | `Rejected — reason` | `Rejected — short reason` |

Lineage lines (`Amends:`, `Extends:`, `Supersedes:`) are reciprocal: when a
later ADR amends, extends, or supersedes an earlier one, the earlier record's
header gains the matching back-link (`Amended by:`, `Extended by:`,
`Superseded by:`) rather than rewriting its historical decision text.

---

## 4. Authoritative ADR Template

```markdown
---
id: ADR-NNNN
title: "[Title of Decision]"
status: draft
date: YYYY-MM-DD
scope: [comma-separated domain/crate scopes]
superseded_by: null
negative_knowledge: true
---

# NNNN. [Title of Decision]

- Status: Draft | Accepted | Superseded by [ADR-NNNN](NNNN-slug.md) | Rejected | Deprecated
- Date: YYYY-MM-DD
- Deciders: Wavora Maintainers

---

## Context and Problem Statement

Describe the architectural bottleneck, boundary violation, or shipped defect
requiring resolution.

## Decision Drivers

- Driver 1
- Driver 2

## Decision Outcome

State the chosen approach, module responsibilities, and concrete symbols
(crates, types, functions, scripts) that carry the decision.

### Invariants & Behavioral Boundaries

If the decision establishes a non-negotiable red-line, declare it once here
with its enforcement mechanism:

- `[INV-<DOMAIN>-NN] Name`: Mandatory constraint backed by a test, sync guard,
  or compiler type.

Follow the admissibility rules in [Invariants](../invariants.md). A tag
without a mechanism is not an invariant.

## Consequences

### Positive
- [Architectural and operational benefit]

### Negative / Trade-offs
- [Incurred complexity or risk, and its mitigation]

## Rejected Alternatives & Negative Knowledge

### Alternative A (Rejected)
- **Why considered**: [Rationale]
- **Why rejected**: [Failure mode or trade-off that disqualified it]

## Verification

Name how the accepted decision is checked in this repository: the sync script,
the regression test, or the CI job.
```

---

## 5. Numbering & Indexing

1. **Append-Only Numbering**: IDs are monotonic (`0001`, `0002`, ...) and never
   reused. A withdrawn proposal keeps its number with `status: rejected`.
2. **Index Registration**: Every record is registered in
   [`docs/adr/index.md`](../../adr/index.md) with its title, status, scope,
   decision summary, and date in the same commit that adds or updates it.
