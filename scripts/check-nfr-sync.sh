#!/usr/bin/env bash
# NFR sync guard (two-way).
#
# docs/reference/nonfunctional.md carries a "Constant Anchors" table with
# the strict row format:
#
#   | `CONSTANT_NAME` | `value-token` | file |
#
# For each anchor below, this script verifies BOTH sides:
#   1. the source file still defines the constant with that value-token;
#   2. the doc table still carries the matching row.
#
# Either side drifting fails the build. This closes the failure mode behind
# the 90s-vs-30s signature-window drift (docs/reference/track-identity.md
# stated 90 seconds after the code moved to 30).
#
# value-token must appear literally after "=" on the constant definition
# line; write it exactly as it appears in source (e.g. `1_024`, `0.8`).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
doc="$repo_root/docs/reference/nonfunctional.md"

[ -f "$doc" ] || { echo "nfr sync: missing $doc" >&2; exit 1; }

# anchor format: file|CONSTANT|value-token
anchors='
crates/wavora-app/src/app/mod.rs|VISUAL_STAGE_MIN_INTERVAL|1.0 / 60.0
crates/wavora-media/src/audio.rs|FRAMES_PER_BUFFER|1_024
crates/wavora-audio-analysis/src/lib.rs|SPECTRUM_BANDS|32
crates/wavora-media/src/library.rs|SIGNATURE_SECONDS|30
crates/wavora-media/src/library.rs|MIN_FUZZY_MATCH_SECONDS|20.0
crates/wavora-media/src/library.rs|MIN_FUZZY_MATCH_COVERAGE|0.8
crates/wavora-media/src/library.rs|MAX_FUZZY_MATCH_SCORE|6.0
'

errors=0

while IFS='|' read -r file constant value; do
    [ -n "$file" ] || continue

    source_path="$repo_root/$file"
    if [ ! -f "$source_path" ]; then
        echo "nfr sync: FAIL $constant - missing source $file" >&2
        errors=$((errors + 1))
        continue
    fi

    # Side 1: the source definition line still carries the value.
    actual=$(sed -nE "s/^[[:space:]]*(pub )?const ${constant}:[^=]+=[[:space:]]*([^;]+);.*/\2/p" "$source_path")
    if [ "$actual" != "$value" ]; then
        echo "nfr sync: FAIL $constant - $file no longer defines it as ${value}" >&2
        errors=$((errors + 1))
        continue
    fi

    # Side 2: the doc table still carries the row.
    if ! grep -qF "| \`${constant}\` | \`${value}\` |" "$doc"; then
        echo "nfr sync: FAIL $constant - doc row \`${constant}\` | \`${value}\` missing from $doc" >&2
        errors=$((errors + 1))
        continue
    fi

    echo "nfr sync: OK  $constant = $value"
done <<EOF
$anchors
EOF

if [ "$errors" -gt 0 ]; then
    echo "nfr sync: $errors anchor(s) drifted. Update the constant and the" >&2
    echo "Constant Anchors table in the same commit." >&2
    exit 1
fi

echo "nfr sync: all anchors verified"
