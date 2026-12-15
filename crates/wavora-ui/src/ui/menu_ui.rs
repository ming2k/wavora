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
use super::compose::{ContextItem, TRACK_MENU_ID, context_menu};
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
            TrackMenuAction::AddToSelectedPlaylist,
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
    }
}
