//! Studio console audio effects (SFX): live frequency response analyzer with
//! ambient RTA spectrum backdrop, 10-band bipolar console faders, lightweight
//! preset rail, and precision preamp / stereo-width / limiter controls.
//!
//! Rendered inside the dedicated Settings → SFX page ([`sfx_equalizer_body`], etc.).

use std::cell::RefCell;
use std::time::Instant;

use super::kit::{
    self, FADER_CAP_TRAVEL_EXTENT, FaderOpts, Tone, apply_magnetic_detent, detent_radius_for_span,
    peek_fader_visual, quantize_keyboard_slider, step_fader_visual,
};
use super::*;
use crate::ui_widgets::Palette;
use optics_gfx::{CornerRadii as GfxCornerRadii, DisplayList, Encoder};
use optics_ui::SliderOpts;
use wavora_domain::{
    AudioEffects, DEFAULT_STEREO_WIDTH, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES, EQ_BAND_LABELS,
    EQ_MAX_GAIN_DB, EQ_MIN_GAIN_DB, EqualizerPreset, EqualizerSettings, MAX_STEREO_WIDTH,
    MIN_STEREO_WIDTH,
};
use wavora_media::DspChain;

const FADER_HEIGHT: f32 = 148.0;
const BAND_COL_GAP: f32 = space::XXS;
const SCALE_RAIL_WIDTH: f32 = 24.0;

const GRAPH_HEIGHT: f32 = 112.0;
const CURVE_SAMPLES: usize = 128;
const RTA_BAR_COUNT: usize = 32;
const GRAPH_VIEWPORT_ID: &str = "eq-settings-graph";

const RESPONSE_SAMPLE_RATE: u32 = 48_000;
/// Exact half-octave below 31.25 Hz (`31.25 / sqrt(2)`) and half-octave above
/// 16 kHz (`16000 * sqrt(2)`) so every octave band `k` lands at `(k + 0.5) / 10`
/// — aligning each vertical octave guide straight down into its fader groove.
const RESPONSE_MIN_HZ: f32 = 22.097_088;
const RESPONSE_MAX_HZ: f32 = 22_627.416;

const GAIN_STEP_DB: f32 = 0.5;
const STEREO_WIDTH_STEP: f32 = 0.05;

// ---------------------------------------------------------------------------
// Live RTA spectrum ballistics (ambient studio backdrop)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ConsoleSpectrumState {
    bars: [f32; RTA_BAR_COUNT],
    last_tick: Option<Instant>,
    sampled_this_frame: bool,
}

impl Default for ConsoleSpectrumState {
    fn default() -> Self {
        Self {
            bars: [0.0; RTA_BAR_COUNT],
            last_tick: None,
            sampled_this_frame: false,
        }
    }
}

impl ConsoleSpectrumState {
    /// Steps the 32-band RTA envelope with fast attack and smooth release.
    /// Returns `(still_animating, changed_this_frame)` so callers can keep
    /// streaming while bars move and still present the final settling frame
    /// that erases the last decaying sliver to zero.
    fn step(&mut self, spectrum: &[f32], is_playing: bool, now: Instant) -> (bool, bool) {
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
            .clamp(1.0 / 240.0, 0.1);
        self.last_tick = Some(now);

        let attack = 1.0 - (-dt * 20.0).exp();
        let release = 1.0 - (-dt * 6.5).exp();
        let mut active = false;
        let mut changed = false;

        for (i, bar) in self.bars.iter_mut().enumerate() {
            let prev = *bar;
            let target = if is_playing && !spectrum.is_empty() {
                let idx = (i * spectrum.len()) / RTA_BAR_COUNT;
                let raw = spectrum.get(idx).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                // Gentle perceptual curve so quiet passages still breathe softly.
                raw.powf(0.82)
            } else {
                0.0
            };
            let rate = if target >= *bar { attack } else { release };
            *bar += (target - *bar) * rate;
            if *bar < 0.004 && target == 0.0 {
                *bar = 0.0;
            }
            if (*bar - prev).abs() > f32::EPSILON {
                changed = true;
            }
            if *bar > 0.004 || target > 0.004 {
                active = true;
            }
        }
        (active, changed)
    }
}

thread_local! {
    static CONSOLE_SPECTRUM: RefCell<ConsoleSpectrumState> =
        RefCell::new(ConsoleSpectrumState::default());
    static RESPONSE_CACHE: RefCell<Option<CachedResponseList>> = const { RefCell::new(None) };
    /// Retained per-band hover/drag emphasis captured directly from each
    /// fader's real `Response` (avoids any ID-hash mismatch with `frame.motion`).
    static BAND_EMPHASIS: RefCell<[f32; EQ_BAND_COUNT]> =
        const { RefCell::new([0.0; EQ_BAND_COUNT]) };
}

struct CachedResponseList {
    fingerprint: u64,
    revision: u64,
    list: DisplayList,
}

/// Deferred mutations collected during an SFX UI pass and applied to [`App`].
#[derive(Default)]
pub(super) struct EffectsMutation {
    pub enabled: Option<bool>,
    pub preset: Option<EqualizerPreset>,
    pub bands: Vec<(usize, f32)>,
    pub preamp: Option<f32>,
    pub stereo_width: Option<f32>,
    pub limiter: Option<bool>,
    pub reset: bool,
}

impl EffectsMutation {
    pub(super) fn apply(self, app: &mut App) {
        if self.reset {
            app.reset_audio_effects();
            return;
        }
        if let Some(enabled) = self.enabled {
            app.set_eq_enabled(enabled);
        }
        if let Some(preset) = self.preset {
            app.apply_eq_preset(preset);
        }
        for (band, gain) in self.bands {
            app.set_eq_band(band, gain);
        }
        if let Some(preamp) = self.preamp {
            app.set_eq_preamp(preamp);
        }
        if let Some(width) = self.stereo_width {
            app.set_stereo_width(width);
        }
        if let Some(limiter) = self.limiter {
            app.set_limiter_enabled(limiter);
        }
    }
}

fn can_reset_effects(effects: &AudioEffects) -> bool {
    !effects.equalizer.is_flat() || !effects.is_stereo_width_neutral() || !effects.limiter
}

/// Resets the per-frame RTA consumption latch at the start of `ui::build`.
pub(super) fn begin_frame() {
    CONSOLE_SPECTRUM.with_borrow_mut(|state| {
        state.sampled_this_frame = false;
    });
}

/// Clears retained RTA bar envelopes whenever Settings → SFX was not rendered
/// this frame so returning later starts cleanly from zero instead of flashing
/// stale phantom bars.
pub(super) fn end_frame() {
    CONSOLE_SPECTRUM.with_borrow_mut(|state| {
        if !state.sampled_this_frame {
            state.bars = [0.0; RTA_BAR_COUNT];
            state.last_tick = None;
        }
    });
}

/// Advances the ambient console RTA spectrum from live audio features and
/// marks UI animation pending while bars are active or decaying.
///
/// Deduplicated per UI frame so multiple reads in one build never double-step
/// the ballistics.
pub(super) fn sample_console_spectrum(app: &mut App) -> [f32; RTA_BAR_COUNT] {
    let is_playing = app.playback_state.is_playing();
    let features = app.live_audio_features();
    let now = Instant::now();
    let (bars, animating, changed) = CONSOLE_SPECTRUM.with_borrow_mut(|state| {
        if state.sampled_this_frame {
            return (state.bars, false, false);
        }
        state.sampled_this_frame = true;
        let (anim, dirty) = state.step(&features.spectrum, is_playing, now);
        (state.bars, anim, dirty)
    });
    if animating {
        kit::mark_animation_pending();
    } else if changed {
        kit::mark_frame_dirty();
    }
    bars
}

// ---------------------------------------------------------------------------
// Settings → SFX page components
// ---------------------------------------------------------------------------

/// Renders the studio 10-band equalizer console (lightweight preset rail +
/// live frequency response analyzer + 10-band bipolar fader bank) inside the
/// Settings → SFX card.
pub(super) fn sfx_equalizer_body(
    frame: &mut Frame,
    effects: &AudioEffects,
    rta_bars: &[f32; RTA_BAR_COUNT],
    inner_width: f32,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    preset_rail(frame, effects.equalizer.preset, language, mutations);

    let deck_inner_w = (inner_width - kit::CARD_PADDING * 2.0 - space::MD * 2.0).max(280.0);
    console_deck(
        frame,
        &effects.equalizer,
        effects.enabled,
        rta_bars,
        deck_inner_w,
        language,
        mutations,
    );
}

/// Renders the trailing header controls (Reset + On/Off segmented toggle) for
/// the Settings → SFX equalizer card.
pub(super) fn sfx_equalizer_actions(
    frame: &mut Frame,
    app_icons: &Icons,
    effects: &AudioEffects,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    frame
        .row()
        .height(control::SM)
        .gap(space::SM)
        .items_center()
        .show(|frame| {
            if can_reset_effects(effects)
                && kit::button_sm(
                    frame,
                    "settings-sfx-reset",
                    text(language, Key::ResetEffects),
                    Some(app_icons.get(Glyph::RotateCcw)),
                    Tone::Ghost,
                )
                .clicked
            {
                mutations.reset = true;
            }
            let labels = [
                text(language, Key::EffectsOff),
                text(language, Key::EffectsOn),
            ];
            let mut index = usize::from(effects.enabled);
            if kit::segmented(frame, "settings-sfx-master", &mut index, &labels) {
                mutations.enabled = Some(index == 1);
            }
        });
}

#[derive(Clone, Copy)]
pub(super) enum Parameter {
    Preamp,
    StereoWidth,
}

struct FaderSpec {
    id: &'static str,
    title: Key,
    min: f32,
    neutral: f32,
    max: f32,
    step: f32,
}

/// Keep the readout in a stable header so resetting never moves the fader.
pub(super) fn parameter(
    frame: &mut Frame,
    parameter: Parameter,
    effects: &AudioEffects,
    width: f32,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    let p = palette();
    let spec = match parameter {
        Parameter::Preamp => FaderSpec {
            id: "##settings-sfx-preamp",
            title: Key::Preamp,
            min: EQ_MIN_GAIN_DB,
            neutral: 0.0,
            max: EQ_MAX_GAIN_DB,
            step: GAIN_STEP_DB,
        },
        Parameter::StereoWidth => FaderSpec {
            id: "##settings-sfx-stereo-width",
            title: Key::StereoWidth,
            min: MIN_STEREO_WIDTH,
            neutral: DEFAULT_STEREO_WIDTH,
            max: MAX_STEREO_WIDTH,
            step: STEREO_WIDTH_STEP,
        },
    };
    let (mut value, dirty, target) = match parameter {
        Parameter::Preamp => (
            effects.equalizer.preamp_db,
            effects.equalizer.preamp_db.abs() >= 0.05,
            &mut mutations.preamp,
        ),
        Parameter::StereoWidth => (
            effects.stereo_width,
            !effects.is_stereo_width_neutral(),
            &mut mutations.stereo_width,
        ),
    };
    let label = text(language, spec.title);
    let readout = match parameter {
        Parameter::Preamp => format_gain_db(value),
        Parameter::StereoWidth => format!("{:.0}%", f64::from(value) * 100.0),
    };
    let color = if !effects.enabled {
        p.text_tertiary
    } else if dirty {
        p.accent_ink
    } else {
        p.text_secondary
    };
    frame
        .column()
        .width(width)
        .gap(space::XXS)
        .cross(Align::Stretch)
        .show(|frame| {
            frame.row().items_center().show(|frame| {
                kit::text_strong(frame, label, type_scale::LABEL, p.text);
                kit::fill(frame);
                if resettable_readout(
                    frame,
                    &format!("{}-reset", spec.id),
                    &readout,
                    color,
                    dirty,
                    language,
                ) {
                    *target = Some(spec.neutral);
                }
            });
            frame
                .row()
                .height(control::XS)
                .items_center()
                .show(|frame| {
                    let (changed, _) = kit::slider(
                        frame,
                        &format!("{label}{}", spec.id),
                        &mut value,
                        spec.min,
                        spec.max,
                        width,
                        FaderOpts {
                            step: spec.step,
                            neutral: Some(spec.neutral),
                            active_value: dirty,
                            enabled: effects.enabled,
                            backdrop: p.surface_card,
                        },
                    );
                    if changed {
                        *target = Some(value);
                    }
                });
            let scale = match parameter {
                Parameter::Preamp => [
                    &format!("{} dB", spec.min),
                    "0 dB",
                    &format!("{:+} dB", spec.max),
                ],
                Parameter::StereoWidth => [
                    text(language, Key::WidthMono),
                    text(language, Key::WidthOriginal),
                    text(language, Key::WidthWide),
                ],
            };
            frame.row().show(|frame| {
                for (index, caption) in scale.into_iter().enumerate() {
                    frame.row().flex(1.0).show(|frame| {
                        if index > 0 {
                            kit::fill(frame);
                        }
                        kit::text(frame, caption, type_scale::CAPTION, p.text_secondary);
                        if index < 2 {
                            kit::fill(frame);
                        }
                    });
                }
            });
        });
}

// ---------------------------------------------------------------------------
// Preset rail (lightweight chip strip)
// ---------------------------------------------------------------------------

fn preset_rail(
    frame: &mut Frame,
    active_preset: EqualizerPreset,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    frame
        .wrap()
        .gap(space::XS)
        .row_gap(space::XS)
        .items_center()
        .show(|frame| {
            for preset in EqualizerPreset::BUILTIN {
                let selected = active_preset == preset;
                let label = preset_label(language, preset);
                let id = format!("##settings-eq-preset-{preset:?}");
                if preset_chip(frame, &id, label, selected) {
                    mutations.preset = Some(preset);
                }
            }
        });
}

fn preset_chip(frame: &mut Frame, id: &str, label: &str, selected: bool) -> bool {
    let p = palette();
    let motion = frame.motion(id);
    let bg = if selected {
        p.accent_soft
            .lerp(p.hover, motion.hover_t * 0.45)
            .lerp(p.accent, motion.active_t * 0.25)
    } else {
        p.surface_control
            .lerp(p.surface_selected, motion.hover_t)
            .lerp(p.pressed, motion.active_t * 0.45)
    };
    let fg = if selected {
        p.accent_ink.lerp(p.accent_ink_hover, motion.hover_t)
    } else {
        p.text_secondary.lerp(p.text, motion.hover_t)
    };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .height(28.0)
        .padding_xy(space::MD, 0.0)
        .items_center()
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            frame
                .text(label)
                .size(type_scale::CAPTION)
                .weight(if selected { 650.0 } else { 500.0 })
                .color(fg)
                .show();
        });
    response.clicked
}

// ---------------------------------------------------------------------------
// Unified Console Deck (Frequency Response Analyzer + 10-Band Fader Bank)
// ---------------------------------------------------------------------------

fn console_deck(
    frame: &mut Frame,
    eq: &EqualizerSettings,
    enabled: bool,
    rta_bars: &[f32; RTA_BAR_COUNT],
    deck_inner_w: f32,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    let p = palette();

    // Read last-frame per-band hover/drag emphasis captured directly from each
    // fader's real `Response` so the analyzer highlights the active octave node.
    let prev_emphasis = BAND_EMPHASIS.with_borrow(|arr| *arr);
    let mut active_band: Option<usize> = None;
    let mut best_emphasis = 0.08_f32;
    for (band, &emph) in prev_emphasis.iter().enumerate() {
        if emph > best_emphasis {
            best_emphasis = emph;
            active_band = Some(band);
        }
    }
    let mut next_emphasis = [0.0_f32; EQ_BAND_COUNT];

    frame
        .column()
        .gap(space::MD)
        .padding(space::MD)
        .bg(p.surface_sunken)
        .corner_radii(radius::LG)
        .cross(Align::Stretch)
        .show(|frame| {
            // Sample the damped visual band gains so the response analyzer
            // curve morphs in physical lockstep with the 10 fader caps below.
            let mut visual_eq = *eq;
            for band in 0..EQ_BAND_COUNT {
                let slider_id = format!("{} Hz##settings-eq-band-{band}", EQ_BAND_LABELS[band]);
                visual_eq.bands_db[band] = peek_fader_visual(&slider_id, eq.bands_db[band]);
            }

            // Top analyzer window: dB scale rail + smooth vector response graph.
            let graph_w = (deck_inner_w - SCALE_RAIL_WIDTH - space::XS).max(160.0);
            response_analyzer_row(frame, &visual_eq, enabled, rta_bars, active_band, graph_w);

            // Bottom 10-band mixing console channel strips, left-aligned with
            // the analyzer via a matching scale rail (`dB / 0 / Hz`) so every
            // octave guide drops directly into its fader groove.
            frame.row().gap(space::XS).items_center().show(|frame| {
                frame
                    .column()
                    .width(SCALE_RAIL_WIDTH)
                    .height(FADER_HEIGHT + 40.0)
                    .padding_xy(0.0, space::XS)
                    .cross(Align::End)
                    .show(|frame| {
                        kit::text(frame, "dB", type_scale::MICRO, p.text_tertiary);
                        kit::fill(frame);
                        kit::text(frame, "0", type_scale::MICRO, p.text_tertiary);
                        kit::fill(frame);
                        kit::text(frame, "Hz", type_scale::MICRO, p.text_tertiary);
                    });

                frame
                    .row()
                    .flex(1.0)
                    .gap(BAND_COL_GAP)
                    .items_center()
                    .show(|frame| {
                        for band in 0..EQ_BAND_COUNT {
                            let mut gain = eq.bands_db[band];
                            let freq_label = EQ_BAND_LABELS[band];
                            let gain_text = format_gain_short(gain);
                            let dirty = gain.abs() >= 0.05;
                            let slider_id = format!("{freq_label} Hz##settings-eq-band-{band}");
                            let emphasis = prev_emphasis[band];
                            let strip_bg = p.console_strip_bg(emphasis);
                            let value_color = if enabled && (dirty || emphasis > 0.15) {
                                p.accent_ink
                            } else if enabled {
                                p.text_tertiary
                            } else {
                                p.text_tertiary.with_alpha(150)
                            };
                            let freq_color = if emphasis > 0.15 {
                                p.text
                            } else {
                                p.text_secondary
                            };

                            frame
                                .column()
                                .flex(1.0)
                                .gap(space::XS)
                                .padding_xy(0.0, space::XS)
                                .bg(strip_bg)
                                .corner_radii(radius::SM)
                                .cross(Align::Center)
                                .show(|frame| {
                                    if resettable_readout(
                                        frame,
                                        &format!("##settings-eq-band-reset-{band}"),
                                        &gain_text,
                                        value_color,
                                        dirty,
                                        language,
                                    ) {
                                        mutations.bands.push((band, 0.0));
                                    }

                                    let (fader_changed, fader_emph) = console_vertical_fader(
                                        frame,
                                        &slider_id,
                                        &mut gain,
                                        EQ_MIN_GAIN_DB,
                                        EQ_MAX_GAIN_DB,
                                        GAIN_STEP_DB,
                                        dirty,
                                        enabled,
                                        FADER_HEIGHT,
                                        strip_bg,
                                    );
                                    next_emphasis[band] = fader_emph;
                                    if fader_changed {
                                        mutations.bands.push((band, gain));
                                    }

                                    kit::text(frame, freq_label, type_scale::MICRO, freq_color);
                                });
                        }
                    });
            });
        });

    BAND_EMPHASIS.with_borrow_mut(|arr| {
        *arr = next_emphasis;
    });
}

// ---------------------------------------------------------------------------
// Frequency Response & Live RTA Vector Analyzer
// ---------------------------------------------------------------------------

fn response_analyzer_row(
    frame: &mut Frame,
    eq: &EqualizerSettings,
    enabled: bool,
    rta_bars: &[f32; RTA_BAR_COUNT],
    active_band: Option<usize>,
    graph_w: f32,
) {
    let p = palette();
    frame.row().gap(space::XS).items_center().show(|frame| {
        // Left quantitative dB scale rail (+12 / 0 / -12).
        frame
            .column()
            .width(SCALE_RAIL_WIDTH)
            .height(GRAPH_HEIGHT)
            .padding_xy(0.0, space::XS)
            .cross(Align::End)
            .show(|frame| {
                kit::text(frame, "+12", type_scale::MICRO, p.text_tertiary);
                kit::fill(frame);
                kit::text(frame, "0", type_scale::MICRO, p.text_secondary);
                kit::fill(frame);
                kit::text(frame, "-12", type_scale::MICRO, p.text_tertiary);
            });

        // Vector DisplayList viewport (cached & retained in thread-local storage).
        let fp = response_fingerprint(
            eq,
            enabled,
            rta_bars,
            active_band,
            graph_w,
            GRAPH_HEIGHT,
            &p,
        );
        RESPONSE_CACHE.with_borrow_mut(|cache| {
            let needs_rebuild = cache.as_ref().is_none_or(|entry| entry.fingerprint != fp);
            if needs_rebuild
                && let Ok(list) = build_response_display_list(
                    eq,
                    enabled,
                    rta_bars,
                    active_band,
                    graph_w,
                    GRAPH_HEIGHT,
                    CURVE_SAMPLES,
                    &p,
                )
            {
                let next_rev = cache.as_ref().map_or(1, |e| e.revision.wrapping_add(1));
                *cache = Some(CachedResponseList {
                    fingerprint: fp,
                    revision: next_rev,
                    list,
                });
                kit::mark_frame_dirty();
            }

            if let Some(entry) = cache.as_ref() {
                frame
                    .viewport(GRAPH_VIEWPORT_ID, Some(&entry.list), entry.revision)
                    .width(graph_w)
                    .height(GRAPH_HEIGHT)
                    .bg(p.console_display())
                    .corner_radii(radius::MD)
                    .show();
            } else {
                frame
                    .row()
                    .width(graph_w)
                    .height(GRAPH_HEIGHT)
                    .bg(p.console_display())
                    .corner_radii(radius::MD)
                    .show(|_| {});
            }
        });
    });
}

fn response_fingerprint(
    eq: &EqualizerSettings,
    enabled: bool,
    rta_bars: &[f32; RTA_BAR_COUNT],
    active_band: Option<usize>,
    width: f32,
    height: f32,
    p: &Palette,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(u64::from(enabled));
    mix(active_band.map_or(u64::MAX, |b| b as u64));
    mix(u64::from((width * 2.0).round() as u32));
    mix(u64::from((height * 2.0).round() as u32));
    mix(u64::from(p.console_display().raw()));
    mix(u64::from(p.console_curve_core(enabled).raw()));
    for &gain in &eq.bands_db {
        mix(u64::from((gain * 20.0).round() as i32 as u32));
    }
    // Quantize RTA bars to 1/128 steps so micro-jitter doesn't churn when idle.
    for &bar in rta_bars {
        mix(u64::from((bar.clamp(0.0, 1.0) * 128.0).round() as u32));
    }
    h
}

/// Records the studio frequency response analyzer into an `optics_gfx::DisplayList`:
/// - Horizontal dB grid (`+12 / +6 / 0 / -6 / -12`) & vertical octave guides
/// - Ambient live RTA spectrum backdrop
/// - Two-stop translucent curve-to-zero area wash
/// - Soft atmospheric glow halo + crisp anti-aliased continuous curve
/// - 10 interactive band nodes aligned with octave frequencies
#[allow(clippy::too_many_arguments, clippy::cast_precision_loss)]
fn build_response_display_list(
    eq: &EqualizerSettings,
    enabled: bool,
    rta_bars: &[f32; RTA_BAR_COUNT],
    active_band: Option<usize>,
    width: f32,
    height: f32,
    curve_samples: usize,
    p: &Palette,
) -> Result<DisplayList, optics_gfx::Error> {
    let mut enc = Encoder::new()?;
    // Zero horizontal inset so each octave band `k` (`31.25 * 2^k`) lands at
    // `(k + 0.5) / 10 * width`, dropping straight into fader `k` below.
    let pad_x = 0.0_f32;
    let pad_y = 12.0_f32;
    let plot_w = width.max(16.0);
    let plot_h = (height - pad_y * 2.0).max(16.0);
    let zero_y = pad_y + plot_h * 0.5;
    let half_plot_h = plot_h * 0.5;
    let log_ratio = (RESPONSE_MAX_HZ / RESPONSE_MIN_HZ).ln();

    let freq_to_x = |freq: f32| -> f32 {
        let t = ((freq / RESPONSE_MIN_HZ).ln() / log_ratio).clamp(0.0, 1.0);
        pad_x + t * plot_w
    };
    let db_to_y = |db: f32| -> f32 {
        let norm = (db / EQ_MAX_GAIN_DB).clamp(-1.0, 1.0);
        zero_y - norm * half_plot_h
    };

    // 1. Horizontal reference grid (+12, +6, 0 dB datum, -6, -12).
    let grid_color = p.console_grid().raw();
    let zero_color = p.console_zero_line().raw();
    for db in [-12.0_f32, -6.0, 6.0, 12.0] {
        let y = db_to_y(db).round();
        enc.fill_rect(pad_x, y, plot_w, 1.0, grid_color);
    }
    enc.fill_rect(pad_x, zero_y.round(), plot_w, 1.0, zero_color);

    // Subtle vertical octave guides (highlighting hovered/dragged band).
    let active_guide_color = p.accent.with_alpha(if enabled { 58 } else { 28 }).raw();
    for (band, &freq) in EQ_BAND_FREQUENCIES.iter().enumerate() {
        let x = freq_to_x(freq).round();
        let color = if active_band == Some(band) {
            active_guide_color
        } else {
            grid_color
        };
        enc.fill_rect(x, pad_y, 1.0, plot_h, color);
    }

    // 2. Ambient live RTA spectrum backdrop.
    let rta_color = p.console_rta_bar(enabled).raw();
    let bar_gap = 2.0_f32;
    let bar_w = ((plot_w - bar_gap * (RTA_BAR_COUNT as f32 - 1.0)) / RTA_BAR_COUNT as f32).max(1.5);
    let max_bar_h = plot_h * 0.78;
    for (i, &level) in rta_bars.iter().enumerate() {
        if level <= 0.005 {
            continue;
        }
        let bar_h = (level * max_bar_h).clamp(2.0, max_bar_h);
        let bar_x = pad_x + i as f32 * (bar_w + bar_gap);
        let bar_y = height - pad_y * 0.5 - bar_h;
        let bar_r = (bar_w * 0.5).min(bar_h * 0.5);
        enc.fill_rrect(
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            GfxCornerRadii::uniform(bar_r),
            0.0,
            rta_color,
        );
    }

    // 3. Sample the composite biquad frequency response curve.
    let samples = curve_samples.max(16);
    let mut points = Vec::with_capacity(samples);
    for i in 0..samples {
        let t = i as f32 / (samples - 1) as f32;
        let freq = RESPONSE_MIN_HZ * (log_ratio * t).exp();
        let db = DspChain::magnitude_response_db(freq, RESPONSE_SAMPLE_RATE, eq)
            .clamp(EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB);
        points.push((pad_x + t * plot_w, db_to_y(db)));
    }

    // 4. Three-stop translucent area wash between curve and 0 dB datum.
    let fill_near = p.console_curve_fill_near(enabled).raw();
    let fill_mid = p.console_curve_fill_mid(enabled).raw();
    let fill_far = p.console_curve_fill_far(enabled).raw();
    let col_w = (plot_w / (samples - 1) as f32) + 0.5;
    for &(x, y) in &points {
        let delta = y - zero_y;
        let mag = delta.abs();
        if mag < 0.75 {
            continue;
        }
        let near_h = mag * 0.34;
        let mid_h = mag * 0.34;
        let far_h = mag - near_h - mid_h;
        let cx = (x - col_w * 0.5).clamp(pad_x, pad_x + plot_w - col_w);
        if delta < 0.0 {
            // Boost (above 0 dB): brightest near curve, fading smoothly to 0 dB.
            enc.fill_rect(cx, y, col_w, near_h, fill_near);
            enc.fill_rect(cx, y + near_h, col_w, mid_h, fill_mid);
            enc.fill_rect(cx, y + near_h + mid_h, col_w, far_h, fill_far);
        } else {
            // Cut (below 0 dB): softest at 0 dB, brightest near curve.
            enc.fill_rect(cx, zero_y, col_w, far_h, fill_far);
            enc.fill_rect(cx, zero_y + far_h, col_w, mid_h, fill_mid);
            enc.fill_rect(cx, zero_y + far_h + mid_h, col_w, near_h, fill_near);
        }
    }

    // 5. Atmospheric glow halo + crisp smooth continuous curve.
    let glow = p.console_curve_glow(enabled);
    if glow.a() > 0 {
        stroke_smooth_polyline(&mut enc, &points, 6.0, glow.raw());
    }
    let core = p.console_curve_core(enabled).raw();
    stroke_smooth_polyline(&mut enc, &points, 2.0, core);

    // 6. 10 octave band nodes along the curve.
    let node_glow = p.console_curve_glow(enabled).raw();
    let subtle_node = p.console_curve_core(enabled).with_alpha(120).raw();
    for (band, &freq) in EQ_BAND_FREQUENCIES.iter().enumerate() {
        let db = DspChain::magnitude_response_db(freq, RESPONSE_SAMPLE_RATE, eq)
            .clamp(EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB);
        let x = freq_to_x(freq);
        let y = db_to_y(db);
        let is_hovered = active_band == Some(band);
        let is_dirty = eq.bands_db[band].abs() >= 0.05;

        if is_hovered {
            let halo = 13.0_f32;
            enc.fill_rrect(
                x - halo * 0.5,
                y - halo * 0.5,
                halo,
                halo,
                GfxCornerRadii::uniform(halo * 0.5),
                0.0,
                node_glow,
            );
            let dot = 6.5_f32;
            enc.fill_rrect(
                x - dot * 0.5,
                y - dot * 0.5,
                dot,
                dot,
                GfxCornerRadii::uniform(dot * 0.5),
                0.0,
                core,
            );
        } else if is_dirty {
            let halo = 9.5_f32;
            if glow.a() > 0 {
                enc.fill_rrect(
                    x - halo * 0.5,
                    y - halo * 0.5,
                    halo,
                    halo,
                    GfxCornerRadii::uniform(halo * 0.5),
                    0.0,
                    node_glow,
                );
            }
            let dot = 5.0_f32;
            enc.fill_rrect(
                x - dot * 0.5,
                y - dot * 0.5,
                dot,
                dot,
                GfxCornerRadii::uniform(dot * 0.5),
                0.0,
                core,
            );
        } else {
            let dot = 3.5_f32;
            enc.fill_rrect(
                x - dot * 0.5,
                y - dot * 0.5,
                dot,
                dot,
                GfxCornerRadii::uniform(dot * 0.5),
                0.0,
                subtle_node,
            );
        }
    }

    enc.finish()
}

/// Draws a smooth anti-aliased polyline using rotated rounded-capsule segments.
fn stroke_smooth_polyline(enc: &mut Encoder, points: &[(f32, f32)], thickness: f32, color: u32) {
    let r = thickness * 0.5;
    let radii = GfxCornerRadii::uniform(r);
    for pair in points.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy);
        if len < 0.05 {
            continue;
        }
        let angle = dy.atan2(dx);
        enc.save();
        enc.translate(x0, y0);
        enc.rotate(angle);
        enc.fill_rrect(-r, -r, len + thickness, thickness, radii, 0.0, color);
        enc.restore();
    }
}

// ---------------------------------------------------------------------------
// Bipolar Mixing Console Faders (native Optics interaction + studio visuals)
// ---------------------------------------------------------------------------

/// Vertical bipolar mixing console fader:
/// - Delegates pointer drag, click-to-jump, keyboard arrows, and accessibility
///   to `frame.slider_with` (Optics sliders never intercept scroll wheel events).
/// - Paints a tonal slot, flanking dB tick marks, center-out bipolar
///   accent glow, and a rounded-rectangular fader cap with etched center line.
#[allow(clippy::too_many_arguments)]
fn console_vertical_fader(
    frame: &mut Frame,
    slider_label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    dirty: bool,
    enabled: bool,
    height: f32,
    backdrop: Color,
) -> (bool, f32) {
    let p = palette();
    let box_w = 28.0_f32;
    let cap_w = 22.0_f32;
    let cap_h = FADER_CAP_TRAVEL_EXTENT;
    let slot_w = 4.0_f32;
    let travel = (height - cap_h).max(1.0);
    let half_cap = cap_h * 0.5;
    let span = (max - min).max(f32::EPSILON);
    let stack_id = format!("{slider_label}-stack");

    let prev_value = *value;
    let mut changed = false;
    let mut emphasis = 0.0_f32;
    frame
        .row()
        .id(&stack_id)
        .width(box_w)
        .height(height)
        .show(|frame| {
            frame.stack().width(box_w).height(height).show(|frame| {
                // Layer 0: Native Optics vertical slider (continuous drag so we
                // can apply a smooth magnetic 0 dB center detent without jitter).
                frame.size_next(box_w, height);
                let raw_changed = frame.slider_with(
                    slider_label,
                    value,
                    min,
                    max,
                    &SliderOpts {
                        step: 0.0,
                        vertical: true,
                    },
                );
                let resp = frame.response();
                emphasis = resp.hover_t.max(resp.active_t);
                let focus_visible = resp.focus_visible;

                if raw_changed {
                    if resp.pressed {
                        *value = apply_magnetic_detent(
                            *value,
                            0.0,
                            min,
                            max,
                            step,
                            detent_radius_for_span(span),
                        );
                    } else {
                        *value = quantize_keyboard_slider(*value, prev_value, 0.0, min, max, step);
                    }
                    changed = (*value - prev_value).abs() > 0.001;
                }

                let (visual_val, _) = step_fader_visual(slider_label, *value, span);

                let ratio = ((visual_val - min) / span).clamp(0.0, 1.0);
                let neutral_ratio = ((0.0 - min) / span).clamp(0.0, 1.0);
                let cap_top = (1.0 - ratio) * travel;
                let cap_center_y = cap_top + half_cap;
                let zero_y = (1.0 - neutral_ratio) * travel + half_cap;
                let is_neutral = value.abs() < step.max(0.01) * 0.1;
                let at_detent = is_neutral && emphasis > 0.15;

                // Layer 1: Opaque backdrop masking the default white slider skin.
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .bg(backdrop)
                    .show(|_| {});

                // Layer 2: Flanking dB scale tick marks (+12, +6, 0 datum, -6, -12).
                let tick_positions = [
                    (half_cap, false),
                    (half_cap + travel * 0.25, false),
                    (zero_y, true),
                    (half_cap + travel * 0.75, false),
                    (height - half_cap, false),
                ];
                for (y, major) in tick_positions {
                    let tick_w = if major { 6.0 } else { 3.0 };
                    let tick_color = if major && at_detent && enabled {
                        p.accent.lerp(p.accent_ink, 0.35)
                    } else {
                        p.console_fader_tick(major)
                    };
                    frame.column().width(box_w).height(height).show(|frame| {
                        let top = (y - 0.5).max(0.0);
                        if top > 0.0 {
                            frame.spacer(top);
                        }
                        frame
                            .row()
                            .width(box_w)
                            .height(1.0)
                            .items_center()
                            .show(|frame| {
                                frame.spacer(1.0);
                                frame
                                    .row()
                                    .width(tick_w)
                                    .height(1.0)
                                    .bg(tick_color)
                                    .show(|_| {});
                                kit::fill(frame);
                                frame
                                    .row()
                                    .width(tick_w)
                                    .height(1.0)
                                    .bg(tick_color)
                                    .show(|_| {});
                                frame.spacer(1.0);
                            });
                    });
                }

                // Layer 3: Centered tonal fader groove.
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .cross(Align::Center)
                    .show(|frame| {
                        frame.spacer(half_cap);
                        frame
                            .row()
                            .width(slot_w)
                            .height(travel)
                            .bg(p.console_fader_slot())
                            .corner_radii(radius::PILL)
                            .show(|_| {});
                    });

                // Layer 4: Bipolar center-zero accent fill.
                let fill_top = cap_center_y.min(zero_y);
                let fill_h = (cap_center_y - zero_y).abs();
                if fill_h > 0.75 {
                    let fill_color = p.console_fader_fill(enabled, emphasis);
                    frame
                        .column()
                        .width(box_w)
                        .height(height)
                        .cross(Align::Center)
                        .show(|frame| {
                            if fill_top > 0.0 {
                                frame.spacer(fill_top);
                            }
                            frame
                                .row()
                                .width(slot_w)
                                .height(fill_h)
                                .bg(fill_color)
                                .corner_radii(radius::PILL)
                                .show(|_| {});
                        });
                }

                // Layer 5: Hardware console fader cap with etched center hairline
                // (+ borderless tonal focus halo when keyboard-focused).
                let cap_color = p.console_fader_cap(emphasis);
                let line_color = p.console_fader_cap_line(
                    dirty || focus_visible,
                    enabled,
                    emphasis.max(if focus_visible { 0.8 } else { 0.0 }),
                );
                frame
                    .column()
                    .width(box_w)
                    .height(height)
                    .cross(Align::Center)
                    .show(|frame| {
                        let halo_pad = if focus_visible { 2.0 } else { 0.0 };
                        let top = (cap_top - halo_pad).max(0.0);
                        if top > 0.0 {
                            frame.spacer(top);
                        }
                        let cap_body = |frame: &mut Frame| {
                            frame
                                .row()
                                .width(cap_w)
                                .height(cap_h)
                                .items_center()
                                .cross(Align::Center)
                                .bg(cap_color)
                                .corner_radii(radius::XS)
                                .show(|frame| {
                                    kit::fill(frame);
                                    frame
                                        .row()
                                        .width(12.0)
                                        .height(2.0)
                                        .bg(line_color)
                                        .corner_radii(radius::PILL)
                                        .show(|_| {});
                                    kit::fill(frame);
                                });
                        };
                        if focus_visible {
                            frame
                                .row()
                                .padding(halo_pad)
                                .bg(p.console_fader_focus_halo())
                                .corner_radii(radius::SM)
                                .show(cap_body);
                        } else {
                            cap_body(frame);
                        }
                    });
            });
        });

    (changed, emphasis)
}

// ---------------------------------------------------------------------------
// Shared micro-controls & formatting
// ---------------------------------------------------------------------------

/// Compact value readout that snaps back to default on click when non-neutral,
/// registering a delayed tooltip so users discover the click-to-reset affordance.
/// Always emits a single positional outer row so toggling `clickable` never
/// shifts sibling container sequence IDs (preserving active slider drags).
fn resettable_readout(
    frame: &mut Frame,
    id: &str,
    label: &str,
    color: Color,
    clickable: bool,
    language: Language,
) -> bool {
    let mut clicked = false;
    frame.row().height(16.0).items_center().show(|frame| {
        if !clickable {
            kit::text(frame, label, type_scale::MICRO, color);
            return;
        }
        let p = palette();
        let motion = frame.motion(id);
        let bg = Color::TRANSPARENT.lerp(p.hover, motion.hover_t);
        let (resp, ()) = frame
            .row()
            .id_label(id, label)
            .height(16.0)
            .padding_xy(space::XXS, 0.0)
            .items_center()
            .bg(bg)
            .corner_radii(radius::XS)
            .show(|frame| {
                kit::text(frame, label, type_scale::MICRO, color);
            });
        kit::track_tooltip(
            id,
            text(language, Key::ResetToDefault),
            resp.rect,
            resp.hovered,
            resp.clicked,
        );
        clicked = resp.clicked;
    });
    clicked
}

fn preset_label(language: Language, preset: EqualizerPreset) -> &'static str {
    let key = match preset {
        EqualizerPreset::Flat => Key::EqPresetFlat,
        EqualizerPreset::BassBoost => Key::EqPresetBassBoost,
        EqualizerPreset::Vocal => Key::EqPresetVocal,
        EqualizerPreset::Electronic => Key::EqPresetElectronic,
        EqualizerPreset::Acoustic => Key::EqPresetAcoustic,
        EqualizerPreset::Rock => Key::EqPresetRock,
        EqualizerPreset::Classical => Key::EqPresetClassical,
        EqualizerPreset::LateNight => Key::EqPresetLateNight,
        EqualizerPreset::Custom => Key::EqPresetCustom,
    };
    text(language, key)
}

fn format_gain_short(gain_db: f32) -> String {
    if gain_db.abs() < 0.05 {
        "0".to_owned()
    } else if (gain_db.fract()).abs() < 0.05 {
        format!("{gain_db:+.0}")
    } else {
        format!("{gain_db:+.1}")
    }
}

fn format_gain_db(gain_db: f32) -> String {
    if gain_db.abs() < 0.05 {
        "0.0 dB".to_owned()
    } else {
        format!("{gain_db:+.1} dB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_widgets::Appearance;
    use std::time::Duration;

    #[test]
    fn octave_frequencies_align_with_fader_centers() {
        let log_ratio = (RESPONSE_MAX_HZ / RESPONSE_MIN_HZ).ln();
        for (band, &freq) in EQ_BAND_FREQUENCIES.iter().enumerate() {
            let t = (freq / RESPONSE_MIN_HZ).ln() / log_ratio;
            #[allow(clippy::cast_precision_loss)]
            let expected = (band as f32 + 0.5) / (EQ_BAND_COUNT as f32);
            assert!(
                (t - expected).abs() < 0.002,
                "band {band} ({freq} Hz) mapped to {t}, expected {expected}"
            );
        }
    }

    #[test]
    fn console_spectrum_attacks_smoothly_and_settles_to_idle() {
        let mut state = ConsoleSpectrumState::default();
        let t0 = Instant::now();
        let hot = [0.85_f32; 32];

        let (active, changed) = state.step(&hot, true, t0);
        assert!(active && changed);
        assert!(state.bars[0] > 0.15);

        // Once paused, bars decay smoothly to exact zero and stop requesting frames.
        let mut t = t0;
        let mut still_animating = true;
        let mut last_changed = false;
        for _ in 0..180 {
            t += Duration::from_millis(16);
            let (anim, dirty) = state.step(&hot, false, t);
            still_animating = anim;
            last_changed = dirty;
            if !still_animating {
                break;
            }
        }
        assert!(!still_animating, "spectrum must settle to idle after pause");
        assert!(
            last_changed,
            "final settling frame must report changed so the last bar is erased"
        );
        assert!(state.bars.iter().all(|&b| b == 0.0));
        // Subsequent idle step produces neither animation nor frame damage.
        t += Duration::from_millis(16);
        assert_eq!(state.step(&hot, false, t), (false, false));
    }

    #[test]
    fn response_display_list_records_cleanly_in_dark_and_light() {
        let eq = EqualizerSettings::from_preset(EqualizerPreset::BassBoost);
        let rta = [0.4_f32; RTA_BAR_COUNT];
        for appearance in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(appearance, [90, 210, 190]);
            let list = build_response_display_list(
                &eq,
                true,
                &rta,
                Some(0),
                640.0,
                GRAPH_HEIGHT,
                CURVE_SAMPLES,
                &p,
            )
            .expect("response display list should record cleanly");
            assert!(
                list.command_count() > 80,
                "expected grid, RTA, fill, glow, curve, and band nodes in display list"
            );
        }
    }

    #[test]
    fn console_faders_respond_to_pointer_drag_through_visual_stack() {
        use optics_ui::{Input, MouseButton, Ui};

        let mut ui = Ui::headless().expect("create headless ui");
        let p = Palette::new(Appearance::Dark, [90, 210, 190]);
        let mut vert_val = 0.0_f32;
        let mut horiz_val = 0.0_f32;

        let mut run = |input: &Input, v: &mut f32, h: &mut f32| {
            ui.frame(input, |frame| {
                frame.column().width(260.0).gap(space::SM).show(|frame| {
                    console_vertical_fader(
                        frame,
                        "Band 31##test-vert",
                        v,
                        EQ_MIN_GAIN_DB,
                        EQ_MAX_GAIN_DB,
                        GAIN_STEP_DB,
                        false,
                        true,
                        120.0,
                        p.surface_sunken,
                    );
                    kit::slider(
                        frame,
                        "Preamp##test-horiz",
                        h,
                        EQ_MIN_GAIN_DB,
                        EQ_MAX_GAIN_DB,
                        200.0,
                        FaderOpts {
                            step: GAIN_STEP_DB,
                            neutral: Some(0.0),
                            active_value: false,
                            enabled: true,
                            backdrop: p.surface,
                        },
                    );
                });
            });
            let snap = ui.snapshot().expect("snapshot fader frame");
            ui.activate(&snap).expect("activate fader frame");
        };

        // Frame 1: settle layout rects.
        let settle = Input::new((320.0, 220.0), 1.0 / 60.0);
        run(&settle, &mut vert_val, &mut horiz_val);

        // Frame 2: press near top of the vertical fader (x=14, y=20) -> boost > +4 dB.
        let mut drag_vert = Input::new((320.0, 220.0), 1.0 / 60.0);
        drag_vert.set_cursor(14.0, 20.0);
        drag_vert.set_mouse_down(MouseButton::Left, true);
        drag_vert.set_mouse_pressed(MouseButton::Left, true);
        run(&drag_vert, &mut vert_val, &mut horiz_val);
        assert!(
            vert_val > 4.0,
            "vertical console fader should boost on upper drag, got {vert_val}"
        );

        // Release mouse, then press near right side of the horizontal fader (x=175, y=139).
        let mut release = Input::new((320.0, 220.0), 1.0 / 60.0);
        release.set_mouse_released(MouseButton::Left, true);
        run(&release, &mut vert_val, &mut horiz_val);

        let mut drag_horiz = Input::new((320.0, 220.0), 1.0 / 60.0);
        drag_horiz.set_cursor(175.0, 139.0);
        drag_horiz.set_mouse_down(MouseButton::Left, true);
        drag_horiz.set_mouse_pressed(MouseButton::Left, true);
        run(&drag_horiz, &mut vert_val, &mut horiz_val);
        assert!(
            horiz_val > 4.0,
            "horizontal console fader should boost on right-side drag, got {horiz_val}"
        );
    }

    #[test]
    fn magnetic_detent_snaps_near_neutral_and_reaches_endpoints() {
        let detent = detent_radius_for_span(EQ_MAX_GAIN_DB - EQ_MIN_GAIN_DB);
        assert_eq!(
            apply_magnetic_detent(
                0.5,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB,
                detent
            ),
            0.0
        );
        assert_eq!(
            apply_magnetic_detent(
                -0.6,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB,
                detent
            ),
            0.0
        );
        assert_eq!(
            apply_magnetic_detent(
                12.0,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB,
                detent
            ),
            12.0
        );
        assert_eq!(
            apply_magnetic_detent(
                -12.0,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB,
                detent
            ),
            -12.0
        );
        let past_detent = apply_magnetic_detent(
            2.0,
            0.0,
            EQ_MIN_GAIN_DB,
            EQ_MAX_GAIN_DB,
            GAIN_STEP_DB,
            detent,
        );
        assert!(past_detent > 0.0 && past_detent < 2.0);
    }

    #[test]
    fn console_deck_drag_survives_crossing_zero_repeatedly() {
        use optics_ui::{Input, MouseButton, Ui};

        let mut ui = Ui::headless().expect("create headless ui");
        let mut eq = EqualizerSettings::default();
        let rta = [0.0_f32; RTA_BAR_COUNT];

        let deck_inner_w = 500.0_f32;
        let deck_outer_w = deck_inner_w + space::MD * 2.0;

        let mut step_frame = |input: &Input, eq: &mut EqualizerSettings| {
            let mut mutations = EffectsMutation::default();
            ui.frame(input, |frame| {
                frame
                    .column()
                    .width(deck_outer_w)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        console_deck(
                            frame,
                            eq,
                            true,
                            &rta,
                            deck_inner_w,
                            Language::English,
                            &mut mutations,
                        );
                    });
            });
            let snap = ui.snapshot().expect("snapshot deck frame");
            ui.activate(&snap).expect("activate deck frame");
            for (band, gain) in mutations.bands {
                eq.set_band(band, gain);
            }
        };

        // Frame 1: settle layout geometry.
        let settle = Input::new((640.0, 420.0), 1.0 / 60.0);
        step_frame(&settle, &mut eq);

        // Bank width: 500 - 24 (scale rail) - 4 (gap) = 472; 10 cols + 9*2px gaps => col_w = 45.4.
        // Band 0 fader center x: deck_pad(12) + scale_rail(24) + gap(4) + col_w/2(22.7) ≈ 63.
        // Fader top y: deck_pad(12) + graph(112) + gap(12) + col_pad(4) + readout(16) + gap(4) = 160.
        // Fader center (0 dB) y ≈ 160 + 74 = 234.
        let x = 63.0_f32;
        let y_mid = 234.0_f32;

        // Press at center (0 dB).
        let mut press = Input::new((640.0, 420.0), 1.0 / 60.0);
        press.set_cursor(x, y_mid);
        press.set_mouse_down(MouseButton::Left, true);
        press.set_mouse_pressed(MouseButton::Left, true);
        step_frame(&press, &mut eq);

        // Continuous drag (mouse stays down, never pressed again):
        // up into boost (+0.5 then higher), back through 0, into cut (-6), then back to boost.
        let drag_waypoints = [
            y_mid - 16.0, // breaks out of 0 dB detent -> flips dirty false -> true
            y_mid - 48.0, // strong boost (> +4 dB)
            y_mid,        // back into 0 dB detent -> flips dirty true -> false
            y_mid + 48.0, // strong cut (< -4 dB)
            y_mid - 36.0, // back into boost (> +3 dB)
        ];
        let mut seen_boost_1 = false;
        let mut seen_zero = false;
        let mut seen_cut = false;
        let mut seen_boost_2 = false;

        for (step_idx, &target_y) in drag_waypoints.iter().enumerate() {
            let mut drag = Input::new((640.0, 420.0), 1.0 / 60.0);
            drag.set_cursor(x, target_y);
            drag.set_mouse_down(MouseButton::Left, true);
            step_frame(&drag, &mut eq);
            let g = eq.bands_db[0];
            match step_idx {
                1 => seen_boost_1 = g > 4.0,
                2 => seen_zero = g.abs() < 0.05,
                3 => seen_cut = g < -4.0,
                4 => seen_boost_2 = g > 3.0,
                _ => {}
            }
        }

        assert!(seen_boost_1, "drag must continue smoothly past +0.5 dB");
        assert!(seen_zero, "drag must snap cleanly into 0 dB detent");
        assert!(
            seen_cut,
            "drag must not get stuck at 0 dB when moving into cut"
        );
        assert!(
            seen_boost_2,
            "drag must keep following when crossing 0 dB again"
        );
        assert_eq!(
            eq.preset,
            EqualizerPreset::Custom,
            "manual drag must stay Custom and never auto-light presets"
        );
    }

    #[test]
    fn keyboard_quantize_steps_cleanly_and_preserves_home_end() {
        assert_eq!(
            quantize_keyboard_slider(1.2, 0.0, 0.0, EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB, GAIN_STEP_DB),
            0.5
        );
        assert_eq!(
            quantize_keyboard_slider(-1.2, 0.0, 0.0, EQ_MIN_GAIN_DB, EQ_MAX_GAIN_DB, GAIN_STEP_DB),
            -0.5
        );
        assert_eq!(
            quantize_keyboard_slider(
                EQ_MIN_GAIN_DB,
                0.0,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB
            ),
            EQ_MIN_GAIN_DB
        );
        assert_eq!(
            quantize_keyboard_slider(
                EQ_MAX_GAIN_DB,
                0.0,
                0.0,
                EQ_MIN_GAIN_DB,
                EQ_MAX_GAIN_DB,
                GAIN_STEP_DB
            ),
            EQ_MAX_GAIN_DB
        );
    }

    #[test]
    fn rta_frame_lifecycle_deduplicates_marks_animating_and_resets_on_close() {
        let sandbox = tempfile::tempdir().expect("tempdir");
        let store = wavora_app::PersistenceStore::at(
            sandbox.path().join("config.toml"),
            sandbox.path().join("state.toml"),
            sandbox.path().join("user.toml"),
        );
        let mut app = App::new(
            wavora_app::AppConfig::default(),
            wavora_app::AppState::default(),
            wavora_app::UserData::default(),
            store,
            &[],
            wavora_visuals::SharedVisualState::default(),
        )
        .expect("create sandbox app");
        app.view = wavora_app::View::Library;
        app.playback_state = wavora_domain::PlaybackState::Playing;

        // Clear any leftover UI latches from other tests on this thread.
        let _ = kit::take_animations_pending();
        let _ = kit::take_frame_dirty();

        // Simulate an active EQ frame with non-zero RTA bars.
        CONSOLE_SPECTRUM.with_borrow_mut(|state| {
            state.bars[0] = 0.5;
            state.last_tick = Some(Instant::now());
            state.sampled_this_frame = false;
        });

        begin_frame();
        let first = sample_console_spectrum(&mut app);
        let second = sample_console_spectrum(&mut app);
        assert_eq!(
            first, second,
            "multiple RTA reads in one frame must return the same deduplicated bars"
        );
        assert!(
            kit::take_animations_pending(),
            "active or decaying RTA bars must latch UI animation pending so the runner presents"
        );
        assert!(
            kit::take_frame_dirty(),
            "active RTA bars must also mark the current UI frame dirty"
        );
        end_frame();

        // Final decay-to-zero frame: bar crosses the 0.004 snap threshold while paused.
        // Must mark `frame_dirty` (so the final erasure frame presents!) without
        // requesting another streaming animation frame.
        app.playback_state = wavora_domain::PlaybackState::Paused;
        CONSOLE_SPECTRUM.with_borrow_mut(|state| {
            state.bars[0] = 0.005;
            state.last_tick = Instant::now().checked_sub(std::time::Duration::from_millis(50));
            state.sampled_this_frame = false;
        });
        begin_frame();
        let settled = sample_console_spectrum(&mut app);
        assert_eq!(settled[0], 0.0);
        assert!(
            !kit::take_animations_pending(),
            "settled RTA bars must stop streaming so the host returns to idle"
        );
        assert!(
            kit::take_frame_dirty(),
            "final decay-to-zero frame must still mark UI frame dirty so no ghost bar remains"
        );
        end_frame();

        // Next frame without sampling (Settings -> SFX not rendered): clears retained RTA bars.
        begin_frame();
        end_frame();
        CONSOLE_SPECTRUM.with_borrow(|state| {
            assert_eq!(
                state.bars, [0.0; RTA_BAR_COUNT],
                "leaving Settings -> SFX must clear retained RTA bars so returning never flashes stale data"
            );
        });
    }
}
