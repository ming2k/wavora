//! Tables, home tiles and the queue share one track menu. The row records
//! a one-shot request. Open and render the transient at the root, since
//! Optics resolves IDs relative to the current container. Once open, let
//! Optics own dismissal so Escape and outside clicks stay dismissed.
use super::compose::TRACK_MENU_ID;
use super::*;
use portico_app::ui::patterns::MenuItem;
use wavora_app::TrackMenuAction;

pub(super) fn open_track_row_menu(app: &mut App, track_id: TrackId, anchor: Rect) {
    app.open_track_menu(track_id, (anchor.x, anchor.y, anchor.w, anchor.h));
}

/// Apply menu commands and return the track to seed a new playlist, if requested.
pub(super) fn track_row_menu(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) -> Option<TrackId> {
    #[derive(Clone, Copy)]
    enum Command {
        Track(TrackMenuAction),
        Playlists,
        Create,
        Toggle(PlaylistId),
    }

    if app.take_track_menu_request() {
        kit::mark_animation_pending();
        if frame.place_is_open(TRACK_MENU_ID) {
            frame.place_close(TRACK_MENU_ID);
        }
        frame.place_open(TRACK_MENU_ID);
    }
    if !frame.place_is_open(TRACK_MENU_ID) {
        // Either the menu was never opened, or portico-ui dismissed it at the
        // end of the previous frame. The transient is the authority, so the app's
        // record follows it rather than the other way around.
        if app.track_menu().is_some() {
            kit::mark_animation_pending();
        }
        app.close_track_menu();
        return None;
    }
    let Some(menu) = app.track_menu() else {
        // The transient outlived the app's record of it (a view change that
        // cleared the target). Close the orphan rather than painting a popup
        // with no track behind it.
        frame.place_close(TRACK_MENU_ID);
        return None;
    };

    let mut rows = Vec::new();
    let mut commands = Vec::new();
    let item = |key, glyph| MenuItem::new(text(language, key)).icon(app_icons.get(glyph));
    let mut push = |row, command| {
        rows.push(row);
        commands.push(command);
        rows.len() - 1
    };
    let branch = app.track_menu_favorite().map(|favorite| {
        push(
            item(Key::Play, Glyph::Play),
            Command::Track(TrackMenuAction::Play),
        );
        let label = if favorite {
            Key::RemoveFromFavorites
        } else {
            Key::AddToFavorites
        };
        let mut heart =
            MenuItem::new(text(language, label)).icon(app_icons.pick(Glyph::Heart, !favorite));
        if app
            .current_track()
            .is_some_and(|track| track.id == menu.track_id)
        {
            heart = heart.shortcut("F");
        }
        push(heart, Command::Track(TrackMenuAction::ToggleFavorite));
        let branch = push(
            item(Key::AddToPlaylist, Glyph::PlaylistPlus),
            Command::Playlists,
        );
        push(
            item(Key::CopyPath, Glyph::Copy),
            Command::Track(TrackMenuAction::CopyPath),
        );
        branch
    });
    if let Some(row) = app.track_menu_playlist_row() {
        push(
            item(Key::MoveUp, Glyph::ArrowUp).disabled(row == 0),
            Command::Track(TrackMenuAction::MoveUp),
        );
        push(
            item(Key::MoveDown, Glyph::ArrowDown)
                .disabled(row + 1 >= app.selected_playlist_tracks().len()),
            Command::Track(TrackMenuAction::MoveDown),
        );
        push(
            item(Key::RemoveFromPlaylist, Glyph::X),
            Command::Track(TrackMenuAction::RemoveFromPlaylist),
        );
    }
    let roots = rows.len();
    if let Some(branch) = branch {
        let choices = app.playlist_choices(menu.track_id);
        rows[branch].children = roots..roots + 1 + choices.len();
        rows.push(item(Key::DefaultPlaylistName, Glyph::Plus));
        commands.push(Command::Create);
        for (list, checked) in choices {
            let icon = if checked {
                Glyph::Check
            } else {
                Glyph::Playlist
            };
            rows.push(
                MenuItem::new(list.name.as_str())
                    .icon(app_icons.get(icon))
                    .checked(checked)
                    .keep_open(true),
            );
            commands.push(Command::Toggle(list.id));
        }
    }
    if rows.is_empty() {
        frame.place_close(TRACK_MENU_ID);
        kit::mark_animation_pending();
        app.close_track_menu();
        return None;
    }
    let (x, y, w, h) = menu.anchor;
    let chosen = compose::popup_menu(frame, TRACK_MENU_ID, Rect { x, y, w, h }, &rows, roots)?;
    kit::mark_animation_pending();
    match commands[chosen] {
        Command::Track(action) => app.apply_track_menu_action(action),
        Command::Toggle(id) => {
            app.toggle_track_in_playlist(id, menu.track_id);
        }
        Command::Create => {
            app.close_track_menu();
            return Some(menu.track_id);
        }
        Command::Playlists => unreachable!("Optics only activates leaves"),
    }
    None
}

/// Scrollable playlist-selection popover for the player bar.
///
/// Stays open across clicks so the user can continuously add/remove a track
/// across multiple playlists; closes on outside click, Escape, or trigger toggle.
pub(super) fn playlist_picker_popup(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    overlay_id: &str,
    anchor: Rect,
    anchor_align: Align,
    track_id: TrackId,
    language: Language,
) {
    const MIN_CARD_WIDTH: f32 = 168.0;
    const MAX_CARD_WIDTH: f32 = 240.0;
    const ROW_HEIGHT: f32 = 34.0;
    const ROW_GAP: f32 = 2.0;
    const MAX_LIST_HEIGHT: f32 = 220.0;

    let p = palette();
    let title = text(language, Key::AddToPlaylist);
    let playlists: Vec<_> = app
        .playlist_choices(track_id)
        .map(|(list, included)| (list.id, list.name.as_str(), included))
        .collect();

    let count = playlists.len();
    let content_height = if count == 0 {
        0.0
    } else {
        (count as f32 * ROW_HEIGHT + count.saturating_sub(1) as f32 * ROW_GAP).max(ROW_HEIGHT)
    };
    let scrollable = content_height > MAX_LIST_HEIGHT;
    let scrollbar_reserve = if scrollable {
        crate::ui_widgets::scrollbar_reserve(&frame.theme())
    } else {
        0.0
    };

    let header_w =
        frame.measure_text(title, type_scale::CAPTION).width + icon_size::SM + space::XS * 3.0;
    let row_chrome = space::SM * 2.0 + icon_size::SM * 2.0 + space::SM * 2.0 + scrollbar_reserve;
    let max_row_w = playlists
        .iter()
        .map(|(_, name, _)| frame.measure_text(name, type_scale::BODY).width + row_chrome)
        .fold(0.0_f32, f32::max);
    let card_width =
        (header_w.max(max_row_w) + space::SM * 2.0 + 4.0).clamp(MIN_CARD_WIDTH, MAX_CARD_WIDTH);
    let inner_width = card_width - space::SM * 2.0;

    let mut toggled: Option<PlaylistId> = None;

    frame.place(
        overlay_id,
        &PlaceOpts {
            anchor_align,
            layout: LayoutOpts {
                gap: space::SM,
                padding: Insets::all(space::SM),
                cross: Align::Stretch,
                bg: p.surface_raised,
                corner_radii: radius::LG.into(),
                shadow: p.elevation_popover(),
                min_width: card_width,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::anchored(anchor)
        },
        |frame| {
            frame
                .row()
                .width(inner_width)
                .gap(space::XS)
                .padding_xy(space::XS, space::XXS)
                .items_center()
                .show(|frame| {
                    kit::glyph(
                        frame,
                        app_icons.get(Glyph::PlaylistPlus),
                        icon_size::SM,
                        p.text_secondary,
                    );
                    kit::text_strong(frame, title, type_scale::CAPTION, p.text_secondary);
                });

            if playlists.is_empty() {
                frame
                    .row()
                    .width(inner_width)
                    .padding_xy(space::XS, space::SM)
                    .show(|frame| {
                        frame
                            .text(text(language, Key::NoPlaylists))
                            .size(type_scale::CAPTION)
                            .color(p.text_tertiary)
                            .wrap(true)
                            .max_width(inner_width - space::XS * 2.0)
                            .show();
                    });
            } else {
                let list_height = content_height.min(MAX_LIST_HEIGHT);
                let scroll_id = format!("{overlay_id}-scroll");
                let playlist_icon = app_icons.get(Glyph::Playlist);
                let check_icon = app_icons.get(Glyph::Check);
                let name_width = (inner_width
                    - scrollbar_reserve
                    - space::SM * 2.0
                    - icon_size::SM * 2.0
                    - space::SM * 2.0)
                    .max(1.0);
                frame
                    .scroll_area(&scroll_id)
                    .width(inner_width)
                    .height(list_height)
                    .show(|frame| {
                        frame
                            .column()
                            .gap(ROW_GAP)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                for &(playlist_id, name, included) in &playlists {
                                    let row_id = format!("{overlay_id}-item-{playlist_id}");
                                    let motion = frame.motion(&row_id);
                                    let bg = Color::TRANSPARENT
                                        .lerp(p.hover, motion.hover_t)
                                        .lerp(p.pressed, motion.active_t);
                                    let icon_color = if included {
                                        p.accent_ink
                                    } else {
                                        p.text_secondary.lerp(p.text, motion.hover_t)
                                    };
                                    let (response, ()) = frame
                                        .row()
                                        .id_label(&row_id, name)
                                        .height(ROW_HEIGHT)
                                        .gap(space::SM)
                                        .padding_xy(space::SM, 0.0)
                                        .items_center()
                                        .bg(bg)
                                        .corner_radii(radius::SM)
                                        .show(|frame| {
                                            kit::glyph(
                                                frame,
                                                playlist_icon,
                                                icon_size::SM,
                                                icon_color,
                                            );
                                            frame.row().width(name_width).show(|frame| {
                                                frame
                                                    .text(name)
                                                    .width(name_width)
                                                    .max_width(name_width)
                                                    .size(type_scale::BODY)
                                                    .color(p.text)
                                                    .ellipsis()
                                                    .show();
                                            });
                                            if included {
                                                kit::glyph(
                                                    frame,
                                                    check_icon,
                                                    icon_size::SM,
                                                    p.accent_ink,
                                                );
                                            } else {
                                                frame.spacer(icon_size::SM);
                                            }
                                        });
                                    if response.clicked {
                                        toggled = Some(playlist_id);
                                    }
                                }
                            });
                    });
            }
        },
    );

    if let Some(playlist_id) = toggled {
        app.toggle_track_in_playlist(playlist_id, track_id);
    }
}
