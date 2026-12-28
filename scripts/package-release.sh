#!/usr/bin/env bash
# Run from the repository root on the Linux release builder.
set -euo pipefail

target_dir=$(realpath "${CARGO_TARGET_DIR:-target}")
binary="$target_dir/release/wavora"
arch=$(uname -m)
machine=$(LC_ALL=C readelf -hW "$binary" | awk '/Machine:/ {print $NF}')
case "$arch:$machine" in
    x86_64:X86-64|aarch64:AArch64) ;;
    *) echo "Unsupported or mismatched Linux host ($arch) and ELF machine ($machine)" >&2; exit 1 ;;
esac

dynamic=$(readelf -dW "$binary")
if grep -Ei 'NEEDED.*liboptics.*[.]so|[(](RPATH|RUNPATH)[)]' <<<"$dynamic"; then
    echo "Unexpected Optics shared dependency or embedded library search path" >&2
    exit 1
fi
deps=$(ldd "$binary")
if grep -Eq 'liboptics_.*[.]so|=> not found' <<<"$deps"; then
    echo "Missing runtime library or dynamically linked Optics:" >&2
    echo "$deps" >&2
    exit 1
fi

version=$("$binary" --version)
version=${version#wavora }
tag=${1:-v$version}
if [[ "$tag" != "v$version" ]]; then
    echo "Tag $tag does not match binary version $version" >&2
    exit 1
fi

name="wavora-$tag-$arch-linux"
root=$(mktemp -d "$target_dir/package.XXXXXXXX")
trap 'rm -rf "$root"' EXIT
STAGE_DIR="$root/$name"

install -Dm644 packaging/com.hihusky.wavora.metainfo.xml \
    "$STAGE_DIR/share/metainfo/com.hihusky.wavora.metainfo.xml"
python3 - "$STAGE_DIR/share/metainfo/com.hihusky.wavora.metainfo.xml" "$version" <<'PYTHON'
from datetime import date
import sys
import xml.etree.ElementTree as ET

path, version = sys.argv[1:]
tree = ET.parse(path)
releases = tree.find("releases")
if releases is None:
    sys.exit("Missing AppStream releases element")
if not any(entry.get("version") == version for entry in releases.findall("release")):
    releases.insert(0, ET.Element("release", version=version, date=date.today().isoformat()))
ET.indent(tree)
tree.write(path, encoding="utf-8", xml_declaration=True)
PYTHON

install -Dm755 "$binary" "$STAGE_DIR/bin/wavora"
install -Dm644 packaging/com.hihusky.wavora.desktop \
  "$STAGE_DIR/share/applications/com.hihusky.wavora.desktop"
install -Dm644 packaging/com.hihusky.wavora.svg \
  "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg"
for size in 16 24 32 48 64 128 256 512; do
  install -Dm644 "packaging/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png" \
    "$STAGE_DIR/share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png"
done
install -Dm644 LICENSE "$STAGE_DIR/LICENSE"
for file in README.md README.zh.md; do
  # The source docs live outside the archive. Link to the matching release.
  sed "s|](docs/|](https://github.com/ming2k/wavora/blob/$tag/docs/|g" "$file" > "$STAGE_DIR/$file"
done
install -Dm644 assets/fonts/cormorant-garamond/OFL.txt \
  "$STAGE_DIR/share/licenses/wavora/cormorant-garamond/OFL.txt"

archive="$name.tar.gz"
tar -C "$root" --owner=0 --group=0 --sort=name -czf "$root/$archive" "$name"

# Test the installed payload, including the executable bit stored in the tarball.
mkdir "$root/check"
tar -C "$root/check" -xzf "$root/$archive"
unpacked="$root/check/$name/bin/wavora"
cmp "$binary" "$unpacked"
test "$("$unpacked" --version)" = "wavora $version"
"$unpacked" --help > "$root/help"
grep -Fq "wavora playlist" "$root/help"
# Exercise a real write/read round trip without using the builder's catalog.
(
    export HOME="$root" XDG_DATA_HOME="$root/data" XDG_CONFIG_HOME="$root/config"
    export XDG_CACHE_HOME="$root/cache" XDG_STATE_HOME="$root/state"
    unset DISPLAY WAYLAND_DISPLAY
    "$unpacked" playlist create "Packaging check" > "$root/created.json"
    "$unpacked" playlist list > "$root/list.json"
    python3 - "$root" <<'PYTHON'
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
created = json.loads((root / "created.json").read_text())
if created["name"] != "Packaging check" or json.loads((root / "list.json").read_text()) != [created]:
    sys.exit("Packaged playlist round trip failed")
PYTHON
)
(cd "$root" && sha256sum "$archive" > "$archive.sha256")
stage=${WAVORA_STAGE_DIR:-$target_dir/stage}
mkdir -p "$stage"
mv "$root/$archive" "$root/$archive.sha256" "$stage/"
