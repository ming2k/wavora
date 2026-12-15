//! Audio-reactive visual engines rendered with Optics GFX.
//!
//! Subject effects share a feature contract and transition model, but each has
//! its own visual model. Adding an effect does not require touching playback,
//! application state, or the UI toolkit.

#[allow(unsafe_code)]
mod target;

use crate::target::PaintTarget;
use optics_gfx::{Device, Format, GradientStop, Image, rgba};
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::{Arc, LazyLock, RwLock};
use wavora_audio_analysis::{AudioFeatures, SPECTRUM_BANDS};

/// Maximum number of independently positioned light sources.
///
/// The bound keeps serialized scenes understandable and caps full-screen
/// overdraw on integrated GPUs while still allowing useful colour mixing.
pub const MAX_LIGHT_SOURCES: usize = 4;

type SubjectRenderer = fn(&dyn PaintTarget, &VisualState, VisualPreset);

/// Metadata, palette, and renderer for one selectable subject effect.
///
/// Keeping the renderer in the registry makes subject effects self-contained:
/// adding one does not require a second dispatch table in the stage painter.
#[derive(Debug, Clone, Copy)]
pub struct VisualPreset {
    pub accent: [u8; 3],
    pub secondary: [u8; 3],
    renderer: SubjectRenderer,
}

impl VisualPreset {
    fn draw(self, canvas: &dyn PaintTarget, state: &VisualState) {
        (self.renderer)(canvas, state, self);
    }
}

/// Built-in effects. Their visual models intentionally differ; these are not
/// colour variants of a shared waveform.
pub const SUBJECT_EFFECTS: [VisualPreset; 11] = [
    VisualPreset {
        accent: [112, 246, 218],
        secondary: [108, 149, 255],
        renderer: draw_particle_veil,
    },
    VisualPreset {
        accent: [255, 92, 112],
        secondary: [244, 210, 138],
        renderer: draw_pulse_tunnel,
    },
    VisualPreset {
        accent: [104, 205, 255],
        secondary: [139, 109, 255],
        renderer: draw_orbital_core,
    },
    VisualPreset {
        accent: [174, 111, 255],
        secondary: [72, 218, 255],
        renderer: draw_spectral_void,
    },
    VisualPreset {
        accent: [244, 210, 138],
        secondary: [255, 126, 91],
        renderer: draw_vinyl_halo,
    },
    VisualPreset {
        accent: [125, 232, 203],
        secondary: [126, 151, 255],
        renderer: draw_star_river,
    },
    VisualPreset {
        accent: [255, 111, 199],
        secondary: [89, 214, 255],
        renderer: draw_prism_ribbons,
    },
    VisualPreset {
        accent: [255, 183, 92],
        secondary: [164, 116, 255],
        renderer: draw_luminous_bloom,
    },
    VisualPreset {
        accent: [155, 184, 207],
        secondary: [111, 231, 255],
        renderer: draw_ripple_field,
    },
    VisualPreset {
        accent: [244, 142, 75],
        secondary: [57, 128, 232],
        renderer: draw_particle_terrain,
    },
    VisualPreset {
        accent: [244, 210, 138],
        secondary: [104, 205, 255],
        renderer: draw_cover_relief,
    },
];

/// A bundled visual theme: one subject effect paired with a matching
/// ambience.
///
/// The Visual Stage no longer exposes subject and ambient as independent
/// layers; users pick one of these coherent sets. Each entry is authored as
/// a whole — palette, motion character, light field — so any choice reads
/// intentional on both the immersive stage and the quiet app backdrop.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualTheme {
    /// Subject effect this theme is built around (index into
    /// [`SUBJECT_EFFECTS`]).
    pub effect: usize,
    /// Subject tuning baked into the theme. Applied when the theme is
    /// activated so themes are distinct in motion, not just in colour.
    pub tuning: VisualTuning,
    /// Whether the subject effect is drawn at all. "Pure" themes keep the
    /// starfield night as the entire show.
    pub subject_enabled: bool,
    /// The bundled ambient light field.
    pub ambient: AmbientLayer,
}

impl VisualTheme {
    #[must_use]
    pub fn new(effect: usize) -> Self {
        Self {
            effect,
            tuning: VisualTuning {
                intensity: 1.0,
                motion: 1.0,
                depth: 1.0,
                glow: 1.0,
            },
            subject_enabled: true,
            ambient: AmbientLayer::disabled(),
        }
    }

    #[must_use]
    pub const fn tuning(mut self, tuning: VisualTuning) -> Self {
        self.tuning = tuning;
        self
    }

    #[must_use]
    pub const fn subject_off(mut self) -> Self {
        self.subject_enabled = false;
        self
    }

    #[must_use]
    pub fn ambient(mut self, ambient: AmbientLayer) -> Self {
        self.ambient = ambient;
        self
    }

    /// The subject effect preset this theme is built on.
    #[must_use]
    pub fn preset(&self) -> VisualPreset {
        SUBJECT_EFFECTS[self.effect % SUBJECT_EFFECTS.len()]
    }
}

impl Default for VisualTheme {
    fn default() -> Self {
        Self::new(DEFAULT_VISUAL_THEME)
    }
}

/// The bundled themes, in rail order.
///
/// `Clear Night` is first and is the default: subject off, ambience off —
/// the stage shows the drifting starfield alone, clean and pure. The
/// remaining themes bundle each effect with a light field tuned to its
/// palette.
#[must_use]
pub fn visual_themes() -> &'static [VisualTheme] {
    static THEMES: LazyLock<Vec<VisualTheme>> = LazyLock::new(|| {
        vec![
            // 0 — the default: violet Spectral Void over a quiet nebula.
            // Wavora's product chrome (sidebar, player, sliders, favorites)
            // keys off this accent, so the rail leads with the signature
            // violet look.
            VisualTheme::new(3).ambient(AmbientLayer::bundled_nebula()),
            // 1 — pure starfield, subject off, nothing else.
            VisualTheme::new(0).subject_off(),
            // 2 — Particle Veil with a soft teal veil of light.
            VisualTheme::new(0).ambient(AmbientLayer::bundled_veil()),
            // 3 — Pulse Tunnel, warm and focused.
            VisualTheme::new(1)
                .tuning(VisualTuning {
                    intensity: 1.1,
                    motion: 1.1,
                    depth: 1.0,
                    glow: 1.0,
                })
                .ambient(AmbientLayer::bundled_ember()),
            // 4 — Orbital Core with an ocean wash.
            VisualTheme::new(2).ambient(AmbientLayer::bundled_veil()),
            // 5 — Vinyl Halo: golden room glow.
            VisualTheme::new(4).ambient(AmbientLayer::bundled_ember()),
            // 6 — Star River: the river over a hint of night haze.
            VisualTheme::new(5).ambient(AmbientLayer::bundled_haze()),
            // 7 — Prism Ribbons: magenta bloom.
            VisualTheme::new(6).ambient(AmbientLayer::bundled_nebula()),
            // 8 — Luminous Bloom: daylight bloom, gentle wash.
            VisualTheme::new(7).ambient(AmbientLayer::bundled_haze()),
            // 9 — Ripple Field: silver and calm.
            VisualTheme::new(8).ambient(AmbientLayer::bundled_haze()),
            // 10 — Particle Terrain: sunset embers.
            VisualTheme::new(9).ambient(AmbientLayer::bundled_ember()),
            // 11 — Cover Relief: the artwork drives it; keep light minimal.
            VisualTheme::new(10).ambient(AmbientLayer::bundled_haze()),
        ]
    });
    &THEMES
}

/// The index of the default (violet Spectral Void) theme.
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
            // 1.0 rather than the former 0.9: an extra 10% discount left
            // the ambient lights barely perceptible — the "background
            // effects look dim" report. Baseline brightness now lives in
            // the lobe peak alphas and the base gradient, which were
            // lowered ~30% together for a darker default ambience; glow
            // stays a neutral 1.0 multiplier with 0.25–1.50 headroom on
            // either side.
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
///
/// Positions are normalized window coordinates. Values outside `0..=1` are
/// intentional: they place the source outside the window while its tail can
/// remain visible. Radius and drift are fractions of the window's effective
/// width. Radius is the circle radius or the short-axis radius of an elongated
/// source; aspect and rotation define its long axis.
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
            // 0.32 rather than the former 0.48: the lobe is sized against
            // the window width, so 0.48 put a ~0.96-window-diameter pool of
            // light behind the UI — large enough that the scene read as a
            // backlit panel instead of light in a dark room. A contained
            // pool (~2/3 window diameter) leaves real darkness for the
            // light to glow out of; the radius slider (0.05–2.0) still
            // spans the full former range.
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
    legacy_subject_enabled: Option<bool>,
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
    /// The fully-off layer: no field, no sources. Used by the default
    /// "Clear Night" theme where the starfield is the entire ambience.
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

    /// A single soft Diffuse lobe tinted toward `hue`.
    #[must_use]
    fn bundled_lobe(hue: f32, x: f32, y: f32, radius: f32, drift: f32) -> Self {
        Self {
            enabled: true,
            field: LightMaterial {
                kind: LightMaterialKind::None,
                ..LightMaterial::default()
            },
            sources: vec![LightSource {
                x,
                y,
                radius,
                shape: LightSourceShape::Circle,
                aspect: 1.6,
                rotation: 0.0,
                intensity: 0.9,
                palette: LightPalette::Custom,
                hue,
                saturation: 0.7,
                falloff: LightFalloff::Diffuse,
                drift,
                phase: 0.0,
                audio_response: LightAudioResponse::Energy,
                audio_intensity: 0.18,
                audio_scale: 0.12,
            }],
            legacy_subject_enabled: None,
        }
    }

    /// Cool teal veil — Particle Veil / Orbital Core themes.
    #[must_use]
    pub fn bundled_veil() -> Self {
        Self::bundled_lobe(0.52, 0.78, 0.24, 0.42, 0.35)
    }

    /// Warm ember glow — Pulse Tunnel / Vinyl Halo / Particle Terrain.
    #[must_use]
    pub fn bundled_ember() -> Self {
        Self::bundled_lobe(0.08, 0.24, 0.78, 0.38, 0.3)
    }

    /// Deep violet nebula — Spectral Void / Prism Ribbons.
    #[must_use]
    pub fn bundled_nebula() -> Self {
        Self::bundled_lobe(0.76, 0.72, 0.72, 0.46, 0.25)
    }

    /// Barely-there neutral haze for themes whose subject already carries
    /// the scene.
    #[must_use]
    pub fn bundled_haze() -> Self {
        Self::bundled_lobe(0.58, 0.5, 0.85, 0.34, 0.2)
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

/// Complete visual-stage configuration. The active theme is the
/// user-facing control; subject and ambient are the derived scene it
/// expands into.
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
        self.subject = self.subject.normalized();
        self.ambient = self.ambient.normalized();
        self
    }

    /// Activates a bundled theme: subject effect, tuning, and ambience are
    /// applied together so the stage always reads as one authored scene.
    pub fn apply_theme(&mut self, theme_index: usize) {
        let theme = &visual_themes()[theme_index % visual_themes().len()];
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

/// Nominal visual-stage tick interval (~30 fps), mirroring
/// `VISUAL_STAGE_MIN_INTERVAL` in the app crate. Perceptual envelopes and
/// meter ballistics are tuned against this cadence: when a frame arrives
/// late (GPU jitter, compositor contention), `dt` exceeds the nominal
/// interval and the exponential blend `1 - exp(-speed * dt)` collapses
/// toward 1.0, making attacks instant and peaks ride at full level — the
/// halo audibly-invisibly but visibly *grows* exactly while the app feels
/// laggy. Clamping the smoothing dt to the nominal interval keeps
/// attack/release rates time-consistent under jitter; the drift/motion
/// clock keeps real time so ambient motion never slows down.
const NOMINAL_STAGE_DT: f32 = 1.0 / 30.0;

/// Maximum stage-clock seconds between present-relevant refreshes while
/// playing. Bounds the pixel error a cadence-capped host may accumulate by
/// skipping presents during quiet stretches of ambient motion to ~half a
/// second of slow backdrop drift — below what a viewer tracks as "frozen".
const REFRESH_MIN_INTERVAL: f32 = 0.5;

/// Envelope delta treated as "pixels changed": one LSB of an 8-bit channel.
/// Deltas at or below this vanish in the quantized output, so presenting a
/// frame that only moved this much would waste the entire present.
const FEATURE_EPSILON: f32 = 1.0 / 255.0;

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct StageViewport {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl StageViewport {
    fn is_visible(self) -> bool {
        self.width >= 80.0 && self.height >= 80.0
    }
}

/// Animated, normalized values used by the compact audio metric bars.
///
/// The order is loudness, pitch, spectral centroid, and onset. Keeping the
/// snapshot value-only lets the UI render it without taking ownership of the
/// animation clock or duplicating the feature mapping.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioMetricSnapshot {
    pub levels: [f32; 4],
    pub pulses: [f32; 4],
}

#[derive(Debug, Clone, Copy, Default)]
struct BallisticMetric {
    level: f32,
    fall_velocity: f32,
    pulse: f32,
}

impl BallisticMetric {
    fn update(&mut self, target: f32, impulse: f32, gravity: f32, pulse_decay: f32, dt: f32) {
        let target = target.clamp(0.0, 1.0);
        let rise = (target - self.level).max(0.0);
        if target >= self.level {
            self.level = target;
            self.fall_velocity = 0.0;
        } else {
            // A ballistic release starts gently, then accelerates until it
            // meets the live signal. A new upward sample immediately catches
            // the bar and resets the fall, like a peak meter with gravity.
            let fall_distance = self.fall_velocity.mul_add(dt, 0.5 * gravity * dt * dt);
            self.fall_velocity += gravity * dt;
            self.level = (self.level - fall_distance).max(target);
            if self.level <= target + f32::EPSILON {
                self.fall_velocity = 0.0;
            }
        }
        self.pulse = (self.pulse * (-pulse_decay * dt).exp())
            .max(impulse)
            .max(rise * 2.4)
            .clamp(0.0, 1.0);
    }

    fn is_settled(self) -> bool {
        self.level < 0.000_5 && self.pulse < 0.002 && self.fall_velocity < 0.002
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct AudioMetricMotion {
    metrics: [BallisticMetric; 4],
}

impl AudioMetricMotion {
    fn update(&mut self, features: &AudioFeatures, dt: f32) {
        let targets = normalized_audio_metrics(features);
        let onset = features.onset.clamp(0.0, 1.0);
        let impulses = [onset * 0.34, onset * 0.10, onset * 0.16, onset];
        // Transients should clear quickly; frequency-bearing values stay
        // readable long enough for the eye to track them.
        let gravity = [3.0, 1.7, 2.1, 6.2];
        let pulse_decay = [6.8, 5.2, 5.8, 9.5];
        for (index, metric) in self.metrics.iter_mut().enumerate() {
            metric.update(
                targets[index],
                impulses[index],
                gravity[index],
                pulse_decay[index],
                dt,
            );
        }
    }

    fn snapshot(self) -> AudioMetricSnapshot {
        AudioMetricSnapshot {
            levels: self.metrics.map(|metric| metric.level),
            pulses: self.metrics.map(|metric| metric.pulse),
        }
    }

    fn is_settled(self) -> bool {
        self.metrics.into_iter().all(BallisticMetric::is_settled)
    }
}

fn normalized_audio_metrics(features: &AudioFeatures) -> [f32; 4] {
    let loudness = if features.loudness_db.is_finite() {
        ((features.loudness_db.clamp(-60.0, 0.0) + 60.0) / 60.0).powf(0.82)
    } else {
        0.0
    };
    let pitch = if features.pitch_confidence > 0.2 {
        normalize_log_frequency(features.pitch_hz, 50.0, 1_200.0)
    } else {
        0.0
    };
    let centroid = normalize_log_frequency(features.spectral_centroid_hz, 45.0, 16_000.0);
    let onset = features.onset.clamp(0.0, 1.0).sqrt();
    [loudness, pitch, centroid, onset]
}

fn normalize_log_frequency(value: f32, minimum: f32, maximum: f32) -> f32 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    ((value.clamp(minimum, maximum) / minimum).ln() / (maximum / minimum).ln()).clamp(0.0, 1.0)
}

/// Render-thread snapshot. Audio fields are smoothed here rather than in the
/// decoder so every visual backend observes the same attack/release behavior.
#[derive(Debug, Clone)]
pub struct VisualState {
    pub width: f32,
    pub height: f32,
    /// Animation phase in seconds, wrapped into `[0, TAU)`-adjacent scale.
    ///
    /// Every consumer multiplies this by a small factor and feeds the result
    /// to `sin`/`cos`, so only the fractional turn matters. Wrapping keeps
    /// the mantissa near the origin: an unbounded f32 accumulator loses the
    /// frame-to-frame delta to quantization after a few hours at 60 fps (at
    /// 10^4 s the ULP is already ~10^-3 s, i.e. most of a frame step), which
    /// reads as the stage progressively stuttering then freezing. `turns`
    /// keeps the (unused elsewhere) absolute clock lossless if ever needed.
    pub elapsed: f32,
    pub elapsed_turns: u32,
    pub position_ratio: f32,
    pub playing: bool,
    pub features: AudioFeatures,
    pub subject_enabled: bool,
    pub preset: usize,
    pub tuning: VisualTuning,
    ambient: Arc<AmbientLayer>,
    artwork: Option<usize>,
    viewport: Option<StageViewport>,
    transition: f32,
    metric_motion: AudioMetricMotion,
    /// Set by [`VisualState::update`] when this tick changed pixels enough
    /// to matter: measured features above the per-field noise floor, a
    /// preset crossfade step, a resize/playing flip, or the bounded-drift
    /// refresh. Consumers read it via [`VisualState::content_changed`] and
    /// must treat it as one-shot: every `update` overwrites it.
    content_changed: bool,
    /// Seconds of stage clock advanced since the last present-relevant
    /// change; forces a refresh at [`REFRESH_MIN_INTERVAL`] so skipped
    /// presents cannot accumulate unbounded ambient-motion error.
    drift_since_change: f32,
}

impl Default for VisualState {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
            elapsed: 0.0,
            elapsed_turns: 0,
            position_ratio: 0.0,
            playing: false,
            features: AudioFeatures::default(),
            subject_enabled: true,
            preset: 0,
            tuning: VisualTuning::default(),
            ambient: Arc::new(AmbientLayer::default()),
            artwork: None,
            viewport: None,
            transition: 0.0,
            metric_motion: AudioMetricMotion::default(),
            content_changed: true,
            drift_since_change: REFRESH_MIN_INTERVAL, // first frame presents
        }
    }
}

impl VisualState {
    /// Advances animation, transitions, and feature envelopes.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        dt: f32,
        width: f32,
        height: f32,
        playing: bool,
        position_ratio: f32,
        measured: AudioFeatures,
        stage: &VisualStage,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let previous_transition = self.transition;
        let previous_width = self.width;
        let previous_height = self.height;
        let previous_subject_enabled = self.subject_enabled;
        let previous_playing = self.playing;
        let previous_features = self.features;
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.subject_enabled = stage.subject.enabled;
        self.tuning = stage.subject.tuning.normalized();
        if self.ambient.as_ref() != &stage.ambient {
            self.ambient = Arc::new(stage.ambient.clone().normalized());
        }
        // Wrap the motion clock every TAU seconds. Phase consumers only ever
        // take `elapsed * factor` into trig, which is periodic in TAU·factor,
        // so wrapping at TAU keeps every consumer's phase continuous (each
        // factor is applied to a value in the same range every frame) while
        // the accumulator never leaves the well-conditioned part of f32.
        let advanced = dt * self.tuning.motion;
        self.elapsed += advanced;
        if self.elapsed >= std::f32::consts::TAU {
            self.elapsed -= std::f32::consts::TAU;
            self.elapsed_turns = self.elapsed_turns.wrapping_add(1);
        }
        self.position_ratio = position_ratio.clamp(0.0, 1.0);
        self.playing = playing;
        let preset = stage.subject.effect % SUBJECT_EFFECTS.len();
        if preset != self.preset {
            self.preset = preset;
            self.transition = 1.0;
        }
        self.transition = (self.transition - dt * 1.45).max(0.0);

        let measured = if playing {
            measured
        } else {
            AudioFeatures::default()
        };
        // Perceptual smoothing and meter ballistics run at the nominal stage
        // cadence even when this tick arrived late (see NOMINAL_STAGE_DT).
        let perceptual_dt = dt.min(NOMINAL_STAGE_DT);
        self.metric_motion.update(&measured, perceptual_dt);
        let mut target = measured;
        apply_intensity(&mut target, self.tuning.intensity);
        smooth_features(&mut self.features, &target, perceptual_dt);

        // ---- Present-relevance tracking -----------------------------------
        // One-shot flag: did *this* tick change pixels enough to warrant a
        // present? Read once per stage tick by the host; the next `update`
        // overwrites it.
        let mut changed = false;

        // Exact-change signals. A resize, preset crossfade step, or
        // playing/paused flip must always present even if the audio
        // envelopes sit below every threshold. Width/height compare exactly
        // on purpose: both mirror window dimensions which only move in
        // device-pixel steps (update writes `max(1.0)` of the incoming raw),
        // so bitwise inequality is the correct predicate, not a tolerance.
        #[allow(clippy::float_cmp)]
        let geometry_moved = previous_width != self.width || previous_height != self.height;
        changed |= geometry_moved
            || previous_subject_enabled != self.subject_enabled
            || previous_playing != self.playing
            || previous_transition > 0.0
            || self.transition > 0.0;

        // Feature envelopes above the visual noise floor (one 8-bit LSB).
        // While the stage is quiet (breakdowns, silence gaps) these stay
        // false — that is what lets a cadence-capped host skip presenting
        // otherwise-static frames.
        let envelope_moved = |before: f32, after: f32| (after - before).abs() > FEATURE_EPSILON;
        changed |= envelope_moved(previous_features.energy, self.features.energy)
            || envelope_moved(previous_features.rms, self.features.rms)
            || envelope_moved(previous_features.peak, self.features.peak);
        for (band_before, band_after) in previous_features
            .spectrum
            .iter()
            .zip(self.features.spectrum.iter())
        {
            changed |= envelope_moved(*band_before, *band_after);
        }

        // Bounded-skip safety net: ambient motion keeps advancing `elapsed`
        // even when no audio signal fires, so skipping hosts would
        // otherwise accumulate unbounded pixel error across long quiet
        // stretches (slow exponential tails included). Force a refresh at
        // least twice per second, capping the worst-case deviation at half
        // a second of ambient motion — imperceptible for a backdrop wash,
        // and every such refresh re-syncs the presented truth exactly.
        self.drift_since_change += dt;
        if self.drift_since_change >= REFRESH_MIN_INTERVAL {
            changed = true;
        }
        if changed {
            self.drift_since_change = 0.0;
        }

        self.content_changed = changed;
    }

    /// Returns the current UI meter animation without exposing mutable motion
    /// state to the chrome layer.
    #[must_use]
    pub fn audio_metric_snapshot(&self) -> AudioMetricSnapshot {
        self.metric_motion.snapshot()
    }

    pub fn set_stage_viewport(&mut self, viewport: Option<(f32, f32, f32, f32)>) {
        let next = viewport.map(|(x, y, width, height)| StageViewport {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        });
        if next != self.viewport {
            // A viewport change re-routes the scene between the shell and
            // the stage rect (entering, leaving, or moving the Visual
            // Stage), so the presented frame is immediately stale. Flag it
            // so the host repaints instead of keeping the old pixels.
            self.viewport = next;
            self.content_changed = true;
            self.drift_since_change = 0.0;
        }
    }

    /// Whether a stage viewport is currently attached (the Visual Stage is
    /// on screen).
    #[must_use]
    pub fn has_stage_viewport(&self) -> bool {
        self.viewport.is_some()
    }

    /// Whether host-owned motion still needs an active-rate follow-up frame.
    ///
    /// While playing, frames continue indefinitely so the stage clock advances
    /// and envelopes track the audio. Whether any *given* frame changes pixels
    /// is decided separately by the host cadence cap (`App::tick`); see the
    /// project ADR on present throttling. After playback stops, frames
    /// continue only until the visible envelopes have settled, allowing Iris
    /// to return to its low-power idle cadence. Ambient drift is deliberately
    /// excluded: while paused the scene freezes instead of animating unseen
    /// light sources at full rate forever.
    #[must_use]
    pub fn needs_animation_frame(&self) -> bool {
        self.playing
            || self.transition > 0.0
            || !features_are_settled(&self.features)
            || !self.metric_motion.is_settled()
    }

    /// Whether the stage *content* just changed on this tick.
    ///
    /// Set by [`VisualState::update`] whenever the call advanced scene state
    /// far enough to alter pixels — measured features above the visual
    /// noise floor, a preset transition step, or subject geometry driven by
    /// feature levels. Quiet stretches while playing (breakdowns, silence)
    /// leave this false: the backdrop compositing is unchanged even though
    /// the clock advances, so hosts may skip presenting those frames under
    /// [`crate`]-level cadence caps.
    #[must_use]
    pub fn content_changed(&self) -> bool {
        self.content_changed
    }
}

pub type SharedVisualState = Arc<RwLock<VisualState>>;

#[must_use]
pub fn shared_state(stage: &VisualStage) -> SharedVisualState {
    Arc::new(RwLock::new(VisualState {
        subject_enabled: stage.subject.enabled,
        preset: stage.subject.effect % SUBJECT_EFFECTS.len(),
        tuning: stage.subject.tuning.normalized(),
        ambient: Arc::new(stage.ambient.clone().normalized()),
        ..VisualState::default()
    }))
}

const MATERIAL_OVERSCAN: f32 = 0.10;
const MATERIAL_LONG_EDGE: u32 = 512;
const MATERIAL_SHORT_EDGE_MIN: u32 = 224;

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn material_texture_dimensions(logical_width: f32, logical_height: f32) -> (u32, u32) {
    let aspect = (logical_width.max(1.0) / logical_height.max(1.0)).clamp(0.35, 2.85);
    if aspect >= 1.0 {
        let height = ((MATERIAL_LONG_EDGE as f32 / aspect).round() as u32)
            .clamp(MATERIAL_SHORT_EDGE_MIN, MATERIAL_LONG_EDGE);
        (MATERIAL_LONG_EDGE, height)
    } else {
        let width = ((MATERIAL_LONG_EDGE as f32 * aspect).round() as u32)
            .clamp(MATERIAL_SHORT_EDGE_MIN, MATERIAL_LONG_EDGE);
        (width, MATERIAL_LONG_EDGE)
    }
}

#[allow(clippy::cast_precision_loss)]
fn generate_material_texture(key: &MaterialTextureKey) -> Vec<u8> {
    let pixel_count = (key.width as usize).saturating_mul(key.height as usize);
    let mut pixels = vec![0_u8; pixel_count.saturating_mul(4)];
    if key.field.kind == LightMaterialKind::None {
        return pixels;
    }
    let inverse_width = 1.0 / key.width.max(1) as f32;
    let inverse_height = 1.0 / key.height.max(1) as f32;
    let span = 1.0 + MATERIAL_OVERSCAN * 2.0;
    for y in 0..key.height {
        let scene_y = (y as f32 + 0.5).mul_add(inverse_height * span, -MATERIAL_OVERSCAN);
        for x in 0..key.width {
            let scene_x = (x as f32 + 0.5).mul_add(inverse_width * span, -MATERIAL_OVERSCAN);
            let pixel = match key.field.kind {
                LightMaterialKind::None => [0, 0, 0, 0],
                LightMaterialKind::Watercolor => watercolor_pixel(key, scene_x, scene_y),
                LightMaterialKind::Caustics => caustics_pixel(key, scene_x, scene_y),
                LightMaterialKind::Aurora => aurora_pixel(key, scene_x, scene_y),
                LightMaterialKind::Nebula => nebula_pixel(key, scene_x, scene_y),
            };
            let offset = ((y as usize) * (key.width as usize) + x as usize) * 4;
            pixels[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    pixels
}

fn material_palette(key: &MaterialTextureKey) -> ([u8; 3], [u8; 3]) {
    match key.field.palette {
        LightPalette::Preset => (key.preset_accent, key.preset_secondary),
        LightPalette::Custom => custom_light_palette(key.field.hue, key.field.saturation),
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn watercolor_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let height_in_widths = 1.0 / aspect;
    let scale = key.field.scale;
    let warp_x = (fbm(scene_x * 2.1 * scale, scene_y * 2.1 * scale, key.field.seed) - 0.5) * 0.15;
    let warp_y = (fbm(
        scene_x * 2.3 * scale + 9.7,
        scene_y * 2.3 * scale - 4.1,
        key.field.seed ^ 0xA341_316C,
    ) - 0.5)
        * 0.15;

    let fallback_anchors = [
        MaterialAnchor::from(&LightSource::added(0)),
        MaterialAnchor::from(&LightSource::added(1)),
    ];
    let anchors: &[MaterialAnchor] = if key.anchors.is_empty() {
        &fallback_anchors
    } else {
        &key.anchors
    };
    let mut alpha_union = 0.0_f32;
    let mut colour_sum = [0.0_f32; 3];
    let mut colour_weight = 0.0_f32;
    for (index, anchor) in anchors.iter().enumerate() {
        let radius = anchor.radius * 0.92_f32.min(height_in_widths * 1.7);
        for pigment_index in 0_u32..2 {
            let pigment_phase = anchor.phase.mul_add(
                std::f32::consts::TAU,
                index as f32 * 0.73 + pigment_index as f32 * 2.71,
            );
            let centre_x = anchor.x + pigment_phase.cos() * radius * 0.16;
            let centre_y = anchor.y + pigment_phase.sin() * radius * 0.13 / height_in_widths;
            let dx = scene_x + warp_x - centre_x;
            let dy = (scene_y + warp_y - centre_y) * height_in_widths;
            let rotation = anchor.rotation * std::f32::consts::TAU;
            let local_x = rotation.cos().mul_add(dx, rotation.sin() * dy);
            let local_y = (-rotation.sin()).mul_add(dx, rotation.cos() * dy);
            let radius = radius.max(0.025);
            let distance = match anchor.shape {
                LightSourceShape::Circle => local_x.hypot(local_y) / radius,
                LightSourceShape::Oval => (local_x / anchor.aspect).hypot(local_y) / radius,
                LightSourceShape::Beam => {
                    let longitudinal = local_x.abs() / (radius * anchor.aspect);
                    let lateral = local_y.abs() / radius;
                    (longitudinal.powi(4) + lateral.powi(4)).powf(0.25)
                }
            };
            let pigment_slot = (index as u32).wrapping_mul(2) + pigment_index;
            let edge_noise = fbm(
                scene_x * 5.4 * scale + pigment_slot as f32 * 3.7,
                scene_y * 5.4 * scale - pigment_slot as f32 * 2.9,
                key.field.seed ^ pigment_slot.wrapping_mul(0x9E37_79B9),
            );
            let boundary = 1.02 - distance + (edge_noise - 0.5) * 0.58;
            let wash = smoothstep(0.0, 0.72, boundary);
            if wash <= f32::EPSILON {
                continue;
            }
            let granulation = 0.62
                + fbm(
                    scene_x * 23.0 * scale,
                    scene_y * 23.0 * scale,
                    key.field.seed ^ 0xC801_3EA4 ^ pigment_slot,
                ) * 0.38;
            let tide = scene_x
                .mul_add(17.0, scene_y * 11.0 + pigment_slot as f32 * 1.7)
                .sin()
                * 0.5
                + 0.5;
            let density = wash.powf(0.78) * granulation * (0.82 + tide * 0.18);
            let source_alpha = (density * 0.17 * key.field.intensity).clamp(0.0, 0.38);
            alpha_union = 1.0 - (1.0 - alpha_union) * (1.0 - source_alpha);
            let pigment = if pigment_index == 0 {
                mix_rgb(primary, secondary, edge_noise * 0.22)
            } else {
                mix_rgb(secondary, primary, edge_noise * 0.18)
            };
            for channel in 0..3 {
                colour_sum[channel] += f32::from(pigment[channel]) * density;
            }
            colour_weight += density;
        }
    }
    if colour_weight <= f32::EPSILON {
        return [0, 0, 0, 0];
    }
    let colour = colour_sum.map(|channel| (channel / colour_weight).round().clamp(0.0, 255.0));
    premultiplied_pixel(colour, alpha_union)
}

#[allow(clippy::cast_precision_loss)]
fn caustics_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let scale = key.field.scale;
    let x = scene_x * aspect * 7.5 * scale;
    let y = scene_y * 7.5 * scale;
    let warp = fbm(x * 0.24, y * 0.24, key.field.seed) - 0.5;
    let wave = (x * 1.37 + warp * 2.1).sin()
        + (y * 1.83 - warp * 1.7).sin()
        + ((x + y) * 0.91 + warp).sin();
    let cross_wave = (x.mul_add(0.73, -y * 1.19) + warp * 2.6).sin()
        + (x.mul_add(1.11, y * 0.58) - warp * 1.4).sin();
    let ridge = (-wave.abs() * 4.6).exp().powf(1.5);
    let cross_ridge = (-cross_wave.abs() * 5.8).exp().powf(1.8);
    let shimmer = (ridge * 0.72 + cross_ridge * 0.54).clamp(0.0, 1.0);
    let grain = 0.76
        + fbm(
            scene_x * 31.0 * scale,
            scene_y * 31.0 * scale,
            key.field.seed ^ 0xAD90_7A1D,
        ) * 0.24;
    let alpha = ((shimmer - 0.08).max(0.0) * grain * 0.23 * key.field.intensity).clamp(0.0, 0.38);
    let colour = mix_rgb(primary, secondary, (warp + 0.5).clamp(0.0, 1.0));
    premultiplied_pixel(
        colour.map(|channel| f32::from(channel.saturating_add(18))),
        alpha,
    )
}

#[allow(clippy::cast_precision_loss)]
fn aurora_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let aspect = key.width as f32 / key.height.max(1) as f32;
    let scale = key.field.scale;
    let x = scene_x * aspect * scale;
    let y = scene_y * scale;
    let warp = fbm(x * 1.7, y * 0.72, key.field.seed) - 0.5;
    let fine_warp = fbm(x * 4.8 + 7.3, y * 1.4 - 2.1, key.field.seed ^ 0x6C8E_9CF5) - 0.5;
    let curtain = (x * 5.2 + warp * 2.8 + fine_warp * 0.9).sin();
    let second_curtain = (x * 3.4 - warp * 2.1 + 1.7).sin();
    let crest = 0.42 + curtain * 0.14 + second_curtain * 0.06;
    let distance = (y - crest).abs();
    let ribbon = (-distance * distance * 34.0).exp();
    let tail = ((y - crest) * 3.2).clamp(0.0, 1.0);
    let striation = 0.58 + (x * 28.0 + fine_warp * 5.0).sin().abs() * 0.42;
    let alpha = ribbon * (1.0 - tail * 0.44) * striation * 0.26 * key.field.intensity;
    let colour = mix_rgb(
        primary,
        secondary,
        (scene_x * 0.45 + warp + 0.5).rem_euclid(1.0),
    );
    premultiplied_pixel(colour.map(f32::from), alpha.clamp(0.0, 0.42))
}

fn nebula_pixel(key: &MaterialTextureKey, scene_x: f32, scene_y: f32) -> [u8; 4] {
    let (primary, secondary) = material_palette(key);
    let scale = key.field.scale;
    let broad = fbm(scene_x * 2.2 * scale, scene_y * 2.2 * scale, key.field.seed);
    let folds = fbm(
        scene_x * 5.1 * scale + broad * 1.6,
        scene_y * 4.7 * scale - broad * 1.2,
        key.field.seed ^ 0xB529_7A4D,
    );
    let grain = fbm(
        scene_x * 17.0 * scale,
        scene_y * 17.0 * scale,
        key.field.seed ^ 0x68E3_1DA4,
    );
    let density = smoothstep(0.43, 0.78, broad * 0.66 + folds * 0.44) * (0.72 + grain * 0.28);
    let alpha = density.powf(1.22) * 0.24 * key.field.intensity;
    let colour = mix_rgb(
        primary,
        secondary,
        (folds * 0.74 + grain * 0.26).clamp(0.0, 1.0),
    );
    premultiplied_pixel(colour.map(f32::from), alpha.clamp(0.0, 0.40))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mix_rgb(first: [u8; 3], second: [u8; 3], amount: f32) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    std::array::from_fn(|index| {
        f32::from(first[index])
            .mul_add(1.0 - amount, f32::from(second[index]) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn premultiplied_pixel(colour: [f32; 3], alpha: f32) -> [u8; 4] {
    let alpha = alpha.clamp(0.0, 1.0);
    let alpha_u8 = (alpha * 255.0).round() as u8;
    let channels = colour.map(|channel| (channel.clamp(0.0, 255.0) * alpha).round() as u8);
    [channels[0], channels[1], channels[2], alpha_u8]
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let normalized = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    normalized * normalized * (3.0 - 2.0 * normalized)
}

fn fbm(mut x: f32, mut y: f32, seed: u32) -> f32 {
    let mut value = 0.0;
    let mut amplitude = 0.54;
    let mut normalization = 0.0;
    for octave in 0_u32..4 {
        value += value_noise(x, y, seed ^ octave.wrapping_mul(0x68BC_21EB)) * amplitude;
        normalization += amplitude;
        x = x.mul_add(1.97, 0.37);
        y = y.mul_add(2.03, -0.29);
        amplitude *= 0.48;
    }
    value / normalization
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let sample = |px: i32, py: i32| {
        let mixed = (px as u32)
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add((py as u32).wrapping_mul(0x85EB_CA6B))
            ^ seed;
        hash01(mixed)
    };
    let top = sample(x0, y0).mul_add(1.0 - sx, sample(x0 + 1, y0) * sx);
    let bottom = sample(x0, y0 + 1).mul_add(1.0 - sx, sample(x0 + 1, y0 + 1) * sx);
    top.mul_add(1.0 - sy, bottom * sy)
}

#[derive(Debug, Clone, PartialEq)]
struct MaterialAnchor {
    x: f32,
    y: f32,
    radius: f32,
    shape: LightSourceShape,
    aspect: f32,
    rotation: f32,
    phase: f32,
}

impl From<&LightSource> for MaterialAnchor {
    fn from(source: &LightSource) -> Self {
        Self {
            x: source.x,
            y: source.y,
            radius: source.radius,
            shape: source.shape,
            aspect: source.aspect,
            rotation: source.rotation,
            phase: source.phase,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct MaterialTextureKey {
    width: u32,
    height: u32,
    field: LightMaterial,
    anchors: Vec<MaterialAnchor>,
    preset_accent: [u8; 3],
    preset_secondary: [u8; 3],
}

#[derive(Default)]
struct MaterialTextureCache {
    device: Option<*mut c_void>,
    key: Option<MaterialTextureKey>,
    image: Option<Image>,
    /// Pixels for the current key that have not been uploaded yet.
    pending_upload: Option<(MaterialTextureKey, Vec<u8>)>,
    /// Background job in flight for a key that is not yet current.
    generating: Option<MaterialTextureJob>,
}

/// Shared state between the UI thread (submitting/cancelling jobs) and the
/// single material generator thread.
struct MaterialTextureJob {
    key: MaterialTextureKey,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    completed: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

static MATERIAL_THREAD: std::sync::OnceLock<crossbeam_channel::Sender<MaterialTextureRequest>> =
    std::sync::OnceLock::new();

struct MaterialTextureRequest {
    key: MaterialTextureKey,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    completed: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

/// Lazily starts the material generator thread. One thread serves both the
/// shell and stage caches; each holds at most one in-flight job.
fn material_worker() -> &'static crossbeam_channel::Sender<MaterialTextureRequest> {
    MATERIAL_THREAD.get_or_init(|| {
        let (tx, rx) = crossbeam_channel::unbounded::<MaterialTextureRequest>();
        std::thread::Builder::new()
            .name("wavora-materials".to_owned())
            .spawn(move || {
                for request in rx {
                    if request.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        continue;
                    }
                    let pixels = generate_material_texture(&request.key);
                    if !request.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        *request
                            .completed
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pixels);
                    }
                }
            })
            .expect("spawn material texture worker");
        tx
    })
}

impl MaterialTextureCache {
    /// Ensures the texture for `key` exists (or is being generated) and
    /// uploads any finished pixels. Generation itself runs on the material
    /// worker thread: a 512×224 field is ~115k pixels of multi-octave fBm,
    /// which used to land in the paint callback as a 30–100 ms hitch
    /// whenever the preset, palette, source geometry, or window aspect
    /// changed. The paint callback now only stages an upload when the
    /// worker is done.
    #[allow(unsafe_code)]
    fn prepare(
        &mut self,
        device_raw: *mut c_void,
        ambient: &AmbientLayer,
        preset: VisualPreset,
        logical_width: f32,
        logical_height: f32,
    ) {
        if !ambient.enabled || ambient.field.kind == LightMaterialKind::None {
            self.clear();
            return;
        }
        let (width, height) = material_texture_dimensions(logical_width, logical_height);
        let mut texture_field = ambient.field.clone();
        // Motion only changes the destination transform and never invalidates
        // the generated pixels.
        texture_field.motion = 0.0;
        let (preset_accent, preset_secondary) = if texture_field.palette == LightPalette::Preset {
            (preset.accent, preset.secondary)
        } else {
            ([0; 3], [0; 3])
        };
        let key = MaterialTextureKey {
            width,
            height,
            field: texture_field,
            anchors: if matches!(ambient.field.kind, LightMaterialKind::Watercolor) {
                ambient.sources.iter().map(MaterialAnchor::from).collect()
            } else {
                Vec::new()
            },
            preset_accent,
            preset_secondary,
        };
        let current = self.device == Some(device_raw) && self.key.as_ref() == Some(&key);
        if !current {
            // Cancel any in-flight generation for the replaced key.
            if let Some(job) = self.generating.take() {
                job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.image = None;
            self.pending_upload = None;
            self.key = Some(key.clone());
            self.device = Some(device_raw);
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let completed = Arc::new(std::sync::Mutex::new(None));
            let job = MaterialTextureJob {
                key: key.clone(),
                cancel: Arc::clone(&cancel),
                completed: Arc::clone(&completed),
            };
            let _ = material_worker().send(MaterialTextureRequest {
                key,
                cancel,
                completed,
            });
            self.generating = Some(job);
            return;
        }
        // Pick up finished pixels from the worker and stage the upload.
        if let Some(job) = self.generating.as_ref() {
            let done = job
                .completed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(pixels) = done {
                self.pending_upload = Some((job.key.clone(), pixels));
                self.generating = None;
            }
        }
        // Upload staged pixels (deferred one paint so the first frame after
        // a settings change still shows the old field rather than a hole).
        if let Some((key, pixels)) = self
            .pending_upload
            .take()
            .filter(|(key, _)| self.key.as_ref() == Some(key) && self.device == Some(device_raw))
        {
            // SAFETY: Iris owns this device. Uploaded Images retain
            // their own device reference, matching the application's
            // artwork cache model.
            let device = unsafe { Device::borrow_raw(device_raw.cast()) };
            if let Ok(image) =
                Image::from_bytes(&device, key.width, key.height, Format::Rgba8Unorm, &pixels)
            {
                self.image = Some(image);
            } else {
                // Drop the cached key so the next paint observes a mismatch
                // and re-requests generation. Swallowing the error with
                // `.ok()` while keeping the key made this cache permanently
                // believe the texture was live — the material field silently
                // vanished until any unrelated setting changed.
                self.key = None;
                self.device = None;
            }
        }
    }

    fn clear(&mut self) {
        if let Some(job) = self.generating.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.image = None;
        self.key = None;
        self.device = None;
        self.pending_upload = None;
    }
}

/// Device-backed renderer state cached by the application's paint closure.
///
/// Iris clears each frame before the paint callback, so the scene is redrawn
/// every frame; what *is* cached is everything expensive that does not
/// change per frame: material field textures (generated on a worker thread)
/// and their device-backed uploads.
#[derive(Default)]
pub struct VisualRenderer {
    stage_material: MaterialTextureCache,
    has_painted: bool,
    last_geometry: Option<(f32, f32)>,
}

impl VisualRenderer {
    /// Drops every device-backed resource (material textures) and cancels
    /// in-flight generation jobs.
    ///
    /// Iris calls the host's stop callback before it destroys the device,
    /// which is the one deterministic point where device-derived resources
    /// can be released in a defined order (see optics ADR-0045). Releasing
    /// here — instead of relying on the paint-closure drop that only happens
    /// after `iris_app_run` has returned and torn the device down — keeps
    /// teardown inside the documented contract; the late `Image` drops would
    /// still be *mechanically* safe today (uploaded images retain their own
    /// device reference), but that is an implementation detail of the flux
    /// refcount, not a promised guarantee.
    pub fn release(&mut self) {
        self.stage_material.clear();
        self.has_painted = false;
        self.last_geometry = None;
    }

    /// Whether the visuals would draw anything different from the frame
    /// already on screen.
    ///
    /// Iris clears each frame before the paint callback, so a host paint
    /// callback can never skip painting entirely; this probe exists for
    /// frame *scheduling* decisions (see [`Self::paint`]) and for tests.
    ///
    /// A frame is worth scheduling exactly when motion is in flight:
    /// playback is running, a preset transition or feature envelope is
    /// settling, the geometry changed, or material regeneration is pending.
    #[must_use]
    pub fn needs_frame(&mut self, state: &SharedVisualState) -> bool {
        let Ok(snapshot) = state.read() else {
            return false;
        };
        let animating = snapshot.needs_animation_frame();
        let geometry = self.last_geometry != Some((snapshot.width, snapshot.height));
        let never_painted = !self.has_painted;
        // A material field regenerating on the worker thread needs frames
        // until its pixels are uploaded, even when the scene itself is
        // static (e.g. tweaking a paused stage's palette).
        let material_pending = self.stage_material.generating.is_some()
            || self.stage_material.pending_upload.is_some();
        animating || geometry || never_painted || material_pending
    }

    /// Marks the next painted frame. Call after `paint` so consecutive
    /// `needs_frame` probes reflect reality.
    pub fn note_painted(&mut self) {
        self.has_painted = true;
    }
    /// Prepares GPU material textures on the UI build thread before `on_record`.
    pub fn prepare(&mut self, device: &Device, state: &SharedVisualState) {
        let snapshot = state
            .read()
            .map_or_else(|_| VisualState::default(), |state| state.clone());
        let preset = SUBJECT_EFFECTS[snapshot.preset % SUBJECT_EFFECTS.len()];
        if let Some(viewport) = snapshot.viewport.filter(|viewport| viewport.is_visible()) {
            self.stage_material.prepare(
                device.as_raw().cast(),
                &snapshot.ambient,
                preset,
                viewport.width,
                viewport.height,
            );
        } else {
            self.stage_material.clear();
        }
    }

    #[allow(unsafe_code)]
    pub fn paint(
        &mut self,
        encoder: &optics_gfx::Encoder,
        scale: f32,
        state: &SharedVisualState,
        artwork: Option<*mut c_void>,
    ) {
        let mut snapshot = state
            .read()
            .map_or_else(|_| VisualState::default(), |state| state.clone());
        snapshot.artwork = artwork.map(|image| image as usize);

        let scale = scale.max(1.0);
        let geometry = (snapshot.width, snapshot.height);
        encoder.save();
        encoder.scale(scale, scale);
        paint_scene_with_materials(encoder, &snapshot, self.stage_material.image.as_ref());
        self.has_painted = true;
        self.last_geometry = Some(geometry);
        encoder.restore();
    }
}

fn smooth_features(visible: &mut AudioFeatures, target: &AudioFeatures, dt: f32) {
    visible.energy = envelope(visible.energy, target.energy, 14.0, 4.0, dt);
    visible.rms = envelope(visible.rms, target.rms, 14.0, 4.0, dt);
    visible.peak = envelope(visible.peak, target.peak, 18.0, 5.0, dt);
    visible.loudness_db = envelope(visible.loudness_db, target.loudness_db, 10.0, 3.0, dt);
    visible.bass = envelope(visible.bass, target.bass, 16.0, 4.0, dt);
    visible.mid = envelope(visible.mid, target.mid, 12.0, 3.5, dt);
    visible.treble = envelope(visible.treble, target.treble, 18.0, 5.0, dt);
    visible.spectral_centroid_hz = envelope(
        visible.spectral_centroid_hz,
        target.spectral_centroid_hz,
        8.0,
        3.0,
        dt,
    );
    visible.dominant_frequency_hz = envelope(
        visible.dominant_frequency_hz,
        target.dominant_frequency_hz,
        10.0,
        4.0,
        dt,
    );
    visible.pitch_hz = envelope(visible.pitch_hz, target.pitch_hz, 9.0, 3.0, dt);
    visible.pitch_confidence = envelope(
        visible.pitch_confidence,
        target.pitch_confidence,
        12.0,
        4.0,
        dt,
    );
    visible.spectral_flux = envelope(visible.spectral_flux, target.spectral_flux, 20.0, 6.0, dt);
    visible.onset = envelope(visible.onset, target.onset, 32.0, 7.0, dt);
    for (visible, target) in visible.spectrum.iter_mut().zip(target.spectrum) {
        *visible = envelope(*visible, target, 18.0, 4.5, dt);
    }
}

fn apply_intensity(features: &mut AudioFeatures, intensity: f32) {
    let scale = |value: &mut f32| *value = (*value * intensity).clamp(0.0, 1.0);
    scale(&mut features.energy);
    scale(&mut features.rms);
    scale(&mut features.peak);
    scale(&mut features.bass);
    scale(&mut features.mid);
    scale(&mut features.treble);
    scale(&mut features.spectral_flux);
    scale(&mut features.onset);
    for band in &mut features.spectrum {
        scale(band);
    }
}

fn envelope(current: f32, target: f32, attack: f32, release: f32, dt: f32) -> f32 {
    let speed = if target > current { attack } else { release };
    let blend = 1.0 - (-speed * dt).exp();
    current + (target - current) * blend
}

fn features_are_settled(features: &AudioFeatures) -> bool {
    const LEVEL_EPSILON: f32 = 0.000_5;
    const FREQUENCY_EPSILON_HZ: f32 = 0.5;
    const LOUDNESS_EPSILON_DB: f32 = 0.05;

    (features.loudness_db + 120.0).abs() < LOUDNESS_EPSILON_DB
        && [
            features.energy,
            features.rms,
            features.peak,
            features.bass,
            features.mid,
            features.treble,
            features.pitch_confidence,
            features.spectral_flux,
            features.onset,
        ]
        .into_iter()
        .all(|value| value.abs() < LEVEL_EPSILON)
        && [
            features.spectral_centroid_hz,
            features.dominant_frequency_hz,
            features.pitch_hz,
        ]
        .into_iter()
        .all(|value| value.abs() < FREQUENCY_EPSILON_HZ)
        && features
            .spectrum
            .iter()
            .all(|value| value.abs() < LEVEL_EPSILON)
}

#[cfg(test)]
fn paint_scene(canvas: &dyn PaintTarget, state: &VisualState) {
    paint_scene_with_materials(canvas, state, None);
}

fn paint_scene_with_materials(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    stage_material: Option<&Image>,
) {
    let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
    // The shell is always the static night gradient — including behind the
    // stage itself, where it only shows through the reveal animation's
    // growth. The full show (starfield, subject, light field) renders
    // exclusively inside the stage viewport, never across the window.
    draw_app_backdrop_with_material(canvas, state, preset, None);
    if let Some(viewport) = state.viewport.filter(|viewport| viewport.is_visible()) {
        let mut local = state.clone();
        local.width = viewport.width;
        local.height = viewport.height;
        local.viewport = None;
        canvas.save();
        canvas.clip_rect(viewport.x, viewport.y, viewport.width, viewport.height);
        canvas.translate(viewport.x, viewport.y);
        draw_stage_with_material(canvas, &local, preset, stage_material);
        canvas.restore();
    }
}

#[cfg(test)]
fn draw_stage(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    draw_stage_with_material(canvas, state, preset, None);
}

fn draw_stage_with_material(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    material: Option<&Image>,
) {
    draw_backdrop_with_material(canvas, state, preset, material);
    if state.subject_enabled {
        preset.draw(canvas, state);
    }
    draw_transition(canvas, state, preset);
}

#[cfg(test)]
fn draw_app_backdrop(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    draw_app_backdrop_with_material(canvas, state, preset, None);
}

fn draw_app_backdrop_with_material(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    _preset: VisualPreset,
    _material: Option<&Image>,
) {
    // The shell behind every non-stage page: one static night gradient and
    // nothing else. Effects — starfield, subjects, light fields — are the
    // Visual Stage's show, not the app chrome's; a static shell also lets
    // the host declare fully-idle frames and drop to its quiescent cadence.
    draw_night_gradient(canvas, state.width, state.height);
}

/// The shared night gradient: deep enough that stage light reads as glow
/// from darkness, while the resting app stays a quiet dark room.
fn draw_night_gradient(canvas: &dyn PaintTarget, width: f32, height: f32) {
    if width < 1.0 || height < 1.0 {
        return;
    }
    canvas.fill_rect_linear_gradient(
        (0.0, 0.0, width, height),
        (0.0, 0.0),
        (width, height),
        &[
            GradientStop::new(0.0, rgba(4, 6, 10, 255)),
            GradientStop::new(0.52, rgba(6, 9, 15, 255)),
            GradientStop::new(1.0, rgba(2, 4, 6, 255)),
        ],
    );
}

#[cfg(test)]
fn draw_backdrop(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    draw_backdrop_with_material(canvas, state, preset, None);
}

fn draw_backdrop_with_material(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    material: Option<&Image>,
) {
    // The stage's own backdrop: the full show — night gradient, drifting
    // starfield, ambient material, light lobes — lives only inside the
    // Visual Stage viewport.
    draw_night_gradient(canvas, state.width, state.height);
    draw_drifting_stars(canvas, state, preset);
    if let Some(material) = material {
        draw_material_field(canvas, state, material);
    }
    draw_ambient(canvas, state, preset);
}

#[derive(Clone, Copy)]
struct StarSeed {
    heading: f32,
    rate: f32,
    origin_x: f32,
    band: f32,
}

#[allow(clippy::cast_possible_truncation)]
static STAR_SEEDS: LazyLock<[StarSeed; 260]> = LazyLock::new(|| {
    let mut seeds = [StarSeed {
        heading: 0.0,
        rate: 0.0,
        origin_x: 0.0,
        band: 0.0,
    }; 260];
    for (i, seed) in seeds.iter_mut().enumerate() {
        let star_index = i as u32;
        seed.heading = hash01(star_index.wrapping_mul(31).wrapping_add(7));
        seed.rate = hash01(star_index.wrapping_mul(73).wrapping_add(11));
        seed.origin_x = hash01(star_index.wrapping_mul(97).wrapping_add(29));
        seed.band = hash01(star_index.wrapping_mul(41).wrapping_add(53));
    }
    seeds
});

/// The always-on star layer of the default backdrop.
///
/// The default look is a clean night sky: stars only, no subject effect, no
/// light lobes. Each star swims — it drifts along a slow per-star heading,
/// bobs on a secondary sine, and shimmers in brightness with its own phase —
/// so the backdrop reads alive even while paused. Everything is derived from
/// `elapsed` + per-index hashes, so the field is deterministic and
/// seek-safe: no per-star allocation, no accumulated error across resizes.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn draw_drifting_stars(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let (width, height) = (state.width, state.height);
    if width < 2.0 || height < 2.0 {
        return;
    }
    // Density tracks area so a compact stage doesn't smear into a wall of
    // dots while a maximised window still reads as a proper sky.
    let area = width * height;
    let star_count = ((area / 12_000.0).round() as u32).clamp(24, 260);
    // A sixth of the sky reacts to bass so it breathes with the music; the
    // rest stays pure ambience.
    let reactive_from = star_count.saturating_sub(star_count / 6);
    let clock = state.elapsed;
    for (star_index, seed) in STAR_SEEDS[..star_count as usize].iter().enumerate() {
        let star_index = star_index as u32;
        let heading_seed = seed.heading;
        let rate_seed = seed.rate;
        let origin_x_seed = seed.origin_x;
        let band_seed = seed.band;
        // Layered parallax: three depth bands move at different speeds and
        // sizes; nearer stars are brighter and larger.
        let depth_band = star_index % 3;
        let drift_speed = match depth_band {
            0 => 1.6,
            1 => 3.1,
            _ => 5.2,
        };
        let core_radius = match depth_band {
            0 => 0.7,
            1 => 1.05,
            _ => 1.45,
        };
        let floor_alpha = match depth_band {
            0 => 26.0,
            1 => 42.0,
            _ => 62.0,
        };
        // Each star follows its own slow heading; the wrap keeps coverage
        // uniform as stars leave one edge and re-enter the other.
        let heading = heading_seed * std::f32::consts::TAU;
        let travel = clock * drift_speed * (0.35 + rate_seed * 0.65);
        let drift_x = (origin_x_seed * width + heading.cos() * travel + width) % width;
        let drift_y = (band_seed * height + heading.sin() * travel + height) % height;
        // Secondary bob so paths are gentle curves, not straight lines.
        let bob_phase = clock * (0.22 + heading_seed * 0.2) + rate_seed * std::f32::consts::TAU;
        let x = drift_x + bob_phase.cos() * 6.0;
        let y = drift_y + bob_phase.sin() * 9.0;
        // Twinkle: each star breathes on its own phase and rate.
        let twinkle = (clock
            .mul_add(
                0.55 + rate_seed * 0.9,
                origin_x_seed * std::f32::consts::TAU,
            )
            .sin()
            * 0.5
            + 0.5)
            .powf(1.6);
        // Bass-reactive stars swell on transients, sampled at their own
        // spectrum position so the response is not uniform.
        let reactive = star_index >= reactive_from;
        let band = spectrum_at(&state.features.spectrum, band_seed);
        let swell = if reactive {
            band * 0.9 + state.features.onset * 0.35
        } else {
            0.0
        };
        let alpha = (floor_alpha * (0.35 + twinkle * 0.65) + swell * 70.0).min(150.0);
        let radius = core_radius + twinkle * 0.7 + swell * 1.4;
        // Slightly cool white; a reactive minority lean toward the accent so
        // playback is legible in the sky itself.
        let (red, green, blue) = if reactive && state.subject_enabled {
            (
                preset.accent[0].min(235),
                preset.accent[1].min(235),
                preset.accent[2].min(235),
            )
        } else {
            (205, 220, 232)
        };
        dot(
            canvas,
            x,
            y,
            radius,
            rgba(red, green, blue, alpha_u8(alpha)),
        );
    }
}

fn draw_material_field(canvas: &dyn PaintTarget, state: &VisualState, material: &Image) {
    let field = &state.ambient.field;
    let margin = MATERIAL_OVERSCAN;
    let phase = f32::from(u16::try_from(field.seed & 0xffff).unwrap_or_default())
        / f32::from(u16::MAX)
        * std::f32::consts::TAU;
    let speed = match field.kind {
        LightMaterialKind::Watercolor => 0.025,
        LightMaterialKind::Caustics => 0.070,
        LightMaterialKind::Aurora => 0.042,
        LightMaterialKind::Nebula => 0.018,
        LightMaterialKind::None => 0.0,
    };
    let travel = field.motion * margin * 0.34;
    let angle = state.elapsed.mul_add(speed, phase);
    let offset_x = angle.cos() * state.width * travel;
    let offset_y = angle.sin() * state.height * travel;
    canvas.draw_image(
        material,
        -state.width * margin + offset_x,
        -state.height * margin + offset_y,
        state.width * (1.0 + margin * 2.0),
        state.height * (1.0 + margin * 2.0),
    );
}

fn draw_ambient(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    if !state.ambient.enabled {
        return;
    }

    for source in &state.ambient.sources {
        draw_light_source(canvas, state, preset, source);
    }
    // Vignette: a soft darkening toward the corners gives the scene depth —
    // light sources read as luminous points in a dark room rather than
    // smears on a flat panel, which is most of what "ambience" is. The
    // centre stays untouched; edges settle by ~52% of their remaining
    // brightness, before the UI scrims composite on top.
    let (width, height) = (state.width, state.height);
    let radius = width.hypot(height) * 0.62;
    canvas.fill_rect_radial_gradient(
        (0.0, 0.0, width, height),
        (width * 0.5, height * 0.46),
        radius,
        &[
            GradientStop::new(0.0, rgba(0, 0, 0, 0)),
            GradientStop::new(0.55, rgba(0, 0, 0, 0)),
            GradientStop::new(1.0, rgba(0, 0, 0, 132)),
        ],
    );
}

fn draw_light_source(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    preset: VisualPreset,
    source: &LightSource,
) {
    let (width, height) = (state.width, state.height);
    let phase = source.phase * std::f32::consts::TAU;
    let drift_angle = state.elapsed.mul_add(0.07 + source.phase * 0.09, phase);
    let drift_radius = width.min(height) * source.drift;
    let center = (
        width.mul_add(source.x, drift_angle.cos() * drift_radius),
        height.mul_add(source.y, drift_angle.sin() * drift_radius),
    );
    let audio_drive = light_audio_drive(&state.features, source.audio_response);
    let radius = light_source_radius(width, height, source.radius)
        * audio_drive.mul_add(source.audio_scale, 1.0);
    if radius <= f32::EPSILON {
        return;
    }

    let (primary, secondary) = match source.palette {
        LightPalette::Preset => (preset.accent, preset.secondary),
        LightPalette::Custom => custom_light_palette(source.hue, source.saturation),
    };
    let strength =
        source.intensity * state.tuning.glow * audio_drive.mul_add(source.audio_intensity, 1.0);
    let rotation = source.rotation * std::f32::consts::TAU;
    let axis = (rotation.cos(), rotation.sin());
    let axis_span = radius * (source.aspect - 1.0);

    match source.shape {
        LightSourceShape::Circle => draw_light_lobe(
            canvas,
            (width, height),
            center,
            radius,
            strength,
            primary,
            secondary,
            source.falloff,
        ),
        LightSourceShape::Oval if axis_span <= radius * 0.01 => draw_light_lobe(
            canvas,
            (width, height),
            center,
            radius,
            strength,
            primary,
            secondary,
            source.falloff,
        ),
        LightSourceShape::Oval => {
            // Five overlapping soft radial lobes approximate an anisotropic
            // area light with ~44% less fragment overdraw than the older
            // nine-lobe chain while keeping a smooth continuous wash.
            for index in 0_u16..5 {
                let unit = f32::from(index) / 4.0;
                let position = unit.mul_add(1.84, -0.92);
                let cross_section = (1.0 - position * position).max(0.0).sqrt();
                let lobe_center = (
                    center.0 + axis.0 * axis_span * position,
                    center.1 + axis.1 * axis_span * position,
                );
                draw_light_lobe(
                    canvas,
                    (width, height),
                    lobe_center,
                    radius * cross_section.max(0.22),
                    strength * 0.72,
                    primary,
                    secondary,
                    source.falloff,
                );
            }
        }
        LightSourceShape::Beam => {
            // A five-lobe capsule profile keeps directional light soft at both
            // ends with ~44% less fragment overdraw.
            for index in 0_u16..5 {
                let position = (f32::from(index) / 4.0).mul_add(2.0, -1.0);
                let lobe_center = (
                    center.0 + axis.0 * axis_span * position,
                    center.1 + axis.1 * axis_span * position,
                );
                draw_light_lobe(
                    canvas,
                    (width, height),
                    lobe_center,
                    radius,
                    strength * 0.62,
                    primary,
                    secondary,
                    source.falloff,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_light_lobe(
    canvas: &dyn PaintTarget,
    viewport: (f32, f32),
    center: (f32, f32),
    radius: f32,
    strength: f32,
    primary: [u8; 3],
    secondary: [u8; 3],
    falloff: LightFalloff,
) {
    let left = (center.0 - radius).max(0.0);
    let top = (center.1 - radius).max(0.0);
    let right = (center.0 + radius).min(viewport.0);
    let bottom = (center.1 + radius).min(viewport.1);
    if radius <= f32::EPSILON || strength <= f32::EPSILON || right <= left || bottom <= top {
        return;
    }

    // Falloff profiles. Peak alphas target a *visible* glow after the UI
    // scrims (content panels overlay the backdrop at 76–96/255): Diffuse
    // peaks near a quarter coverage, Focused near two fifths, and Halo
    // rings at roughly a fifth. The former 84/44/… set was tuned to
    // compensate for scrims on every page — but the stage viewport and
    // unmasked regions carry no scrim at all, so there the compensation
    // read as a washed-out backlit panel instead of glow from darkness.
    // The peaks were lowered ~30% in step with the darker base gradient,
    // keeping the glow-to-floor ratio; the glow slider (0.25–1.50) still
    // offers brightening headroom above this baseline.
    // Stops are compressed to reach zero at 0.72 of the radius (formerly
    // 1.0): a falloff that trails to the bounding edge leaves a faint
    // smear across the whole disc, which widens the *effective* footprint
    // well beyond the visible core. Dying out at ~0.72 keeps the curve
    // shape while the tail contributes real darkness again.
    // Only the selected profile's stops are built: a lobe chain issues up
    // to 9 of these per light source, and each array is dead weight for
    // the other two falloffs.
    let diffuse = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(58.0 * strength))),
            GradientStop::new(0.27, color(secondary, alpha_u8(31.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let focused = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(92.0 * strength))),
            GradientStop::new(0.17, color(primary, alpha_u8(64.0 * strength))),
            GradientStop::new(0.42, color(secondary, alpha_u8(24.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let halo = || {
        [
            GradientStop::new(0.0, color(primary, alpha_u8(8.0 * strength))),
            GradientStop::new(0.16, color(secondary, alpha_u8(22.0 * strength))),
            GradientStop::new(0.33, color(primary, alpha_u8(67.0 * strength))),
            GradientStop::new(0.52, color(secondary, alpha_u8(21.0 * strength))),
            GradientStop::new(0.72, color(primary, 0)),
        ]
    };
    let stops: &[GradientStop] = match falloff {
        LightFalloff::Diffuse => &diffuse(),
        LightFalloff::Focused => &focused(),
        LightFalloff::Halo => &halo(),
    };
    canvas.fill_rect_radial_gradient(
        (left, top, right - left, bottom - top),
        center,
        radius,
        stops,
    );
}

fn light_source_radius(width: f32, height: f32, source_radius: f32) -> f32 {
    width.min(height * 1.7) * source_radius
}

fn light_audio_drive(features: &AudioFeatures, response: LightAudioResponse) -> f32 {
    let value = match response {
        LightAudioResponse::None => 0.0,
        LightAudioResponse::Energy => features.energy,
        LightAudioResponse::Bass => features.bass,
        LightAudioResponse::Mid => features.mid,
        LightAudioResponse::Treble => features.treble,
        LightAudioResponse::Onset => features.onset,
    };
    finite_or(value, 0.0).clamp(0.0, 1.0)
}

fn custom_light_palette(hue: f32, saturation: f32) -> ([u8; 3], [u8; 3]) {
    (
        hsl_to_rgb(hue, saturation, 0.68),
        hsl_to_rgb((hue + 0.08).rem_euclid(1.0), saturation * 0.82, 0.52),
    )
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    let hue = finite_or(hue, 0.0).rem_euclid(1.0);
    let saturation = finite_or(saturation, 0.0).clamp(0.0, 1.0);
    let lightness = finite_or(lightness, 0.0).clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue * 6.0;
    let secondary = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (red, green, blue) = match sector.floor() as u8 {
        0 => (chroma, secondary, 0.0),
        1 => (secondary, chroma, 0.0),
        2 => (0.0, chroma, secondary),
        3 => (0.0, secondary, chroma),
        4 => (secondary, 0.0, chroma),
        _ => (chroma, 0.0, secondary),
    };
    let match_value = lightness - chroma * 0.5;
    [red, green, blue]
        .map(|channel| ((channel + match_value) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn draw_particle_veil(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let width = state.width;
    let height = state.height;
    let center_x = width * 0.50;
    let center_y = height * 0.47;
    let field_w = width * 0.82;
    let field_h = height * 0.56;
    let cols = 34_u16;
    let rows = 22_u16;
    let pitch = (state.features.pitch_hz / 880.0).clamp(0.0, 1.0);
    let centroid = (state.features.spectral_centroid_hz / 8_000.0).clamp(0.0, 1.0);
    let depth = state.tuning.depth;
    let yaw = -0.24 + (state.elapsed * 0.13).sin() * 0.07 + centroid * 0.15;
    let yaw_cos = yaw.cos();
    let yaw_sin = yaw.sin();

    // A quiet depth field makes the folded surface read as a volume rather
    // than a flat equalizer without stealing attention from the UI.
    for index in 0_u32..150 {
        let orbit = hash01(index * 53 + 7);
        let phase = hash01(index * 89 + 19) * std::f32::consts::TAU
            + state.elapsed * (0.025 + orbit * 0.045);
        let radius_x = width * (0.16 + orbit * 0.37);
        let radius_y = height * (0.13 + hash01(index * 31) * 0.27);
        let x = center_x + phase.cos() * radius_x;
        let y = center_y + phase.sin() * radius_y;
        let shimmer = (state.elapsed * 0.8 + hash01(index) * 11.0).sin() * 0.5 + 0.5;
        dot(
            canvas,
            x,
            y,
            0.55 + shimmer * 1.15,
            color(
                if index % 4 == 0 {
                    preset.secondary
                } else {
                    preset.accent
                },
                alpha_u8(22.0 + shimmer * 60.0),
            ),
        );
    }

    for row in 0..rows {
        let v = f32::from(row) / f32::from(rows - 1);
        for col in 0..cols {
            let u = f32::from(col) / f32::from(cols - 1);
            let band = spectrum_at(&state.features.spectrum, u);
            let phase = state.elapsed * (0.42 + pitch * 0.82) + u * 8.6 + v * 4.8;
            let edge = (v * std::f32::consts::PI).sin().max(0.0).powf(0.58);
            let fold = phase.sin() * (0.16 + state.features.mid * 0.58) * edge
                + ((u + v) * 11.0 - state.elapsed * 0.34).cos()
                    * (0.05 + state.features.bass * 0.22);
            let local_x = (u - 0.5) * field_w;
            let local_y = (v - 0.5) * field_h
                + (u * std::f32::consts::TAU).cos() * state.features.bass * height * 0.035;
            let local_z = fold * field_w * 0.24 * depth;
            let rotated_x = local_x * yaw_cos + local_z * yaw_sin;
            let rotated_z = -local_x * yaw_sin + local_z * yaw_cos;
            let perspective = (1.0 / (1.0 - rotated_z / (field_w * 2.2))).clamp(0.76, 1.28);
            let x = center_x + rotated_x * perspective;
            let y = center_y + (local_y + rotated_z * 0.13) * perspective;
            let shimmer =
                (state.elapsed * 1.2 + hash01(u32::from(row) * 97 + u32::from(col))).sin() * 0.5
                    + 0.5;
            let size =
                (0.72 + band * 2.9 + state.features.onset * 1.45 + shimmer * 0.62) * perspective;
            let tint = if fold + centroid * 0.18 > 0.08 {
                preset.accent
            } else {
                preset.secondary
            };
            let alpha =
                alpha_u8(38.0 + band * 165.0 + shimmer * 48.0 + perspective.max(1.0) * 14.0);
            dot(canvas, x, y, size, color(tint, alpha));
        }
    }

    // Three translucent frequency ribbons tie the particle sculpture to the
    // live spectrum and echo the flowing visual language of the player shell.
    for layer in 0_u16..3 {
        let drive = [
            state.features.bass,
            state.features.mid,
            state.features.treble,
        ][usize::from(layer)];
        for index in 0_u16..96 {
            let u = f32::from(index) / 95.0;
            let band = spectrum_at(
                &state.features.spectrum,
                (u + f32::from(layer) * 0.17).fract(),
            );
            let x = width * (0.08 + u * 0.84);
            let baseline = height * (0.78 + f32::from(layer) * 0.035);
            let y = baseline
                + (u * (8.0 + f32::from(layer) * 2.1)
                    + state.elapsed * (0.36 + f32::from(layer) * 0.11))
                    .sin()
                    * (3.0 + drive * 12.0 + band * 6.0);
            dot(
                canvas,
                x,
                y,
                0.65 + band * 1.35,
                color(
                    if layer == 1 {
                        preset.secondary
                    } else {
                        preset.accent
                    },
                    alpha_u8(26.0 + band * 96.0 + drive * 40.0),
                ),
            );
        }
    }
}

fn draw_pulse_tunnel(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center_x = state.width * 0.55;
    let center_y = state.height * 0.44;
    let max_radius = state.width.min(state.height) * 0.47;
    let speed = 0.14 + state.features.energy * 0.18 + state.features.bass * 0.22;
    let twist = (state.features.spectral_centroid_hz / 16_000.0).clamp(0.0, 1.0);
    for index in 0_u16..16 {
        let depth = (f32::from(index) / 16.0 + state.elapsed * speed).fract();
        let eased = depth * depth;
        let radius = 10.0 + eased * max_radius * (1.0 - state.features.bass * 0.08);
        let alpha = alpha_u8((1.0 - depth) * 28.0 + depth * 86.0 + state.features.onset * 90.0);
        canvas.save();
        canvas.translate(center_x, center_y);
        canvas.rotate(state.elapsed * 0.05 + depth * twist * 0.22);
        canvas.scale(1.0, 0.58 + depth * 0.10);
        canvas.stroke_rrect(
            -radius,
            -radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            color(
                if index % 3 == 0 {
                    preset.secondary
                } else {
                    preset.accent
                },
                alpha,
            ),
            0.7 + depth * 2.2 + state.features.onset * 1.6,
        );
        canvas.restore();
    }
    for index in 0_u32..120 {
        let phase = hash01(index * 29) * std::f32::consts::TAU;
        let depth = (hash01(index * 71 + 3) + state.elapsed * speed * 0.8).fract();
        let radius = depth * depth * max_radius;
        let x = center_x + phase.cos() * radius;
        let y = center_y + phase.sin() * radius * 0.62;
        let size = 0.7 + depth * 2.6 + state.features.bass * 1.8;
        dot(
            canvas,
            x,
            y,
            size,
            color(preset.accent, alpha_u8(18.0 + depth * 95.0)),
        );
    }
}

/// Clamps a radial gradient's draw quad to `center ± radius` intersected with
/// the viewport, eliminating full-screen fragment shader overdraw for localized
/// halos whose outer stop is transparent.
fn fill_bounded_radial_gradient(
    canvas: &dyn PaintTarget,
    viewport: (f32, f32),
    center: (f32, f32),
    radius: f32,
    stops: &[GradientStop],
) {
    if radius <= f32::EPSILON {
        return;
    }
    let left = (center.0 - radius).max(0.0);
    let top = (center.1 - radius).max(0.0);
    let right = (center.0 + radius).min(viewport.0);
    let bottom = (center.1 + radius).min(viewport.1);
    if right <= left || bottom <= top {
        return;
    }
    canvas.fill_rect_radial_gradient(
        (left, top, right - left, bottom - top),
        center,
        radius,
        stops,
    );
}

fn draw_orbital_core(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center_x = state.width * 0.56;
    let center_y = state.height * 0.43;
    let base = state.width.min(state.height) * (0.095 + state.features.bass * 0.018);
    let pitch_drive = (state.features.dominant_frequency_hz / 4_000.0).clamp(0.0, 1.0);
    canvas.fill_rect_radial_gradient(
        (0.0, 0.0, state.width, state.height),
        (center_x, center_y),
        base * 2.8,
        &[
            GradientStop::new(0.0, rgba(230, 247, 255, 210)),
            GradientStop::new(0.16, color(preset.accent, 190)),
            GradientStop::new(0.48, color(preset.secondary, 64)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );
    circle(canvas, center_x, center_y, base, rgba(8, 14, 24, 235));
    ring(
        canvas,
        center_x,
        center_y,
        base * 1.04,
        color(preset.accent, 150),
        1.4,
    );

    for orbit in 0_u16..3 {
        let radius = base * (1.75 + f32::from(orbit) * 0.75);
        let rotation = -0.48 + f32::from(orbit) * 0.52 + state.elapsed * 0.025;
        canvas.save();
        canvas.translate(center_x, center_y);
        canvas.rotate(rotation);
        canvas.scale(1.0, 0.33 + f32::from(orbit) * 0.055);
        canvas.stroke_rrect(
            -radius,
            -radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            color(
                if orbit == 1 {
                    preset.secondary
                } else {
                    preset.accent
                },
                58,
            ),
            1.0,
        );
        canvas.restore();

        let count = 24_u16 + orbit * 8;
        for index in 0..count {
            let angle = f32::from(index) / f32::from(count) * std::f32::consts::TAU
                + state.elapsed * (0.16 + pitch_drive * 0.65) * (1.0 + f32::from(orbit) * 0.22);
            let local_x = angle.cos() * radius;
            let local_y = angle.sin() * radius * (0.33 + f32::from(orbit) * 0.055);
            let cos_r = rotation.cos();
            let sin_r = rotation.sin();
            let x = center_x + local_x * cos_r - local_y * sin_r;
            let y = center_y + local_x * sin_r + local_y * cos_r;
            let band = state.features.spectrum
                [(usize::from(index) + usize::from(orbit) * 7) % SPECTRUM_BANDS];
            let size = 0.8 + band * 3.0 + state.features.treble * 1.4;
            dot(
                canvas,
                x,
                y,
                size,
                color(preset.accent, alpha_u8(32.0 + band * 142.0)),
            );
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn draw_spectral_void(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center_x = state.width * 0.54;
    let center_y = state.height * 0.43;
    let base = state.width.min(state.height) * (0.085 + state.features.peak * 0.018);
    let halo = base * (2.4 + state.features.onset * 0.9);
    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (center_x, center_y),
        halo,
        &[
            GradientStop::new(0.0, color(preset.accent, 0)),
            GradientStop::new(0.38, color(preset.accent, 48)),
            GradientStop::new(0.68, color(preset.secondary, 128)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );
    for (index, band) in state.features.spectrum.iter().copied().enumerate() {
        let angle =
            index as f32 / SPECTRUM_BANDS as f32 * std::f32::consts::TAU + state.elapsed * 0.035;
        let inner = base * 1.18;
        let length = 4.0 + band * base * 1.35 + state.features.onset * 8.0;
        canvas.save();
        canvas.translate(center_x, center_y);
        canvas.rotate(angle);
        canvas.fill_rrect(
            inner,
            -0.8,
            length,
            1.6,
            0.8,
            color(
                if index % 4 == 0 {
                    preset.secondary
                } else {
                    preset.accent
                },
                alpha_u8(36.0 + band * 160.0),
            ),
        );
        canvas.restore();
    }
    circle(canvas, center_x, center_y, base, rgba(0, 1, 4, 250));
    ring(
        canvas,
        center_x,
        center_y,
        base * (1.02 + state.features.onset * 0.05),
        color(
            preset.secondary,
            alpha_u8(90.0 + state.features.onset * 140.0),
        ),
        1.2 + state.features.onset * 3.0,
    );
    for index in 0_u32..150 {
        let x = hash01(index * 47 + 5) * state.width;
        let y = hash01(index * 83 + 17) * state.height;
        let dx = x - center_x;
        let dy = y - center_y;
        if dx * dx + dy * dy < halo * halo * 0.58 {
            continue;
        }
        let shimmer = (state.elapsed * 0.7 + hash01(index) * 9.0).sin() * 0.5 + 0.5;
        dot(
            canvas,
            x,
            y,
            0.7 + shimmer * 1.4,
            rgba(215, 225, 246, alpha_u8(26.0 + shimmer * 74.0)),
        );
    }
}

#[allow(clippy::cast_precision_loss)]
fn draw_vinyl_halo(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center_x = state.width * 0.56;
    let center_y = state.height * 0.44;
    let radius = state.width.min(state.height) * (0.19 + state.features.bass * 0.012);
    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (center_x, center_y),
        radius * 1.5,
        &[
            GradientStop::new(0.0, color(preset.accent, 88)),
            GradientStop::new(0.68, color(preset.secondary, 52)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );
    circle(canvas, center_x, center_y, radius, rgba(7, 8, 11, 245));
    for groove in 0_u16..12 {
        let groove_radius = radius * (0.25 + f32::from(groove) * 0.061);
        ring(
            canvas,
            center_x,
            center_y,
            groove_radius,
            rgba(222, 226, 230, if groove % 3 == 0 { 34 } else { 16 }),
            if groove % 4 == 0 { 1.0 } else { 0.55 },
        );
    }
    let spin = state.elapsed * (0.38 + state.features.bass * 0.16);
    for (index, band) in state.features.spectrum.iter().copied().enumerate() {
        let angle = index as f32 / SPECTRUM_BANDS as f32 * std::f32::consts::TAU + spin;
        let length = 2.0 + band * radius * 0.20;
        canvas.save();
        canvas.translate(center_x, center_y);
        canvas.rotate(angle);
        canvas.fill_rrect(
            radius * 0.82,
            -1.0,
            length,
            2.0,
            1.0,
            color(
                if index % 2 == 0 {
                    preset.accent
                } else {
                    preset.secondary
                },
                alpha_u8(38.0 + band * 150.0),
            ),
        );
        canvas.restore();
    }
    circle(
        canvas,
        center_x,
        center_y,
        radius * 0.235,
        color(preset.accent, 210),
    );
    circle(
        canvas,
        center_x,
        center_y,
        radius * 0.072,
        rgba(8, 9, 12, 255),
    );
    ring(
        canvas,
        center_x,
        center_y,
        radius,
        color(preset.accent, 100),
        1.2,
    );
}

fn draw_star_river(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    for index in 0_u32..220 {
        let drift = state.elapsed * (2.0 + state.features.energy * 5.0);
        let x = (hash01(index * 31) * state.width + drift * (0.08 + hash01(index + 9) * 0.4))
            % state.width;
        let y = hash01(index * 73 + 11) * state.height;
        let shimmer =
            (state.elapsed * (0.35 + hash01(index + 5)) + hash01(index) * 7.0).sin() * 0.5 + 0.5;
        dot(
            canvas,
            x,
            y,
            0.7 + shimmer * 1.8,
            rgba(220, 237, 240, alpha_u8(15.0 + shimmer * 72.0)),
        );
    }

    let start_x = state.width * 0.12;
    let span = state.width * 0.82;
    let baseline = state.height * 0.48;
    let drives = [
        state.features.bass,
        state.features.mid,
        state.features.treble,
    ];
    for layer in 0_u16..3 {
        let drive = drives[usize::from(layer)];
        let tint = if layer == 1 {
            preset.secondary
        } else {
            preset.accent
        };
        for index in 0_u16..150 {
            let u = f32::from(index) / 149.0;
            let band = spectrum_at(
                &state.features.spectrum,
                (u + f32::from(layer) * 0.13).fract(),
            );
            let envelope = (u * std::f32::consts::PI).sin().max(0.0).powf(0.65);
            let wave = (u * (9.0 + f32::from(layer) * 3.0)
                + state.elapsed * (0.55 + f32::from(layer) * 0.18))
                .sin();
            let y = baseline
                + (f32::from(layer) - 1.0) * 34.0
                + wave * envelope * (12.0 + drive * 54.0 + band * 20.0);
            let x = start_x + u * span;
            let size = 0.9 + band * 2.4 + drive * 1.2;
            dot(
                canvas,
                x,
                y,
                size,
                color(tint, alpha_u8(40.0 + band * 140.0 + drive * 70.0)),
            );
        }
    }
}

/// Draws a reusable sampled spectrum ribbon. Effects can vary geometry,
/// phase, palette, and density without duplicating the audio sampling rules.
#[allow(clippy::too_many_arguments)]
fn draw_spectrum_ribbon(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    tint: [u8; 3],
    baseline: f32,
    amplitude: f32,
    frequency: f32,
    phase: f32,
    thickness: f32,
    alpha: f32,
) {
    for index in 0_u16..128 {
        let u = f32::from(index) / 127.0;
        let band = spectrum_at(&state.features.spectrum, (u + phase * 0.07).fract());
        let envelope = (u * std::f32::consts::PI).sin().max(0.0).powf(0.52);
        let wave = (u * frequency + phase + state.elapsed * 0.46).sin();
        let harmonic = (u * frequency * 0.47 - phase * 1.7 + state.elapsed * 0.21).cos();
        let x = state.width * (0.08 + u * 0.84);
        let y = baseline + envelope * amplitude * (wave * 0.72 + harmonic * 0.28) * (0.45 + band);
        dot(
            canvas,
            x,
            y,
            thickness * (0.72 + band * 1.25),
            color(tint, alpha_u8(alpha * (0.62 + band * 1.15))),
        );
    }
}

fn draw_prism_ribbons(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center = (state.width * 0.52, state.height * 0.47);
    canvas.fill_rect_radial_gradient(
        (0.0, 0.0, state.width, state.height),
        center,
        state.width.min(state.height) * 0.72,
        &[
            GradientStop::new(0.0, color(preset.accent, 62)),
            GradientStop::new(0.48, color(preset.secondary, 30)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );

    let spread = state.height * (0.045 + state.tuning.depth * 0.018);
    for layer in 0_u16..7 {
        let unit = f32::from(layer) / 6.0;
        let tint = mix_rgb(preset.accent, preset.secondary, unit);
        let drive = spectrum_at(&state.features.spectrum, unit);
        draw_spectrum_ribbon(
            canvas,
            state,
            tint,
            center.1 + (f32::from(layer) - 3.0) * spread,
            state.height * (0.045 + drive * 0.085),
            11.0 + f32::from(layer) * 1.7,
            f32::from(layer) * 0.82,
            0.85 + unit * 0.65,
            88.0 + drive * 118.0,
        );
    }

    for index in 0_u32..90 {
        let depth = hash01(index * 59 + 7);
        let x = hash01(index * 31 + 13) * state.width;
        let travel = (state.elapsed * (0.8 + depth * 2.4)).rem_euclid(state.height * 0.34);
        let y = (hash01(index * 83) * state.height + travel).rem_euclid(state.height);
        dot(
            canvas,
            x,
            y,
            0.55 + depth * 1.35,
            color(
                if index % 2 == 0 {
                    preset.accent
                } else {
                    preset.secondary
                },
                alpha_u8(12.0 + depth * 36.0),
            ),
        );
    }
}

#[allow(clippy::cast_precision_loss)]
fn draw_luminous_bloom(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let center_x = state.width * 0.54;
    let center_y = state.height * 0.45;
    let base = state.width.min(state.height) * (0.075 + state.features.bass * 0.022);
    let bloom_radius = base * (3.4 + state.tuning.depth * 0.9);
    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (center_x, center_y),
        bloom_radius * 1.34,
        &[
            GradientStop::new(0.0, color(preset.accent, 96)),
            GradientStop::new(0.32, color(preset.secondary, 44)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );

    for petal in 0_u16..18 {
        let unit = f32::from(petal) / 18.0;
        let band = spectrum_at(&state.features.spectrum, unit);
        let angle = unit * std::f32::consts::TAU
            + state.elapsed * (0.075 + state.features.pitch_confidence * 0.09)
            + (state.elapsed * 0.19 + unit * 8.0).sin() * 0.035;
        let petal_length = bloom_radius * (0.58 + band * 0.56 + state.features.onset * 0.12);
        let tint = mix_rgb(preset.accent, preset.secondary, (unit * 2.0).fract());
        for sample in 0_u16..20 {
            let radial = f32::from(sample) / 19.0;
            let curl = (radial * std::f32::consts::PI).sin() * (0.06 + state.features.mid * 0.10);
            let sample_angle = angle + curl * if petal % 2 == 0 { 1.0 } else { -1.0 };
            let radius = base * 0.72 + petal_length * radial.powf(0.78);
            let x = center_x + sample_angle.cos() * radius;
            let y = center_y + sample_angle.sin() * radius * 0.72;
            let taper = (radial * std::f32::consts::PI).sin().max(0.0).powf(0.55);
            dot(
                canvas,
                x,
                y,
                0.7 + taper * (1.4 + band * 2.2),
                color(tint, alpha_u8(18.0 + taper * (54.0 + band * 104.0))),
            );
        }
    }

    circle(canvas, center_x, center_y, base, rgba(4, 5, 10, 236));
    ring(
        canvas,
        center_x,
        center_y,
        base * (1.02 + state.features.onset * 0.08),
        color(
            preset.accent,
            alpha_u8(110.0 + state.features.onset * 116.0),
        ),
        1.2 + state.features.onset * 2.8,
    );
    circle(
        canvas,
        center_x,
        center_y,
        base * 0.22,
        color(preset.secondary, 190),
    );
}

#[derive(Clone, Copy)]
struct PointFieldSample {
    height: f32,
    tint: [u8; 3],
    alpha: f32,
    size: f32,
}

/// Shared orthographic projection for point-field subjects. The effect owns
/// only its height and colour function; grid generation, depth projection,
/// sizing, and submission stay reusable.
fn draw_projected_point_field(
    canvas: &dyn PaintTarget,
    state: &VisualState,
    columns: u16,
    rows: u16,
    mut sample: impl FnMut(f32, f32) -> PointFieldSample,
) {
    let center_x = state.width * 0.52;
    let center_y = state.height * 0.46;
    let span_x = state.width.min(state.height * 1.55) * 0.48;
    let span_y = state.height * 0.29;
    for row in 0..rows {
        let v = f32::from(row) / f32::from(rows.saturating_sub(1).max(1));
        for column in 0..columns {
            let u = f32::from(column) / f32::from(columns.saturating_sub(1).max(1));
            let point = sample(u, v);
            let world_x = u - 0.5;
            let world_z = v - 0.5;
            let x = center_x + (world_x - world_z) * span_x;
            let y = center_y + (world_x + world_z) * span_y
                - point.height * state.height * 0.085 * state.tuning.depth;
            let perspective = 0.72 + v * 0.42;
            dot(
                canvas,
                x,
                y,
                point.size * perspective,
                color(point.tint, alpha_u8(point.alpha * perspective)),
            );
        }
    }
}

fn draw_ripple_field(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    let ripple_origin = (
        0.5 + (state.elapsed * 0.17).sin() * 0.18,
        0.5 + (state.elapsed * 0.13).cos() * 0.16,
    );
    draw_projected_point_field(canvas, state, 48, 32, |u, v| {
        let center_distance = (u - 0.5).hypot(v - 0.5);
        let ripple_distance = (u - ripple_origin.0).hypot(v - ripple_origin.1);
        let base = (center_distance * 22.0 - state.elapsed * 2.0).sin() * 0.10;
        let envelope = (1.0 - ripple_distance * 2.2).clamp(0.0, 1.0);
        let ripple = (ripple_distance * 44.0 - state.elapsed * 7.0).cos()
            * envelope
            * (0.08 + state.features.onset * 0.34);
        let band = spectrum_at(&state.features.spectrum, u);
        let height = base + ripple + band * 0.18;
        PointFieldSample {
            height,
            tint: mix_rgb(
                preset.accent,
                preset.secondary,
                (height + 0.24).clamp(0.0, 0.48) / 0.48,
            ),
            alpha: 26.0 + band * 102.0 + envelope * state.features.onset * 86.0,
            size: 0.72 + band * 1.65 + envelope * state.features.onset * 1.4,
        }
    });
}

fn draw_particle_terrain(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    draw_projected_point_field(canvas, state, 52, 34, |u, v| {
        let x = (u - 0.5) * 10.0;
        let z = (v - 0.5) * 10.0;
        let time = state.elapsed;
        let wave = (x * 0.45 + time * 0.80).sin() * 0.34
            + (z * 0.50 - time * 0.65).sin() * 0.29
            + ((x + z) * 0.33 + time * 1.10).sin() * 0.16
            + ((x - z) * 0.70 - time * 1.40).sin() * 0.10;
        let band = spectrum_at(&state.features.spectrum, (u * 0.74 + v * 0.26).fract());
        let height = wave + band * 0.42 + state.features.bass * 0.11;
        let crest = ((height + 0.72) / 1.44).clamp(0.0, 1.0);
        let warm = mix_rgb(preset.secondary, preset.accent, crest);
        PointFieldSample {
            height,
            tint: mix_rgb(warm, [255, 247, 224], (crest - 0.62).max(0.0) * 1.8),
            alpha: 22.0 + crest * 88.0 + band * 56.0,
            size: 0.58 + crest * 1.46 + band * 0.78,
        }
    });
}

#[allow(unsafe_code)]
fn with_affine_rect(
    canvas: &dyn PaintTarget,
    origin: (f32, f32),
    x_axis: (f32, f32),
    y_axis: (f32, f32),
    draw: impl FnOnce(&dyn PaintTarget),
) {
    canvas.save();
    canvas.transform(optics_gfx::sys::optics_gfx_mat3x2 {
        m: [x_axis.0, x_axis.1, y_axis.0, y_axis.1, origin.0, origin.1],
    });
    draw(canvas);
    canvas.restore();
}

fn fill_affine_rect(
    canvas: &dyn PaintTarget,
    origin: (f32, f32),
    x_axis: (f32, f32),
    y_axis: (f32, f32),
    fill: u32,
) {
    with_affine_rect(canvas, origin, x_axis, y_axis, |canvas| {
        canvas.fill_rect(0.0, 0.0, 1.0, 1.0, fill);
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_affine_image_sub(
    canvas: &dyn PaintTarget,
    image: *mut optics_gfx::sys::optics_gfx_image,
    origin: (f32, f32),
    x_axis: (f32, f32),
    y_axis: (f32, f32),
    u: f32,
    v: f32,
    du: f32,
    dv: f32,
) {
    with_affine_rect(canvas, origin, x_axis, y_axis, |canvas| {
        canvas.draw_image_sub(image, u, v, du, dv);
    });
}

#[allow(clippy::cast_precision_loss)]
fn draw_cover_relief(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    const COLUMNS: u16 = 10;
    const ROWS: u16 = 10;
    let cell = state.width.min(state.height * 1.45) * 0.043;
    let x_axis = (cell * 0.84, cell * 0.38);
    let y_axis = (-cell * 0.84, cell * 0.38);
    let origin = (
        state.width * 0.52,
        state.height * 0.31 - f32::from(COLUMNS + ROWS) * cell * 0.19,
    );
    let artwork = state
        .artwork
        .map(|image| image as *mut optics_gfx::sys::optics_gfx_image);
    let base_depth = (cell * 0.34).max(2.0);

    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (state.width * 0.52, state.height * 0.52),
        state.width.min(state.height) * 0.55,
        &[
            GradientStop::new(0.0, color(preset.accent, 58)),
            GradientStop::new(0.55, color(preset.secondary, 26)),
            GradientStop::new(1.0, color(preset.secondary, 0)),
        ],
    );

    for diagonal in 0..(COLUMNS + ROWS - 1) {
        for row in 0..ROWS {
            if diagonal < row {
                continue;
            }
            let column = diagonal - row;
            if column >= COLUMNS {
                continue;
            }
            let u = f32::from(column) / f32::from(COLUMNS);
            let v = f32::from(row) / f32::from(ROWS);
            let center_u = (f32::from(column) + 0.5) / f32::from(COLUMNS);
            let center_v = (f32::from(row) + 0.5) / f32::from(ROWS);
            let band = spectrum_at(
                &state.features.spectrum,
                (center_u * 0.72 + center_v * 0.28).fract(),
            );
            let radial = (center_u - 0.5).hypot(center_v - 0.5);
            let pulse = (radial * 22.0 - state.elapsed * 4.0).cos() * state.features.onset;
            let lift =
                (band * 0.82 + state.features.bass * 0.18 + pulse.max(0.0) * 0.34) * cell * 2.4;
            let top = (
                origin.0 + f32::from(column) * x_axis.0 + f32::from(row) * y_axis.0,
                origin.1 + f32::from(column) * x_axis.1 + f32::from(row) * y_axis.1 - lift,
            );
            let extrusion = (0.0, base_depth + lift);
            let left_tint = color(
                mix_rgb(preset.secondary, [4, 6, 11], 0.62),
                alpha_u8(92.0 + band * 92.0),
            );
            let right_tint = color(
                mix_rgb(preset.accent, [5, 7, 12], 0.70),
                alpha_u8(76.0 + band * 82.0),
            );

            fill_affine_rect(
                canvas,
                (top.0 + y_axis.0, top.1 + y_axis.1),
                x_axis,
                extrusion,
                left_tint,
            );
            fill_affine_rect(
                canvas,
                (top.0 + x_axis.0, top.1 + x_axis.1),
                y_axis,
                extrusion,
                right_tint,
            );

            if let Some(image) = artwork {
                draw_affine_image_sub(
                    canvas,
                    image,
                    top,
                    x_axis,
                    y_axis,
                    u,
                    v,
                    1.0 / f32::from(COLUMNS),
                    1.0 / f32::from(ROWS),
                );
            } else {
                let fallback = mix_rgb(preset.accent, preset.secondary, f32::midpoint(u, v));
                fill_affine_rect(
                    canvas,
                    top,
                    x_axis,
                    y_axis,
                    color(fallback, alpha_u8(132.0 + band * 92.0)),
                );
            }
        }
    }
}

fn draw_transition(canvas: &dyn PaintTarget, state: &VisualState, preset: VisualPreset) {
    if state.transition <= 0.0 {
        return;
    }
    let wave = (state.transition * std::f32::consts::PI).sin().max(0.0);
    fill_bounded_radial_gradient(
        canvas,
        (state.width, state.height),
        (state.width * 0.55, state.height * 0.43),
        state.width.min(state.height) * (0.18 + wave * 0.55),
        &[
            GradientStop::new(0.0, color(preset.accent, alpha_u8(wave * 52.0))),
            GradientStop::new(0.45, color(preset.secondary, alpha_u8(wave * 22.0))),
            GradientStop::new(1.0, color(preset.accent, 0)),
        ],
    );
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn spectrum_at(spectrum: &[f32; SPECTRUM_BANDS], normalized: f32) -> f32 {
    let scaled = normalized.clamp(0.0, 1.0) * (SPECTRUM_BANDS - 1) as f32;
    let lower = scaled.floor() as usize;
    let upper = (lower + 1).min(SPECTRUM_BANDS - 1);
    let blend = scaled - lower as f32;
    spectrum[lower] * (1.0 - blend) + spectrum[upper] * blend
}

fn color(rgb: [u8; 3], alpha: u8) -> u32 {
    rgba(rgb[0], rgb[1], rgb[2], alpha)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn alpha_u8(alpha: f32) -> u8 {
    alpha.round().clamp(0.0, 255.0) as u8
}

/// Draws one point of a point field.
///
/// Deliberately an axis-aligned square (`fill_rect_color` → the solid
/// pipeline), *not* an SDF rounded rect: the solid pipeline carries its
/// colour on the vertices and its push-constant block is identical for
/// every submit in a frame, so the Vulkan backend merges a whole point
/// field into **one** `vkCmdDraw`. An SDF rrect instead carries its
/// centre/radius in the push constants — every dot is a state change, so
/// a 48×32 field (1536 dots) issued 1536 separate draws *and* 1536 full
/// push-constant uploads per frame, which saturated the render engine
/// (measured 70–98% GPU busy on an Intel ARL iGPU with nothing playing)
/// and made the whole desktop cursor stutter. Point fields draw points in
/// the ~0.5–5 px range where the square/circle difference is
/// imperceptible at screen distance.
fn dot(canvas: &dyn PaintTarget, x: f32, y: f32, size: f32, color: u32) {
    if size > 0.0 && x.is_finite() && y.is_finite() {
        canvas.fill_rect(x - size * 0.5, y - size * 0.5, size, size, color);
    }
}

fn circle(canvas: &dyn PaintTarget, x: f32, y: f32, radius: f32, color: u32) {
    if radius > 0.0 && x.is_finite() && y.is_finite() {
        canvas.fill_rrect(
            x - radius,
            y - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            color,
        );
    }
}

fn ring(canvas: &dyn PaintTarget, x: f32, y: f32, radius: f32, color: u32, width: f32) {
    if radius > 0.0 && width > 0.0 && x.is_finite() && y.is_finite() {
        canvas.stroke_rrect(
            x - radius,
            y - radius,
            radius * 2.0,
            radius * 2.0,
            radius,
            color,
            width,
        );
    }
}

fn hash01(mut value: u32) -> f32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^= value >> 16;
    let high = u16::try_from(value >> 16).unwrap_or_default();
    f32::from(high) / f32::from(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use optics_gfx::{Canvas, CanvasPassOptions};
    use std::collections::HashSet;

    #[test]
    fn themes_are_coherent_and_default_is_violet() {
        let themes = visual_themes();
        assert!(themes.len() >= 6, "theme rail is meaningfully populated");
        let default = &themes[DEFAULT_VISUAL_THEME];
        assert_eq!(
            default.effect % SUBJECT_EFFECTS.len(),
            3,
            "the default theme is the violet Spectral Void look"
        );
        for (index, theme) in themes.iter().enumerate() {
            assert_eq!(
                theme.effect % SUBJECT_EFFECTS.len(),
                theme.effect,
                "theme {index} references an in-range effect"
            );
            let normalized = theme.ambient.clone().normalized();
            assert!(
                normalized.sources.len() <= MAX_LIGHT_SOURCES,
                "theme {index} exceeds the light-source budget"
            );
        }
        // Subject themes map back to themselves; the pure theme does not
        // participate in effect-based migration.
        assert_eq!(VisualStage::theme_index_for_effect(1) % themes.len(), 3);
    }

    #[test]
    fn apply_theme_expands_the_whole_scene() {
        let mut stage = VisualStage::default();
        stage.apply_theme(0);
        assert_eq!(
            stage.subject.effect, 3,
            "the default theme wraps Spectral Void"
        );
        assert!(stage.subject.enabled);
        assert!(
            stage.ambient.enabled && !stage.ambient.sources.is_empty(),
            "the bundled ambience arrives with the theme"
        );

        let mut pure = VisualStage::default();
        pure.apply_theme(1);
        assert!(!pure.subject.enabled, "pure theme draws no subject");
        assert_eq!(pure.ambient.sources, [] as [LightSource; 0]);

        let mut rail = VisualStage::default();
        rail.apply_theme(DEFAULT_VISUAL_THEME);
        assert_eq!(
            rail.subject.effect, 3,
            "DEFAULT_VISUAL_THEME stays the violet rail head"
        );
    }

    fn render_test_cpu(
        width: u32,
        height: u32,
        draw: impl FnOnce(&dyn PaintTarget),
    ) -> (usize, Vec<u8>) {
        let mut canvas = Canvas::new_cpu(width, height, 1.0).expect("CPU canvas");
        let session = canvas
            .begin_session(
                (),
                CanvasPassOptions {
                    clear: Some(rgba(0, 0, 0, 255)),
                    ..Default::default()
                },
            )
            .expect("begin frame");
        draw(&*session);
        session.end().expect("end frame");
        let (_, _, stride, pixels) = canvas.read_pixels().expect("CPU pixels");
        (stride as usize, pixels)
    }

    #[test]
    fn starfield_animates_and_stays_deterministic_at_fixed_clock() {
        fn frame(elapsed: f32) -> Vec<u8> {
            render_test_cpu(160, 100, |canvas| {
                draw_drifting_stars(
                    canvas,
                    &VisualState {
                        width: 160.0,
                        height: 100.0,
                        elapsed,
                        ..VisualState::default()
                    },
                    SUBJECT_EFFECTS[0],
                );
            })
            .1
        }

        let still = frame(2.0);
        let moved = frame(9.5);
        assert_ne!(still, moved, "stars drift with the stage clock");
        assert_eq!(frame(2.0), still, "the field is a pure function of time");
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn every_preset_renders_a_distinct_frame() {
        let mut hashes = HashSet::new();
        for preset in 0..SUBJECT_EFFECTS.len() {
            let mut spectrum = [0.0; SPECTRUM_BANDS];
            for (index, band) in spectrum.iter_mut().enumerate() {
                *band = 0.15 + (index % 7) as f32 * 0.09;
            }
            let mut state = VisualState {
                width: 320.0,
                height: 180.0,
                elapsed: 3.75,
                position_ratio: 0.42,
                playing: true,
                features: AudioFeatures {
                    energy: 0.64,
                    rms: 0.22,
                    peak: 0.72,
                    loudness_db: -13.2,
                    bass: 0.71,
                    mid: 0.48,
                    treble: 0.37,
                    spectral_centroid_hz: 3_400.0,
                    dominant_frequency_hz: 445.0,
                    pitch_hz: 440.0,
                    pitch_confidence: 0.92,
                    spectral_flux: 0.14,
                    onset: 0.58,
                    spectrum,
                },
                preset,
                transition: 0.0,
                ..VisualState::default()
            };
            state.set_stage_viewport(Some((0.0, 0.0, 320.0, 180.0)));
            let (_, pixels) = render_test_cpu(320, 180, |canvas| {
                paint_scene(canvas, &state);
            });
            let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            });
            assert!(
                hashes.insert(hash),
                "preset {preset} duplicated another frame"
            );
        }
    }

    #[test]
    fn full_screen_shell_is_identical_for_every_preset() {
        // The viewport-less window (every non-Visuals page) is one static
        // gradient: the active preset must not leak its halo, lobes, or
        // starfield tint into the shell. This test is the inverted form of
        // the old assertion — distinctness is now the *bug*.
        fn hash_of(preset: usize) -> u64 {
            let (_, pixels) = render_test_cpu(160, 100, |canvas| {
                paint_scene(
                    canvas,
                    &VisualState {
                        width: 160.0,
                        height: 100.0,
                        elapsed: 2.25,
                        preset,
                        ..VisualState::default()
                    },
                );
            });
            pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        }

        let reference = hash_of(0);
        for preset in 0..SUBJECT_EFFECTS.len() {
            assert_eq!(
                reference,
                hash_of(preset),
                "preset {preset} leaked effects into the full-screen shell"
            );
        }
    }

    #[test]
    fn window_without_a_stage_viewport_renders_only_the_static_shell() {
        // Regression: the viewport-less path (every non-Visuals page) once
        // routed the *stage* renderer across the whole window, leaking the
        // subject's halo and the theme's ambient lobes into app pages.
        // It must render the static shell and nothing else, whatever the
        // theme, clock, or audio energy say.
        fn render(state: &VisualState) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                let local = state.clone();
                paint_scene_with_materials(canvas, &local, None);
            })
            .1
        }

        let base = VisualState {
            width: 240.0,
            height: 140.0,
            features: AudioFeatures {
                energy: 0.7,
                onset: 0.5,
                ..AudioFeatures::default()
            },
            preset: 3, // Spectral Void: a strong central halo
            ..VisualState::default()
        };
        let with_stage = {
            let mut state = base.clone();
            state.set_stage_viewport(Some((20.0, 20.0, 160.0, 90.0)));
            state
        };
        // Sanity: with a viewport the stage visibly renders (show leaks in).
        assert_ne!(render(&base), render(&with_stage));

        // The viewport-less window is the static shell: time-invariant and
        // feature-invariant across every preset.
        let reference = render(&base);
        assert_eq!(reference, render(&base));
        let mut later = base.clone();
        later.elapsed = base.elapsed + 41.0;
        assert_eq!(reference, render(&later), "the shell must not move");
        let mut loud = base.clone();
        loud.features.energy = 1.0;
        loud.features.onset = 1.0;
        assert_eq!(reference, render(&loud), "the shell must not react");
        for preset in 0..SUBJECT_EFFECTS.len() {
            let mut themed = base.clone();
            themed.preset = preset;
            assert_eq!(
                reference,
                render(&themed),
                "preset {preset} leaked effects into the shell"
            );
        }
    }

    #[test]
    fn shell_behind_the_stage_is_static_and_without_effects() {
        fn render(state: &VisualState, shell: bool) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
                if shell {
                    draw_app_backdrop(canvas, state, preset);
                } else {
                    draw_backdrop(canvas, state, preset);
                }
            })
            .1
        }

        let state = VisualState {
            width: 240.0,
            height: 140.0,
            features: AudioFeatures {
                energy: 0.72,
                ..AudioFeatures::default()
            },
            preset: 2,
            ..VisualState::default()
        };

        // The stage carries the show (starfield + ambience); the shell is a
        // static night gradient and carries none of it.
        assert_ne!(render(&state, true), render(&state, false));

        // The shell is also time-invariant: no starfield drift, no motion.
        let mut later = state.clone();
        later.elapsed = state.elapsed + 37.0;
        assert_eq!(render(&state, true), render(&later, true));

        // And feature-invariant: audio cannot move the shell either.
        let mut loud = state.clone();
        loud.features.energy = 1.0;
        loud.features.onset = 1.0;
        assert_eq!(render(&state, true), render(&loud, true));
    }

    #[test]
    fn stage_rendering_is_clipped_to_its_owned_viewport() {
        const WIDTH: u16 = 160;
        const HEIGHT: u16 = 100;
        const SCALE: u16 = 2;
        const VIEWPORT: (u16, u16, u16, u16) = (32, 10, 96, 80);

        fn render(state: &VisualState, shell_only: bool) -> (usize, Vec<u8>) {
            render_test_cpu(
                u32::from(WIDTH) * u32::from(SCALE),
                u32::from(HEIGHT) * u32::from(SCALE),
                |canvas| {
                    canvas.scale(f32::from(SCALE), f32::from(SCALE));
                    if shell_only {
                        let preset = SUBJECT_EFFECTS[state.preset % SUBJECT_EFFECTS.len()];
                        draw_app_backdrop(canvas, state, preset);
                    } else {
                        paint_scene(canvas, state);
                    }
                },
            )
        }

        let shell = VisualState {
            width: f32::from(WIDTH),
            height: f32::from(HEIGHT),
            elapsed: 2.5,
            preset: 3,
            ..VisualState::default()
        };
        let mut staged = shell.clone();
        staged.set_stage_viewport(Some((
            f32::from(VIEWPORT.0),
            f32::from(VIEWPORT.1),
            f32::from(VIEWPORT.2),
            f32::from(VIEWPORT.3),
        )));

        let (shell_stride, shell_pixels) = render(&shell, true);
        let (staged_stride, staged_pixels) = render(&staged, false);
        assert_eq!(shell_stride, staged_stride);

        let mut changed_inside = false;
        for y in 0..HEIGHT * SCALE {
            for x in 0..WIDTH * SCALE {
                let offset = usize::from(y) * shell_stride + usize::from(x) * 4;
                let shell_pixel = &shell_pixels[offset..offset + 4];
                let staged_pixel = &staged_pixels[offset..offset + 4];
                let inside = x >= VIEWPORT.0 * SCALE
                    && x < (VIEWPORT.0 + VIEWPORT.2) * SCALE
                    && y >= VIEWPORT.1 * SCALE
                    && y < (VIEWPORT.1 + VIEWPORT.3) * SCALE;
                if inside {
                    changed_inside |= shell_pixel != staged_pixel;
                } else {
                    assert_eq!(shell_pixel, staged_pixel, "stage leaked at ({x}, {y})");
                }
            }
        }
        assert!(changed_inside, "stage did not render inside its viewport");
    }

    #[test]
    fn full_screen_background_matches_an_equal_sized_stage() {
        fn render(state: &VisualState) -> Vec<u8> {
            render_test_cpu(240, 140, |canvas| {
                paint_scene(canvas, state);
            })
            .1
        }

        let full_screen = VisualState {
            width: 240.0,
            height: 140.0,
            elapsed: 3.4,
            features: AudioFeatures {
                energy: 0.62,
                peak: 0.74,
                loudness_db: -12.0,
                bass: 0.70,
                mid: 0.52,
                treble: 0.44,
                spectral_centroid_hz: 3_800.0,
                dominant_frequency_hz: 440.0,
                pitch_hz: 440.0,
                pitch_confidence: 0.94,
                spectral_flux: 0.20,
                onset: 0.46,
                spectrum: [0.38; SPECTRUM_BANDS],
                ..AudioFeatures::default()
            },
            preset: 3,
            transition: 0.35,
            ..VisualState::default()
        };
        let mut staged = full_screen.clone();
        staged.set_stage_viewport(Some((0.0, 0.0, 240.0, 140.0)));

        // The shell no longer mirrors the stage: attaching a viewport of
        // the same size still routes the show through the stage path, so
        // the two must differ (starfield, subject halo, light lobes all
        // live stage-side now).
        assert_ne!(render(&full_screen), render(&staged));
        // And the shell half stays the static gradient, not a mix.
        let quiet = VisualState {
            features: AudioFeatures::default(),
            transition: 0.0,
            ..full_screen.clone()
        };
        assert_eq!(render(&full_screen), render(&quiet));
    }

    #[test]
    fn ambient_radius_keeps_its_horizontal_spread_across_common_aspect_ratios() {
        let stage_radius = light_source_radius(790.0, 1_150.0, 0.48);
        let window_radius = light_source_radius(1_792.0, 1_440.0, 0.48);
        assert!((stage_radius / 790.0 - 0.48).abs() < f32::EPSILON);
        assert!((window_radius / 1_792.0 - 0.48).abs() < f32::EPSILON);

        let ultrawide_radius = light_source_radius(2_560.0, 1_080.0, 0.48);
        assert!((ultrawide_radius - 1_080.0 * 1.7 * 0.48).abs() < f32::EPSILON);
    }

    #[test]
    fn ambient_normalization_preserves_off_window_sources_and_caps_cost() {
        let mut source = LightSource {
            x: -1.25,
            y: 1.4,
            radius: f32::INFINITY,
            aspect: 12.0,
            rotation: f32::NEG_INFINITY,
            intensity: 9.0,
            hue: -0.2,
            saturation: 4.0,
            drift: 0.8,
            audio_intensity: 8.0,
            audio_scale: -4.0,
            ..LightSource::default()
        };
        let mut ambient = AmbientLayer {
            sources: vec![source.clone(); MAX_LIGHT_SOURCES + 2],
            ..AmbientLayer::default()
        }
        .normalized();

        assert_eq!(ambient.sources.len(), MAX_LIGHT_SOURCES);
        source = ambient.sources.remove(0);
        assert!((source.x + 1.25).abs() < f32::EPSILON);
        assert!((source.y - 1.4).abs() < f32::EPSILON);
        assert!((source.radius - LightSource::default().radius).abs() < f32::EPSILON);
        assert!((source.aspect - 4.0).abs() < f32::EPSILON);
        assert!((source.rotation - LightSource::default().rotation).abs() < f32::EPSILON);
        assert!((source.intensity - 2.0).abs() < f32::EPSILON);
        assert!((source.hue - 0.8).abs() < f32::EPSILON);
        assert!((source.saturation - 1.0).abs() < f32::EPSILON);
        assert!((source.drift - 0.18).abs() < f32::EPSILON);
        assert!((source.audio_intensity - 1.5).abs() < f32::EPSILON);
        assert!(source.audio_scale.abs() < f32::EPSILON);
    }

    #[test]
    fn ambient_audio_response_is_per_source_and_bounded() {
        let features = AudioFeatures {
            energy: 0.62,
            bass: 0.81,
            mid: 0.47,
            treble: 1.4,
            onset: f32::NAN,
            ..AudioFeatures::default()
        };

        assert!(light_audio_drive(&features, LightAudioResponse::None).abs() < f32::EPSILON);
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Energy) - 0.62).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Bass) - 0.81).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Mid) - 0.47).abs() < f32::EPSILON
        );
        assert!(
            (light_audio_drive(&features, LightAudioResponse::Treble) - 1.0).abs() < f32::EPSILON
        );
        assert!(light_audio_drive(&features, LightAudioResponse::Onset).abs() < f32::EPSILON);
    }

    #[test]
    fn off_window_light_source_contributes_only_its_visible_tail() {
        fn render(ambient: AmbientLayer) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    ambient: Arc::new(ambient),
                    ..VisualState::default()
                };
                draw_backdrop(canvas, &state, SUBJECT_EFFECTS[0]);
            })
            .1
        }

        let dark = render(AmbientLayer {
            sources: Vec::new(),
            ..AmbientLayer::default()
        });
        let lit = render(AmbientLayer {
            sources: vec![LightSource {
                x: -0.18,
                y: 0.5,
                radius: 0.55,
                intensity: 1.5,
                palette: LightPalette::Custom,
                hue: 0.55,
                ..LightSource::default()
            }],
            ..AmbientLayer::default()
        });

        assert_ne!(dark, lit);
    }

    #[test]
    fn ambient_shapes_and_rotation_produce_distinct_footprints() {
        fn render(shape: LightSourceShape, rotation: f32) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    ambient: Arc::new(AmbientLayer {
                        sources: vec![LightSource {
                            x: 0.5,
                            y: 0.5,
                            radius: 0.22,
                            shape,
                            aspect: 2.8,
                            rotation,
                            intensity: 1.6,
                            palette: LightPalette::Custom,
                            hue: 0.58,
                            audio_response: LightAudioResponse::None,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                draw_backdrop(canvas, &state, SUBJECT_EFFECTS[0]);
            })
            .1
        }

        let circle = render(LightSourceShape::Circle, 0.0);
        let oval = render(LightSourceShape::Oval, 0.0);
        let vertical_oval = render(LightSourceShape::Oval, 0.25);
        let beam = render(LightSourceShape::Beam, 0.0);

        assert_ne!(circle, oval);
        assert_ne!(oval, vertical_oval);
        assert_ne!(oval, beam);
    }

    #[test]
    fn disabled_subject_leaves_custom_ambient_independent_of_subject_effect() {
        fn render(preset: usize) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    preset,
                    subject_enabled: false,
                    ambient: Arc::new(AmbientLayer {
                        sources: vec![LightSource {
                            palette: LightPalette::Custom,
                            hue: 0.12,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                draw_stage(canvas, &state, SUBJECT_EFFECTS[preset]);
            })
            .1
        }

        assert_eq!(render(0), render(4));
    }

    #[test]
    fn subject_and_ambient_layers_can_be_disabled_independently() {
        fn render(subject_enabled: bool, light_enabled: bool) -> Vec<u8> {
            render_test_cpu(180, 120, |canvas| {
                let state = VisualState {
                    width: 180.0,
                    height: 120.0,
                    elapsed: 2.6,
                    subject_enabled,
                    preset: 6,
                    features: AudioFeatures {
                        energy: 0.72,
                        bass: 0.63,
                        mid: 0.48,
                        treble: 0.57,
                        spectrum: [0.44; SPECTRUM_BANDS],
                        ..AudioFeatures::default()
                    },
                    ambient: Arc::new(AmbientLayer {
                        enabled: light_enabled,
                        sources: vec![LightSource {
                            palette: LightPalette::Custom,
                            hue: 0.15,
                            audio_response: LightAudioResponse::None,
                            ..LightSource::default()
                        }],
                        ..AmbientLayer::default()
                    }),
                    ..VisualState::default()
                };
                draw_stage(canvas, &state, SUBJECT_EFFECTS[state.preset]);
            })
            .1
        }

        let base = render(false, false);
        let subject_only = render(true, false);
        let ambient_only = render(false, true);
        let both = render(true, true);

        assert_ne!(base, subject_only);
        assert_ne!(base, ambient_only);
        assert_ne!(subject_only, ambient_only);
        assert_ne!(both, subject_only);
        assert_ne!(both, ambient_only);
    }

    #[test]
    fn hsl_conversion_has_stable_primary_colours() {
        assert_eq!(hsl_to_rgb(0.0, 1.0, 0.5), [255, 0, 0]);
        assert_eq!(hsl_to_rgb(1.0 / 3.0, 1.0, 0.5), [0, 255, 0]);
        assert_eq!(hsl_to_rgb(2.0 / 3.0, 1.0, 0.5), [0, 0, 255]);
    }

    fn material_key(kind: LightMaterialKind) -> MaterialTextureKey {
        MaterialTextureKey {
            width: 96,
            height: 64,
            field: LightMaterial {
                kind,
                ..LightMaterial::default()
            },
            anchors: AmbientLayer::default()
                .sources
                .iter()
                .map(MaterialAnchor::from)
                .collect(),
            preset_accent: SUBJECT_EFFECTS[2].accent,
            preset_secondary: SUBJECT_EFFECTS[2].secondary,
        }
    }

    #[test]
    fn material_textures_are_bounded_deterministic_and_premultiplied() {
        assert_eq!(material_texture_dimensions(2_560.0, 1_080.0), (512, 224));
        assert_eq!(material_texture_dimensions(800.0, 1_200.0), (341, 512));

        let watercolor_key = material_key(LightMaterialKind::Watercolor);
        let caustics_key = material_key(LightMaterialKind::Caustics);
        let aurora_key = material_key(LightMaterialKind::Aurora);
        let nebula_key = material_key(LightMaterialKind::Nebula);
        let watercolor = generate_material_texture(&watercolor_key);
        let repeated = generate_material_texture(&watercolor_key);
        let caustics = generate_material_texture(&caustics_key);
        let aurora = generate_material_texture(&aurora_key);
        let nebula = generate_material_texture(&nebula_key);

        assert_eq!(watercolor, repeated);
        assert_ne!(watercolor, caustics);
        assert_ne!(caustics, aurora);
        assert_ne!(aurora, nebula);
        for material in [&watercolor, &caustics, &aurora, &nebula] {
            let pixels = material.as_chunks::<4>().0;
            assert!(pixels.iter().any(|pixel| pixel[3] > 0));
            for pixel in pixels {
                assert!(pixel[0] <= pixel[3]);
                assert!(pixel[1] <= pixel[3]);
                assert!(pixel[2] <= pixel[3]);
            }
        }
    }

    #[test]
    fn material_configuration_changes_regenerate_the_field() {
        let first = material_key(LightMaterialKind::Watercolor);
        let mut changed_seed = first.clone();
        changed_seed.field.seed ^= 0xFFFF_0000;
        let mut moved_source = first.clone();
        moved_source.anchors[0].x = -0.4;

        assert_ne!(
            generate_material_texture(&first),
            generate_material_texture(&changed_seed)
        );
        assert_ne!(
            generate_material_texture(&first),
            generate_material_texture(&moved_source)
        );
    }

    #[test]
    fn material_settings_are_normalized_to_safe_ranges() {
        let normalized = LightMaterial {
            intensity: 9.0,
            scale: 0.0,
            motion: f32::INFINITY,
            hue: -0.25,
            saturation: 3.0,
            ..LightMaterial::default()
        }
        .normalized();
        assert!((normalized.intensity - 1.5).abs() < f32::EPSILON);
        assert!((normalized.scale - 0.45).abs() < f32::EPSILON);
        assert!((normalized.motion - LightMaterial::default().motion).abs() < f32::EPSILON);
        assert!((normalized.hue - 0.75).abs() < f32::EPSILON);
        assert!((normalized.saturation - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn feature_smoothing_has_fast_attack_and_slower_release() {
        let mut visible = AudioFeatures::default();
        let loud = AudioFeatures {
            energy: 1.0,
            bass: 1.0,
            ..AudioFeatures::default()
        };
        smooth_features(&mut visible, &loud, 1.0 / 60.0);
        let attacked = visible.energy;
        smooth_features(&mut visible, &AudioFeatures::default(), 1.0 / 60.0);
        assert!(attacked > 0.15);
        assert!(visible.energy > attacked * 0.85);
    }

    /// The motion clock must stay well-conditioned after marathon sessions.
    /// An unwrapped f32 accumulator at 60 fps loses its per-frame delta to
    /// quantization within hours (ULP at 10^4 s ≈ 10^-3 s, comparable to a
    /// whole frame step), freezing the stage. Wrapping at TAU keeps the
    /// accumulator small forever, so the per-frame phase delta stays exact.
    #[test]
    fn elapsed_clock_stays_conditioned_over_long_sessions() {
        let default_stage = VisualStage::default();
        let mut state = VisualState::default();
        let frame = 1.0_f32 / 60.0;
        // 30 simulated days of 60 fps frames — far beyond any real session.
        for _ in 0..(60 * 60 * 24 * 30) {
            state.update(
                frame,
                1280.0,
                800.0,
                true,
                0.5,
                AudioFeatures::default(),
                &default_stage,
            );
        }
        // Phase resolution: the largest multiplier used by any consumer (~7x)
        // must still resolve a single frame step with two orders of magnitude
        // of headroom in the f32 mantissa.
        let ulp = state.elapsed.next_up() - state.elapsed;
        let frame_phase_step = frame * state.tuning.motion * 7.0;
        assert!(
            frame_phase_step > ulp * 100.0,
            "phase quantized: step={frame_phase_step} ulp={ulp} elapsed={}",
            state.elapsed
        );
        assert!(state.elapsed >= 0.0 && state.elapsed < std::f32::consts::TAU);
    }

    #[test]
    fn animation_frames_stop_only_after_motion_settles() {
        let mut state = VisualState::default();
        assert!(!state.needs_animation_frame());

        state.playing = true;
        assert!(state.needs_animation_frame());

        state.playing = false;
        state.features.energy = 0.02;
        assert!(state.needs_animation_frame());

        state.features = AudioFeatures::default();
        state.transition = 0.25;
        assert!(state.needs_animation_frame());

        state.transition = 0.0;
        assert!(!state.needs_animation_frame());

        // Ambient drift alone must not keep rendering alive while paused;
        // it only rides along while playback already demands frames.
        state.ambient = Arc::new(AmbientLayer {
            sources: vec![LightSource {
                drift: 0.02,
                ..LightSource::default()
            }],
            ..AmbientLayer::default()
        });
        assert!(!state.needs_animation_frame());

        state.ambient = Arc::new(AmbientLayer {
            field: LightMaterial {
                kind: LightMaterialKind::Caustics,
                motion: 0.4,
                ..LightMaterial::default()
            },
            sources: Vec::new(),
            ..AmbientLayer::default()
        });
        assert!(!state.needs_animation_frame());

        state.playing = true;
        assert!(state.needs_animation_frame());
    }

    #[test]
    fn exponential_envelope_is_frame_rate_independent() {
        let mut at_30_fps = 0.0;
        let mut at_60_fps = 0.0;
        for _ in 0..30 {
            at_30_fps = envelope(at_30_fps, 1.0, 8.0, 3.0, 1.0 / 30.0);
        }
        for _ in 0..60 {
            at_60_fps = envelope(at_60_fps, 1.0, 8.0, 3.0, 1.0 / 60.0);
        }
        assert!((at_30_fps - at_60_fps).abs() < 0.000_01);
    }

    #[test]
    fn tuning_is_normalized_to_safe_rendering_ranges() {
        let tuning = VisualTuning {
            intensity: 9.0,
            motion: -2.0,
            depth: 3.0,
            glow: 0.0,
        }
        .normalized();
        assert!((tuning.intensity - 1.75).abs() < f32::EPSILON);
        assert!((tuning.motion - 0.35).abs() < f32::EPSILON);
        assert!((tuning.depth - 1.50).abs() < f32::EPSILON);
        assert!((tuning.glow - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn metric_ranges_match_the_feature_contract() {
        let metrics = normalized_audio_metrics(&AudioFeatures {
            loudness_db: -30.0,
            pitch_hz: 1_200.0,
            pitch_confidence: 0.9,
            spectral_centroid_hz: 45.0,
            onset: 0.25,
            ..AudioFeatures::default()
        });
        assert!((0.5..0.6).contains(&metrics[0]));
        assert!((metrics[1] - 1.0).abs() < f32::EPSILON);
        assert!(metrics[2].abs() < f32::EPSILON);
        assert!((metrics[3] - 0.5).abs() < f32::EPSILON);

        let uncertain_pitch = normalized_audio_metrics(&AudioFeatures {
            pitch_hz: 440.0,
            pitch_confidence: 0.2,
            ..AudioFeatures::default()
        });
        assert!(uncertain_pitch[1].abs() < f32::EPSILON);
    }

    #[test]
    fn metric_release_accelerates_under_gravity() {
        let mut metric = BallisticMetric::default();
        metric.update(1.0, 0.0, 3.0, 6.0, 1.0 / 60.0);
        metric.update(0.0, 0.0, 3.0, 6.0, 0.05);
        let first_drop = 1.0 - metric.level;
        let before_second_drop = metric.level;
        metric.update(0.0, 0.0, 3.0, 6.0, 0.05);
        let second_drop = before_second_drop - metric.level;
        assert!(second_drop > first_drop);
    }

    /// Stage ticks with quiet features must not claim pixel changes: this is
    /// what lets a cadence-capped host skip presenting in-between frames.
    #[test]
    fn quiet_playing_stage_reports_unchanged_content() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        // First update: the playing flip (false → true) is an exact change.
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            owned.content_changed(),
            "playing flip on first tick must flag a change"
        );
        // Steady state: identical quiet inputs, nothing exact changes and
        // the drift counter sits two ticks below its refresh deadline.
        owned.drift_since_change = REFRESH_MIN_INTERVAL - 2.0 * (1.0 / 30.0);
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            !owned.content_changed(),
            "quiet steady-state tick reported a change"
        );
    }

    /// Audible feature movement above the noise floor must flag content
    /// changes so hosts present those stage ticks.
    #[test]
    fn loud_feature_movement_reports_content_change() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let loud = AudioFeatures {
            energy: 0.9,
            rms: 0.4,
            peak: 0.95,
            onset: 0.8,
            ..AudioFeatures::default()
        };
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, loud, &stage_config);
        // Nudge the target well past FEATURE_EPSILON and let the smoothed
        // envelope cross the threshold.
        let louder = AudioFeatures {
            energy: 1.0,
            rms: 0.5,
            peak: 1.0,
            onset: 0.9,
            ..loud
        };
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, louder, &stage_config);
        assert!(
            owned.content_changed(),
            "loud envelope movement did not flag content change"
        );
    }

    /// The bounded-drift safety net must force periodic refreshes even when
    /// every audio signal stays silent, capping skipped-present error.
    #[test]
    fn drift_safety_net_forces_periodic_refresh() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        // Park just under the refresh interval, then step across it.
        owned.drift_since_change = REFRESH_MIN_INTERVAL - 2.0 * (1.0 / 30.0);
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            !owned.content_changed(),
            "pre-deadline tick flagged a change"
        );
        owned.update(1.0 / 30.0, 1280.0, 800.0, true, 0.0, silence, &stage_config);
        assert!(
            owned.content_changed(),
            "safety net failed to force a refresh at the deadline"
        );
        assert!(
            owned.drift_since_change.abs() < f32::EPSILON,
            "counter not reset"
        );
    }

    /// Resizes and play/pause flips are exact-change signals: they must
    /// present immediately regardless of envelope thresholds.
    #[test]
    fn resize_and_playback_flips_always_flag_changes() {
        let stage_config = VisualStage::default();
        let mut owned = VisualState::default();
        let silence = AudioFeatures::default();
        owned.update(
            1.0 / 30.0,
            1280.0,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        owned.drift_since_change = 0.0;
        owned.update(
            1.0 / 30.0,
            1280.5,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        assert!(owned.content_changed(), "resize did not flag a change");
        owned.drift_since_change = 0.0;
        owned.update(1.0 / 30.0, 1280.5, 800.0, true, 0.0, silence, &stage_config);
        assert!(owned.content_changed(), "play flip did not flag a change");
        owned.drift_since_change = REFRESH_MIN_INTERVAL;
        owned.update(
            1.0 / 30.0,
            1280.5,
            800.0,
            false,
            0.0,
            silence,
            &stage_config,
        );
        assert!(owned.content_changed(), "pause flip did not flag a change");
    }
}
