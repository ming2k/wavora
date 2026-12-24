---
id: ADR-0001
title: "Code as the Single Source of Truth for Declared Capabilities"
status: accepted
date: 2026-08-26
scope: media/wavora-media, packaging/desktop, docs/reference
superseded_by: null
negative_knowledge: true
---

# 0001. Code as the Single Source of Truth for Declared Capabilities

- Status: Accepted
- Date: 2026-08-26
- Deciders: Wavora Maintainers

## Context

Two drift incidents surfaced during the 2026-08 non-functional audit:

1. **Opus over-claim.** `packaging/io.github.ming2k.Wavora.desktop`
   registered `audio/opus`, while `is_supported_audio` rejects `.opus` —
   the decoder stack (symphonia 0.5.x) has no Opus decoder. The desktop
   integration promised every file manager a capability the app cannot
   deliver.
2. **Signature-window drift.** `docs/reference/track-identity.md` stated
   the scanner hashes "the first 90 seconds" after the code had moved to
   `SIGNATURE_SECONDS = 30`. The doc-lowered value silently over-promised
   matching robustness and misdirected debugging.

Both share one root cause: the same fact was written down in multiple
places (code, packaging, docs) with no mechanical link. Human diligence is
the only thing that kept them aligned, and it failed exactly as expected.

## Decision

1. The set of capabilities Wavora *declares* — supported audio formats and
   their MIME associations — is defined by code constants in
   `wavora-media`: `SUPPORTED_AUDIO_EXTENSIONS`,
   `SUPPORTED_AUDIO_MIME_TYPES`, and `mime_types_for_extension`.
2. Every surface that must agree with those constants is either derived
   from them or fails the build on disagreement:
   - `crates/wavora-media/tests/packaging_sync.rs` (runs under
     `cargo nextest run`);
   - `scripts/check-packaging-sync.sh` (compile-free, CI + pre-commit);
   - `scripts/check-nfr-sync.sh` for numeric NFR anchors in
     `docs/reference/nonfunctional.md` (CI + pre-commit).
3. Numeric non-functional anchors follow the same rule: the constant
   defines the value; `docs/reference/nonfunctional.md` mirrors it in a
   strictly formatted table row; the sync script verifies both sides
   two-way. A constant change without a table change (or vice versa)
   fails the build.
4. Update procedure (single direction, no exceptions): change the constant
   first, then every derived surface in the same commit.

### Invariants & Behavioral Boundaries

- `[INV-MEDIA-01] Code as Single Source of Truth`: `SUPPORTED_AUDIO_EXTENSIONS`,
  `SUPPORTED_AUDIO_MIME_TYPES`, and anchored NFR constants in Rust source are
  the sole authority for declared audio capabilities and numeric operational
  bounds, enforced mechanically by `crates/wavora-media/tests/packaging_sync.rs`,
  `scripts/check-packaging-sync.sh`, and `scripts/check-nfr-sync.sh`.

## Alternatives considered

- **Manual diligence / review checklist.** Status quo that produced both
  incidents. Rejected: it does not fail loudly.
- **Generate the .desktop file from code at build time.** Rejected for
  now: the desktop file carries locale strings and fields with no code
  counterpart (Name[zh_CN], Keywords), so generation would embed a
  template language to avoid maintaining one hand-edited list. A guard
  achieves the invariant without the machinery.
- **Central NFR spreadsheet outside the repo.** Rejected: unbuildable,
  unversioned, invisible to CI.

## Consequences

- Adding a format is a four-step mechanical procedure (constant, mapping,
  desktop line, reference row); forgetting any step fails CI, not users.
- The anchor table intentionally stays small (numbers with real
  operational meaning). Prose reasoning lives in
  `docs/explanation/nonfunctional-design.md` and is not mechanically
  checked — explanation may age, but it cannot silently contradict the
  reference page because the page's numbers are anchored.
- `scripts/check-nfr-sync.sh` reads each value from a required `file|constant` pair.
  The reference row must match the value and path exactly.
  Renaming a constant or moving it between crates requires updating the
  script's anchor list in the same commit.
- The guards run compile-free in a dedicated CI job (`sync-guards`) ahead
  of the Rust build, so drift is caught in seconds, not after an Optics
  build.

## Compliance

This ADR follows the repository [ADR Standards](../dev/standards/adr.md):
durable architectural decision, YAML frontmatter, canonical status, and
mechanical verification.
