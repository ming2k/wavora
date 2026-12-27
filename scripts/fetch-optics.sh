#!/usr/bin/env bash
# Fetch the matching native sources for a build without Slang.
set -euo pipefail

dest=${1:?Usage: scripts/fetch-optics.sh NEW_DIRECTORY}
tag=$(python3 - <<'PY'
import tomllib

with open("Cargo.toml", "rb") as manifest:
    print(tomllib.load(manifest)["workspace"]["dependencies"]["optics-build"]["tag"])
PY
)
sha256=2e6cd3f6f13c210fbf1eacca0ab384053932bd77b0d716885e8c64990802c1f8
archive=$(mktemp)
trap 'rm -f -- "$archive"' EXIT
curl --fail --silent --show-error --location --retry 3 --max-time 120 \
    "https://github.com/ming2k/optics/releases/download/$tag/optics-${tag#v}.tar.xz" \
    --output "$archive"
echo "$sha256  $archive" | sha256sum --check -
mkdir -- "$dest"
tar -xJf "$archive" --strip-components=1 -C "$dest"
test -s "$dest/libs/gfx/generated/manifest.json"
