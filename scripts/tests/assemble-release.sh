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
mkdir incoming
for arch in x86_64 aarch64; do
    name="wavora-$tag-$arch-linux.tar.xz"
    dir="incoming/wavora-linux-$arch"
    mkdir "$dir"
    printf '%s' "$arch" > "$dir/$name"
    (cd "$dir" && sha256sum "$name" > "$name.sha256")
done
for arch in x64 arm64; do
    mkdir "incoming/windows-$arch"
    (
        cd "incoming/windows-$arch"
        name="Wavora-1.2.3-$arch"
        printf '%s' "$arch zip" > "$name-Portable.zip"
        printf '%s' "$arch setup" > "$name-Setup.exe"
        sha256sum "$name-Portable.zip" "$name-Setup.exe" | sed 's/$/\r/' > SHA256SUMS
    )
done
bash "$script" "$tag" incoming staged
(
    cd staged
    files=(*)
    [[ ${#files[@]} == 9 && $(wc -l < SHA256SUMS) == 6 ]]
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
mv incoming/windows-arm64 saved
reject
mv saved incoming/windows-arm64
arm_setup=Wavora-1.2.3-arm64-Setup.exe
cp "staged/$setup" "incoming/windows-arm64/$arm_setup"
reject
cp "staged/$arm_setup" "incoming/windows-arm64/$arm_setup"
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
