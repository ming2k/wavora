//! The floating player card: now playing, transport, timeline, and the
//! listening tools (format, speed, volume, lyrics, queue).

use super::kit::{self, Tone};
use super::shared::{metadata_parts, metric_alpha};
use super::*;
use crate::ui_widgets::tokens::player as bar;
use optics_ui::{IconId, Response, Style};
use wavora_media::file_uri_to_path;

pub(super) const TRACK_INFO_OVERLAY_ID: &str = "player-track-info-overlay";
pub(super) const VOLUME_OVERLAY: &std::ffi::CStr = c"player-volume-overlay";
const SPEED_OVERLAY: &std::ffi::CStr = c"player-speed-overlay";
pub(super) const VOLUME_OVERLAY_ID: &str = overlay_id(VOLUME_OVERLAY);
pub(super) const SPEED_OVERLAY_ID: &str = overlay_id(SPEED_OVERLAY);
pub(super) const PLAYER_PLAYLIST_OVERLAY_ID: &str = "player-playlist-overlay";

// Derive the Rust placement ID from the native hover ID at compile time.
const fn overlay_id(id: &std::ffi::CStr) -> &str {
    match id.to_str() {
        Ok(id) => id,
        Err(_) => panic!("invalid overlay ID"),
    }
}

/// Shared floating-surface styling for all player bar popovers so track info,
/// speed selector, volume slider, and playlist picker share one surface language
/// (flat borderless `surface_raised`, `radius::LG` matching `PopupMenu`).
fn player_popover_layout(
    p: &crate::ui_widgets::Palette,
    min_width: f32,
    padding: f32,
    gap: f32,
    cross: Align,
) -> LayoutOpts {
    LayoutOpts {
        gap,
        padding: Insets::all(padding),
        cross,
        bg: p.surface_raised,
        corner_radii: radius::LG.into(),
        shadow: p.elevation_popover(),
        min_width,
        ..LayoutOpts::default()
    }
}

const PLAYER_PAD_X: f32 = space::LG;
const PLAYER_GAP: f32 = space::MD;
pub(super) const PLAYER_CHROME: f32 = PLAYER_PAD_X * 2.0 + PLAYER_GAP * 2.0;
pub(super) const STAGE_PRIMARY_TRANSPORT_SIZE: f32 = 44.0;
const STAGE_SECONDARY_TRANSPORT_SIZE: f32 = 36.0;
const STAGE_PRIMARY_GLYPH_SIZE: f32 = 28.0;
const STAGE_DOCK_PRIMARY_SIZE: f32 = 32.0;
const STAGE_DOCK_SECONDARY_SIZE: f32 = 28.0;
const STAGE_DOCK_TIMELINE_HEIGHT: f32 = 14.0;
pub(super) const STAGE_DOCK_CONTROLS_HEIGHT: f32 =
    STAGE_DOCK_PRIMARY_SIZE + space::XS + STAGE_DOCK_TIMELINE_HEIGHT;
pub(super) const STAGE_DOCK_HEIGHT: f32 = STAGE_DOCK_CONTROLS_HEIGHT + space::SM * 2.0 + 2.0;
pub(super) const STAGE_MINIMAL_CONTROLS_HEIGHT: f32 = STAGE_PRIMARY_TRANSPORT_SIZE;
const STAGE_TIMELINE_TIME_ROW_H: f32 = 14.0;
const STAGE_TIMELINE_TO_TIME_GAP: f32 = space::XXS;
const STAGE_TIME_TO_TRANSPORT_GAP: f32 = space::SM;
pub(super) const STAGE_PROGRESS_ONLY_HEIGHT: f32 =
    TIMELINE_HEIGHT + STAGE_TIMELINE_TO_TIME_GAP + STAGE_TIMELINE_TIME_ROW_H;
const PLAYER_BUTTON_SIZE: f32 = control::SM;
pub(super) const TIMELINE_HEIGHT: f32 = 16.0;
pub(super) const STAGE_CONTROLS_HEIGHT: f32 = TIMELINE_HEIGHT
    + STAGE_TIMELINE_TO_TIME_GAP
    + STAGE_TIMELINE_TIME_ROW_H
    + STAGE_TIME_TO_TRANSPORT_GAP
    + STAGE_PRIMARY_TRANSPORT_SIZE;
const TRANSPORT_FIVE_BUTTONS_WIDTH: f32 = PLAYER_BUTTON_SIZE * 5.0;
const TRANSPORT_FIVE_COMPACT_WIDTH: f32 = TRANSPORT_FIVE_BUTTONS_WIDTH + space::XS * 6.0;
const TRANSPORT_THREE_COMPACT_WIDTH: f32 = PLAYER_BUTTON_SIZE * 3.0 + space::XS * 4.0;

const AUX_MIN_WIDTH: f32 = PLAYER_BUTTON_SIZE * 3.0 + space::XS * 3.0;
const AUX_QUEUE_ONLY_WIDTH: f32 = PLAYER_BUTTON_SIZE + space::XS;

/// Horizontal allocation across the player card's three zones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PlayerBarLayout {
    pub(super) track: f32,
    pub(super) controls: f32,
    pub(super) aux: f32,
}

/// Allocates `width` across track info, centered transport, and auxiliary tools
/// so the three zones plus padding and gaps never exceed the card width.
fn player_bar_layout(width: f32) -> PlayerBarLayout {
    let avail = (width - PLAYER_CHROME).max(3.0);
    // Shrink the timeline first, then the side groups, then drop both mode
    // buttons together. Equal side widths keep Play stationary across changes.
    let preferred = (avail * 0.42).clamp(bar::MIN_CONTROLS, bar::MAX_CONTROLS);
    let compact = (avail - AUX_MIN_WIDTH * 2.0).max(TRANSPORT_FIVE_BUTTONS_WIDTH);
    let controls = preferred
        .min(compact)
        .min((avail - AUX_QUEUE_ONLY_WIDTH * 2.0).max(1.0));
    let side = (avail - controls) * 0.5;
    PlayerBarLayout {
        track: side,
        controls,
        aux: side,
    }
}

pub(super) fn player_bar(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
) {
    let p = palette();
    let layout = player_bar_layout(width);
    frame.size_next(width, PLAYER_HEIGHT);
    frame
        .row()
        .width(width)
        .height(PLAYER_HEIGHT)
        .gap(PLAYER_GAP)
        .padding_xy(PLAYER_PAD_X, 0.0)
        .items_center()
        .bg(p.surface)
        .corner_radii(radius::LG)
        .show(|frame| {
            // Keep the transport centered as the now-playing group changes width.
            frame
                .row()
                .width(layout.track)
                .items_center()
                .show(|frame| {
                    now_playing_panel(app, frame, app_icons, layout.track, artwork, language);
                });
            playback_controls(app, frame, app_icons, layout.controls, language);
            auxiliary_controls(app, frame, app_icons, layout.aux, language);
        });
}

/// Frameless toggle tone for player bar controls: transparent surface,
/// foreground lifts on hover, and active state switches to accent ink without
/// adding a background box.
const fn player_toggle_tone(active: bool) -> Tone {
    if active { Tone::Accent } else { Tone::Ghost }
}

/// Solid heart already communicates the favorited state; keep the button
/// frameless (`Tone::Accent`) rather than double-encoding it with a pill
/// background.
pub(super) const fn favorite_button_tone(favorite: bool) -> Tone {
    player_toggle_tone(favorite)
}

fn now_playing_panel(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    artwork: Option<ArtworkTexture>,
    language: Language,
) {
    const INFO: &str = "##now-playing-info-trigger";

    let p = palette();
    let current = app.current_track();
    let show_favorite = current.is_some() && width >= bar::MIN_FAVORITE_WIDTH;
    let (primary, album) = current.map_or(("", None), |track| {
        metadata_parts(&track.artist, &track.album)
    });
    let artwork_size = if width >= bar::MIN_COVER_WIDTH {
        bar::COVER
    } else if width >= bar::MIN_COMPACT_WIDTH {
        bar::COVER_COMPACT
    } else {
        0.0
    };
    let favorite_gap = space::XS;
    let measure = |value: &str| frame.measure_text(value, type_scale::CAPTION).width.ceil();
    let primary_width = measure(primary);
    let album_label = album.map(|name| format!("  ·  {name}"));
    let album_width = album_label.as_deref().map_or(0.0, measure);
    let cover = if artwork_size > 0.0 {
        artwork_size + space::MD
    } else {
        0.0
    };
    let favorite_width = if show_favorite {
        favorite_gap + PLAYER_BUTTON_SIZE
    } else {
        0.0
    };
    let fixed = space::XS * 2.0 + cover + favorite_width;
    let show_album = width - fixed >= primary_width + album_width.min(bar::MIN_ALBUM_WIDTH);
    let motion = frame.motion(INFO);
    let info_fill = if current.is_some() {
        p.media_fill(false, motion.hover_t, motion.active_t)
    } else {
        Color::TRANSPARENT
    };
    let group_width = current.map_or(width, |track| {
        // measure_text uses regular weight, so leave room for the semibold title.
        let title = frame.measure_text(&track.title, type_scale::BODY).width * 1.06;
        let subtitle = primary_width + if show_album { album_width } else { 0.0 };
        (fixed + title.max(subtitle).ceil()).min(width)
    });
    let text_width = (group_width - fixed).max(0.0);
    let mut copied = false;
    let mut toggle_favorite = false;
    frame
        .row()
        .width(group_width)
        .gap(favorite_gap)
        .items_center()
        .show(|frame| {
            // Clicking the now-playing summary opens a compact floating card
            // with the current track's full metadata.
            let (response, ()) = frame
                .row()
                .id_label(INFO, text(language, Key::TrackInfo))
                .bg(info_fill)
                .flex(1.0)
                .gap(if artwork_size > 0.0 { space::MD } else { 0.0 })
                .padding(space::XS)
                .items_center()
                .corner_radii(radius::MD)
                .show(|frame| {
                    if artwork_size > 0.0 {
                        kit::artwork(
                            frame,
                            app_icons,
                            artwork,
                            artwork_size,
                            radius::SM,
                            Glyph::Music,
                        );
                    }
                    frame.column().flex(1.0).gap(space::XS).show(|frame| {
                        if let Some(track) = current {
                            kit::text_strong(frame, &track.title, type_scale::BODY, p.text);
                            if let Some(name) = album_label.as_deref().filter(|_| show_album) {
                                frame.row().width(text_width).items_center().show(|frame| {
                                    kit::text(
                                        frame,
                                        primary,
                                        type_scale::CAPTION,
                                        p.text_secondary,
                                    );
                                    frame.flex(1.0);
                                    kit::text_clip(
                                        frame,
                                        name,
                                        type_scale::CAPTION,
                                        p.album_text(),
                                    );
                                });
                            } else if !primary.is_empty() {
                                kit::text_clip(
                                    frame,
                                    primary,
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
            if current.is_some() {
                if response.clicked {
                    frame.place_toggle(TRACK_INFO_OVERLAY_ID);
                }
            } else if frame.place_is_open(TRACK_INFO_OVERLAY_ID) {
                frame.place_close(TRACK_INFO_OVERLAY_ID);
            }
            if frame.place_is_open(TRACK_INFO_OVERLAY_ID)
                && let Some(track) = current
            {
                copied = track_info_popover(
                    frame,
                    app_icons,
                    track,
                    app.playback_diagnostics().map(|stats| stats.source),
                    artwork,
                    language,
                );
            }
            if show_favorite && let Some(track) = current {
                let favorite = track.favorite;
                let label = if favorite {
                    text(language, Key::RemoveFromFavorites)
                } else {
                    text(language, Key::AddToFavorites)
                };
                toggle_favorite = kit::icon_button(
                    frame,
                    "##fav-btn",
                    label,
                    app_icons.pick(Glyph::Heart, favorite),
                    PLAYER_BUTTON_SIZE,
                    icon_size::MD,
                    favorite_button_tone(favorite),
                )
                .clicked;
            }
        });
    if copied {
        app.set_toast(text(language, Key::PathCopied).to_string(), false);
    }
    if toggle_favorite {
        app.toggle_current_favorite();
    }
}

fn audio_detail_rows(
    sample_rate: u32,
    bits: Option<u32>,
    channels: u16,
    average_kbps: Option<u64>,
) -> impl Iterator<Item = (Key, String)> {
    [
        (
            Key::SampleRate,
            (sample_rate > 0).then(|| format!("{} kHz", f64::from(sample_rate) / 1000.0)),
        ),
        (
            Key::BitDepth,
            bits.filter(|&n| n > 0).map(|n| format!("{n} bit")),
        ),
        (Key::Channels, (channels > 0).then(|| channels.to_string())),
        (
            Key::AverageBitrate,
            average_kbps
                .filter(|&n| n > 0)
                .map(|n| format!("≈{n} kbps")),
        ),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value?)))
}

fn track_info_popover(
    frame: &mut Frame,
    app_icons: &Icons,
    track: &Track,
    source: Option<wavora_media::StreamFormat>,
    artwork: Option<ArtworkTexture>,
    language: Language,
) -> bool {
    const CARD_WIDTH: f32 = 360.0;
    const ARTWORK_SIZE: f32 = 60.0;
    const ROW_HEIGHT: f32 = 24.0;

    let p = palette();
    let label_width = [
        Key::SampleRate,
        Key::AverageBitrate,
        Key::Channels,
        Key::BitDepth,
    ]
    .into_iter()
    .map(|key| {
        frame
            .measure_text(text(language, key), type_scale::CAPTION)
            .width
            .ceil()
    })
    .fold(64.0, f32::max);
    let codec = source.map_or_else(
        || track.codec.trim().to_ascii_uppercase(),
        |src| src.codec.to_owned(),
    );
    let location = file_uri_to_path(&track.uri)
        .map_or_else(|| track.uri.clone(), |path| path.display().to_string());
    let mut copy_clicked = false;

    frame.place(
        TRACK_INFO_OVERLAY_ID,
        &PlaceOpts {
            band: Band::Popup,
            mode: PlaceMode::Centered,
            transient: true,
            interactive: true,
            layout: player_popover_layout(&p, CARD_WIDTH, space::LG, space::LG, Align::Stretch),
            ..PlaceOpts::default()
        },
        |frame| {
            let inner_width = CARD_WIDTH - space::LG * 2.0;
            let header_text_width = (inner_width - ARTWORK_SIZE - space::MD).max(1.0);
            frame
                .row()
                .width(inner_width)
                .gap(space::MD)
                .items_center()
                .show(|frame| {
                    kit::artwork(
                        frame,
                        app_icons,
                        artwork,
                        ARTWORK_SIZE,
                        radius::MD,
                        Glyph::Music,
                    );
                    frame
                        .column()
                        .width(header_text_width)
                        .gap(space::XS)
                        .show(|frame| {
                            frame
                                .text(&track.title)
                                .width(header_text_width)
                                .max_width(header_text_width)
                                .size(type_scale::BODY)
                                .weight(600.0)
                                .color(p.text)
                                .ellipsis()
                                .show();
                            if !track.artist.trim().is_empty() {
                                frame
                                    .text(&track.artist)
                                    .width(header_text_width)
                                    .max_width(header_text_width)
                                    .size(type_scale::CAPTION)
                                    .color(p.text_secondary)
                                    .ellipsis()
                                    .show();
                            }
                        });
                });

            let value_width = (inner_width - label_width - space::SM).max(1.0);
            let detail_row = |frame: &mut Frame, label: &str, value: &str| {
                frame
                    .row()
                    .width(inner_width)
                    .height(ROW_HEIGHT)
                    .gap(space::SM)
                    .items_center()
                    .show(|frame| {
                        frame.row().width(label_width).show(|frame| {
                            kit::text(frame, label, type_scale::CAPTION, p.text_tertiary);
                        });
                        frame.row().width(value_width).show(|frame| {
                            frame
                                .text(value)
                                .width(value_width)
                                .max_width(value_width)
                                .size(type_scale::CAPTION)
                                .color(p.text)
                                .ellipsis()
                                .show();
                        });
                    });
            };

            let location_width =
                (inner_width - label_width - ROW_HEIGHT - space::SM * 2.0).max(1.0);
            frame
                .column()
                .width(inner_width)
                .gap(space::XS)
                .show(|frame| {
                    if !track.artist.trim().is_empty() {
                        detail_row(frame, text(language, Key::Artist), &track.artist);
                    }
                    if !track.album.trim().is_empty() && track.album != "Local music" {
                        detail_row(frame, text(language, Key::Album), &track.album);
                    }
                    detail_row(
                        frame,
                        text(language, Key::Duration),
                        &format_duration(track.duration_ms),
                    );
                    if !codec.is_empty() {
                        detail_row(frame, text(language, Key::Format), &codec);
                    }
                    if let Some(src) = source {
                        for (key, value) in audio_detail_rows(
                            src.sample_rate,
                            src.bits,
                            src.channels,
                            src.average_kbps,
                        ) {
                            detail_row(frame, text(language, key), &value);
                        }
                    }
                    frame
                        .row()
                        .width(inner_width)
                        .height(ROW_HEIGHT)
                        .gap(space::SM)
                        .items_center()
                        .show(|frame| {
                            frame.row().width(label_width).show(|frame| {
                                kit::text(
                                    frame,
                                    text(language, Key::Location),
                                    type_scale::CAPTION,
                                    p.text_tertiary,
                                );
                            });
                            frame.row().width(location_width).show(|frame| {
                                frame
                                    .text(&location)
                                    .width(location_width)
                                    .max_width(location_width)
                                    .size(type_scale::MICRO)
                                    .color(p.text_secondary)
                                    .ellipsis()
                                    .show();
                            });
                            if kit::icon_button(
                                frame,
                                "##track-info-copy-path",
                                text(language, Key::CopyPath),
                                app_icons.get(Glyph::Copy),
                                ROW_HEIGHT,
                                icon_size::SM,
                                Tone::Ghost,
                            )
                            .clicked
                            {
                                copy_clicked = true;
                            }
                        });
                });
        },
    );

    if copy_clicked {
        frame.copy(&location);
    }
    copy_clicked
}

/// Dock deck transport & scrubber (`deck.style = "dock"`):
/// unified stage-language transport buttons (subtle frosted circular badge on
/// play/pause) paired above a slim knobless hairline scrubber.
pub(super) fn stage_dock_playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
    show_controls: bool,
    show_progress: bool,
) {
    if !show_controls && !show_progress {
        return;
    }
    let transport_gap = if width >= 160.0 { space::MD } else { space::XS };
    frame
        .column()
        .width(width)
        .height(STAGE_DOCK_CONTROLS_HEIGHT)
        .gap(if show_controls && show_progress {
            space::XS
        } else {
            0.0
        })
        .cross(Align::Stretch)
        .show(|frame| {
            if !show_controls || !show_progress {
                kit::fill(frame);
            }
            if show_controls {
                frame
                    .row()
                    .width(width)
                    .height(STAGE_DOCK_PRIMARY_SIZE)
                    .gap(transport_gap)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        if stage_dock_transport_button(
                            frame,
                            "##stage-dock-prev",
                            text(language, Key::PreviousTrack),
                            app_icons.get(Glyph::SkipBack),
                            false,
                        ) {
                            app.previous();
                        }
                        let playing = app.playback_state.is_active();
                        if stage_dock_transport_button(
                            frame,
                            "##stage-dock-play-pause",
                            text(language, if playing { Key::Pause } else { Key::Play }),
                            app_icons.get(if playing { Glyph::Pause } else { Glyph::Play }),
                            true,
                        ) {
                            app.toggle_playback();
                        }
                        if stage_dock_transport_button(
                            frame,
                            "##stage-dock-next",
                            text(language, Key::NextTrack),
                            app_icons.get(Glyph::SkipForward),
                            false,
                        ) {
                            app.next();
                        }
                        kit::fill(frame);
                    });
            }
            if show_progress {
                stage_hairline_timeline(
                    app,
                    frame,
                    "##stage-dock-timeline",
                    width,
                    STAGE_DOCK_TIMELINE_HEIGHT,
                    3.0,
                    4.5,
                );
            }
            if !show_controls || !show_progress {
                kit::fill(frame);
            }
        });
}

fn stage_dock_transport_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: IconId,
    primary: bool,
) -> bool {
    let fg = palette().stage_ink(255);
    let motion = frame.motion(id);
    let (box_size, glyph_size, bg, icon_color) = if primary {
        let bg = fg
            .with_alpha(26)
            .lerp(fg.with_alpha(44), motion.hover_t)
            .lerp(fg.with_alpha(64), motion.active_t);
        (
            STAGE_DOCK_PRIMARY_SIZE,
            icon_size::MD * (1.0 - 0.06 * motion.active_t),
            bg,
            fg,
        )
    } else {
        let bg = Color::TRANSPARENT
            .lerp(fg.with_alpha(18), motion.hover_t)
            .lerp(fg.with_alpha(32), motion.active_t);
        let icon_color = palette()
            .stage_ink(168)
            .lerp(fg, motion.hover_t.max(motion.active_t));
        (
            STAGE_DOCK_SECONDARY_SIZE,
            icon_size::SM * (1.0 - 0.06 * motion.active_t),
            bg,
            icon_color,
        )
    };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .width(box_size)
        .height(box_size)
        .items_center()
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            kit::fill(frame);
            kit::glyph(frame, icon_id, glyph_size, icon_color);
            kit::fill(frame);
        });
    kit::track_tooltip(id, label, response.rect, response.hovered, response.clicked);
    response.clicked
}

/// Hairline scrubber with hover/drag time reveal only (used when `airy` deck
/// enables `progress = true, controls = false`).
pub(super) fn stage_airy_progress_only(app: &mut App, frame: &mut Frame, width: f32) {
    frame
        .column()
        .width(width)
        .gap(0.0)
        .cross(Align::Stretch)
        .show(|frame| {
            let engage = lyrics_card_timeline(app, frame, width);
            frame.spacer(STAGE_TIMELINE_TO_TIME_GAP);
            render_stage_timeline_times(app, frame, width, engage);
        });
}

/// Minimal frameless stage transport: Previous / Play-Pause / Next glyphs only,
/// with no timeline scrubber.
pub(super) fn stage_minimal_playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let transport_gap = if width >= TRANSPORT_THREE_COMPACT_WIDTH {
        space::XL
    } else {
        space::SM
    };
    frame
        .row()
        .width(width)
        .height(STAGE_PRIMARY_TRANSPORT_SIZE)
        .gap(transport_gap)
        .items_center()
        .show(|frame| {
            kit::fill(frame);
            if stage_transport_button(
                frame,
                "##stage-min-prev",
                text(language, Key::PreviousTrack),
                app_icons.get(Glyph::SkipBack),
                false,
            ) {
                app.previous();
            }
            let playing = app.playback_state.is_active();
            if stage_transport_button(
                frame,
                "##stage-min-play-pause",
                text(language, if playing { Key::Pause } else { Key::Play }),
                app_icons.get(if playing { Glyph::Pause } else { Glyph::Play }),
                true,
            ) {
                app.toggle_playback();
            }
            if stage_transport_button(
                frame,
                "##stage-min-next",
                text(language, Key::NextTrack),
                app_icons.get(Glyph::SkipForward),
                false,
            ) {
                app.next();
            }
            kit::fill(frame);
        });
}

/// Elastic, Zen-styled transport for the immersive Lyrics card:
/// a pure edge-to-edge hairline scrubber (no digital timestamp clutter)
/// paired above monochrome Previous / Play-Pause / Next buttons
/// that anchor the bottom of the card over any album artwork or VFX palette.
/// Formats `(elapsed, remaining)` timestamps for the engaged stage scrubber.
pub(super) fn stage_timeline_readout(ratio: f32, duration_ms: u64) -> (String, String) {
    let clamped = ratio.clamp(0.0, 1.0);
    let elapsed_ms = (f64::from(clamped) * duration_ms as f64).round() as u64;
    let remaining_ms = duration_ms.saturating_sub(elapsed_ms);
    (
        format_duration(elapsed_ms),
        format!("-{}", format_duration(remaining_ms)),
    )
}

/// Borderless, frameless playback controls for the Lyrics now-playing card:
/// hairline scrubber with animated hover/drag thickness, luminance, and time
/// reveal paired with sculpted, frameless transport glyphs.
pub(super) fn lyrics_card_playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let transport_gap = if width >= TRANSPORT_THREE_COMPACT_WIDTH {
        space::XL
    } else {
        space::SM
    };
    frame
        .column()
        .width(width)
        .gap(0.0)
        .cross(Align::Stretch)
        .show(|frame| {
            let engage = lyrics_card_timeline(app, frame, width);
            frame.spacer(STAGE_TIMELINE_TO_TIME_GAP);
            render_stage_timeline_times(app, frame, width, engage);
            frame.spacer(STAGE_TIME_TO_TRANSPORT_GAP);
            frame
                .row()
                .width(width)
                .height(STAGE_PRIMARY_TRANSPORT_SIZE)
                .gap(transport_gap)
                .items_center()
                .show(|frame| {
                    kit::fill(frame);
                    if stage_transport_button(
                        frame,
                        "##stage-prev",
                        text(language, Key::PreviousTrack),
                        app_icons.get(Glyph::SkipBack),
                        false,
                    ) {
                        app.previous();
                    }
                    let playing = app.playback_state.is_active();
                    if stage_transport_button(
                        frame,
                        "##stage-play-pause",
                        text(language, if playing { Key::Pause } else { Key::Play }),
                        app_icons.get(if playing { Glyph::Pause } else { Glyph::Play }),
                        true,
                    ) {
                        app.toggle_playback();
                    }
                    if stage_transport_button(
                        frame,
                        "##stage-next",
                        text(language, Key::NextTrack),
                        app_icons.get(Glyph::SkipForward),
                        false,
                    ) {
                        app.next();
                    }
                    kit::fill(frame);
                });
        });
}

fn render_stage_timeline_times(app: &App, frame: &mut Frame, width: f32, reveal: f32) {
    let alpha = (165.0 * reveal.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    // Fixed-height slot prevents any vertical shift of the transport row when
    // timestamps fade in on hover/drag.
    frame
        .row()
        .width(width)
        .height(STAGE_TIMELINE_TIME_ROW_H)
        .items_center()
        .show(|frame| {
            if alpha == 0 {
                return;
            }
            let (elapsed, remaining) =
                stage_timeline_readout(app.timeline_ratio(), app.duration_ms);
            let color = palette().stage_ink(alpha);
            frame.push_style(palette().stage_style(color));
            kit::text(frame, &elapsed, type_scale::MICRO, color);
            kit::fill(frame);
            kit::text(frame, &remaining, type_scale::MICRO, color);
            frame.pop_style();
        });
}

fn stage_transport_button(
    frame: &mut Frame,
    id: &str,
    label: &str,
    icon_id: IconId,
    primary: bool,
) -> bool {
    let fg = palette().stage_ink(255);
    let motion = frame.motion(id);
    // Pure frameless stage transport: at rest both primary and secondary glyphs
    // float directly over the backdrop with clear size & luminance hierarchy
    // (no heavy gray disc). Hover & press smoothly animate luminance, subtle
    // wash, and tactile glyph press scale via optics' retained node motion.
    let (box_size, glyph_size, bg, icon_color) = if primary {
        let bg = Color::TRANSPARENT
            .lerp(fg.with_alpha(22), motion.hover_t)
            .lerp(fg.with_alpha(38), motion.active_t);
        let icon_color = palette()
            .stage_ink(238)
            .lerp(fg, motion.hover_t.max(motion.active_t));
        (
            STAGE_PRIMARY_TRANSPORT_SIZE,
            STAGE_PRIMARY_GLYPH_SIZE * (1.0 - 0.06 * motion.active_t),
            bg,
            icon_color,
        )
    } else {
        let icon_color = palette()
            .stage_ink(155)
            .lerp(fg, motion.hover_t.max(motion.active_t));
        (
            STAGE_SECONDARY_TRANSPORT_SIZE,
            icon_size::LG * (1.0 - 0.06 * motion.active_t),
            Color::TRANSPARENT,
            icon_color,
        )
    };
    let (response, ()) = frame
        .row()
        .id_label(id, label)
        .width(box_size)
        .height(box_size)
        .items_center()
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::PILL)
        .show(|frame| {
            kit::fill(frame);
            kit::glyph(frame, icon_id, glyph_size, icon_color);
            kit::fill(frame);
        });
    kit::track_tooltip(id, label, response.rect, response.hovered, response.clicked);
    response.clicked
}

fn lyrics_card_timeline(app: &mut App, frame: &mut Frame, width: f32) -> f32 {
    stage_hairline_timeline(
        app,
        frame,
        "##lyrics-card-timeline",
        width,
        TIMELINE_HEIGHT,
        3.5,
        5.5,
    )
}

fn stage_hairline_timeline(
    app: &mut App,
    frame: &mut Frame,
    id: &str,
    width: f32,
    height: f32,
    rest_thickness: f32,
    engaged_thickness: f32,
) -> f32 {
    let fg = palette().stage_ink(255);
    let motion = frame.motion(id);
    let engage = motion.hover_t.max(motion.active_t);
    let track_w = width.max(1.0);
    app.set_timeline_width(track_w);
    frame.size_next(track_w, height);
    // Knobless Zen hairline scrubber: smoothly animates thickness, track wash,
    // and fill luminance on hover/drag.
    let thickness = rest_thickness + (engaged_thickness - rest_thickness) * engage;
    let track_alpha = (48.0 + 24.0 * engage).round().clamp(0.0, 255.0) as u8;
    let fill_alpha = (220.0 + 35.0 * engage).round().clamp(0.0, 255.0) as u8;
    let timeline_theme = frame
        .theme()
        .with_slider_track_thickness(thickness)
        .with_slider_knob_size(0.0)
        .with_slider_track_color(fg.with_alpha(track_alpha))
        .with_slider_fill_color(fg.with_alpha(fill_alpha))
        .with_slider_knob_color(Color::TRANSPARENT);
    timeline_slider(app, frame, id, timeline_theme);
    engage
}

fn timeline_slider(app: &mut App, frame: &mut Frame, id: &str, theme: optics_ui::Theme) {
    let mut drawn = app.timeline_ratio();
    let changed = with_theme(frame, theme, |frame| frame.slider(id, &mut drawn, 0.0, 1.0));
    if frame.response().focused {
        kit::SLIDER_FOCUSED.set(true);
    }
    if changed {
        app.edit_timeline(drawn);
    }
}

fn mode_button(
    app: &mut App,
    frame: &mut Frame,
    icons: &Icons,
    language: Language,
    mode: PlaybackMode,
) {
    let (id, glyph) = match mode {
        PlaybackMode::Shuffle => ("##player-shuffle", Glyph::Shuffle),
        PlaybackMode::RepeatOne => ("##player-repeat-one", Glyph::RepeatOne),
        PlaybackMode::Sequential => return,
    };
    let active = app.playback_mode == mode;
    let target = if active {
        PlaybackMode::Sequential
    } else {
        mode
    };
    if kit::icon_button(
        frame,
        id,
        playback_mode_label(language, target),
        icons.get(glyph),
        PLAYER_BUTTON_SIZE,
        icon_size::MD,
        player_toggle_tone(active),
    )
    .clicked
    {
        app.set_playback_mode(target);
    }
}

fn playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let show_secondary_transport = width >= TRANSPORT_FIVE_BUTTONS_WIDTH;
    let transport_gap = if show_secondary_transport {
        if width >= bar::MIN_CONTROLS {
            space::MD
        } else if width >= TRANSPORT_FIVE_COMPACT_WIDTH {
            space::XS
        } else {
            0.0
        }
    } else if width >= TRANSPORT_THREE_COMPACT_WIDTH {
        space::XS
    } else {
        0.0
    };
    frame
        .column()
        .width(width)
        .gap(space::XS)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .height(PLAYER_BUTTON_SIZE)
                .gap(transport_gap)
                .items_center()
                .show(|frame| {
                    kit::fill(frame);
                    if show_secondary_transport {
                        mode_button(app, frame, app_icons, language, PlaybackMode::Shuffle);
                    }
                    if player_icon_button(
                        frame,
                        app_icons,
                        PlayerIcon::Previous,
                        text(language, Key::PreviousTrack),
                    ) {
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
                        text(language, if playing { Key::Pause } else { Key::Play }),
                    ) {
                        app.toggle_playback();
                    }
                    if player_icon_button(
                        frame,
                        app_icons,
                        PlayerIcon::Next,
                        text(language, Key::NextTrack),
                    ) {
                        app.next();
                    }
                    if show_secondary_transport {
                        mode_button(app, frame, app_icons, language, PlaybackMode::RepeatOne);
                    }
                    kit::fill(frame);
                });
            playback_timeline(app, frame, width);
        });
}

fn playback_timeline(app: &mut App, frame: &mut Frame, width: f32) {
    let p = palette();
    let show_times = width >= bar::TIME_WIDTH * 2.0 + bar::TIME_GAP * 2.0 + control::LG;
    frame
        .row()
        .width(width)
        .height(bar::SEEK_HEIGHT)
        .gap(if show_times { bar::TIME_GAP } else { 0.0 })
        .items_center()
        .show(|frame| {
            if show_times {
                timeline_time(frame, &format_duration(app.timeline_position_ms()), true);
            }
            let timeline_width = if show_times {
                (width - bar::TIME_WIDTH * 2.0 - bar::TIME_GAP * 2.0).max(1.0)
            } else {
                width.max(1.0)
            };
            app.set_timeline_width(timeline_width);
            frame.size_next(timeline_width, bar::SEEK_HEIGHT);
            let motion = frame.motion("##timeline");
            let engage = motion.hover_t.max(motion.active_t);
            let timeline_theme = frame
                .theme()
                .with_slider_track_thickness(bar::TRACK + (bar::TRACK_ACTIVE - bar::TRACK) * engage)
                .with_slider_track_color(p.seek_track(engage))
                .with_slider_knob_size(bar::KNOB)
                .with_slider_fill_color(p.text)
                .with_slider_knob_color(p.text);
            timeline_slider(app, frame, "##timeline", timeline_theme);
            if show_times {
                timeline_time(frame, &format_duration(app.duration_ms), false);
            }
        });
}

fn timeline_time(frame: &mut Frame, value: &str, align_end: bool) {
    let p = palette();
    frame
        .row()
        .width(bar::TIME_WIDTH)
        .height(bar::SEEK_HEIGHT)
        .items_center()
        .show(|frame| {
            if align_end {
                kit::fill(frame);
            }
            kit::text(frame, value, type_scale::MICRO, p.text_secondary);
            if !align_end {
                kit::fill(frame);
            }
        });
}

fn auxiliary_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let show_aux_buttons = width >= AUX_MIN_WIDTH;
    let mut used = if show_aux_buttons {
        AUX_MIN_WIDTH
    } else {
        AUX_QUEUE_ONLY_WIDTH
    };

    let playlist_button_width = PLAYER_BUTTON_SIZE + space::XS;
    let show_add_to_playlist = show_aux_buttons && used + playlist_button_width <= width;
    if show_add_to_playlist {
        used += playlist_button_width;
    }

    let speed_width = PLAYER_BUTTON_SIZE + space::XS;
    let show_speed = show_aux_buttons && used + speed_width <= width;

    frame
        .row()
        .width(width)
        .gap(space::XS)
        .items_center()
        .show(|frame| {
            kit::fill(frame);
            if show_aux_buttons {
                volume_control(app, frame, app_icons, language);
            }
            if show_speed {
                playback_speed_button(app, frame, app_icons);
            }
            if show_aux_buttons {
                // A spacer introduces one extra row gap. Spend only spare width.
                let occupied = used + if show_speed { speed_width } else { 0.0 };
                if width >= occupied + space::SM {
                    frame.spacer(space::XS);
                }
                let on_lyrics = app.lyrics_sheet_open();
                if kit::icon_button(
                    frame,
                    "##lyrics-control",
                    text(language, Key::Lyrics),
                    app_icons.get(Glyph::Lyrics),
                    PLAYER_BUTTON_SIZE,
                    icon_size::MD,
                    player_toggle_tone(on_lyrics),
                )
                .clicked
                {
                    app.toggle_lyrics_sheet();
                }
            }
            if show_add_to_playlist {
                add_to_playlist_control(app, frame, app_icons, language);
            }
            let queue_open = app.queue_panel_open();
            if kit::icon_button(
                frame,
                "##queue-toggle",
                text(language, Key::Queue),
                app_icons.get(Glyph::Queue),
                PLAYER_BUTTON_SIZE,
                icon_size::MD,
                player_toggle_tone(queue_open),
            )
            .clicked
            {
                app.toggle_queue_panel();
            }
        });
}

fn add_to_playlist_control(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    let p = palette();
    let current_id = app.current_track().map(|track| track.id);
    let is_open = frame.place_is_open(PLAYER_PLAYLIST_OVERLAY_ID);
    let Some(track_id) = current_id else {
        if is_open {
            frame.place_close(PLAYER_PLAYLIST_OVERLAY_ID);
        }
        frame
            .row()
            .width(PLAYER_BUTTON_SIZE)
            .height(PLAYER_BUTTON_SIZE)
            .items_center()
            .show(|frame| {
                kit::fill(frame);
                kit::glyph(
                    frame,
                    app_icons.get(Glyph::PlaylistPlus),
                    icon_size::MD,
                    p.text_tertiary,
                );
                kit::fill(frame);
            });
        return;
    };
    let trigger = kit::icon_button(
        frame,
        "##player-add-to-playlist",
        text(language, Key::AddToPlaylist),
        app_icons.get(Glyph::PlaylistPlus),
        PLAYER_BUTTON_SIZE,
        icon_size::MD,
        player_toggle_tone(is_open),
    );
    if trigger.clicked {
        frame.place_toggle(PLAYER_PLAYLIST_OVERLAY_ID);
    }
    if frame.place_is_open(PLAYER_PLAYLIST_OVERLAY_ID) {
        super::menu_ui::playlist_picker_popup(
            app,
            frame,
            app_icons,
            PLAYER_PLAYLIST_OVERLAY_ID,
            trigger.rect,
            Align::Center,
            track_id,
            language,
        );
    }
}

pub(super) fn volume_control(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) -> Response {
    const OVERLAY_WIDTH: f32 = 52.0;
    const SLIDER_HEIGHT: f32 = 140.0;

    let p = palette();
    let is_open = frame.place_is_open(VOLUME_OVERLAY_ID);
    let (trigger_id, trigger_icon) = player_glyph(app_icons, volume_icon(app.volume));
    let trigger = kit::icon_button(
        frame,
        trigger_id,
        text(language, Key::Volume),
        trigger_icon,
        PLAYER_BUTTON_SIZE,
        icon_size::MD,
        player_toggle_tone(is_open),
    );
    if trigger.clicked {
        frame.place_toggle(VOLUME_OVERLAY_ID);
    }

    let overlay_hovered = place_hovered(frame, VOLUME_OVERLAY);
    // Volume is a non-scrolling anchored popover; wheel adjustment is handled
    // explicitly at the trigger/popover level rather than inside Slider.
    let scrolled = (trigger.hovered || overlay_hovered)
        && adjust_float_on_scroll(
            app.wheel_scroll_y(),
            &mut app.volume,
            0.0,
            1.0,
            App::VOLUME_STEP,
        );
    let mut slider_changed = false;
    let mut mute_clicked = false;
    if frame.place_is_open(VOLUME_OVERLAY_ID) {
        frame.place(
            VOLUME_OVERLAY_ID,
            &PlaceOpts {
                anchor_align: Align::Center,
                layout: player_popover_layout(
                    &p,
                    OVERLAY_WIDTH,
                    space::SM,
                    space::XS,
                    Align::Center,
                ),
                ..PlaceOpts::anchored(trigger.rect)
            },
            |frame| {
                frame.size_next(0.0, 20.0);
                kit::text(
                    frame,
                    &format!("{:.0}%", f64::from(app.volume) * 100.0),
                    type_scale::MICRO,
                    p.text_secondary,
                );
                let active_volume = !wavora_domain::volume_is_muted(app.volume);
                let changed = kit::vertical_slider(
                    frame,
                    text(language, Key::Volume),
                    &mut app.volume,
                    0.0,
                    1.0,
                    SLIDER_HEIGHT,
                    kit::FaderOpts {
                        step: App::VOLUME_STEP,
                        active_value: active_volume,
                        ..kit::FaderOpts::unipolar(p.surface_raised)
                    },
                );
                slider_changed = changed;
                let muted = wavora_domain::volume_is_muted(app.volume);
                let mute_label = if muted {
                    text(language, Key::Unmute)
                } else {
                    text(language, Key::Mute)
                };
                let (_, mute_icon) = player_glyph(app_icons, volume_icon(app.volume));
                if kit::icon_button(
                    frame,
                    "##volume-mute-toggle",
                    mute_label,
                    mute_icon,
                    28.0,
                    icon_size::SM,
                    player_toggle_tone(muted),
                )
                .clicked
                {
                    mute_clicked = true;
                }
            },
        );
    }

    if slider_changed || scrolled {
        app.apply_volume_with_feedback();
        kit::mark_frame_dirty();
    } else if mute_clicked {
        app.toggle_mute();
        kit::mark_frame_dirty();
    }
    trigger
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
            layout: LayoutOpts {
                padding: Insets::all(space::SM + space::XXS),
                cross: Align::Center,
                bg: fade(p.surface_raised),
                corner_radii: radius::PILL.into(),
                shadow: p.elevation_toast(opacity),
                min_width: toast_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::exact(Rect {
                x: ((width - toast_width) * 0.5).max(8.0),
                y: (height - ROOT_PAD - PLAYER_HEIGHT - 52.0 + offset_y).max(8.0),
                w: toast_width,
                h: 38.0,
            })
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

pub(super) fn playback_speed_button(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
) -> Response {
    const OVERLAY_WIDTH: f32 = 84.0;
    const ITEM_HEIGHT: f32 = 28.0;

    let p = palette();
    let language = app.language();
    let speed = app.playback_speed;
    let is_open = frame.place_is_open(SPEED_OVERLAY_ID);
    let label = format!("{} {speed}", text(language, Key::PlaybackSpeed));
    let response = kit::icon_button(
        frame,
        "##speed-control",
        &label,
        app_icons.get(Glyph::Speed),
        PLAYER_BUTTON_SIZE,
        icon_size::MD,
        player_toggle_tone(is_open || !speed.is_normal()),
    );
    if response.clicked {
        frame.place_toggle(SPEED_OVERLAY_ID);
    }

    let overlay_hovered = place_hovered(frame, SPEED_OVERLAY);
    if response.hovered || overlay_hovered {
        let scroll_y = app.wheel_scroll_y();
        if scroll_y > f32::EPSILON {
            app.cycle_playback_speed();
        } else if scroll_y < -f32::EPSILON {
            app.cycle_playback_speed_reverse();
        }
    }

    let mut chosen_speed: Option<PlaybackSpeed> = None;
    if frame.place_is_open(SPEED_OVERLAY_ID) {
        // Borderless tonal focus/hover style: suppress Optics' default accent focus
        // ring border so pointer clicks and keyboard focus stay purely tonal.
        let borderless_style = Style::default()
            .with_accent(Color::TRANSPARENT)
            .with_border_width(0.0)
            .with_outline_color(Color::TRANSPARENT);

        let item_width = OVERLAY_WIDTH - space::XS * 2.0;
        frame.place(
            SPEED_OVERLAY_ID,
            &PlaceOpts {
                anchor_align: Align::Center,
                layout: player_popover_layout(&p, OVERLAY_WIDTH, space::XS, 2.0, Align::Stretch),
                ..PlaceOpts::anchored(response.rect)
            },
            |frame| {
                // Single-column vertical list ordered fast-to-slow (2× -> 0.5×)
                // to mirror the vertical volume popover and scroll-wheel direction.
                for &option in PlaybackSpeed::ALL.iter().rev() {
                    let selected = option == app.playback_speed;
                    let item_id = format!("##speed-option-{option}");
                    let motion = frame.motion(&item_id);
                    let fg = if selected {
                        p.text
                    } else {
                        p.text_secondary.lerp(p.text, motion.hover_t)
                    };
                    let bg = if selected {
                        p.surface_selected.lerp(p.pressed, motion.active_t * 0.45)
                    } else {
                        Color::TRANSPARENT
                            .lerp(p.surface_control, motion.hover_t)
                            .lerp(p.pressed, motion.active_t)
                    };
                    let item_label = format!("{option}");
                    let (item_resp, ()) = frame
                        .row()
                        .id_label(&item_id, &item_label)
                        .width(item_width)
                        .height(ITEM_HEIGHT)
                        .items_center()
                        .bg(bg)
                        // Concentric with the popup's `radius::LG` (16px) minus `space::XS` (4px) padding.
                        .corner_radii(radius::MD)
                        .style(borderless_style)
                        .show(|frame| {
                            kit::fill(frame);
                            frame
                                .text(&item_label)
                                .size(type_scale::CAPTION)
                                .weight(if selected { 650.0 } else { 500.0 })
                                .color(fg)
                                .show();
                            kit::fill(frame);
                        });
                    if item_resp.clicked {
                        chosen_speed = Some(option);
                    }
                }
            },
        );
    }

    if let Some(next_speed) = chosen_speed {
        app.set_playback_speed(next_speed);
        frame.place_close(SPEED_OVERLAY_ID);
    }
    response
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
    Previous,
    Play,
    Pause,
    Next,
    VolumeMuted,
    VolumeLow,
    VolumeHigh,
}

pub(super) fn volume_icon(volume: f32) -> PlayerIcon {
    if wavora_domain::volume_is_muted(volume) {
        PlayerIcon::VolumeMuted
    } else if volume < 0.5 {
        PlayerIcon::VolumeLow
    } else {
        PlayerIcon::VolumeHigh
    }
}

/// Maps a logical player control to its stable widget identity and current
/// glyph. Controls whose icon changes with state (`Play`/`Pause`,
/// `VolumeMuted`/`VolumeLow`/`VolumeHigh`) must keep one invariant
/// ID so Optics preserves `prev_rect`, focus, hover/active motion, and
/// anchored popup geometry across state transitions.
fn player_glyph(app_icons: &Icons, icon: PlayerIcon) -> (&'static str, IconId) {
    match icon {
        PlayerIcon::Previous => ("##player-previous", app_icons.get(Glyph::SkipBack)),
        PlayerIcon::Play => ("##player-play-pause", app_icons.get(Glyph::Play)),
        PlayerIcon::Pause => ("##player-play-pause", app_icons.get(Glyph::Pause)),
        PlayerIcon::Next => ("##player-next", app_icons.get(Glyph::SkipForward)),
        PlayerIcon::VolumeMuted => ("##player-volume", app_icons.get(Glyph::VolumeMute)),
        PlayerIcon::VolumeLow => ("##player-volume", app_icons.get(Glyph::VolumeLow)),
        PlayerIcon::VolumeHigh => ("##player-volume", app_icons.get(Glyph::VolumeHigh)),
    }
}

/// One transport button. Play/pause is the card's primary action: a solid
/// accent disc. Skip and volume controls stay frameless.
pub(super) fn player_icon_button(
    frame: &mut Frame,
    app_icons: &Icons,
    icon: PlayerIcon,
    label: &str,
) -> bool {
    let (id, icon_id) = player_glyph(app_icons, icon);
    debug_assert!(
        !label.is_empty(),
        "player_icon_button({id}) requires a localized label"
    );
    let tone = match icon {
        PlayerIcon::Play | PlayerIcon::Pause => Tone::Primary,
        _ => Tone::Ghost,
    };
    kit::icon_button(
        frame,
        id,
        label,
        icon_id,
        PLAYER_BUTTON_SIZE,
        icon_size::MD,
        tone,
    )
    .clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use optics_ui::{Input, MouseButton, Ui};
    use wavora_app::{AppConfig, PersistenceStore};
    use wavora_visuals::SharedVisualState;

    #[test]
    fn audio_details_preserve_precision_and_skip_unavailable_values() {
        assert_eq!(
            audio_detail_rows(44_100, Some(24), 2, Some(921)).collect::<Vec<_>>(),
            [
                (Key::SampleRate, "44.1 kHz".to_owned()),
                (Key::BitDepth, "24 bit".to_owned()),
                (Key::Channels, "2".to_owned()),
                (Key::AverageBitrate, "≈921 kbps".to_owned()),
            ]
        );
        assert_eq!(
            audio_detail_rows(22_050, None, 1, None).collect::<Vec<_>>(),
            [
                (Key::SampleRate, "22.05 kHz".to_owned()),
                (Key::Channels, "1".to_owned())
            ]
        );
        assert_eq!(audio_detail_rows(0, Some(0), 0, Some(0)).count(), 0);
    }

    #[test]
    fn player_bar_reserves_equal_sides_across_breakpoints() {
        for width in 320..=1920 {
            let width = width as f32;
            let layout = player_bar_layout(width);
            assert_eq!(layout.track, layout.aux);
            assert!(layout.aux >= AUX_QUEUE_ONLY_WIDTH);
            assert!(layout.controls >= TRANSPORT_FIVE_BUTTONS_WIDTH);
            assert!(
                (layout.track + layout.controls + layout.aux + PLAYER_CHROME - width).abs() < 0.001
            );
        }
    }

    fn for_each_timeline(mut test: impl FnMut(&mut App, &mut dyn FnMut(&mut App, &Input))) {
        for stage in [false, true] {
            let mut ui = Ui::headless().unwrap();
            let sandbox = tempfile::tempdir().unwrap();
            let mut app = App::new(
                AppConfig::default(),
                PersistenceStore::in_dir(sandbox.path()),
                &[],
                SharedVisualState::default(),
            )
            .unwrap();
            app.duration_ms = 180_000;
            test(&mut app, &mut |app, input| {
                app.set_pointer_state(
                    input.cursor(),
                    input.mouse_down(MouseButton::Left),
                    input.mouse_pressed(MouseButton::Left),
                    input.mouse_released(MouseButton::Left),
                );
                kit::SLIDER_FOCUSED.set(false);
                ui.frame(input, |frame| {
                    frame.set_theme(palette().theme());
                    if stage {
                        lyrics_card_timeline(app, frame, 400.0);
                    } else {
                        playback_timeline(app, frame, 400.0);
                    }
                });
                let snapshot = ui.snapshot().unwrap();
                ui.activate(&snapshot).unwrap();
            });
            kit::SLIDER_FOCUSED.set(false);
        }
    }

    fn pointer(x: f32, down: bool, pressed: bool, released: bool) -> Input {
        let mut input = Input::new((400.0, 60.0), 1.0 / 60.0);
        input
            .set_cursor(x, 8.0)
            .set_mouse_down(MouseButton::Left, down)
            .set_mouse_pressed(MouseButton::Left, pressed)
            .set_mouse_released(MouseButton::Left, released);
        input
    }

    #[test]
    fn timeline_click_focus_reserves_arrows_and_ignores_scroll() {
        for_each_timeline(|app, render| {
            app.playback_state = wavora_domain::PlaybackState::Paused;
            let idle = || pointer(200.0, false, false, false);
            render(app, &idle());
            render(app, &pointer(200.0, true, true, false));
            assert_eq!(app.position_ms, 0);
            render(app, &pointer(200.0, false, false, true));
            let clicked = app.position_ms;
            assert!(clicked > 0 && clicked < app.duration_ms);
            assert!(
                kit::SLIDER_FOCUSED.get(),
                "global shortcuts must yield to the timeline"
            );
            render(
                app,
                idle().set_scroll(0.0, 1.0).set_scroll_pixels(0.0, 24.0),
            );
            assert_eq!(app.position_ms, clicked);
            assert!(kit::SLIDER_FOCUSED.get());
            render(app, idle().push_key(optics_ui::key::RIGHT, true, false));
            assert!(app.position_ms > clicked);
            let advanced = app.position_ms;
            render(app, idle().push_key(optics_ui::key::LEFT, true, false));
            assert!(app.position_ms < advanced);
            assert_eq!(app.playback_state, wavora_domain::PlaybackState::Paused);
        });
    }

    #[test]
    fn timeline_back_and_forth_holds_do_not_reseek_during_playback() {
        for_each_timeline(|app, render| {
            app.playback_state = wavora_domain::PlaybackState::Playing;
            app.duration_ms = 181_000;
            let mut elapsed = 1_000;
            render(app, &pointer(128.25, false, false, false));
            let mut previews = Vec::new();
            // One continuous press with long holds on both sides of the track.
            for x in [128.25, 222.75, 125.5] {
                render(app, &pointer(x, true, previews.is_empty(), false));
                let preview = app.timeline_position_ms();
                previews.push(preview);
                for _ in 0..60 {
                    elapsed += 32;
                    app.position_ms = elapsed;
                    app.seek_ratio = elapsed as f32 / app.duration_ms as f32;
                    render(app, &pointer(x, true, false, false));
                    assert_eq!(app.position_ms, elapsed);
                    assert_eq!(app.timeline_position_ms(), preview);
                }
            }
            assert!(previews[1] > previews[0] && previews[2] < previews[0]);
            render(app, &pointer(125.5, false, false, true));
            assert_eq!(app.position_ms, previews[2]);
            for _ in 0..20 {
                let next = app.position_ms + 32;
                app.position_ms = next;
                app.seek_ratio = next as f32 / app.duration_ms as f32;
                render(app, &pointer(125.5, false, false, false));
                assert_eq!(app.timeline_position_ms(), next);
            }
        });
    }

    #[test]
    fn timeline_hold_and_drag_preview_until_release() {
        for_each_timeline(|app, render| {
            render(app, &pointer(120.25, false, false, false));
            render(app, &pointer(120.25, true, true, false));
            let first = app.timeline_ratio();
            assert_eq!(app.position_ms, 0);
            // Playback advances independently while the pointer stays still.
            app.position_ms = 1234;
            assert!(first > 0.0 && first < 0.5);
            for _ in 0..10 {
                render(app, &pointer(120.25, true, false, false));
                assert_eq!(app.position_ms, 1234);
            }
            render(app, &pointer(270.25, true, false, false));
            let last = app.timeline_ratio();
            assert!(last > 0.5 && last < 1.0);
            assert_eq!(app.position_ms, 1234);
            render(app, &pointer(450.0, false, false, true));
            assert!((app.seek_ratio - last).abs() < 0.00001);
        });
    }
}
