#!/usr/bin/env bash
# Regression test for `scripts/check-platform-isolation.sh`: verifies that the
# guard accepts the clean repository and rejects every disallowed OS leak class.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
guard="$repo_root/scripts/check-platform-isolation.sh"

# 1. Live repository must pass.
bash "$guard" "$repo_root" >/dev/null

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

seed_clean() {
    rm -rf "$tmp/case"
    mkdir -p "$tmp/case/src" "$tmp/case/crates/wavora-core/src" "$tmp/case/crates/wavora-os/src/sys"
    cat > "$tmp/case/Cargo.toml" <<'EOF'
[package]
name = "wavora"
version = "0.0.1"
edition = "2024"

[dependencies]
wavora-core = { path = "crates/wavora-core" }

[target.'cfg(target_os = "linux")'.dependencies]
wavora-platform-linux = { path = "platforms/linux/crates/wavora-platform-linux" }

[target.'cfg(windows)'.dependencies]
wavora-platform-windows = { path = "platforms/windows/crates/wavora-platform-windows" }
EOF
    cat > "$tmp/case/src/main.rs" <<'EOF'
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
fn main() {}
EOF
    cat > "$tmp/case/src/platform.rs" <<'EOF'
#[cfg(target_os = "linux")]
pub fn host() {}
EOF
    cat > "$tmp/case/crates/wavora-core/Cargo.toml" <<'EOF'
[package]
name = "wavora-core"
version = "0.0.1"
edition = "2024"
EOF
    cat > "$tmp/case/crates/wavora-core/src/lib.rs" <<'EOF'
pub fn ok() {}
EOF
    cat > "$tmp/case/crates/wavora-os/Cargo.toml" <<'EOF'
[package]
name = "wavora-os"
version = "0.0.1"
edition = "2024"

[target.'cfg(unix)'.dependencies]
libc = "0.2"
EOF
    cat > "$tmp/case/crates/wavora-os/src/sys/unix.rs" <<'EOF'
#[cfg(unix)]
pub fn ok() {}
EOF
}

expect_fail() {
    local label="$1"
    if bash "$guard" "$tmp/case" >/dev/null 2>&1; then
        echo "check-platform-isolation test FAILED: expected rejection for: $label" >&2
        exit 1
    fi
}

seed_clean
bash "$guard" "$tmp/case" >/dev/null

# Case 1: inline #[cfg(windows)] in core crate
seed_clean
printf '#[cfg(windows)]\npub fn bad() {}\n' > "$tmp/case/crates/wavora-core/src/lib.rs"
expect_fail "inline #[cfg(windows)] in core crate"

# Case 2: #[cfg_attr(unix, ...)] in core crate
seed_clean
printf '#[cfg_attr(unix, allow(dead_code))]\npub fn bad() {}\n' > "$tmp/case/crates/wavora-core/src/lib.rs"
expect_fail "inline #[cfg_attr(unix, ...)] in core crate"

# Case 3: direct std::os::unix import in core crate
seed_clean
printf 'use std::os::unix::fs::PermissionsExt;\n' > "$tmp/case/crates/wavora-core/src/lib.rs"
expect_fail "std::os::unix import in core crate"

# Case 4: CARGO_CFG_TARGET_OS check in core build.rs
seed_clean
printf 'fn main() { let _ = std::env::var("CARGO_CFG_TARGET_OS"); }\n' > "$tmp/case/crates/wavora-core/build.rs"
expect_fail "CARGO_CFG_TARGET_OS in core build.rs"

# Case 5: target-gated dev-dependency in core Cargo.toml
seed_clean
cat >> "$tmp/case/crates/wavora-core/Cargo.toml" <<'EOF'

[target.'cfg(windows)'.dev-dependencies]
wavora-platform-windows = { path = "../../platforms/windows/crates/wavora-platform-windows" }
EOF
expect_fail "target-gated dev-dependency in core Cargo.toml"

# Case 6: OS-native crate dependency in core Cargo.toml
seed_clean
cat >> "$tmp/case/crates/wavora-core/Cargo.toml" <<'EOF'

[dependencies]
libc = "0.2"
EOF
expect_fail "libc dependency in core Cargo.toml"

# Case 7: unconditional wavora-platform-windows in root Cargo.toml
seed_clean
cat > "$tmp/case/Cargo.toml" <<'EOF'
[package]
name = "wavora"
version = "0.0.1"
edition = "2024"

[dependencies]
wavora-platform-windows = { path = "platforms/windows/crates/wavora-platform-windows" }

[target.'cfg(target_os = "linux")'.dependencies]
wavora-platform-linux = { path = "platforms/linux/crates/wavora-platform-linux" }

[target.'cfg(windows)'.dependencies]
wavora-platform-windows = { path = "platforms/windows/crates/wavora-platform-windows" }
EOF
expect_fail "unconditional wavora-platform-windows in root Cargo.toml"

echo "Platform isolation guard tests passed."
