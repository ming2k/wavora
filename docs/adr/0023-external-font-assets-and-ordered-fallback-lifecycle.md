---
id: ADR-0023
title: "Sidecar Font Assets, Ordered Offline Fallback, and Active-Set Font Lifecycle"
status: accepted
date: 2026-12-29
scope: fonts/wavora-fonts, visuals/wavora-visuals, ui/wavora-ui, packaging/release
superseded_by: null
negative_knowledge: true
---

# 0023. Sidecar Font Assets, Ordered Offline Fallback, and Active-Set Font Lifecycle

- Status: Accepted
- Date: 2026-12-29
- Deciders: Wavora Maintainers
- Amends: [ADR-0018](0018-typography.md)

---

## Context and Problem Statement

Shipping [ADR-0018](0018-typography.md) in Wavora 0.0.28 delivered deterministic
offline Latin + Simplified Chinese typography, but embedding the full 17.77 MiB
`NotoSansSC-Variable.ttf` and 1.20 MiB `CormorantGaramond-Variable.ttf` inside
the ELF executable via `include_bytes!` combined with Optics' pre-ADR-0228
append-only font registration exposed four structural weaknesses:

1. **Executable and Build-Artifact Bloat**: Static `.rodata` embedding doubled
   the release executable from ~19.3 MB to ~40.4 MB, ballooned
   `libwavora_fonts.rlib` to 92 MB, and forced release archives (`tar.gz`) from
   7.6 MB to 20.2 MB.
2. **Broken Packaging Economics for Flatpak and Linux Distributions**:
   - Flatpak's OSTree deduplicates and delta-skips at the **individual file**
     level. Gluing unmodified upstream fonts into the main binary prevented
     zero-byte font skips on Wavora upgrades and cross-app OSTree hardlink
     deduplication.
   - Distribution packagers (AUR, Debian, Fedora) could not symlink or unbundle
     system `noto-fonts-cjk` without patching Rust source code.
3. **Unbounded Slot/Memory Retention and Missing Offline Fallback Chains**:
   - `wavora-ui`'s `Registry` eagerly registered `NotoSansSC` even when all
     roles used `Source::System`, and could never unregister superseded custom
     families within a session (hitting Optics' 16-slot ceiling during live
     font browsing and retaining ~17.8 MB copies per unused face).
   - Non-CJK custom faces could not chain through bundled `NotoSansSC` before
     host Fontconfig in Optics UI or `cosmic-text` VFX lyrics.
4. **Raw PostScript Picker Labels and Hangul Coverage**:
   - Settings displayed raw PostScript names (e.g. `NotoSansCJKsc-Regular`)
     instead of human-readable font names.
   - `display_needs_sans()` did not cover Korean Hangul (`U+1100..=U+11FF`,
     `U+AC00..=U+D7AF`) for stage titles using `CormorantGaramond`.

## Decision Drivers

- Keep Wavora's official Linux release archive 100% offline and zero-config.
- Keep the `wavora` executable lean and free of large static media blobs.
- Align asset layout with FHS/XDG/Flatpak OSTree and Linux distribution
  unbundling conventions.
- Keep framework mechanism in Optics (Optics ADR-0228) and typography policy
  plus asset distribution in Wavora.
- Minimize download size without sacrificing offline CJK coverage.

## Decision Outcome

### 1. Sidecar Read-Only Font Assets (`wavora-fonts` + `scripts/package-release.sh`)

Remove `include_bytes!` from `crates/wavora-fonts/src/lib.rs` and ship
`NotoSansSC-Variable.ttf` and `CormorantGaramond-Variable.ttf` as read-only
sidecar files under `share/wavora/fonts/<family>/`.

`wavora-fonts` resolves sidecar fonts lazily on first use (cached once in
process-wide `OnceLock`s, or overridden per `Catalog::with_assets_dir` in
tests) in deterministic order:

1. `WAVORA_FONTS_DIR` (explicit override for packagers or tests)
2. `<current_exe_dir>/../share/wavora/fonts` (unpacked release tarball,
   Flatpak `/app/share/wavora/fonts`, `/usr/local/share/wavora/fonts`,
   `/usr/share/wavora/fonts`)
3. `$XDG_DATA_DIRS` entries (`<dir>/wavora/fonts`, defaulting to
   `/usr/local/share:/usr/share`)
4. Development/test checkout path (`CARGO_MANIFEST_DIR/../../assets/fonts`,
   strictly gated behind `#[cfg(any(debug_assertions, test))]` so shipped
   release binaries never embed or probe the builder's source tree)

Every sidecar read is bounded (`<= 64 MiB`) and parsed via `ttf-parser`.
`Face::has_bundled()` and `Face::has_display()` check file presence via
`fs::metadata` without reading bytes into memory, so opening Settings in
`Source::System` mode incurs zero font disk I/O. When sidecar files are
intentionally absent (unbundled distro install or bare binary),
`Face::bundled()` and `Face::display()` return `None` and degrade quietly to
system sans/serif without triggering a false user-font missing warning. Pure
`Source::System` configurations leave `Resolved.fallback == None` and never
touch disk.

### 2. Active-Set Lifecycle and Ordered Fallback Chains (`wavora-ui` + `wavora-visuals`)

Adopt Optics ADR-0228 (`portico_ui_unregister_font_family` and chained custom
`fallback` handles):

- `wavora-ui`'s `fonts::Registry` reconciles registered custom families to the
  exact active set of `Resolved` on each frame, unregistering unused custom
  families before registering new ones. Previewing arbitrary numbers of fonts
  within one session never exhausts Optics' 16 active family slots and keeps
  live custom font memory bounded.
- When `Resolved.fallback` is present (`Source::Bundled`), every non-bundled
  custom role registers with `fallback = bundled_handle` so Optics shapes
  `Custom -> Bundled Noto Sans SC -> System` natively without splitting
  HarfBuzz clusters.
- `wavora-visuals`'s `VfxLyricRasterizer` wires a `WavoraFallback`
  implementation of `cosmic_text::Fallback` prepending `"Wavora Sans"` ahead of
  `PlatformFallback` whenever `Resolved.fallback` is present, keeping native UI
  and shader text fallback ordering aligned.
- `display_needs_sans()` retains whole-line editorial baseline switching for
  `Source::Display` on stage titles and extends coverage to Korean Hangul
  (`U+1100..=U+11FF`, `U+3130..=U+318F`, `U+AC00..=U+D7AF`).

### 3. Human-Readable Installed Font Labels (`wavora-fonts` + `wavora-ui`)

Persist `Source::Installed(post_script_name)` unchanged for stable config
compatibility, while formatting human-readable display names (`Family [Weight]
[Style]`, disambiguated with `(<post_script_name>)` on collision) in
`Catalog::installed()`. Settings search matches both the display label and the
PostScript name.

### 4. Lean Release Packaging (`Cargo.toml` + `scripts/package-release.sh` + `.github/workflows/release.yml`)

- Switch `[profile.release]` from `strip = "debuginfo"` to `strip = "symbols"`
  so shipped binaries drop ~2.7 MB of `.symtab`/`.strtab` overhead.
- Switch official Linux release archives from `.tar.gz` to `.tar.xz`, cutting
  the complete offline archive (binary + sidecar fonts + metadata + licenses)
  from ~20.2 MB to ~13 MB while verifying both sidecar fonts and both `OFL.txt`
  files via `cmp` during packaging.

### Invariants & Behavioral Boundaries

- `[INV-FONT-01] No Static Font Blobs in Binary`: `wavora-fonts` must load
  bundled typefaces lazily from sidecar files, never via `include_bytes!`, and
  must degrade cleanly to system fonts when sidecar files are absent. Verified
  by `unbundled_sidecar_dir_degrades_gracefully_without_false_missing_warning`
  and `pure_system_roles_avoid_loading_bundled_fallback`.
- `[INV-FONT-02] Bounded Active Custom Family Set`: `wavora-ui`'s
  `fonts::Registry` must unregister unused custom families when `Resolved`
  changes so active Optics slots stay bounded across unbounded font previews.
  Verified by `registry_skips_bundled_on_system_mode_and_reclaims_slots_across_previews`.

## Consequences

### Positive
- The stripped release binary drops from ~40.4 MB to ~18–21 MB;
  `libwavora_fonts.rlib` drops from 92 MB to < 1 MB.
- Official offline Linux release archive drops from ~20.2 MB (`.tar.gz`) to
  ~13 MB (`.tar.xz`) with zero loss of CJK glyph coverage.
- Flatpak OSTree receives zero-byte font updates across Wavora releases and
  automatic cross-app deduplication for the unmodified upstream Google Fonts
  files; distro packagers can unbundle or symlink `share/wavora/fonts/`
  without source patches.
- Custom Latin or display fonts gain deterministic offline CJK fallback in both
  Optics UI and `cosmic-text` VFX lyrics.

### Negative / Trade-offs
- Moving only `bin/wavora` without `share/wavora/fonts/` falls back to host
  system fonts instead of carrying bundled fonts inside the single file.
  Mitigated by shipping the full `bin/` + `share/` prefix in the release
  tarball and documenting `share/wavora/fonts/` in the install manifest.
- Release crash dumps on end-user systems omit local ELF symbol tables due to
  `strip = "symbols"`; debug and CI test builds retain full debug info.

## Rejected Alternatives & Negative Knowledge

### Subsetting `NotoSansSC-Variable.ttf` (Rejected)
- **Why considered**: Reducing the 17.77 MiB font file directly.
- **Why rejected**: Music titles, artists, and lyrics routinely contain rare
  ideographs, Traditional Chinese, and Japanese kanji. Subsetting trades minor
  archive savings for permanent tofu boxes and breaks OSTree cross-app hash
  deduplication against unmodified upstream Google Fonts files.

### On-Demand Network Font Download (Rejected)
- **Why considered**: Shipping an ~8 MB base archive and fetching CJK fonts on
  first launch.
- **Why rejected**: Violates Wavora's offline-first local-only contract,
  introduces network failure states on first run, and requires hosting/verifying
  remote font mirrors.

### Relying Exclusively on Host System Fonts (Rejected)
- **Why considered**: Avoiding bundled font shipping altogether.
- **Why rejected**: Flatpak runtimes (`org.freedesktop.Platform`,
  `org.gnome.Platform`, `org.kde.Platform`) ship zero CJK fonts and no shared
  font extension point, and minimal Linux installs frequently lack CJK fonts or
  consistent Fontconfig rules.

## Verification

- Optics: `libs/text/tests/test_text_lifecycle.c` and `meson test -C build`
- Portico:
  `crates/portico-ui/tests/custom_fonts.rs` and `meson test -C build`
- `wavora-fonts`: `cargo nextest run -p wavora-fonts --lib`
- `wavora-visuals`: `cargo nextest run -p wavora-visuals --lib -E 'test(typography)'`
- `wavora-ui`: `cargo nextest run -p wavora-ui --lib -E 'test(typography) | test(registry_skips)'`
- Packaging: `scripts/package-release.sh` round-trip check verifying binary
  cleanliness (no embedded workspace checkout path, static Optics linkage),
  sidecar fonts, OFL licenses, and isolated CLI execution.
