# Windows CI

The [Windows workflow](../../.github/workflows/windows.yml) builds on
`windows-2025` for pushes and pull requests to `main`. It uses MSYS2 UCRT64,
GCC and Rust for `x86_64-pc-windows-gnu`. The runner builds both SDKs, runs
`build.sh smoke`, then tests the domain, media and platform libraries with nextest.
The smoke check uses a silent audio pipeline. The [SDK checks](sdk-validation.md)
create a Win32 window against the selected build's DLLs and dispatch a
Direct3D 12 storage kernel on WARP. Verify the Wavora desktop and audible
output separately.

## Windows checks in a release

The [Release workflow](../../docs/dev/guides/workflow.md#release-workflow)
requests packaging and the installation check for the exact commit used
by both Linux builders. A failure in either Windows job blocks publication.
The combined release artifact includes the two Windows packages and the
two Linux archives, one global `SHA256SUMS` and separate Linux checksums.
Portico 0.0.7 and Optics 0.0.143 enable both SDK checks. The packaging
job forces WARP to check a Chroma Wave frame in the extracted payload.
The installation job uses the default adapter policy for
`--check-graphics`. Neither check measures frame rate or proves a
particular physical GPU was used.

## Run a packaging check

In Actions, select **Windows**, choose **Run workflow**, select a trusted
ref, and enable the `package` input. This requires a ref with a release
lockfile and the Windows packaging scripts. The job verifies the Inno Setup
installer and Chinese translation downloads before use, builds the release
payload, and runs the package verifier. The unsigned `windows-x64` artifact
contains the portable ZIP, installer and `SHA256SUMS` for seven days.
That manifest covers just the two Windows packages. The independent
Windows run has read-only repository permissions and cannot publish a
release.

A second hosted VM downloads that artifact and checks its digests. The
[installation check](scripts/verify-install.ps1) runs there without setting
up MSYS2 or Rust. It probes the portable executable, performs a per-user
installation and reinstall, checks file registrations, then uninstalls
and checks that isolated user data survived. Check both jobs before using
the results. A hosted machine can contain preinstalled system libraries.
Use the [clean Windows 11 procedure](validation.md) for previous-version
upgrades, desktop behavior, audio devices and real GPU checks.

## Keep source pins reproducible

Commit the release `Cargo.lock` with its Optics and Portico Git sources.
The workflow reads the exact SDK commits from that lockfile and checks them
against `Cargo.toml`. It checks out the SDKs beside the application under
`projects/forma/workspace/{optics-local,portico-local}` and confirms each
HEAD. It resolves `.cargo/local.toml.example` in the disposable checkout.
Only removal of SDK Git source fields is permitted when comparing the
resolved graph with the release lockfile. Subsequent builds use `--locked`.

Unpublished SDK changes in local worktrees do not enter CI. Before testing
those changes on a hosted runner, update both product pins and regenerate
the release lockfile against accessible commits. To update build tools,
review the pinned action commits and archive digests in the workflow.
MSYS2 packages and the hosted image roll forward. The job logs the Rust
host, nextest version and installed package inventory for diagnosis.
