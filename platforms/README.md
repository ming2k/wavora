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
| Desktop entry, AppStream, icon exports | [linux](linux/README.md) |
| PE resources, runtime layout, Inno Setup and distribution probes | [windows](windows/README.md) |
| Shared brand, fonts and screenshots | [assets](../assets) |
| App library, persistence and playback commands | [wavora-app](../crates/wavora-app) |
| File URIs and audio output selection | [wavora-media](../crates/wavora-media) |
| Linux MPRIS, Windows SMTC and desktop actions | [wavora-platform](../crates/wavora-platform) |
| Caption controls and application layout | [wavora-ui](../crates/wavora-ui) |
| Visual effects and shader selection | [wavora-visuals](../crates/wavora-visuals) |

Portico owns window creation and OS input behavior. Optics owns device
selection, rendering and GPU compute. Neither SDK depends on Wavora's
installer, theme, identifier or file associations. The virtual machine
provides a Windows host for these same project commands.

When adding a platform, put its distribution files here and keep runtime
code in the crate responsible for each feature. Share the application
version from Cargo, the application ID `com.hihusky.wavora` and the media
extension list. Verify on the target OS before updating availability claims.
See the [desktop integration decision](../docs/adr/0024-desktop-platform-integration.md).
