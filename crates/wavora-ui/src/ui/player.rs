//! The floating player card: now playing, transport, timeline, and the
//! listening tools (format, speed, lyrics, stage, queue).

use super::kit::{self, Tone};
use super::shared::{metric_alpha, track_metadata};
use super::*;
use optics_ui::SliderOpts;
use optics_ui::sys::optics_ui_icon_id;

/// Formats Wavora treats as lossless; the format chip calls them out.
const LOSSLESS: [&str; 5] = ["flac", "wav", "alac", "aiff", "ape"];

pub(super) fn player_bar(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
    artwork: Option<*mut c_void>,
) {
    let p = palette();
    let track_width = if width >= 1_100.0 {
        280.0
    } else if width >= 820.0 {
        230.0
    } else {
        180.0
    };
    let aux_width = if width >= 1_100.0 {
        240.0
    } else if width >= 820.0 {
        200.0
    } else {
        120.0
    };
    let controls_width = (width - track_width - aux_width - space::LG * 4.0).clamp(220.0, 560.0);
    frame.size_next(0.0, PLAYER_HEIGHT);
    frame
        .row()
        .height(PLAYER_HEIGHT)
        .gap(space::LG)
        .padding_xy(space::LG, 0.0)
        .items_center()
        .bg(p.surface)
        .corner_radii(radius::XL)
        .show(|frame| {
            now_playing_panel(app, frame, app_icons, track_width, artwork, language);
            kit::fill(frame);
            playback_controls(app, frame, app_icons, controls_width, language);
            kit::fill(frame);
            auxiliary_controls(app, frame, app_icons, aux_width, language);
        });
}

pub(super) fn now_playing_panel(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    artwork: Option<*mut c_void>,
    language: Language,
) {
    let p = palette();
    let current = app.current_track().map(|track| {
        (
            track.title.clone(),
            track_metadata(&track.artist, &track.album),
            track.favorite,
        )
    });
    frame
        .row()
        .width(width)
        .gap(space::SM)
        .items_center()
        .show(|frame| {
            // The cover opens the Visual Stage: the stage unfolds from here.
            let (response, ()) = frame
                .row()
                .id_label(
                    "##now-playing-visual-launch",
                    text(language, Key::OpenVisualStage),
                )
                .flex(1.0)
                .gap(space::MD)
                .padding(space::XS)
                .items_center()
                .corner_radii(radius::MD)
                .show(|frame| {
                    kit::artwork(frame, app_icons, artwork, 52.0, radius::SM, Glyph::Music);
                    frame.column().flex(1.0).gap(space::XS).show(|frame| {
                        if let Some((title, metadata, _)) = current.as_ref() {
                            kit::text_strong(frame, title, type_scale::BODY, p.text);
                            if let Some(metadata) = metadata {
                                kit::text_clip(
                                    frame,
                                    metadata,
                                    type_scale::CAPTION,
                                    p.text_secondary,
                                );
                            }
                        } else {
                            kit::text_strong(
                                frame,
                                text(language, Key::NothingPlaying),
                                type_scale::BODY,
                                p.text,
                            );
                            kit::text_clip(
                                frame,
                                text(language, Key::AddLocalTrack),
                                type_scale::CAPTION,
                                p.text_secondary,
                            );
                        }
                    });
                });
            if response.clicked {
                if app.view == View::Lyrics || app.view == View::Visuals {
                    app.leave_visual_stage();
                } else {
                    app.view = View::Lyrics;
                }
            }
            if let Some((_, _, favorite)) = current {
                let label = if favorite {
                    text(language, Key::RemoveFromFavorites)
                } else {
                    text(language, Key::AddToFavorites)
                };
                if kit::icon_button(
                    frame,
                    "##fav-btn",
                    label,
                    app_icons.pick(Glyph::Heart, favorite),
                    control::SM,
                    icon_size::MD,
                    if favorite { Tone::Active } else { Tone::Ghost },
                )
                .clicked
                {
                    app.toggle_current_favorite();
                }
            }
        });
}

/// The playback-mode glyph and whether the mode departs from the default.
fn mode_glyph(mode: PlaybackMode) -> (Glyph, bool) {
    match mode {
        PlaybackMode::Sequential => (Glyph::Repeat, false),
        PlaybackMode::RepeatOne => (Glyph::RepeatOne, true),
        PlaybackMode::Shuffle => (Glyph::Shuffle, true),
    }
}

pub(super) fn playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    frame
        .column()
        .width(width)
        .gap(space::XS)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .height(44.0)
                .gap(space::MD)
                .items_center()
                .show(|frame| {
                    kit::fill(frame);
                    let (mode, active) = mode_glyph(app.playback_mode);
                    if player_icon_button(
                        frame,
                        app_icons,
                        PlayerIcon::Mode(mode),
                        active,
                        playback_mode_label(language, app.playback_mode),
                    ) {
                        app.cycle_playback_mode();
                    }
                    if player_icon_button(frame, app_icons, PlayerIcon::Previous, false, "") {
                        app.previous();
                    }
                    let playing = app.playback_state.is_active();
                    if player_icon_button(
                        frame,
                        app_icons,
                        if playing {
                            PlayerIcon::Pause
                        } else {
                            PlayerIcon::Play
                        },
                        true,
                        "",
                    ) {
                        app.toggle_playback();
                    }
                    if player_icon_button(frame, app_icons, PlayerIcon::Next, false, "") {
                        app.next();
                    }
                    volume_control(app, frame, app_icons, language);
                    kit::fill(frame);
                });
            playback_timeline(app, frame, width);
        });
}

pub(super) fn playback_timeline(app: &mut App, frame: &mut Frame, width: f32) {
    let p = palette();
    frame
        .row()
        .width(width)
        .height(18.0)
        .gap(TIMELINE_GAP)
        .items_center()
        .show(|frame| {
            timeline_time(frame, &format_duration(app.position_ms), true);
            let timeline_width = (width - TIMELINE_TIME_WIDTH * 2.0 - TIMELINE_GAP * 2.0).max(1.0);
            app.set_timeline_width(timeline_width);
            frame.size_next(timeline_width, 16.0);
            let timeline_theme = frame
                .theme()
                .with_slider_track_thickness(TIMELINE_TRACK_THICKNESS)
                .with_slider_knob_size(TIMELINE_KNOB_SIZE)
                .with_slider_fill_color(p.text)
                .with_slider_knob_color(p.text);
            let changed = with_theme(frame, timeline_theme, |frame| {
                let mut drawn = app.timeline_ratio();
                if frame.slider("##timeline", &mut drawn, 0.0, 1.0) {
                    app.seek_ratio = drawn;
                    true
                } else {
                    false
                }
            });
            if changed {
                if app.duration_ms > 0 {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let position = (f64::from(app.seek_ratio) * app.duration_ms as f64) as u64;
                    app.position_ms = position;
                }
                app.commit_seek();
            }
            timeline_time(frame, &format_duration(app.duration_ms), false);
        });
}

pub(super) fn timeline_time(frame: &mut Frame, value: &str, align_end: bool) {
    let p = palette();
    frame
        .row()
        .width(TIMELINE_TIME_WIDTH)
        .height(16.0)
        .items_center()
        .show(|frame| {
            if align_end {
                kit::fill(frame);
            }
            kit::text(frame, value, type_scale::MICRO, p.text_tertiary);
            if !align_end {
                kit::fill(frame);
            }
        });
}

pub(super) fn auxiliary_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let p = palette();
    let roomy = width >= 200.0;
    frame
        .row()
        .width(width)
        .gap(space::XS)
        .items_center()
        .show(|frame| {
            kit::fill(frame);
            if roomy && let Some(track) = app.current_track() {
                let codec = track.codec.trim().to_ascii_uppercase();
                if !codec.is_empty() {
                    let lossless = LOSSLESS
                        .iter()
                        .any(|format| codec.eq_ignore_ascii_case(format));
                    let (fg, bg) = if lossless {
                        (p.accent_ink, p.accent_soft)
                    } else {
                        (p.text_secondary, p.surface_sunken)
                    };
                    kit::chip(frame, &codec, None, fg, bg);
                    frame.spacer(space::XS);
                }
            }
            if roomy {
                playback_speed_button(app, frame);
            }
            let on_lyrics = app.view == View::Lyrics;
            if kit::icon_button(
                frame,
                "##lyrics-control",
                text(language, Key::Lyrics),
                app_icons.get(Glyph::Lyrics),
                36.0,
                icon_size::MD,
                if on_lyrics { Tone::Active } else { Tone::Ghost },
            )
            .clicked
            {
                if on_lyrics {
                    app.leave_visual_stage();
                } else {
                    app.view = View::Lyrics;
                }
            }
            let on_stage = app.view == View::Visuals;
            if kit::icon_button(
                frame,
                "##stage-control",
                text(language, Key::VisualStage),
                app_icons.get(Glyph::Stage),
                36.0,
                icon_size::MD,
                if on_stage { Tone::Active } else { Tone::Ghost },
            )
            .clicked
            {
                if on_stage {
                    app.leave_visual_stage();
                } else {
                    app.view = View::Visuals;
                }
            }
            let queue_open = app.queue_panel_open();
            if kit::icon_button(
                frame,
                "##queue-toggle",
                text(language, Key::Queue),
                app_icons.get(Glyph::Queue),
                36.0,
                icon_size::MD,
                if queue_open {
                    Tone::Active
                } else {
                    Tone::Ghost
                },
            )
            .clicked
            {
                app.toggle_queue_panel();
            }
        });
}

pub(super) fn volume_control(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    const OVERLAY_ID: &str = "player-volume-overlay";
    const OVERLAY_WIDTH: f32 = 52.0;
    const SLIDER_HEIGHT: f32 = 140.0;
    const VOLUME_STEP: f32 = 0.05;

    let p = palette();
    let clicked = player_icon_button(
        frame,
        app_icons,
        volume_icon(app.volume),
        false,
        text(language, Key::Volume),
    );
    let trigger = frame.response();
    let overlay_hovered = place_hovered(frame, OVERLAY_ID);
    let scrolled = if trigger.hovered || overlay_hovered {
        adjust_float_on_scroll(app.wheel_scroll_y(), &mut app.volume, 0.0, 1.0, VOLUME_STEP)
    } else {
        false
    };

    if clicked {
        app.toggle_mute();
    } else if scrolled {
        app.apply_volume_with_feedback();
    }
    if trigger.hovered || scrolled {
        frame.place_open(OVERLAY_ID);
    }
    let mut slider_changed = false;
    let mut slider_pressed = false;
    if frame.place_is_open(OVERLAY_ID) {
        let anchor = Rect {
            x: trigger.rect.x - ((OVERLAY_WIDTH - trigger.rect.w) * 0.5),
            y: trigger.rect.y,
            w: OVERLAY_WIDTH,
            h: trigger.rect.h,
        };
        let volume_theme = frame
            .theme()
            .with_slider_fill_color(p.accent)
            .with_slider_knob_color(p.text);
        with_theme(frame, volume_theme, |frame| {
            frame.place(
                OVERLAY_ID,
                &PlaceOpts {
                    band: Band::Popup,
                    mode: PlaceMode::Anchored,
                    rect: anchor,
                    transient: true,
                    layout: LayoutOpts {
                        gap: space::XS,
                        padding: Insets::all(space::SM),
                        cross: Align::Center,
                        bg: p.surface_raised,
                        corner_radii: radius::PILL.into(),
                        shadow: p.elevation(),
                        min_width: OVERLAY_WIDTH,
                        ..LayoutOpts::default()
                    },
                    ..PlaceOpts::default()
                },
                |frame| {
                    frame.size_next(0.0, 20.0);
                    kit::text(
                        frame,
                        &format!("{:.0}", f64::from(app.volume) * 100.0),
                        type_scale::CAPTION,
                        p.text_secondary,
                    );
                    frame.size_next(28.0, SLIDER_HEIGHT);
                    slider_changed = frame.slider_with(
                        text(language, Key::Volume),
                        &mut app.volume,
                        0.0,
                        1.0,
                        &SliderOpts {
                            step: VOLUME_STEP,
                            vertical: true,
                        },
                    );
                    slider_pressed = frame.response().pressed;
                },
            );
        });
    }

    if slider_changed {
        app.apply_volume_with_feedback();
    }
    if frame.place_is_open(OVERLAY_ID)
        && !trigger.hovered
        && !trigger.pressed
        && !overlay_hovered
        && !slider_pressed
    {
        frame.place_close(OVERLAY_ID);
    }
}

/// A small pill floating above the player card.
fn player_toast(
    app: &App,
    frame: &mut Frame,
    id: &str,
    label: &str,
    opacity: f32,
    offset_y: f32,
    width: f32,
    height: f32,
) {
    let _ = app;
    let p = palette();
    let opacity = opacity.clamp(0.0, 1.0);
    let fade = |c: Color| c.with_alpha(metric_alpha(f32::from(c.a()) * opacity));
    let toast_width =
        (frame.measure_text(label, type_scale::LABEL).width + space::XXL * 2.0).max(160.0);
    frame.place(
        id,
        &PlaceOpts {
            band: Band::Notify,
            mode: PlaceMode::Exact,
            rect: Rect {
                x: ((width - toast_width) * 0.5).max(8.0),
                y: (height - ROOT_PAD - PLAYER_HEIGHT - 52.0 + offset_y).max(8.0),
                w: toast_width,
                h: 38.0,
            },
            transient: false,
            layout: LayoutOpts {
                padding: Insets::all(space::SM + space::XXS),
                cross: Align::Center,
                bg: fade(p.surface_raised),
                corner_radii: radius::PILL.into(),
                shadow: Shadow::new(0.0, 8.0, 24.0, 0.0, fade(p.shadow)),
                min_width: toast_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::default()
        },
        |frame| {
            frame
                .text(label)
                .size(type_scale::LABEL)
                .weight(600.0)
                .color(fade(p.text))
                .show();
        },
    );
}

pub(super) fn playback_mode_toast(
    app: &App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
) {
    let Some(toast) = app.playback_mode_toast() else {
        return;
    };
    player_toast(
        app,
        frame,
        "playback-mode-toast",
        playback_mode_label(language, toast.mode),
        toast.opacity,
        toast.offset_y,
        width,
        height,
    );
}

pub(super) fn playback_speed_toast(
    app: &App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
) {
    let Some(toast) = app.playback_speed_toast() else {
        return;
    };
    let label = format!("{}: {}", text(language, Key::PlaybackSpeed), toast.speed);
    player_toast(
        app,
        frame,
        "playback-speed-toast",
        &label,
        toast.opacity,
        toast.offset_y,
        width,
        height,
    );
}

pub(super) fn playback_speed_button(app: &mut App, frame: &mut Frame) {
    let p = palette();
    let speed = app.playback_speed;
    let active = !speed.is_normal();
    let label = format!("{speed}");
    let (response, ()) = frame
        .row()
        .id_label("##speed-control", &label)
        .height(28.0)
        .padding_xy(space::SM, 0.0)
        .items_center()
        .bg(if active {
            p.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .corner_radii(radius::PILL)
        .show(|frame| {
            frame
                .text(&label)
                .size(type_scale::CAPTION)
                .weight(650.0)
                .color(if active {
                    p.accent_ink
                } else {
                    p.text_secondary
                })
                .show();
        });
    if response.clicked {
        app.cycle_playback_speed();
    } else if response.hovered {
        let scroll_y = app.wheel_scroll_y();
        if scroll_y > f32::EPSILON {
            app.cycle_playback_speed();
        } else if scroll_y < -f32::EPSILON {
            app.cycle_playback_speed_reverse();
        }
    }
}

pub(super) fn playback_mode_label(language: Language, mode: PlaybackMode) -> &'static str {
    match mode {
        PlaybackMode::Sequential => text(language, Key::Sequential),
        PlaybackMode::RepeatOne => text(language, Key::RepeatOne),
        PlaybackMode::Shuffle => text(language, Key::Shuffle),
    }
}

/// Transport and volume glyphs the player card draws through one switch.
#[derive(Debug, Clone, Copy)]
pub(super) enum PlayerIcon {
    Mode(Glyph),
    Previous,
    Play,
    Pause,
    Next,
    VolumeMuted,
    VolumeLow,
    VolumeHigh,
}

pub(super) fn volume_icon(volume: f32) -> PlayerIcon {
    if volume <= 0.001 {
        PlayerIcon::VolumeMuted
    } else if volume < 0.5 {
        PlayerIcon::VolumeLow
    } else {
        PlayerIcon::VolumeHigh
    }
}

fn player_glyph(app_icons: &Icons, icon: PlayerIcon) -> (&'static str, optics_ui_icon_id) {
    match icon {
        PlayerIcon::Mode(glyph) => ("##player-mode", app_icons.get(glyph)),
        PlayerIcon::Previous => ("##player-previous", app_icons.get(Glyph::SkipBack)),
        PlayerIcon::Play => ("##player-play", app_icons.get(Glyph::Play)),
        PlayerIcon::Pause => ("##player-pause", app_icons.get(Glyph::Pause)),
        PlayerIcon::Next => ("##player-next", app_icons.get(Glyph::SkipForward)),
        PlayerIcon::VolumeMuted => ("##player-vol-muted", app_icons.get(Glyph::VolumeMute)),
        PlayerIcon::VolumeLow => ("##player-vol-low", app_icons.get(Glyph::VolumeLow)),
        PlayerIcon::VolumeHigh => ("##player-vol-high", app_icons.get(Glyph::VolumeHigh)),
    }
}

/// One transport button. Play/pause is the card's primary action: a solid
/// accent disc. `active` tints a toggle (playback mode).
pub(super) fn player_icon_button(
    frame: &mut Frame,
    app_icons: &Icons,
    icon: PlayerIcon,
    active: bool,
    label: &str,
) -> bool {
    let (id, icon_id) = player_glyph(app_icons, icon);
    let label = if label.is_empty() {
        id.trim_start_matches('#')
    } else {
        label
    };
    let (box_size, glyph_size, tone) = match icon {
        PlayerIcon::Play | PlayerIcon::Pause => (44.0, 20.0, Tone::Primary),
        PlayerIcon::Previous | PlayerIcon::Next => (36.0, 20.0, Tone::Ghost),
        _ => (
            36.0,
            icon_size::MD,
            if active { Tone::Active } else { Tone::Ghost },
        ),
    };
    kit::icon_button(frame, id, label, icon_id, box_size, glyph_size, tone).clicked
}
