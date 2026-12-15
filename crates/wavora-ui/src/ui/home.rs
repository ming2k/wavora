//! Home: the landing page, built only from what is on this machine.
//!
//! A streaming client's home is a storefront (charts, radios, editors'
//! picks). Wavora's counterpart answers "what do I already have, and what
//! should I play next?": quick actions over the local library, the albums
//! you were just listening to, a deterministic daily pick from your own
//! shelves, and your playlists. With an empty library the page becomes the
//! onboarding surface instead.

use super::kit::{self, Tone};
use super::*;

const CARD_MIN: f32 = 156.0;
const CARD_MAX_COLUMNS: usize = 8;
const ACTION_MIN: f32 = 196.0;

/// Days since the Unix epoch: the seed of the daily pick.
fn today() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() / 86_400)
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
    if app.tracks().is_empty() {
        welcome(app, frame, app_icons, width, height, language);
        return;
    }
    app.albums();
    let p = palette();
    frame.size_next(width, height);
    frame.scroll("home-scroll", |frame| {
        frame
            .column()
            .width(width - space::SM)
            .gap(space::XXL + space::XS)
            .cross(Align::Stretch)
            .show(|frame| {
                let stats = app.catalog_stats();
                let subtitle = format!(
                    "{} {}  ·  {} {}  ·  {}",
                    app.tracks().len(),
                    text(language, Key::TracksInFolder),
                    stats.albums,
                    text(language, Key::Albums),
                    text(language, Key::OfflineReady),
                );
                kit::page_header(frame, text(language, Key::Home), Some(&subtitle), |frame| {
                    if app.scanning {
                        kit::chip(
                            frame,
                            text(language, Key::Scanning),
                            Some(app_icons.get(Glyph::Refresh)),
                            p.accent_ink,
                            p.accent_soft,
                        );
                    }
                });

                quick_actions(app, frame, app_icons, width - space::SM, language);

                let (columns, card) =
                    kit::columns_for(width - space::SM, CARD_MIN, space::SM, CARD_MAX_COLUMNS);

                let recent: Vec<_> = app
                    .recent_albums(columns)
                    .into_iter()
                    .map(|album| {
                        (
                            album.key.clone(),
                            album.title.clone(),
                            album_subtitle(album, language),
                            album.cover_uri.clone(),
                        )
                    })
                    .collect();
                if !recent.is_empty() {
                    frame
                        .column()
                        .gap(space::SM)
                        .cross(Align::Stretch)
                        .show(|frame| {
                            if kit::section_header(
                                frame,
                                "home-recent-all",
                                text(language, Key::JumpBackIn),
                                Some(text(language, Key::SeeAll)),
                            ) {
                                app.view = View::Recent;
                            }
                            album_row(app, frame, app_icons, &recent, card, galleries);
                        });
                }

                let picks: Vec<_> = app
                    .rediscover_albums(columns * 2, today())
                    .into_iter()
                    .map(|album| {
                        (
                            album.key.clone(),
                            album.title.clone(),
                            album_subtitle(album, language),
                            album.cover_uri.clone(),
                        )
                    })
                    .collect();
                if !picks.is_empty() {
                    frame
                        .column()
                        .gap(space::SM)
                        .cross(Align::Stretch)
                        .show(|frame| {
                            if kit::section_header(
                                frame,
                                "home-albums-all",
                                text(language, Key::Rediscover),
                                Some(text(language, Key::AllAlbums)),
                            ) {
                                app.close_album();
                                app.view = View::Albums;
                            }
                            kit::text(
                                frame,
                                text(language, Key::RediscoverHint),
                                type_scale::CAPTION,
                                p.text_secondary,
                            );
                            for chunk in picks.chunks(columns) {
                                album_row(app, frame, app_icons, chunk, card, galleries);
                            }
                        });
                }

                let playlists: Vec<_> = app
                    .playlists()
                    .iter()
                    .take(columns)
                    .map(|playlist| (playlist.id, playlist.name.clone()))
                    .collect();
                if !playlists.is_empty() {
                    frame
                        .column()
                        .gap(space::SM)
                        .cross(Align::Stretch)
                        .show(|frame| {
                            if kit::section_header(
                                frame,
                                "home-playlists-all",
                                text(language, Key::Playlists),
                                Some(text(language, Key::SeeAll)),
                            ) {
                                app.close_playlist_detail();
                                app.view = View::Playlists;
                            }
                            let mut opened = None;
                            frame.row().gap(space::SM).show(|frame| {
                                for (id, name) in &playlists {
                                    let card_id = format!("home-playlist-{id}");
                                    let subtitle = text(language, Key::Playlists);
                                    if kit::cover_card(
                                        frame,
                                        &card_id,
                                        app_icons,
                                        galleries.playlists.texture(*id),
                                        Glyph::Playlist,
                                        name,
                                        subtitle,
                                        card,
                                    )
                                    .clicked
                                    {
                                        opened = Some(*id);
                                    }
                                }
                            });
                            if let Some(id) = opened {
                                app.open_playlist(id);
                                app.view = View::Playlists;
                            }
                        });
                }
                frame.spacer(space::LG);
            });
    });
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

/// One row of album cards; a click opens the album.
fn album_row(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    albums: &[(String, String, String, String)],
    card: f32,
    galleries: Galleries<'_>,
) {
    let mut opened = None;
    frame.row().gap(space::SM).show(|frame| {
        for (key, title, subtitle, cover) in albums {
            let token = album_token(key);
            request_album_cover(token, cover);
            let id = format!("album-card-{token:x}");
            if kit::cover_card(
                frame,
                &id,
                app_icons,
                galleries.albums.texture(token),
                Glyph::Album,
                title,
                subtitle,
                card,
            )
            .clicked
            {
                opened = Some(key.clone());
            }
        }
    });
    if let Some(key) = opened {
        app.open_album(&key);
    }
}

fn quick_actions(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    language: Language,
) {
    let tracks = app.tracks().len();
    // The cached favourites index is the count only while no search narrows
    // it; a fresh O(N) walk per frame is not worth a number on a tile.
    let favorites = app
        .search
        .is_empty()
        .then(|| app.visible_track_indices(true).len());
    let actions = [
        (
            "home-shuffle-all",
            Glyph::Shuffle,
            text(language, Key::ShuffleAll),
            format!("{tracks} {}", text(language, Key::TracksInFolder)),
        ),
        (
            "home-play-favorites",
            Glyph::Heart,
            text(language, Key::PlayFavorites),
            favorites.map_or_else(
                || text(language, Key::Favorites).to_owned(),
                |count| format!("{count} {}", text(language, Key::TracksInFolder)),
            ),
        ),
        (
            "home-open-stage",
            Glyph::Stage,
            text(language, Key::VisualStage),
            text(language, Key::StageHint).to_owned(),
        ),
        (
            "home-rescan",
            Glyph::Refresh,
            text(language, Key::RescanLibrary),
            if app.scanning {
                text(language, Key::Scanning).to_owned()
            } else {
                text(language, Key::LastScanIdle).to_owned()
            },
        ),
    ];
    // Four actions: one row of four or two rows of two, never an orphan.
    let (mut columns, mut tile) = kit::columns_for(width, ACTION_MIN, space::MD, actions.len());
    if columns == 3 {
        (columns, tile) = kit::columns_for(width, ACTION_MIN, space::MD, 2);
    }
    let p = palette();
    frame
        .column()
        .gap(space::SM)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .text(text(language, Key::QuickActions))
                .size(type_scale::TITLE)
                .weight(650.0)
                .color(p.text)
                .show();
            for chunk in actions.chunks(columns) {
                frame.row().gap(space::MD).show(|frame| {
                    for (id, glyph, title, hint) in chunk {
                        if kit::action_tile(frame, id, app_icons, *glyph, title, hint, tile).clicked
                        {
                            match *id {
                                "home-shuffle-all" => app.play_random(),
                                "home-play-favorites" => app.play_favorites(),
                                "home-open-stage" => app.view = View::Visuals,
                                _ => app.rescan_library(),
                            }
                        }
                    }
                });
            }
        });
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
