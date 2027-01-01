//! Studio console audio effects (SFX): live frequency response analyzer with
//! ambient RTA spectrum backdrop, 15-band bipolar console faders, lightweight
//! preset rail, and precision preamp / stereo-width / limiter controls.
//!
//! Rendered inside the dedicated Settings → SFX page ([`sfx_equalizer_body`], etc.).

mod analyzer;

use std::cell::RefCell;
use std::time::Instant;

use super::kit::{
    self, FADER_CAP_TRAVEL_EXTENT, FaderOpts, Tone, apply_magnetic_detent, detent_radius_for_span,
    peek_fader_visual, quantize_keyboard_slider, step_fader_visual,
};
use super::*;
use crate::ui_widgets::Palette;
use crate::ui_widgets::tokens::analyzer::HEIGHT as GRAPH_HEIGHT;
use analyzer::{Chart, Live};
use portico_app::ui::SliderOpts;
use wavora_domain::{
    AudioEffects, DEFAULT_STEREO_WIDTH, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES, EQ_BAND_LABELS,
    EQ_MAX_GAIN_DB, EQ_MIN_GAIN_DB, EqualizerPreset, EqualizerSettings, MAX_STEREO_WIDTH,
    MIN_STEREO_WIDTH,
};
use wavora_media::ANALYZER_BANDS;

const FADER_HEIGHT: f32 = 148.0;
const SCALE_RAIL_WIDTH: f32 = 24.0;

const GRAPH_VIEWPORT_IDS: [&str; 2] = ["eq-settings-graph", "eq-settings-graph-high"];

const GAIN_STEP_DB: f32 = 0.5;
const STEREO_WIDTH_STEP: f32 = 0.05;

// ---------------------------------------------------------------------------
// Live RTA spectrum ballistics (ambient studio backdrop)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ConsoleSpectrumState {
    levels: [f32; ANALYZER_BANDS],
    last_tick: Option<Instant>,
    sampled_this_frame: bool,
}

impl Default for ConsoleSpectrumState {
    fn default() -> Self {
        Self {
            levels: [0.0; ANALYZER_BANDS],
            last_tick: None,
            sampled_this_frame: false,
        }
    }
}

impl ConsoleSpectrumState {
    /// Steps the RTA envelope with fast attack and smooth release.
    /// Returns `(still_animating, changed_this_frame)` so callers can keep
    /// streaming while levels move and still present the final settling frame
    /// that erases the last decaying sliver to zero.
    fn step(
        &mut self,
        spectrum: &[f32; ANALYZER_BANDS],
        is_playing: bool,
        now: Instant,
    ) -> (bool, bool) {
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
            .min(1.0);
        self.last_tick = Some(now);

        // Time constants in seconds. Paused playback falls below the visible
        // threshold in ~500 ms even from full scale.
        let attack = 1.0 - (-dt / 0.050).exp();
        let release = 1.0 - (-dt / if is_playing { 0.280 } else { 0.090 }).exp();
        let mut active = false;
        let mut changed = false;

        for (level, &raw) in self.levels.iter_mut().zip(spectrum) {
            let prev = *level;
            let target = if is_playing && raw.is_finite() {
                raw.clamp(0.0, 1.0).powf(0.82)
            } else {
                0.0
            };
            let rate = if target >= *level { attack } else { release };
            *level += (target - *level) * rate;
            if *level <= 0.004 && target <= 0.004 {
                *level = 0.0;
            }
            if (*level - prev).abs() > f32::EPSILON {
                changed = true;
            }
            if *level > 0.004 || target > 0.004 {
                active = true;
            }
        }
        (active, changed)
    }
}

thread_local! {
    static CONSOLE_SPECTRUM: RefCell<ConsoleSpectrumState> =
        RefCell::new(ConsoleSpectrumState::default());
    static RESPONSE_CACHE: RefCell<[Option<analyzer::CachedChart>; 2]> = const { RefCell::new([None,None]) };
    /// Retained per-band hover/drag emphasis captured directly from each
    /// fader's real `Response` (avoids any ID-hash mismatch with `frame.motion`).
    static BAND_EMPHASIS: RefCell<[f32; EQ_BAND_COUNT]> =
        const { RefCell::new([0.0; EQ_BAND_COUNT]) };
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

/// Clears retained RTA envelopes whenever Settings → SFX was not rendered
/// this frame so returning later starts cleanly from zero instead of flashing
/// stale phantom levels.
pub(super) fn end_frame() {
    CONSOLE_SPECTRUM.with_borrow_mut(|state| {
        if !state.sampled_this_frame {
            state.levels = [0.0; ANALYZER_BANDS];
            state.last_tick = None;
            BAND_EMPHASIS.with_borrow_mut(|arr| arr.fill(0.0));
        }
    });
}

/// Advances the ambient console RTA spectrum from live audio features and
/// marks UI animation pending while levels are active or decaying.
///
/// Deduplicated per UI frame so multiple reads in one build never double-step
/// the ballistics.
pub(super) fn sample_console_spectrum(app: &mut App) -> [f32; ANALYZER_BANDS] {
    let is_playing = app.playback_state.is_playing();
    let features = app.live_audio_features();
    let now = Instant::now();
    let (levels, animating, changed) = CONSOLE_SPECTRUM.with_borrow_mut(|state| {
        if state.sampled_this_frame {
            return (state.levels, false, false);
        }
        state.sampled_this_frame = true;
        let (anim, dirty) = state.step(&features.analyzer_levels(), is_playing, now);
        (state.levels, anim, dirty)
    });
    if animating {
        kit::mark_animation_pending();
    } else if changed {
        kit::mark_frame_dirty();
    }
    levels
}

// ---------------------------------------------------------------------------
// Settings → SFX page components
// ---------------------------------------------------------------------------

/// Renders the studio 15-band equalizer console (lightweight preset rail +
/// live frequency response analyzer + 15-band bipolar fader bank) inside the
/// Settings → SFX card.
pub(super) fn sfx_equalizer_body(
    frame: &mut Frame,
    effects: &AudioEffects,
    spectrum: &[f32; ANALYZER_BANDS],
    sample_rate: u32,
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
        spectrum,
        sample_rate,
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
            // Latin and CJK fallback faces can have different line heights.
            // Give both faders identical rows above and below the slider.
            frame
                .row()
                .height(control::XS)
                .items_center()
                .show(|frame| {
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
            frame
                .row()
                .height(control::XS)
                .items_center()
                .show(|frame| {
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
        p.selected_fill(motion.hover_t, motion.active_t)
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
// Unified Console Deck (Frequency Response Analyzer + 15-Band Fader Bank)
// ---------------------------------------------------------------------------

fn console_deck(
    frame: &mut Frame,
    eq: &EqualizerSettings,
    enabled: bool,
    spectrum: &[f32; ANALYZER_BANDS],
    sample_rate: u32,
    deck_inner_w: f32,
    language: Language,
    mutations: &mut EffectsMutation,
) {
    let p = palette();

    // Read last-frame per-band hover/drag emphasis captured directly from each
    // fader's real `Response` so the analyzer highlights the active band node.
    let prev_emphasis = BAND_EMPHASIS.with_borrow(|arr| *arr);
    let mut next_emphasis = [0.0_f32; EQ_BAND_COUNT];

    frame
        .column()
        .gap(space::MD)
        .padding(space::MD)
        .bg(p.console_deck())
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
            let strips = if graph_w
                < crate::ui_widgets::tokens::analyzer::STRIP_MIN * EQ_BAND_COUNT as f32
            {
                EQ_BAND_COUNT.div_ceil(2)
            } else {
                EQ_BAND_COUNT
            };
            for (row, first) in (0..EQ_BAND_COUNT).step_by(strips).enumerate() {
                let end = (first + strips).min(EQ_BAND_COUNT);
                let chart = Chart {
                    eq: visual_eq,
                    enabled,
                    width: graph_w,
                    first,
                    count: end - first,
                    sample_rate: if sample_rate == 0 {
                        48_000
                    } else {
                        sample_rate
                    },
                    palette: p,
                };
                let live = Live {
                    levels: *spectrum,
                    emphasis: prev_emphasis,
                };
                response_analyzer_row(frame, chart, live, row);

                // Bottom 15-band mixing console channel strips, left-aligned with
                // the analyzer via a matching scale rail (`dB / 0 / Hz`) so every
                // band guide drops directly into its fader groove.
                frame.row().gap(space::XS).items_center().show(|frame| {
                    frame
                        .column()
                        .width(SCALE_RAIL_WIDTH)
                        .height(FADER_HEIGHT + 40.0)
                        .padding_xy(0.0, space::XS)
                        .cross(Align::End)
                        .show(|frame| {
                            kit::text(frame, "dB", type_scale::MICRO, p.text_secondary);
                            kit::fill(frame);
                            kit::text(frame, "0", type_scale::MICRO, p.text_secondary);
                            kit::fill(frame);
                            kit::text(frame, "Hz", type_scale::MICRO, p.text_secondary);
                        });

                    frame.row().flex(1.0).gap(0.0).items_center().show(|frame| {
                        for band in first..end {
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
                                p.text_secondary
                            } else {
                                p.text_tertiary
                            };
                            let freq_color = if enabled && emphasis > 0.15 {
                                p.accent_ink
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
            }
        });

    // Faders are laid out after the analyzer. Present the final focus
    // transition even when playback is paused and no other animation runs.
    if prev_emphasis
        .iter()
        .zip(next_emphasis)
        .any(|(old, new)| (old - new).abs() > f32::EPSILON)
    {
        BAND_EMPHASIS.set(next_emphasis);
        kit::mark_animation_pending();
    }
}

// ---------------------------------------------------------------------------
// Frequency Response & Live RTA Vector Analyzer
// ---------------------------------------------------------------------------

fn response_analyzer_row(frame: &mut Frame, chart: Chart, live: Live, row: usize) {
    let p = chart.palette;
    let graph_w = chart.width;
    frame.row().gap(space::XS).items_center().show(|frame| {
        // Left quantitative dB scale rail (+12 / 0 / -12).
        frame
            .column()
            .width(SCALE_RAIL_WIDTH)
            .height(GRAPH_HEIGHT)
            .padding_xy(0.0, space::XS)
            .cross(Align::End)
            .show(|frame| {
                kit::text(frame, "+12", type_scale::MICRO, p.text_secondary);
                kit::fill(frame);
                kit::text(frame, "0", type_scale::MICRO, p.text_secondary);
                kit::fill(frame);
                kit::text(frame, "-12", type_scale::MICRO, p.text_secondary);
            });

        // Vector DisplayList viewport (cached & retained in thread-local storage).
        RESPONSE_CACHE.with_borrow_mut(|caches| {
            let cache = &mut caches[row];
            match analyzer::update(cache, chart, live) {
                Ok(true) => kit::mark_frame_dirty(),
                Ok(false) => {}
                // Never display a stale gain curve if recording fails.
                Err(_) => *cache = None,
            }
            if let Some(entry) = cache.as_ref() {
                frame
                    .viewport(GRAPH_VIEWPORT_IDS[row], Some(&entry.list), entry.revision)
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

// ---------------------------------------------------------------------------
// Bipolar Mixing Console Faders (native Optics interaction + studio visuals)
// ---------------------------------------------------------------------------

/// Vertical bipolar mixing console fader:
/// - Delegates pointer drag, click-to-jump, keyboard arrows, and accessibility
///   to `frame.slider_with` (Optics sliders never intercept scroll wheel events).
/// - Paints a tonal slot, flanking dB tick marks, center-out bipolar
///   accent glow, and a rounded-rectangular fader cap with etched center line.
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
                if resp.focused {
                    kit::SLIDER_FOCUSED.set(true);
                }
                emphasis =
                    resp.hover_t
                        .max(resp.active_t)
                        .max(if resp.focus_visible { 0.8 } else { 0.0 });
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

                let (visual_val, _) =
                    step_fader_visual(slider_label, *value, span, raw_changed || resp.pressed);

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
                let line_color =
                    p.console_fader_cap_line(dirty || focus_visible, enabled, emphasis);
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
    fn console_spectrum_attacks_smoothly_and_settles_to_idle() {
        let mut state = ConsoleSpectrumState::default();
        let t0 = Instant::now();
        let hot = [0.85_f32; ANALYZER_BANDS];

        let (active, changed) = state.step(&hot, true, t0);
        assert!(active && changed);
        assert!(state.levels[0] > 0.15);

        // Once paused, levels decay smoothly to exact zero and stop requesting frames.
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
            "final settling frame must report changed so the last trace is erased"
        );
        assert!(state.levels.iter().all(|&b| b == 0.0));
        // Subsequent idle step produces neither animation nor frame damage.
        t += Duration::from_millis(16);
        assert_eq!(state.step(&hot, false, t), (false, false));
    }

    #[test]
    fn envelope_is_frame_rate_independent_and_pauses_within_half_a_second() {
        let start = Instant::now();
        let simulate = |frames: u32| {
            let mut state = ConsoleSpectrumState {
                last_tick: Some(start),
                ..Default::default()
            };
            let full = [1.0; ANALYZER_BANDS];
            for frame in 1..=frames {
                let elapsed = Duration::from_millis(100) * frame / frames;
                state.step(&full, true, start + elapsed);
            }
            let peak = state.levels[0];
            assert!(
                state
                    .step(&full, false, start + Duration::from_millis(300))
                    .0
            );
            assert_eq!(
                state.step(&full, false, start + Duration::from_millis(600)),
                (false, true)
            );
            assert_eq!(state.levels, [0.0; ANALYZER_BANDS]);
            peak
        };
        let at_60 = simulate(6);
        assert!((at_60 - simulate(12)).abs() < 1e-5);
        assert!((at_60 - simulate(3)).abs() < 1e-5);
    }

    #[test]
    fn console_faders_respond_to_pointer_drag_through_visual_stack() {
        use portico_app::ui::{Input, MouseButton, Ui};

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
    fn fader_hit_boxes_align_with_guides_on_wide_and_wrapped_decks() {
        use portico_app::ui::{A11yRole, Input, Ui};
        for (width, strips) in [(320.0, 8), (490.0, 8), (800.0, 15)] {
            let mut ui = Ui::headless().unwrap();
            let mut eq = EqualizerSettings::default();
            eq.bands_db.fill(-11.5);
            let outer = width + 2.0 * space::MD;
            ui.frame(&Input::new((outer, 900.0), 1.0 / 60.0), |frame| {
                frame
                    .column()
                    .width(outer)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        console_deck(
                            frame,
                            &eq,
                            true,
                            &[0.4; ANALYZER_BANDS],
                            44_100,
                            width,
                            Language::English,
                            &mut EffectsMutation::default(),
                        );
                    });
            });
            let snap = ui.snapshot().unwrap();
            let nodes = snap.accessibility_nodes();
            let sliders: Vec<_> = nodes
                .iter()
                .filter(|n| n.role == A11yRole::Slider)
                .collect();
            assert_eq!(sliders.len(), EQ_BAND_COUNT);
            let offset = SCALE_RAIL_WIDTH + space::XS;
            for (i, node) in sliders.iter().enumerate() {
                let row_start = i / strips * strips;
                let count = (EQ_BAND_COUNT - row_start).min(strips);
                let guide = space::MD
                    + offset
                    + (width - offset) * ((i - row_start) as f32 + 0.5) / count as f32;
                let center = node.bounds.x + node.bounds.w * 0.5;
                assert!(
                    (guide - center).abs() <= 1.0,
                    "width {width} band {i}: {center} vs {guide}"
                );
                assert_eq!(node.bounds.y > 350.0, i >= strips);
            }
        }
    }

    #[test]
    fn console_deck_drag_survives_crossing_zero_repeatedly() {
        use portico_app::ui::{Input, MouseButton, Ui};

        let mut ui = Ui::headless().expect("create headless ui");
        let mut eq = EqualizerSettings::default();
        let rta = [0.0_f32; ANALYZER_BANDS];

        let deck_inner_w = 600.0_f32;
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
                            48_000,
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

        let bank = deck_inner_w - SCALE_RAIL_WIDTH - space::XS;
        let x = space::MD + SCALE_RAIL_WIDTH + space::XS + bank / (2.0 * EQ_BAND_COUNT as f32);
        let y_mid = GRAPH_HEIGHT
            + 2.0 * space::MD
            + 2.0 * space::XS
            + type_scale::BODY
            + FADER_HEIGHT * 0.5;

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
        let store = wavora_app::PersistenceStore::in_dir(sandbox.path());
        let mut app = App::new(
            wavora_app::AppConfig::default(),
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

        // Simulate an active EQ frame with non-zero RTA levels.
        CONSOLE_SPECTRUM.with_borrow_mut(|state| {
            state.levels[0] = 0.5;
            state.last_tick = Some(Instant::now());
            state.sampled_this_frame = false;
        });

        begin_frame();
        let first = sample_console_spectrum(&mut app);
        let second = sample_console_spectrum(&mut app);
        assert_eq!(
            first, second,
            "multiple RTA reads in one frame must return the same deduplicated levels"
        );
        assert!(
            kit::take_animations_pending(),
            "active or decaying RTA levels must latch UI animation pending so the runner presents"
        );
        assert!(
            kit::take_frame_dirty(),
            "active RTA levels must also mark the current UI frame dirty"
        );
        end_frame();

        // Final decay-to-zero frame: level crosses the 0.004 snap threshold while paused.
        // Must mark `frame_dirty` (so the final erasure frame presents!) without
        // requesting another streaming animation frame.
        app.playback_state = wavora_domain::PlaybackState::Paused;
        CONSOLE_SPECTRUM.with_borrow_mut(|state| {
            state.levels[0] = 0.005;
            state.last_tick = Instant::now().checked_sub(std::time::Duration::from_millis(50));
            state.sampled_this_frame = false;
        });
        begin_frame();
        let settled = sample_console_spectrum(&mut app);
        assert_eq!(settled[0], 0.0);
        assert!(
            !kit::take_animations_pending(),
            "settled RTA levels must stop streaming so the host returns to idle"
        );
        assert!(
            kit::take_frame_dirty(),
            "final decay-to-zero frame must still mark UI frame dirty so no ghost trace remains"
        );
        end_frame();

        // Next frame without sampling (Settings -> SFX not rendered): clears retained RTA levels.
        begin_frame();
        end_frame();
        CONSOLE_SPECTRUM.with_borrow(|state| {
            assert_eq!(
                state.levels, [0.0; ANALYZER_BANDS],
                "leaving Settings -> SFX must clear retained RTA levels so returning never flashes stale data"
            );
        });
    }
}
