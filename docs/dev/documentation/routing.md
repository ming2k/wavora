# Routing

Use this page to decide where new documentation belongs. Documentation in
this repository is routed through **three sequential gates**, then a root-file
exception for files that must live at the repository root.

The gates are not three parallel axes. They are a priority-ordered cascade:
each gate closes a question before the next gate is considered, so every
document lands in exactly one location. Apply the gates in order and stop at
the first match.

## Gate 1 — Time: durable decision records

Question: *Is this a durable technical decision and its context, recorded for
the lifetime of the project?*

If yes: `docs/adr/NNNN-<slug>.md`. Stop.

Architectural Decision Records are immutable once accepted. They are not
learning material and not reference material; they are a historical record of
*why* a decision was made. Once a document enters this gate, the
cognitive-mode questions of Gate 3 do not apply to it.

See [ADR Workflow](adr-workflow.md) for the per-record maintenance rules.

## Gate 2 — Audience: contributor-only

Question: *Is the only intended reader a project contributor (setup, build,
test, release, governance, internal maintenance)?*

If yes: `docs/dev/`. Stop.

`docs/dev/` is the firewall between contributor knowledge and user knowledge.
User-facing documentation must never link into it. Within `docs/dev/`,
sub-types include setup, testing, project layout, release process, and this
governance directory itself.

Explanation documents under `docs/explanation/` are dual-audience:
contributors read them for architectural context, but they live on the user
side of the firewall because users need them too. Contributor docs may link
out to explanation docs; the reverse direction is forbidden.

## Gate 3 — Cognitive mode: user-facing Diátaxis

Question: *How is the user engaging with the material?*

[Diátaxis](https://diataxis.fr/) is a documentation framework that splits
content by cognitive mode: learning, doing, looking up, and understanding.
Apply it to everything that passes through Gates 1 and 2 unchanged:

| Directory | Mode | Style |
|-----------|------|-------|
| `docs/tutorials/` | Learning | Second person. Guarantee success. State the expected outcome at every step. |
| `docs/how-to/` | Doing | Imperative mood. Titles start with "How to". Assume the reader knows the basics. |
| `docs/reference/` | Lookup | Prefer tables and lists. Keep prose minimal and factual. Completeness over narrative flow. |
| `docs/explanation/` | Understanding | Discursive; opinionated when useful. Link to ADRs for specific decision history. |

If content seems to belong in two Diátaxis directories, split it into two
documents rather than blending the styles.


