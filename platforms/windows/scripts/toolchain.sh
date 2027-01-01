#!/usr/bin/env bash
# Shared by the MSYS2 build, SDK probes and Windows CI.
case ${MSYSTEM:-} in
    UCRT64)
        export CC=gcc CXX=g++
        WAVORA_RUST_HOST=x86_64-pc-windows-gnu
        WAVORA_PACKAGE_ARCH=x64
        ;;
    CLANGARM64)
        export CC=clang CXX=clang++
        WAVORA_RUST_HOST=aarch64-pc-windows-gnullvm
        WAVORA_PACKAGE_ARCH=arm64
        ;;
    *) echo 'Use MSYS2 UCRT64 or CLANGARM64' >&2; exit 2 ;;
esac
LIBCLANG_PATH=$(cygpath -m "$MINGW_PREFIX/bin")
export LIBCLANG_PATH WAVORA_RUST_HOST WAVORA_PACKAGE_ARCH
