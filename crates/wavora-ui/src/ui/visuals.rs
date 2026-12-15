use super::shared::{metric_alpha, metric_palette};
use super::*;

pub(super) fn visuals(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
) {
    let rail_height = 52.0;
    let controls_visible = app.visual_controls_open;
    let controls_height = if controls_visible {
        (height * 0.42).clamp(180.0, 360.0)
    } else {
        0.0
    };
    frame
        .column()
        .flex(1.0)
        .gap(0.0)
        .cross(Align::Stretch)
        .show(|frame| {
            let stage_body = height - rail_height - controls_height;
            visual_stage_overlay(app, frame, app_icons, width, stage_body.max(1.0), language);
            visual_theme_rail(app, app_icons, frame, width, rail_height, language);
            if controls_visible {
                frame
                    .column()
                    .width(width)
                    .height(controls_height)
                    .gap(10.0)
                    .padding(14.0)
                    .cross(Align::Stretch)
                    .bg(Color::rgba(5, 8, 13, 216))
                    .corner_radii(20.0)
                    .show(|frame| {
                        visual_controls(app, frame, width, Some(controls_height), language);
                    });
            }
        });
}

/// The floating theme rail: one chip per bundled theme, plus the
/// fine-tune toggle on the right. Chips share the width (they shrink and
/// ellipsize rather than overflow the card).
pub(super) fn visual_theme_rail(
    app: &mut App,
    app_icons: &Icons,
    frame: &mut Frame,
    width: f32,
    rail_height: f32,
    language: Language,
) {
    const NAMED: f32 = 124.0;
    let p = palette();
    let themes = visual_themes();
    let active = app.visual_stage.theme % themes.len();
    let chip_height = rail_height - space::SM * 2.0;
    let toggle = chip_height;
    let available = width - space::SM * 2.0 - toggle - space::SM;
    let count = themes.len() as f32;
    // Named chips when they all fit; otherwise a swatch rail: the selected
    // theme keeps its name and the rest collapse to labelled colour dots.
    let compact = NAMED * count + space::XS * (count - 1.0) > available;
    let swatch = chip_height;
    frame.size_next(width, rail_height);
    frame
        .row()
        .height(rail_height)
        .gap(space::XS)
        .padding_xy(space::SM, space::SM)
        .items_center()
        .bg(p.surface.with_alpha(220))
        .corner_radii(radius::XL)
        .show(|frame| {
            for (index, theme) in themes.iter().enumerate() {
                let copy = visual_theme_text(language, index);
                let selected = index == active;
                let accent = theme.preset().accent;
                let named = selected || !compact;
                let chip_width = if named { NAMED } else { swatch };
                let id = format!("visual-theme-{index}");
                let (response, ()) = frame
                    .row()
                    .id_label(&id, copy.name)
                    .width(chip_width)
                    .height(chip_height)
                    .gap(space::SM)
                    .padding_xy(if named { space::SM + space::XXS } else { 0.0 }, 0.0)
                    .items_center()
                    .cross(Align::Center)
                    .bg(if selected {
                        p.tile_selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .corner_radii(radius::MD)
                    .show(|frame| {
                        if !named {
                            frame.flex(1.0);
                            frame.spacer(0.0);
                        }
                        frame
                            .row()
                            .width(10.0)
                            .height(10.0)
                            .bg(Color::rgba(accent[0], accent[1], accent[2], 255))
                            .corner_radii(radius::PILL)
                            .show(|_| {});
                        if named {
                            frame
                                .text(copy.name)
                                .size(type_scale::CAPTION)
                                .weight(if selected { 650.0 } else { 500.0 })
                                .color(if selected { p.text } else { p.text_secondary })
                                .flex(1.0)
                                .ellipsis()
                                .show();
                        } else {
                            frame.flex(1.0);
                            frame.spacer(0.0);
                        }
                    });
                if response.clicked {
                    app.apply_visual_theme(index);
                }
            }
            frame.flex(1.0);
            frame.spacer(0.0);
            let open = app.visual_controls_open;
            if super::kit::icon_button(
                frame,
                "visual-controls-toggle",
                text(language, Key::VisualControls),
                app_icons.get(Glyph::Sliders),
                toggle,
                icon_size::MD,
                if open {
                    super::kit::Tone::Active
                } else {
                    super::kit::Tone::Ghost
                },
            )
            .clicked
            {
                app.set_visual_controls_open(!open);
            }
        });
}

/// Floating status overlay on the immersive Visual Stage.
pub(super) fn visual_stage_overlay(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
) {
    let themes = visual_themes();
    let theme_index = app.visual_stage.theme % themes.len();
    let theme = &themes[theme_index];
    let copy = visual_theme_text(language, theme_index);
    let preset = theme.preset();
    let accent = preset.accent;
    let features = app.live_audio_features();
    let metric_motion = app.audio_metric_snapshot();
    let is_live = app.playback_state.is_playing();
    let show_metrics = app.visual_controls_open;
    let card_width = (width * 0.42).clamp(220.0, 420.0);
    let card_height = if show_metrics { 190.0 } else { 108.0 };
    let slide = (1.0 - app.visuals_reveal()) * 32.0;
    frame.size_next(width, height);
    frame
        .column()
        .flex(1.0)
        .width(width)
        .height(height)
        .cross(Align::Start)
        .show(|frame| {
            frame.spacer(18.0 + slide);
            frame.size_next(card_width, card_height);
            frame
                .column()
                .width(card_width)
                .height(card_height)
                .gap(6.0)
                .padding(16.0)
                .cross(Align::Start)
                .bg(Color::rgba(5, 8, 13, 148))
                .corner_radii(18.0)
                .show(|frame| {
                    frame
                        .row()
                        .height(22.0)
                        .gap(8.0)
                        .items_center()
                        .show(|frame| {
                            frame
                                .row()
                                .width(22.0)
                                .height(22.0)
                                .items_center()
                                .bg(Color::rgba(accent[0], accent[1], accent[2], 34))
                                .corner_radii(11.0)
                                .show(|frame| {
                                    let icon = if theme.subject_enabled {
                                        app_icons.get(Glyph::Waveform)
                                    } else {
                                        app_icons.get(Glyph::Heart)
                                    };
                                    if icon
                                        != optics_ui::sys::optics_ui_icon_id::OPTICS_UI_ICON_NONE
                                    {
                                        frame.icon(icon, 12.0);
                                    }
                                });
                            frame
                                .text(if is_live {
                                    text(language, Key::Live)
                                } else {
                                    text(language, Key::WaitingForAudio)
                                })
                                .size(type_scale::MICRO)
                                .show();
                            frame.flex(1.0);
                            frame.size_next(20.0, 20.0);
                            if frame.button("×") {
                                app.leave_visual_stage();
                            }
                        });
                    frame.text(copy.name).size(24.0).show();
                    frame
                        .text(copy.subtitle)
                        .size(10.5)
                        .wrap(true)
                        .max_width((card_width - 32.0).max(120.0))
                        .show();
                    if show_metrics {
                        frame.flex(1.0);
                        visual_metrics(
                            frame,
                            features,
                            metric_motion,
                            app.visual_stage.subject.effect,
                            (card_width - 32.0).max(1.0),
                            language,
                        );
                    }
                });
        });
}

pub(super) fn visual_metrics(
    frame: &mut Frame,
    features: wavora_media::AudioFeatures,
    motion: wavora_visuals::AudioMetricSnapshot,
    preset: usize,
    width: f32,
    language: Language,
) {
    let pitch = if features.pitch_confidence > 0.2 {
        format!("{:.0} Hz", features.pitch_hz)
    } else {
        "—".to_owned()
    };
    let values = [
        format!("{:.1} dBFS", features.loudness_db),
        pitch,
        format!("{:.0} Hz", features.spectral_centroid_hz),
        format!("{:.0}%", features.onset * 100.0),
    ];
    let labels = [
        text(language, Key::Loudness),
        text(language, Key::Pitch),
        text(language, Key::Centroid),
        text(language, Key::Onset),
    ];
    let colors = metric_palette(preset);
    let card_width = ((width - 18.0) / 4.0).max(1.0);
    let track_width = (card_width - 16.0).max(1.0);
    frame
        .row()
        .height(68.0)
        .gap(6.0)
        .cross(Align::Stretch)
        .show(|frame| {
            for (index, (label, value)) in labels.into_iter().zip(values).enumerate() {
                let level = motion.levels[index].clamp(0.0, 1.0);
                let pulse = motion.pulses[index].clamp(0.0, 1.0);
                let color = colors[index];
                frame.flex(1.0);
                frame
                    .column()
                    .flex(1.0)
                    .height(68.0)
                    .gap(3.0)
                    .padding(8.0)
                    .bg(Color::rgba(
                        color[0],
                        color[1],
                        color[2],
                        metric_alpha(10.0 + pulse * 13.0),
                    ))
                    .corner_radii(11.0)
                    .show(|frame| {
                        frame.text(label).size(type_scale::MICRO).show();
                        frame.text(&value).size(10.0).show();
                        frame.flex(1.0);
                        frame
                            .row()
                            .width(track_width)
                            .height(7.0)
                            .bg(Color::rgba(255, 255, 255, 16))
                            .corner_radii(3.5)
                            .show(|frame| {
                                let fill_width = track_width * level;
                                if fill_width >= 0.5 {
                                    frame
                                        .row()
                                        .width(fill_width)
                                        .height(7.0)
                                        .bg(Color::rgba(
                                            color[0],
                                            color[1],
                                            color[2],
                                            metric_alpha(168.0 + pulse * 87.0),
                                        ))
                                        .corner_radii(3.5)
                                        .empty();
                                }
                            });
                    });
            }
        });
}

/// `scrolled_min_height` — `Some(viewport)` when the card itself is the
/// content of a surrounding scroll region (stacked layout). The card must
/// then stay intrinsically sized (`flex: 0`: optics-ui shrinks flex children
/// of a scroll port back to the viewport, silently killing scrolling) and use
/// the viewport as a min-height floor so short content still fills it.
/// `None` pins the card to the column height and scrolls its tab content
/// inside the card (side layout).
pub(super) fn visual_controls(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    scrolled_min_height: Option<f32>,
    language: Language,
) {
    frame
        .column()
        .flex(if scrolled_min_height.is_some() {
            0.0
        } else {
            1.0
        })
        .width(width)
        .gap(10.0)
        .cross(Align::Stretch)
        .show(|frame| {
            frame.heading(text(language, Key::VisualControls), 2);
            frame
                .text(if app.playback_state.is_playing() {
                    text(language, Key::Listening)
                } else {
                    text(language, Key::WaitingForAudio)
                })
                .size(type_scale::MICRO)
                .show();
            if scrolled_min_height.is_some() {
                theme_response_controls(app, frame, width, language);
                ambient_controls(app, frame, width, language);
            } else {
                frame.flex(1.0);
                frame.scroll("visual-controls-scroll", |frame| {
                    theme_response_controls(app, frame, width, language);
                    ambient_controls(app, frame, width, language);
                });
            }
        });
}

/// Audio-response fine-tuning for the active theme's subject effect.
pub(super) fn theme_response_controls(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    language: Language,
) {
    let themes = visual_themes();
    let theme_index = app.visual_stage.theme % themes.len();
    let theme = &themes[theme_index];
    if !theme.subject_enabled {
        // The pure starfield theme has no subject to tune.
        return;
    }
    let copy = visual_theme_text(language, theme_index);
    let changed = inspector_section(frame, copy.name, |frame| {
        frame
            .text(copy.subtitle)
            .size(10.0)
            .wrap(true)
            .max_width((width - 32.0).max(120.0))
            .show();
        let mut intensity = app.visual_stage.subject.tuning.intensity;
        let mut motion = app.visual_stage.subject.tuning.motion;
        let mut depth = app.visual_stage.subject.tuning.depth;
        let mut glow = app.visual_stage.subject.tuning.glow;
        let adjusted = inspector_slider(
            frame,
            text(language, Key::Intensity),
            "##theme-intensity",
            &mut intensity,
            0.45,
            1.75,
        ) | inspector_slider(
            frame,
            text(language, Key::Motion),
            "##theme-motion",
            &mut motion,
            0.35,
            1.65,
        ) | inspector_slider(
            frame,
            text(language, Key::Depth),
            "##theme-depth",
            &mut depth,
            0.5,
            1.5,
        ) | inspector_slider(
            frame,
            text(language, Key::Glow),
            "##theme-glow",
            &mut glow,
            0.25,
            1.5,
        );
        if adjusted {
            app.visual_stage.subject.tuning = wavora_visuals::VisualTuning {
                intensity,
                motion,
                depth,
                glow,
            }
            .normalized();
        }
        adjusted
    });
    if changed {
        app.apply_subject_layer();
    }
}

pub(super) fn ambient_controls(app: &mut App, frame: &mut Frame, width: f32, language: Language) {
    let layer_changed = inspector_section(frame, text(language, Key::AmbientLayer), |frame| {
        frame.checkbox(
            text(language, Key::AmbientEnabled),
            &mut app.visual_stage.ambient.enabled,
        )
    });
    if layer_changed {
        app.apply_ambient_layer();
    }

    frame.spacer(10.0);
    inspector_section(frame, text(language, Key::Material), |frame| {
        material_controls(app, frame, language);
    });

    frame.spacer(10.0);
    inspector_section(frame, text(language, Key::LightSources), |frame| {
        light_source_controls(app, frame, width, language);
    });

    frame.spacer(10.0);
    inspector_note(frame, text(language, Key::AmbientHint), width);
}

pub(super) fn material_controls(app: &mut App, frame: &mut Frame, language: Language) {
    let changed = {
        let field = &mut app.visual_stage.ambient.field;
        let mut changed = false;
        let mut kind = match field.kind {
            LightMaterialKind::None => 0,
            LightMaterialKind::Watercolor => 1,
            LightMaterialKind::Caustics => 2,
            LightMaterialKind::Aurora => 3,
            LightMaterialKind::Nebula => 4,
        };
        if frame.dropdown(
            text(language, Key::MaterialField),
            &mut kind,
            &[
                text(language, Key::NoMaterial),
                text(language, Key::Watercolor),
                text(language, Key::Caustics),
                text(language, Key::Aurora),
                text(language, Key::Nebula),
            ],
        ) {
            field.kind = match kind {
                1 => LightMaterialKind::Watercolor,
                2 => LightMaterialKind::Caustics,
                3 => LightMaterialKind::Aurora,
                4 => LightMaterialKind::Nebula,
                _ => LightMaterialKind::None,
            };
            changed = true;
        }
        if field.kind != LightMaterialKind::None {
            changed |= inspector_slider(
                frame,
                text(language, Key::Strength),
                "##material-strength",
                &mut field.intensity,
                0.0,
                1.5,
            );
            changed |= inspector_slider(
                frame,
                text(language, Key::TextureScale),
                "##material-scale",
                &mut field.scale,
                0.45,
                2.2,
            );
            changed |= inspector_slider(
                frame,
                text(language, Key::FieldMotion),
                "##material-motion",
                &mut field.motion,
                0.0,
                1.0,
            );
            if frame.button(text(language, Key::NewVariation)) {
                field.seed = field.seed.wrapping_mul(0x9E37_79B9).rotate_left(13) ^ 0xA341_316C;
                changed = true;
            }
            let mut palette = match field.palette {
                LightPalette::Preset => 0,
                LightPalette::Custom => 1,
            };
            if frame.dropdown(
                text(language, Key::Palette),
                &mut palette,
                &[
                    text(language, Key::FollowSubject),
                    text(language, Key::CustomColor),
                ],
            ) {
                field.palette = if palette == 0 {
                    LightPalette::Preset
                } else {
                    LightPalette::Custom
                };
                changed = true;
            }
            if field.palette == LightPalette::Custom {
                changed |= inspector_slider(
                    frame,
                    text(language, Key::Hue),
                    "##material-hue",
                    &mut field.hue,
                    0.0,
                    1.0,
                );
                changed |= inspector_slider(
                    frame,
                    text(language, Key::Saturation),
                    "##material-saturation",
                    &mut field.saturation,
                    0.0,
                    1.0,
                );
            }
        }
        changed
    };
    if changed {
        app.apply_ambient_layer();
    }
}

pub(super) fn light_source_controls(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    language: Language,
) {
    if !app.visual_stage.ambient.sources.is_empty() {
        let source_names = (0..app.visual_stage.ambient.sources.len())
            .map(|index| format!("{} {}", text(language, Key::LightSource), index + 1))
            .collect::<Vec<_>>();
        let source_labels = source_names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut selected = i32::try_from(app.selected_light_source).unwrap_or_default();
        if frame.dropdown(
            text(language, Key::LightSource),
            &mut selected,
            &source_labels,
        ) {
            app.selected_light_source = usize::try_from(selected)
                .unwrap_or_default()
                .min(app.visual_stage.ambient.sources.len() - 1);
        }
    }

    let mut add_source = false;
    let mut remove_source = false;
    frame.row().gap(8.0).cross(Align::Stretch).show(|frame| {
        if app.visual_stage.ambient.sources.len() < MAX_LIGHT_SOURCES {
            frame.flex(1.0);
            add_source = frame.button(text(language, Key::AddLight));
        }
        if !app.visual_stage.ambient.sources.is_empty() {
            frame.flex(1.0);
            remove_source = frame.button(text(language, Key::RemoveLight));
        }
    });
    if add_source {
        app.add_light_source();
    } else if remove_source {
        app.remove_selected_light_source();
    }
    if app.visual_stage.ambient.sources.is_empty() {
        frame
            .text(text(language, Key::AmbientHint))
            .size(type_scale::MICRO)
            .wrap(true)
            .max_width((width - 52.0).max(120.0))
            .show();
        return;
    }

    let index = app
        .selected_light_source
        .min(app.visual_stage.ambient.sources.len() - 1);
    let changed = {
        let source = &mut app.visual_stage.ambient.sources[index];
        let mut changed = false;

        inspector_group(frame, text(language, Key::Placement));
        let mut shape = match source.shape {
            LightSourceShape::Circle => 0,
            LightSourceShape::Oval => 1,
            LightSourceShape::Beam => 2,
        };
        if frame.dropdown(
            text(language, Key::SourceShape),
            &mut shape,
            &[
                text(language, Key::Circle),
                text(language, Key::Oval),
                text(language, Key::Beam),
            ],
        ) {
            source.shape = match shape {
                1 => LightSourceShape::Oval,
                2 => LightSourceShape::Beam,
                _ => LightSourceShape::Circle,
            };
            changed = true;
        }
        changed |= inspector_slider(
            frame,
            text(language, Key::Horizontal),
            "##source-x",
            &mut source.x,
            -2.0,
            3.0,
        );
        changed |= inspector_slider(
            frame,
            text(language, Key::Vertical),
            "##source-y",
            &mut source.y,
            -2.0,
            3.0,
        );
        changed |= inspector_slider(
            frame,
            text(language, Key::Radius),
            "##source-radius",
            &mut source.radius,
            0.05,
            2.0,
        );
        if source.shape != LightSourceShape::Circle {
            changed |= inspector_slider(
                frame,
                text(language, Key::AspectRatio),
                "##source-aspect",
                &mut source.aspect,
                1.0,
                4.0,
            );
            changed |= inspector_slider(
                frame,
                text(language, Key::Rotation),
                "##source-rotation",
                &mut source.rotation,
                -0.5,
                0.5,
            );
        }

        inspector_group(frame, text(language, Key::Appearance));
        let mut palette = match source.palette {
            LightPalette::Preset => 0,
            LightPalette::Custom => 1,
        };
        if frame.dropdown(
            text(language, Key::Palette),
            &mut palette,
            &[
                text(language, Key::FollowSubject),
                text(language, Key::CustomColor),
            ],
        ) {
            source.palette = if palette == 0 {
                LightPalette::Preset
            } else {
                LightPalette::Custom
            };
            changed = true;
        }
        let mut falloff = match source.falloff {
            LightFalloff::Diffuse => 0,
            LightFalloff::Focused => 1,
            LightFalloff::Halo => 2,
        };
        if frame.dropdown(
            text(language, Key::Falloff),
            &mut falloff,
            &[
                text(language, Key::Diffuse),
                text(language, Key::Focused),
                text(language, Key::Halo),
            ],
        ) {
            source.falloff = match falloff {
                1 => LightFalloff::Focused,
                2 => LightFalloff::Halo,
                _ => LightFalloff::Diffuse,
            };
            changed = true;
        }
        changed |= inspector_slider(
            frame,
            text(language, Key::Strength),
            "##source-strength",
            &mut source.intensity,
            0.0,
            2.0,
        );
        if source.palette == LightPalette::Custom {
            changed |= inspector_slider(
                frame,
                text(language, Key::Hue),
                "##source-hue",
                &mut source.hue,
                0.0,
                1.0,
            );
            changed |= inspector_slider(
                frame,
                text(language, Key::Saturation),
                "##source-saturation",
                &mut source.saturation,
                0.0,
                1.0,
            );
        }

        inspector_group(frame, text(language, Key::MotionAndAudio));
        changed |= inspector_slider(
            frame,
            text(language, Key::Drift),
            "##source-drift",
            &mut source.drift,
            0.0,
            0.18,
        );
        let mut audio_response = match source.audio_response {
            LightAudioResponse::None => 0,
            LightAudioResponse::Energy => 1,
            LightAudioResponse::Bass => 2,
            LightAudioResponse::Mid => 3,
            LightAudioResponse::Treble => 4,
            LightAudioResponse::Onset => 5,
        };
        if frame.dropdown(
            text(language, Key::AudioResponse),
            &mut audio_response,
            &[
                text(language, Key::NoResponse),
                text(language, Key::Energy),
                text(language, Key::Bass),
                text(language, Key::Midrange),
                text(language, Key::Treble),
                text(language, Key::Onset),
            ],
        ) {
            source.audio_response = match audio_response {
                1 => LightAudioResponse::Energy,
                2 => LightAudioResponse::Bass,
                3 => LightAudioResponse::Mid,
                4 => LightAudioResponse::Treble,
                5 => LightAudioResponse::Onset,
                _ => LightAudioResponse::None,
            };
            changed = true;
        }
        if source.audio_response != LightAudioResponse::None {
            changed |= inspector_slider(
                frame,
                text(language, Key::ScaleResponse),
                "##source-audio-scale",
                &mut source.audio_scale,
                0.0,
                0.8,
            );
            changed |= inspector_slider(
                frame,
                text(language, Key::StrengthResponse),
                "##source-audio-strength",
                &mut source.audio_intensity,
                0.0,
                1.5,
            );
        }
        changed
    };
    if changed {
        app.apply_ambient_layer();
    }
}
