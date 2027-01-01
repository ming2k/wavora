#!/usr/bin/env bash
# Packaging sync guard:
# - the desktop file's MimeType= registration must be an exact, deduplicated
#   match of wavora-media's SUPPORTED_AUDIO_MIME_TYPES;
# - the AppStream metainfo must describe the current workspace version and its
#   screenshot URLs must point at files present in assets/screenshots/.
#
# The Rust constant is the single source of truth for MIME types. This script
# extracts the declared list from the .desktop file and compares it against the
# constant, so a stray edit to either side fails fast, locally and in CI. A
# Rust integration test (crates/wavora-media/tests/packaging_sync.rs) performs
# the same check inside `cargo nextest run`; this shell guard additionally runs
# in CI before any compilation, giving an early, toolchain-free signal.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
desktop_file="$repo_root/platforms/linux/com.hihusky.wavora.desktop"
metainfo_file="$repo_root/platforms/linux/com.hihusky.wavora.metainfo.xml"
constant_file="$repo_root/crates/wavora-media/src/library.rs"
manifest_file="$repo_root/Cargo.toml"

fail() {
    echo "packaging sync: $*" >&2
    echo "Fix: edit SUPPORTED_AUDIO_MIME_TYPES in crates/wavora-media/src/library.rs" >&2
    echo "first, then regenerate the desktop MimeType= line from it." >&2
    exit 1
}

fail_meta() {
    echo "packaging sync: $*" >&2
    echo "Fix: update platforms/linux/com.hihusky.wavora.metainfo.xml and" >&2
    echo "assets/screenshots/ together." >&2
    exit 1
}

[ -f "$desktop_file" ] || fail "missing $desktop_file"
[ -f "$metainfo_file" ] || fail_meta "missing $metainfo_file"
[ -f "$constant_file" ] || fail "missing $constant_file"
[ -f "$manifest_file" ] || fail_meta "missing $manifest_file"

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

if [ "$declared" != "$expected" ]; then
    echo "packaging sync: MISMATCH" >&2
    echo "  desktop file declares:" >&2
    echo "$declared" | sed 's/^/    /' >&2
    echo "  code expects:" >&2
    echo "$expected" | sed 's/^/    /' >&2
    fail "the .desktop MimeType list and SUPPORTED_AUDIO_MIME_TYPES differ"
fi

python3 - "$manifest_file" "$metainfo_file" "${1:-}" "$(wc -l <<<"$expected")" <<'PYTHON'
from pathlib import Path
import sys
import tomllib
import xml.etree.ElementTree as ET

manifest, metainfo, binary_version, mime_count = sys.argv[1:]
version = tomllib.loads(Path(manifest).read_text())["workspace"]["package"]["version"]
if binary_version and binary_version != version:
    sys.exit(f"packaging sync: binary version {binary_version} differs from workspace {version}")

root = ET.parse(metainfo)
versions = [entry.get("version") for entry in root.findall("releases/release")]
if versions[:1] != [version] or versions.count(version) != 1:
    sys.exit(f"packaging sync: expected one leading AppStream release for {version}")

images = root.findall("screenshots/screenshot/image")
if not images:
    sys.exit("packaging sync: metainfo declares no screenshots")
directory = Path(manifest).parent / "assets/screenshots"
for image in images:
    url = (image.text or "").strip()
    name = url.rsplit("/", 1)[-1]
    if not any(url == f"https://raw.githubusercontent.com/ming2k/wavora/{ref}/assets/screenshots/{name}"
               for ref in ("main", f"v{version}")) or not (directory / name).is_file():
        sys.exit(f"packaging sync: invalid or missing screenshot {url!r}")

print(f"packaging sync: OK ({mime_count} MIME types, {len(images)} screenshots, release {version})")
PYTHON
