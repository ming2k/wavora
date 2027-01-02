//! VFX pack manifest parsing, XDG discovery, `.wvfx` archive loading, and
//! directory mtime tracking for development hot-reload (ADR-0010).

use crate::vfx::conditioning::{
    AudioConditioningConfig, DEFAULT_ONSET_SENSITIVITY, DEFAULT_SMOOTHING,
    DEFAULT_SPECTRUM_SPATIAL_SMOOTH, DEFAULT_SPECTRUM_TILT, VfxConditioningOverrides,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Current VFX Pack manifest schema version.
pub const VFX_MANIFEST_SCHEMA: u32 = 1;

/// Current Host↔Shader ABI version for precompiled SPIR-V (`.spv`) packs.
pub const VFX_SHADER_ABI_VERSION: u32 = 1;

/// Maximum number of user-tunable parameter sliders a pack may declare.
pub const MAX_VFX_PARAMS: usize = 8;

/// Maximum WGSL source size accepted from a VFX pack (512 KiB).
pub const MAX_SHADER_SOURCE_BYTES: usize = 512 * 1024;

/// Maximum precompiled SPIR-V binary size accepted from a VFX pack (4 MiB).
pub const MAX_SHADER_SPIRV_BYTES: usize = 4 * 1024 * 1024;

/// Environment variable overriding/augmenting the VFX pack directory during
/// local development (enables live hot-reload on save).
pub const WAVORA_VFX_DIR_ENV: &str = "WAVORA_VFX_DIR";

/// Dual-track shader format supported by the VFX runtime:
/// - [`ShaderFormat::Wgsl`]: built-in high-level source language compiled
///   in-process via `naga` with automatic Wavora prelude/epilogue wrapping.
/// - [`ShaderFormat::Spirv`]: universal precompiled SPIR-V bytecode produced by
///   any frontend (Slang, HLSL, GLSL, Rust-GPU, WGSL, etc.) and validated
///   in-process against the Wavora VFX ABI v1 before GPU submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderFormat {
    Wgsl,
    Spirv,
}

impl ShaderFormat {
    /// Infers the shader format from a file extension.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "wgsl" => Some(Self::Wgsl),
            "spv" => Some(Self::Spirv),
            _ => None,
        }
    }
}

/// Loaded shader payload ready for [`crate::vfx::compiler::prepare_vfx_shader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfxShaderAsset {
    /// UTF-8 WGSL source code (compiled in-process via `naga`).
    Wgsl(String),
    /// Raw little-endian SPIR-V bytecode (validated in-process via `naga`).
    Spirv(Vec<u8>),
}

/// One user-tunable parameter slider declared by a VFX pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxParamSpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub default: f32,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "default_param_max")]
    pub max: f32,
}

const fn default_shader_abi() -> u32 {
    VFX_SHADER_ABI_VERSION
}

const fn default_param_max() -> f32 {
    1.0
}

const fn default_render_scale() -> f32 {
    0.75
}

const fn default_smoothing() -> f32 {
    crate::vfx::conditioning::DEFAULT_SMOOTHING
}

/// Horizontal anchor alignment within the presentation safe area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlignX {
    #[default]
    Start,
    Center,
    End,
}

/// Vertical anchor alignment within the presentation safe area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlignY {
    Start,
    #[default]
    Center,
    End,
}

/// Macro layout mode for the immersive Lyrics / VFX presentation surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresentationLayout {
    /// Two-column split (now-playing card + lyrics; Zen centered when no lyrics).
    #[default]
    Split,
    /// Full-bleed canvas with floating overlay elements.
    Overlay,
    /// Pure cinema mode (all presentation elements hidden by default).
    Cinema,
}

/// Default dock surface opacity (`0.2..=1.0`).
pub const DOCK_DECK_DEFAULT_OPACITY: f32 = 0.82;
/// Minimum allowed dock surface opacity.
pub const DOCK_DECK_MIN_OPACITY: f32 = 0.20;

/// Style-specific configuration for the borderless, weightless `airy` deck
/// (`[presentation.deck] style = "airy"`).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiryDeckConfig {
    /// Show the floating album artwork card above track metadata.
    pub cover: bool,
    /// Show the track title and artist metadata.
    pub track: bool,
    /// Show the hairline timeline scrubber (with hover time reveal).
    pub progress: bool,
    /// Show the frameless transport buttons (previous / play-pause / next).
    pub controls: bool,
    /// Use editorial display serif typography (`false` uses clean sans-serif).
    pub serif: bool,
}

impl Default for AiryDeckConfig {
    fn default() -> Self {
        Self {
            cover: true,
            track: true,
            progress: true,
            controls: true,
            serif: true,
        }
    }
}

impl AiryDeckConfig {
    /// Returns `true` when at least one visual sub-element will actually render.
    #[must_use]
    pub const fn has_visible_content(self, has_artwork: bool) -> bool {
        (self.cover && has_artwork) || self.track || self.progress || self.controls
    }
}

/// Style-specific configuration for the translucent floating `dock` deck
/// (`[presentation.deck] style = "dock"`).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockDeckConfig {
    /// Show a compact album artwork thumbnail on the left of the dock.
    pub cover: bool,
    /// Show the compact track title and artist on the left of the dock.
    pub track: bool,
    /// Show the hairline scrubber underneath the transport buttons.
    pub progress: bool,
    /// Show the playback transport buttons (previous / play-pause / next).
    pub controls: bool,
    /// Translucent dock surface opacity (`0.2..=1.0`).
    pub opacity: f32,
}

impl Default for DockDeckConfig {
    fn default() -> Self {
        Self {
            cover: true,
            track: true,
            progress: true,
            controls: true,
            opacity: DOCK_DECK_DEFAULT_OPACITY,
        }
    }
}

impl DockDeckConfig {
    /// Returns `true` when at least one visual sub-element will actually render.
    #[must_use]
    pub const fn has_visible_content(self, has_artwork: bool) -> bool {
        (self.cover && has_artwork) || self.track || self.progress || self.controls
    }

    /// Returns a sanitized copy with `opacity` clamped to safe bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let opacity = if self.opacity.is_finite() {
            self.opacity.clamp(DOCK_DECK_MIN_OPACITY, 1.0)
        } else {
            DOCK_DECK_DEFAULT_OPACITY
        };
        Self { opacity, ..self }
    }
}

/// Built-in now-playing deck scheme combining cover artwork, track metadata,
/// progress scrubber, and playback transport (`[presentation.deck]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeckStyle {
    /// Borderless, weightless deck that blends directly into the VFX canvas.
    Airy(AiryDeckConfig),
    /// Compact translucent floating dock bar.
    Dock(DockDeckConfig),
    /// Rendered by the VFX pack itself (host restores `Airy` on GPU fallback).
    Custom,
    /// Intentionally hidden.
    Hidden,
}

impl Default for DeckStyle {
    fn default() -> Self {
        Self::Airy(AiryDeckConfig::default())
    }
}

impl DeckStyle {
    /// Returns `true` when the host UI renders visible deck chrome.
    #[must_use]
    pub const fn is_host_rendered(self, has_artwork: bool) -> bool {
        match self {
            Self::Airy(cfg) => cfg.has_visible_content(has_artwork),
            Self::Dock(cfg) => cfg.has_visible_content(has_artwork),
            Self::Custom | Self::Hidden => false,
        }
    }

    /// Returns a sanitized copy with numeric parameters clamped.
    #[must_use]
    pub fn clamped(self) -> Self {
        match self {
            Self::Dock(cfg) => Self::Dock(cfg.clamped()),
            other => other,
        }
    }
}

/// Visual style for the timed lyrics slot (`presentation.lyrics`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricsStyle {
    /// Synchronized scrolling 2D lyrics stream.
    #[default]
    Scroll,
    /// Rendered by the VFX pack itself via `iLyric*` textures (host restores
    /// `Scroll` on GPU fallback).
    Custom,
    /// Intentionally hidden.
    Hidden,
}

/// Bounds for pack-configured presentation placement.
pub const PRESENTATION_MIN_WIDTH: f32 = 180.0;
pub const PRESENTATION_MAX_WIDTH: f32 = 720.0;
pub const PRESENTATION_DEFAULT_AIRY_WIDTH: f32 = 340.0;
pub const PRESENTATION_DEFAULT_DOCK_WIDTH: f32 = 540.0;
pub const PRESENTATION_DEFAULT_COMPACT_DOCK_WIDTH: f32 = 320.0;
pub const PRESENTATION_DEFAULT_DETACHED_LYRICS_WIDTH: f32 = 480.0;
pub const PRESENTATION_MAX_OFFSET_X: f32 = 400.0;
pub const PRESENTATION_MAX_OFFSET_Y: f32 = 300.0;

/// Declarative elastic placement for the stage deck or lyrics slot:
/// 9-point anchor (`align_x` × `align_y`), pixel offsets, and elastic `max_width`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotPlacement {
    pub align_x: AlignX,
    pub align_y: AlignY,
    pub offset_x: f32,
    pub offset_y: f32,
    /// Optional elastic maximum width in logical pixels (`None` uses the
    /// element's responsive default).
    pub max_width: Option<f32>,
}

impl Default for SlotPlacement {
    fn default() -> Self {
        Self::default_for_layout(PresentationLayout::Split)
    }
}

impl SlotPlacement {
    /// Returns the idiomatic default deck placement for a given [`PresentationLayout`].
    #[must_use]
    pub const fn default_for_layout(layout: PresentationLayout) -> Self {
        match layout {
            PresentationLayout::Overlay => Self {
                align_x: AlignX::Center,
                align_y: AlignY::End,
                offset_x: 0.0,
                offset_y: 0.0,
                max_width: None,
            },
            PresentationLayout::Split | PresentationLayout::Cinema => Self {
                align_x: AlignX::Start,
                align_y: AlignY::Center,
                offset_x: 0.0,
                offset_y: 0.0,
                max_width: None,
            },
        }
    }

    /// Returns a sanitized copy with all numeric fields finite and within safe bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let offset_x = if self.offset_x.is_finite() {
            self.offset_x
                .clamp(-PRESENTATION_MAX_OFFSET_X, PRESENTATION_MAX_OFFSET_X)
        } else {
            0.0
        };
        let offset_y = if self.offset_y.is_finite() {
            self.offset_y
                .clamp(-PRESENTATION_MAX_OFFSET_Y, PRESENTATION_MAX_OFFSET_Y)
        } else {
            0.0
        };
        let max_width = self.max_width.and_then(|w| {
            if w.is_finite() {
                Some(w.clamp(PRESENTATION_MIN_WIDTH, PRESENTATION_MAX_WIDTH))
            } else {
                None
            }
        });
        Self {
            align_x: self.align_x,
            align_y: self.align_y,
            offset_x,
            offset_y,
            max_width,
        }
    }

    /// Resolves the effective maximum width ceiling using `default_width` when omitted.
    #[must_use]
    pub fn effective_max_width(self, default_width: f32) -> f32 {
        self.clamped().max_width.unwrap_or(default_width)
    }
}

/// Partial placement overrides parsed from TOML (`[presentation.deck]` or
/// `[presentation.lyrics]`). Omitted anchor fields inherit the resolved
/// layout/style default rather than snapping back to `Start × Center`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlacementSpec {
    pub align_x: Option<AlignX>,
    pub align_y: Option<AlignY>,
    pub offset_x: Option<f32>,
    pub offset_y: Option<f32>,
    pub max_width: Option<f32>,
}

impl PlacementSpec {
    /// Returns `true` when no placement field is specified.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.align_x.is_none()
            && self.align_y.is_none()
            && self.offset_x.is_none()
            && self.offset_y.is_none()
            && self.max_width.is_none()
    }

    /// Sanitizes any specified numeric bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let offset_x = self.offset_x.map(|v| {
            if v.is_finite() {
                v.clamp(-PRESENTATION_MAX_OFFSET_X, PRESENTATION_MAX_OFFSET_X)
            } else {
                0.0
            }
        });
        let offset_y = self.offset_y.map(|v| {
            if v.is_finite() {
                v.clamp(-PRESENTATION_MAX_OFFSET_Y, PRESENTATION_MAX_OFFSET_Y)
            } else {
                0.0
            }
        });
        let max_width = self.max_width.and_then(|w| {
            if w.is_finite() {
                Some(w.clamp(PRESENTATION_MIN_WIDTH, PRESENTATION_MAX_WIDTH))
            } else {
                None
            }
        });
        Self {
            align_x: self.align_x,
            align_y: self.align_y,
            offset_x,
            offset_y,
            max_width,
        }
    }

    /// Resolves this partial override against a concrete default [`SlotPlacement`].
    #[must_use]
    pub fn resolve_with_default(self, base: SlotPlacement) -> SlotPlacement {
        SlotPlacement {
            align_x: self.align_x.unwrap_or(base.align_x),
            align_y: self.align_y.unwrap_or(base.align_y),
            offset_x: self.offset_x.unwrap_or(base.offset_x),
            offset_y: self.offset_y.unwrap_or(base.offset_y),
            max_width: self.max_width.or(base.max_width),
        }
        .clamped()
    }
}

impl From<SlotPlacement> for PlacementSpec {
    fn from(p: SlotPlacement) -> Self {
        Self {
            align_x: Some(p.align_x),
            align_y: Some(p.align_y),
            offset_x: Some(p.offset_x),
            offset_y: Some(p.offset_y),
            max_width: p.max_width,
        }
    }
}

/// Declarative deck entry supporting either a shorthand style string
/// (`deck = "dock"` / `deck = "airy"`) or an expanded `[presentation.deck]`
/// table carrying style-private KV options and optional placement overrides.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DeckSpec {
    pub style: Option<DeckStyle>,
    pub placement: Option<PlacementSpec>,
}

impl DeckSpec {
    /// Constructs a style-only deck spec that inherits layout default placement.
    #[must_use]
    pub const fn style_only(style: DeckStyle) -> Self {
        Self {
            style: Some(style),
            placement: None,
        }
    }

    /// Constructs a deck spec with explicit style and placement.
    #[must_use]
    pub fn positioned(style: Option<DeckStyle>, placement: impl Into<PlacementSpec>) -> Self {
        Self {
            style,
            placement: Some(placement.into()),
        }
    }

    /// Returns `true` when neither style nor placement is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.style.is_none() && self.placement.is_none()
    }

    /// Sanitizes any attached style config and placement.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            style: self.style.map(DeckStyle::clamped),
            placement: self.placement.map(PlacementSpec::clamped),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum DeckSpecRepr {
    Shorthand(String),
    Table(DeckTableRepr),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DeckTableRepr {
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align_x: Option<AlignX>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align_y: Option<AlignY>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset_y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_width: Option<f32>,
    // Style-private KV options:
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    controls: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    serif: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opacity: Option<f32>,
}

impl Serialize for DeckSpec {
    fn serialize<Ser: serde::Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        let mut tbl = DeckTableRepr::default();
        if let Some(p) = self.placement.map(PlacementSpec::clamped) {
            tbl.align_x = p.align_x;
            tbl.align_y = p.align_y;
            tbl.offset_x = p.offset_x;
            tbl.offset_y = p.offset_y;
            tbl.max_width = p.max_width;
        }
        match self.style {
            Some(DeckStyle::Airy(cfg)) => {
                if self.placement.is_none() && cfg == AiryDeckConfig::default() {
                    return DeckSpecRepr::Shorthand("airy".to_owned()).serialize(serializer);
                }
                tbl.style = Some("airy".to_owned());
                tbl.cover = Some(cfg.cover);
                tbl.track = Some(cfg.track);
                tbl.progress = Some(cfg.progress);
                tbl.controls = Some(cfg.controls);
                tbl.serif = Some(cfg.serif);
            }
            Some(DeckStyle::Dock(cfg)) => {
                let cfg = cfg.clamped();
                if self.placement.is_none() && cfg == DockDeckConfig::default() {
                    return DeckSpecRepr::Shorthand("dock".to_owned()).serialize(serializer);
                }
                tbl.style = Some("dock".to_owned());
                tbl.cover = Some(cfg.cover);
                tbl.track = Some(cfg.track);
                tbl.progress = Some(cfg.progress);
                tbl.controls = Some(cfg.controls);
                tbl.opacity = Some(cfg.opacity);
            }
            Some(DeckStyle::Custom) => {
                if self.placement.is_none() {
                    return DeckSpecRepr::Shorthand("custom".to_owned()).serialize(serializer);
                }
                tbl.style = Some("custom".to_owned());
            }
            Some(DeckStyle::Hidden) => {
                if self.placement.is_none() {
                    return DeckSpecRepr::Shorthand("hidden".to_owned()).serialize(serializer);
                }
                tbl.style = Some("hidden".to_owned());
            }
            None => {}
        }
        DeckSpecRepr::Table(tbl).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DeckSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match DeckSpecRepr::deserialize(deserializer)? {
            DeckSpecRepr::Shorthand(s) => {
                let style = match s.as_str() {
                    "airy" => DeckStyle::Airy(AiryDeckConfig::default()),
                    "dock" => DeckStyle::Dock(DockDeckConfig::default()),
                    "custom" => DeckStyle::Custom,
                    "hidden" => DeckStyle::Hidden,
                    other => {
                        return Err(serde::de::Error::custom(format!(
                            "unsupported deck style {other:?} (expected \"airy\", \"dock\", \"custom\", or \"hidden\")"
                        )));
                    }
                };
                Ok(Self {
                    style: Some(style),
                    placement: None,
                })
            }
            DeckSpecRepr::Table(tbl) => {
                let placement_spec = PlacementSpec {
                    align_x: tbl.align_x,
                    align_y: tbl.align_y,
                    offset_x: tbl.offset_x,
                    offset_y: tbl.offset_y,
                    max_width: tbl.max_width,
                };
                let placement = (!placement_spec.is_empty()).then_some(placement_spec);
                let has_any_private = tbl.cover.is_some()
                    || tbl.track.is_some()
                    || tbl.progress.is_some()
                    || tbl.controls.is_some()
                    || tbl.serif.is_some()
                    || tbl.opacity.is_some();

                let style = match tbl.style.as_deref() {
                    Some("airy") => {
                        if tbl.opacity.is_some() {
                            return Err(serde::de::Error::custom(
                                "`opacity` is only valid for `deck.style = \"dock\"`",
                            ));
                        }
                        let def = AiryDeckConfig::default();
                        Some(DeckStyle::Airy(AiryDeckConfig {
                            cover: tbl.cover.unwrap_or(def.cover),
                            track: tbl.track.unwrap_or(def.track),
                            progress: tbl.progress.unwrap_or(def.progress),
                            controls: tbl.controls.unwrap_or(def.controls),
                            serif: tbl.serif.unwrap_or(def.serif),
                        }))
                    }
                    Some("dock") => {
                        if tbl.serif.is_some() {
                            return Err(serde::de::Error::custom(
                                "`serif` is only valid for `deck.style = \"airy\"`",
                            ));
                        }
                        let def = DockDeckConfig::default();
                        Some(DeckStyle::Dock(DockDeckConfig {
                            cover: tbl.cover.unwrap_or(def.cover),
                            track: tbl.track.unwrap_or(def.track),
                            progress: tbl.progress.unwrap_or(def.progress),
                            controls: tbl.controls.unwrap_or(def.controls),
                            opacity: tbl.opacity.unwrap_or(def.opacity),
                        }))
                    }
                    Some("custom") => {
                        if has_any_private {
                            return Err(serde::de::Error::custom(
                                "style-private deck options are not valid for `deck.style = \"custom\"`",
                            ));
                        }
                        Some(DeckStyle::Custom)
                    }
                    Some("hidden") => {
                        if has_any_private {
                            return Err(serde::de::Error::custom(
                                "style-private deck options are not valid for `deck.style = \"hidden\"`",
                            ));
                        }
                        Some(DeckStyle::Hidden)
                    }
                    Some(other) => {
                        return Err(serde::de::Error::custom(format!(
                            "unsupported deck style {other:?} (expected \"airy\", \"dock\", \"custom\", or \"hidden\")"
                        )));
                    }
                    None => {
                        if has_any_private {
                            return Err(serde::de::Error::custom(
                                "style-private deck options require an explicit `style = \"airy\"` or `style = \"dock\"`",
                            ));
                        }
                        None
                    }
                };
                Ok(Self { style, placement })
            }
        }
    }
}

/// Declarative lyrics entry supporting either a shorthand style string
/// (`lyrics = "scroll"`) or an expanded `[presentation.lyrics]` table with
/// optional independent placement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LyricsSpec {
    pub style: Option<LyricsStyle>,
    pub placement: Option<PlacementSpec>,
}

impl LyricsSpec {
    /// Constructs a style-only lyrics spec that inherits layout placement.
    #[must_use]
    pub const fn style_only(style: LyricsStyle) -> Self {
        Self {
            style: Some(style),
            placement: None,
        }
    }

    /// Constructs a lyrics spec with explicit style and detached placement.
    #[must_use]
    pub fn detached(style: Option<LyricsStyle>, placement: impl Into<PlacementSpec>) -> Self {
        Self {
            style,
            placement: Some(placement.into()),
        }
    }

    /// Returns `true` when neither style nor placement is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.style.is_none() && self.placement.is_none()
    }

    /// Sanitizes any attached placement.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            style: self.style,
            placement: self.placement.map(PlacementSpec::clamped),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum LyricsSpecRepr {
    Shorthand(LyricsStyle),
    Table(LyricsTableRepr),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LyricsTableRepr {
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<LyricsStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align_x: Option<AlignX>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align_y: Option<AlignY>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset_x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset_y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_width: Option<f32>,
}

impl Serialize for LyricsSpec {
    fn serialize<Ser: serde::Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        match (self.style, self.placement) {
            (Some(style), None) => LyricsSpecRepr::Shorthand(style).serialize(serializer),
            (style, Some(p)) => {
                let p = p.clamped();
                LyricsSpecRepr::Table(LyricsTableRepr {
                    style,
                    align_x: p.align_x,
                    align_y: p.align_y,
                    offset_x: p.offset_x,
                    offset_y: p.offset_y,
                    max_width: p.max_width,
                })
                .serialize(serializer)
            }
            (None, None) => LyricsSpecRepr::Table(LyricsTableRepr::default()).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for LyricsSpec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match LyricsSpecRepr::deserialize(deserializer)? {
            LyricsSpecRepr::Shorthand(style) => Ok(Self {
                style: Some(style),
                placement: None,
            }),
            LyricsSpecRepr::Table(tbl) => {
                let placement_spec = PlacementSpec {
                    align_x: tbl.align_x,
                    align_y: tbl.align_y,
                    offset_x: tbl.offset_x,
                    offset_y: tbl.offset_y,
                    max_width: tbl.max_width,
                };
                let placement = (!placement_spec.is_empty()).then_some(placement_spec);
                Ok(Self {
                    style: tbl.style,
                    placement,
                })
            }
        }
    }
}

/// Declarative presentation contract (`[presentation]` in `manifest.toml`).
/// Packs choose a macro `layout`, a built-in `deck` scheme (`airy` / `dock` /
/// `custom` / `hidden`) with style-private KV options, and a `lyrics` slot.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VfxPresentationSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<PresentationLayout>,
    #[serde(skip_serializing_if = "DeckSpec::is_empty")]
    pub deck: DeckSpec,
    #[serde(skip_serializing_if = "LyricsSpec::is_empty")]
    pub lyrics: LyricsSpec,
}

impl VfxPresentationSpec {
    /// Returns `true` when no layout, deck, or lyrics specification is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.layout.is_none() && self.deck.is_empty() && self.lyrics.is_empty()
    }

    /// Returns a copy with all style parameters and placements clamped to safe bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            layout: self.layout,
            deck: self.deck.clamped(),
            lyrics: self.lyrics.clamped(),
        }
    }

    /// Resolves this declarative spec into a concrete [`ResolvedPresentation`]
    /// by filling any omitted fields from the resolved [`PresentationLayout`].
    #[must_use]
    pub fn resolve(self) -> ResolvedPresentation {
        let layout = self.layout.unwrap_or(PresentationLayout::Split);
        let (def_deck, def_lyrics) = match layout {
            PresentationLayout::Split => (
                DeckStyle::Airy(AiryDeckConfig::default()),
                LyricsStyle::Scroll,
            ),
            PresentationLayout::Overlay => (
                DeckStyle::Dock(DockDeckConfig::default()),
                LyricsStyle::Scroll,
            ),
            PresentationLayout::Cinema => (DeckStyle::Hidden, LyricsStyle::Hidden),
        };
        let deck_style = self.deck.style.unwrap_or(def_deck).clamped();
        let default_deck_placement = if matches!(deck_style, DeckStyle::Dock(_)) {
            SlotPlacement::default_for_layout(PresentationLayout::Overlay)
        } else {
            SlotPlacement::default_for_layout(layout)
        };
        let default_lyrics_placement = SlotPlacement {
            align_x: AlignX::Center,
            align_y: AlignY::Center,
            offset_x: 0.0,
            offset_y: 0.0,
            max_width: None,
        };
        ResolvedPresentation {
            layout,
            deck: ResolvedSlot {
                style: deck_style,
                placement: self
                    .deck
                    .placement
                    .map(|p| p.resolve_with_default(default_deck_placement)),
            },
            lyrics: ResolvedSlot {
                style: self.lyrics.style.unwrap_or(def_lyrics),
                placement: self
                    .lyrics
                    .placement
                    .map(|p| p.resolve_with_default(default_lyrics_placement)),
            },
        }
    }
}

/// Resolved presentation entry for one slot: concrete visual style plus
/// optional explicit placement (`None` = uses layout default).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSlot<S> {
    pub style: S,
    pub placement: Option<SlotPlacement>,
}

/// Fully resolved presentation ready for `wavora-ui` to render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedPresentation {
    pub layout: PresentationLayout,
    pub deck: ResolvedSlot<DeckStyle>,
    pub lyrics: ResolvedSlot<LyricsStyle>,
}

impl Default for ResolvedPresentation {
    fn default() -> Self {
        VfxPresentationSpec::default().resolve()
    }
}

impl ResolvedPresentation {
    /// Returns the effective placement for the stage deck.
    #[must_use]
    pub fn resolved_deck_placement(self) -> SlotPlacement {
        self.deck
            .placement
            .unwrap_or_else(|| {
                if matches!(self.deck.style, DeckStyle::Dock(_)) {
                    SlotPlacement::default_for_layout(PresentationLayout::Overlay)
                } else {
                    SlotPlacement::default_for_layout(self.layout)
                }
            })
            .clamped()
    }

    /// Default elastic width ceiling for the resolved deck style.
    #[must_use]
    pub const fn default_deck_width(self) -> f32 {
        match self.deck.style {
            DeckStyle::Dock(cfg) => {
                if cfg.track {
                    PRESENTATION_DEFAULT_DOCK_WIDTH
                } else if cfg.controls || cfg.progress {
                    PRESENTATION_DEFAULT_COMPACT_DOCK_WIDTH
                } else {
                    PRESENTATION_MIN_WIDTH
                }
            }
            DeckStyle::Airy(_) | DeckStyle::Custom | DeckStyle::Hidden => {
                PRESENTATION_DEFAULT_AIRY_WIDTH
            }
        }
    }
}

/// Persisted user VFX selection and tuning stored inside Wavora's `config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VfxConfig {
    /// Active unified VFX pack ID (`None` = built-in `Chroma Wave`).
    pub active_pack_id: Option<String>,
    /// Offscreen render scale (`0.25..=1.0`).
    pub render_scale: f32,
    /// Perceptual audio-envelope smoothing (`0.0` snappy .. `1.0` fluid).
    pub smoothing: f32,
    /// 1/f pink-noise spectral tilt compensation (`0.0` flat .. `1.5`).
    pub spectrum_tilt: f32,
    /// 3-tap spatial smoothing across adjacent spectrum bins (`0.0` .. `0.8`).
    pub spectrum_spatial_smooth: f32,
    /// Transient/onset impulse sensitivity multiplier (`0.2` .. `2.0`).
    pub onset_sensitivity: f32,
    /// Per-pack saved parameter slider values (`pack_id -> [f32; MAX_VFX_PARAMS]`).
    pub pack_params: BTreeMap<String, Vec<f32>>,
}

impl Default for VfxConfig {
    fn default() -> Self {
        Self {
            active_pack_id: None,
            render_scale: default_render_scale(),
            smoothing: DEFAULT_SMOOTHING,
            spectrum_tilt: DEFAULT_SPECTRUM_TILT,
            spectrum_spatial_smooth: DEFAULT_SPECTRUM_SPATIAL_SMOOTH,
            onset_sensitivity: DEFAULT_ONSET_SENSITIVITY,
            pack_params: BTreeMap::new(),
        }
    }
}

impl VfxConfig {
    /// Returns a sanitized copy with all numeric bounds clamped.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let conditioning = self.conditioning();
        self.render_scale = if self.render_scale.is_finite() {
            self.render_scale.clamp(0.25, 1.0)
        } else {
            default_render_scale()
        };
        self.smoothing = conditioning.smoothing;
        self.spectrum_tilt = conditioning.spectrum_tilt;
        self.spectrum_spatial_smooth = conditioning.spectrum_spatial_smooth;
        self.onset_sensitivity = conditioning.onset_sensitivity;
        self
    }

    /// Extracts the normalized [`AudioConditioningConfig`] from this persisted config.
    #[must_use]
    pub fn conditioning(&self) -> AudioConditioningConfig {
        AudioConditioningConfig {
            smoothing: self.smoothing,
            spectrum_tilt: self.spectrum_tilt,
            spectrum_spatial_smooth: self.spectrum_spatial_smooth,
            onset_sensitivity: self.onset_sensitivity,
        }
        .normalized()
    }
}

/// Optional declarative GPU particle simulation stage (`[particles]` in
/// `manifest.toml`, ADR-0015).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VfxParticlesSpec {
    /// Relative path to the particle compute shader (`.wgsl` or `.spv`).
    pub shader: String,
    /// Persistent GPU particle pool capacity (clamped to `1024..=65536`).
    #[serde(default = "default_particle_count")]
    pub count: u32,
}

const fn default_particle_count() -> u32 {
    crate::vfx::abi::VFX_PARTICLE_DEFAULT_COUNT
}

/// Declarative metadata loaded from a VFX pack's `manifest.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxManifest {
    pub schema: u32,
    /// Host↔Shader ABI version targeted by this pack (defaults to `1`).
    #[serde(default = "default_shader_abi")]
    pub abi: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub description: String,
    /// Primary scene shader (Pass 1, `.wgsl` or `.spv`).
    pub entry: String,
    /// Optional Pass 1 pre-pass / ping-pong feedback shader.
    #[serde(default)]
    pub buffer_a: Option<String>,
    /// Optional Pass 2 `HiDPI` GPU lyrics shader (`sample_backdrop(uv)` + `iLyric*`).
    #[serde(default)]
    pub lyrics_pass: Option<String>,
    /// Optional Pass 3 `HiDPI` full-scene foreground/post-process shader (e.g. rain glass).
    #[serde(default)]
    pub overlay_pass: Option<String>,
    /// Optional GPU particle simulation + HDR splat stage (`[particles]`).
    #[serde(default)]
    pub particles: Option<VfxParticlesSpec>,
    #[serde(default)]
    pub uses_lyrics: bool,
    #[serde(default)]
    pub uses_feedback: bool,
    #[serde(default = "default_render_scale")]
    pub default_scale: f32,
    /// Default perceptual audio-envelope smoothing (`0.0` = snappy beat
    /// reaction, `1.0` = silky fluid ambient glide).
    #[serde(default = "default_smoothing")]
    pub smoothing: f32,
    /// Optional per-pack audio conditioning overrides (`[conditioning]`).
    #[serde(default)]
    pub conditioning: VfxConditioningOverrides,
    /// Optional signature primary accent RGB `[r, g, b]` that drives both the
    /// shader's `iAccent` and Wavora's system UI theme palette.
    #[serde(default)]
    pub accent: Option<[u8; 3]>,
    /// Optional secondary accent RGB `[r, g, b]` exposed to the shader as
    /// `iSecondary`.
    #[serde(default)]
    pub secondary: Option<[u8; 3]>,
    #[serde(default)]
    pub presentation: VfxPresentationSpec,
    #[serde(default)]
    pub params: Vec<VfxParamSpec>,
}

impl VfxManifest {
    /// Parses and validates a `manifest.toml` document.
    ///
    /// # Errors
    /// Returns a human-readable error if the TOML is invalid or violates any
    /// v1 schema invariant.
    pub fn parse_toml(input: &str) -> Result<Self, String> {
        let mut manifest: Self =
            toml::from_str(input).map_err(|err| format!("invalid manifest.toml: {err}"))?;
        manifest.validate()?;
        manifest.default_scale = manifest.default_scale.clamp(0.25, 1.0);
        manifest.smoothing = if manifest.smoothing.is_finite() {
            manifest.smoothing.clamp(0.0, 1.0)
        } else {
            default_smoothing()
        };
        for param in &mut manifest.params {
            if param.min > param.max {
                std::mem::swap(&mut param.min, &mut param.max);
            }
            param.default = param.default.clamp(param.min, param.max);
        }
        manifest.presentation = manifest.presentation.clamped();
        if let Some(particles) = &mut manifest.particles {
            particles.count = particles.count.clamp(
                crate::vfx::abi::VFX_PARTICLE_MIN_COUNT,
                crate::vfx::abi::VFX_PARTICLE_MAX_COUNT,
            );
        }
        Ok(manifest)
    }

    /// Validates all structural invariants of the manifest.
    ///
    /// # Errors
    /// Returns a diagnostic string describing the violated rule.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != VFX_MANIFEST_SCHEMA {
            return Err(format!(
                "unsupported VFX manifest schema {} (expected {VFX_MANIFEST_SCHEMA})",
                self.schema
            ));
        }
        if self.abi != VFX_SHADER_ABI_VERSION {
            return Err(format!(
                "unsupported VFX shader ABI {} (expected {VFX_SHADER_ABI_VERSION})",
                self.abi
            ));
        }
        if !is_valid_pack_id(&self.id) {
            return Err(format!(
                "invalid VFX pack id {:?}: expected 1..=64 ASCII [a-z0-9_-]",
                self.id
            ));
        }
        if self.name.trim().is_empty() {
            return Err("VFX manifest `name` must not be empty".to_owned());
        }
        validate_relative_shader_path(&self.entry, "entry")?;
        if let Some(buffer_a) = &self.buffer_a {
            validate_relative_shader_path(buffer_a, "buffer_a")?;
        }
        if let Some(lyrics_pass) = &self.lyrics_pass {
            validate_relative_shader_path(lyrics_pass, "lyrics_pass")?;
        }
        if let Some(overlay_pass) = &self.overlay_pass {
            validate_relative_shader_path(overlay_pass, "overlay_pass")?;
        }
        if let Some(particles) = &self.particles {
            validate_relative_shader_path(&particles.shader, "particles.shader")?;
        }
        if !self.default_scale.is_finite() || self.default_scale <= 0.0 {
            return Err("VFX manifest `default_scale` must be positive and finite".to_owned());
        }
        if self.params.len() > MAX_VFX_PARAMS {
            return Err(format!(
                "VFX manifest declares {} params (maximum is {MAX_VFX_PARAMS})",
                self.params.len()
            ));
        }
        for param in &self.params {
            if param.id.trim().is_empty() || param.label.trim().is_empty() {
                return Err("VFX parameter `id` and `label` must not be empty".to_owned());
            }
            if !param.default.is_finite() || !param.min.is_finite() || !param.max.is_finite() {
                return Err(format!(
                    "VFX parameter {:?} bounds must be finite",
                    param.id
                ));
            }
        }
        for (name, val) in [
            ("smoothing", self.conditioning.smoothing),
            ("spectrum_tilt", self.conditioning.spectrum_tilt),
            (
                "spectrum_spatial_smooth",
                self.conditioning.spectrum_spatial_smooth,
            ),
            ("onset_sensitivity", self.conditioning.onset_sensitivity),
        ] {
            if let Some(v) = val
                && !v.is_finite()
            {
                return Err(format!("VFX manifest `conditioning.{name}` must be finite"));
            }
        }
        if let Some(DeckStyle::Dock(cfg)) = self.presentation.deck.style
            && !cfg.opacity.is_finite()
        {
            return Err("VFX manifest `presentation.deck.opacity` must be finite".to_owned());
        }
        for (name, placement) in [
            ("presentation.deck", self.presentation.deck.placement),
            ("presentation.lyrics", self.presentation.lyrics.placement),
        ] {
            if let Some(p) = placement {
                if p.offset_x.is_some_and(|v| !v.is_finite())
                    || p.offset_y.is_some_and(|v| !v.is_finite())
                {
                    return Err(format!("VFX manifest `{name}` offsets must be finite"));
                }
                if let Some(w) = p.max_width
                    && (!w.is_finite() || w <= 0.0)
                {
                    return Err(format!(
                        "VFX manifest `{name}.max_width` must be positive and finite"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Resolves the pack's effective [`AudioConditioningConfig`] by applying
    /// `[conditioning]` overrides on top of `smoothing` and host defaults.
    #[must_use]
    pub fn effective_conditioning(&self) -> AudioConditioningConfig {
        let base = AudioConditioningConfig {
            smoothing: self.smoothing,
            ..AudioConditioningConfig::default()
        };
        self.conditioning.apply_to(base)
    }

    /// Resolves the effective [`VfxPresentationSpec`], ensuring `uses_lyrics = true`
    /// or `lyrics_pass` implies `presentation.lyrics.style = Custom` when not
    /// explicitly specified.
    #[must_use]
    pub fn effective_presentation(&self) -> VfxPresentationSpec {
        let mut spec = self.presentation.clamped();
        if (self.uses_lyrics || self.lyrics_pass.is_some()) && spec.lyrics.style.is_none() {
            spec.lyrics.style = Some(LyricsStyle::Custom);
        }
        spec
    }

    /// Returns the inferred shader format of the primary entry file.
    #[must_use]
    pub fn entry_format(&self) -> Option<ShaderFormat> {
        ShaderFormat::from_path(&self.entry)
    }

    /// Default parameter values padded to [`MAX_VFX_PARAMS`].
    #[must_use]
    pub fn default_param_values(&self) -> [f32; MAX_VFX_PARAMS] {
        let mut out = [0.0_f32; MAX_VFX_PARAMS];
        for (slot, param) in out.iter_mut().zip(&self.params) {
            *slot = param.default;
        }
        out
    }
}

fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn validate_relative_shader_path(path: &str, field: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err(format!("VFX manifest `{field}` must not be empty"));
    }
    let parsed = Path::new(path);
    if parsed.is_absolute() {
        return Err(format!("VFX manifest `{field}` must be a relative path"));
    }
    for component in parsed.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(format!(
                "VFX manifest `{field}` contains forbidden path traversal: {path:?}"
            ));
        }
    }
    if ShaderFormat::from_path(path).is_none() {
        return Err(format!(
            "VFX manifest `{field}` ({path:?}) must end with .wgsl or .spv"
        ));
    }
    Ok(())
}

/// Origin tier where a discovered VFX pack resides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VfxPackOrigin {
    /// Installed in user `$XDG_DATA_HOME/wavora/vfx` (uninstallable).
    User,
    /// Read-only system package in `$XDG_DATA_DIRS/wavora/vfx`.
    System,
    /// Local development override via `WAVORA_VFX_DIR`.
    Dev,
}

/// Non-fatal discovery diagnostic emitted when a candidate VFX directory or
/// archive fails manifest loading or validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfxDiagnostic {
    pub path: PathBuf,
    pub message: String,
}

/// Where a discovered VFX pack lives on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfxPackSource {
    /// Unpacked directory (supports live hot-reload via mtime polling).
    Directory(PathBuf),
    /// Standard ZIP archive (`.wvfx` or `.zip`).
    Archive(PathBuf),
}

/// A discovered, validated VFX pack ready to compile on demand.
#[derive(Debug, Clone, PartialEq)]
pub struct VfxPack {
    pub manifest: VfxManifest,
    pub source: VfxPackSource,
    pub origin: VfxPackOrigin,
}

impl VfxPack {
    /// Loads and validates a single VFX pack from either an unpacked directory
    /// (containing `manifest.toml`) or a `.wvfx`/`.zip` archive.
    ///
    /// # Errors
    /// Returns a diagnostic string if the path is not a valid pack or its
    /// `manifest.toml` fails validation.
    pub fn load_from_path(path: &Path, origin: VfxPackOrigin) -> Result<Self, String> {
        if path.is_dir() {
            let manifest_path = path.join("manifest.toml");
            if !manifest_path.is_file() {
                return Err(format!(
                    "no manifest.toml or VFX packs found in directory {}",
                    path.display()
                ));
            }
            let text = fs::read_to_string(&manifest_path)
                .map_err(|err| format!("failed to read {}: {err}", manifest_path.display()))?;
            let manifest = VfxManifest::parse_toml(&text)?;
            return Ok(Self {
                manifest,
                source: VfxPackSource::Directory(path.to_path_buf()),
                origin,
            });
        }
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("wvfx") || ext.eq_ignore_ascii_case("zip")
                })
        {
            let text = read_zip_entry_text(path, "manifest.toml")?;
            let manifest = VfxManifest::parse_toml(&text)?;
            return Ok(Self {
                manifest,
                source: VfxPackSource::Archive(path.to_path_buf()),
                origin,
            });
        }
        Err(format!(
            "unsupported VFX pack path {} (expected a directory with manifest.toml or a .wvfx/.zip archive)",
            path.display()
        ))
    }

    /// Underlying filesystem path of the pack directory or archive.
    #[must_use]
    pub fn source_path(&self) -> &Path {
        match &self.source {
            VfxPackSource::Directory(p) | VfxPackSource::Archive(p) => p.as_path(),
        }
    }

    /// Whether this pack was installed in the user's writable VFX directory
    /// and can be safely uninstalled from the UI.
    #[must_use]
    pub const fn is_uninstallable(&self) -> bool {
        matches!(self.origin, VfxPackOrigin::User)
    }
    /// Re-parses `manifest.toml` from disk for unpacked directory packs so live
    /// hot-reload picks up updated `[particles]` counts and `[[params]]`.
    ///
    /// # Errors
    /// Returns a diagnostic string if reading or parsing the updated manifest fails.
    pub fn reload_manifest(&mut self) -> Result<(), String> {
        let VfxPackSource::Directory(dir) = &self.source else {
            return Ok(());
        };
        let raw = fs::read_to_string(dir.join("manifest.toml"))
            .map_err(|err| format!("failed to reload manifest.toml: {err}"))?;
        self.manifest = VfxManifest::parse_toml(&raw)?;
        Ok(())
    }

    /// Reads the entry shader asset (`.wgsl` source or `.spv` binary) from disk
    /// or the `.wvfx` archive.
    ///
    /// # Errors
    /// Returns a diagnostic string if reading fails, the extension is
    /// unsupported, or the payload exceeds the configured size bound.
    pub fn read_entry_asset(&self) -> Result<VfxShaderAsset, String> {
        self.read_shader_asset(&self.manifest.entry)
    }

    /// Reads the optional `buffer_a` pre-pass shader asset.
    ///
    /// # Errors
    /// Returns a diagnostic string if reading fails, the extension is
    /// unsupported, or the payload exceeds the configured size bound.
    pub fn read_buffer_a_asset(&self) -> Result<Option<VfxShaderAsset>, String> {
        match &self.manifest.buffer_a {
            Some(rel) => self.read_shader_asset(rel).map(Some),
            None => Ok(None),
        }
    }

    /// Reads the optional Pass 2 `HiDPI` `lyrics_pass` shader asset.
    ///
    /// # Errors
    /// Returns a diagnostic string if reading fails, the extension is
    /// unsupported, or the payload exceeds the configured size bound.
    pub fn read_lyrics_pass_asset(&self) -> Result<Option<VfxShaderAsset>, String> {
        match &self.manifest.lyrics_pass {
            Some(rel) => self.read_shader_asset(rel).map(Some),
            None => Ok(None),
        }
    }

    /// Reads the optional Pass 3 `HiDPI` `overlay_pass` shader asset.
    ///
    /// # Errors
    /// Returns a diagnostic string if reading fails, the extension is
    /// unsupported, or the payload exceeds the configured size bound.
    pub fn read_overlay_pass_asset(&self) -> Result<Option<VfxShaderAsset>, String> {
        match &self.manifest.overlay_pass {
            Some(rel) => self.read_shader_asset(rel).map(Some),
            None => Ok(None),
        }
    }

    /// Reads the optional `[particles]` simulation shader asset (ADR-0015).
    ///
    /// # Errors
    /// Returns a diagnostic string if reading fails, the extension is
    /// unsupported, or the payload exceeds the configured size bound.
    pub fn read_particles_asset(&self) -> Result<Option<(VfxShaderAsset, u32)>, String> {
        match &self.manifest.particles {
            Some(spec) => self
                .read_shader_asset(&spec.shader)
                .map(|asset| Some((asset, spec.count))),
            None => Ok(None),
        }
    }

    /// Computes a lightweight modification stamp for hot-reload polling.
    /// Returns `None` for `.wvfx` archive packs.
    #[must_use]
    pub fn hot_reload_stamp(&self) -> Option<SystemTime> {
        let VfxPackSource::Directory(dir) = &self.source else {
            return None;
        };
        let mut latest = fs::metadata(dir.join("manifest.toml"))
            .and_then(|m| m.modified())
            .ok();
        for rel in std::iter::once(self.manifest.entry.as_str())
            .chain(self.manifest.buffer_a.as_deref())
            .chain(self.manifest.lyrics_pass.as_deref())
            .chain(self.manifest.overlay_pass.as_deref())
            .chain(self.manifest.particles.as_ref().map(|p| p.shader.as_str()))
        {
            if let Ok(mtime) = fs::metadata(dir.join(rel)).and_then(|m| m.modified()) {
                latest = Some(match latest {
                    Some(prev) => prev.max(mtime),
                    None => mtime,
                });
            }
        }
        latest
    }

    fn read_shader_asset(&self, rel: &str) -> Result<VfxShaderAsset, String> {
        let format = ShaderFormat::from_path(rel)
            .ok_or_else(|| format!("unsupported shader extension: {rel}"))?;
        match format {
            ShaderFormat::Wgsl => {
                let bytes = self.read_asset_bytes(rel, MAX_SHADER_SOURCE_BYTES)?;
                let text = String::from_utf8(bytes)
                    .map_err(|err| format!("{rel:?} is not valid UTF-8: {err}"))?;
                Ok(VfxShaderAsset::Wgsl(text))
            }
            ShaderFormat::Spirv => {
                let bytes = self.read_asset_bytes(rel, MAX_SHADER_SPIRV_BYTES)?;
                Ok(VfxShaderAsset::Spirv(bytes))
            }
        }
    }

    fn read_asset_bytes(&self, rel: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        match &self.source {
            VfxPackSource::Directory(dir) => {
                let full = dir.join(rel);
                let meta = fs::metadata(&full)
                    .map_err(|err| format!("failed to stat {}: {err}", full.display()))?;
                if meta.len() > max_bytes as u64 {
                    return Err(format!(
                        "{} exceeds maximum shader size ({max_bytes} bytes)",
                        full.display()
                    ));
                }
                let bytes = fs::read(&full)
                    .map_err(|err| format!("failed to read {}: {err}", full.display()))?;
                if bytes.len() > max_bytes {
                    return Err(format!(
                        "{} exceeds maximum shader size ({max_bytes} bytes)",
                        full.display()
                    ));
                }
                Ok(bytes)
            }
            VfxPackSource::Archive(archive_path) => {
                read_zip_entry_bytes(archive_path, rel, max_bytes)
            }
        }
    }
}

fn read_zip_entry_bytes(
    archive_path: &Path,
    entry_name: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let file = fs::File::open(archive_path)
        .map_err(|err| format!("failed to open {}: {err}", archive_path.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|err| format!("invalid .wvfx archive {}: {err}", archive_path.display()))?;
    let entry = zip.by_name(entry_name).map_err(|err| {
        format!(
            "missing {entry_name:?} in {}: {err}",
            archive_path.display()
        )
    })?;
    if entry.size() > max_bytes as u64 {
        return Err(format!(
            "{entry_name:?} in {} exceeds maximum size ({max_bytes} bytes)",
            archive_path.display()
        ));
    }
    let mut buf = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(4096));
    entry
        .take((max_bytes as u64) + 1)
        .read_to_end(&mut buf)
        .map_err(|err| format!("failed to read {entry_name:?}: {err}"))?;
    if buf.len() > max_bytes {
        return Err(format!(
            "{entry_name:?} in {} exceeds maximum size ({max_bytes} bytes)",
            archive_path.display()
        ));
    }
    Ok(buf)
}

fn read_zip_entry_text(archive_path: &Path, entry_name: &str) -> Result<String, String> {
    let buf = read_zip_entry_bytes(archive_path, entry_name, MAX_SHADER_SOURCE_BYTES)?;
    String::from_utf8(buf).map_err(|err| {
        format!(
            "{entry_name:?} in {} is not valid UTF-8: {err}",
            archive_path.display()
        )
    })
}

/// XDG-compliant directories for VFX packs, SPIR-V cache, and crash sentinel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfxPaths {
    /// Installed packs (`$XDG_DATA_HOME/wavora/vfx`).
    pub data_dir: PathBuf,
    /// Optional dev override directory (`WAVORA_VFX_DIR`).
    pub dev_dir: Option<PathBuf>,
    /// Content-addressed SPIR-V cache (`$XDG_CACHE_HOME/wavora/vfx-spirv`).
    pub cache_dir: PathBuf,
    /// Crash/TDR sentinel state directory (`$XDG_STATE_HOME/wavora`).
    pub state_dir: PathBuf,
}

impl VfxPaths {
    /// Resolves default XDG directories and `WAVORA_VFX_DIR` from the environment.
    #[must_use]
    pub fn discover() -> Self {
        let project = directories::ProjectDirs::from(
            wavora_domain::APP_QUALIFIER,
            wavora_domain::APP_ORGANIZATION,
            wavora_domain::APP_NAME,
        );
        let data_dir = project.as_ref().map_or_else(
            || PathBuf::from(".wavora/vfx"),
            |dirs| dirs.data_dir().join("vfx"),
        );
        let cache_dir = project.as_ref().map_or_else(
            || PathBuf::from(".wavora/cache/vfx-spirv"),
            |dirs| dirs.cache_dir().join("vfx-spirv"),
        );
        let state_dir = project.as_ref().map_or_else(
            || PathBuf::from(".wavora/state"),
            |dirs| {
                dirs.state_dir()
                    .unwrap_or_else(|| dirs.data_local_dir())
                    .to_path_buf()
            },
        );
        let dev_dir = std::env::var_os(WAVORA_VFX_DIR_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        Self {
            data_dir,
            dev_dir,
            cache_dir,
            state_dir,
        }
    }

    /// Creates an isolated path set rooted at `root` (for tests and sandboxes).
    #[must_use]
    pub fn isolated(root: &Path) -> Self {
        Self {
            data_dir: root.join("data/vfx"),
            dev_dir: None,
            cache_dir: root.join("cache/vfx-spirv"),
            state_dir: root.join("state"),
        }
    }
}

/// Resolves a user-selected import path into concrete VFX pack paths:
/// - A single file or a directory containing `manifest.toml` returns itself.
/// - A collection directory without a root `manifest.toml` (such as
///   `wavora-vfx/dist` or `wavora-vfx/effects`) expands to all direct child
///   `.wvfx`/`.zip` archives and subdirectories containing `manifest.toml`.
#[must_use]
pub fn expand_import_path(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() || path.join("manifest.toml").is_file() {
        return vec![path.to_path_buf()];
    }
    let Ok(entries) = fs::read_dir(path) else {
        return vec![path.to_path_buf()];
    };
    let mut children: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|child| {
            !child
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with('.'))
        })
        .filter(|child| {
            (child.is_dir() && child.join("manifest.toml").is_file())
                || (child.is_file()
                    && child
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("wvfx") || ext.eq_ignore_ascii_case("zip")
                        }))
        })
        .collect();
    children.sort();
    if children.is_empty() {
        vec![path.to_path_buf()]
    } else {
        children
    }
}

/// Scans `$XDG_DATA_DIRS/wavora/vfx/`, `paths.data_dir`, and `paths.dev_dir`
/// (which takes precedence on ID collision) for valid VFX packs in the root
/// directory and 1-level organizational subdirectories.
#[must_use]
pub fn discover_packs(paths: &VfxPaths) -> (Vec<VfxPack>, Vec<VfxDiagnostic>) {
    let mut by_id: BTreeMap<String, VfxPack> = BTreeMap::new();
    let mut diagnostics = Vec::new();

    // Optional read-only XDG system data directories (lowest precedence).
    if let Some(xdg_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for base in std::env::split_paths(&xdg_dirs).filter(|p| !p.as_os_str().is_empty()) {
            let sys_vfx = base.join("wavora/vfx");
            if sys_vfx != paths.data_dir {
                scan_vfx_tree(
                    &sys_vfx,
                    VfxPackOrigin::System,
                    &mut by_id,
                    &mut diagnostics,
                );
            }
        }
    }

    scan_vfx_tree(
        &paths.data_dir,
        VfxPackOrigin::User,
        &mut by_id,
        &mut diagnostics,
    );
    if let Some(dev_dir) = &paths.dev_dir {
        scan_vfx_tree(dev_dir, VfxPackOrigin::Dev, &mut by_id, &mut diagnostics);
    }

    (by_id.into_values().collect(), diagnostics)
}

fn scan_vfx_tree(
    root: &Path,
    origin: VfxPackOrigin,
    by_id: &mut BTreeMap<String, VfxPack>,
    diagnostics: &mut Vec<VfxDiagnostic>,
) {
    scan_root(root, origin, true, by_id, diagnostics);
}

fn scan_root(
    root: &Path,
    origin: VfxPackOrigin,
    recurse_groups: bool,
    by_id: &mut BTreeMap<String, VfxPack>,
    diagnostics: &mut Vec<VfxDiagnostic>,
) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();

    for path in paths {
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.starts_with('.'))
        {
            continue;
        }
        if path.is_dir() {
            let manifest_path = path.join("manifest.toml");
            if !manifest_path.is_file() {
                if recurse_groups {
                    scan_root(&path, origin, false, by_id, diagnostics);
                }
                continue;
            }
            match VfxPack::load_from_path(&path, origin) {
                Ok(pack) => {
                    by_id.insert(pack.manifest.id.clone(), pack);
                }
                Err(message) => diagnostics.push(VfxDiagnostic { path, message }),
            }
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wvfx") || ext.eq_ignore_ascii_case("zip"))
        {
            match VfxPack::load_from_path(&path, origin) {
                Ok(pack) => {
                    by_id.insert(pack.manifest.id.clone(), pack);
                }
                Err(message) => diagnostics.push(VfxDiagnostic { path, message }),
            }
        }
    }
}
