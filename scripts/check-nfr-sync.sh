#!/usr/bin/env bash
# Compare documented numeric anchors directly with the Rust definitions.
# Keep the required names here so deleting a row cannot bypass the check.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
doc="$repo_root/docs/reference/nonfunctional.md"

anchors='
crates/wavora-app/src/app/helpers.rs|STAGE_TARGET_HZ
crates/wavora-media/src/audio/analysis.rs|BLOCKS_PER_SECOND
crates/wavora-audio-analysis/src/lib.rs|SPECTRUM_BANDS
crates/wavora-media/src/library.rs|SIGNATURE_SECONDS
crates/wavora-media/src/library.rs|MIN_FUZZY_MATCH_SECONDS
crates/wavora-media/src/library.rs|MIN_FUZZY_MATCH_COVERAGE
crates/wavora-media/src/library.rs|MAX_FUZZY_MATCH_SCORE
crates/wavora-media/src/audio.rs|POSITION_INTERVAL
crates/wavora-media/src/audio.rs|STARTUP_TIMEOUT
'

errors=0
while IFS='|' read -r file constant; do
    [ -n "$file" ] || continue
    # Anchors are single-line declarations. Require one definition and one
    # complete row, including the source path.
    value=$(sed -nE "s/^[[:space:]]*(pub )?const ${constant}:[^=]+=[[:space:]]*([^;]+);.*/\2/p" "$repo_root/$file")
    row=$(awk -F'|' -v key=" \`${constant}\` " '$2 == key' "$doc")
    expected="| \`$constant\` | \`$value\` | \`$file\` |"
    if [[ -z "$value" || "$value" == *$'\n'* ]]; then
        echo "nfr sync: expected one definition of $constant in $file" >&2
        errors=$((errors + 1))
    elif [[ "$row" != "$expected" ]]; then
        echo "nfr sync: expected exactly one row in $doc matching $expected" >&2
        errors=$((errors + 1))
    fi
done <<EOF_ANCHORS
$anchors
EOF_ANCHORS

if ((errors)); then
    echo "nfr sync: $errors anchor(s) drifted" >&2
    exit 1
fi
echo "nfr sync: all anchors verified"
