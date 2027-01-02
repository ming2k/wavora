use super::shared::track_metadata;
use super::*;
#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static LAST_QUEUE_ITEM_0_HOVERED: Cell<bool> = const { Cell::new(false) };
    static LAST_QUEUE_ITEM_0_RECT: Cell<Rect> = const { Cell::new(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }) };
}

#[cfg(test)]
pub(super) fn last_queue_item_0_hovered() -> bool {
    LAST_QUEUE_ITEM_0_HOVERED.with(Cell::get)
}

#[cfg(test)]
pub(super) fn last_queue_item_0_rect() -> Rect {
    LAST_QUEUE_ITEM_0_RECT.with(Cell::get)
}

pub(super) fn queue_layout(width: f32) -> QueueLayout {
    let main_width_with_detailed_queue = width - ROOT_PAD * 2.0 - GAP - QUEUE_PANEL_WIDTH;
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
    let p = palette();
    let detailed = layout == QueueLayout::Detailed;
    let panel_pad = if detailed {
        space::LG
    } else {
        QUEUE_COMPACT_PANEL_PAD
    };
    let mut tab = if detailed { app.queue_tab() } else { 0 };
    let show_history = detailed && tab == 1;
    let mut context = None;

    frame
        .column()
        .width(layout.width())
        .height(height)
        .gap(if detailed { space::SM } else { 0.0 })
        .cross(Align::Stretch)
        .bg(p.surface)
        .corner_radii(radius::XL)
        .show(|frame| {
            if detailed {
                let source_label = app.queue_source_label();
                frame
                    .column()
                    .gap(space::SM)
                    .padding(Insets {
                        top: panel_pad,
                        right: panel_pad,
                        bottom: 0.0,
                        left: panel_pad,
                    })
                    .cross(Align::Stretch)
                    .show(|frame| {
                        frame.row().gap(space::SM).items_center().show(|frame| {
                            frame
                                .text(text(language, Key::Queue))
                                .size(type_scale::TITLE)
                                .weight(700.0)
                                .color(p.text)
                                .show();
                            kit::fill(frame);
                            frame
                                .text(&source_label)
                                .size(type_scale::MICRO)
                                .color(p.text_secondary)
                                .ellipsis()
                                .show();
                        });
                        let seg_w = (layout.width() - panel_pad * 2.0).max(120.0);
                        if kit::segmented_with(
                            frame,
                            "##queue-tab",
                            &mut tab,
                            &[
                                text(language, Key::UpNext),
                                text(language, Key::QueueHistory),
                            ],
                            kit::SegmentedOpts {
                                width: Some(seg_w),
                                ..kit::SegmentedOpts::default()
                            },
                        ) {
                            app.set_queue_tab(tab);
                        }
                    });
            }
            let scroll_h = if detailed {
                (height - 90.0).max(control::XS)
            } else {
                height.max(control::XS)
            };
            let scroll_pad = Insets {
                top: if detailed { 0.0 } else { panel_pad },
                right: panel_pad,
                bottom: panel_pad,
                left: panel_pad,
            };
            frame
                .scroll_area("queue-scroll")
                .width(layout.width())
                .height(scroll_h)
                .padding_insets(scroll_pad)
                .show(|frame| {
                    frame
                        .column()
                        .gap(if detailed { 0.0 } else { space::XS })
                        .cross(Align::Stretch)
                        .show(|frame| {
                            let mut clicked_position = None;
                            let context_position = app.queue_context_position();
                            let playback = playback_mark(app);
                            let active_queue_pos = app.playback_queue_position();
                            app.queue_items();
                            let tracks = app.tracks();
                            let queue_rows = if show_history {
                                app.derived_queue_history()
                            } else {
                                app.derived_queue()
                            };
                            if queue_rows.is_empty() && detailed {
                                let empty_key = if show_history {
                                    Key::EmptyQueueHistory
                                } else {
                                    Key::EmptyQueue
                                };
                                frame
                                    .column()
                                    .padding_xy(space::XS, space::MD)
                                    .show(|frame| {
                                        frame
                                            .text(text(language, empty_key))
                                            .size(type_scale::CAPTION)
                                            .color(p.text_secondary)
                                            .show();
                                    });
                            }
                            for &(queue_position, index) in queue_rows {
                                let Some(track) = tracks.get(index) else {
                                    continue;
                                };
                                let metadata = track_metadata(&track.artist, &track.album);
                                let texture = artwork.texture(track.id);
                                let active =
                                    !show_history && active_queue_pos == Some(queue_position);
                                let response = queue_item(
                                    frame,
                                    app_icons,
                                    QueueItem {
                                        position: queue_position,
                                        title: &track.title,
                                        metadata: metadata.as_deref(),
                                        artwork: texture.as_ref(),
                                        playback: playback.when(active),
                                        context_target: context_position == Some(queue_position),
                                    },
                                    layout,
                                    show_history,
                                );
                                if response.right_clicked {
                                    context = Some((queue_position, response.rect));
                                }
                                if response.clicked {
                                    clicked_position = Some(queue_position);
                                }
                            }
                            if let Some(position) = clicked_position {
                                app.play_queue_position(position);
                            }
                        });
                });
        });
    if let Some((position, rect)) = context {
        app.open_queue_row_menu(position, (rect.x, rect.y, rect.w, rect.h));
    }
}

#[allow(clippy::large_types_passed_by_value)]
pub(super) fn queue_item(
    frame: &mut Frame,
    app_icons: &Icons,
    item: QueueItem<'_>,
    layout: QueueLayout,
    history: bool,
) -> Response {
    let p = palette();
    let detailed = layout == QueueLayout::Detailed;
    let row_pad = if detailed {
        space::SM
    } else {
        QUEUE_COMPACT_ROW_PAD
    };
    let row_gap = if detailed { space::MD } else { 0.0 };
    let row_height = if detailed {
        QUEUE_ITEM_HEIGHT
    } else {
        QUEUE_COMPACT_ITEM_SIZE
    };
    let id = if history {
        format!("queue-history-item-{}", item.position)
    } else {
        format!("queue-item-{}", item.position)
    };
    let motion = frame.motion(&id);
    let bg = p.media_fill(item.context_target, motion.hover_t, motion.active_t);
    let mut row = frame
        .row()
        .id_label(&id, item.title)
        .height(row_height)
        .gap(row_gap)
        .padding(row_pad)
        .items_center()
        .bg(bg)
        .corner_radii(radius::MD);
    if !detailed {
        row = row.width(QUEUE_COMPACT_ITEM_SIZE).align(Align::Center);
    }
    let (response, ()) = row.show(|frame| {
        kit::artwork_with_overlay(
            frame,
            app_icons,
            item.artwork,
            QUEUE_ARTWORK_SIZE,
            radius::SM,
            Glyph::Waveform,
            if item.playback == kit::PlaybackMark::None {
                kit::ArtworkOverlay::Action(Glyph::Play, icon_size::MD, motion.hover_t)
            } else {
                kit::ArtworkOverlay::Playback(item.playback.when(!detailed))
            },
        );
        if !detailed {
            return;
        }

        frame
            .column()
            .flex(1.0)
            .cross(Align::Stretch)
            .gap(space::XS)
            .show(|frame| {
                kit::media_title(
                    frame,
                    item.title,
                    None,
                    type_scale::BODY,
                    500.0,
                    item.playback,
                );
                if let Some(metadata) = item.metadata {
                    frame
                        .text(metadata)
                        .size(type_scale::MICRO)
                        .color(p.text_secondary)
                        .ellipsis()
                        .show();
                }
            });
    });
    #[cfg(test)]
    if !history && item.position == 0 {
        LAST_QUEUE_ITEM_0_HOVERED.set(response.hovered);
        LAST_QUEUE_ITEM_0_RECT.set(response.rect);
    }
    if !detailed {
        kit::track_tooltip(
            &id,
            item.title,
            response.rect,
            response.hovered,
            response.clicked,
        );
    }
    response
}
