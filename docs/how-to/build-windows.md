# Install, build and test Wavora on Windows 11

## Download and run

For **Windows 11 x64**, choose a version on
[GitHub Releases](https://github.com/ming2k/wavora/releases) that lists
Windows packages. Download `SHA256SUMS` from that version together with
**one** of the following files. Replace `X.Y.Z` with the version number
without the tag's leading `v`. The player requires a compatible Direct3D 12
device. Check the [SDK feature table](#choose-the-source-set) for the
differences between release builds and local worktrees.

| File | After verification |
|---|---|
| `Wavora-X.Y.Z-x64-Setup.exe` | Run the installer for the current user. Launch Wavora from the Start menu. |
| `Wavora-X.Y.Z-x64-Portable.zip` | Extract the entire archive and open `Wavora\bin\wavora.exe`. Keep its DLLs, plugins and sidecar assets together. |

Both Windows packages are **unsigned by default**. The SHA-256 check compares your
file to the release manifest. It cannot establish an Authenticode signer.
In PowerShell, open the download directory and enter the exact filename
when prompted. Stop if the check fails.

```powershell
$file = Get-Item -LiteralPath (Read-Host 'Downloaded package filename')
$hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
if ((Get-Content -LiteralPath .\SHA256SUMS) -notcontains "$hash  $($file.Name)") {
    throw 'Package missing from this manifest or SHA-256 mismatch'
} else {
    Write-Host "Verified $($file.Name)"
}
```

The release manifest covers four files, including the
[Linux archives](build-and-run.md#install-a-release-tarball). A standalone
`wavora.exe` cannot load the entire runtime. Both Windows packages contain
the same player and support files. The portable build still uses the
[per-user data directories](../reference/configuration.md#file-locations).

### Software rendering in a VM

Optics 0.0.142 uses hardware by default. If the guest has no compatible
Direct3D 12 adapter, run the following in PowerShell from the directory
containing the extracted `Wavora` folder. For the default installer
location, use `"$env:LOCALAPPDATA\Programs\Wavora\bin\wavora.exe"` instead.

```powershell
$env:OPTICS_GFX_D3D12_WARP = '1'
& '.\Wavora\bin\wavora.exe'
```

This selects Microsoft's software renderer for launches from this shell.
Close the shell when finished. Starting from the Start menu uses the
normal desktop environment.

## Choose the source set

To build from source, use Windows itself. A physical machine and a QEMU
guest use the same scripts. Match the SDKs to the capabilities you need.

The [Windows build script](../../platforms/windows/scripts/build.sh) expects
three source trees. The directory names below match the paths in
[the Cargo override](../../.cargo/optics-local.toml). The parent directory
can be anywhere. Keep Windows build output on a local writable volume.

```text
projects/
├── wavora-local/
└── forma/workspace/
    ├── optics-local/
    └── portico-local/
```

| Source set | Window controls | Visual stage |
|---|---|---|
| Release pins, Portico 0.0.6 and Optics 0.0.142 | Wavora draws the title bar. Portico handles native Win32 hit testing, resize and maximize. | D3D12 interface without Chroma Wave |
| Development build with the unpublished Optics storage kernel | Same controls | Built-in Chroma Wave compiled to DXIL on a compatible D3D12 device |

To reproduce a release, check out the exact SDK commits recorded in
`Cargo.lock`, as in [Windows CI](../../platforms/windows/ci.md).
The directory names are the same for both source sets. Only the
development tree includes `libs/gfx/include/optics/gfx/storage_kernel.h`.
To test that extension, transfer the three matching source trees,
including any edits under test. Transfer source
changes only. Retain the guest's Cargo and Meson outputs between builds.
Use separate checkouts for different source sets so headers, DLLs and Rust
bindings stay in sync. External VFX packs require Linux Vulkan in both cases.

## Prepare the Windows toolchain

Use an **MSYS2 UCRT64** shell. Run the commands below from `wavora-local`.
Install the UCRT64 packages listed in the
[Windows workflow](../../.github/workflows/windows.yml). On a current
MSYS2 installation, run

```bash
pacman -S --needed git rsync mingw-w64-ucrt-x86_64-{gcc,clang,rust,python,meson,ninja,pkgconf,cmake,freetype,harfbuzz,fribidi,opus,gstreamer,gst-plugins-base,gst-plugins-good,gst-plugins-bad,gst-libav}
```

Use Rust 1.92 or later, Python 3.11 or later and GCC with C23 `#embed`.
Follow the workflow's verified tool downloads for Slang, DXC and cargo-nextest.
Put the x64 `dxcompiler.dll` and `dxil.dll` alongside `slangc.exe` and add
the Slang and nextest directories to this shell's `PATH`. Check the active
tools before starting a long build.

```bash
test "$MSYSTEM" = UCRT64
rustc -Vv
command -v gcc clang meson ninja pkg-config python slangc
cargo nextest --version
```

Expect `host: x86_64-pc-windows-gnu`. Use UCRT64 Python for packaging.
If another Rust installation wins on `PATH`, start a fresh UCRT64 shell
and put `/ucrt64/bin` first.

## Build and test

Resolve the path overrides once in a dedicated Windows worktree. This
first command can update `Cargo.lock`. Keep the path-based lockfile local.
Release commits require the Git source entries. Repeat resolution when
the local SDK dependency graph changes.

```bash
config=.cargo/optics-local.toml
cargo --config "$config" metadata --filter-platform x86_64-pc-windows-gnu \
  --format-version 1 >/dev/null
export JOBS=2
bash platforms/windows/scripts/build.sh smoke
```

`smoke` builds both SDKs and `target/debug/wavora.exe`, then checks the
CLI, plugin factories and a silent PCM pipeline. Expect
`Windows playback plugins and PCM pipeline OK`. The script uses `--locked`
and applies `JOBS` to both Ninja and Cargo. Use `build` for a debug rebuild
without the probes or `release` to build and probe the optimized player.
For targeted tests in the same shell, run

```bash
export LIBCLANG_PATH="$(cygpath -m /ucrt64/bin)"
export CC=gcc CXX=g++ CARGO_BUILD_JOBS="$JOBS"
cargo nextest run --config "$config" --locked -p wavora-domain -p wavora-media -p wavora-platform --lib
```

Check the Win32 window behavior against the DLLs you just built.

```bash
bash platforms/windows/scripts/sdk-tests.sh build --window-only
```

For a release build, substitute `build-release` for `build`. Only omit
`--window-only` when testing an Optics worktree with the storage kernel.
See the [SDK checks](../../platforms/windows/sdk-validation.md).

## Open the player

Log in to the Windows desktop. Open **Command Prompt** in the same Wavora
checkout. The [desktop helper](../../platforms/windows/scripts/desktop.cmd)
uses the default `target` directory and `C:\msys64`. Set `WIN_MSYS` if MSYS2 is
installed elsewhere. Select the profile you built so the helper loads the
matching DLLs. For a guest without a D3D12 hardware adapter, use WARP.

```bat
set "WAVORA_PROFILE=debug"
set "OPTICS_GFX_D3D12_WARP=1"
platforms\windows\scripts\desktop.cmd --check
platforms\windows\scripts\desktop.cmd
```

The check runs the audio probe and, with the local Optics API, checks an
offscreen Chroma Wave frame. Look for `Optics D3D12 Chroma Wave frame OK`.
Optics 0.0.142 skips the graphics check. The audio probe is silent.
The second invocation opens the 24-second Coastline FLAC with a TTML
sidecar in the desktop session, saves logs under `target` and uses
`target\desktop-sandbox` for [isolated GUI data](../reference/configuration.md#environment-variables). Check dragging, resize, maximize,
media controls, lyrics and audible playback. Replay Coastline if it has
already ended. A shell reached over SSH can run the probes even
when its windows are invisible on the interactive desktop.

WARP runs Direct3D 12 in software. On physical hardware set
`OPTICS_GFX_D3D12_WARP=0` before both helper commands to test the hardware
path. The desktop helper defaults to WARP. The packaged player uses
hardware by default and needs an explicit `1` for software rendering.
Record which adapter you exercised.

## Create test packages

Install Inno Setup 6 on the build machine. Use `ISCC` for a nonstandard
compiler location. The packager verifies the pinned Simplified Chinese
translation and downloads it on first use unless it is already cached
as `target/ChineseSimplified.isl`. Return to UCRT64 and run

```bash
bash platforms/windows/scripts/build.sh package
bash platforms/windows/scripts/build.sh verify
```

Look in `dist/windows/` for `Wavora-<version>-x64-Portable.zip`,
`Wavora-<version>-x64-Setup.exe` and `SHA256SUMS`. This local manifest only
lists the two Windows packages. The portable archive
and installer share one payload. Extract the entire ZIP before starting
`Wavora\bin\wavora.exe`. Keep `bin`, `lib` and `share` together.

The [package verifier](../../platforms/windows/scripts/package.py) checks
the digests and probes an extracted copy with development paths removed.
When the local storage kernel header is present, packaging also probes
Chroma Wave on WARP. Keep the matching sources alongside the build when
repeating verification.
[Test the extracted window](../../platforms/windows/validation.md#portable-window-check)
on the interactive desktop. Add `-Media` to check the Windows media
session with an isolated silent track.
Use [the clean VM procedure](../../platforms/windows/validation.md) for
install, upgrade from an older version, uninstall and data preservation.
A same-version reinstall only exercises that version. Desktop integration,
physical audio and GPU behavior require separate interactive checks.
See [Windows packaging](../../platforms/windows/README.md) for the
distribution layout and signing options.
