# Linux desktop assets

The [installation script](../../scripts/install.sh) installs the desktop
entry, AppStream metadata, hicolor PNGs and the [shared SVG](../../assets/brand/wavora-bounce.svg).
Keep the installed icon name equal to the desktop entry ID. Screenshots
live in [assets/screenshots](../../assets/screenshots).

From the repository root, validate the metadata and stage just the assets
under a temporary prefix.

```bash
./scripts/check-packaging-sync.sh
stage=$(mktemp -d)
DESTDIR="$stage" PREFIX=/usr ./scripts/install.sh --assets-only
find "$stage/usr/share" -type f
```

When a PNG changes, also regenerate the Windows icon with
`python3 platforms/windows/scripts/icon.py`. For a complete installation
or a release archive, follow [Build and run](../../docs/how-to/build-and-run.md).
