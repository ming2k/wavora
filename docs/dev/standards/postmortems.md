# Incident Postmortem Standards

This document establishes the blameless postmortem standard, timeline
reconstruction methodology, and systemic defense analysis for incidents in
Wavora.

In a local-first desktop music player, high-severity incidents include
**capability over-claims, silent catalog drift, data corruption, playback
deadlocks, and GPU/presentation regressions**. The structure below applies to
all of them.

---

## 1. Blameless Culture & Intent

Incidents are opportunities to identify systemic fragility, missing automation,
and testing gaps.

- **Strictly Blameless**: Postmortems must NEVER assign personal blame or
  attribute root causes to "human error" or "developer negligence".
- **Focus on Systemic Safeguards**: The central question is always: *Why did
  the type system, the test suite, or the build pipeline allow an unsafe or
  drifted state to ship?*

---

## 2. Postmortem Structure

Every postmortem recorded under `docs/dev/postmortems/NNNN-slug.md` follows
this structure:

1. **Metadata Header**: Number, Date discovered, Severity, Type, Resolution
   (citing the governing ADR or guard).
2. **Summary & Impact**: What users or integrators experienced, whether library
   data or playback integrity was affected, and any related drift surfaced in
   the same audit.
3. **Root Cause**: Detailed technical analysis of the missing single source of
   truth, state-machine flaw, or detection gap.
4. **What Worked**: Existing structure, diagnostics, or tests that accelerated
   discovery or containment.
5. **Action Items & Defense-in-Depth**:
   - Preventative actions (promote a single source of truth, add a type-level
     invariant, tighten a boundary).
   - Detection actions (add a regression test, add a compile-free sync guard in
     CI and `.githooks/pre-commit`).
   - Record completion status and concrete verification artifacts for each item.
6. **Lessons**: Durable engineering takeaways that feed back into ADRs or
   standards.
