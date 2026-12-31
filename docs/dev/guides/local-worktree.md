# Local Portico and Optics development

Use a linked Wavora worktree to keep local paths out of release builds.
The template assumes these paths relative to Wavora.

- `../forma/workspace/optics` supplies graphics and text.
- `../forma/workspace/portico-local` supplies the window, render adapter, UI and app.

Build Optics first. Configure Portico with the same Optics pkg-config directory
that Wavora will use. For new Meson trees, run the following from Wavora.

```bash
optics="$PWD/../forma/workspace/optics"
portico="$PWD/../forma/workspace/portico-local"
meson setup "$optics/build" "$optics" -Ddefault_library=both
meson compile -C "$optics/build"
PKG_CONFIG_PATH="$optics/build/meson-uninstalled${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
  meson setup "$portico/build" "$portico" -Ddefault_library=both -Drender=enabled -Dui=true
meson compile -C "$portico/build"
```

If both trees are already configured, run just the two compile commands.
Install the local Cargo overrides in a worktree without a custom Cargo config.

```bash
cp .cargo/optics-local.toml .cargo/config.toml
git config core.hooksPath .githooks
cargo check -p wavora
cargo tree -i portico-app
cargo tree -i optics-gfx
```

Confirm both trees show local paths and one shared `optics-gfx`.
The local config sets `OPTICS_DYNAMIC=1` for the whole stack. After native
edits, rebuild the affected Meson trees before restarting Wavora.
Use `OPTICS_DYNAMIC=0 cargo build -p wavora` to check static linking.
Avoid concurrent Ninja builds in the same Meson directory.

## Release pins

Portico's graphics workspace pins an exact Optics Git revision. Copy that
revision and version into both Optics dependencies and use the same Portico
tag for the three Portico wrappers. Keep the wrappers' static features.
Update the SHA-256 in `[workspace.metadata.optics]` from the Optics release.
Raise the corresponding minimum in `wavora-ui/src/runner.rs` when required.

Generate the release lockfile in an unpatched checkout before enabling
[archive replacement](../../how-to/build-and-run.md#build-wavora).
The lockfile should contain three Optics and eight Portico Git packages.
Run `cargo nextest run --locked --test optics_pin` and the
[release checks](setup.md#verification).

The first local Cargo invocation after a pin change needs to run without
`--locked` to resolve path packages. The pre-commit hook excludes local
lockfiles and keeps staged release lockfiles with Git sources.
