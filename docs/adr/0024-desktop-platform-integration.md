---
id: ADR-0024
title: "Desktop platform integration and Windows distribution"
status: draft
date: 2027-01-01
scope: wavora-platform, wavora-ui, wavora-media, wavora-visuals, platforms
superseded_by: null
negative_knowledge: true
---

# 0024. Desktop platform integration and Windows distribution

- Status: Draft
- Date: 2027-01-01
- Deciders: Wavora maintainers, pending review
- Extended by: [ADR-0025](0025-platform-isolation-and-dip-boundaries.md), [ADR-0026](0026-portico-boundary-hygiene.md)

## Context and Problem Statement

The Windows release brings a second desktop session, output stack, window
backend and distribution format to a player with an existing Linux release.
Changes to either SDK can affect the native capabilities of a build. A working CLI in a development shell can depend on
DLLs missing from the installer. An offscreen frame gives no evidence about
caption hit testing on the desktop.

## Decision Drivers

- Keep one application state machine for the queue and transport.
- Keep window and device primitives reusable across products.
- Make it possible to build Wavora in a guest, on hardware or in CI without
  coupling the application to a particular VM manager.
- Identify the exact source set, graphics backend and test coverage of a
  candidate before treating it as ready for distribution.

## Decision Outcome

Each component owns the following part of desktop integration.

| Owner | Responsibility |
|---|---|
| `wavora-app` | Queue, playback state and selection epochs shared by all command sources |
| `wavora-platform` | Linux MPRIS, Windows SMTC, application identity and native directory opening |
| `wavora-ui` | GUI session lifetime, command dispatch, window button layout and drag regions |
| `wavora-media` | File URIs, decoding, GStreamer output selection and endpoint recovery |
| `wavora-visuals` | Chroma Wave source, shader compilation, image updates and external pack policy |
| Portico | Window creation, native input, caption hit testing, DPI and system theme |
| Optics | Graphics device, presentation and compute dispatch |
| [Wavora platform files](../../platforms/README.md) | Desktop entries, app resources, runtime payloads, installers and validation scripts |

The GUI owns the desktop session. Linux keeps the
[MPRIS behavior](0019-mpris.md). Windows binds SMTC to the active application
window and sends bounded commands back to the UI thread. A delayed seek
carries the selection epoch so it cannot move a newly selected track.
Playback continues to follow the [queue and clock model](0017-playback-pipeline.md).

Portico supplies native hit testing for the title bar drawn by Wavora.
The Windows build requires the Optics storage kernel API. Wavora
compiles its built-in Chroma Wave shader to DXIL at build time. Optics
runs it on the selected Direct3D 12 device. Wavora requests automatic
WARP fallback when no compatible hardware adapter is found and preserves
an explicit user choice. Linux retains the
[external pack interface](0016-unified-vfx-packs-and-internal-multipass-pipeline.md).
The Windows storage kernel cannot represent that interface.

Windows packaging stages one payload for both the ZIP and the Inno Setup
installer. Wavora owns the per-user install identity, Open With associations
and runtime plugin list. The VM manager owns guest provisioning, source
transfer and disk lifetime.

## Consequences

The same project scripts work with different Windows hosts. The two
distribution formats exercise the same executable and DLLs. Native SDK
changes still require coordinated worktrees until the corresponding
public pins are updated. The Windows kernel reads back a fixed
512 × 288 frame and uploads it to a canvas image. Its transfer cost and
visual quality need evaluation on physical displays.

## Rejected Alternatives & Negative Knowledge

- Putting the installer in Portico would centralize Windows tooling, but
  it would also couple a window library to Wavora's file types, GStreamer
  plugins, product identity and upgrade policy.
- Sending commands directly to the decoder would reduce message passing
  while bypassing queue ownership, stale seek checks and history updates.
- Treating D3D12 availability as proof of external pack support would
  hide the difference between a single storage buffer and the Vulkan
  bindless images and buffers used by packs.

## Verification

Use the [private bus test](0019-mpris.md#verification) on Linux. On Windows,
run the [native build and probes](../how-to/build-windows.md), the
[SDK tests](../../platforms/windows/sdk-validation.md) on local worktrees,
then the [clean install and desktop checks](../../platforms/windows/validation.md).
Record the SDK revisions, local edits and device used. A successful
WARP test covers software rendering. Separate evidence is required for
physical GPU drivers, audio output, media keys and upgrades.
