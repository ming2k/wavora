---
id: ADR-0021
title: "Playlist membership in the track menu"
status: proposed
date: 2026-12-28
scope: ui/wavora-ui, app/wavora-app, catalog/wavora-library
superseded_by: null
negative_knowledge: false
---

# 0021. Playlist membership in the track menu

- Status: Proposed
- Date: 2026-12-28

## Context

Replacing the track menu with another popup at the same anchor loses the
parent commands. A separate picker target also requires every view transition
and catalog update to invalidate two copies of the same selection.

## Decision

Keep a single track target through a sequence of playlist edits. Optics owns
placement, pointer timing, keyboard traversal, scrolling and dismissal.
Wavora maps each activated leaf to the playlist ID used to build that frame.
Changing membership keeps the menu open. The player bar retains its independent
picker and shares the app's membership query and edits.

Offer creation even when no playlists exist. Opening the editor ends the menu
session and passes the captured track ID to the editor. Save the name,
description and first entry in one catalog transaction. Preserve the source
view and its selected playlist. The existing playlist editor handles custom
covers separately. This keeps filesystem writes outside catalog transactions.

## Alternatives and consequences

Two independent popups would require coordinating dismissal and restoring
focus across them. A custom pointer timer in Wavora would duplicate toolkit
input handling. Using the shared menu requires a matching Optics C library
and Rust binding. Release builds must advance the Optics pin together with
the new menu API.

Membership is track-wide. The separate move and remove row commands continue
to address individual occurrences under [ADR-0012](0012-playlist-automation.md).

## Verification

Exercise the context menu with the headless UI and verify the selected
track, multiple toggles, creation handoff and dismissal. Verify that failed
creation leaves the catalog unchanged and successful creation preserves the
previous selection.
