# Install, build and test Wavora on Windows 11

## Download and run

For **Windows 11 x64 or ARM64**, choose a version on
[GitHub Releases](https://github.com/ming2k/wavora/releases) that lists
packages for your CPU. For ARM64, replace `x64` in filenames with `arm64`.
Download `SHA256SUMS` from that version together with
**one** of the following files. Replace `X.Y.Z` with the version number
without the tag's leading `v`. The player needs a compatible Direct3D 12
device. See the [version comparison](#choose-the-source-set) for
differences in graphics support.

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

The release manifest covers all packages, including the
[Linux archives](build-and-run.md#install-a-release-tarball). A standalone
`wavora.exe` cannot load the entire runtime. Both Windows packages contain
the same player and support files. The portable build still uses the
[per-user data directories](../reference/configuration.md#file-locations).

With Optics 0.0.144, play a song and open **Settings → VFX** to see
Chroma Wave. Adjust **Audio Response** or **Glow**, then open the lyrics
stage to see the same effect. The shader ships in the player. Neither
package requires the developer toolchain. External effects require Linux.

### Play files from Explorer

After installing this build, right-click supported audio files or a folder.
On Windows 11, look under **Show more options**. **Play with Wavora**
replaces the current queue and starts playback. **Add to Wavora queue**
appends without interrupting playback. Folder selections include nested
audio files and leave the list of watched folders unchanged.

Windows forwards launches to the player using the same local profile.
The portable ZIP leaves Explorer unchanged. Both packages accept multiple
paths from PowerShell, for example when run from the application directory.

```powershell
.\bin\wavora.exe --play "D:\Music\Track 01.flac" "D:\Music\Track 02.flac"
.\bin\wavora.exe --enqueue "D:\Music\Next album"
```

During installer validation, try two files with spaces and non-ASCII names
while a track is playing. Check that enqueue keeps the playhead moving,
both tracks appear once in the same window and uninstall removes both verbs.

### Software rendering in a VM

Try launching normally first. With Optics 0.0.144, Wavora selects
`auto` by default. It tries Direct3D 12 hardware, then the WARP software
renderer if no compatible adapter is found. Device errors such as failed
allocations can still stop startup.

To force WARP, open PowerShell in the directory containing the extracted
`Wavora` folder. For a default installation, replace the executable path
in the second command with `"$env:LOCALAPPDATA\Programs\Wavora\bin\wavora.exe"`.

```powershell
$env:OPTICS_GFX_D3D12_WARP = '1'
& '.\Wavora\bin\wavora.exe'
```

The setting affects launches from this shell. Use `0` to require hardware
or `auto` to test the default behavior. Close the shell when finished.
Starting from the Start menu uses the normal desktop environment.

## Choose the source set

To build from source, use Windows itself. A physical machine and a QEMU
guest use the same scripts. Match the SDKs to the capabilities you need.

The [Windows build script](../../platforms/windows/scripts/build.sh) expects
three source trees. The directory names below match the paths in
[the shared SDK configuration](../../.cargo/local.toml.example). The parent directory
can be anywhere. Keep Windows build output on a local writable volume.

```text
projects/
├── wavora-local/
└── forma/workspace/
    ├── optics-local/
    └── portico-local/
```

| Source set | Direct3D 12 adapter selection | Built-in Chroma Wave |
|---|---|---|
| Wavora 0.0.32, Portico 0.0.6 and Optics 0.0.142 | Hardware by default. Set `OPTICS_GFX_D3D12_WARP=1` for software rendering. | Unavailable |
| Wavora 0.0.33, Portico 0.0.7 and Optics 0.0.143 | Hardware first with automatic WARP fallback | Settings preview and lyrics stage |
| Wavora 0.0.38, Portico 0.0.9 and Optics 0.0.144 | Hardware first with automatic WARP fallback | Settings preview and lyrics stage, including the ARM64 WARP shader fix |

All three versions use Wavora's title bar with native Win32 hit testing.
To reproduce a release, check out the exact SDK commits recorded in
`Cargo.lock`, as in [Windows CI](../../platforms/windows/ci.md).
When syncing a Linux checkout into a guest, map the host Optics source
directory (for example `../forma/main/optics`) to the guest's
`../forma/workspace/optics-local`. Keep the tracked Cargo template
unchanged. Leave the host's `.cargo/config.toml` and build outputs behind.
Sync source changes only, retaining the guest's own Cargo and Meson
outputs. Use separate checkouts for different source sets so headers,
DLLs and Rust bindings stay in sync.

## Prepare the Windows toolchain

Use **MSYS2 UCRT64** on x64 and **CLANGARM64** on ARM64. Run the commands below from `wavora-local`.
Install the native packages listed in the
[Windows workflow](../../.github/workflows/windows.yml). On a current
MSYS2 installation, run

```bash
source platforms/windows/scripts/toolchain.sh
compiler=gcc
if [[ $MSYSTEM == CLANGARM64 ]]; then compiler=llvm; fi
pacman -S --needed git rsync "$MINGW_PACKAGE_PREFIX"-{"$compiler",clang,binutils,rust,python,meson,ninja,pkgconf,cmake,freetype,harfbuzz,fribidi,opus,gstreamer,gst-plugins-base,gst-plugins-good,gst-plugins-bad,gst-libav}
```

Use Rust 1.92 or later, Python 3.11 or later and a C compiler with C23 `#embed`.
Follow the workflow's verified tool downloads for Slang, DXC and cargo-nextest.
Put the x64 `dxcompiler.dll` and `dxil.dll` alongside `slangc.exe` and add
the Slang and nextest directories to this shell's `PATH`. Check the active
tools before starting a long build.

```bash
source platforms/windows/scripts/toolchain.sh
rustc -Vv
command -v "$CC" clang meson ninja pkg-config python slangc
cargo nextest --version
```

Expect `x86_64-pc-windows-gnu` on x64 or `aarch64-pc-windows-gnullvm` on ARM64.
Keep `$MINGW_PREFIX/bin` first on `PATH` for Rust and Python.

## Build and test

Resolve the path overrides once in a dedicated Windows worktree. This
first command can update `Cargo.lock`. Keep the path-based lockfile local.
Release commits require the Git source entries. Repeat resolution when
the local SDK dependency graph changes.

```bash
config=.cargo/local.toml.example
cargo --config "$config" metadata --filter-platform "$WAVORA_RUST_HOST" \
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
source platforms/windows/scripts/toolchain.sh
export CARGO_BUILD_JOBS="$JOBS"
cargo nextest run --config "$config" --locked -p wavora-domain -p wavora-os -p wavora-media -p wavora-platform -p wavora-platform-windows --lib
```

Check the Win32 window and D3D12 storage kernel against the DLLs you just built.

```bash
bash platforms/windows/scripts/sdk-tests.sh build
```

For a release build, substitute `build-release` for `build`. Expect
`Both SDK checks passed.` See the [SDK checks](../../platforms/windows/sdk-validation.md).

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

The check runs the silent audio probe and validates one offscreen Chroma
Wave frame. Look for `Optics D3D12 Chroma Wave frame OK`.
The second invocation opens the 24-second Coastline FLAC with a TTML
sidecar in the desktop session, saves logs under `target` and uses
`target\desktop-sandbox` for [isolated GUI data](../reference/configuration.md#environment-variables). Check dragging, resize, maximize,
media controls, lyrics and audible playback. Replay Coastline if it has
already ended. A shell reached over SSH can run the probes even
when its windows are invisible on the interactive desktop.

WARP runs Direct3D 12 in software. On physical hardware set
`OPTICS_GFX_D3D12_WARP=0` before both helper commands to test the hardware
path. The desktop helper defaults to WARP. Set the variable to `auto`
to reproduce the packaged player's default adapter selection.
Record which adapter you exercised.

## Create test packages

Install Inno Setup 6 on the build machine. Use `ISCC` for a nonstandard
compiler location. The packager verifies the pinned Simplified Chinese
translation and downloads it on first use unless it is already cached
as `target/ChineseSimplified.isl`. Return to the MSYS2 shell and run

```bash
bash platforms/windows/scripts/build.sh package
bash platforms/windows/scripts/build.sh verify
```

Look in `dist/windows/` for `Wavora-<version>-<arch>-Portable.zip`,
`Wavora-<version>-<arch>-Setup.exe` and `SHA256SUMS`. This local manifest only
lists the two Windows packages. The portable archive
and installer share one payload. Extract the entire ZIP before starting
`Wavora\bin\wavora.exe`. Keep `bin`, `lib` and `share` together.

The [package verifier](../../platforms/windows/scripts/package.py) checks
the digests and probes an extracted copy with development paths removed.
It runs `--check-graphics` on WARP. The [installation check](../../platforms/windows/validation.md#automated-installation-checks)
exercises the packaged player's default adapter selection separately.
[Test the extracted window](../../platforms/windows/validation.md#portable-window-check)
on the interactive desktop. Add `-Media` to check the Windows media
session with an isolated silent track.
Use [the clean VM procedure](../../platforms/windows/validation.md) for
install, upgrade from an older version, uninstall and data preservation.
A same-version reinstall only exercises that version. Desktop integration,
physical audio and GPU behavior require separate interactive checks.
See [Windows packaging](../../platforms/windows/README.md) for the
distribution layout and signing options.
