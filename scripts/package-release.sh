#!/usr/bin/env bash
# Run from the repository root on the Linux release builder.
set -euo pipefail

binary=target/release/wavora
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

name="wavora-$tag-x86_64-linux"
root=$(mktemp -d "$PWD/target/package.XXXXXXXX")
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
for entry in releases.findall("release"):
    if entry.get("version") == version:
        releases.remove(entry)
releases.insert(0, ET.Element("release", version=version, date=date.today().isoformat()))
ET.indent(tree)
tree.write(path, encoding="utf-8", xml_declaration=True)
PYTHON

install -Dm755 "$binary" "$STAGE_DIR/bin/wavora"
install -Dm644 packaging/com.hihusky.wavora.desktop \
  "$STAGE_DIR/share/applications/com.hihusky.wavora.desktop"
install -Dm644 packaging/com.hihusky.wavora.svg \
  "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.hihusky.wavora.svg"
for size in 16 24 32 48 64 128 256; do
  install -Dm644 "packaging/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png" \
    "$STAGE_DIR/share/icons/hicolor/${size}x${size}/apps/com.hihusky.wavora.png"
done
install -Dm644 README.md "$STAGE_DIR/README.md"
install -Dm644 LICENSE "$STAGE_DIR/LICENSE"
install -Dm644 assets/fonts/cormorant-garamond/OFL.txt \
  "$STAGE_DIR/share/licenses/wavora/cormorant-garamond/OFL.txt"

stage=${WAVORA_STAGE_DIR:-target/stage}
mkdir -p "$stage"
archive="$name.tar.gz"
tar -C "$root" --owner=0 --group=0 --sort=name -czf "$stage/$archive" "$name"

# Test the installed payload, including the executable bit stored in the tarball.
mkdir "$root/check"
tar -C "$root/check" -xzf "$stage/$archive"
unpacked="$root/check/$name/bin/wavora"
cmp "$binary" "$unpacked"
test "$("$unpacked" --version)" = "wavora $version"
(cd "$stage" && sha256sum "$archive" > "$archive.sha256")
