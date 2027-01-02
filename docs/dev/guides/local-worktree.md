# Local SDK development in a linked worktree

Use a separate Wavora worktree when testing changes across repositories.
Keep the primary checkout on `main` so you can verify the pinned SDKs
without disabling local patches.

| File | Primary worktree (`main`) | Linux development worktree (`local`) |
|---|---|---|
| [`.cargo/local.toml.example`](../../../.cargo/local.toml.example) | Tracked shared template, inactive by default | Same tracked template |
| `.cargo/config.toml` | Leave absent | Generated for this machine, ignored by Git |
| `Cargo.lock` | Committed Git revisions | Cargo may resolve local paths. Keep those changes out of commits. |

Cargo automatically loads `.cargo/config.toml` in the worktree where you
create it. Windows builds explicitly pass `--config .cargo/local.toml.example`.
Keep machine-specific paths in the ignored configuration. If you have a
private `.cargo/local.toml`, pass it explicitly with `--config`. Existing
Linux worktrees can keep their generated configuration after the rename.

## Create the development worktree

For a new setup, run these commands from the primary Wavora checkout.
If the worktree already exists, go directly to it.

```bash
git worktree add -b local ../wavora-local main
cd ../wavora-local
```

Keep separate Cargo target directories for the two worktrees. The SDK
paths below are relative to the Wavora worktree root.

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
[`.cargo/local.toml.example`](../../../.cargo/local.toml.example) unchanged.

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

In the linked Linux worktree, generate the ignored host config from the
shared template. This rewrites the three Optics crate paths and
`OPTICS_BUILD_DIR`. If `.cargo/config.toml` already exists, update those
four paths in place and keep any unrelated settings.

```bash
( set -C
  sed 's|forma/workspace/optics-local|forma/main/optics|g' .cargo/local.toml.example > .cargo/config.toml
)
git config core.hooksPath .githooks
cargo check -p wavora
cargo tree -i portico-app
cargo tree -i optics-gfx
```

Confirm both trees show local paths and one shared `optics-gfx`.
Patch both `portico-app` and `portico-build`. Their path dependencies bring
in the other six Portico packages. The template also patches the three Optics
packages referenced by Git across the two workspaces.
The local config sets `OPTICS_DYNAMIC=1` for the whole stack. After native
edits, rebuild the affected Meson trees before restarting Wavora.
Use `OPTICS_DYNAMIC=0 cargo build -p wavora` to check static linking.
Avoid concurrent Ninja builds in the same Meson directory.

## Release pins

Portico's graphics workspace pins an exact Optics Git revision. Copy that
revision and version into both Optics dependencies and pin `portico-app`
and `portico-build` to the same Portico tag. Keep the static features on `portico-app` and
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
`--locked` to resolve path packages. The repository hook setting applies to all
linked worktrees. When the local Optics patch is present in
`.cargo/config.toml`, the pre-commit hook unstages a path-based lockfile
and keeps a staged release lockfile with Git sources. Check
`git diff --cached -- Cargo.lock` before committing.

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
