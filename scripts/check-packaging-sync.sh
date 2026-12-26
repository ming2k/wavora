#!/usr/bin/env bash
# Packaging sync guard: the desktop file's MimeType= registration must be an
# exact, deduplicated match of wavora-media's SUPPORTED_AUDIO_MIME_TYPES.
#
# The Rust constant is the single source of truth. This script extracts the
# declared list from the .desktop file and compares it against the constant,
# so a stray edit to either side fails fast, locally and in CI. A Rust
# integration test (crates/wavora-media/tests/packaging_sync.rs) performs the
# same check inside `cargo nextest run`; this shell guard additionally runs in CI
# before any compilation, giving an early, toolchain-free signal.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
desktop_file="$repo_root/packaging/com.hihusky.wavora.desktop"
constant_file="$repo_root/crates/wavora-media/src/library.rs"

fail() {
    echo "packaging sync: $*" >&2
    echo "Fix: edit SUPPORTED_AUDIO_MIME_TYPES in crates/wavora-media/src/library.rs" >&2
    echo "first, then regenerate the desktop MimeType= line from it." >&2
    exit 1
}

[ -f "$desktop_file" ] || fail "missing $desktop_file"
[ -f "$constant_file" ] || fail "missing $constant_file"

# Require exactly one declaration and compare sorted lists including duplicates.
mapfile -t lines < <(sed -n 's/^MimeType=//p' "$desktop_file")
if (( ${#lines[@]} != 1 )); then
    fail "expected one MimeType= line in $desktop_file"
fi
declared="$(tr ';' '\n' <<<"${lines[0]}" | sed '/^$/d' | sort)"

# Extract the constant from the Rust source. Matches the array body between
# the constant name and its closing bracket, then pulls out quoted strings.
expected="$(sed -n '/pub const SUPPORTED_AUDIO_MIME_TYPES/,/^];/p' "$constant_file" | grep -oE '"[^"]+"' | tr -d '"' | sort -u)"

if [ -z "$expected" ]; then
    fail "could not parse SUPPORTED_AUDIO_MIME_TYPES from $constant_file"
fi
if [ -z "$declared" ]; then
    fail "desktop file declares no MIME types"
fi

if [ "$declared" = "$expected" ]; then
    echo "packaging sync: OK ($(echo "$expected" | wc -l | tr -d ' ') MIME types)"
    exit 0
fi

echo "packaging sync: MISMATCH" >&2
echo "  desktop file declares:" >&2
echo "$declared" | sed 's/^/    /' >&2
echo "  code expects:" >&2
echo "$expected" | sed 's/^/    /' >&2
fail "the .desktop MimeType list and SUPPORTED_AUDIO_MIME_TYPES differ"
