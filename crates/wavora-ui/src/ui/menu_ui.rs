//! The track row context menu: the one place its items are described, drawn,
//! and resolved back into an [`App`] mutation.
//!
//! Kept out of the individual table views because four of them (library,
//! favorites, recent, and playlist detail) open the same menu on the same
//! kind of row. Building the item list here means the label set, the
//! enabled/disabled rules, and the applied action cannot drift between them.
//!
//! ## Open-state ownership
//!
//! The menu is opened in two halves, and the split is deliberate: the *row*
//! that was secondary-clicked opens the UI transient (`place_open`) because
//! it is the only place that knows the pointer pressed on it, while [`App`]
//! holds the track the menu names. This module reconciles the two every frame.
//!
//! Optics hides transients at `optics_ui_end`, i.e. *after* the build. So the app
//! flag must not be treated as the authority on whether the popup is drawn:
//! the materialized transient is. Reading `place_is_open` first, and closing
//! the app flag when it reports closed, is what stops the UI's dismissal from
//! being undone by this very function on the following frame.
use super::compose::{ContextItem, PLAYLIST_PICKER_ID, TRACK_MENU_ID, context_menu};
use super::*;
use wavora_app::TrackMenuAction;

/// Opens the row menu transient for a secondary-clicked row.
///
/// Called by the table views on the frame they see the click, so the transient
/// exists before [`track_row_menu`] renders it in the same build. optics-ui grants
/// a same-frame open a dismissal grace, which is why the press that opened it
/// cannot also close it.
///
/// The transient is opened only if the app accepts the target: a popup with
/// no track behind it would draw a menu whose every item resolves to nothing.
pub(super) fn open_track_row_menu(
    app: &mut App,
    frame: &mut Frame,
    track_id: TrackId,
    anchor: Rect,
) {
    if app.open_track_menu(track_id, (anchor.x, anchor.y, anchor.w, anchor.h)) {
        frame.place_open(TRACK_MENU_ID);
    }
}

/// Draws the track row menu when it is open, and applies the chosen action.
pub(super) fn track_row_menu(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    if !frame.place_is_open(TRACK_MENU_ID) {
        // Either the menu was never opened, or optics-ui dismissed it at the
        // end of the previous frame. The transient is the authority, so the app's
        // record follows it rather than the other way around.
        app.close_track_menu();
        return;
    }
    let Some(menu) = app.track_menu() else {
        // The transient outlived the app's record of it (a view change that
        // cleared the target). Close the orphan rather than painting a popup
        // with no track behind it.
        frame.place_close(TRACK_MENU_ID);
        return;
    };

    let favorite = app.track_menu_favorite().unwrap_or(false);
    let can_add_to_playlist = app.track_menu_can_add_to_playlist();
    // The `F` accelerator toggles the *playing* track, so it only describes
    // this menu's favourite item when the menu was opened on that same track.
    // Advertising it on a different row would promise an action that lands
    // somewhere else.
    let favorite_shortcut =
        (app.current_track().map(|track| track.id) == Some(menu.track_id)).then(|| "F".to_owned());
    let items = [
        ContextItem::action(text(language, Key::Play), TrackMenuAction::Play),
        ContextItem::separator(),
        if favorite {
            ContextItem::action(
                text(language, Key::RemoveFromFavorites),
                TrackMenuAction::ToggleFavorite,
            )
        } else {
            ContextItem::action(
                text(language, Key::AddToFavorites),
                TrackMenuAction::ToggleFavorite,
            )
        },
        ContextItem::action(
            text(language, Key::AddToPlaylist),
            TrackMenuAction::AddToPlaylist,
        )
        .disabled(!can_add_to_playlist),
        ContextItem::separator(),
        ContextItem::action(text(language, Key::CopyPath), TrackMenuAction::CopyPath),
    ];
    // Decorate only the favourite item: it is the menu's one piece of state.
    // The heart glyph is already registered by the player bar, so a build that
    // lacks it draws no icon rather than a mismatched built-in.
    let decorate = |index: usize, item: ContextItem<TrackMenuAction>| match index {
        2 => {
            let item = item.icon(app_icons.pick(Glyph::Heart, !favorite));
            favorite_shortcut
                .as_ref()
                .map_or(item.clone(), |hint| item.shortcut(hint.clone()))
        }
        3 => item.icon(app_icons.get(Glyph::PlaylistPlus)),
        _ => item,
    };
    let items: Vec<ContextItem<TrackMenuAction>> = items
        .into_iter()
        .enumerate()
        .map(|(index, item)| decorate(index, item))
        .collect();

    let anchor = Rect {
        x: menu.anchor.0,
        y: menu.anchor.1,
        w: menu.anchor.2,
        h: menu.anchor.3,
    };
    if let Some(action) = context_menu(frame, TRACK_MENU_ID, anchor, &items) {
        app.apply_track_menu_action(action);
        if action == TrackMenuAction::AddToPlaylist && app.playlist_picker().is_some() {
            frame.place_open(PLAYLIST_PICKER_ID);
        }
    }
}

/// Draws the track-row "add to playlist" picker when open.
pub(super) fn track_playlist_picker(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    language: Language,
) {
    if !frame.place_is_open(PLAYLIST_PICKER_ID) {
        app.close_playlist_picker();
        return;
    }
    let Some(picker) = app.playlist_picker() else {
        frame.place_close(PLAYLIST_PICKER_ID);
        return;
    };
    let anchor = Rect {
        x: picker.anchor.0,
        y: picker.anchor.1,
        w: picker.anchor.2,
        h: picker.anchor.3,
    };
    playlist_picker_popup(
        app,
        frame,
        app_icons,
        PLAYLIST_PICKER_ID,
        anchor,
        Align::Start,
        picker.track_id,
        language,
    );
}

/// Shared scrollable playlist-selection popover used by both the player bar
/// and track row context menus.
///
/// Stays open across clicks so the user can continuously add/remove a track
/// across multiple playlists; closes on outside click, Escape, or trigger toggle.
#[allow(clippy::cast_precision_loss, clippy::too_many_arguments)]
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
    let memberships = app.playlists_containing_track(track_id).clone();
    let playlists: Vec<(PlaylistId, String, bool)> = app
        .playlists()
        .iter()
        .map(|playlist| {
            let included = memberships.contains(&playlist.id);
            (playlist.id, playlist.name.clone(), included)
        })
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
                                for (playlist_id, name, included) in &playlists {
                                    let row_id = format!("{overlay_id}-item-{playlist_id}");
                                    let motion = frame.motion(&row_id);
                                    let bg = Color::TRANSPARENT
                                        .lerp(p.hover, motion.hover_t)
                                        .lerp(p.pressed, motion.active_t);
                                    let icon_color = if *included {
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
                                            if *included {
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
                                        toggled = Some(*playlist_id);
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
