//! Home: a local-first listening launchpad built from what is on this machine.
//!
//! Structured around three focused zones:
//! 1. "For you today" — a daily mix fixed to the local calendar day (never
//!    reshuffled by playback) paired with quick launch actions.
//! 2. "Recently played" — a compact two-column track grid for instant resume.
//! 3. "Most played" — high-rotation tracks ranked by local play count.
//!
//! With no playback history yet, today's daily-mix tracks fill the grid so a
//! fresh library is immediately playable; with an empty library the page
//! becomes the onboarding surface.

use super::kit::{self, Tone};
use super::*;
use wavora_app::QueueSource;

const HERO_HEIGHT: f32 = 202.0;
const QUICK_CARD_HEIGHT: f32 = 62.0;
const TRACK_TILE_HEIGHT: f32 = 60.0;
const HOME_TRACK_LIMIT: usize = 8;
const WIDE_HERO_BREAKPOINT: f32 = 680.0;
const TWO_COL_TRACK_BREAKPOINT: f32 = 640.0;

#[derive(Clone)]
struct HomeTrackItem {
    id: TrackId,
    source_index: usize,
    title: String,
    artist: String,
    uri: String,
    trailing: String,
    active: bool,
}

#[derive(Clone)]
struct DailyMixSummary {
    track_count: usize,
    total_minutes: u64,
    artists_preview: String,
    cover_uri: Option<String>,
    tracks: Vec<HomeTrackItem>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn home(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
) {
    let content_width = (width - CONTENT_PAD * 2.0).max(1.0);
    if app.tracks().is_empty() {
        frame
            .column()
            .width(width)
            .height(height)
            .padding(CONTENT_PAD)
            .show(|frame| {
                welcome(
                    app,
                    frame,
                    app_icons,
                    content_width,
                    (height - CONTENT_PAD * 2.0).max(1.0),
                    language,
                );
            });
        return;
    }

    let current_id = app.current_track().map(|track| track.id);
    let is_playing = app.playback_state.is_active();
    let daily_mix_ids = app.daily_mix().to_vec();

    let recent_items: Vec<HomeTrackItem> = app
        .recent
        .iter()
        .take(HOME_TRACK_LIMIT)
        .enumerate()
        .map(|(index, track)| HomeTrackItem {
            id: track.id,
            source_index: index,
            title: track.title.clone(),
            artist: track.artist.clone(),
            uri: track.uri.clone(),
            trailing: format_duration(track.duration_ms),
            active: current_id == Some(track.id),
        })
        .collect();

    let most_played_items: Vec<HomeTrackItem> = app
        .most_played
        .iter()
        .take(HOME_TRACK_LIMIT)
        .enumerate()
        .map(|(index, entry)| HomeTrackItem {
            id: entry.track.id,
            source_index: index,
            title: entry.track.title.clone(),
            artist: entry.track.artist.clone(),
            uri: entry.track.uri.clone(),
            trailing: format!("{} {}", entry.play_count, text(language, Key::PlaysSuffix)),
            active: current_id == Some(entry.track.id),
        })
        .collect();

    let daily_summary = build_daily_mix_summary(app, &daily_mix_ids, current_id, &recent_items);

    let continue_preview = app
        .current_track()
        .or_else(|| app.recent.first())
        .map(|track| {
            let subtitle = if track.artist.trim().is_empty() {
                track.title.clone()
            } else {
                format!("{} · {}", track.title, track.artist)
            };
            (subtitle, track.uri.clone())
        });
    let favorite_count = app.favorite_count();
    let total_tracks = app.tracks().len();
    let daily_playing =
        app.playback_state.is_active() && *app.queue_source() == QueueSource::DailyMix;

    let mut action: Option<HomeAction> = None;
    let mut context_menu: Option<(TrackId, Rect)> = None;

    frame
        .scroll_area("home-scroll")
        .width(width)
        .height(height)
        .padding(CONTENT_PAD)
        .show(|frame| {
            frame
                .column()
                .width(content_width)
                .gap(space::XXL)
                .cross(Align::Stretch)
                .show(|frame| {
                    // Section 1: "For you today" — fixed Daily Mix + Quick Actions.
                    frame
                        .column()
                        .gap(space::MD)
                        .cross(Align::Stretch)
                        .show(|frame| {
                            kit::section_header(
                                frame,
                                "home-for-you",
                                text(language, Key::ForYou),
                                None,
                            );
                            if content_width >= WIDE_HERO_BREAKPOINT {
                                let hero_width = ((content_width - space::MD) * 0.58).floor();
                                let actions_width =
                                    (content_width - space::MD - hero_width).max(1.0);
                                frame.row().gap(space::MD).show(|frame| {
                                    if let Some(act) = daily_mix_hero(
                                        frame,
                                        app_icons,
                                        hero_width,
                                        HERO_HEIGHT,
                                        &daily_summary,
                                        daily_playing,
                                        language,
                                        galleries,
                                    ) {
                                        action = Some(act);
                                    }
                                    if let Some(act) = quick_actions_stack(
                                        frame,
                                        app_icons,
                                        actions_width,
                                        continue_preview.as_ref(),
                                        favorite_count,
                                        total_tracks,
                                        language,
                                        galleries,
                                    ) {
                                        action = Some(act);
                                    }
                                });
                            } else {
                                if let Some(act) = daily_mix_hero(
                                    frame,
                                    app_icons,
                                    content_width,
                                    176.0,
                                    &daily_summary,
                                    daily_playing,
                                    language,
                                    galleries,
                                ) {
                                    action = Some(act);
                                }
                                if let Some(act) = quick_actions_stack(
                                    frame,
                                    app_icons,
                                    content_width,
                                    continue_preview.as_ref(),
                                    favorite_count,
                                    total_tracks,
                                    language,
                                    galleries,
                                ) {
                                    action = Some(act);
                                }
                            }
                        });

                    // Section 2: "Recently played" — compact 2-column track grid.
                    if !recent_items.is_empty() {
                        frame
                            .column()
                            .gap(space::MD)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                if kit::section_header(
                                    frame,
                                    "home-recent-all",
                                    text(language, Key::RecentlyPlayed),
                                    Some(text(language, Key::SeeAll)),
                                ) {
                                    action = Some(HomeAction::OpenRecent);
                                }
                                let (clicked, ctx) = track_grid(
                                    frame,
                                    app_icons,
                                    "home-recent",
                                    &recent_items,
                                    content_width,
                                    is_playing,
                                    galleries,
                                );
                                if let Some(item) = clicked {
                                    action = Some(if item.active {
                                        HomeAction::TogglePlayback
                                    } else {
                                        HomeAction::PlayRecent(item.source_index)
                                    });
                                }
                                if ctx.is_some() {
                                    context_menu = ctx;
                                }
                            });
                    }

                    // Section 3: "Most played" (play_count >= 2) or deduplicated
                    // "Today's picks" fallback while the user has no repeat plays yet.
                    if !most_played_items.is_empty() {
                        frame
                            .column()
                            .gap(space::MD)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                if kit::section_header(
                                    frame,
                                    "home-most-played-all",
                                    text(language, Key::MostPlayed),
                                    Some(text(language, Key::PlayAll)),
                                ) {
                                    action = Some(HomeAction::PlayMostPlayed(0));
                                }
                                let (clicked, ctx) = track_grid(
                                    frame,
                                    app_icons,
                                    "home-most-played",
                                    &most_played_items,
                                    content_width,
                                    is_playing,
                                    galleries,
                                );
                                if let Some(item) = clicked {
                                    action = Some(if item.active {
                                        HomeAction::TogglePlayback
                                    } else {
                                        HomeAction::PlayMostPlayed(item.source_index)
                                    });
                                }
                                if ctx.is_some() {
                                    context_menu = ctx;
                                }
                            });
                    } else if !daily_summary.tracks.is_empty() {
                        frame
                            .column()
                            .gap(space::MD)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                if kit::section_header(
                                    frame,
                                    "home-todays-picks-all",
                                    text(language, Key::TodaysPicks),
                                    Some(text(language, Key::PlayAll)),
                                ) {
                                    action = Some(HomeAction::PlayDailyMix(0));
                                }
                                let (clicked, ctx) = track_grid(
                                    frame,
                                    app_icons,
                                    "home-daily",
                                    &daily_summary.tracks,
                                    content_width,
                                    is_playing,
                                    galleries,
                                );
                                if let Some(item) = clicked {
                                    action = Some(if item.active {
                                        HomeAction::TogglePlayback
                                    } else {
                                        HomeAction::PlayDailyMix(item.source_index)
                                    });
                                }
                                if ctx.is_some() {
                                    context_menu = ctx;
                                }
                            });
                    }

                    frame.spacer(space::LG);
                });
        });

    if let Some((track_id, anchor)) = context_menu {
        crate::ui::menu_ui::open_track_row_menu(app, frame, track_id, anchor);
    }

    if let Some(act) = action {
        match act {
            HomeAction::TogglePlayback => app.toggle_playback(),
            HomeAction::ToggleDailyMix => {
                if daily_playing {
                    app.toggle_playback();
                } else {
                    app.play_daily_mix(0);
                }
            }
            HomeAction::RefreshDailyMix => app.refresh_daily_mix(),
            HomeAction::PlayDailyMix(index) => app.play_daily_mix(index),
            HomeAction::ContinueListening => app.resume_or_play_recent(),
            HomeAction::PlayFavorites => {
                if favorite_count > 0 {
                    app.play_favorites();
                } else {
                    app.view = View::Favorites;
                }
            }
            HomeAction::ShuffleAll => app.play_random(),
            HomeAction::OpenRecent => app.view = View::Recent,
            HomeAction::PlayRecent(index) => app.play_recent(index),
            HomeAction::PlayMostPlayed(index) => app.play_most_played(index),
        }
    }
}

enum HomeAction {
    TogglePlayback,
    ToggleDailyMix,
    RefreshDailyMix,
    PlayDailyMix(usize),
    ContinueListening,
    PlayFavorites,
    ShuffleAll,
    OpenRecent,
    PlayRecent(usize),
    PlayMostPlayed(usize),
}

fn build_daily_mix_summary(
    app: &App,
    mix_ids: &[TrackId],
    current_id: Option<TrackId>,
    recent_items: &[HomeTrackItem],
) -> DailyMixSummary {
    let mut total_ms: u64 = 0;
    let mut artists: Vec<String> = Vec::new();
    let mut cover_uri: Option<String> = None;
    let mut tracks: Vec<HomeTrackItem> = Vec::new();

    for (index, &id) in mix_ids.iter().enumerate() {
        let Some(track) = app.track_by_id(id) else {
            continue;
        };
        total_ms = total_ms.saturating_add(track.duration_ms);
        if cover_uri.is_none() && track.artwork_hash.is_some() {
            cover_uri = Some(track.uri.clone());
        }
        let artist = track.artist.trim();
        if !artist.is_empty()
            && !artist.eq_ignore_ascii_case("Unknown artist")
            && artists.len() < 3
            && !artists.iter().any(|seen| seen.eq_ignore_ascii_case(artist))
        {
            artists.push(artist.to_owned());
        }
        let already_in_recent = recent_items.iter().any(|recent| recent.id == track.id);
        if tracks.len() < HOME_TRACK_LIMIT && !already_in_recent {
            tracks.push(HomeTrackItem {
                id: track.id,
                source_index: index,
                title: track.title.clone(),
                artist: track.artist.clone(),
                uri: track.uri.clone(),
                trailing: format_duration(track.duration_ms),
                active: current_id == Some(track.id),
            });
        }
    }
    if cover_uri.is_none() {
        cover_uri = mix_ids
            .first()
            .and_then(|&id| app.track_by_id(id))
            .map(|track| track.uri.clone());
    }

    DailyMixSummary {
        track_count: mix_ids.len(),
        total_minutes: total_ms / 60_000,
        artists_preview: artists.join(", "),
        cover_uri,
        tracks,
    }
}

/// Primary Daily Mix card: fixed for the user's local calendar day, with an
/// explicit play button and an optional refresh action.
#[allow(clippy::too_many_arguments)]
fn daily_mix_hero(
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    summary: &DailyMixSummary,
    daily_playing: bool,
    language: Language,
    galleries: Galleries<'_>,
) -> Option<HomeAction> {
    let p = palette();
    let art_size = (height - space::LG * 2.0).clamp(88.0, 152.0);
    let show_art = width >= art_size + 210.0;
    let cover_texture = summary.cover_uri.as_deref().and_then(|uri| {
        let token = album_token(uri);
        galleries.album_cover(token, uri)
    });

    let stats_line = if summary.total_minutes > 0 {
        format!(
            "{} {} · {} {}",
            summary.track_count,
            text(language, Key::TracksInFolder),
            summary.total_minutes,
            text(language, Key::Minutes),
        )
    } else {
        format!(
            "{} {}",
            summary.track_count,
            text(language, Key::TracksInFolder),
        )
    };
    let hint_line = if summary.artists_preview.is_empty() {
        text(language, Key::DailyMixHint)
    } else {
        summary.artists_preview.as_str()
    };

    let mut action = None;
    let hero_id = "home-daily-hero";
    let hero_motion = frame.motion(hero_id);
    let hero_bg = p
        .surface_card
        .lerp(p.surface_control, hero_motion.hover_t)
        .lerp(p.pressed, hero_motion.active_t * 0.45);
    let (card_resp, ()) = frame
        .row()
        .id_label(hero_id, text(language, Key::DailyMix))
        .width(width)
        .height(height)
        .gap(space::LG)
        .padding(space::LG)
        .items_center()
        .bg(hero_bg)
        .corner_radii(radius::LG)
        .show(|frame| {
            frame
                .column()
                .flex(1.0)
                .height((height - space::LG * 2.0).max(1.0))
                .gap(space::XS)
                .show(|frame| {
                    frame
                        .text(text(language, Key::DailyMix))
                        .size(type_scale::TITLE + 2.0)
                        .weight(700.0)
                        .color(p.text)
                        .ellipsis()
                        .show();
                    frame
                        .text(&stats_line)
                        .size(type_scale::LABEL)
                        .color(p.text_secondary)
                        .ellipsis()
                        .show();
                    frame
                        .text(hint_line)
                        .size(type_scale::CAPTION)
                        .color(p.text_tertiary)
                        .ellipsis()
                        .show();
                    kit::fill(frame);
                    frame.row().gap(space::SM).items_center().show(|frame| {
                        if kit::icon_button(
                            frame,
                            "home-daily-play",
                            text(language, if daily_playing { Key::Pause } else { Key::Play }),
                            app_icons.get(if daily_playing {
                                Glyph::Pause
                            } else {
                                Glyph::Play
                            }),
                            40.0,
                            18.0,
                            Tone::Primary,
                        )
                        .clicked
                        {
                            action = Some(HomeAction::ToggleDailyMix);
                        }
                        if kit::icon_button(
                            frame,
                            "home-daily-refresh",
                            text(language, Key::RefreshMix),
                            app_icons.get(Glyph::Refresh),
                            36.0,
                            icon_size::MD,
                            Tone::Filled,
                        )
                        .clicked
                        {
                            action = Some(HomeAction::RefreshDailyMix);
                        }
                    });
                });
            if show_art {
                kit::artwork(
                    frame,
                    app_icons,
                    cover_texture,
                    art_size,
                    radius::MD,
                    Glyph::Music,
                );
            }
        });

    if action.is_none() && card_resp.clicked {
        action = Some(HomeAction::ToggleDailyMix);
    }
    action
}

/// Three stacked launch cards aligned with the Daily Mix hero.
#[allow(clippy::too_many_arguments)]
fn quick_actions_stack(
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    continue_preview: Option<&(String, String)>,
    favorite_count: usize,
    total_tracks: usize,
    language: Language,
    galleries: Galleries<'_>,
) -> Option<HomeAction> {
    let p = palette();
    let mut action = None;

    let continue_subtitle = continue_preview.map_or_else(
        || text(language, Key::GreetingHint),
        |(subtitle, _)| subtitle.as_str(),
    );
    let continue_texture = continue_preview.and_then(|(_, uri)| {
        let token = album_token(uri);
        galleries.album_cover(token, uri)
    });
    let favorites_subtitle = format!("{favorite_count} {}", text(language, Key::TracksInFolder));
    let library_subtitle = format!("{total_tracks} {}", text(language, Key::TracksInFolder));

    frame
        .column()
        .width(width)
        .gap(space::SM)
        .cross(Align::Stretch)
        .show(|frame| {
            if quick_action_card(
                frame,
                app_icons,
                "home-quick-continue",
                width,
                text(language, Key::ContinueListening),
                continue_subtitle,
                QuickLeading::Artwork(continue_texture, Glyph::Play),
            ) {
                action = Some(HomeAction::ContinueListening);
            }
            if quick_action_card(
                frame,
                app_icons,
                "home-quick-favorites",
                width,
                text(language, Key::PlayFavorites),
                &favorites_subtitle,
                QuickLeading::Glyph(Glyph::Heart, p.accent_soft, p.accent_soft, p.accent_ink),
            ) {
                action = Some(HomeAction::PlayFavorites);
            }
            if quick_action_card(
                frame,
                app_icons,
                "home-quick-shuffle",
                width,
                text(language, Key::ShuffleAll),
                &library_subtitle,
                QuickLeading::Glyph(
                    Glyph::Shuffle,
                    p.surface_control,
                    p.surface_selected,
                    p.text_secondary,
                ),
            ) {
                action = Some(HomeAction::ShuffleAll);
            }
        });

    action
}

#[derive(Clone, Copy)]
enum QuickLeading {
    Artwork(Option<ArtworkTexture>, Glyph),
    Glyph(Glyph, Color, Color, Color),
}

fn quick_action_card(
    frame: &mut Frame,
    app_icons: &Icons,
    id: &str,
    width: f32,
    title: &str,
    subtitle: &str,
    leading: QuickLeading,
) -> bool {
    let p = palette();
    let motion = frame.motion(id);
    let bg = p
        .surface_card
        .lerp(p.surface_control, motion.hover_t)
        .lerp(p.pressed, motion.active_t * 0.45);
    let chevron_color = p.text_tertiary.lerp(p.text_secondary, motion.hover_t);
    let (response, ()) = frame
        .row()
        .id_label(id, title)
        .width(width)
        .height(QUICK_CARD_HEIGHT)
        .gap(space::MD)
        .padding_xy(space::MD, space::SM)
        .items_center()
        .bg(bg)
        .corner_radii(radius::MD)
        .show(|frame| {
            match leading {
                QuickLeading::Artwork(texture, fallback) => {
                    kit::artwork(frame, app_icons, texture, 42.0, radius::SM, fallback);
                }
                QuickLeading::Glyph(glyph, well_bg, hover_well_bg, tint) => {
                    frame
                        .row()
                        .width(42.0)
                        .height(42.0)
                        .items_center()
                        .bg(well_bg.lerp(hover_well_bg, motion.hover_t))
                        .corner_radii(radius::SM)
                        .show(|frame| {
                            kit::fill(frame);
                            kit::glyph(frame, app_icons.get(glyph), icon_size::MD, tint);
                            kit::fill(frame);
                        });
                }
            }
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                frame
                    .text(title)
                    .size(type_scale::LABEL)
                    .weight(600.0)
                    .color(p.text)
                    .ellipsis()
                    .show();
                frame
                    .text(subtitle)
                    .size(type_scale::CAPTION)
                    .color(p.text_secondary)
                    .ellipsis()
                    .show();
            });
            kit::glyph(
                frame,
                app_icons.get(Glyph::ChevronRight),
                icon_size::SM,
                chevron_color,
            );
        });
    response.clicked
}

/// Compact 1- or 2-column grid of single-click playable track rows.
fn track_grid<'a>(
    frame: &mut Frame,
    app_icons: &Icons,
    id_prefix: &str,
    items: &'a [HomeTrackItem],
    width: f32,
    is_playing: bool,
    galleries: Galleries<'_>,
) -> (Option<&'a HomeTrackItem>, Option<(TrackId, Rect)>) {
    let columns = if width >= TWO_COL_TRACK_BREAKPOINT {
        2
    } else {
        1
    };
    let gap = space::MD;
    let tile_width = if columns == 2 {
        ((width - gap) * 0.5).floor().max(1.0)
    } else {
        width
    };

    let mut clicked = None;
    let mut context = None;

    frame
        .column()
        .gap(space::XS)
        .cross(Align::Stretch)
        .show(|frame| {
            for (row_idx, chunk) in items.chunks(columns).enumerate() {
                frame.row().gap(gap).show(|frame| {
                    for (col_idx, item) in chunk.iter().enumerate() {
                        let index = row_idx * columns + col_idx;
                        let id = format!("{id_prefix}-{index}");
                        let resp = track_tile(
                            frame, app_icons, &id, item, tile_width, is_playing, galleries,
                        );
                        if resp.clicked {
                            clicked = Some(item);
                        }
                        if resp.right_clicked {
                            context = Some((item.id, resp.rect));
                        }
                    }
                });
            }
        });

    (clicked, context)
}

fn track_tile(
    frame: &mut Frame,
    app_icons: &Icons,
    id: &str,
    item: &HomeTrackItem,
    width: f32,
    is_playing: bool,
    galleries: Galleries<'_>,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let bg = if item.active {
        p.accent_soft.lerp(p.pressed, motion.active_t * 0.45)
    } else {
        Color::TRANSPARENT
            .lerp(p.hover, motion.hover_t)
            .lerp(p.pressed, motion.active_t)
    };
    let texture = galleries.album_cover(album_token(&item.uri), &item.uri);
    let overlay_t = if item.active && is_playing {
        1.0
    } else {
        motion.hover_t
    };
    let overlay_glyph = if item.active && is_playing {
        Glyph::Pause
    } else {
        Glyph::Play
    };

    let (response, ()) = frame
        .row()
        .id_label(id, &item.title)
        .width(width)
        .height(TRACK_TILE_HEIGHT)
        .gap(space::MD)
        .padding_xy(space::SM, space::XS)
        .items_center()
        .bg(bg)
        .corner_radii(radius::MD)
        .show(|frame| {
            frame.stack().width(44.0).height(44.0).show(|frame| {
                kit::artwork(frame, app_icons, texture, 44.0, radius::SM, Glyph::Music);
                if overlay_t > 0.01 {
                    let scrim = Color::TRANSPARENT.lerp(p.artwork_scrim, overlay_t);
                    let glyph_col = Color::TRANSPARENT.lerp(p.on_artwork_scrim, overlay_t);
                    frame
                        .column()
                        .width(44.0)
                        .height(44.0)
                        .items_center()
                        .cross(Align::Center)
                        .bg(scrim)
                        .corner_radii(radius::SM)
                        .show(|frame| {
                            kit::fill(frame);
                            kit::glyph(
                                frame,
                                app_icons.get(overlay_glyph),
                                icon_size::SM,
                                glyph_col,
                            );
                            kit::fill(frame);
                        });
                }
            });
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                frame
                    .text(&item.title)
                    .size(type_scale::LABEL)
                    .weight(if item.active { 650.0 } else { 550.0 })
                    .color(if item.active { p.accent_ink } else { p.text })
                    .ellipsis()
                    .show();
                frame
                    .text(&item.artist)
                    .size(type_scale::CAPTION)
                    .color(p.text_secondary)
                    .ellipsis()
                    .show();
            });
            if !item.trailing.is_empty() {
                frame
                    .text(&item.trailing)
                    .size(type_scale::CAPTION)
                    .color(if item.active {
                        p.accent_ink
                    } else {
                        p.text_tertiary
                    })
                    .show();
            }
        });
    response
}

pub(super) fn album_subtitle(album: &wavora_app::AlbumSummary, language: Language) -> String {
    if album.various_artists {
        text(language, Key::VariousArtists).to_owned()
    } else if album.artist.is_empty() {
        format!(
            "{} {}",
            album.track_count(),
            text(language, Key::TracksInFolder)
        )
    } else {
        album.artist.clone()
    }
}

/// The empty-library home: what Wavora is, and the one action that matters.
fn welcome(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
) {
    frame.size_next(width, height);
    frame
        .column()
        .width(width)
        .height(height)
        .items_center()
        .cross(Align::Center)
        .show(|frame| {
            kit::fill(frame);
            kit::empty_state(
                frame,
                app_icons,
                Glyph::FolderPlus,
                text(language, Key::WelcomeTitle),
                text(language, Key::WelcomeBody),
                (width - 80.0).clamp(240.0, 460.0),
            );
            if kit::button(
                frame,
                "home-add-folder",
                text(language, Key::AddMusicFolder),
                Some(app_icons.get(Glyph::FolderPlus)),
                Tone::Primary,
            )
            .clicked
                && let Some(uri) = optics_window::pick_folder(Some(text(language, Key::AddFolder)))
            {
                app.add_music_folder_by_uri(&uri);
            }
            kit::fill(frame);
        });
}
