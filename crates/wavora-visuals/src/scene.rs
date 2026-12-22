//! Declarative visual-stage scene model: built-in fallback themes, subject
//! tuning, ambient light sources, and procedural material field definitions.

use crate::VisualState;
use crate::fallback_2d::draw_ambient_horizon;
use crate::target::PaintTarget;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Maximum number of independently positioned light sources.
///
/// The bound keeps serialized scenes understandable and caps full-screen
/// overdraw on integrated GPUs while still allowing useful colour mixing.
pub const MAX_LIGHT_SOURCES: usize = 4;

type SubjectRenderer = fn(&mut dyn PaintTarget, &VisualState, VisualPreset);

/// Metadata, palette, and renderer for one selectable subject effect.
///
/// Keeping the renderer in the registry makes subject effects self-contained:
/// adding one does not require a second dispatch table in the stage painter.
#[derive(Debug, Clone, Copy)]
pub struct VisualPreset {
    pub accent: [u8; 3],
    pub secondary: [u8; 3],
    pub(crate) renderer: SubjectRenderer,
}

impl VisualPreset {
    pub(crate) fn draw(self, canvas: &mut dyn PaintTarget, state: &VisualState) {
        (self.renderer)(canvas, state, self);
    }
}

/// Single minimal, calm built-in fallback effect (ADR-0010).
///
/// Rich visual styles live in external GPU VFX packs (`wavora-vfx`) loaded at
/// runtime so the core player stays lean and works out of the box with zero
/// external assets installed.
pub const SUBJECT_EFFECTS: [VisualPreset; 1] = [VisualPreset {
    accent: [174, 111, 255],
    secondary: [72, 218, 255],
    renderer: draw_ambient_horizon,
}];

/// Built-in scene shared by the palette and fallback renderer.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualTheme {
    pub effect: usize,
    pub tuning: VisualTuning,
    pub subject_enabled: bool,
    pub ambient: AmbientLayer,
}

impl VisualTheme {
    /// The subject effect preset this theme is built on.
    #[must_use]
    pub fn preset(&self) -> VisualPreset {
        SUBJECT_EFFECTS[self.effect % SUBJECT_EFFECTS.len()]
    }
}

impl Default for VisualTheme {
    fn default() -> Self {
        Self {
            effect: 0,
            tuning: VisualTuning::default(),
            subject_enabled: true,
            ambient: AmbientLayer::bundled_nebula(),
        }
    }
}

#[must_use]
pub fn visual_themes() -> &'static [VisualTheme] {
    static THEMES: LazyLock<[VisualTheme; 1]> = LazyLock::new(|| [VisualTheme::default()]);
    &*THEMES
}

/// Index of the built-in fallback.
pub const DEFAULT_VISUAL_THEME: usize = 0;

/// User-facing response controls shared by all subject effects.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualTuning {
    pub intensity: f32,
    pub motion: f32,
    pub depth: f32,
    pub glow: f32,
}

impl Default for VisualTuning {
    fn default() -> Self {
        Self {
            intensity: 1.0,
            motion: 1.0,
            depth: 1.0,
            glow: 1.0,
        }
    }
}

impl VisualTuning {
    #[must_use]
    pub fn normalized(self) -> Self {
        Self {
            intensity: self.intensity.clamp(0.45, 1.75),
            motion: self.motion.clamp(0.35, 1.65),
            depth: self.depth.clamp(0.50, 1.50),
            glow: self.glow.clamp(0.25, 1.50),
        }
    }
}

/// The stage's primary, attention-carrying visual layer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubjectLayer {
    pub enabled: bool,
    pub effect: usize,
    pub tuning: VisualTuning,
}

impl Default for SubjectLayer {
    fn default() -> Self {
        Self {
            enabled: true,
            effect: 0,
            tuning: VisualTuning::default(),
        }
    }
}

impl SubjectLayer {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.effect %= SUBJECT_EFFECTS.len();
        self.tuning = self.tuning.normalized();
        self
    }
}

/// How a light source chooses its two gradient colours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightPalette {
    /// Follow the active subject's accent and secondary colours.
    #[default]
    Preset,
    /// Derive a private two-colour ramp from the source hue and saturation.
    Custom,
}

/// Radial opacity profile for one light source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightFalloff {
    /// Wide, low-contrast light suited to off-window placement.
    #[default]
    Diffuse,
    /// Brighter centre with a soft edge.
    Focused,
    /// A restrained ring with a dim centre.
    Halo,
}

/// Geometric footprint of one light source.
///
/// Geometry is deliberately independent from [`LightFalloff`]: the
/// former controls where light exists, while the latter controls how it fades.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightSourceShape {
    /// A single isotropic light. This is the cheapest source to render.
    #[default]
    Circle,
    /// A soft elongated area light whose long axis follows `rotation`.
    Oval,
    /// A directional, capsule-like wash suited to edge and off-window light.
    Beam,
}

/// Audio feature that independently drives one light source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightAudioResponse {
    /// Keep the source entirely static apart from its optional drift.
    None,
    /// Follow broad perceptual energy.
    #[default]
    Energy,
    /// Follow low-frequency energy.
    Bass,
    /// Follow mid-frequency energy.
    Mid,
    /// Follow high-frequency energy.
    Treble,
    /// Follow short attacks and beat-like transients.
    Onset,
}

/// Optional procedural material field beneath the immediate light sources.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LightMaterialKind {
    /// No texture field; light sources render directly over the base.
    #[default]
    None,
    /// Soft, granulated pigment plumes guided by the configured sources.
    Watercolor,
    /// A refracted, line-like light field inspired by water caustics.
    Caustics,
    /// Broad vertical curtains with slow spectral folds.
    Aurora,
    /// Layered, cloud-like colour with granular depth.
    Nebula,
}

/// Configuration shared by the procedural ambient material fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightMaterial {
    pub kind: LightMaterialKind,
    pub intensity: f32,
    pub scale: f32,
    pub motion: f32,
    pub palette: LightPalette,
    pub hue: f32,
    pub saturation: f32,
    pub seed: u32,
}

impl Default for LightMaterial {
    fn default() -> Self {
        Self {
            kind: LightMaterialKind::None,
            intensity: 0.85,
            scale: 1.0,
            motion: 0.28,
            palette: LightPalette::Preset,
            hue: 0.54,
            saturation: 0.68,
            seed: 0x57A7_0A11,
        }
    }
}

impl LightMaterial {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.intensity = finite_or(self.intensity, defaults.intensity).clamp(0.0, 1.5);
        self.scale = finite_or(self.scale, defaults.scale).clamp(0.45, 2.2);
        self.motion = finite_or(self.motion, defaults.motion).clamp(0.0, 1.0);
        self.hue = finite_or(self.hue, defaults.hue).rem_euclid(1.0);
        self.saturation = finite_or(self.saturation, defaults.saturation).clamp(0.0, 1.0);
        self
    }
}

/// One independently positioned and animated ambient light.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightSource {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub shape: LightSourceShape,
    pub aspect: f32,
    pub rotation: f32,
    pub intensity: f32,
    pub palette: LightPalette,
    pub hue: f32,
    pub saturation: f32,
    pub falloff: LightFalloff,
    pub drift: f32,
    pub phase: f32,
    pub audio_response: LightAudioResponse,
    pub audio_intensity: f32,
    pub audio_scale: f32,
}

impl Default for LightSource {
    fn default() -> Self {
        Self {
            x: 0.56,
            y: 0.42,
            radius: 0.32,
            shape: LightSourceShape::Circle,
            aspect: 2.0,
            rotation: 0.0,
            intensity: 1.0,
            palette: LightPalette::Preset,
            hue: 0.56,
            saturation: 0.72,
            falloff: LightFalloff::Diffuse,
            drift: 0.0,
            phase: 0.0,
            audio_response: LightAudioResponse::Energy,
            audio_intensity: 0.0,
            audio_scale: 0.18,
        }
    }
}

impl LightSource {
    /// A visible, deliberately offset source suitable for an Add action.
    #[must_use]
    pub fn added(index: usize) -> Self {
        const POSITIONS: [(f32, f32); MAX_LIGHT_SOURCES] =
            [(0.56, 0.42), (-0.10, 0.66), (1.12, 0.22), (0.38, 1.10)];
        const HUES: [f32; MAX_LIGHT_SOURCES] = [0.56, 0.78, 0.08, 0.46];
        let slot = index.min(MAX_LIGHT_SOURCES - 1);
        let phase = f32::from(u16::try_from(slot).unwrap_or_default())
            / f32::from(u16::try_from(MAX_LIGHT_SOURCES).unwrap_or(1));
        Self {
            x: POSITIONS[slot].0,
            y: POSITIONS[slot].1,
            radius: if slot == 0 { 0.32 } else { 0.28 },
            shape: if slot == 0 {
                LightSourceShape::Circle
            } else if slot == 2 {
                LightSourceShape::Beam
            } else {
                LightSourceShape::Oval
            },
            aspect: if slot == 2 { 2.8 } else { 2.0 },
            rotation: [0.0, -0.08, 0.13, 0.22][slot],
            intensity: if slot == 0 { 1.0 } else { 0.78 },
            palette: if slot == 0 {
                LightPalette::Preset
            } else {
                LightPalette::Custom
            },
            hue: HUES[slot],
            saturation: 0.72,
            falloff: if slot == 2 {
                LightFalloff::Halo
            } else {
                LightFalloff::Diffuse
            },
            drift: 0.0,
            phase,
            audio_response: match slot {
                1 => LightAudioResponse::Bass,
                2 => LightAudioResponse::Treble,
                3 => LightAudioResponse::Onset,
                _ => LightAudioResponse::Energy,
            },
            audio_intensity: if slot == 0 { 0.0 } else { 0.22 },
            audio_scale: if slot == 0 { 0.18 } else { 0.12 },
        }
    }

    #[must_use]
    pub fn normalized(mut self) -> Self {
        let defaults = Self::default();
        self.x = finite_or(self.x, defaults.x).clamp(-4.0, 5.0);
        self.y = finite_or(self.y, defaults.y).clamp(-4.0, 5.0);
        self.radius = finite_or(self.radius, defaults.radius).clamp(0.05, 2.0);
        self.aspect = finite_or(self.aspect, defaults.aspect).clamp(1.0, 4.0);
        self.rotation = finite_or(self.rotation, defaults.rotation).clamp(-0.5, 0.5);
        self.intensity = finite_or(self.intensity, defaults.intensity).clamp(0.0, 2.0);
        self.hue = finite_or(self.hue, defaults.hue).rem_euclid(1.0);
        self.saturation = finite_or(self.saturation, defaults.saturation).clamp(0.0, 1.0);
        self.drift = finite_or(self.drift, defaults.drift).clamp(0.0, 0.18);
        self.phase = finite_or(self.phase, defaults.phase).rem_euclid(1.0);
        self.audio_intensity =
            finite_or(self.audio_intensity, defaults.audio_intensity).clamp(0.0, 1.5);
        self.audio_scale = finite_or(self.audio_scale, defaults.audio_scale).clamp(0.0, 0.8);
        self
    }
}

/// A composable light layer rendered independently from the subject effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmbientLayer {
    pub enabled: bool,
    pub field: LightMaterial,
    pub sources: Vec<LightSource>,
    #[serde(
        default,
        rename = "composition_visible",
        skip_serializing,
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) legacy_subject_enabled: Option<bool>,
}

impl Default for AmbientLayer {
    fn default() -> Self {
        Self {
            enabled: true,
            field: LightMaterial::default(),
            sources: vec![LightSource::default()],
            legacy_subject_enabled: None,
        }
    }
}

impl AmbientLayer {
    /// Disable the field and all light sources.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            field: LightMaterial {
                kind: LightMaterialKind::None,
                ..LightMaterial::default()
            },
            sources: Vec::new(),
            legacy_subject_enabled: None,
        }
    }

    /// Violet light for the built-in scene.
    #[must_use]
    fn bundled_nebula() -> Self {
        Self {
            enabled: true,
            field: LightMaterial {
                kind: LightMaterialKind::None,
                ..LightMaterial::default()
            },
            sources: vec![LightSource {
                x: 0.72,
                y: 0.72,
                radius: 0.46,
                shape: LightSourceShape::Circle,
                aspect: 1.6,
                rotation: 0.0,
                intensity: 0.9,
                palette: LightPalette::Custom,
                hue: 0.76,
                saturation: 0.7,
                falloff: LightFalloff::Diffuse,
                drift: 0.25,
                phase: 0.0,
                audio_response: LightAudioResponse::Energy,
                audio_intensity: 0.18,
                audio_scale: 0.12,
            }],
            legacy_subject_enabled: None,
        }
    }

    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.field = self.field.normalized();
        self.sources.truncate(MAX_LIGHT_SOURCES);
        self.sources = self
            .sources
            .into_iter()
            .map(LightSource::normalized)
            .collect();
        self
    }

    /// Adds a visible source when capacity permits.
    pub fn add_source(&mut self) -> bool {
        if self.sources.len() >= MAX_LIGHT_SOURCES {
            return false;
        }
        self.sources.push(LightSource::added(self.sources.len()));
        true
    }

    /// Removes one source without changing the remaining sources' parameters.
    pub fn remove_source(&mut self, index: usize) -> bool {
        if index >= self.sources.len() {
            return false;
        }
        self.sources.remove(index);
        true
    }

    fn take_legacy_subject_enabled(&mut self) -> Option<bool> {
        self.legacy_subject_enabled.take()
    }
}

/// Complete visual-stage configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VisualStage {
    /// Active bundled theme (index into [`visual_themes`]).
    #[serde(default)]
    pub theme: usize,
    #[serde(alias = "focus")]
    pub subject: SubjectLayer,
    #[serde(alias = "lighting", alias = "light")]
    pub ambient: AmbientLayer,
}

impl VisualStage {
    #[must_use]
    pub fn normalized(mut self) -> Self {
        if let Some(enabled) = self.ambient.take_legacy_subject_enabled() {
            self.subject.enabled = enabled;
        }
        self.theme %= visual_themes().len();
        self.subject = self.subject.normalized();
        self.ambient = self.ambient.normalized();
        self
    }

    /// Activates a bundled theme: subject effect, tuning, and ambience are
    /// applied together so the stage always reads as one authored scene.
    pub fn apply_theme(&mut self, theme_index: usize) {
        self.theme = theme_index % visual_themes().len();
        let theme = &visual_themes()[self.theme];
        self.subject.effect = theme.effect % SUBJECT_EFFECTS.len();
        self.subject.enabled = theme.subject_enabled;
        self.subject.tuning = theme.tuning.normalized();
        self.ambient = theme.ambient.clone();
    }

    /// The theme index whose bundled subject matches `effect` most closely
    /// (used to migrate pre-theme persisted state).
    #[must_use]
    pub fn theme_index_for_effect(effect: usize) -> usize {
        let effect = effect % SUBJECT_EFFECTS.len();
        visual_themes()
            .iter()
            .position(|theme| theme.effect == effect && theme.subject_enabled)
            .unwrap_or(DEFAULT_VISUAL_THEME)
    }
}

pub(crate) fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
