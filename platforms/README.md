# Desktop integration

Start with the [Linux build](../docs/how-to/build-and-run.md) or the
[Windows 11 build](../docs/how-to/build-windows.md). The files here describe
how an OS installs, identifies and launches Wavora.

The [Release workflow](../docs/dev/guides/workflow.md#release-workflow)
combines Linux x86_64 and aarch64 tarballs with Windows 11 x64 and ARM64
installers and portable ZIPs. All six packages come from one
commit and share a single `SHA256SUMS` file. Linux also keeps individual
`.sha256` files. Windows packages are unsigned by default.

| Responsibility | Location |
|---|---|
| Linux crate (MPRIS, PipeWire audio, Vulkan VFX), desktop entry, AppStream, icons | [linux](linux/README.md) |
| Windows crate (bootstrap, SMTC, activation, WASAPI audio, DXIL VFX), PE resources, Inno Setup, probes | [windows](windows/README.md) |
| Shared brand, fonts, shaders and screenshots | [assets](../assets) |
| Stateless OS primitives (`fs`, `uri`, `thread`) | [wavora-os](../crates/wavora-os) |
| Pure platform host contracts and `NoopHost` | [wavora-platform](../crates/wavora-platform) |
| App library, persistence and playback commands | [wavora-app](../crates/wavora-app) |
| Media engine and `AudioOutputDriver` port | [wavora-media](../crates/wavora-media) |
| Caption controls and OS-agnostic application UI | [wavora-ui](../crates/wavora-ui) |
| VFX pack orchestrator and `VfxGpuBackend` port | [wavora-visuals](../crates/wavora-visuals) |

Portico owns window creation and OS input behavior. Optics owns device
selection, rendering and GPU compute. Neither SDK depends on Wavora's
installer, theme, identifier or file associations. The virtual machine
provides a Windows host for these same project commands.

When adding a platform, place both its distribution files and its autonomous
`wavora-platform-<os>` crate here (`platforms/<os>/crates/wavora-platform-<os>`),
implementing the contracts in `wavora-platform`, `wavora-media`, and
`wavora-visuals`, then wire it in `src/platform.rs` and root `Cargo.toml`. Share
the application version from Cargo, the application ID `com.hihusky.wavora` and
the media extension list. Verify on the target OS before updating availability
claims. See [ADR-0024](../docs/adr/0024-desktop-platform-integration.md) and
[ADR-0025](../docs/adr/0025-platform-isolation-and-dip-boundaries.md).
