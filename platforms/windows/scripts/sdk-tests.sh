#!/usr/bin/env bash
# Exercise the same DLLs Wavora uses without reconfiguring the SDK builds.
set -euo pipefail
cd -- "$(dirname -- "$0")/../../.."
source platforms/windows/scripts/toolchain.sh
if [[ ! ${1:-} =~ ^build(-release)?$ ||
      $# -gt 2 || ( $# == 2 && $2 != --window-only ) ]]; then
    echo 'Pass build or build-release, optionally followed by --window-only' >&2
    exit 2
fi
sdk=$PWD/../forma/workspace
gfx=$sdk/optics-local
window=$sdk/portico-local
gfx_lib=$gfx/$1/libs/gfx
window_lib=$window/$1/libs/window
libs=("$window_lib/libportico_window.dll.a")
if [[ $# == 1 ]]; then
    libs+=("$gfx_lib/liboptics_gfx.dll.a")
fi
for lib in "${libs[@]}"; do
    [[ -f $lib ]] || { echo "Missing SDK import library $lib. Build the matching SDKs first." >&2; exit 1; }
done

work=$(mktemp -d)
cleanup() {
    rm -f -- "$work/storage_test.dxil" "$work/storage.exe" "$work/geometry.exe"
    rmdir -- "$work"
}
trap cleanup EXIT
export PATH="$gfx_lib:$window_lib:$PATH" OPTICS_TEST_REQUIRE_ALL=1

if [[ $# == 1 ]]; then
    echo "Optics $1 — D3D12 storage kernel (WARP)"
    shader=$gfx/libs/gfx/tests/core
    timeout 60s slangc "$shader/storage_test.slang" -entry main -stage compute \
        -target dxil -profile sm_6_6 -o "$work/storage_test.dxil"
    timeout 60s "$CC" -std=c23 --embed-dir="$(cygpath -am "$work")" \
        -I"$gfx/tests/support" -I"$gfx/libs/gfx/include" \
        "$gfx/tests/support/optics_test.c" "$shader/test_d3d12_storage.c" \
        "$gfx_lib/liboptics_gfx.dll.a" -ld3d12 -ldxgi -o "$work/storage.exe"
    OPTICS_GFX_D3D12_WARP=1 timeout 60s "$work/storage.exe"
fi

echo "Portico $1 — Win32 frame and DPI"
timeout 60s "$CC" -std=c23 -I"$window/tests/support" -I"$window/libs/window/include" \
    "$window/tests/support/optics_test.c" "$window/libs/window/tests/test_win32_geometry.c" \
    "$window_lib/libportico_window.dll.a" -luser32 -lole32 -o "$work/geometry.exe"
OPTICS_TEST_REQUIRE_CONFORMS=1 timeout 30s "$work/geometry.exe"
if [[ $# == 1 ]]; then
    echo 'Both SDK checks passed.'
else
    echo 'Win32 window checks passed.'
fi
