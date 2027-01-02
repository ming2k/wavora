---
id: ADR-0025
title: "Platform isolation, dependency inversion, and per-OS crate boundaries"
status: accepted
date: 2027-01-02
scope: wavora, wavora-os, wavora-platform, wavora-media, wavora-visuals, wavora-app, wavora-ui, platforms
superseded_by: null
negative_knowledge: true
---

# 0025. Platform isolation, dependency inversion, and per-OS crate boundaries

- Status: Accepted
- Date: 2027-01-02
- Deciders: Wavora Maintainers
- Extends: [ADR-0024](0024-desktop-platform-integration.md)
- Extended by: [ADR-0026](0026-portico-boundary-hygiene.md)

---

## Context and Problem Statement

Portico and Optics intentionally own only generic native windowing, input,
presentation, and graphics primitives—not product-level OS integrations, audio
pipeline policies, or graphics backend capability gaps ([ADR-0024](0024-desktop-platform-integration.md)).

Prior to this decision, Wavora's platform-specific logic was scattered across
core cross-platform crates through inline `#[cfg(target_os = ...)]`,
`#[cfg(windows)]`, `#[cfg(unix)]`, and `#[cfg(optics_dxil_kernel)]` directives:

- `crates/wavora-visuals/src/vfx/manager.rs` interleaved 40+ Linux Vulkan and
  Windows DXIL conditional blocks directly inside the shared VFX orchestrator,
  and `crates/wavora-visuals/build.rs` compiled Windows DXIL shaders via
  `naga (hlsl-out)` + `slangc`.
- `crates/wavora-ui/src/runner.rs` and `src/main.rs` embedded OS-specific
  single-instance activation, media-session wiring, Windows bootstrap probes,
  and redundant `#[cfg(windows)]` guards around Portico APIs that are already
  cross-platform no-ops (`portico_window_set_caption_regions`).
- `crates/wavora-media/src/audio.rs` mixed PipeWire socket probing, `pw-dump`
  latency monitoring, and Windows WASAPI sink/recovery logic directly inside
  the cross-platform playback worker.
- `crates/wavora-media/src/library.rs` placed Linux-only `libc::SYS_ioprio_set`
  under `#[cfg(unix)]`, creating a latent compilation break for non-Linux Unix
  targets such as macOS.
- Private file/directory permission helpers were duplicated across
  `wavora-domain`, `wavora-app`, and `wavora-media`.

This scattering destroyed change-impact visibility: a platform compatibility
fix required editing core shared modules, making it impossible to guarantee
from the diff path alone that changes for one OS could not regress another.

## Decision Drivers

- **Blast-radius visibility**: Platform contributors working under
  `platforms/<os>/` must be able to build, debug, and fix platform-specific
  issues with a compiler-backed guarantee that unmodified platforms are
  unaffected.
- **Clean dependency direction (DIP)**: Lower-level domain and engine crates
  must depend only on platform-agnostic abstractions, never on OS-specific
  implementations or SDK quirks.
- **KISS and Occam's Razor**: Apply runtime trait injection only to stateful,
  policy-rich OS subsystems; keep tiny stateless POSIX/Win32 syscall wrappers
  in a minimal compile-time leaf facade rather than threading traits through
  every pure function.
- **Zero SDK duplication**: Never wrap Portico or Optics APIs in redundant OS
  `#[cfg]` blocks when the SDK already provides a cross-platform contract.
- **Mechanically enforced boundary**: Prevent gradual erosion via a fast,
  toolchain-free CI check script rather than relying on code-review memory.

## Decision Outcome

Wavora adopts a three-rule platform architecture combining **Dependency
Inversion (Ports & Adapters)** for stateful subsystems with a **minimal OS
primitives leaf crate**, anchored by a single **Composition Root** in the
`wavora` binary:

1. **SDK-shielded capabilities stay unguarded**: Capabilities already
   abstracted by Portico or Optics (e.g., `portico_window_set_caption_regions`)
   are called unconditionally without app-side OS `#[cfg]` wrappers.
2. **Stateless OS syscall primitives live in `crates/wavora-os`**:
   - Zero internal workspace dependencies; only `libc` on Unix.
   - Exposes OS-agnostic modules `fs` (private dir `0700`, private temp file
     `0600`, parent dir `fsync`, `(dev, ino)` file identity), `uri`
     (`path_to_file_uri` / `file_uri_to_path`), and `thread`
     (`demote_background_thread`, separating `unix` `nice(10)` from `linux`
     `SYS_ioprio_set`).
   - All OS-specific implementations inside `wavora-os` are confined strictly
     to `crates/wavora-os/src/sys/{unix,linux,windows,fallback}.rs`.
   - `wavora-domain` drops `create_private_directory` and remains purely
     domain-model code with zero OS or filesystem APIs.
3. **Stateful OS subsystems use Dependency Inversion into `platforms/<os>/crates/`**:
   - `wavora-media` defines the `AudioOutputDriver` port (`sink_candidates`,
     sink configuration hooks, `is_shared_mixer_sink`, `reopen_on_output_error`,
     `supports_latency_probe`, `probe_output_latency`, `spawn_latency_monitor`)
     with a cross-platform `DefaultAudioOutputDriver`. `OutputLatencySnapshot`
     uses the OS-agnostic `system_ms` field instead of `pipewire_ms`.
   - `wavora-visuals` defines the `VfxGpuBackend` port and
     `VfxBackendCapabilities` (`builtin_gpu`, `external_packs`,
     `multipass_overlay`) with an `UnsupportedVfxBackend` default. The shared
     `Chroma Wave` shader source moves to `assets/shaders/builtin_chroma_wave.wgsl`
     as the single source of truth; `wavora-visuals/build.rs` drops `naga`
     HLSL lowering and `slangc` DXIL compilation.
   - `wavora-platform` becomes a pure contract crate with zero OS dependencies,
     defining `PlatformHost`, `PlatformCapabilities`, `SingleInstance`,
     `SingleInstanceOutcome`, `LaunchRequest`, `MediaSession`, and `NoopHost`.
   - Each target OS owns a self-contained crate inside `platforms/<os>/crates/`
     alongside its packaging, icons, installers, and verification scripts:
     - `platforms/linux/crates/wavora-platform-linux`: `LinuxHost` (MPRIS,
       PipeWire/Pulse audio driver, Vulkan bindless `VfxGpuBackend`,
       `xdg-open`).
     - `platforms/windows/crates/wavora-platform-windows`: `WindowsHost`
       (process bootstrap for WARP & bundled GStreamer plugins, SMTC,
       single-instance activation, WASAPI audio driver + `--check-runtime`,
       D3D12 DXIL `VfxGpuBackend` + `build.rs` + `--check-graphics`,
       `explorer.exe`).
   - The root `wavora` binary is the **single Composition Root**: its
     `Cargo.toml` pulls in `wavora-platform-linux` / `wavora-platform-windows`
     via `[target.'cfg(...)'.dependencies]`, `src/platform.rs` instantiates
     `Box<dyn PlatformHost>`, and injects it into `src/main.rs` and
     `wavora_ui::run(host)`.
   - Platform crates remain workspace members so all platforms share one
     `Cargo.lock` and `[workspace.dependencies]`; each platform crate gates its
     OS-native dependencies and `mod imp` behind `[target.'cfg(...)']` so
     `cargo nextest run --workspace` passes on every host while still running
     platform-neutral protocol unit tests (such as activation coalescing and
     PipeWire JSON parsing) on all hosts.

### Invariants & Behavioral Boundaries

- `[INV-PLAT-01]` **Core crates are free of inline OS branching**: Production
  Rust sources under `crates/` and `src/` must not contain `target_os`,
  `target_family`, `cfg(windows)`, `cfg(unix)`, `cfg_attr(windows|unix, ...)`,
  `std::os::(unix|windows|linux|macos)`, `optics_dxil_kernel`, or core
  `build.rs` `CARGO_CFG_*` OS checks outside the explicit allowlist
  (`crates/wavora-os/src/sys/`, `src/platform.rs`, `src/main.rs`
  `windows_subsystem`, root `build.rs`, and `#[cfg(test)]` modules); core
  `crates/*/Cargo.toml` manifests (excluding `wavora-os`) must not declare any
  target-gated dependencies or OS-native crates. Enforced mechanically by
  `scripts/check-platform-isolation.sh` (and its regression suite
  `scripts/tests/check-platform-isolation.sh`) in CI.
- `[INV-PLAT-02]` **Target-gated binary link isolation**: The `wavora` binary
  links only the active target's `platforms/<os>/crates/wavora-platform-<os>`
  crate via Cargo `[target.'cfg(...)'.dependencies]`. Changes confined to
  `platforms/<os>/` cannot alter compiled production binaries of any other OS.
  Enforced by `Cargo.toml` dependency structure and `.github/CODEOWNERS`.

## Consequences

### Positive
- Reviewing a platform compatibility PR is immediate: diffs confined to
  `platforms/<os>/**` have zero blast radius on other operating systems.
- `wavora-visuals`, `wavora-media`, `wavora-app`, `wavora-ui`, and
  `src/main.rs` are cleanly readable, OS-agnostic, and directly testable with
  `NoopHost` / mock drivers.
- Adding a new OS (such as macOS or Android) follows one explicit template
  (`platforms/<os>/crates/wavora-platform-<os>`) without hunting for inline
  `#[cfg]` branches across 7+ crates.
- Temporary SDK capability gaps (such as Optics Vulkan vs D3D12 compute) stay
  behind `VfxGpuBackend` and can be deleted cleanly once Optics unifies
  cross-backend compute.

### Negative / Trade-offs
- Adds 3 small workspace crates (`wavora-os`, `wavora-platform-linux`,
  `wavora-platform-windows`) and trait dispatch at startup/frame boundaries.
  Dynamic dispatch cost is negligible (called once per frame or audio event,
  never in inner PCM/pixel loops).
- Cross-platform contract changes require touching a trait in `crates/` plus
  each platform crate under `platforms/<os>/crates/`, which is intentional
  because contract changes affect all platforms.

## Rejected Alternatives & Negative Knowledge

### Single mega `wavora-platform` crate owning audio, visuals, and desktop hooks (Rejected)
- **Why considered**: Putting every OS `#[cfg]` inside one crate sounds
  simpler on paper.
- **Why rejected**: Creates immediate dependency cycles and dependency bloat
  (`wavora-media` and `wavora-visuals` sit below `wavora-app`, while desktop
  sessions sit above `wavora-app`), and still mixes Linux and Windows code in
  one `Cargo.toml` and crate graph.

### Runtime trait DIP for tiny POSIX/Win32 syscall helpers (Rejected)
- **Why considered**: Uniformly injecting an `OsFs` trait everywhere would
  avoid creating `wavora-os`.
- **Why rejected**: Forces threading `&dyn OsFs` through pure domain/storage
  helpers, SQLite catalog open paths, artwork CAS writers, and CLI commands for
  ~150 lines of stable syscall wrappers, violating KISS with no isolation gain
  over a leaf crate whose `sys/<os>.rs` files are already physically separated.

### Excluding platform crates from the root Cargo workspace (Rejected)
- **Why considered**: Would prevent `cargo check --workspace` from compiling
  non-host platform crates altogether.
- **Why rejected**: Splits `Cargo.lock` and `[workspace.dependencies]`,
  breaking single-lockfile SDK pinning (`tests/optics_pin.rs`) and disabling
  host-independent protocol unit tests (such as Windows activation bursts and
  PipeWire `pw-dump` parsing) in Linux CI.

## Verification

- `bash scripts/check-platform-isolation.sh` verifies `[INV-PLAT-01]` in
  `.github/workflows/checks.yml` without requiring a Rust toolchain.
- `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo nextest run --workspace`, and `cargo test --doc --workspace` verify
  all shared contracts, OS primitives, and host platform implementations.
- `dbus-run-session -- env WAVORA_PRIVATE_BUS=1 cargo nextest run -p wavora-platform-linux --lib --run-ignored only -E 'test(mpris::tests::private_bus)'`
  verifies Linux MPRIS integration in `.github/workflows/linux.yml`.
- `.github/workflows/windows.yml` verifies Windows DXIL compilation,
  `--check-runtime`, `--check-graphics`, SMTC, activation, and packaging.
