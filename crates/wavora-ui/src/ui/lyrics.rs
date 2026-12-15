use super::player::{playback_controls, volume_control};
use super::shared::ellipsize;
use super::*;

pub(super) fn lyrics(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<*mut c_void>,
) {
    if width >= 720.0 {
        render_wide_lyrics_layout(app, frame, app_icons, width, height, language, artwork);
    } else {
        render_compact_lyrics_layout(app, frame, width, height, language);
    }
}

/// Desktop / wide layout: two columns aligned directly with Apple Music.
/// Left: Large album artwork, title, artist, timeline scrubber, transport buttons, volume.
/// Right: Deep, flowing, high-contrast synchronized lyrics.
fn render_wide_lyrics_layout(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<*mut c_void>,
) {
    let left_width = (width * 0.40).clamp(280.0, 440.0);
    let right_width = (width - left_width - 48.0 - 56.0).max(280.0);

    frame
        .row()
        .width(width)
        .height(height)
        .gap(48.0)
        .padding(28.0)
        .cross(Align::Stretch)
        .show(|frame| {
            render_lyrics_left_panel(app, frame, app_icons, left_width, height, language, artwork);
            render_lyrics_stream(app, frame, right_width, height - 56.0, language);
        });
}

/// Left panel: Apple Music style album artwork, metadata, and full player controls.
fn render_lyrics_left_panel(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<*mut c_void>,
) {
    frame.size_next(width, (height - 56.0).max(200.0));
    frame
        .column()
        .width(width)
        .height((height - 56.0).max(200.0))
        .gap(16.0)
        .cross(Align::Start)
        .show(|frame| {
            // Top action bar: Close button (✕)
            frame.row().height(36.0).items_center().show(|frame| {
                frame.size_next(34.0, 34.0);
                if frame.selectable("✕", false) {
                    app.view = View::Library;
                }
            });

            frame.flex(1.0);
            frame.spacer(0.0);

            // Large album artwork
            let art_size = (width - 16.0).min((height - 300.0).max(180.0)).min(360.0);
            frame.row().items_center().show(|frame| {
                kit::artwork(
                    frame,
                    app_icons,
                    artwork,
                    art_size,
                    radius::LG,
                    Glyph::Album,
                );
            });

            // Song title and artist / album
            if let Some(track) = app.current_track() {
                frame.column().gap(3.0).cross(Align::Start).show(|frame| {
                    let base = frame.theme();
                    frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, 255)));
                    frame.text(&ellipsize(&track.title, 36)).size(22.0).show();

                    let subtitle = if track.album.is_empty() {
                        track.artist.clone()
                    } else {
                        format!("{} — {}", track.artist, track.album)
                    };
                    frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, 175)));
                    frame.text(&ellipsize(&subtitle, 46)).size(14.5).show();
                    frame.set_theme(base);
                });
            }

            // Transport controls & timeline slider
            playback_controls(app, frame, app_icons, width, language);

            // Volume control
            frame.row().height(40.0).items_center().show(|frame| {
                volume_control(app, frame, app_icons, language);
            });

            frame.flex(1.0);
            frame.spacer(0.0);
        });
}

/// Compact layout for narrow screens (< 720px width).
fn render_compact_lyrics_layout(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
) {
    frame
        .column()
        .width(width)
        .height(height)
        .gap(12.0)
        .padding(16.0)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .height(38.0)
                .gap(12.0)
                .items_center()
                .show(|frame| {
                    frame.size_next(34.0, 34.0);
                    if frame.selectable("✕", false) {
                        app.view = View::Library;
                    }
                    if let Some(track) = app.current_track() {
                        frame.column().gap(2.0).cross(Align::Start).show(|frame| {
                            frame.text(&ellipsize(&track.title, 32)).size(16.0).show();
                            frame.text(&ellipsize(&track.artist, 28)).size(11.0).show();
                        });
                    }
                });

            render_lyrics_stream(
                app,
                frame,
                width - 32.0,
                (height - 60.0).max(120.0),
                language,
            );
        });
}

/// The scrolling lyrics stream with Apple Music styling, vertical centering
/// when space allows, smooth animated transitions, and click seeking.
fn render_lyrics_stream(
    app: &mut App,
    frame: &mut Frame,
    width: f32,
    height: f32,
    language: Language,
) {
    let active = app.active_lyric_cues();
    let Some((cue_tops, active_top, top_padding, bottom_padding, is_centered)) = (|| {
        let document = app.lyrics()?;

        let total_content_height: f32 = document
            .cues
            .iter()
            .enumerate()
            .map(|(index, cue)| lyric_cue_height(cue, active.contains(&index)) + CUE_SPACER_HEIGHT)
            .sum();

        let (top_pad, bottom_pad, centered) = if total_content_height + 40.0 < height {
            let pad = ((height - total_content_height) * 0.5).max(20.0);
            (pad, pad, true)
        } else {
            ((height * 0.36).max(40.0), (height * 0.52).max(100.0), false)
        };

        let mut tops = Vec::with_capacity(document.cues.len());
        let mut running = top_pad;
        for (index, cue) in document.cues.iter().enumerate() {
            tops.push(running);
            running += lyric_cue_height(cue, active.contains(&index)) + CUE_SPACER_HEIGHT;
        }

        let act_top = active.first().and_then(|&idx| tops.get(idx).copied());
        Some((tops, act_top, top_pad, bottom_pad, centered))
    })() else {
        frame.flex(1.0);
        frame
            .column()
            .gap(8.0)
            .padding(40.0)
            .items_center()
            .show(|frame| {
                let base = frame.theme();
                frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, 160)));
                frame.text(text(language, Key::NoLyrics)).size(20.0).show();
                frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, 100)));
                frame
                    .text(text(language, Key::LyricsSidecarHint))
                    .size(12.5)
                    .wrap(true)
                    .max_width((width - 40.0).max(200.0))
                    .show();
                frame.set_theme(base);
            });
        return;
    };

    let (_, current_offset_y) = scroll_offset(frame, "lyrics-scroll").unwrap_or((0.0, 0.0));

    // Update smooth animated transition and manual browsing detection
    app.update_lyrics_scroll(active_top, current_offset_y, height, is_centered);
    let scroll_y = app.lyrics_scroll_current;
    let position_ms = app.position_ms;

    let mut seek_target: Option<u64> = None;
    let Some(document) = app.lyrics() else {
        return;
    };

    frame.size_next(width, height);
    frame.scroll("lyrics-scroll", |frame| {
        let offset_y = current_offset_y;
        let viewport_height = height;
        let window_top = offset_y - viewport_height * 0.5;
        let window_bottom = offset_y + viewport_height * 1.5;

        // Top padding (centers lyrics vertically when space permits)
        let mut pending_spacer = top_padding;

        for (index, cue) in document.cues.iter().enumerate() {
            let is_active = active.contains(&index);
            let weight = cue_animation_weight(cue, position_ms);
            let line_height = lyric_cue_height(cue, is_active);
            let cue_top = cue_tops.get(index).copied().unwrap_or(0.0);
            let in_window = cue_top + line_height >= window_top && cue_top <= window_bottom;

            if !(in_window || is_active || weight > 0.05) {
                pending_spacer += line_height + CUE_SPACER_HEIGHT;
                continue;
            }
            if pending_spacer > 0.0 {
                frame.spacer(pending_spacer);
            }

            let effective_weight = if is_active { weight.max(0.1) } else { weight };
            frame.push_id_int(i64::try_from(index).unwrap_or(i64::MAX));
            frame.size_next(0.0, line_height);
            frame
                .column()
                .height(line_height)
                .gap(2.0)
                .padding(0.0)
                .cross(Align::Start)
                .bg(Color::TRANSPARENT)
                .show(|frame| {
                    lyric_cue_texts(
                        frame,
                        cue,
                        (width - 24.0).max(220.0),
                        effective_weight,
                        position_ms,
                    );
                    // Clicking on any lyric line jumps directly to its start timestamp
                    if frame.response().clicked {
                        seek_target = Some(cue.start_ms);
                    }
                });
            frame.pop_id();
            pending_spacer = CUE_SPACER_HEIGHT;
        }

        // Bottom padding (coalesced with any trailing off-screen cues)
        frame.spacer(pending_spacer + bottom_padding);
    });

    // Apply smooth animated transition scroll only when offset actually moved
    if (scroll_y - current_offset_y).abs() > 0.25 {
        scroll_to(frame, "lyrics-scroll", 0.0, scroll_y);
    }

    if let Some(target) = seek_target {
        app.seek_to_ms(target);
        app.lyrics_user_scroll_until = None;
    }
}

const CUE_SPACER_HEIGHT: f32 = 8.0;

/// Smooth transition animation weight (0.0 to 1.0) with attack and release over 280ms.
fn cue_animation_weight(cue: &wavora_domain::LyricCue, position_ms: u64) -> f32 {
    const FADE_MS: u64 = 280;
    let end_ms = cue.end_ms.unwrap_or(cue.start_ms + 4_000);
    if position_ms >= cue.start_ms && position_ms < end_ms {
        let elapsed = position_ms - cue.start_ms;
        if elapsed < FADE_MS {
            (elapsed as f32 / FADE_MS as f32).clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else if position_ms < cue.start_ms {
        0.0
    } else {
        let elapsed = position_ms.saturating_sub(end_ms);
        if elapsed < FADE_MS {
            1.0 - (elapsed as f32 / FADE_MS as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

pub(super) fn lyric_cue_height(cue: &wavora_domain::LyricCue, current: bool) -> f32 {
    let has_translation = cue.texts.len() > 1;
    let extra_translations = cue.texts.len().saturating_sub(2);
    let extra = f32::from(u16::try_from(extra_translations).unwrap_or(8)) * 16.0;
    if current {
        if has_translation { 48.0 + extra } else { 30.0 }
    } else if has_translation {
        38.0 + extra
    } else {
        24.0
    }
}

/// Renders cue text with continuous size (18.5px <-> 24px) and opacity (75 <-> 255) transitions.
pub(super) fn lyric_cue_texts(
    frame: &mut Frame,
    cue: &wavora_domain::LyricCue,
    width: f32,
    weight: f32,
    position_ms: u64,
) {
    let base = frame.theme();

    // Continuous font size growth & shrink
    let main_size = 18.5 + (24.0 - 18.5) * weight;
    // Continuous opacity brighten & dim
    let main_alpha = (75.0 + (255.0 - 75.0) * weight).clamp(0.0, 255.0) as u8;

    if let Some(original) = cue.original_text() {
        if weight > 0.15 && !original.segments.is_empty() {
            let mut sung = String::new();
            let mut pending = String::new();
            for seg in &original.segments {
                if position_ms >= seg.start_ms {
                    sung.push_str(&seg.text);
                } else {
                    pending.push_str(&seg.text);
                }
            }
            let line_text = if pending.is_empty() {
                sung
            } else if sung.is_empty() {
                pending
            } else {
                format!("{sung}{pending}")
            };
            frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, main_alpha)));
            frame
                .text(&line_text)
                .size(main_size)
                .wrap(true)
                .max_width(width)
                .show();
        } else {
            frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, main_alpha)));
            frame
                .text(&original.text)
                .size(main_size)
                .wrap(true)
                .max_width(width)
                .show();
        }
    }

    // Translations: continuous size (12px <-> 14px) and alpha (55 <-> 180)
    let trans_size = 12.0 + (14.0 - 12.0) * weight;
    let trans_alpha = (55.0 + (180.0 - 55.0) * weight).clamp(0.0, 255.0) as u8;

    for text_variant in cue.texts.iter().filter(|text| text.kind != "original") {
        frame.set_theme(base.with_fg(Color::rgba(255, 255, 255, trans_alpha)));
        frame
            .text(&text_variant.text)
            .size(trans_size)
            .wrap(true)
            .max_width(width)
            .show();
    }

    frame.set_theme(base);
}
