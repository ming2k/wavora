#!/usr/bin/env bash
# Run from an MSYS2 UCRT64 shell. The repository owns the build, not QEMU.
set -euo pipefail
cd -- "$(dirname -- "$0")/../../.."
jobs=${JOBS:-4}
action=${1:-build}
[[ $MSYSTEM == UCRT64 && $jobs =~ ^[1-9][0-9]*$ ]] || { echo 'Use MSYS2 UCRT64 and JOBS >= 1' >&2; exit 2; }
optics=$PWD/../forma/workspace/optics-local
portico=$PWD/../forma/workspace/portico-local
if [[ -f $optics/libs/gfx/include/optics/gfx/storage_kernel.h ]]; then
    export WAVORA_CHECK_GRAPHICS=1
fi
case "$action" in
    sdk|build|smoke) profile=debug ;;
    release|package) profile=release ;;
    verify) exec python platforms/windows/scripts/package.py --verify ;;
    *) echo 'Expected sdk, build, smoke, release, package or verify' >&2; exit 2 ;;
esac
LIBCLANG_PATH=$(cygpath -m /ucrt64/bin)
export LIBCLANG_PATH CARGO_BUILD_JOBS="$jobs" CC=gcc CXX=g++
type=debugoptimized
build=build
flags=()
if [[ $profile == release ]]; then
    build="build-release"
    type=release
    flags+=(--release)
fi
compile_sdk() {
    local src=$1
    shift
    if [[ ! -f $src/$build/meson-private/coredata.dat ]]; then
        meson setup "$src/$build" "$src" --buildtype="$type" -Ddefault_library=both \
            -Dtests=false -Dexamples=false "$@"
    fi
    meson compile -C "$src/$build" -j "$jobs"
}
compile_sdk "$optics"
PKG_CONFIG_PATH="$(cygpath -m "$optics/$build/meson-uninstalled")"
export PKG_CONFIG_PATH
compile_sdk "$portico" -Drender=enabled -Dui=true -Daudio=disabled -Dgamepad=disabled "-Dpkg_config_path=$PKG_CONFIG_PATH"
[[ $action != sdk ]] || exit 0
OPTICS_BUILD_DIR=$(cygpath -m "$optics/$build")
PORTICO_BUILD_DIR=$(cygpath -m "$portico/$build")
export OPTICS_BUILD_DIR PORTICO_BUILD_DIR
cargo --config .cargo/optics-local.toml build --locked -p wavora "${flags[@]}"
for dir in "$optics"/"$build"/libs/{gfx,text} "$portico"/"$build"/libs/{window,render,ui,app}; do
    PATH="$dir:$PATH"
done
export PATH
exe="${CARGO_TARGET_DIR:-target}/$profile/wavora.exe"
case $action in
    smoke|release|package)
        "$exe" --version
        "$exe" --help >/dev/null
        GST_REGISTRY_1_0="$(cygpath -am "$(dirname "$exe")/gst-check.bin")" "$exe" --check-runtime
        ;;
esac
if [[ $action == package ]]; then
    exec python platforms/windows/scripts/package.py
fi
