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
if grep -Ei 'NEEDED.*lib(optics|portico).*[.]so|[(](RPATH|RUNPATH)[)]' <<<"$dynamic"; then
    echo "Unexpected graphics SDK shared dependency or embedded library search path" >&2
    exit 1
fi
deps=$(ldd "$binary")
if grep -Eq 'lib(optics|portico)_.*[.]so|=> not found' <<<"$deps"; then
    echo "Missing runtime library or dynamically linked graphics SDK:" >&2
    echo "$deps" >&2
    exit 1
fi
if grep -aFq "$PWD" "$binary"; then
    echo "Release binary embeds local workspace path ($PWD)" >&2
    exit 1
fi

version=$("$binary" --version)
version=${version#wavora }
tag=${1:-v$version}
if [[ "$tag" != "v$version" ]]; then
    echo "Tag $tag does not match binary version $version" >&2
    exit 1
fi

bash scripts/check-packaging-sync.sh "$version"

name="wavora-$tag-$arch-linux"
root=$(mktemp -d "$target_dir/package.XXXXXXXX")
trap 'rm -rf "$root"' EXIT
STAGE_DIR="$root/$name"

DESTDIR="" PREFIX="$STAGE_DIR" scripts/install.sh
install -Dm755 scripts/install.sh "$STAGE_DIR/scripts/install.sh"
install -Dm644 LICENSE "$STAGE_DIR/LICENSE"
for file in README.md README.zh.md; do
  # The source docs live outside the archive. Link to the matching release.
  sed "s|](docs/|](https://github.com/ming2k/wavora/blob/$tag/docs/|g" "$file" > "$STAGE_DIR/$file"
done

archive="$name.tar.xz"
tar -C "$root" --owner=0 --group=0 --sort=name -cJf "$root/$archive" "$name"

# Test the installed payload, including the executable bit and sidecar fonts.
mkdir "$root/check"
tar -C "$root/check" -xJf "$root/$archive"
payload="$root/check/$name"
test -x "$payload/bin/wavora"
DESTDIR="" PREFIX="$root/probe" "$payload/scripts/install.sh" --help > "$root/install-help"
test ! -e "$root/probe"
DESTDIR="$root/installed" PREFIX=/usr "$payload/scripts/install.sh"
installed="$root/installed/usr"
diff -r "$STAGE_DIR/share" "$installed/share"
# An installation managed by Cargo must retain its own executable.
assets="$root/Cargo prefix"
mkdir -p "$assets/bin"
printf '%s\n' cargo-managed > "$assets/bin/wavora"
DESTDIR="" PREFIX="$assets" scripts/install.sh --assets-only
grep -Fxq cargo-managed "$assets/bin/wavora"
diff -r "$installed/share" "$assets/share"

unpacked="$installed/bin/wavora"
cmp "$binary" "$unpacked"
cmp platforms/linux/com.hihusky.wavora.metainfo.xml "$installed/share/metainfo/com.hihusky.wavora.metainfo.xml"
for file in assets/fonts/*/*.ttf assets/fonts/*/OFL.txt; do
    case "$file" in
        *.ttf) cmp "$file" "$installed/share/wavora/fonts/${file#assets/fonts/}" ;;
        *) cmp "$file" "$installed/share/licenses/wavora/${file#assets/fonts/}" ;;
    esac
done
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
