//! Track info popover: centered track header, mode switcher, balanced audio
//! details, and inspectable lyrics view (source origin, format/sync precision,
//! sidecar location, and virtualized text).

use super::super::kit::{self, Tone};
use super::super::lyrics::wrapped_height;
use super::super::shared::track_metadata;
use super::super::*;
use super::{TRACK_INFO_OVERLAY_ID, player_popover_layout};
use crate::ui_widgets::tokens::track_info as tok;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use wavora_app::TrackInfoTab;
use wavora_domain::{LyricCue, LyricTiming, LyricsDocument, LyricsTiming};
use wavora_media::{LyricsFormat, LyricsLoadError, LyricsOrigin, StreamFormat, file_uri_to_path};

/// Optical right inset for `control::XS` (24 px) icon buttons carrying an
/// `icon_size::XS` (12 px) glyph so the glyph's trailing edge aligns flush
/// with `space::MD` (12 px) right-aligned values.
const ICON_OPTICAL_RIGHT_PAD: f32 = space::MD - (control::XS - icon_size::XS) * 0.5;
const CUE_ROW_GAP: f32 = space::SM;
const PLAIN_LINE_GAP: f32 = space::XS;
const PLAIN_PARAGRAPH_GAP: f32 = space::SM;

#[derive(Clone, Copy)]
pub(super) enum LyricsBody<'a> {
    Timed {
        document: &'a LyricsDocument,
        timings: &'a [LyricTiming],
    },
    Plain(&'a str),
}

#[derive(Clone, Copy)]
pub(super) enum TrackInfoLyricsState<'a> {
    Loaded(TrackInfoLyrics<'a>),
    Failed(&'a LyricsLoadError),
    Empty,
}

impl<'a> TrackInfoLyricsState<'a> {
    pub(super) fn from_app(app: &'a App) -> Self {
        if let Some(lyrics) = TrackInfoLyrics::from_app(app) {
            Self::Loaded(lyrics)
        } else if let Some(error) = app.lyrics_error() {
            Self::Failed(error)
        } else {
            Self::Empty
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TrackInfoLyrics<'a> {
    pub(super) generation: u64,
    pub(super) body: LyricsBody<'a>,
    pub(super) origin: Option<&'a LyricsOrigin>,
    pub(super) format: Option<LyricsFormat>,
    pub(super) timing: LyricsTiming,
}

impl<'a> TrackInfoLyrics<'a> {
    pub(super) fn from_app(app: &'a App) -> Option<Self> {
        let (generation, timings) = app.lyric_timings()?;
        let body = if let Some(document) = app.lyrics().filter(|doc| !doc.cues.is_empty()) {
            LyricsBody::Timed { document, timings }
        } else {
            LyricsBody::Plain(app.plain_lyrics()?)
        };
        Some(Self {
            generation,
            body,
            origin: app.lyrics_origin(),
            format: app.lyrics_format(),
            timing: app.lyrics_timing()?,
        })
    }

    fn line_count(self) -> usize {
        match self.body {
            LyricsBody::Timed { document, .. } => document.cues.len(),
            LyricsBody::Plain(plain) => {
                plain.lines().filter(|line| !line.trim().is_empty()).count()
            }
        }
    }

    fn copy_text(self) -> Option<String> {
        match self.body {
            LyricsBody::Plain(plain) => (!plain.trim().is_empty()).then(|| plain.to_owned()),
            LyricsBody::Timed { document, .. } => {
                let mut output = String::new();
                for cue in &document.cues {
                    let Some(line) = cue_primary_text(cue) else {
                        continue;
                    };
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(line);
                }
                (!output.is_empty()).then_some(output)
            }
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TrackInfoAction {
    pub(super) next_tab: Option<TrackInfoTab>,
    pub(super) copied_toast: Option<Key>,
    pub(super) reload_lyrics: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct PreviewLayoutKey {
    generation: u64,
    context: usize,
    width_bits: u32,
    family: portico_app::ui::FontFamily,
    interface_percent: u16,
    display_scale_bits: u32,
    is_plain: bool,
}

struct PreviewLayout {
    key: PreviewLayoutKey,
    tops: Vec<f32>,
    heights: Vec<f32>,
    lines: Vec<Range<usize>>,
    total: f32,
}

thread_local! {
    static PREVIEW_LAYOUT: RefCell<Option<Rc<PreviewLayout>>> = const { RefCell::new(None) };
}

impl PreviewLayout {
    fn cached(
        key: PreviewLayoutKey,
        measure: impl FnOnce() -> (Vec<f32>, Vec<Range<usize>>),
    ) -> Rc<Self> {
        PREVIEW_LAYOUT.with_borrow_mut(|slot| {
            if let Some(layout) = slot
                && layout.key == key
            {
                return Rc::clone(layout);
            }
            let (heights, lines) = measure();
            let mut tops = Vec::with_capacity(heights.len());
            let mut total = 0.0;
            for &height in &heights {
                tops.push(total);
                total += height;
            }
            let layout = Rc::new(Self {
                key,
                tops,
                heights,
                lines,
                total,
            });
            *slot = Some(Rc::clone(&layout));
            layout
        })
    }

    fn visible(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.tops.partition_point(|&y| y <= top).saturating_sub(1);
        let end = self.tops.partition_point(|&y| y < bottom);
        start..end
    }
}

fn audio_detail_rows(
    sample_rate: u32,
    bits: Option<u32>,
    channels: u16,
    average_kbps: Option<u64>,
) -> impl Iterator<Item = (Key, String)> {
    [
        (
            Key::SampleRate,
            (sample_rate > 0).then(|| format!("{} kHz", f64::from(sample_rate) / 1000.0)),
        ),
        (
            Key::BitDepth,
            bits.filter(|&n| n > 0).map(|n| format!("{n} bit")),
        ),
        (Key::Channels, (channels > 0).then(|| channels.to_string())),
        (
            Key::AverageBitrate,
            average_kbps
                .filter(|&n| n > 0)
                .map(|n| format!("≈{n} kbps")),
        ),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value?)))
}

fn lyrics_source_label(origin: &LyricsOrigin, language: Language) -> String {
    match origin {
        LyricsOrigin::Sidecar(_) => text(language, Key::LyricsSourceExternal).to_owned(),
        LyricsOrigin::Embedded { field, .. } => {
            let base = text(language, Key::LyricsSourceEmbedded);
            let field = field.trim();
            if field.is_empty() {
                base.to_owned()
            } else {
                format!("{base} ({field})")
            }
        }
    }
}

fn lyrics_format_label(
    format: Option<LyricsFormat>,
    timing: LyricsTiming,
    language: Language,
) -> Option<&'static str> {
    match format {
        Some(LyricsFormat::Plain) => Some(text(language, Key::LyricsFormatPlain)),
        Some(LyricsFormat::Lrc) => Some("LRC"),
        Some(LyricsFormat::EnhancedLrc) => Some(text(language, Key::LyricsFormatEnhancedLrc)),
        Some(LyricsFormat::Sylt) => Some("ID3 SYLT"),
        Some(LyricsFormat::Ttml) => Some("TTML"),
        None => (timing == LyricsTiming::Unsynced).then(|| text(language, Key::LyricsFormatPlain)),
    }
}

fn lyrics_timing_label(
    format: Option<LyricsFormat>,
    timing: LyricsTiming,
    language: Language,
) -> Option<&'static str> {
    if format == Some(LyricsFormat::Plain) {
        return None;
    }
    match timing {
        LyricsTiming::Segment => Some(text(language, Key::LyricsTimingWord)),
        LyricsTiming::Line => Some(text(language, Key::LyricsTimingLine)),
        LyricsTiming::Unsynced => None,
    }
}

fn format_lyric_timestamp(ms: u64) -> String {
    let seconds = ms / 1_000;
    let minutes = seconds / 60;
    let secs = seconds % 60;
    if minutes >= 60 {
        format!("{}:{:02}:{secs:02}", minutes / 60, minutes % 60)
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

fn cue_primary_text(cue: &LyricCue) -> Option<&str> {
    cue.original_text()
        .map(|text| text.text.trim())
        .filter(|text| !text.is_empty())
        .or_else(|| {
            cue.texts
                .iter()
                .map(|text| text.text.trim())
                .find(|text| !text.is_empty())
        })
}

fn cue_secondary_texts(cue: &LyricCue) -> impl Iterator<Item = &str> {
    let primary = cue_primary_text(cue);
    let has_original = cue
        .original_text()
        .is_some_and(|text| !text.text.trim().is_empty());
    cue.texts.iter().filter_map(move |text| {
        let trimmed = text.text.trim();
        let include = !trimmed.is_empty()
            && if has_original {
                text.kind != "original"
            } else {
                Some(trimmed) != primary
            };
        include.then_some(trimmed)
    })
}

pub(super) fn track_info_popover(
    frame: &mut Frame,
    app_icons: &Icons,
    track: &Track,
    source: Option<StreamFormat>,
    lyrics: TrackInfoLyricsState<'_>,
    active_tab: TrackInfoTab,
    interface_percent: u16,
    display_size: (f32, f32),
    artwork: Option<&ArtworkTexture>,
    language: Language,
) -> TrackInfoAction {
    let p = palette();
    let card_width = if display_size.0 > 0.0 {
        (display_size.0 - space::XXL * 2.0).clamp(tok::MIN_WIDTH, tok::DEFAULT_WIDTH)
    } else {
        tok::DEFAULT_WIDTH
    };
    let scroll_height = if display_size.1 > 0.0 {
        (display_size.1 - tok::PREVIEW_CHROME_RESERVE)
            .clamp(tok::PREVIEW_SCROLL_MIN, tok::PREVIEW_SCROLL_MAX)
    } else {
        tok::PREVIEW_SCROLL_DEFAULT
    };
    let subtitle = track_metadata(&track.artist, &track.album);

    let mut tab_index = active_tab.as_index();
    let mut action = TrackInfoAction::default();
    let mut clipboard_copy: Option<String> = None;

    frame.place(
        TRACK_INFO_OVERLAY_ID,
        &PlaceOpts {
            band: Band::Popup,
            mode: PlaceMode::Centered,
            transient: true,
            interactive: true,
            layout: player_popover_layout(&p, card_width, space::LG, space::MD, Align::Stretch),
            ..PlaceOpts::default()
        },
        |frame| {
            let inner_width = card_width - space::LG * 2.0;

            // Centered header: artwork + title + "Artist · Album" so identity
            // metadata stays optically centered and never repeats in Details.
            frame
                .column()
                .width(inner_width)
                .gap(space::SM)
                .cross(Align::Center)
                .show(|frame| {
                    kit::artwork(
                        frame,
                        app_icons,
                        artwork,
                        tok::ARTWORK,
                        radius::MD,
                        Glyph::Music,
                    );
                    frame
                        .column()
                        .width(inner_width)
                        .gap(space::XXS)
                        .cross(Align::Center)
                        .show(|frame| {
                            frame
                                .text(&track.title)
                                .max_width(inner_width)
                                .size(type_scale::HEADLINE)
                                .weight(650.0)
                                .color(p.text)
                                .align(Align::Center)
                                .ellipsis()
                                .show();
                            if let Some(sub) = subtitle.as_deref() {
                                frame
                                    .text(sub)
                                    .max_width(inner_width)
                                    .size(type_scale::CAPTION)
                                    .color(p.text_secondary)
                                    .align(Align::Center)
                                    .ellipsis()
                                    .show();
                            }
                        });
                });

            if kit::segmented_with(
                frame,
                "##track-info-tab",
                &mut tab_index,
                &[
                    text(language, Key::TrackDetails),
                    text(language, Key::Lyrics),
                ],
                kit::SegmentedOpts {
                    width: Some(inner_width),
                    ..kit::SegmentedOpts::default()
                },
            ) {
                action.next_tab = Some(TrackInfoTab::from_index(tab_index));
            }

            match TrackInfoTab::from_index(tab_index) {
                TrackInfoTab::Details => render_details_tab(
                    frame,
                    app_icons,
                    track,
                    source,
                    inner_width,
                    language,
                    &mut clipboard_copy,
                    &mut action,
                ),
                TrackInfoTab::Lyrics => render_lyrics_tab(
                    frame,
                    app_icons,
                    lyrics,
                    inner_width,
                    scroll_height,
                    interface_percent,
                    language,
                    &mut clipboard_copy,
                    &mut action,
                ),
            }
        },
    );

    if let Some(value) = clipboard_copy {
        frame.copy(&value);
    }
    action
}

fn meta_well(frame: &mut Frame, width: f32, body: impl FnOnce(&mut Frame)) {
    let p = palette();
    frame
        .column()
        .width(width)
        .padding_xy(0.0, space::SM)
        .gap(space::XXS)
        .bg(p.surface)
        .corner_radii(radius::MD)
        .show(body);
}

fn render_split_row(frame: &mut Frame, well_width: f32, label: &str, value: &str) {
    let p = palette();
    let row_width = (well_width - space::MD * 2.0).max(1.0);
    let label_width = frame
        .measure_text(label, type_scale::CAPTION)
        .width
        .ceil()
        .min(row_width * 0.45);
    let max_value_width = (row_width - label_width - space::MD).max(1.0);
    frame
        .row()
        .width(well_width)
        .height(control::XS)
        .padding_xy(space::MD, 0.0)
        .gap(space::MD)
        .items_center()
        .show(|frame| {
            frame
                .text(label)
                .size(type_scale::CAPTION)
                .color(p.text_tertiary)
                .show();
            kit::fill(frame);
            frame
                .text(value)
                .max_width(max_value_width)
                .size(type_scale::CAPTION)
                .weight(500.0)
                .color(p.text)
                .ellipsis()
                .show();
        });
}

fn render_location_row(
    frame: &mut Frame,
    app_icons: &Icons,
    button_id: &str,
    well_width: f32,
    location: &str,
    language: Language,
) -> bool {
    let p = palette();
    let label = text(language, Key::Location);
    let inner_width = (well_width - space::MD - ICON_OPTICAL_RIGHT_PAD).max(1.0);
    let label_width = frame
        .measure_text(label, type_scale::CAPTION)
        .width
        .ceil()
        .min(inner_width * 0.35);
    let gap_after_label = space::MD;
    let gap_before_copy = space::XS;
    let path_max_width =
        (inner_width - label_width - gap_after_label - gap_before_copy - control::XS).max(1.0);
    let path_width = frame
        .measure_text(location, type_scale::MICRO)
        .width
        .ceil()
        .min(path_max_width);
    let mut copy_clicked = false;

    frame
        .row()
        .width(well_width)
        .height(control::XS)
        .padding(Insets {
            right: ICON_OPTICAL_RIGHT_PAD,
            left: space::MD,
            ..Insets::ZERO
        })
        .items_center()
        .show(|frame| {
            frame
                .text(label)
                .size(type_scale::CAPTION)
                .color(p.text_tertiary)
                .show();
            frame.spacer(gap_after_label);
            kit::fill(frame);
            frame
                .text(location)
                .width(path_width)
                .max_width(path_max_width)
                .size(type_scale::MICRO)
                .color(p.text_secondary)
                .ellipsis()
                .show();
            frame.spacer(gap_before_copy);
            if kit::icon_button(
                frame,
                button_id,
                text(language, Key::CopyPath),
                app_icons.get(Glyph::Copy),
                control::XS,
                icon_size::XS,
                Tone::Ghost,
            )
            .clicked
            {
                copy_clicked = true;
            }
        });
    copy_clicked
}

fn render_details_tab(
    frame: &mut Frame,
    app_icons: &Icons,
    track: &Track,
    source: Option<StreamFormat>,
    inner_width: f32,
    language: Language,
    clipboard_copy: &mut Option<String>,
    action: &mut TrackInfoAction,
) {
    let codec = source.map_or_else(
        || track.codec.trim().to_ascii_uppercase(),
        |src| src.codec.to_owned(),
    );
    let location = file_uri_to_path(&track.uri)
        .map_or_else(|| track.uri.clone(), |path| path.display().to_string());

    meta_well(frame, inner_width, |frame| {
        render_split_row(
            frame,
            inner_width,
            text(language, Key::Duration),
            &format_duration(track.duration_ms),
        );
        if !codec.is_empty() {
            render_split_row(frame, inner_width, text(language, Key::Format), &codec);
        }
        if let Some(src) = source {
            for (key, value) in
                audio_detail_rows(src.sample_rate, src.bits, src.channels, src.average_kbps)
            {
                render_split_row(frame, inner_width, text(language, key), &value);
            }
        }
        if render_location_row(
            frame,
            app_icons,
            "##track-info-copy-path",
            inner_width,
            &location,
            language,
        ) {
            *clipboard_copy = Some(location);
            action.copied_toast = Some(Key::PathCopied);
        }
    });
}

fn render_lyrics_tab(
    frame: &mut Frame,
    app_icons: &Icons,
    lyrics: TrackInfoLyricsState<'_>,
    inner_width: f32,
    scroll_height: f32,
    interface_percent: u16,
    language: Language,
    clipboard_copy: &mut Option<String>,
    action: &mut TrackInfoAction,
) {
    let p = palette();
    let lyrics = match lyrics {
        TrackInfoLyricsState::Loaded(lyrics) => lyrics,
        TrackInfoLyricsState::Failed(error) => {
            let sidecar_path = match error.primary().and_then(|failure| failure.origin.as_ref()) {
                Some(LyricsOrigin::Sidecar(path)) => Some(path.display().to_string()),
                _ => None,
            };
            let detail = App::format_lyrics_error_detail(language, error);
            let hint_width = (inner_width - space::XL * 2.0).max(80.0);
            frame
                .column()
                .width(inner_width)
                .gap(space::SM)
                .show(|frame| {
                    if let Some(path) = sidecar_path {
                        meta_well(frame, inner_width, |frame| {
                            if render_location_row(
                                frame,
                                app_icons,
                                "##track-info-copy-lyrics-error-path",
                                inner_width,
                                &path,
                                language,
                            ) {
                                *clipboard_copy = Some(path);
                                action.copied_toast = Some(Key::PathCopied);
                            }
                        });
                    }
                    frame
                        .column()
                        .width(inner_width)
                        .padding_xy(space::XL, space::XXL)
                        .gap(space::SM)
                        .cross(Align::Center)
                        .bg(p.surface)
                        .corner_radii(radius::MD)
                        .show(|frame| {
                            kit::glyph(frame, app_icons.get(Glyph::Alert), icon_size::XL, p.danger);
                            frame
                                .text(text(language, Key::LyricsLoadFailed))
                                .size(type_scale::LABEL)
                                .weight(600.0)
                                .color(p.text)
                                .show();
                            frame
                                .text(&detail)
                                .size(type_scale::CAPTION)
                                .color(p.text_secondary)
                                .wrap(true)
                                .max_width(hint_width)
                                .align(Align::Center)
                                .show();
                            frame.spacer(space::XS);
                            if kit::button_xs(
                                frame,
                                "##track-info-reload-lyrics-error",
                                text(language, Key::ReloadLyrics),
                                Some(app_icons.get(Glyph::Refresh)),
                                Tone::Filled,
                            )
                            .clicked
                            {
                                action.reload_lyrics = true;
                            }
                        });
                });
            return;
        }
        TrackInfoLyricsState::Empty => {
            let hint_width = (inner_width - space::XL * 2.0).max(80.0);
            frame
                .column()
                .width(inner_width)
                .padding_xy(space::XL, space::XXL)
                .gap(space::SM)
                .cross(Align::Center)
                .bg(p.surface)
                .corner_radii(radius::MD)
                .show(|frame| {
                    kit::glyph(
                        frame,
                        app_icons.get(Glyph::Lyrics),
                        icon_size::XL,
                        p.text_tertiary,
                    );
                    frame
                        .text(text(language, Key::NoLyricsTitle))
                        .size(type_scale::LABEL)
                        .weight(600.0)
                        .color(p.text_secondary)
                        .show();
                    frame
                        .text(text(language, Key::NoLyricsHint))
                        .size(type_scale::CAPTION)
                        .color(p.text_tertiary)
                        .wrap(true)
                        .max_width(hint_width)
                        .align(Align::Center)
                        .show();
                    frame.spacer(space::XS);
                    if kit::button_xs(
                        frame,
                        "##track-info-reload-lyrics-empty",
                        text(language, Key::ReloadLyrics),
                        Some(app_icons.get(Glyph::Refresh)),
                        Tone::Filled,
                    )
                    .clicked
                    {
                        action.reload_lyrics = true;
                    }
                });
            return;
        }
    };

    let source_label = lyrics
        .origin
        .map(|origin| lyrics_source_label(origin, language));
    let format_label = lyrics_format_label(lyrics.format, lyrics.timing, language);
    let timing_label = lyrics_timing_label(lyrics.format, lyrics.timing, language);
    let sidecar_path = match lyrics.origin {
        Some(LyricsOrigin::Sidecar(path)) => Some(path.display().to_string()),
        _ => None,
    };

    frame
        .column()
        .width(inner_width)
        .gap(space::SM)
        .show(|frame| {
            if source_label.is_some()
                || format_label.is_some()
                || timing_label.is_some()
                || sidecar_path.is_some()
            {
                meta_well(frame, inner_width, |frame| {
                    if let Some(ref source_text) = source_label {
                        render_split_row(
                            frame,
                            inner_width,
                            text(language, Key::LyricsSource),
                            source_text,
                        );
                    }
                    if let Some(format_text) = format_label {
                        render_split_row(
                            frame,
                            inner_width,
                            text(language, Key::Format),
                            format_text,
                        );
                    }
                    if let Some(timing_text) = timing_label {
                        render_split_row(
                            frame,
                            inner_width,
                            text(language, Key::LyricsTiming),
                            timing_text,
                        );
                    }
                    if let Some(path) = sidecar_path
                        && render_location_row(
                            frame,
                            app_icons,
                            "##track-info-copy-lyrics-path",
                            inner_width,
                            &path,
                            language,
                        )
                    {
                        *clipboard_copy = Some(path);
                        action.copied_toast = Some(Key::PathCopied);
                    }
                });
            }

            let line_count = lyrics.line_count();
            let count_label = format!(
                "{line_count} {}",
                text(language, Key::LyricsLines(line_count))
            );
            let scroll_id = format!("##track-info-lyrics-scroll-{}", lyrics.generation);

            frame
                .column()
                .width(inner_width)
                .gap(0.0)
                .bg(p.surface)
                .corner_radii(radius::MD)
                .show(|frame| {
                    frame
                        .row()
                        .width(inner_width)
                        .padding(Insets {
                            top: space::XS,
                            right: ICON_OPTICAL_RIGHT_PAD,
                            bottom: space::XXS,
                            left: space::MD,
                        })
                        .gap(space::XXS)
                        .items_center()
                        .show(|frame| {
                            kit::text(frame, &count_label, type_scale::MICRO, p.text_tertiary);
                            kit::fill(frame);
                            if kit::icon_button(
                                frame,
                                "##track-info-reload-lyrics",
                                text(language, Key::ReloadLyrics),
                                app_icons.get(Glyph::Refresh),
                                control::XS,
                                icon_size::XS,
                                Tone::Ghost,
                            )
                            .clicked
                            {
                                action.reload_lyrics = true;
                            }
                            if kit::icon_button(
                                frame,
                                "##track-info-copy-lyrics",
                                text(language, Key::CopyLyrics),
                                app_icons.get(Glyph::Copy),
                                control::XS,
                                icon_size::XS,
                                Tone::Ghost,
                            )
                            .clicked
                                && let Some(text_value) = lyrics.copy_text()
                            {
                                *clipboard_copy = Some(text_value);
                                action.copied_toast = Some(Key::LyricsCopied);
                            }
                        });

                    render_lyrics_preview(
                        frame,
                        &scroll_id,
                        lyrics.body,
                        lyrics.generation,
                        inner_width,
                        scroll_height,
                        interface_percent,
                    );
                });
        });
}

fn render_lyrics_preview(
    frame: &mut Frame,
    scroll_id: &str,
    body: LyricsBody<'_>,
    generation: u64,
    well_width: f32,
    scroll_height: f32,
    interface_percent: u16,
) {
    let scroll_pad = Insets {
        top: space::XS,
        right: crate::ui_widgets::SCROLLBAR_RESERVE,
        bottom: space::MD,
        left: space::MD,
    };
    let content_width = (well_width - scroll_pad.left - scroll_pad.right).max(120.0);
    let interface_family = frame.text_family();
    let lyrics_family = super::super::fonts::roles().lyrics;
    let context = frame.as_raw() as usize;
    let display_scale_bits = frame.scale().to_bits();

    match body {
        LyricsBody::Timed { document, timings } => {
            let max_stamp = document
                .cues
                .len()
                .checked_sub(1)
                .and_then(|last| {
                    timings
                        .get(last)
                        .map(|t| t.start_ms)
                        .or_else(|| document.effective_cue_start_ms(last))
                })
                .map_or_else(|| "00:00".to_owned(), format_lyric_timestamp);
            let time_col_w = frame
                .measure_text(&max_stamp, type_scale::MICRO)
                .width
                .ceil()
                .max(34.0);
            let text_col_w = (content_width - time_col_w - space::SM).max(80.0);
            let p = palette();

            render_virtual_preview(
                frame,
                scroll_id,
                well_width,
                content_width,
                scroll_pad,
                scroll_height,
                PreviewLayoutKey {
                    generation,
                    context,
                    width_bits: text_col_w.to_bits(),
                    family: lyrics_family,
                    interface_percent,
                    display_scale_bits,
                    is_plain: false,
                },
                lyrics_family,
                interface_family,
                |frame| {
                    let primary_h = wrapped_height(frame, type_scale::LABEL, 1.0, text_col_w);
                    let secondary_h = wrapped_height(frame, type_scale::CAPTION, 1.0, text_col_w);
                    let min_line_h = primary_h("Ag");
                    let heights = document
                        .cues
                        .iter()
                        .map(|cue| {
                            let mut h = 0.0_f32;
                            let mut lines = 0usize;
                            if let Some(primary) = cue_primary_text(cue) {
                                h += primary_h(primary);
                                lines += 1;
                            }
                            for variant in cue_secondary_texts(cue) {
                                if lines > 0 {
                                    h += space::XXS;
                                }
                                h += secondary_h(variant);
                                lines += 1;
                            }
                            h.max(min_line_h) + CUE_ROW_GAP
                        })
                        .collect();
                    (heights, Vec::new())
                },
                |_, _| true,
                |frame, _, i| {
                    let cue = &document.cues[i];
                    let start_ms = timings
                        .get(i)
                        .map(|t| t.start_ms)
                        .or_else(|| document.effective_cue_start_ms(i))
                        .unwrap_or(cue.start_ms);
                    let stamp = format_lyric_timestamp(start_ms);
                    let is_background = document
                        .tracks
                        .iter()
                        .find(|tr| tr.id == cue.track_id)
                        .is_some_and(|tr| tr.role == "background");
                    let primary_color = if is_background {
                        p.text_secondary
                    } else {
                        p.text
                    };
                    frame
                        .row()
                        .width(content_width)
                        .gap(space::SM)
                        .cross(Align::Start)
                        .show(|frame| {
                            frame
                                .row()
                                .width(time_col_w)
                                .padding(Insets {
                                    top: space::XXS,
                                    ..Insets::ZERO
                                })
                                .show(|frame| {
                                    frame
                                        .text(&stamp)
                                        .family(interface_family)
                                        .size(type_scale::MICRO)
                                        .color(p.text_tertiary)
                                        .show();
                                });
                            frame
                                .column()
                                .width(text_col_w)
                                .gap(space::XXS)
                                .padding(Insets {
                                    bottom: CUE_ROW_GAP,
                                    ..Insets::ZERO
                                })
                                .cross(Align::Start)
                                .show(|frame| {
                                    if let Some(text_value) = cue_primary_text(cue) {
                                        frame
                                            .text(text_value)
                                            .family(lyrics_family)
                                            .size(type_scale::LABEL)
                                            .color(primary_color)
                                            .wrap(true)
                                            .max_width(text_col_w)
                                            .show();
                                    }
                                    for variant in cue_secondary_texts(cue) {
                                        frame
                                            .text(variant)
                                            .family(lyrics_family)
                                            .size(type_scale::CAPTION)
                                            .color(p.text_secondary)
                                            .wrap(true)
                                            .max_width(text_col_w)
                                            .show();
                                    }
                                });
                        });
                },
            );
        }
        LyricsBody::Plain(plain) => {
            let p = palette();
            render_virtual_preview(
                frame,
                scroll_id,
                well_width,
                content_width,
                scroll_pad,
                scroll_height,
                PreviewLayoutKey {
                    generation,
                    context,
                    width_bits: content_width.to_bits(),
                    family: lyrics_family,
                    interface_percent,
                    display_scale_bits,
                    is_plain: true,
                },
                lyrics_family,
                interface_family,
                |frame| {
                    let measure = wrapped_height(frame, type_scale::LABEL, 1.0, content_width);
                    let mut start = 0;
                    let mut ranges = Vec::new();
                    let heights = plain
                        .split('\n')
                        .map(|line| {
                            let end = start + line.len();
                            ranges.push(start..end);
                            start = end + 1;
                            if line.trim().is_empty() {
                                PLAIN_PARAGRAPH_GAP
                            } else {
                                measure(line.trim()) + PLAIN_LINE_GAP
                            }
                        })
                        .collect();
                    (heights, ranges)
                },
                |layout, i| !plain[layout.lines[i].clone()].trim().is_empty(),
                |frame, layout, i| {
                    let line = plain[layout.lines[i].clone()].trim();
                    frame
                        .column()
                        .width(content_width)
                        .padding(Insets {
                            bottom: PLAIN_LINE_GAP,
                            ..Insets::ZERO
                        })
                        .cross(Align::Start)
                        .show(|frame| {
                            frame
                                .text(line)
                                .family(lyrics_family)
                                .size(type_scale::LABEL)
                                .color(p.text)
                                .wrap(true)
                                .max_width(content_width)
                                .show();
                        });
                },
            );
        }
    }
}

/// Shared virtualized scroll viewport for timed and plain lyrics previews,
/// scoping the lyrics font family across both measurement and painting.
fn render_virtual_preview(
    frame: &mut Frame,
    scroll_id: &str,
    well_width: f32,
    content_width: f32,
    scroll_pad: Insets,
    max_scroll_height: f32,
    key: PreviewLayoutKey,
    lyrics_family: portico_app::ui::FontFamily,
    interface_family: portico_app::ui::FontFamily,
    measure: impl FnOnce(&Frame) -> (Vec<f32>, Vec<Range<usize>>),
    has_row: impl Fn(&PreviewLayout, usize) -> bool,
    mut render_row: impl FnMut(&mut Frame, &PreviewLayout, usize),
) {
    frame.set_text_family(lyrics_family);
    let layout = PreviewLayout::cached(key, || measure(frame));
    let viewport_height = (layout.total + scroll_pad.top + scroll_pad.bottom)
        .ceil()
        .clamp(tok::PREVIEW_MIN_HEIGHT, max_scroll_height);
    let scroll_y = frame.scroll_offset(scroll_id).map_or(0.0, |(_, y)| y);

    frame
        .scroll_area(scroll_id)
        .width(well_width)
        .height(viewport_height)
        .padding_insets(scroll_pad)
        .show(|frame| {
            frame
                .column()
                .width(content_width)
                .gap(0.0)
                .cross(Align::Start)
                .show(|frame| {
                    let mut cursor = 0.0;
                    let top = scroll_y - scroll_pad.top;
                    for i in layout.visible(top - viewport_height, top + viewport_height * 2.0) {
                        if !has_row(&layout, i) {
                            continue;
                        }
                        let row_top = layout.tops[i];
                        if row_top > cursor {
                            frame.spacer(row_top - cursor);
                        }
                        cursor = row_top + layout.heights[i];
                        render_row(frame, &layout, i);
                    }
                    if layout.total > cursor {
                        frame.spacer(layout.total - cursor);
                    }
                });
        });

    frame.set_text_family(interface_family);
}

#[cfg(test)]
mod tests {
    use super::*;
    use portico_app::ui::{Input, MouseButton, Ui};
    use std::path::PathBuf;
    use wavora_domain::{LyricText, LyricTrack, LyricsMetadata, TrackId};

    fn sample_track(path: &std::path::Path) -> Track {
        Track {
            id: TrackId::new(),
            uri: wavora_media::path_to_file_uri(path),
            title: "我不难过".into(),
            artist: "孙燕姿".into(),
            album: "未完成".into(),
            duration_ms: 322_000,
            codec: "FLAC".into(),
            favorite: false,
            available: true,
            artwork_hash: None,
        }
    }

    fn sample_doc() -> LyricsDocument {
        LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![
                LyricCue {
                    id: "c1".into(),
                    track_id: "main".into(),
                    start_ms: 5_000,
                    end_ms: Some(9_000),
                    texts: vec![
                        LyricText {
                            kind: "original".into(),
                            language: None,
                            direction: None,
                            text: "Morning light".into(),
                            segments: Vec::new(),
                        },
                        LyricText {
                            kind: "translation".into(),
                            language: Some("zh-Hans".into()),
                            direction: None,
                            text: "晨光初现".into(),
                            segments: Vec::new(),
                        },
                    ],
                },
                LyricCue {
                    id: "c2".into(),
                    track_id: "main".into(),
                    start_ms: 65_000,
                    end_ms: Some(70_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Second line".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        }
    }

    #[test]
    fn audio_details_preserve_precision_and_skip_unavailable_values() {
        assert_eq!(
            audio_detail_rows(44_100, Some(24), 2, Some(921)).collect::<Vec<_>>(),
            [
                (Key::SampleRate, "44.1 kHz".to_owned()),
                (Key::BitDepth, "24 bit".to_owned()),
                (Key::Channels, "2".to_owned()),
                (Key::AverageBitrate, "≈921 kbps".to_owned()),
            ]
        );
        assert_eq!(
            audio_detail_rows(22_050, None, 1, None).collect::<Vec<_>>(),
            [
                (Key::SampleRate, "22.05 kHz".to_owned()),
                (Key::Channels, "1".to_owned())
            ]
        );
        assert_eq!(audio_detail_rows(0, Some(0), 0, Some(0)).count(), 0);
    }

    #[test]
    fn lyrics_source_labels_distinguish_embedded_tags_and_external_files() {
        let embedded = LyricsOrigin::Embedded {
            audio: PathBuf::from("/music/song.flac"),
            field: "LYRICS".into(),
        };
        let embedded_empty = LyricsOrigin::Embedded {
            audio: PathBuf::from("/music/song.mp3"),
            field: "  ".into(),
        };
        let external = LyricsOrigin::Sidecar(PathBuf::from("/music/song.flac.ttml"));

        assert_eq!(
            lyrics_source_label(&embedded, Language::English),
            "Embedded (LYRICS)"
        );
        assert_eq!(
            lyrics_source_label(&embedded, Language::SimplifiedChinese),
            "内嵌标签 (LYRICS)"
        );
        assert_eq!(
            lyrics_source_label(&embedded_empty, Language::English),
            "Embedded"
        );
        assert_eq!(
            lyrics_source_label(&embedded_empty, Language::SimplifiedChinese),
            "内嵌标签"
        );
        assert_eq!(
            lyrics_source_label(&external, Language::English),
            "External file"
        );
        assert_eq!(
            lyrics_source_label(&external, Language::SimplifiedChinese),
            "外置文件"
        );
    }

    #[test]
    fn lyrics_format_labels_cover_all_formats_and_sync_modes() {
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::Ttml),
                LyricsTiming::Segment,
                Language::English
            ),
            Some("TTML")
        );
        assert_eq!(
            lyrics_timing_label(
                Some(LyricsFormat::Ttml),
                LyricsTiming::Segment,
                Language::English
            ),
            Some("Word-synced")
        );
        assert_eq!(
            lyrics_timing_label(
                Some(LyricsFormat::Ttml),
                LyricsTiming::Segment,
                Language::SimplifiedChinese
            ),
            Some("逐字")
        );
        assert_eq!(
            lyrics_timing_label(
                Some(LyricsFormat::Ttml),
                LyricsTiming::Line,
                Language::SimplifiedChinese
            ),
            Some("逐行")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::EnhancedLrc),
                LyricsTiming::Segment,
                Language::English
            ),
            Some("Enhanced LRC")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::EnhancedLrc),
                LyricsTiming::Segment,
                Language::SimplifiedChinese
            ),
            Some("增强型 LRC")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::Lrc),
                LyricsTiming::Line,
                Language::English
            ),
            Some("LRC")
        );
        assert_eq!(
            lyrics_timing_label(
                Some(LyricsFormat::Lrc),
                LyricsTiming::Line,
                Language::English
            ),
            Some("Line-synced")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::Sylt),
                LyricsTiming::Line,
                Language::SimplifiedChinese
            ),
            Some("ID3 SYLT")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::Plain),
                LyricsTiming::Unsynced,
                Language::English
            ),
            Some("Plain text")
        );
        assert_eq!(
            lyrics_format_label(
                Some(LyricsFormat::Plain),
                LyricsTiming::Unsynced,
                Language::SimplifiedChinese
            ),
            Some("纯文本")
        );
        assert_eq!(
            lyrics_timing_label(
                Some(LyricsFormat::Plain),
                LyricsTiming::Unsynced,
                Language::English
            ),
            None
        );
        assert_eq!(
            lyrics_format_label(None, LyricsTiming::Unsynced, Language::English),
            Some("Plain text")
        );
        assert_eq!(
            lyrics_format_label(None, LyricsTiming::Line, Language::English),
            None
        );
        assert_eq!(
            lyrics_timing_label(None, LyricsTiming::Line, Language::English),
            Some("Line-synced")
        );
    }

    #[test]
    fn lyric_timestamp_and_copy_text_helpers_format_cleanly() {
        assert_eq!(format_lyric_timestamp(0), "00:00");
        assert_eq!(format_lyric_timestamp(5_400), "00:05");
        assert_eq!(format_lyric_timestamp(65_000), "01:05");
        assert_eq!(format_lyric_timestamp(3_665_000), "1:01:05");

        let doc = sample_doc();
        let timed = TrackInfoLyrics {
            generation: 1,
            body: LyricsBody::Timed {
                document: &doc,
                timings: &[],
            },
            origin: None,
            format: Some(LyricsFormat::Ttml),
            timing: LyricsTiming::Line,
        };
        assert_eq!(timed.line_count(), 2);
        assert_eq!(
            timed.copy_text().as_deref(),
            Some("Morning light\nSecond line")
        );

        let plain = TrackInfoLyrics {
            generation: 2,
            body: LyricsBody::Plain("Line one\n\nLine two\n"),
            origin: None,
            format: Some(LyricsFormat::Plain),
            timing: LyricsTiming::Unsynced,
        };
        assert_eq!(plain.line_count(), 2);
        assert_eq!(plain.copy_text().as_deref(), Some("Line one\n\nLine two\n"));
    }

    #[test]
    fn track_info_popover_switches_tabs_and_renders_all_lyrics_states() {
        let mut ui = Ui::headless().unwrap();
        let icons = Icons::register(&mut ui);
        let music = PathBuf::from("music");
        let audio = music.join("孙燕姿 - 我不难过.flac");
        let lyrics_path = music.join("song.flac.ttml");
        let track = sample_track(&audio);
        let doc = sample_doc();
        let timings = doc.cue_timings();
        let sidecar = LyricsOrigin::Sidecar(lyrics_path.clone());
        let embedded = LyricsOrigin::Embedded {
            audio: music.join("song.flac"),
            field: "LYRICS".into(),
        };

        let render_once = |ui: &mut Ui,
                           input: &Input,
                           tab: TrackInfoTab,
                           lyrics: TrackInfoLyricsState<'_>|
         -> (TrackInfoAction, Vec<(String, Rect)>) {
            let mut action = TrackInfoAction::default();
            ui.frame(input, |frame| {
                frame.set_theme(palette().theme());
                if !frame.place_is_open(TRACK_INFO_OVERLAY_ID) {
                    frame.place_open(TRACK_INFO_OVERLAY_ID);
                }
                action = track_info_popover(
                    frame,
                    &icons,
                    &track,
                    None,
                    lyrics,
                    tab,
                    100,
                    (1200.0, 800.0),
                    None,
                    Language::SimplifiedChinese,
                );
            });
            let snapshot = ui.snapshot().unwrap();
            let nodes = snapshot
                .accessibility_nodes()
                .into_iter()
                .filter_map(|node| node.name.map(|name| (name, node.bounds)))
                .collect();
            ui.activate(&snapshot).unwrap();
            assert!(
                ui.stats().overflow.is_empty(),
                "track info popover must not overflow: {:?}",
                ui.stats().overflow
            );
            (action, nodes)
        };

        let find_node = |nodes: &[(String, Rect)], label: &str| -> Option<Rect> {
            nodes
                .iter()
                .find(|(name, _)| name == label)
                .map(|(_, rect)| *rect)
        };

        let click = |ui: &mut Ui,
                     rect: Rect,
                     tab: TrackInfoTab,
                     lyrics: TrackInfoLyricsState<'_>|
         -> TrackInfoAction {
            let cx = rect.x + rect.w * 0.5;
            let cy = rect.y + rect.h * 0.5;
            let mut press = Input::new((1200.0, 800.0), 1.0 / 60.0);
            press
                .set_cursor(cx, cy)
                .set_mouse_down(MouseButton::Left, true)
                .set_mouse_pressed(MouseButton::Left, true);
            let _ = render_once(ui, &press, tab, lyrics);

            let mut release = Input::new((1200.0, 800.0), 1.0 / 60.0);
            release
                .set_cursor(cx, cy)
                .set_mouse_released(MouseButton::Left, true);
            render_once(ui, &release, tab, lyrics).0
        };

        let external_lyrics = TrackInfoLyricsState::Loaded(TrackInfoLyrics {
            generation: 10,
            body: LyricsBody::Timed {
                document: &doc,
                timings: &timings,
            },
            origin: Some(&sidecar),
            format: Some(LyricsFormat::Ttml),
            timing: LyricsTiming::Segment,
        });

        // Mount Details tab: header combines Artist · Album and omits duplicate rows.
        let idle = Input::new((1200.0, 800.0), 1.0 / 60.0);
        let _ = render_once(&mut ui, &idle, TrackInfoTab::Details, external_lyrics);
        let (_, details_nodes) =
            render_once(&mut ui, &idle, TrackInfoTab::Details, external_lyrics);
        assert!(find_node(&details_nodes, "孙燕姿  ·  未完成").is_some());
        assert!(
            find_node(&details_nodes, "艺人").is_none(),
            "header already presents artist"
        );
        assert!(
            find_node(&details_nodes, "专辑").is_none(),
            "header already presents album"
        );
        let duration_label = find_node(&details_nodes, "时长").expect("duration label");
        let duration_val = find_node(&details_nodes, "5:22").expect("duration value");
        assert!(
            duration_val.x > duration_label.x + 150.0,
            "values must right-align across the card width"
        );
        let det_loc_label = find_node(&details_nodes, "位置").expect("details location label");
        let det_loc_path =
            find_node(&details_nodes, &audio.to_string_lossy()).expect("details location path");
        assert!(
            (det_loc_label.y - det_loc_path.y).abs() < 8.0,
            "details location label and path must sit on one single line"
        );

        let lyrics_tab_rect = find_node(&details_nodes, "歌词").expect("lyrics tab rect");
        let switch_action = click(
            &mut ui,
            lyrics_tab_rect,
            TrackInfoTab::Details,
            external_lyrics,
        );
        assert_eq!(switch_action.next_tab, Some(TrackInfoTab::Lyrics));

        // External TTML sidecar shows origin, format, timing, single-line path, timestamps, lyrics, and copy/reload controls.
        let _ = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, external_lyrics);
        let (_, ext_nodes) = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, external_lyrics);
        assert!(find_node(&ext_nodes, "外置文件").is_some());
        assert!(find_node(&ext_nodes, "TTML").is_some());
        assert!(find_node(&ext_nodes, "逐字").is_some());
        let loc_label = find_node(&ext_nodes, "位置").expect("location label");
        let loc_path =
            find_node(&ext_nodes, &lyrics_path.to_string_lossy()).expect("location path");
        assert!(
            (loc_label.y - loc_path.y).abs() < 8.0,
            "location label and path must sit on one single line"
        );
        assert!(find_node(&ext_nodes, "00:05").is_some());
        assert!(find_node(&ext_nodes, "Morning light").is_some());
        assert!(find_node(&ext_nodes, "晨光初现").is_some());
        assert!(find_node(&ext_nodes, "Second line").is_some());

        let copy_path_rect = find_node(&ext_nodes, "复制路径").expect("copy sidecar path");
        assert_eq!(
            click(
                &mut ui,
                copy_path_rect,
                TrackInfoTab::Lyrics,
                external_lyrics
            )
            .copied_toast,
            Some(Key::PathCopied)
        );
        let copy_lyrics_rect = find_node(&ext_nodes, "复制歌词").expect("copy lyrics");
        assert_eq!(
            click(
                &mut ui,
                copy_lyrics_rect,
                TrackInfoTab::Lyrics,
                external_lyrics
            )
            .copied_toast,
            Some(Key::LyricsCopied)
        );
        let reload_rect = find_node(&ext_nodes, "重新载入歌词").expect("reload lyrics");
        assert!(click(&mut ui, reload_rect, TrackInfoTab::Lyrics, external_lyrics).reload_lyrics);

        // Embedded LRC shows tag name, format, and timing, and omits duplicate sidecar path row.
        let embedded_lyrics = TrackInfoLyricsState::Loaded(TrackInfoLyrics {
            generation: 11,
            body: LyricsBody::Timed {
                document: &doc,
                timings: &timings,
            },
            origin: Some(&embedded),
            format: Some(LyricsFormat::Lrc),
            timing: LyricsTiming::Line,
        });
        let (_, emb_nodes) = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, embedded_lyrics);
        assert!(find_node(&emb_nodes, "内嵌标签 (LYRICS)").is_some());
        assert!(find_node(&emb_nodes, "LRC").is_some());
        assert!(find_node(&emb_nodes, "逐行").is_some());
        assert!(find_node(&emb_nodes, "复制路径").is_none());

        // Plain unsynced lyrics render cleanly without timestamps.
        let plain_lyrics = TrackInfoLyricsState::Loaded(TrackInfoLyrics {
            generation: 12,
            body: LyricsBody::Plain("第一句\n\n第二句"),
            origin: Some(&embedded),
            format: Some(LyricsFormat::Plain),
            timing: LyricsTiming::Unsynced,
        });
        let (_, plain_nodes) = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, plain_lyrics);
        assert!(find_node(&plain_nodes, "纯文本").is_some());
        assert!(find_node(&plain_nodes, "第一句").is_some());
        assert!(find_node(&plain_nodes, "第二句").is_some());
        assert!(find_node(&plain_nodes, "复制歌词").is_some());

        // Failed sidecar lyrics show a distinct error state with copyable file location and reload action.
        let failed_sidecar = LyricsLoadError {
            failures: vec![wavora_media::LyricsCandidateError {
                origin: Some(LyricsOrigin::Sidecar(lyrics_path.clone())),
                kind: wavora_media::LyricsFailureKind::InvalidEncoding,
                detail: "invalid utf-8 sequence".into(),
            }],
        };
        let failed_sidecar_state = TrackInfoLyricsState::Failed(&failed_sidecar);
        let _ = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, failed_sidecar_state);
        let (_, err_sidecar_nodes) =
            render_once(&mut ui, &idle, TrackInfoTab::Lyrics, failed_sidecar_state);
        assert!(find_node(&err_sidecar_nodes, "歌词载入失败").is_some());
        assert!(
            find_node(&err_sidecar_nodes, "暂无歌词").is_none(),
            "broken lyrics must stay distinct from missing lyrics"
        );
        assert!(
            find_node(
                &err_sidecar_nodes,
                "song.flac.ttml：文件不是有效的 UTF-8 编码"
            )
            .is_some()
        );
        let err_copy = find_node(&err_sidecar_nodes, "复制路径").expect("copy failed sidecar path");
        assert_eq!(
            click(
                &mut ui,
                err_copy,
                TrackInfoTab::Lyrics,
                failed_sidecar_state
            )
            .copied_toast,
            Some(Key::PathCopied)
        );
        let err_reload = find_node(&err_sidecar_nodes, "重新载入歌词").expect("error reload");
        assert!(
            click(
                &mut ui,
                err_reload,
                TrackInfoTab::Lyrics,
                failed_sidecar_state
            )
            .reload_lyrics
        );

        // Failed embedded lyrics omit duplicate sidecar location row and show embedded label.
        let failed_embedded = LyricsLoadError {
            failures: vec![wavora_media::LyricsCandidateError {
                origin: Some(embedded.clone()),
                kind: wavora_media::LyricsFailureKind::InvalidAudioMetadata,
                detail: "Mpeg: File contains an invalid frame".into(),
            }],
        };
        let failed_embedded_state = TrackInfoLyricsState::Failed(&failed_embedded);
        let (_, err_emb_nodes) =
            render_once(&mut ui, &idle, TrackInfoTab::Lyrics, failed_embedded_state);
        assert!(find_node(&err_emb_nodes, "歌词载入失败").is_some());
        assert!(find_node(&err_emb_nodes, "复制路径").is_none());
        assert!(find_node(&err_emb_nodes, "内嵌标签：音频标签无法读取或文件格式异常").is_some());

        // Missing lyrics shows empty state with reload action.
        let _ = render_once(
            &mut ui,
            &idle,
            TrackInfoTab::Lyrics,
            TrackInfoLyricsState::Empty,
        );
        let (_, empty_nodes) = render_once(
            &mut ui,
            &idle,
            TrackInfoTab::Lyrics,
            TrackInfoLyricsState::Empty,
        );
        assert!(find_node(&empty_nodes, "暂无歌词").is_some());
        assert!(find_node(&empty_nodes, "复制歌词").is_none());
        let empty_reload = find_node(&empty_nodes, "重新载入歌词").expect("empty reload button");
        assert!(
            click(
                &mut ui,
                empty_reload,
                TrackInfoTab::Lyrics,
                TrackInfoLyricsState::Empty
            )
            .reload_lyrics
        );

        // Large lyric document virtualizes rows instead of materializing all 2,000 cues.
        let large_doc = LyricsDocument {
            tracks: doc.tracks.clone(),
            cues: (0..2_000)
                .map(|i| LyricCue {
                    id: format!("c{i}"),
                    track_id: "main".into(),
                    start_ms: (i as u64) * 1_000,
                    end_ms: Some((i as u64 + 1) * 1_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: format!("Line {i}"),
                        segments: Vec::new(),
                    }],
                })
                .collect(),
            ..LyricsDocument::default()
        };
        let large_timings = large_doc.cue_timings();
        let large_lyrics = TrackInfoLyricsState::Loaded(TrackInfoLyrics {
            generation: 13,
            body: LyricsBody::Timed {
                document: &large_doc,
                timings: &large_timings,
            },
            origin: Some(&sidecar),
            format: Some(LyricsFormat::Lrc),
            timing: LyricsTiming::Line,
        });
        let (_, large_nodes) = render_once(&mut ui, &idle, TrackInfoTab::Lyrics, large_lyrics);
        assert!(find_node(&large_nodes, "Line 0").is_some());
        assert!(
            find_node(&large_nodes, "Line 1999").is_none(),
            "off-screen cues must be virtualized"
        );
    }

    #[test]
    fn player_bar_track_info_roundtrips_tab_and_lyrics_from_app() {
        use super::super::player_bar;
        use crate::ui_widgets::{Appearance, Palette};
        use wavora_app::{AppConfig, PersistenceStore};
        use wavora_domain::LyricsContent;
        use wavora_library::Catalog;
        use wavora_media::{AcousticFingerprint, FileIdentity, LoadedLyrics, ScannedTrack};
        use wavora_visuals::{DEFAULT_STAGE_ACCENT, SharedVisualState};

        let sandbox = tempfile::tempdir().unwrap();
        let store = PersistenceStore::in_dir(sandbox.path());
        let audio_path = sandbox.path().join("孙燕姿 - 我不难过.flac");
        std::fs::write(
            &audio_path,
            include_bytes!("../../../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
        {
            let mut catalog = Catalog::open(store.catalog_path()).unwrap();
            let scanned = ScannedTrack {
                track: Track {
                    id: TrackId::new(),
                    uri: wavora_media::path_to_file_uri(&audio_path),
                    title: "我不难过".into(),
                    artist: "孙燕姿".into(),
                    album: "未完成".into(),
                    duration_ms: 322_000,
                    codec: "FLAC".into(),
                    favorite: false,
                    available: true,
                    artwork_hash: None,
                },
                path: audio_path.clone(),
                file: FileIdentity {
                    device: Some(1),
                    inode: Some(1),
                    size_bytes: 1_000,
                    modified_ns: 1,
                },
                audio_signature: [7u8; 32],
                acoustic_fingerprint: AcousticFingerprint::from_parts(1, Vec::new()),
            };
            catalog
                .reconcile_batch(std::slice::from_ref(&scanned))
                .unwrap();
        }
        let mut app = App::new(
            AppConfig::default(),
            store,
            &[],
            SharedVisualState::default(),
        )
        .unwrap();
        app.set_display_size(960.0, 680.0);
        app.current_index = Some(0);
        app.set_loaded_lyrics(Some(LoadedLyrics {
            content: LyricsContent::Timed(Box::new(sample_doc())),
            origin: LyricsOrigin::Embedded {
                audio: audio_path,
                field: "LYRICS".into(),
            },
            format: LyricsFormat::Lrc,
            diagnostics: Vec::new(),
        }));

        let mut ui = Ui::headless().unwrap();
        let icons = Icons::register(&mut ui);
        let mut registry = super::super::super::fonts::Registry::default();
        let fonts = wavora_fonts::Resolved::default();

        let render = |ui: &mut Ui,
                      registry: &mut super::super::super::fonts::Registry,
                      app: &mut App,
                      input: &Input,
                      appearance: Appearance| {
            let p = Palette::new(appearance, DEFAULT_STAGE_ACCENT);
            super::super::super::style::install(p);
            ui.frame(input, |frame| {
                let _scope = registry.enter(frame, &fonts);
                frame.set_theme(p.theme());
                player_bar(app, frame, &icons, 920.0, Language::SimplifiedChinese, None);
            });
            let snapshot = ui.snapshot().unwrap();
            let nodes: Vec<(String, Rect)> = snapshot
                .accessibility_nodes()
                .into_iter()
                .filter_map(|n| n.name.map(|name| (name, n.bounds)))
                .collect();
            ui.activate(&snapshot).unwrap();
            assert!(
                ui.stats().overflow.is_empty(),
                "player_bar + track info overflowed: {:?}",
                ui.stats().overflow
            );
            (nodes, snapshot)
        };

        let find = |nodes: &[(String, Rect)], label: &str| {
            nodes
                .iter()
                .find(|(name, _)| name == label)
                .map(|(_, r)| *r)
        };
        let click = |ui: &mut Ui,
                     registry: &mut super::super::super::fonts::Registry,
                     app: &mut App,
                     rect: Rect,
                     appearance: Appearance| {
            let cx = rect.x + rect.w * 0.5;
            let cy = rect.y + rect.h * 0.5;
            let mut press = Input::new((960.0, 680.0), 1.0 / 60.0);
            press
                .set_cursor(cx, cy)
                .set_mouse_down(MouseButton::Left, true)
                .set_mouse_pressed(MouseButton::Left, true);
            let _ = render(ui, registry, app, &press, appearance);
            let mut release = Input::new((960.0, 680.0), 1.0 / 60.0);
            release
                .set_cursor(cx, cy)
                .set_mouse_released(MouseButton::Left, true);
            render(ui, registry, app, &release, appearance)
        };

        let idle = Input::new((960.0, 680.0), 1.0 / 60.0);
        let (nodes, _) = render(&mut ui, &mut registry, &mut app, &idle, Appearance::Dark);
        let trigger = find(&nodes, "歌曲信息").expect("track info trigger");
        let _ = click(&mut ui, &mut registry, &mut app, trigger, Appearance::Dark);
        let (nodes, _) = render(&mut ui, &mut registry, &mut app, &idle, Appearance::Dark);
        assert_eq!(app.track_info_tab(), TrackInfoTab::Details);
        let lyrics_tab = find(&nodes, "歌词").expect("lyrics tab");
        let _ = click(
            &mut ui,
            &mut registry,
            &mut app,
            lyrics_tab,
            Appearance::Dark,
        );
        assert_eq!(app.track_info_tab(), TrackInfoTab::Lyrics);
        let (nodes, _) = render(&mut ui, &mut registry, &mut app, &idle, Appearance::Dark);
        assert!(find(&nodes, "内嵌标签 (LYRICS)").is_some());
        assert!(find(&nodes, "LRC").is_some());
        assert!(find(&nodes, "逐行").is_some());
        assert!(find(&nodes, "Morning light").is_some());

        // Also verify Light appearance renders cleanly with zero overflow.
        let (light_nodes, _) = render(&mut ui, &mut registry, &mut app, &idle, Appearance::Light);
        assert!(find(&light_nodes, "内嵌标签 (LYRICS)").is_some());
        super::super::super::style::install(Palette::new(Appearance::Dark, DEFAULT_STAGE_ACCENT));
    }
}
