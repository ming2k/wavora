//! Playlists: the cover gallery and one playlist's tracks.

use super::kit::{self, Tone};
use super::*;
use crate::ui_widgets::tokens::playlist;

pub(super) fn playlists(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    playlist_dialog: &mut PlaylistDialog,
) {
    let mut open = None;
    if app.playlist_detail_open() {
        playlist_detail(
            app, frame, app_icons, width, height, language, galleries, &mut open,
        );
    } else {
        playlist_collection(
            app, frame, app_icons, width, height, language, galleries, &mut open,
        );
    }
    playlist_dialog.show(app, frame, app_icons, galleries, language, open);
}

fn playlist_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    open: &mut Option<Action>,
) {
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let trigger = kit::toolbar(frame, |frame| {
        kit::fill(frame);
        kit::button_sm(
            frame,
            "playlist-new",
            text(language, Key::DefaultPlaylistName),
            Some(app_icons.get(Glyph::Plus)),
            Tone::Primary,
        )
    });

    let viewport = (height - control::SM - collection::TOOLBAR_GAP).max(1.0);
    if app.playlists().is_empty() {
        drop(galleries.playlist_covers(app, std::iter::empty()));
        frame
            .column()
            .width(grid_width)
            .height(viewport)
            .cross(Align::Center)
            .gap(space::LG)
            .show(|frame| {
                kit::fill(frame);
                let size = (viewport * 0.45)
                    .min(grid_width * 0.55)
                    .min(playlist::SLEEVE_MAX);
                sleeve(frame, app_icons, None, "", size);
                frame
                    .text(text(language, Key::NoPlaylists))
                    .size(type_scale::BODY)
                    .color(palette().text_secondary)
                    .wrap(true)
                    .show();
                kit::fill(frame);
            });
    } else {
        playlist_grid(app, frame, app_icons, width, viewport, galleries);
    }
    if trigger.clicked {
        *open = Some(Action::Create);
    }
}

const DIALOG: &str = "playlist-dialog";
const NAME_FIELD: &str = "playlist-name";
const DESCRIPTION_FIELD: &str = "playlist-description";

#[derive(Clone, Copy)]
enum Action {
    Create,
    Cover(PlaylistId),
    Description(PlaylistId),
    Delete(PlaylistId),
}

type Cover = (image::RgbaImage, Vec<u8>);

pub struct PlaylistDialog {
    action: Option<Action>,
    name: TextBuf,
    description: TextBuf,
    cover: Option<Cover>,
    pending: Option<crossbeam_channel::Receiver<Option<Cover>>>,
    invalid: bool,
}

impl Default for PlaylistDialog {
    fn default() -> Self {
        Self {
            action: None,
            name: TextBuf::new(128, ""),
            description: TextBuf::new(512, ""),
            cover: None,
            pending: None,
            invalid: false,
        }
    }
}

impl PlaylistDialog {
    pub(crate) fn is_open(&self) -> bool {
        self.action.is_some()
    }

    pub(super) fn close(&mut self, frame: &mut Frame, galleries: Galleries<'_>) {
        if self.is_open() {
            frame.place_close(DIALOG);
            kit::clear_focus(frame);
            kit::track_input_focus(NAME_FIELD, false);
            kit::track_input_focus(DESCRIPTION_FIELD, false);
            galleries.playlists.borrow_mut().clear_preview();
            *self = Self::default();
        }
    }

    fn pick(&mut self, language: Language) {
        let Some(uri) = optics_window::pick_file(Some(text(language, Key::ChooseCover))) else {
            return;
        };
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.pending = Some(rx);
        self.invalid = false;
        kit::mark_animation_pending();
        std::thread::spawn(move || {
            let path = wavora_media::file_uri_to_path(&uri).unwrap_or_else(|| uri.into());
            let _ = tx.send(crate::artwork::prepare_playlist_cover(&path));
        });
    }

    fn show(
        &mut self,
        app: &mut App,
        frame: &mut Frame,
        icons: &Icons,
        galleries: Galleries<'_>,
        language: Language,
        open: Option<Action>,
    ) {
        if let Some(action) = open {
            if matches!(action, Action::Description(_)) {
                self.description.set(app.selected_playlist_description());
            }
            self.action = Some(action);
            frame.place_open(DIALOG);
        }
        let Some(action) = self.action else { return };
        let target = match action {
            Action::Create => None,
            Action::Cover(id) | Action::Description(id) | Action::Delete(id) => Some(id),
        };
        if !frame.place_is_open(DIALOG)
            || target != app.selected_playlist_id()
            || app.lyrics_sheet_visible()
        {
            self.close(frame, galleries);
            return;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(crossbeam_channel::TryRecvError::Empty) => kit::mark_animation_pending(),
                result => {
                    self.pending = None;
                    if let Ok(Some(cover)) = result {
                        galleries.playlists.borrow_mut().clear_preview();
                        self.cover = Some(cover);
                    } else {
                        self.invalid = true;
                    }
                    kit::mark_frame_dirty();
                }
            }
        }
        let p = palette();
        let (w, h) = app.display_size();
        let bounds = Rect { x: 0., y: 0., w, h };
        frame.place(
            "playlist-scrim",
            &PlaceOpts {
                band: Band::Modal,
                interactive: true,
                layout: LayoutOpts {
                    bg: p.artwork_scrim,
                    ..Default::default()
                },
                ..PlaceOpts::exact(bounds)
            },
            |_| {},
        );
        let width = (w - space::XXL).clamp(1., playlist::EDITOR_MAX);
        let padding = space::LG;
        let content = width - padding * 2.;
        let (title, submit) = match action {
            Action::Create => (Key::DefaultPlaylistName, Key::CreatePlaylist),
            Action::Cover(_) => (Key::ChangeCover, Key::SaveCover),
            Action::Description(_) => (Key::EditDescription, Key::SaveDescription),
            Action::Delete(_) => (Key::DeletePlaylist, Key::DeletePlaylist),
        };
        let mut cancel = false;
        let mut confirm = false;
        frame.place(
            DIALOG,
            &PlaceOpts {
                band: Band::Modal,
                mode: PlaceMode::Centered,
                bounds,
                interactive: true,
                transient: true,
                layout: LayoutOpts {
                    width,
                    padding: Insets::all(padding),
                    gap: space::LG,
                    cross: Align::Stretch,
                    bg: match action {
                        Action::Create | Action::Description(_) => p.form_surface(),
                        Action::Cover(_) | Action::Delete(_) => p.surface_raised,
                    },
                    corner_radii: radius::XL.into(),
                    shadow: p.elevation_modal(),
                    ..Default::default()
                },
                ..Default::default()
            },
            |frame| {
                kit::text_strong(frame, text(language, title), type_scale::TITLE, p.text);
                let mut enter = false;
                if let Action::Delete(_) = action {
                    if let Some(list) = app.selected_playlist() {
                        frame
                            .text(&list.name)
                            .size(type_scale::HEADLINE)
                            .weight(650.)
                            .color(p.text)
                            .wrap(true)
                            .show();
                    }
                    frame
                        .text(text(language, Key::ConfirmDeletePlaylist))
                        .size(type_scale::BODY)
                        .color(p.text_secondary)
                        .wrap(true)
                        .show();
                } else {
                    if matches!(action, Action::Create) {
                        let field = kit::text_field(
                            frame,
                            NAME_FIELD,
                            &mut self.name,
                            text(language, Key::NewPlaylist),
                            text(language, Key::ClearPlaylistName),
                            icons,
                            Glyph::Edit,
                            content,
                            open.is_some(),
                        );
                        app.text_input_focused |= field.focused;
                        enter = field.submitted;
                    }
                    if matches!(action, Action::Create | Action::Description(_)) {
                        let description = kit::text_field(
                            frame,
                            DESCRIPTION_FIELD,
                            &mut self.description,
                            text(language, Key::PlaylistDescription),
                            text(language, Key::ClearDescription),
                            icons,
                            Glyph::Info,
                            content,
                            matches!(open, Some(Action::Description(_))),
                        );
                        app.text_input_focused |= description.focused;
                        enter |= description.submitted;
                    }
                }
                if matches!(action, Action::Create | Action::Cover(_)) {
                    let mut gallery = galleries.playlists.borrow_mut();
                    let texture = match (&self.cover, galleries.device) {
                        (Some((pixels, _)), Some(device)) => gallery.preview(device, pixels),
                        _ => target.and_then(|id| gallery.texture(id)),
                    };
                    let name = app
                        .selected_playlist()
                        .map_or_else(|| self.name.as_str().to_string(), |list| list.name.clone());
                    frame.row().gap(space::MD).items_center().show(|frame| {
                        sleeve(frame, icons, texture, &name, control::SM * 2.);
                        let label = if self.pending.is_some() {
                            Key::LoadingCover
                        } else if self.cover.is_some() {
                            Key::ChangeCover
                        } else {
                            Key::ChooseCover
                        };
                        if kit::button_sm_enabled(
                            frame,
                            "playlist-choose",
                            text(language, label),
                            None,
                            Tone::Filled,
                            self.pending.is_none(),
                        )
                        .clicked
                        {
                            self.pick(language);
                        }
                    });
                    if self.invalid {
                        frame
                            .text(text(language, Key::InvalidCover))
                            .size(type_scale::LABEL)
                            .color(p.danger)
                            .wrap(true)
                            .show();
                    }
                }
                let valid = self.pending.is_none()
                    && match action {
                        Action::Create => !self.name.as_str().trim().is_empty(),
                        Action::Cover(_) => self.cover.is_some(),
                        Action::Delete(_) | Action::Description(_) => true,
                    };
                frame
                    .row()
                    .width(content)
                    .gap(space::SM)
                    .items_center()
                    .show(|frame| {
                        kit::fill(frame);
                        cancel = kit::button_sm(
                            frame,
                            "playlist-cancel",
                            text(language, Key::Cancel),
                            None,
                            Tone::Ghost,
                        )
                        .clicked;
                        let tone = if matches!(action, Action::Delete(_)) {
                            Tone::Danger
                        } else {
                            Tone::Primary
                        };
                        let button = kit::button_sm_enabled(
                            frame,
                            "playlist-confirm",
                            text(language, submit),
                            None,
                            tone,
                            valid,
                        );
                        confirm = valid && (button.clicked || enter);
                    });
            },
        );
        if cancel {
            self.close(frame, galleries);
        } else if confirm {
            match action {
                Action::Create
                    if !app.create_described_playlist(
                        &self.name.as_str(),
                        &self.description.as_str(),
                    ) =>
                {
                    return;
                }
                Action::Description(id)
                    if !app.save_playlist_description(id, &self.description.as_str()) =>
                {
                    return;
                }
                Action::Delete(id) => app.delete_confirmed_playlist(id),
                _ => {}
            }
            if let Some((_, png)) = &self.cover
                && let Some(id) = app.selected_playlist_id()
            {
                if !app.save_playlist_cover(id, png) {
                    // Creation already succeeded. A retry should only save the cover.
                    self.action = Some(Action::Cover(id));
                    return;
                }
                galleries
                    .playlists
                    .borrow_mut()
                    .commit_preview(id, app.playlist_cover_candidates(id));
            }
            self.close(frame, galleries);
        }
    }
}

const RECORD_WIDTH_RATIO: f32 = 1.36;

fn monogram(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or_default();
    let mut letters = first.chars();
    let initial = letters.next();
    let second = words
        .next()
        .and_then(|word| word.chars().next())
        .or_else(|| letters.next());
    initial
        .into_iter()
        .chain(second)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A sleeve and the record peeking out from its right edge form one
/// non-interactive illustration. Only the enclosing card receives clicks.
fn sleeve(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    name: &str,
    size: f32,
) {
    let p = palette();
    let width = size * RECORD_WIDTH_RATIO;
    frame.stack().width(width).height(size).show(|frame| {
        for (scale, color) in [
            (0.96, p.canvas),
            (0.88, p.surface_control),
            (0.84, p.canvas),
            (0.68, p.surface_control),
            (0.64, p.canvas),
            (0.36, p.accent),
        ] {
            let diameter = size * scale;
            frame
                .row()
                .width(width)
                .height(size)
                .items_center()
                .padding(Insets {
                    left: width - size.midpoint(diameter),
                    ..Insets::ZERO
                })
                .show(|frame| {
                    frame
                        .column()
                        .width(diameter)
                        .height(diameter)
                        .corner_radii(radius::PILL)
                        .bg(color)
                        .show(|_| {});
                });
        }
        if texture.is_some() {
            kit::artwork(frame, icons, texture, size, radius::MD, Glyph::Playlist);
        } else {
            frame
                .column()
                .width(size)
                .height(size)
                .cross(Align::Center)
                .bg(p.surface_selected.lerp(p.accent, 0.24))
                .corner_radii(radius::MD)
                .show(|frame| {
                    kit::fill(frame);
                    if name.is_empty() {
                        kit::glyph(frame, icons.get(Glyph::Playlist), size * 0.36, p.text);
                    } else {
                        let initials = monogram(name);
                        frame
                            .text(&initials)
                            .size(size * 0.3)
                            .weight(750.0)
                            .color(p.text)
                            .show();
                    }
                    kit::fill(frame);
                });
        }
    });
}

fn playlist_card(
    frame: &mut Frame,
    icons: &Icons,
    id: &str,
    name: &str,
    texture: Option<ArtworkTexture>,
    width: f32,
    size: f32,
) -> Response {
    let p = palette();
    let motion = frame.motion(id);
    let bg = p
        .surface_card
        .lerp(p.surface_control, motion.hover_t)
        .lerp(p.surface_selected, motion.active_t);
    frame
        .column()
        .id_label(id, name)
        .width(width)
        .padding_xy(collection::INSET, collection::CARD_PAD_Y)
        .gap(space::MD)
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::LG)
        .show(|frame| {
            sleeve(frame, icons, texture, name, size);
            frame
                .row()
                .width(width - collection::INSET * 2.0)
                .height(control::XS)
                .items_center()
                .gap(space::SM)
                .show(|frame| {
                    frame
                        .text(name)
                        .size(type_scale::HEADLINE)
                        .weight(650.0)
                        .color(p.text)
                        .flex(1.0)
                        .ellipsis()
                        .show();
                    kit::glyph(
                        frame,
                        icons.get(Glyph::ChevronRight),
                        icon_size::MD,
                        p.text_secondary,
                    );
                });
        })
        .0
}

fn playlist_detail(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    open: &mut Option<Action>,
) {
    let p = palette();
    let Some((playlist_id, playlist_name)) = app
        .selected_playlist()
        .map(|playlist| (playlist.id, playlist.name.clone()))
    else {
        app.close_playlist_detail();
        return;
    };
    let track_count = app.selected_playlist_tracks().len();
    let header_width = (width - CONTENT_PAD).max(1.0);
    let show_cover = header_width >= playlist::DETAIL_COVER_MIN_WIDTH;
    let cover = if header_width >= crate::ui_widgets::tokens::track_table::ALBUM_MIN_WIDTH {
        playlist::DETAIL_COVER
    } else {
        playlist::DETAIL_COVER_COMPACT
    };
    let playlist_artwork = galleries.playlist_covers(
        app,
        (show_cover || frame.place_is_open(DIALOG))
            .then_some(playlist_id)
            .into_iter(),
    );
    let playing_track = app.current_track().map(|track| track.id);
    let included =
        playing_track.is_some_and(|id| app.playlists_containing_track(id).contains(&playlist_id));
    let current = app.selected_playlist_is_current();
    let pause = current && app.playback_state.is_active();
    let controls_width = header_width
        - collection::INSET
        - if show_cover {
            cover * RECORD_WIDTH_RATIO + space::MD
        } else {
            0.0
        };
    let button_size = if controls_width < control::SM * 5.0 + space::XS * 4.0 {
        control::XS
    } else {
        control::SM
    };
    let mut go_back = false;
    let mut toggle = false;
    let mut add = false;
    let description = app.selected_playlist_description();
    let info_height = playlist::DETAIL_MIN_HEIGHT
        + if description.is_empty() {
            0.0
        } else {
            control::XS
        };
    let header_height = if show_cover {
        cover.max(info_height)
    } else {
        info_height
    };
    frame
        .row()
        .width(header_width)
        .padding(Insets {
            left: collection::INSET,
            ..Insets::ZERO
        })
        .height(header_height)
        .gap(space::MD)
        .items_center()
        .show(|frame| {
            if show_cover {
                sleeve(
                    frame,
                    app_icons,
                    playlist_artwork.texture(playlist_id),
                    &playlist_name,
                    cover,
                );
            }
            frame.column().flex(1.0).gap(space::XS).show(|frame| {
                frame.row().items_center().show(|frame| {
                    go_back = kit::button_sm(
                        frame,
                        "playlist-back",
                        text(language, Key::BackToPlaylists),
                        Some(app_icons.get(Glyph::ChevronLeft)),
                        Tone::Ghost,
                    )
                    .clicked;
                });
                frame
                    .text(&playlist_name)
                    .size(type_scale::DISPLAY)
                    .weight(700.0)
                    .color(p.text)
                    .ellipsis()
                    .show();
                if !description.is_empty() {
                    frame
                        .text(description)
                        .size(type_scale::BODY)
                        .color(p.text_secondary)
                        .ellipsis()
                        .show();
                }
                let mut meta =
                    format!("{track_count} {}", text(language, Key::Tracks(track_count)));
                if current {
                    meta.push_str("  ·  ");
                    meta.push_str(text(language, Key::PlaylistInQueue));
                }
                frame
                    .text(&meta)
                    .size(type_scale::LABEL)
                    .color(if current {
                        p.accent_ink
                    } else {
                        p.text_secondary
                    })
                    .ellipsis()
                    .show();
                frame.row().gap(space::XS).items_center().show(|frame| {
                    let mut button = |id, glyph, key, tone| {
                        kit::icon_button(
                            frame,
                            id,
                            text(language, key),
                            app_icons.get(glyph),
                            button_size,
                            icon_size::MD,
                            tone,
                        )
                        .clicked
                    };
                    if track_count > 0 {
                        let (glyph, key) = if pause {
                            (Glyph::Pause, Key::Pause)
                        } else {
                            (Glyph::Play, Key::Play)
                        };
                        toggle = button("playlist-play", glyph, key, Tone::Primary);
                    }
                    if playing_track.is_some() {
                        add = if included {
                            button(
                                "playlist-included",
                                Glyph::Check,
                                Key::TrackInPlaylist,
                                Tone::Active,
                            )
                        } else {
                            button(
                                "playlist-add-current",
                                Glyph::Plus,
                                Key::AddCurrentTrack,
                                Tone::Filled,
                            )
                        };
                    }
                    for (id, glyph, key, action) in [
                        (
                            "playlist-description-edit",
                            Glyph::Edit,
                            Key::EditDescription,
                            Action::Description(playlist_id),
                        ),
                        (
                            "playlist-cover",
                            Glyph::Image,
                            Key::ChangeCover,
                            Action::Cover(playlist_id),
                        ),
                        (
                            "playlist-delete",
                            Glyph::Trash,
                            Key::DeletePlaylist,
                            Action::Delete(playlist_id),
                        ),
                    ] {
                        if button(id, glyph, key, Tone::Filled) {
                            *open = Some(action);
                        }
                    }
                });
            });
        });
    if go_back {
        app.close_playlist_detail();
        return;
    }
    if toggle {
        app.toggle_selected_playlist();
    }
    if add && included {
        app.set_toast(text(language, Key::TrackInPlaylist).to_owned(), false);
    } else if add {
        app.add_current_to_selected_playlist();
    }
    if track_count == 0 {
        frame
            .text(text(language, Key::EmptyPlaylistHint))
            .size(type_scale::BODY)
            .color(p.text_secondary)
            .wrap(true)
            .show();
        return;
    }
    let columns = [
        TableColumn {
            title: text(language, Key::Title),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Artist),
            width: 0.0,
        },
        TableColumn {
            title: text(language, Key::Duration),
            width: crate::ui_widgets::tokens::track_table::DURATION,
        },
    ];
    let table_height = (height - header_height - space::LG).max(control::XS);
    let tracks = app.selected_playlist_tracks();
    frame.size_next(width, table_height);
    let highlight = app.playlist_highlight_row();
    let playback = playback_mark(app);
    let result = table(
        frame,
        "playlist-table",
        &columns,
        tracks.len(),
        TableOpts {
            right_pressed: app.table_right_pressed(),
            show_header: true,
            title_column: 0,
            viewport_width: Some(width),
            viewport_height: Some(table_height),
        },
        |row| compose::RowState {
            playback: playback.when(app.playlist_row_is_current(row)),
            selected: highlight == Some(row),
        },
        |row, column| {
            let Some(track) = tracks.get(row) else {
                return String::new();
            };
            match column {
                0 if track.available => track.title.clone(),
                0 => format!("{} · {}", track.title, text(language, Key::MissingTrack)),
                1 => track.artist.clone(),
                2 => format_duration(track.duration_ms),
                _ => String::new(),
            }
        },
    );
    let activated = result.clicked.then_some(result.selected).flatten();
    if let Some(row) = activated {
        app.click_playlist_table_row(row);
    }
    if let Some((row, anchor)) = result.context_row {
        app.open_playlist_row_menu(row, (anchor.x, anchor.y, anchor.w, anchor.h));
    }
}

fn playlist_grid(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    viewport_height: f32,
    galleries: Galleries<'_>,
) {
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let card_count = app.playlists().len();
    // Reserve space for a full row even when the collection has only one card.
    let (columns, slot) = kit::columns_for(grid_width, playlist::CARD_MIN, space::MD, usize::MAX);
    let card = slot.min(playlist::CARD_MAX);
    let size = ((card - collection::INSET * 2.0) / RECORD_WIDTH_RATIO).max(1.0);
    let row_height = size + collection::CARD_PAD_Y * 2.0 + space::MD + control::XS;
    let row_step = row_height + space::MD;
    let total_rows = card_count.div_ceil(columns);
    let scroll_y = frame
        .scroll_offset("playlist-cover-gallery")
        .map_or(0.0, |(_, y)| y)
        .clamp(
            0.0,
            (total_rows as f32 * row_step - space::MD - viewport_height).max(0.0),
        );
    let first_row = (scroll_y / row_step).floor() as usize;
    let visible_rows = (viewport_height.max(row_step) / row_step).ceil() as usize;
    let start_row = first_row.saturating_sub(1).min(total_rows);
    let end_row = (first_row + visible_rows + 1).min(total_rows);
    let visible = &app.playlists()[start_row * columns..(end_row * columns).min(card_count)];
    let playlist_artwork = galleries.playlist_covers(app, visible.iter().map(|list| list.id));
    let mut open_action = None;

    frame
        .scroll_area("playlist-cover-gallery")
        .width(width)
        .height(viewport_height)
        .padding_insets(Insets {
            top: 0.0,
            right: CONTENT_PAD,
            bottom: 0.0,
            left: 0.0,
        })
        .show(|frame| {
            frame
                .column()
                .width(grid_width)
                .gap(space::MD)
                .cross(Align::Stretch)
                .show(|frame| {
                    if start_row > 0 {
                        frame.spacer(start_row as f32 * row_step - space::MD);
                    }
                    for row in visible.chunks(columns) {
                        frame.row().height(row_height).gap(space::MD).show(|frame| {
                            for playlist in row {
                                let id = format!("playlist-card-{}", playlist.id);
                                if playlist_card(
                                    frame,
                                    app_icons,
                                    &id,
                                    &playlist.name,
                                    playlist_artwork.texture(playlist.id),
                                    card,
                                    size,
                                )
                                .clicked
                                {
                                    open_action = Some(playlist.id);
                                }
                            }
                        });
                    }
                    if end_row < total_rows {
                        frame.spacer((total_rows - end_row) as f32 * row_step - space::MD);
                    }
                });
        });
    if let Some(playlist_id) = open_action {
        app.open_playlist(playlist_id);
    }
}
