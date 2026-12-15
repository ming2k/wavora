use super::shared::track_metadata;
use super::*;

pub(super) fn queue_layout(width: f32, sidebar_width: f32, show_sidebar: bool) -> QueueLayout {
    let main_width_with_detailed_queue = width
        - ROOT_PAD * 2.0
        - sidebar_width
        - if show_sidebar { GAP } else { 0.0 }
        - GAP
        - QUEUE_PANEL_WIDTH;
    if main_width_with_detailed_queue >= QUEUE_FULL_MIN_CONTENT_WIDTH {
        QueueLayout::Detailed
    } else {
        QueueLayout::ArtworkOnly
    }
}

pub(super) fn queue_panel_animation(layout: QueueLayout, progress: f32) -> QueuePanelAnimation {
    let progress = progress.clamp(0.0, 1.0);
    QueuePanelAnimation {
        reserved_width: layout.width() * progress,
        // Keep the fixed-width panel fully beyond the window edge at the
        // beginning of the transition, including the root's trailing inset.
        slide_offset: ROOT_PAD * (1.0 - progress),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn queue(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    height: f32,
    language: Language,
    artwork: &ArtworkGallery<TrackId>,
    layout: QueueLayout,
    animation: QueuePanelAnimation,
) {
    frame
        .row()
        .width(animation.reserved_width)
        .height(height)
        .gap(0.0)
        .cross(Align::Stretch)
        .show(|frame| {
            frame.spacer(animation.slide_offset);
            queue_panel(app, frame, app_icons, height, language, artwork, layout);
        });
}

pub(super) fn queue_panel(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    height: f32,
    language: Language,
    artwork: &ArtworkGallery<TrackId>,
    layout: QueueLayout,
) {
    let detailed = layout == QueueLayout::Detailed;
    let panel_pad = if detailed { 16.0 } else { 10.0 };
    frame
        .column()
        .width(layout.width())
        .gap(if detailed { 8.0 } else { 6.0 })
        .padding(panel_pad)
        .cross(Align::Stretch)
        .bg(Color::rgba(9, 12, 17, 188))
        .corner_radii(22.0)
        .show(|frame| {
            if detailed {
                frame.row().items_center().show(|frame| {
                    frame.heading(text(language, Key::UpNext), 2);
                    frame.flex(1.0);
                    frame.text(text(language, Key::Queue)).size(9.0).show();
                });
                frame.separator();
            }
            let header_height = if detailed { 70.0 } else { panel_pad * 2.0 };
            frame.size_next(0.0, (height - header_height).max(24.0));
            frame.scroll("queue-scroll", |frame| {
                if app.tracks().is_empty() && detailed {
                    frame
                        .text(text(language, Key::EmptyQueue))
                        .size(11.0)
                        .show();
                }
                let mut hovered_position = None;
                let mut clicked_position = None;
                let base_theme = frame.theme();
                let accent = active_theme_accent(app);
                let active_queue_pos = app.playback_queue_position();
                app.queue_items();
                let tracks = app.tracks();
                let queue_rows = app.derived_queue();
                for &(queue_position, index) in queue_rows {
                    let Some(track) = tracks.get(index) else {
                        continue;
                    };
                    let metadata = track_metadata(&track.artist, &track.album);
                    let texture = artwork.texture(track.id);
                    let active = active_queue_pos == Some(queue_position);
                    let show_details = app.queue_hover_details_visible(queue_position);
                    let response = queue_item(
                        base_theme,
                        accent,
                        frame,
                        app_icons,
                        QueueItem {
                            position: queue_position,
                            title: &track.title,
                            metadata: metadata.as_deref(),
                            artwork: texture,
                            active,
                        },
                        layout,
                        show_details,
                    );
                    if response.hovered {
                        hovered_position = Some(queue_position);
                    }
                    if response.clicked {
                        clicked_position = Some(queue_position);
                    }
                }
                app.update_queue_hover(hovered_position);
                if let Some(position) = clicked_position {
                    app.play_queue_position(position);
                }
            });
        });
}

#[allow(clippy::large_types_passed_by_value)]
pub(super) fn queue_item(
    base: Theme,
    accent: [u8; 3],
    frame: &mut Frame,
    app_icons: &Icons,
    item: QueueItem<'_>,
    layout: QueueLayout,
    show_details: bool,
) -> Response {
    let detailed = layout == QueueLayout::Detailed;
    let row_pad = if detailed { 8.0 } else { 6.0 };
    let row_gap = if detailed { 10.0 } else { 0.0 };
    let id = format!("queue-item-{}", item.position);
    let (response, ()) = with_theme(frame, base.with_border_width(0.0), |frame| {
        frame
            .row()
            .id_label(&id, item.title)
            .height(QUEUE_ITEM_HEIGHT)
            .gap(row_gap)
            .padding(row_pad)
            .items_center()
            .bg(if item.active {
                Color::rgba(accent[0], accent[1], accent[2], 18)
            } else {
                Color::TRANSPARENT
            })
            .corner_radii(12.0)
            .show(|frame| {
                queue_album_art(
                    frame,
                    app_icons,
                    item.artwork,
                    QUEUE_ARTWORK_SIZE,
                    show_details,
                );
                if !detailed {
                    return;
                }

                frame.column().flex(1.0).gap(5.0).show(|frame| {
                    let title_theme = base.with_fg(if item.active {
                        Color::rgba(accent[0], accent[1], accent[2], 255)
                    } else {
                        base.fg()
                    });
                    with_theme(frame, title_theme, |frame| {
                        frame
                            .text(item.title)
                            .size(base.font_size())
                            .ellipsis()
                            .show();
                    });
                    if let Some(metadata) = item.metadata {
                        let meta_theme = base
                            .with_fg(Color::rgba(174, 177, 184, 255))
                            .with_font_size(11.0);
                        with_theme(frame, meta_theme, |frame| {
                            frame.text(metadata).size(11.0).ellipsis().show();
                        });
                    }
                });
            })
    });
    if response.hovered && show_details {
        queue_item_hover_card(
            frame,
            item.position,
            response.rect,
            item.title,
            item.metadata,
        );
    }
    response
}

pub(super) fn queue_album_art(
    frame: &mut Frame,
    app_icons: &Icons,
    artwork: Option<*mut c_void>,
    size: f32,
    hovered: bool,
) {
    frame
        .row()
        .width(size)
        .height(size)
        .gap(-size)
        .cross(Align::Stretch)
        .show(|frame| {
            if let Some(artwork) = artwork {
                // SAFETY: ArtworkCache owns this texture through the complete frame.
                #[allow(unsafe_code)]
                unsafe {
                    frame.image(artwork.cast(), size, size);
                }
            } else {
                frame
                    .column()
                    .width(size)
                    .height(size)
                    .items_center()
                    .bg(Color::rgba(255, 255, 255, 12))
                    .corner_radii(8.0)
                    .show(|frame| {
                        frame.flex(1.0);
                        frame.spacer(0.0);
                        let icon = app_icons.get(Glyph::Waveform);
                        if icon != optics_ui::sys::optics_ui_icon_id::OPTICS_UI_ICON_NONE {
                            frame.icon(icon, (size * 0.38).max(16.0));
                        }
                        frame.flex(1.0);
                        frame.spacer(0.0);
                    });
            }
            frame
                .column()
                .width(size)
                .height(size)
                .items_center()
                .bg(if hovered {
                    Color::rgba(0, 0, 0, 112)
                } else {
                    Color::TRANSPARENT
                })
                .corner_radii(8.0)
                .show(|frame| {
                    if hovered {
                        frame.flex(1.0);
                        frame.spacer(0.0);
                        let icon = app_icons.get(Glyph::Play);
                        if icon != optics_ui::sys::optics_ui_icon_id::OPTICS_UI_ICON_NONE {
                            frame.icon(icon, 24.0);
                        }
                        frame.flex(1.0);
                        frame.spacer(0.0);
                    }
                });
        });
}

pub(super) fn queue_item_hover_card(
    frame: &mut Frame,
    queue_position: usize,
    anchor: Rect,
    title: &str,
    metadata: Option<&str>,
) {
    const CARD_WIDTH: f32 = 260.0;
    const CARD_GAP: f32 = 8.0;

    frame.place(
        &format!("queue-item-details-{queue_position}"),
        &PlaceOpts {
            band: Band::Notify,
            mode: PlaceMode::Exact,
            rect: Rect {
                x: (anchor.x - CARD_WIDTH - CARD_GAP).max(8.0),
                y: anchor.y,
                w: CARD_WIDTH,
                h: 0.0,
            },
            transient: false,
            layout: LayoutOpts {
                gap: 5.0,
                padding: Insets::all(10.0),
                cross: Align::Stretch,
                bg: Color::rgba(30, 32, 44, 255),
                border: Color::rgba(255, 255, 255, 18),
                border_width: 1.0,
                corner_radii: 12.0.into(),
                shadow: Shadow::new(0.0, 6.0, 18.0, 0.0, Color::rgba(0, 0, 0, 140)),
                min_width: CARD_WIDTH,
                ..LayoutOpts::default()
            },
            ..PlaceOpts::default()
        },
        |frame| {
            frame
                .text(title)
                .size(12.5)
                .wrap(true)
                .max_width(CARD_WIDTH - 20.0)
                .show();
            if let Some(metadata) = metadata {
                frame
                    .text(metadata)
                    .size(10.5)
                    .wrap(true)
                    .max_width(CARD_WIDTH - 20.0)
                    .show();
            }
        },
    );
}
