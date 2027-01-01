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
    scroll: &mut f32,
    playlist_dialog: &mut PlaylistDialog,
) {
    let mut open = None;
    if app.playlist_detail_open() {
        playlist_detail(
            app, frame, app_icons, width, height, language, galleries, &mut open,
        );
    } else {
        playlist_collection(
            app, frame, app_icons, width, height, language, galleries, scroll, &mut open,
        );
    }
    if !playlist_dialog.creating_for_track() {
        playlist_dialog.show(app, frame, app_icons, galleries, language, open);
    }
}

fn playlist_collection(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    galleries: Galleries<'_>,
    scroll: &mut f32,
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
        playlist_grid(
            app, frame, app_icons, width, viewport, galleries, language, scroll,
        );
    }
    if trigger.clicked {
        *open = Some(Action::Create(None));
    }
}

const DIALOG: &str = "playlist-dialog";
const NAME_FIELD: &str = "playlist-name";
const DESCRIPTION_FIELD: &str = "playlist-description";

#[derive(Clone, Copy)]
enum Action {
    Create(Option<TrackId>),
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
    pub(super) fn creating_for_track(&self) -> bool {
        matches!(self.action, Some(Action::Create(Some(_))))
    }

    pub(super) fn show_for_track(
        &mut self,
        app: &mut App,
        frame: &mut Frame,
        icons: &Icons,
        galleries: Galleries<'_>,
        language: Language,
        track: Option<TrackId>,
    ) {
        if track.is_some() || self.creating_for_track() {
            self.show(
                app,
                frame,
                icons,
                galleries,
                language,
                track.map(|id| Action::Create(Some(id))),
            );
        }
    }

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
        let Some(uri) = portico_app::window::pick_file(Some(text(language, Key::ChooseCover)))
        else {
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
            Action::Create(_) => None,
            Action::Cover(id) | Action::Description(id) | Action::Delete(id) => Some(id),
        };
        if !frame.place_is_open(DIALOG)
            || (!self.creating_for_track() && target != app.selected_playlist_id())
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
            Action::Create(_) => (Key::DefaultPlaylistName, Key::CreatePlaylist),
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
                        Action::Create(_) | Action::Description(_) => p.form_surface(),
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
                    if matches!(action, Action::Create(_)) {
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
                    if matches!(action, Action::Create(_) | Action::Description(_)) {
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
                if matches!(action, Action::Create(None) | Action::Cover(_)) {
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
                        Action::Create(_) => !self.name.as_str().trim().is_empty(),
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
                Action::Create(Some(track))
                    if !app.create_playlist_for_track(
                        &self.name.as_str(),
                        &self.description.as_str(),
                        track,
                    ) =>
                {
                    return;
                }
                Action::Create(None)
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

/// Static artwork for the editor and empty state.
fn sleeve(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    name: &str,
    size: f32,
) {
    draw_sleeve(
        frame,
        icons,
        texture,
        name,
        size,
        Record::Gallery {
            width: size * RECORD_WIDTH_RATIO,
            reveal: 0.0,
        },
    );
}

#[derive(Clone, Copy)]
enum Record {
    Gallery { width: f32, reveal: f32 },
    Detail,
}

// Only the vinyl moves. The sleeve stays anchored to the leading edge.
fn draw_sleeve(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    name: &str,
    size: f32,
    record: Record,
) {
    let p = palette();
    let (width, reveal) = match record {
        Record::Gallery { width, reveal } => (width, reveal),
        Record::Detail => (size * playlist::DETAIL_RECORD_RATIO, 0.0),
    };
    // Let the inner groove pick up the accent as the vinyl slides out.
    // Leave the band between grooves clear for transport feedback.
    frame.stack().width(width).height(size).show(|frame| {
        let gallery = [
            (0.96, p.canvas),
            (0.88, p.surface_control),
            (0.84, p.canvas),
            (0.68, p.surface_control.lerp(p.canvas, reveal)),
            (0.64, p.canvas),
            (0.44, p.canvas.lerp(p.accent, 0.32 * reveal)),
            (0.40, p.canvas),
            (0.36, p.accent),
        ];
        let detail = [
            (0.96, p.canvas),
            (0.84, p.canvas.lerp(p.surface_control, 0.5)),
            (0.82, p.canvas),
        ];
        let rings: &[_] = match record {
            Record::Gallery { .. } => &gallery,
            Record::Detail => &detail,
        };
        for &(scale, color) in rings {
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
        sleeve_front(frame, icons, texture, name, size);
    });
}

fn sleeve_front(
    frame: &mut Frame,
    icons: &Icons,
    texture: Option<ArtworkTexture>,
    name: &str,
    size: f32,
) {
    let p = palette();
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
}

fn transport_icon(pause: bool) -> (Glyph, Key) {
    if pause {
        (Glyph::Pause, Key::Pause)
    } else {
        (Glyph::Play, Key::Play)
    }
}

struct RecordControl<'a> {
    glyph: Glyph,
    label: &'a str,
    playback: kit::PlaybackMark,
}

impl RecordControl<'_> {
    // Keep the hit target mounted for direct clicks and keyboard traversal,
    // even while its visual cue is hidden.
    fn show(&self, frame: &mut Frame, icons: &Icons, id: &str) -> bool {
        let p = palette();
        let (response, ()) = frame
            .row()
            .id_label(id, self.label)
            .width(control::MD)
            .height(control::MD)
            .corner_radii(radius::PILL)
            .items_center()
            .align(Align::Center)
            .show(|frame| {
                let action = frame.response();
                // The card reveals the vinyl. Only the control itself reveals
                // its action, including when reached by keyboard.
                let t = action.hover_t.max(action.active_t);
                let has_status = self.playback != kit::PlaybackMark::None;
                if has_status && t < 0.5 {
                    let ink = if self.playback == kit::PlaybackMark::Paused {
                        p.text_secondary
                    } else {
                        p.accent_ink
                    };
                    self.playback
                        .draw(frame, ink.lerp(ink.with_alpha(0), t * 2.0));
                } else if t > 0.0 {
                    let opacity = if has_status { t * 2.0 - 1.0 } else { t };
                    let ink = p.accent_ink.lerp(p.text, action.active_t);
                    kit::glyph(
                        frame,
                        icons.get(self.glyph),
                        icon_size::MD,
                        ink.with_alpha(0).lerp(ink, opacity),
                    );
                }
            });
        kit::track_tooltip(
            id,
            self.label,
            response.rect,
            response.hovered,
            response.clicked,
        );
        response.clicked
    }
}

/// Reserve a full hit target and room for the record to slide at compact widths.
fn card_cover_size(width: f32) -> f32 {
    let inner = width - collection::INSET * 2.0;
    (inner / RECORD_WIDTH_RATIO)
        .min(inner - control::MD - space::SM)
        .max(1.0)
}

fn playlist_card(
    frame: &mut Frame,
    icons: &Icons,
    id: &str,
    name: &str,
    texture: Option<ArtworkTexture>,
    width: f32,
    size: f32,
    transport: Option<RecordControl<'_>>,
) -> (Response, bool) {
    let mut toggle = false;
    let p = palette();
    let motion = frame.motion(id);
    let bg = p
        .surface_card
        .lerp(p.surface_control, motion.hover_t)
        .lerp(p.surface_selected, motion.active_t);
    let card = frame
        .column()
        .id_label(id, name)
        .width(width)
        .padding_xy(collection::INSET, collection::CARD_PAD_Y)
        .gap(space::SM)
        .cross(Align::Center)
        .bg(bg)
        .corner_radii(radius::LG)
        .show(|frame| {
            let inner = width - collection::INSET * 2.0;
            let card = frame.response();
            if let Some(transport) = transport {
                let play_id = format!("{id}-play");
                let direct = frame.motion(&play_id);
                let reveal = if transport.playback == kit::PlaybackMark::None {
                    card.hover_t.max(direct.hover_t).max(direct.active_t)
                } else {
                    1.0
                };
                let travel = if frame.reduced_motion() {
                    0.0
                } else {
                    space::SM * (1.0 - reveal)
                };
                frame.stack().width(inner).height(size).show(|frame| {
                    draw_sleeve(
                        frame,
                        icons,
                        texture,
                        name,
                        size,
                        Record::Gallery {
                            width: inner - travel,
                            reveal,
                        },
                    );
                    frame
                        .row()
                        .width(inner)
                        .height(size)
                        .padding(Insets {
                            left: size.midpoint(inner) - control::MD * 0.5,
                            ..Insets::ZERO
                        })
                        .items_center()
                        .show(|frame| {
                            toggle = transport.show(frame, icons, &play_id);
                        });
                });
            } else {
                draw_sleeve(
                    frame,
                    icons,
                    texture,
                    name,
                    size,
                    Record::Gallery {
                        width: inner - space::SM,
                        reveal: 0.0,
                    },
                );
            }
            frame
                .row()
                .width(width - collection::INSET * 2.0)
                .height(control::SM)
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
        .0;
    (card, toggle)
}

fn playlist_actions(
    frame: &mut Frame,
    icons: &Icons,
    language: Language,
    id: PlaylistId,
    anchor: Response,
) -> Option<Action> {
    use portico_app::ui::patterns::MenuItem;
    const MENU: &str = "playlist-actions-menu";
    if anchor.clicked {
        frame.place_toggle(MENU);
        kit::mark_animation_pending();
    }
    if !frame.place_is_open(MENU) {
        return None;
    }
    let items = [
        (Key::EditDescription, Glyph::Edit, Action::Description(id)),
        (Key::ChangeCover, Glyph::Image, Action::Cover(id)),
        (Key::DeletePlaylist, Glyph::Trash, Action::Delete(id)),
    ];
    let rows =
        items.map(|(key, glyph, _)| MenuItem::new(text(language, key)).icon(icons.get(glyph)));
    let index = compose::popup_menu(frame, MENU, anchor.rect, &rows, rows.len())?;
    Some(items[index].2)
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
    let spacious = header_width >= crate::ui_widgets::tokens::track_table::ALBUM_MIN_WIDTH;
    let cover = if spacious {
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
    let cover_gap = if spacious { space::XXXL } else { space::LG };
    let controls_width = header_width
        - collection::INSET
        - if show_cover {
            cover * playlist::DETAIL_RECORD_RATIO + cover_gap
        } else {
            0.0
        };
    let compact = controls_width < playlist::DETAIL_ACTIONS_MIN;
    let mut toggle = false;
    let mut shuffle = false;
    let mut add = false;
    let mut more = None;
    let description = app.selected_playlist_description();
    let info_height = if spacious {
        playlist::DETAIL_INFO_HEIGHT
    } else {
        playlist::DETAIL_INFO_COMPACT
    } + if description.is_empty() {
        0.0
    } else {
        control::XS
    };
    let header_height = if show_cover {
        cover.max(info_height)
    } else {
        info_height
    };
    let duration = app.selected_playlist_duration_ms();
    let mut meta = format!("{track_count} {}", text(language, Key::Tracks(track_count)));
    if duration > 0 {
        meta.push_str("  ·  ");
        meta.push_str(&format_duration(duration));
    }
    if current {
        meta.push_str("  ·  ");
        meta.push_str(text(language, Key::PlaylistInQueue));
    }
    frame
        .row()
        .width(header_width)
        .padding(Insets {
            left: collection::INSET,
            ..Insets::ZERO
        })
        .height(header_height)
        .gap(cover_gap)
        .items_center()
        .show(|frame| {
            if show_cover {
                draw_sleeve(
                    frame,
                    app_icons,
                    playlist_artwork.texture(playlist_id),
                    &playlist_name,
                    cover,
                    Record::Detail,
                );
            }
            frame
                .column()
                .flex(1.0)
                .gap(if spacious { space::SM } else { space::XS })
                .show(|frame| {
                    frame
                        .text(&playlist_name)
                        .size(if spacious {
                            playlist::DETAIL_TITLE
                        } else {
                            type_scale::DISPLAY
                        })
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
                    frame.spacer(if spacious { space::SM } else { space::XS });
                    frame
                        .row()
                        .gap(if compact { space::XS } else { space::SM })
                        .items_center()
                        .show(|frame| {
                            if track_count > 0 {
                                let (glyph, key) = transport_icon(pause);
                                let label =
                                    text(language, if current { key } else { Key::PlayAll });
                                toggle = if compact {
                                    kit::icon_button(
                                        frame,
                                        "playlist-play",
                                        label,
                                        app_icons.get(glyph),
                                        control::SM,
                                        icon_size::MD,
                                        Tone::Primary,
                                    )
                                } else {
                                    kit::button_with_min_width(
                                        frame,
                                        "playlist-play",
                                        label,
                                        Some(app_icons.get(glyph)),
                                        Tone::Primary,
                                        playlist::DETAIL_PLAY_WIDTH,
                                    )
                                }
                                .clicked;
                            }
                            let mut button = |id, glyph, key, active| {
                                kit::frameless_icon_button(
                                    frame,
                                    id,
                                    text(language, key),
                                    app_icons.get(glyph),
                                    control::SM,
                                    icon_size::LG,
                                    active,
                                )
                            };
                            if track_count > 1 {
                                shuffle = button(
                                    "playlist-shuffle",
                                    Glyph::Shuffle,
                                    Key::ShuffleAll,
                                    false,
                                )
                                .clicked;
                            }
                            if playing_track.is_some() {
                                add = if included {
                                    button(
                                        "playlist-included",
                                        Glyph::Check,
                                        Key::TrackInPlaylist,
                                        true,
                                    )
                                } else {
                                    button(
                                        "playlist-add-current",
                                        Glyph::Plus,
                                        Key::AddCurrentTrack,
                                        false,
                                    )
                                }
                                .clicked;
                            }
                            more = Some(button(
                                "playlist-more",
                                Glyph::More,
                                Key::PlaylistActions,
                                false,
                            ));
                        });
                });
        });
    if let Some(anchor) = more {
        *open = playlist_actions(frame, app_icons, language, playlist_id, anchor);
    }
    if shuffle {
        app.shuffle_selected_playlist();
    }
    if toggle {
        app.toggle_playlist(playlist_id);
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
    let table_height = (height - header_height - collection::TOOLBAR_GAP).max(control::XS);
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
            initial_scroll: 0.0,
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
    language: Language,
    scroll: &mut f32,
) {
    let grid_width = (width - CONTENT_PAD).max(1.0);
    let card_count = app.playlists().len();
    // Reserve space for a full row even when the collection has only one card.
    let (columns, slot) = kit::columns_for(grid_width, playlist::CARD_MIN, space::MD, usize::MAX);
    let card = slot.min(playlist::CARD_MAX);
    let size = card_cover_size(card);
    let playback = playback_mark(app);
    let row_height = size + collection::CARD_PAD_Y * 2.0 + space::SM + control::SM;
    let row_step = row_height + space::MD;
    let total_rows = card_count.div_ceil(columns);
    let offset = frame.scroll_offset("playlist-cover-gallery");
    let scroll_y = offset.map_or(*scroll, |(_, y)| y).clamp(
        0.0,
        (total_rows as f32 * row_step - space::MD + kit::COLLECTION_SCROLL_INSETS.bottom
            - viewport_height)
            .max(0.0),
    );
    let first_row = (scroll_y / row_step).floor() as usize;
    let visible_rows = (viewport_height.max(row_step) / row_step).ceil() as usize;
    let start_row = first_row.saturating_sub(1).min(total_rows);
    let end_row = (first_row + visible_rows + 1).min(total_rows);
    let visible = &app.playlists()[start_row * columns..(end_row * columns).min(card_count)];
    let playlist_artwork = galleries.playlist_covers(app, visible.iter().map(|list| list.id));
    let mut open_action = None;
    let mut play_action = None;

    frame
        .scroll_area("playlist-cover-gallery")
        .width(width)
        .height(viewport_height)
        .padding_insets(kit::COLLECTION_SCROLL_INSETS)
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
                                let transport =
                                    app.playlist_has_available_tracks(playlist.id).then(|| {
                                        let current = app.playlist_is_current(playlist.id);
                                        let (glyph, key) = transport_icon(
                                            current && app.playback_state.is_active(),
                                        );
                                        RecordControl {
                                            glyph,
                                            label: text(language, key),
                                            playback: playback.when(current),
                                        }
                                    });
                                let (response, toggle) = playlist_card(
                                    frame,
                                    app_icons,
                                    &id,
                                    &playlist.name,
                                    playlist_artwork.texture(playlist.id),
                                    card,
                                    size,
                                    transport,
                                );
                                if toggle {
                                    play_action = Some(playlist.id);
                                } else if response.clicked {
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
    remember_scroll(frame, "playlist-cover-gallery", scroll, offset.is_none());
    if let Some(id) = play_action {
        app.toggle_playlist(id);
    } else if let Some(playlist_id) = open_action {
        app.open_playlist(playlist_id);
    }
}

#[test]
fn record_target_stays_on_the_vinyl_and_accepts_keyboard_play() {
    use portico_app::ui::{Input, Ui, key};
    let mut ui = Ui::headless().unwrap();
    let icons = Icons::register(&mut ui);
    let viewport = (320., 320.);
    let mut idle = Input::new(viewport, 1. / 60.);
    idle.set_cursor(300., 300.);
    for (width, reduced) in [(playlist::CARD_MIN, false), (playlist::CARD_MAX, true)] {
        let size = card_cover_size(width);
        ui.set_reduced_motion(reduced);
        let mut render = |input: &Input, playback| {
            let mut result = None;
            ui.frame(input, |frame| {
                kit::begin_tooltip_frame();
                result = Some(playlist_card(
                    frame,
                    &icons,
                    "mix",
                    "Mix",
                    None,
                    width,
                    size,
                    Some(RecordControl {
                        glyph: Glyph::Play,
                        label: "Play",
                        playback,
                    }),
                ));
            });
            let snapshot = ui.snapshot().unwrap();
            ui.activate(&snapshot).unwrap();
            assert!(ui.stats().overflow.is_empty());
            let bounds = snapshot
                .accessibility_nodes()
                .into_iter()
                .find(|n| n.name.as_deref() == Some("Play"))
                .unwrap()
                .bounds;
            (result.unwrap(), bounds)
        };
        let (_, target) = render(&idle, kit::PlaybackMark::None);
        assert_eq!((target.w, target.h), (control::MD, control::MD));
        assert!(target.x >= collection::INSET + size);
        assert!(target.x + target.w <= width - collection::INSET);
        assert!((target.y + target.h * 0.5 - collection::CARD_PAD_Y - size * 0.5).abs() < 1.);
        let mut hover = Input::new(viewport, 1. / 60.);
        hover.set_cursor(size * 0.5, size * 0.5);
        for _ in 0..12 {
            assert_eq!(render(&hover, kit::PlaybackMark::None).1, target);
        }
        hover.set_cursor(target.x + target.w * 0.5, target.y + target.h * 0.5);
        assert_eq!(render(&hover, kit::PlaybackMark::Playing(250)).1, target);
        assert_eq!(render(&idle, kit::PlaybackMark::Paused).1, target);
        let mut tab = Input::new(viewport, 1. / 60.);
        tab.set_cursor(300., 300.).push_key(key::TAB, true, false);
        render(&tab, kit::PlaybackMark::None);
        render(&idle, kit::PlaybackMark::None);
        render(&tab, kit::PlaybackMark::None);
        render(&idle, kit::PlaybackMark::None);
        let mut enter = Input::new(viewport, 1. / 60.);
        enter
            .set_cursor(300., 300.)
            .push_key(key::RETURN, true, false);
        let ((open, toggle), bounds) = render(&enter, kit::PlaybackMark::None);
        assert_eq!(bounds, target);
        assert!(toggle && !open.clicked);
    }
    icons.unregister(&mut ui);
}
