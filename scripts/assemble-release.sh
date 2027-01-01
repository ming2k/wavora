#!/usr/bin/env bash
# Validate the four unmerged Actions artifacts before staging any public files.
set -euo pipefail
shopt -s nullglob dotglob
export LC_ALL=C

fail() {
    printf 'Release assembly: %s\n' "$*" >&2
    exit 1
}

[[ $# == 3 ]] || fail 'Usage: assemble-release.sh vX.Y.Z INPUT_DIR NEW_OUTPUT_DIR'
tag=$1
incoming=$2
stage=$3
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid version tag $tag"
[[ ! -e $stage && ! -L $stage ]] || fail "Output already exists at $stage"

check_artifact() {
    local folder=$1 file
    shift
    [[ -d $folder && ! -L $folder ]] || fail "Missing artifact $folder"
    local entries=("$folder"/*)
    (( ${#entries[@]} == $# )) || fail "Unexpected file count under $folder"
    for file; do
        [[ -f $folder/$file && -s $folder/$file && ! -L $folder/$file ]] ||
            fail "Expected a nonempty regular file at $folder/$file"
    done
}

# Recompute from expected names. Never treat a downloaded manifest as a list
# of paths to read. Retain the per-archive Linux checksums for older clients.
artifacts=("$incoming"/*)
(( ${#artifacts[@]} == 4 )) || fail 'Expected two Linux builds and two Windows builds'
files=()
packages=()
for arch in x86_64 aarch64; do
    dir="$incoming/wavora-linux-$arch"
    archive="wavora-$tag-$arch-linux.tar.xz"
    check_artifact "$dir" "$archive" "$archive.sha256"
    (cd "$dir" && sha256sum "$archive" | cmp - "$archive.sha256") ||
        fail "Linux checksum mismatch for $arch"
    files+=("$dir/$archive" "$dir/$archive.sha256")
    packages+=("$archive")
done

for arch in x64 arm64; do
    dir="$incoming/windows-$arch"
    name="Wavora-${tag#v}-$arch"
    windows=("$name-Portable.zip" "$name-Setup.exe")
    check_artifact "$dir" "${windows[@]}" SHA256SUMS
    (cd "$dir" && sha256sum "${windows[@]}" | cmp - <(sed 's/\r$//' SHA256SUMS)) ||
        fail "Windows checksum mismatch for $arch"
    for file in "${windows[@]}"; do
        files+=("$dir/$file")
    done
    packages+=("${windows[@]}")
done

mkdir -- "$stage"
cp -- "${files[@]}" "$stage/"
(cd "$stage" && sha256sum "${packages[@]}" > SHA256SUMS && sha256sum -c SHA256SUMS)
