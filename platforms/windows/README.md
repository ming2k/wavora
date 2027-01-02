# Windows 11 x64 and ARM64

Use [Build and test on Windows](../../docs/how-to/build-windows.md) to prepare
a native UCRT64 or CLANGARM64 shell and matching SDK worktrees. Run commands from the
Wavora repository root. The installer belongs to the application. Portico
and Optics deliver the window and graphics libraries.

| Command | Result |
|---|---|
| `bash platforms/windows/scripts/build.sh smoke` | Debug build and silent playback check |
| `bash platforms/windows/scripts/build.sh release` | GUI executable in `target/release` and runtime checks with the SDKs present |
| `bash platforms/windows/scripts/sdk-tests.sh build-release` | [D3D12 storage and Win32 geometry checks](sdk-validation.md) with the release DLLs |
| `bash platforms/windows/scripts/build.sh package` | Release build, ZIP, per-user Inno installer and SHA-256 manifest in `dist/windows` |
| `bash platforms/windows/scripts/build.sh verify` | Check the manifest, extract a new copy and run the packaged probes |

## Distribution contract

For tag `vX.Y.Z`, the [Release workflow](../../docs/dev/guides/workflow.md#release-workflow)
includes `Wavora-X.Y.Z-<arch>-Setup.exe` and `Wavora-X.Y.Z-<arch>-Portable.zip`
for both `x64` and `arm64` alongside the Linux tarballs. The manifest covers six
packages. Keep the two-file `SHA256SUMS` produced by the Windows packager
in `dist/windows` for local verification.

Distribute the entire portable ZIP or the setup program. The standalone
Cargo output depends on the developer's DLLs. Both packages use the same
staged tree.

* `bin/wavora.exe` carries the icon, version and PerMonitorV2 manifest.
  Its directory holds the SDKs, MSYS2 runtime dependencies and GStreamer
  plugin scanner so a desktop launch needs no MSYS2 environment.
* `lib/gstreamer-1.0` contains the explicit playback plugin list. Windows
  startup selects these plugins and scanner for this process. No global
  GStreamer installation is required.
* `share` holds the fonts, license texts and a dependency inventory.
  [package.py](scripts/package.py) resolves PE imports, checks ownership
  against the local package database and rejects MSYS runtime dependencies.
  Review the inventory, license obligations and provenance before publication.

[Inno Setup](installer/setup.iss) installs into the current user's
`%LOCALAPPDATA%\Programs\Wavora` by default. It registers Start menu and
Open With entries and Explorer play and enqueue commands for supported audio
files and folders. It offers an optional desktop shortcut and preserves the
user's default player. The stable AppId enables in-place upgrades. The
uninstaller leaves the user's library and preferences outside the app tree.

The packager uses Inno Setup 6 and verifies the Simplified Chinese messages
against a pinned digest. Set `ISCC` to the native compiler path if discovery
fails. The optional `WAVORA_SIGN_TOOL` is the path to a trusted executable
that accepts one native filename, signs and timestamps it in place, and
returns nonzero on failure. The packager calls it for Wavora and passes it
to Inno for the installer and uninstaller. Keep signing credentials outside
the checkout. Local, [CI](ci.md) and GitHub Release packages
are unsigned by default.

## Evidence to collect

1. Run `verify`. The verifier starts the app from outside the payload with
   only System32 on PATH and a fresh GStreamer registry. It checks the
   version and a silent PCM pipeline. It dispatches the built-in
   Chroma Wave shader on D3D12 WARP and
   checks the frame for varying colors and opaque alpha.
2. On the interactive desktop, use PowerShell to test the extracted ZIP.
   The [window probe](scripts/verify-window.ps1) creates an isolated library
   and closes only its own process. It checks the title inset, resize, drag
   and maximize hit regions, then maximizes, restores and closes.
   Portico supplies the caption hit regions. Append `-Warp` to force software
   rendering. Without that switch the probe uses Wavora's default policy.
   Append `-Media` to also check an isolated silent track and SMTC
   pause/resume in Windows PowerShell 5.1. The probe saves a frame of
   the app as `window.ppm` in its sandbox.

   ```powershell
   .\platforms\windows\scripts\verify-window.ps1 -Exe .\Wavora\bin\wavora.exe
   ```

3. Use the [clean guest procedure](validation.md) for setup, upgrade,
   uninstall, audio, media keys and hardware acceptance. Verify any
   expected Authenticode signatures separately. A checksum only detects
   differences relative to its manifest.

## Graphics requirements

Portico 0.0.9 provides native hit testing for Wavora's title bar.
Optics 0.0.144 provides Direct3D 12 rendering and the storage kernel
required by Chroma Wave. The Windows build compiles the built-in effect
to DXIL and embeds it in the player. Each update reads back a 512 × 288
image. External packs require the Linux Vulkan backend.

Wavora defaults to `OPTICS_GFX_D3D12_WARP=auto`. It tries hardware first,
then WARP when no compatible adapter is available. Use `0` for hardware
only or `1` for software only. The package check forces WARP. The
installation check exercises the default adapter policy. Check both the
Settings preview and the lyrics stage on a physical desktop before
drawing conclusions about performance.
