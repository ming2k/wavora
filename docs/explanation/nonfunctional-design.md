# Non-Functional Design

This page explains why Wavora's non-functional requirements look the way they
do — the reasoning, the trade-offs, and the failure modes each one guards
against. For exact anchored values and verification commands, see the
[Non-Functional Reference](../reference/nonfunctional.md); this page never
states operational numbers that the reference page does not anchor.

## Why the Stage Runs at 30 fps, Not the Display Rate

The Visual Stage is the only surface that redraws continuously while audio
plays. Measured on the reference machine, letting it run at 60 Hz kept the
render engine 93–99% busy on a shared iGPU, causing the 120 Hz desktop cursor
to stutter visibly. Capping the stage at 30 fps (`VISUAL_STAGE_MIN_INTERVAL`)
halves GPU pressure while remaining smooth for ambient music visuals. Outside
the stage, presentation follows visible change rather than transport state
([ADR-0007](../adr/0007-presentation-follows-visible-change.md)).

Performance numbers in Wavora are constants with recorded motivation, not
folklore. Changing an anchored constant requires updating both code and
`docs/reference/nonfunctional.md` in the same commit, enforced mechanically by
`scripts/check-nfr-sync.sh`.

## Why the Format List Lives in Code and Nothing Else

Wavora once shipped a desktop entry claiming `audio/opus` while Symphonia 0.5.x
had no Opus decoder — promising file managers a capability the app could not
deliver. The architectural response is structural: `SUPPORTED_AUDIO_EXTENSIONS`
and `SUPPORTED_AUDIO_MIME_TYPES` in `wavora-media` are the single source of
truth, guarded by `packaging_sync` tests and compile-free shell checks
([ADR-0001](../adr/0001-code-as-single-source-of-truth.md)). Adding or
removing a format without updating every derived surface fails CI immediately.

## Why the Scanner Hashes 30 Seconds, Not the Whole File

The PCM signature exists to reconnect moved or renamed files to their durable
`TrackId`, not to hash full albums. The fuzzy matcher requires at least
`MIN_FUZZY_MATCH_SECONDS` (20.0 s) at 0.8 coverage; 30 seconds
(`SIGNATURE_SECONDS`) leaves headroom while cutting cold-scan decode and FFT
work by 3× compared to the earlier 90-second window. Scan workers also drop to
background CPU and I/O priority (`nice(10)` + `IOPRIO_CLASS_IDLE`) so cold
scans stay polite to foreground work.

## Why Persistence Is SQLite with WAL

The catalog is the durability boundary: identities, playlists, playback
history, and content-addressed artwork thumbnails must survive crashes without
per-write fsync stalls. SQLite WAL mode with `synchronous = NORMAL` lets UI
readers (`CatalogReader`) fetch artwork concurrently without blocking writer
transactions, while `PRAGMA user_version` prevents schema mismatches.

## Why Zero Network Is a Requirement, Not a Preference

Local-first is Wavora's core promise. Adding even one HTTP client to the
dependency tree turns "local-first" into "local until update". Keeping zero
network crates in `cargo tree --workspace -e normal` guarantees by construction
that no telemetry, artwork fetch, or update check ever leaves the machine.

## Why `unsafe_code = "deny"` Everywhere

All 9 workspace crates deny `unsafe_code` at the workspace lint level. The
only permitted `#[allow(unsafe_code)]` sites (12 across the workspace) are
Optics FFI edges and the Unix thread-priority syscall in `wavora-media`, each
requiring a `SAFETY:` justification. Any new `unsafe` block is therefore an
explicit review event.

## Why Reference Numbers and Prose Reasoning Stay Separate

Prose explanations drift silently when they duplicate magic numbers. Wavora
separates lookup facts from design rationale: the
[Non-Functional Reference](../reference/nonfunctional.md) holds the
machine-checked Constant Anchors table, while this page explains *why* those
choices exist without contradicting the reference.
