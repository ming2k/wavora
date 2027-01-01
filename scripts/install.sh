#!/usr/bin/env bash
# Install an existing build or extracted Linux release without invoking Cargo.
set -euo pipefail

usage() {
    cat <<'USAGE'
Usage: PREFIX=/absolute/path [DESTDIR=/staging/root] scripts/install.sh [--assets-only]

Install Wavora from a release archive or an existing Cargo release build.
Source builds use ${CARGO_TARGET_DIR:-target}/release/wavora.
  --assets-only  Install fonts, desktop files and licenses. Leave bin/ untouched.
  --help         Show this message and exit.
USAGE
}

assets_only=false
if (( $# == 1 )) && [[ $1 == --assets-only ]]; then
    assets_only=true
elif (( $# == 1 )) && [[ $1 == --help ]]; then
    usage
    exit 0
elif (( $# != 0 )); then
    usage >&2
    exit 2
fi
if [[ ${PREFIX:-} != /* || ${PREFIX:-}/ == */../* || ( -n ${DESTDIR:-} && $DESTDIR != /* ) ]]; then
    usage >&2
    exit 2
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
prefix=${DESTDIR:-}$PREFIX
id=com.hihusky.wavora

# The same manifest stages a release and installs it after extraction.
# Validate every source before replacing any part of an existing installation.
sources=()
paths=()
add_file() {
    local source=$1 path=$2
    if [[ ! -f $root/Cargo.toml ]]; then
        source=$root/$path
    fi
    if [[ ! -f $source || ! -r $source ]]; then
        echo "Missing or unreadable installation file: $source" >&2
        exit 1
    fi
    sources+=("$source")
    paths+=("$path")
}

add_file "$root/LICENSE" share/licenses/wavora/LICENSE
add_file "$root/platforms/linux/$id.desktop" "share/applications/$id.desktop"
add_file "$root/platforms/linux/$id.metainfo.xml" "share/metainfo/$id.metainfo.xml"
add_file "$root/assets/brand/wavora-bounce.svg" "share/icons/hicolor/scalable/apps/$id.svg"
for size in 16 24 32 48 64 128 256 512; do
    icon="icons/hicolor/${size}x${size}/apps/$id.png"
    add_file "$root/platforms/linux/$icon" "share/$icon"
done
for font in cormorant-garamond/CormorantGaramond-Variable.ttf noto-sans-sc/NotoSansSC-Variable.ttf; do
    family=${font%/*}
    add_file "$root/assets/fonts/$family/OFL.txt" "share/licenses/wavora/$family/OFL.txt"
    add_file "$root/assets/fonts/$font" "share/wavora/fonts/$font"
done
if ! "$assets_only"; then
    add_file "${CARGO_TARGET_DIR:-$root/target}/release/wavora" bin/wavora
fi

for i in "${!paths[@]}"; do
    mode=644
    if [[ ${paths[i]} == bin/wavora ]]; then
        mode=755
    fi
    install -DTm "$mode" -- "${sources[i]}" "$prefix/${paths[i]}"
done
