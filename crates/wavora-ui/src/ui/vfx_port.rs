//! Dedicated GPU VFX Viewport ("port") widget (ADR-0009 & ADR-0010).
//!
//! Renders Wavora's live GPU visual stage (`VisualRenderer` + external
//! `wavora-vfx` packs) inside a self-contained, borderless rounded tonal port
//! in normal 2D layout flow, with a top-left translucent live audio telemetry
//! HUD showing animated energy meters, peak-hold trails, and numeric readouts.

use std::cell::RefCell;
use std::time::Instant;

use wavora_visuals::vfx::{VfxFailureStage, VfxLoadFailure, normalize_loudness_db};

use super::*;

/// Localized human-readable title for a [`VfxFailureStage`], shared across
/// VFX Studio, the viewport port, and stage notifications.
pub(super) const fn vfx_failure_stage_label(
    language: Language,
    stage: VfxFailureStage,
) -> &'static str {
    let key = match stage {
        VfxFailureStage::Quarantined => Key::VfxStageQuarantined,
        VfxFailureStage::Missing => Key::VfxStageMissing,
        VfxFailureStage::Manifest => Key::VfxStageManifest,
        VfxFailureStage::ShaderCompile => Key::VfxStageShaderCompile,
        VfxFailureStage::GpuPipeline => Key::VfxStageGpuPipeline,
        VfxFailureStage::RuntimeDispatch => Key::VfxStageRuntimeDispatch,
    };
    text(language, key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum VfxRecoveryAction {
    Retry,
    ClearQuarantine(String),
    UseDefault,
}

/// Applies a unified VFX recovery action across both the viewport port and
/// the VFX Studio inspector so both surfaces share identical state transitions.
pub(super) fn apply_vfx_recovery_action(
    app: &mut App,
    vfx: &mut wavora_visuals::vfx::VfxManager,
    action: VfxRecoveryAction,
) {
    match action {
        VfxRecoveryAction::Retry => vfx.retry_active_pack(),
        VfxRecoveryAction::ClearQuarantine(pack_id) => {
            if let Err(err) = vfx.clear_quarantine_and_select(&pack_id) {
                app.set_toast(err, true);
            } else {
                app.set_vfx_config(vfx.export_config());
            }
        }
        VfxRecoveryAction::UseDefault => {
            let _ = vfx.select_pack(None);
            app.set_vfx_config(vfx.export_config());
        }
    }
    app.request_animation_frame();
}

const EQ_BAR_COUNT: usize = 5;
const EQ_BAR_WIDTH: f32 = 3.0;
const EQ_HEIGHT: f32 = 24.0;
const METER_HEIGHT: f32 = 5.0;
const METER_TRACK_HEIGHT: f32 = 4.0;

thread_local! {
    static TELEMETRY_HUD: RefCell<TelemetryHudState> = RefCell::new(TelemetryHudState::default());
    static LAST_PORT_RECT: RefCell<Option<Rect>> = const { RefCell::new(None) };
}

/// Host resources required by [`vfx_viewport`] to prepare and display a frame.
pub(super) struct VfxPortHost<'a> {
    pub renderer: &'a mut VisualRenderer,
    pub device: Option<&'a portico_app::gfx::Device>,
    pub visuals: &'a SharedVisualState,
    pub artwork: Option<&'a ArtworkTexture>,
}

/// Per-channel animated meter envelope with fast live attack/release, slower
/// trailing ghost decay, and a short peak-hold marker so before/after changes
/// read immediately at a glance.
#[derive(Clone, Copy, Debug, Default)]
struct MeterChannel {
    live: f32,
    trail: f32,
    peak: f32,
    peak_hold_sec: f32,
}

impl MeterChannel {
    fn update(
        &mut self,
        target: f32,
        dt: f32,
        attack_tau: f32,
        release_tau: f32,
        trail_tau: f32,
    ) -> bool {
        let target = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let tau = if target > self.live {
            attack_tau
        } else {
            release_tau
        };
        let k = 1.0 - (-dt / tau.max(0.001)).exp();
        self.live = (self.live + (target - self.live) * k).clamp(0.0, 1.0);
        if target < 0.001 && self.live < 0.005 {
            self.live = 0.0;
        }

        if self.live >= self.trail {
            self.trail = self.live;
        } else {
            let k_trail = 1.0 - (-dt / trail_tau.max(0.01)).exp();
            self.trail = (self.trail + (self.live - self.trail) * k_trail).clamp(0.0, 1.0);
            if self.live == 0.0 && self.trail < 0.005 {
                self.trail = 0.0;
            }
        }

        if self.live >= self.peak {
            self.peak = self.live;
            self.peak_hold_sec = 0.28;
        } else if self.peak_hold_sec > 0.0 {
            self.peak_hold_sec = (self.peak_hold_sec - dt).max(0.0);
        } else {
            self.peak = (self.peak - dt * 0.55).max(self.live);
            if self.live == 0.0 && self.peak < 0.005 {
                self.peak = 0.0;
            }
        }

        self.live > 0.005 || self.trail > 0.005 || self.peak > 0.005
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct TelemetryHudState {
    loud: MeterChannel,
    pitch: MeterChannel,
    onset: MeterChannel,
    eq_bars: [f32; EQ_BAR_COUNT],
    last_tick: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
struct TelemetrySample<'a> {
    loudness_db: f32,
    pitch_hz: f32,
    pitch_confidence: f32,
    onset: f32,
    spectrum: &'a [f32],
}

impl TelemetryHudState {
    fn step(&mut self, sample: TelemetrySample<'_>, now: Instant) -> bool {
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
            .clamp(0.001, 0.1);
        self.last_tick = Some(now);
        self.step_dt(sample, dt)
    }

    fn step_dt(&mut self, sample: TelemetrySample<'_>, dt: f32) -> bool {
        let loud_target = if sample.loudness_db <= -100.0 {
            0.0
        } else {
            normalize_loudness_db(sample.loudness_db)
        };
        let pitch_target = if sample.pitch_confidence > 0.25 && sample.pitch_hz > 20.0 {
            normalize_hud_pitch_hz(sample.pitch_hz)
        } else {
            0.0
        };
        let onset_target = sample.onset.clamp(0.0, 1.0);

        let mut animating = false;
        animating |= self.loud.update(loud_target, dt, 0.028, 0.14, 0.65);
        animating |= self.pitch.update(pitch_target, dt, 0.06, 0.22, 0.80);
        animating |= self.onset.update(onset_target, dt, 0.012, 0.16, 0.55);

        let eq_targets = spectrum_to_five_bands(sample.spectrum);
        for (bar, target) in self.eq_bars.iter_mut().zip(eq_targets) {
            let tau = if target > *bar { 0.025 } else { 0.14 };
            let k = 1.0 - (-dt / tau).exp();
            *bar = (*bar + (target - *bar) * k).clamp(0.0, 1.0);
            if target < 0.001 && *bar < 0.005 {
                *bar = 0.0;
            }
            animating |= *bar > 0.005;
        }

        animating
    }
}

/// Maps musical pitch across `C1 (32.7 Hz)` .. `C7 (2093 Hz)` (6 octaves) into
/// `0.0..=1.0`, so low bass fundamentals (e.g. `52 Hz`) register clearly on the
/// HUD bar.
fn normalize_hud_pitch_hz(pitch_hz: f32) -> f32 {
    const MIN_HZ: f32 = 32.703_2; // C1
    const OCTAVES: f32 = 6.0; // C1..C7
    if !pitch_hz.is_finite() || pitch_hz <= 20.0 {
        return 0.0;
    }
    ((pitch_hz / MIN_HZ).log2() / OCTAVES).clamp(0.0, 1.0)
}

/// Groups a logarithmic spectrum slice into 5 balanced visual bands.
fn spectrum_to_five_bands(spectrum: &[f32]) -> [f32; EQ_BAR_COUNT] {
    const EDGES: [usize; EQ_BAR_COUNT + 1] = [0, 5, 11, 18, 25, 32];
    if spectrum.is_empty() {
        return [0.0; EQ_BAR_COUNT];
    }
    let len = spectrum.len();
    std::array::from_fn(|i| {
        let start = (EDGES[i] * len) / 32;
        let end = ((EDGES[i + 1] * len) / 32).max(start + 1).min(len);
        let slice = &spectrum[start..end];
        if slice.is_empty() {
            return 0.0;
        }
        let avg = slice.iter().copied().sum::<f32>() / (slice.len() as f32);
        let peak = slice.iter().copied().fold(0.0_f32, f32::max);
        (avg * 0.65 + peak * 0.35).clamp(0.0, 1.0)
    })
}

/// Renders a dedicated, borderless rounded VFX viewport port of size
/// `(width, height)` with a top-left animated audio telemetry HUD overlay.
pub(super) fn vfx_viewport(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
    host: Option<VfxPortHost<'_>>,
) {
    let p = palette();
    let w = width.max(1.0);
    let h = height.max(1.0);
    app.set_visual_viewport(Some((0.0, 0.0, w, h)));

    let features = app.live_audio_features();
    let sample = TelemetrySample {
        loudness_db: features.loudness_db,
        pitch_hz: features.pitch_hz,
        pitch_confidence: features.pitch_confidence,
        onset: features.onset,
        spectrum: &features.spectrum,
    };
    let now = Instant::now();
    let (hud_snapshot, hud_animating) = TELEMETRY_HUD.with_borrow_mut(|state| {
        let animating = state.step(sample, now);
        (*state, animating)
    });
    if hud_animating {
        app.request_animation_frame();
    }

    let track_pos_sec = (app.smooth_position_ms() as f32) * 0.001;
    let is_playing = app.playback_state.is_playing();
    let visual_frame_changed = app.visual_frame_changed();
    let lyrics = host
        .as_ref()
        .is_some_and(|h_ctx| h_ctx.renderer.vfx().active_uses_lyrics())
        .then(|| build_vfx_lyric_frame(app))
        .flatten();

    let last_port_rect = LAST_PORT_RECT.with_borrow(|r| *r);
    let pointer_input = last_port_rect
        .map_or_else(wavora_visuals::vfx::VfxPointerInput::default, |rect| {
            build_vfx_pointer_input(app, rect, false)
        });

    let mut vfx_anim_pending = false;
    let mut port_rect = None;
    frame.size_next(w, h);
    frame.stack().width(w).height(h).show(|frame| {
        frame
            .column()
            .width(w)
            .height(h)
            .bg(p.surface_sunken)
            .corner_radii(radius::XL)
            .show(|frame| {
                if let Some(h_ctx) = host {
                    {
                        let vfx = h_ctx.renderer.vfx_mut();
                        vfx.set_display_scale(frame.scale());
                        vfx.set_pointer_input(pointer_input);
                        sync_vfx_track_meta(app, vfx);
                    }
                    h_ctx.renderer.set_stage_radii([radius::XL; 4]);
                    h_ctx.renderer.sync_stage_content(
                        app.lyric_timings().map(|(generation, _)| generation),
                        is_playing,
                    );
                    let rendered = if let Some((stage_list, stage_revision)) =
                        h_ctx.renderer.prepare_and_record_stage_with_vfx(
                            h_ctx.device,
                            h_ctx.visuals,
                            h_ctx.artwork.map(|tex| (tex.raw(), tex.revision)),
                            visual_frame_changed,
                            &features,
                            track_pos_sec,
                            is_playing,
                            lyrics.as_ref(),
                        ) {
                        let vp_resp = frame
                            .viewport("visual-stage-port", Some(stage_list), stage_revision)
                            .width(w)
                            .height(h)
                            .show();
                        if vp_resp.rect.w > 0.0 && vp_resp.rect.h > 0.0 {
                            port_rect = Some(vp_resp.rect);
                        }
                        true
                    } else {
                        false
                    };
                    vfx_anim_pending = h_ctx.renderer.vfx().needs_animation_frame();
                    if !rendered {
                        let failure = h_ctx.renderer.vfx().load_failure().cloned();
                        if let Some(action) =
                            vfx_unavailable_state(frame, w, h, language, failure.as_ref())
                        {
                            apply_vfx_recovery_action(app, h_ctx.renderer.vfx_mut(), action);
                        }
                    }
                } else {
                    let _ = vfx_unavailable_state(frame, w, h, language, None);
                }
            });

        if w >= 190.0 && h >= 72.0 {
            telemetry_overlay(frame, w, language, sample, &hud_snapshot);
        }
    });
    if let Some(rect) = port_rect {
        LAST_PORT_RECT.with_borrow_mut(|r| *r = Some(rect));
    }
    if vfx_anim_pending {
        app.request_animation_frame();
    }
}

/// Borderless tonal status view shown inside the VFX viewport when a shader
/// pack fails to compile/dispatch or the GPU renderer is not ready (ADR-0009).
fn vfx_unavailable_state(
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
    failure: Option<&VfxLoadFailure>,
) -> Option<VfxRecoveryAction> {
    let p = palette();
    let card_w = (width - space::XL * 2.0).clamp(180.0, 440.0);

    let (title, subtitle) = if let Some(f) = failure {
        (
            vfx_failure_stage_label(language, f.stage),
            text(language, Key::VfxPortPausedSubtitle),
        )
    } else {
        (
            text(language, Key::VfxRendererNotReadyTitle),
            text(language, Key::VfxRendererNotReadySubtitle),
        )
    };

    let mut action = None;
    frame
        .column()
        .width(width)
        .height(height)
        .padding(space::XL)
        .items_center()
        .show(|frame| {
            frame.flex(1.0);
            frame.spacer(0.0);
            frame
                .column()
                .width(card_w)
                .padding(space::LG)
                .gap(space::SM)
                .cross(Align::Stretch)
                .bg(p.surface)
                .corner_radii(radius::LG)
                .show(|frame| {
                    frame
                        .text(title)
                        .size(type_scale::BODY)
                        .weight(650.0)
                        .color(if failure.is_some() { p.danger } else { p.text })
                        .wrap(true)
                        .show();
                    frame
                        .text(subtitle)
                        .size(type_scale::CAPTION)
                        .color(p.text_secondary)
                        .wrap(true)
                        .show();
                    if let Some(f) = failure {
                        frame
                            .column()
                            .padding(space::MD)
                            .bg(p.surface_sunken)
                            .corner_radii(radius::MD)
                            .show(|frame| {
                                frame
                                    .text(&f.message)
                                    .size(type_scale::MICRO)
                                    .color(p.text_secondary)
                                    .wrap(true)
                                    .show();
                            });
                        frame.row().gap(space::SM).items_center().show(|frame| {
                            if f.stage == VfxFailureStage::Quarantined {
                                if kit::button_sm(
                                    frame,
                                    "vfx-port-clear-quarantine",
                                    text(language, Key::VfxClearQuarantineRetry),
                                    None,
                                    kit::Tone::Primary,
                                )
                                .clicked
                                {
                                    action =
                                        Some(VfxRecoveryAction::ClearQuarantine(f.pack_id.clone()));
                                }
                            } else if kit::button_sm(
                                frame,
                                "vfx-port-retry",
                                text(language, Key::VfxRetry),
                                None,
                                kit::Tone::Primary,
                            )
                            .clicked
                            {
                                action = Some(VfxRecoveryAction::Retry);
                            }
                            if kit::button_sm(
                                frame,
                                "vfx-port-use-default",
                                text(language, Key::VfxUseDefault),
                                None,
                                kit::Tone::Filled,
                            )
                            .clicked
                            {
                                action = Some(VfxRecoveryAction::UseDefault);
                            }
                        });
                    }
                });
            frame.flex(1.0);
            frame.spacer(0.0);
        });
    action
}

/// Top-left translucent audio telemetry HUD overlaid on the VFX viewport.
fn telemetry_overlay(
    frame: &mut Frame,
    viewport_w: f32,
    language: Language,
    sample: TelemetrySample<'_>,
    hud: &TelemetryHudState,
) {
    let p = palette();
    let zh = matches!(language, Language::SimplifiedChinese);

    let loud_text = if sample.loudness_db <= -100.0 {
        "—".to_owned()
    } else {
        format!("{:.0} dB", sample.loudness_db)
    };
    let pitch_text = if sample.pitch_confidence > 0.25 && sample.pitch_hz > 20.0 {
        format!("{:.0} Hz", sample.pitch_hz)
    } else {
        "—".to_owned()
    };
    let onset_pct = (sample.onset.max(hud.onset.live) * 100.0).clamp(0.0, 100.0);
    let onset_text = format!("{onset_pct:.0}%");

    let max_hud_w = (viewport_w - space::MD * 2.0).max(166.0);
    let eq_w = (EQ_BAR_COUNT as f32) * EQ_BAR_WIDTH + ((EQ_BAR_COUNT - 1) as f32) * space::XXS;
    let show_eq = max_hud_w >= 260.0;
    let overhead_w =
        space::MD * 2.0 + space::MD * 2.0 + if show_eq { eq_w + space::MD } else { 0.0 };
    let col_w = ((max_hud_w - overhead_w) / 3.0).clamp(50.0, 82.0);

    frame
        .column()
        .padding(space::MD)
        .cross(Align::Start)
        .show(|frame| {
            frame
                .row()
                .padding_xy(space::MD, space::SM)
                .gap(space::MD)
                .items_center()
                .bg(p.artwork_scrim)
                .corner_radii(radius::MD)
                .show(|frame| {
                    if show_eq {
                        mini_rhythm_eq(frame, &hud.eq_bars);
                    }
                    telemetry_meter_column(
                        frame,
                        if zh { "响度" } else { "Loud" },
                        &loud_text,
                        hud.loud,
                        p.hud_loudness_bar(),
                        col_w,
                    );
                    telemetry_meter_column(
                        frame,
                        if zh { "音高" } else { "Pitch" },
                        &pitch_text,
                        hud.pitch,
                        p.hud_pitch_bar(),
                        col_w,
                    );
                    telemetry_meter_column(
                        frame,
                        if zh { "瞬态" } else { "Onset" },
                        &onset_text,
                        hud.onset,
                        p.hud_onset_bar(),
                        col_w,
                    );
                });
        });
}

/// Five-bar mini spectrum equalizer giving immediate rhythmic pulse.
fn mini_rhythm_eq(frame: &mut Frame, bars: &[f32; EQ_BAR_COUNT]) {
    let p = palette();
    let bar_color = p.hud_loudness_bar();
    let track_color = p.hud_track();

    frame
        .row()
        .height(EQ_HEIGHT)
        .gap(space::XXS)
        .items_center()
        .show(|frame| {
            for &level in bars {
                let bar_h = (3.0 + level.clamp(0.0, 1.0) * (EQ_HEIGHT - 3.0)).min(EQ_HEIGHT);
                let top_gap = (EQ_HEIGHT - bar_h).max(0.0);
                frame
                    .stack()
                    .width(EQ_BAR_WIDTH)
                    .height(EQ_HEIGHT)
                    .show(|frame| {
                        frame
                            .row()
                            .width(EQ_BAR_WIDTH)
                            .height(EQ_HEIGHT)
                            .bg(track_color)
                            .corner_radii(radius::PILL)
                            .show(|_| {});
                        frame
                            .column()
                            .width(EQ_BAR_WIDTH)
                            .height(EQ_HEIGHT)
                            .show(|frame| {
                                if top_gap > 0.0 {
                                    frame.spacer(top_gap);
                                }
                                frame
                                    .row()
                                    .width(EQ_BAR_WIDTH)
                                    .height(bar_h)
                                    .bg(bar_color)
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                            });
                    });
            }
        });
}

/// Single telemetry metric with label + numeric readout above a dual-layer
/// live/trail energy bar and crisp peak-hold indicator.
fn telemetry_meter_column(
    frame: &mut Frame,
    label: &str,
    value: &str,
    channel: MeterChannel,
    bar_color: Color,
    width: f32,
) {
    let p = palette();
    let trail_w = (channel.trail.clamp(0.0, 1.0) * width).min(width);
    let live_w = (channel.live.clamp(0.0, 1.0) * width).min(width);

    frame
        .column()
        .width(width)
        .gap(space::XS)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .width(width)
                .height(15.0)
                .items_center()
                .show(|frame| {
                    frame
                        .text(label)
                        .size(type_scale::MICRO)
                        .color(p.hud_label())
                        .show();
                    frame.flex(1.0);
                    frame.spacer(0.0);
                    frame
                        .text(value)
                        .size(type_scale::MICRO)
                        .weight(650.0)
                        .color(p.on_artwork_scrim)
                        .show();
                });

            frame
                .stack()
                .width(width)
                .height(METER_HEIGHT)
                .show(|frame| {
                    frame
                        .row()
                        .width(width)
                        .height(METER_HEIGHT)
                        .items_center()
                        .show(|frame| {
                            frame
                                .row()
                                .width(width)
                                .height(METER_TRACK_HEIGHT)
                                .bg(p.hud_track())
                                .corner_radii(radius::PILL)
                                .show(|_| {});
                        });

                    if trail_w > 0.5 {
                        frame
                            .row()
                            .width(width)
                            .height(METER_HEIGHT)
                            .items_center()
                            .show(|frame| {
                                frame
                                    .row()
                                    .width(trail_w)
                                    .height(METER_TRACK_HEIGHT)
                                    .bg(p.hud_trail(bar_color))
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                            });
                    }

                    if live_w > 0.5 {
                        frame
                            .row()
                            .width(width)
                            .height(METER_HEIGHT)
                            .items_center()
                            .show(|frame| {
                                frame
                                    .row()
                                    .width(live_w)
                                    .height(METER_TRACK_HEIGHT)
                                    .bg(bar_color)
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                            });
                    }

                    if channel.peak > 0.03 {
                        let pip_w = 2.0_f32;
                        let pip_x = (channel.peak * width - pip_w * 0.5)
                            .clamp(0.0, (width - pip_w).max(0.0));
                        frame
                            .row()
                            .width(width)
                            .height(METER_HEIGHT)
                            .items_center()
                            .show(|frame| {
                                if pip_x > 0.0 {
                                    frame.spacer(pip_x);
                                }
                                frame
                                    .row()
                                    .width(pip_w)
                                    .height(METER_HEIGHT)
                                    .bg(p.hud_peak())
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                            });
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_channel_holds_peak_and_trails_after_drop() {
        let mut ch = MeterChannel::default();
        // Attack with a strong beat.
        for _ in 0..8 {
            ch.update(0.9, 1.0 / 60.0, 0.02, 0.14, 0.65);
        }
        let peak_after_hit = ch.peak;
        assert!(peak_after_hit > 0.8);
        assert!((ch.trail - ch.live).abs() < 1e-4);

        // Drop signal to silence for 120ms: live drops fast, trail lags behind,
        // and peak stays held during the 280ms hold window.
        for _ in 0..7 {
            ch.update(0.0, 1.0 / 60.0, 0.02, 0.14, 0.65);
        }
        assert!(ch.live < ch.trail, "trail should lag behind live drop");
        assert!(
            (ch.peak - peak_after_hit).abs() < 1e-4,
            "peak should remain held during hold window"
        );

        // After 4 seconds of silence, everything settles cleanly to zero.
        let mut animating = true;
        for _ in 0..240 {
            animating = ch.update(0.0, 1.0 / 60.0, 0.02, 0.14, 0.65);
        }
        assert!(!animating);
        assert_eq!(ch.live, 0.0);
        assert_eq!(ch.trail, 0.0);
        assert_eq!(ch.peak, 0.0);
    }

    #[test]
    fn hud_pitch_normalization_registers_low_bass_notes() {
        let bass = normalize_hud_pitch_hz(52.0);
        let mid = normalize_hud_pitch_hz(440.0);
        assert!(bass > 0.08 && bass < 0.2, "52 Hz should be visible: {bass}");
        assert!(mid > bass && mid < 1.0);
        assert_eq!(normalize_hud_pitch_hz(0.0), 0.0);
    }

    #[test]
    fn spectrum_grouping_maps_five_bands() {
        let mut spec = [0.0_f32; 32];
        spec[2] = 0.8;
        spec[30] = 0.6;
        let bands = spectrum_to_five_bands(&spec);
        assert!(bands[0] > 0.3);
        assert_eq!(bands[2], 0.0);
        assert!(bands[4] > 0.2);
    }
}
