#!/usr/bin/env bash
# Platform isolation guard (ADR-0025 `[INV-PLAT-01]` & `[INV-PLAT-02]`):
# 1. Production Rust sources under `crates/` and `src/` must not contain inline
#    OS conditional compilation (`target_os`, `target_family`, `cfg(windows)`,
#    `cfg(unix)`, `cfg_attr`, `optics_dxil_kernel`, `std::os::*`, or
#    `CARGO_CFG_*` in crate build scripts) outside explicit allowlisted
#    boundaries (`crates/wavora-os/src/sys/`, `src/platform.rs`, `src/main.rs`
#    line 1 `windows_subsystem`, and `#[cfg(test)]` modules).
# 2. Core crate manifests (`crates/*/Cargo.toml`, excluding `wavora-os`) must
#    not declare target-gated `[dependencies]`, `[build-dependencies]`, or
#    `[dev-dependencies]`, nor depend on OS-native crates (`windows`, `libc`,
#    `mpris-server`).
# 3. Root `Cargo.toml` must depend on `wavora-platform-<os>` crates strictly
#    under matching `[target.'cfg(...)'.dependencies]` tables, never in
#    unconditional `[dependencies]`.
#
# Optional argument: repository root to check (defaults to this repo).
set -euo pipefail

repo_root="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"

python3 - "$repo_root" <<'PYTHON'
from pathlib import Path
import re
import sys
import tomllib

root = Path(sys.argv[1])
errors: list[str] = []

OS_CFG_RE = re.compile(
    r"\b(?:target_os|target_family|optics_dxil_kernel)\b"
    r"|\b(?:cfg!?|cfg_attr)\s*\([^)]*\b(?:windows|unix)\b"
    r"|\bstd::os::(?:unix|windows|linux|macos)\b"
    r"|\bCARGO_CFG_(?:TARGET_OS|TARGET_FAMILY|WINDOWS|UNIX)\b"
)

FORBIDDEN_CORE_CRATES = {"windows", "windows-sys", "libc", "mpris-server"}

ALLOW_RS = {
    "src/platform.rs",
}

def strip_comments_and_strings(source: str) -> str:
    """Remove comments and string literals while keeping line counts intact."""
    out: list[str] = []
    i = 0
    n = len(source)
    block_depth = 0
    while i < n:
        ch = source[i]
        nxt = source[i + 1] if i + 1 < n else ""
        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                out.append("  ")
                i += 2
            elif ch == "*" and nxt == "/":
                block_depth -= 1
                out.append("  ")
                i += 2
            else:
                out.append("\n" if ch == "\n" else " ")
                i += 1
            continue
        if ch == "/" and nxt == "/":
            while i < n and source[i] != "\n":
                out.append(" ")
                i += 1
            continue
        if ch == "/" and nxt == "*":
            block_depth = 1
            out.append("  ")
            i += 2
            continue
        # Raw string literals r"...", r#"..."#
        if ch == "r" and nxt in ('"', "#"):
            j = i + 1
            hashes = 0
            while j < n and source[j] == "#":
                hashes += 1
                j += 1
            if j < n and source[j] == '"':
                out.append(" " * (j - i + 1))
                i = j + 1
                closing = '"' + "#" * hashes
                while i < n:
                    if source.startswith(closing, i):
                        out.append(" " * len(closing))
                        i += len(closing)
                        break
                    out.append("\n" if source[i] == "\n" else " ")
                    i += 1
                continue
        if ch == '"':
            out.append(" ")
            i += 1
            while i < n:
                c = source[i]
                if c == "\\" and i + 1 < n:
                    out.append(" ")
                    out.append("\n" if source[i + 1] == "\n" else " ")
                    i += 2
                    continue
                out.append("\n" if c == "\n" else " ")
                i += 1
                if c == '"':
                    break
            continue
        out.append(ch)
        i += 1
    return "".join(out)

def strip_cfg_test_items(source: str) -> str:
    """Blank out items annotated with `#[cfg(test)]` while preserving line numbers."""
    lines = source.splitlines(keepends=True)
    result = list(lines)
    i = 0
    n = len(lines)
    while i < n:
        if re.match(r"^\s*#\[cfg\(test\)\]\s*$", lines[i]):
            result[i] = "\n"
            i += 1
            brace_depth = 0
            seen_brace = False
            while i < n:
                line = lines[i]
                result[i] = "\n"
                opens = line.count("{")
                closes = line.count("}")
                if opens > 0:
                    seen_brace = True
                brace_depth += opens - closes
                i += 1
                if seen_brace and brace_depth <= 0:
                    break
                if not seen_brace and line.rstrip().endswith(";"):
                    break
            continue
        i += 1
    return "".join(result)

def is_test_only_file(rel: str) -> bool:
    parts = Path(rel).parts
    return "tests" in parts or rel.endswith("/tests.rs")

# 1. Check production Rust sources under crates/ and src/.
for base in (root / "crates", root / "src"):
    if not base.exists():
        continue
    for path in sorted(base.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel in ALLOW_RS or rel.startswith("crates/wavora-os/src/sys/") or is_test_only_file(rel):
            continue
        raw = path.read_text("utf-8")
        # For crate build.rs scripts we inspect raw string contents for
        # CARGO_CFG_* env lookups; for regular code we strip strings to ignore
        # prose/help text while preserving comment stripping.
        is_build_script = path.name == "build.rs"
        cleaned = strip_cfg_test_items(strip_comments_and_strings(raw))
        for lineno, line in enumerate(cleaned.splitlines(), start=1):
            if rel == "src/main.rs" and lineno == 1 and "windows_subsystem" in line:
                continue
            if OS_CFG_RE.search(line):
                orig = raw.splitlines()[lineno - 1].strip()
                errors.append(
                    f"[INV-PLAT-01] {rel}:{lineno}: inline OS cfg outside platform boundary: {orig}"
                )
        if is_build_script:
            for lineno, raw_line in enumerate(raw.splitlines(), start=1):
                code_part = raw_line.split("//", 1)[0]
                if re.search(r"CARGO_CFG_(?:TARGET_OS|TARGET_FAMILY|WINDOWS|UNIX)", code_part):
                    errors.append(
                        f"[INV-PLAT-01] {rel}:{lineno}: OS check in core build.rs: {raw_line.strip()}"
                    )

# 2. Check core crate Cargo.toml manifests for target-gated or OS-native deps.
if (root / "crates").exists():
    for manifest_path in sorted((root / "crates").glob("*/Cargo.toml")):
        rel = manifest_path.relative_to(root).as_posix()
        if rel == "crates/wavora-os/Cargo.toml":
            continue
        data = tomllib.loads(manifest_path.read_text("utf-8"))
        for target_expr, section in data.get("target", {}).items():
            for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
                if section.get(kind):
                    errors.append(
                        f"[INV-PLAT-01] {rel}: disallowed target-gated `{kind}` under `[target.{target_expr}]`"
                    )
        for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
            for dep_name in data.get(kind, {}):
                if dep_name in FORBIDDEN_CORE_CRATES or dep_name.startswith("wavora-platform-"):
                    errors.append(
                        f"[INV-PLAT-01] {rel}: disallowed OS-specific dependency `{dep_name}` in `[{kind}]`"
                    )

# 3. Check root Cargo.toml target-gating for platform crates `[INV-PLAT-02]`.
root_manifest = tomllib.loads((root / "Cargo.toml").read_text("utf-8"))
unconditional_deps = root_manifest.get("dependencies", {})
for dep in unconditional_deps:
    if dep.startswith("wavora-platform-"):
        errors.append(
            f"[INV-PLAT-02] Cargo.toml: `{dep}` must be target-gated, not in unconditional `[dependencies]`"
        )

expected_targets = {
    'cfg(target_os = "linux")': "wavora-platform-linux",
    "cfg(windows)": "wavora-platform-windows",
}
targets = root_manifest.get("target", {})
for cfg_expr, crate_name in expected_targets.items():
    deps = targets.get(cfg_expr, {}).get("dependencies", {})
    if crate_name not in deps:
        errors.append(
            f"[INV-PLAT-02] Cargo.toml: expected `{crate_name}` under `[target.'{cfg_expr}'.dependencies]`"
        )

if errors:
    for err in errors:
        print(f"platform isolation: {err}", file=sys.stderr)
    print(
        f"platform isolation: FAILED ({len(errors)} violation(s); see docs/adr/0025-platform-isolation-and-dip-boundaries.md)",
        file=sys.stderr,
    )
    sys.exit(1)

print("platform isolation: OK ([INV-PLAT-01] & [INV-PLAT-02] verified)")
PYTHON
