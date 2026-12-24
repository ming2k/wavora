# Local Optics Worktree

Use a long-lived linked Git worktree when developing Wavora alongside a local
`../optics` checkout. The primary worktree stays on `main` with the canonical
pinned Git dependencies and committed `Cargo.lock`; the linked `wavora-dev`
worktree stays on `dev` and patches all 9 Optics packages to sibling paths
with `OPTICS_DYNAMIC=1`.

## Worktree Modes

| Concern | Primary Worktree (`wavora/`) | Linked Dev Worktree (`wavora-dev/`) |
| :--- | :--- | :--- |
| Rust Optics crates | Pinned release tag in `Cargo.toml` | Sibling `../optics/crates/*` via `[patch]` |
| `Cargo.lock` | Canonical and committed | Locally rewritten, never committed |
| Cargo config | `.cargo/config.toml` absent | Copied from `.cargo/optics-local.toml` |
| Linking mode | Static (`features = ["static"]`) | Dynamic (`OPTICS_DYNAMIC = "1"`) |
| Build cache | Primary `target/` | Worktree-local `target/` (do not share `CARGO_TARGET_DIR`) |

## Create the Linked Worktree

Create the worktree once from the primary Wavora checkout:

```bash
git worktree add -b dev ../wavora-dev main
```

Expected sibling layout:

```text
projects/
├── wavora/      # primary worktree (main, canonical lockfile)
├── wavora-dev/  # linked worktree (dev, local Optics patch)
└── optics/      # sibling Optics checkout with build/
```

Install the local patch config and enable the repository hooks inside
`wavora-dev/`:

```bash
cd ../wavora-dev
cp .cargo/optics-local.toml .cargo/config.toml
git config core.hooksPath .githooks
```

Build the sibling Optics tree and resolve the local Cargo graph:

```bash
meson compile -C ../optics/build
cargo check -p wavora
```

Verify that the Optics wrappers resolve to local paths:

```bash
cargo tree -i optics-app
cargo tree -i optics-ui
cargo tree -i optics-gfx
cargo tree -i optics-window
```

If Cargo reports unused patches because the sibling version differs from the
committed lockfile, remove the disposable local `Cargo.lock` in `wavora-dev/`
and re-run `cargo check -p wavora`.

## Daily Development

```bash
meson compile -C ../optics/build
cargo check --locked -p wavora
cargo nextest run --locked --workspace
```

Pass `OPTICS_DYNAMIC=0` in the shell to test static linking on demand without
removing `.cargo/config.toml`. Do not run concurrent `meson`/`ninja` commands
against the same `../optics/build` directory.

## Committing Changes

Stage and commit normally in `wavora-dev/`:

```bash
git add .
git commit -m "feat(ui): integrate Optics change"
```

While `.cargo/config.toml` contains `[patch."https://github.com/ming2k/optics"]`,
`.githooks/pre-commit` runs the sync guards and unstages local path
lockfiles and `.cargo/config.toml`. A staged release lockfile with Git
sources for all Optics packages is retained. Generate and test it in an
unpatched checkout. Running Cargo in the linked worktree can rewrite the
working copy to path dependencies again. Never bypass the hook with
`--no-verify`.

## Synchronizing with `main`

```bash
cd ../wavora
git switch main
git pull --ff-only

cd ../wavora-dev
git restore Cargo.lock
git rebase main
cargo check -p wavora
```

## Promoting an Optics Release

Land and tag Optics first (`vX.Y.Z`), then update Wavora's canonical pin:

1. Disable local mode and restore the canonical lockfile:

   ```bash
   mv .cargo/config.toml /tmp/wavora-optics-local.toml
   git restore Cargo.lock
   ```

2. Update all four Optics dependencies in `Cargo.toml` (`optics-app`,
   `optics-gfx`, `optics-ui`, `optics-window`) to `tag = "vX.Y.Z"` with
   `features = ["static"]`.
3. Resolve and verify the canonical lockfile and pin contract:

   ```bash
   cargo check -p wavora
   cargo nextest run --locked --test optics_pin
   cargo nextest run --locked --workspace
   ```

4. Commit the canonical `Cargo.toml` and `Cargo.lock` update, fast-forward
   `main` from the primary worktree (`git merge --ff-only dev`), and restore
   `.cargo/optics-local.toml` in `wavora-dev/` if continuing local iteration.

## Recovering Canonical Mode

If a local patch was accidentally copied into the primary worktree:

```bash
rm -f .cargo/config.toml
git restore Cargo.lock
cargo nextest run --locked --test optics_pin
```
