# Architectural Decision Records

This directory records the durable architectural decisions, structural
red-lines, and negative knowledge of the Wavora project. Architectural decision
authoring and lifecycle management follow the
[ADR Standards](../dev/standards/adr.md).

---

## Architectural Ledger

| ID | Title | Status | Scope | Decision Summary & Primary Invariant | Date |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **[0001](0001-code-as-single-source-of-truth.md)** | Code as the Single Source of Truth for Declared Capabilities | Accepted | media/wavora-media, packaging/desktop, docs/reference | Enforce code constants as authoritative truth for audio formats, MIME types, and NFR anchors; verify agreement via automated packaging and NFR sync guards `[INV-MEDIA-01]` | 2026-08-26 |
| **[0002](0002-event-driven-indexing-and-drift-elimination.md)** | Event-Driven Reactive Indexing and Comprehensive Drift Elimination | Accepted | catalog/wavora-library, media/wavora-media, scanner/events | Reactive `notify` filesystem watcher, epoch-based atomic reconciliation, acoustic Chromaprint identity recovery across moves, and tombstoned missing records | 2026-08-27 |
| **[0003](0003-persistent-content-addressed-artwork-cache.md)** | Persistent Content-Addressed Artwork Thumbnail Cache | Accepted | ui/wavora-ui, media/wavora-media, catalog/wavora-library, storage/cache | SQLite BLOB persistent thumbnail cache (`artworks` / `track_artworks`), BLAKE3 album-level content deduplication, and concurrent WAL `CatalogReader` retrieval | 2026-08-28 |
| **[0004](0004-docgov-decoupling-and-documentation-topology-modernization.md)** | DocGov Decoupling, Invariant Realism, and Documentation Topology Modernization | Accepted | architecture/governance, docs/dev, docs/tutorials | Retire nested `docs/dev/documentation/` meta-framework for flat `docs/dev/standards/`, establish four-quadrant Diátaxis with tutorials, and enforce strict public/internal firewalls | 2026-10-17 |
| **[0005](0005-optics-presentation-adoption-contract.md)** | Optics Presentation Adoption: Pin Discipline, Damage Sets, and Transient Ownership | Accepted | ui/wavora-ui, app/wavora-app, presentation/optics | Single immutable Optics release tag reproduced across 9 `Cargo.lock` packages (`tests/optics_pin.rs`), startup linked-library floor (`MINIMUM_LINKED_OPTICS`), record-only host canvas with localized damage sets, `DevtoolsMode` policy, and materialized transient popup ownership | 2026-11-14 |
| **[0006](0006-catalog-commit-boundaries.md)** | Catalog Commit Boundaries: Scan Scope Sets, Batched Observations, and Bounded Reconciliation Cost | Accepted | catalog/wavora-library, media/wavora-media, app/wavora-app, scanner/events | Canonical `ScanScope` sets committed once per user intent and batched `LibraryPage` commits in `App::tick` so per-frame reconciliation cost stays constant `[INV-ARCH-05, INV-ARCH-06]` | 2026-11-06 |
| **[0007](0007-presentation-follows-visible-change.md)** | Presentation Follows Visible Change, Not Transport State | Accepted | app/wavora-app, ui/wavora-ui, presentation/optics | Quantized transport presents and 30 fps Visual Stage gating via `FrameSignals::decision()` so active playback never forces unconditional per-vblank repaints `[INV-ARCH-07]` | 2026-11-06 |
