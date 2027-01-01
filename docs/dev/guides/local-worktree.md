# Local Portico and Optics development

Use a linked Wavora worktree to keep local paths out of release builds.
The Linux host and Windows guest use different paths relative to Wavora.

| Source | Linux host | Windows guest and CI |
|---|---|---|
| Optics graphics and text | `../forma/main/optics` | `../forma/workspace/optics-local` |
| Portico window, render adapter, UI and app | `../forma/workspace/portico-local` | `../forma/workspace/portico-local` |

The host uses the primary Optics checkout. It needs no extra
`optics-local` worktree. Match the Optics revision to the one in
Portico's `crates/Cargo.toml`. When syncing to Windows, map the source
trees to the guest paths in the table. Keep `.cargo/config.toml` and all
Cargo and Meson outputs on the machine that created them. The
[Windows build](../../how-to/build-windows.md) uses the checked-in
[`.cargo/optics-local.toml`](../../../.cargo/optics-local.toml) unchanged.

## Linux development build

Build Optics first. Configure Portico with the same Optics pkg-config directory
that Wavora will use. For new Meson trees, run the following from Wavora.

```bash
optics="$PWD/../forma/main/optics"
portico="$PWD/../forma/workspace/portico-local"
meson setup "$optics/build" "$optics" -Ddefault_library=both
meson compile -C "$optics/build"
PKG_CONFIG_PATH="$optics/build/meson-uninstalled${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
  meson setup "$portico/build" "$portico" -Ddefault_library=both -Drender=enabled \
    -Dui=true -Daudio=disabled -Dgamepad=disabled
meson compile -C "$portico/build"
```

If both Meson trees already use the paths above, run just the two compile
commands. If Portico still points to a removed Optics build, configure it
against the current Optics pkg-config directory before compiling.

For a fresh Linux checkout, generate the ignored host config from the
guest template. This rewrites the three Optics crate paths and
`OPTICS_BUILD_DIR`. If `.cargo/config.toml` already exists, update those
four paths in place and keep any unrelated settings.

```bash
( set -C
  sed 's|forma/workspace/optics-local|forma/main/optics|g' .cargo/optics-local.toml > .cargo/config.toml
)
git config core.hooksPath .githooks
cargo check -p wavora
cargo tree -i portico-app
cargo tree -i optics-gfx
```

Confirm both trees show local paths and one shared `optics-gfx`.
Only `portico-app` needs a Portico patch. Its path dependencies bring in
the other seven packages. The template also patches the three Optics
packages referenced by Git across the two workspaces.
The local config sets `OPTICS_DYNAMIC=1` for the whole stack. After native
edits, rebuild the affected Meson trees before restarting Wavora.
Use `OPTICS_DYNAMIC=0 cargo build -p wavora` to check static linking.
Avoid concurrent Ninja builds in the same Meson directory.

## Release pins

Portico's graphics workspace pins an exact Optics Git revision. Copy that
revision and version into both Optics dependencies and pin `portico-app`
to the corresponding tag. Keep the static features on `portico-app` and
`optics-gfx`. The UI uses the app crate's re-exports. The visual effects
engine depends directly on graphics and stays independent of the UI.
Update the SHA-256 in `[workspace.metadata.optics]` from the Optics source
release containing the precompiled shaders. Raise the corresponding minimum
in `crates/wavora-ui/src/runner.rs` when required.

Generate the release lockfile in an unpatched checkout before enabling
[archive replacement](../../how-to/build-and-run.md#build-wavora).
The lockfile should contain three Optics and eight Portico Git packages.
Run `cargo nextest run --locked --test optics_pin` and the
[release checks](setup.md#verification).

The first local Cargo invocation after a pin change needs to run without
`--locked` to resolve path packages. The pre-commit hook excludes local
lockfiles and keeps staged release lockfiles with Git sources.

To keep the local build working while preparing a release commit, stage
the matching manifest and source changes first. Set `release_checkout` to
the verified checkout without local patches. From the local worktree,
stage only its resolved lockfile in place of the path-based copy.

```bash
oid=$(git hash-object -w "$release_checkout/Cargo.lock") &&
  git update-index --cacheinfo "100644,$oid,Cargo.lock"
git diff --cached -- Cargo.lock
```

The working copy of `Cargo.lock` will still differ from the index. Keep
that difference out of the commit. Running `git add -A` afterwards stages
the local paths again.
