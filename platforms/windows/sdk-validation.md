# Validate the Windows SDKs

Run these checks on the Windows development guest from an MSYS2 UCRT64
shell in the Wavora checkout. Use the same GCC and Slang installation that
built the SDKs. The script expects sibling checkouts at
`../forma/workspace/optics-local` and `../forma/workspace/portico-local`.
Sync all three worktrees and rebuild after changing either library.

For a debug build with the release pins, run both commands.

```bash
bash platforms/windows/scripts/build.sh sdk
bash platforms/windows/scripts/sdk-tests.sh build --window-only
```

After a release or package build, check its DLLs instead.

```bash
bash platforms/windows/scripts/sdk-tests.sh build-release --window-only
```

The [script](scripts/sdk-tests.sh) compiles the upstream test sources
against the selected import libraries. It runs with the matching DLL
directories first on its process path. It uses a temporary directory and
leaves Meson's test configuration unchanged.

The release pins include Portico 0.0.6 and Optics 0.0.142. CI uses
`--window-only` to run the Win32 tests against those DLLs. Expect
`Win32 window checks passed.` Only omit this switch when developing with
the unpublished Optics storage kernel. That also runs the graphics test.

* **Optics** compiles a DXIL shader, creates a D3D12 device on WARP, checks
  invalid dimensions, dispatches three rounds with a partial final group
  and compares every returned word against a CPU calculation. It also
  simulates device loss on its process-local WARP device and checks that
  dispatch preserves caller memory and releases its host allocations.
* **Portico** creates real Win32 windows with both frame styles and sends
  synthetic DPI and size messages. It checks client geometry, resize
  corners, caption and maximize hit tests, and the monitor work area.
  Portico 0.0.6 also checks fast clicks and cancellation, repeated
  maximize and restore cycles, and the bounds of the maximized client.
  A small window may briefly appear in an interactive session.

With both tests enabled, expect `Both SDK checks passed.` The first
failure, skipped test or timeout exits nonzero. A compile or link failure
can indicate that the guest DLLs and sources come from different revisions.
If a remote session cannot create a window, repeat the checks in the
logged-in desktop session and record where each run succeeded.

WARP exercises software Direct3D. Verify hardware performance, visible
Snap Layouts, dragging across monitors, playback and installation
separately using the [release checklist](validation.md).
