# Postmortem: Desktop integration claimed Opus support the decoder stack does not have

- Number: 0001
- Date discovered: 2026-08-26
- Severity: user-facing capability over-claim, no data loss
- Type: latent risk (documentation/packaging drift)
- Resolution: ADR-0001 + sync guards (structural fix)

## Summary

`packaging/io.github.ming2k.Wavora.desktop` registered `audio/opus` in its
`MimeType=` line. `wavora_media::is_supported_audio` rejects `.opus`
files, and the decode stack (symphonia 0.5.x, all features via rodio's
`symphonia-all`) contains no Opus decoder. Every desktop environment
honoring the registration offered "Open with Wavora" for `.opus` files,
and every such open failed.

A second, same-shaped drift surfaced during the same audit:
`docs/reference/track-identity.md` stated the scanner hashes "the first 90
seconds" of PCM after the code had moved to `SIGNATURE_SECONDS = 30`.

## Impact

- Users could be offered an "Open with Wavora" action that always fails.
- The track-identity doc over-stated matching robustness and misdirected
  anyone reasoning about scan cost or matching windows.

## Root cause

The same fact was recorded in multiple places — code constant, packaging
file, reference prose — with no mechanical link between them. Nothing
failed when they diverged. Human review was the only alignment mechanism.

## What worked

- The audit compared *declared* capability against *implemented*
  capability rather than reviewing each surface alone; the mismatch was
  found in minutes.
- The codebase already had the right shape: one constant defines the
  format list; only the derived surfaces lacked guards.

## Action items

All completed in the same change set:

1. Remove `audio/opus` from the desktop registration. (done)
2. Promote the format constants to a public, documented API with the MIME
   mapping beside them. (done: `SUPPORTED_AUDIO_EXTENSIONS`,
   `SUPPORTED_AUDIO_MIME_TYPES`, `mime_types_for_extension`)
3. Add mechanical guards: `packaging_sync` integration tests,
   compile-free sync scripts, CI `sync-guards` job, pre-commit hook.
   (done)
4. Record the decision and procedure as ADR-0001. (done)
5. Fix the 90s-vs-30s signature doc drift. (done)

## Lessons

- Every capability claim needs exactly one authoritative definition; all
  other mentions are caches, and caches need invalidation — here, a
  failing check.
- Prose docs about numeric behavior drift silently; anchor the numbers in
  a table a script can read.
