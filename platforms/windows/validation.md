# Windows release validation

Use a fresh Windows 11 VM overlay matching the package and a standard test account.
For ARM64, substitute `arm64` for `x64` in the package names below. Keep the
base image and the development disk detached from writes. Leave MSYS2, Rust
and the SDKs off this image. Transfer the release artifacts, the verification
script and the sample files separately. Check the packages against their
matching manifest before executing either binary. The
[download check](../../docs/how-to/build-windows.md#download-and-run)
works with the six-package release manifest and the two-package Windows
manifest. Verify the scripts and samples separately. Both Windows packages
are unsigned by default. If testing a signed build, check the Authenticode
signer and status as well.

## Portable window check

Extract the portable ZIP on a Windows desktop. Run the following
from the project root, pointing to the extracted executable. The probe
uses a fresh test data directory, logs errors there and closes its own
window. It checks the app-drawn frame and native Win32 hit regions
provided by Portico.

```powershell
.\platforms\windows\scripts\verify-window.ps1 -Exe .\Wavora\bin\wavora.exe
```

Run once with the default adapter policy, then repeat with `-Warp`
to force software rendering. In a VM without compatible Direct3D 12
hardware, the default policy should try WARP automatically. A successful
run in that environment exercises software rendering.

The probe checks hit testing and sends three pairs of
maximize and restore clicks directly to the new window. It leaves the mouse
pointer alone. The maximized **client** must fill the monitor work area.
The restored window must return to its original position and size, with a
working caption button after every transition. Repeat on a small desktop
where the requested startup size exceeds the work area.

The probe verifies that each transition presents a frame matching the
client size. It checks the initial frame for nonuniform RGB data and saves
`window.ppm` in the printed sandbox. Check animations, shell flyouts,
title bar double-clicks, Win+Up/Down and mixed-DPI monitor moves manually.

To exercise media controls, use Windows PowerShell 5.1 in a session with
an audio endpoint. Keep [the media helper](scripts/verify-media.ps1)
beside the window script. The helper creates a minute of silent PCM in
the sandbox and gives it a unique name with spaces, Chinese characters
and a percent sign. It requires both the Wavora application ID and an
exact title match before asking that session to pause and resume. A
successful run reports Playing, Paused, Playing in order.

```powershell
.\platforms\windows\scripts\verify-window.ps1 -Exe .\Wavora\bin\wavora.exe -Media
```

## Automated installation checks

Start 64-bit Windows PowerShell in the directory containing the artifacts.
Replace `X.Y.Z` below with the version under test. The installation
script requires the matching portable ZIP and installer.

```powershell
$release = @{
    Installer = '.\Wavora-X.Y.Z-x64-Setup.exe'
    Portable = '.\Wavora-X.Y.Z-x64-Portable.zip'
    Version = 'X.Y.Z'
}
.\verify-install.ps1 @release -DisposableVM
```

The [verification script](scripts/verify-install.ps1) requires explicit
opt-in and refuses an existing Wavora registration or running player.
Inno Setup writes current-user registry entries even when the application
is installed under a temporary directory. Use a disposable VM for this
reason. Close any unrelated programs before testing.

The script checks the portable distribution before installation. It removes
inherited development and GStreamer paths from each child process, uses a
fresh plugin cache and starts the program from outside its installation
directory. It checks the exact version and exercises a silent PCM pipeline.
For the current build, `--check-graphics` also validates one offscreen
Chroma Wave frame with the default adapter selection. Check the log for
`Optics D3D12 Chroma Wave frame OK`. The installation sequence includes
a per-user installation, a same-version reinstall and an
uninstall. It checks the registered version, install location, Open With
command and advertised audio extensions. A sentinel in the isolated data
directory must survive. A reinstall alone cannot verify version upgrades.

On a second fresh overlay, supply an older installer such as Wavora
0.0.32. The earlier build must support the runtime check and file
registrations. The script skips the graphics check for that installer,
then runs it on the upgraded player. Substitute the earlier version for
`A.B.C`. If there is no compatible older build, record that the upgrade
path remains untested.

```powershell
.\verify-install.ps1 @release -DisposableVM -PreviousInstaller '.\Wavora-A.B.C-x64-Setup.exe' -PreviousVersion 'A.B.C'
```

The script reports its temporary log directory. Keep those logs together
with the hashes, guest build, audio endpoint and graphics adapter. Treat
a nonzero process exit, timeout, missing output or leftover registration
as a failed validation. Collect evidence before discarding the overlay.

## Interactive desktop checks

Use another clean overlay. Install interactively with the desktop shortcut
enabled. Verify the language, taskbar icon, Start menu entry, uninstall
entry and Open With actions. Check that the default audio application is
unchanged. Launch from the desktop session with a copied sample folder.
Copy both `examples/lyrics/Coastline.flac` and `Coastline.flac.ttml` to the
sample folder for a 24-second playback and lyrics check. The decoder seek
fixture contains sample counters and is unsuitable for listening. Keep
the sample folder outside the installation directory.

```powershell
$env:WAVORA_SANDBOX = Join-Path $env:TEMP ([guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $env:WAVORA_SANDBOX
$env:GST_REGISTRY_1_0 = Join-Path $env:WAVORA_SANDBOX 'registry.bin'
$env:OPTICS_GFX_D3D12_WARP = 'auto'
& "$env:LOCALAPPDATA\Programs\Wavora\bin\wavora.exe" "$PWD\Samples"
```

1. Verify one title bar, resize edges, maximize/restore, taskbar clearance,
   Snap Layout, Alt+Space and multi-monitor scaling. Switch the system theme.
2. Include spaces, non-ASCII names and a literal percent sign in paths. Check
   MP3, FLAC, AAC, Opus, seeking, consecutive tracks, speed and volume. A
   successful silent runtime probe does not establish audible output.
3. Select a track with Wavora focused. Check its title, artist, album and
   state in Windows media controls. Use play, pause, next, previous and seek
   where the shell offers them, including while minimized. A pending seek
   must not affect a different track. Close the app and verify media control
   ownership is released.
4. Switch the default device, disconnect and reconnect a Bluetooth device,
   then sleep and resume. Record the selected sink and any output errors.
   A disconnected endpoint must not appear to play silently. If recovery
   fails, select a working endpoint and press Play again.
5. Upgrade while retaining the same sandbox. Check actual library entries,
   preferences and playlist contents before and after upgrade. Uninstall
   and confirm that user files and the original music remain intact.
6. Play the sample in **Settings → VFX** and verify that Chroma Wave
   animates. Adjust **Audio Response** and **Glow**. Open the lyrics
   stage and check the effect behind the timed lyrics. Resize the window
   and confirm both views still show the effect at the new aspect ratio.
7. Relaunch with `OPTICS_GFX_D3D12_WARP=1` for software rendering. On a
   compatible physical GPU, repeat with `0` to require hardware. Collect
   frame timings, memory and device loss diagnostics for each adapter.
   Software rendering cannot qualify a hardware driver.

## Runtime boundaries

`wavora-platform` defines the `PlatformHost` and `MediaSession` contracts;
`wavora-platform-windows` implements the Windows desktop
[System Media Transport Controls session](https://learn.microsoft.com/en-us/windows/uwp/audio-video-camera/system-media-transport-controls)
and the WASAPI `AudioOutputDriver`.
The application owns commands and the queue. The Windows adapter binds
[controls to the active application window](https://learn.microsoft.com/en-us/windows/win32/api/systemmediatransportcontrolsinterop/nf-systemmediatransportcontrolsinterop-isystemmediatransportcontrolsinterop-getforwindow)
and marshals bounded requests back to the GUI thread. The window backend
owns OS theme changes. Application errors continue to use Wavora's existing
in-app notifications.

`wavora-media` prefers [wasapi2sink](https://gstreamer.freedesktop.org/documentation/wasapi2/wasapi2sink.html)
in shared mode, then wasapisink and directsoundsink when a factory is
unavailable. Both music and feedback use this policy. The playback worker
handles [clock loss](https://gstreamer.freedesktop.org/documentation/application-development/advanced/clocks.html)
and attempts a bounded reopen at the current playhead on a Windows endpoint
resource error. Persistent failures stop the transport and surface an error.
Device-switch behavior still depends on the installed driver and plugin.
