#!/usr/bin/env bash
set -euo pipefail
script=$(realpath "$(dirname "$0")/../assemble-release.sh")
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
cd "$root"
tag=v1.2.3
windows="windows-x64"
setup=Wavora-1.2.3-x64-Setup.exe
portable=Wavora-1.2.3-x64-Portable.zip
mkdir -p "incoming/$windows"
for arch in x86_64 aarch64; do
    name="wavora-$tag-$arch-linux.tar.xz"
    dir="incoming/wavora-linux-$arch"
    mkdir "$dir"
    printf '%s' "$arch" > "$dir/$name"
    (cd "$dir" && sha256sum "$name" > "$name.sha256")
done
(
    cd "incoming/$windows"
    printf zip > "$portable"
    printf setup > "$setup"
    sha256sum "$portable" "$setup" | sed 's/$/\r/' > SHA256SUMS
)
bash "$script" "$tag" incoming staged
(
    cd staged
    files=(*)
    [[ ${#files[@]} == 7 && $(wc -l < SHA256SUMS) == 4 ]]
    sha256sum --check SHA256SUMS
    sha256sum --check ./*.sha256
)
cmp "incoming/$windows/$setup" "staged/$setup"
cmp "incoming/$windows/$portable" "staged/$portable"

reject() {
    if bash "$script" "${1:-$tag}" incoming failed >failure.log 2>&1; then
        echo "Accepted an invalid release" >&2
        exit 1
    fi
    [[ ! -e failed ]] || { echo "Invalid release left staged files" >&2; exit 1; }
}
reject v1.2.4
reject 'v1.2.3-rc.1'
mv "incoming/$windows" saved
reject
mv saved "incoming/$windows"
touch "incoming/$windows/.unexpected"
reject
rm "incoming/$windows/.unexpected"
mv "incoming/$windows/$setup" saved
ln -s "$root/saved" "incoming/$windows/$setup"
reject
rm "incoming/$windows/$setup"
mv saved "incoming/$windows/$setup"
printf change >> "incoming/$windows/$portable"
reject
cp "staged/$portable" "incoming/$windows/$portable"
printf change >> "incoming/wavora-linux-aarch64/wavora-$tag-aarch64-linux.tar.xz"
reject
echo 'Release assembly checks passed.'
