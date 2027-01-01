//! Settings: grouped cards of labelled rows, one control per row.

mod typography;
use super::equalizer::{self, EffectsMutation};
use super::kit::{self, Tone};
use super::*;
use crate::ui_widgets::tokens::icon;
use wavora_app::{AppearancePreference, IndexRebuild, SoundKind};

pub(super) const PAGE_PAD: f32 = space::XL;
const _: () = assert!(PAGE_PAD >= crate::ui_widgets::SCROLLBAR_RESERVE);

pub(super) const CATEGORIES: [(SettingsCategory, Key, Glyph); 4] = [
    (SettingsCategory::Interface, Key::Interface, Glyph::Palette),
    (
        SettingsCategory::Library,
        Key::SettingsLibrary,
        Glyph::Folder,
    ),
    (SettingsCategory::Sfx, Key::SettingsSfx, Glyph::Sliders),
    (SettingsCategory::Vfx, Key::SettingsVfx, Glyph::Stage),
];

/// Renders the settings page.
pub(super) fn settings(
    fonts: &mut fonts::WindowFonts,
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    stage_host: Option<(
        &mut VisualRenderer,
        Option<&portico_app::gfx::Device>,
        &SharedVisualState,
    )>,
) {
    let compact = width < COMPACT_SETTINGS_WIDTH;
    let category_items = CATEGORIES.map(|(_, key, glyph)| {
        (
            text(language, key),
            (!compact).then(|| app_icons.get(glyph)),
        )
    });
    let mut category = CATEGORIES
        .iter()
        .position(|item| item.0 == app.settings_category)
        .unwrap_or_default();
    if kit::segmented_tabs(
        frame,
        "settings-category-rail",
        &mut category,
        &category_items,
        compact,
    ) {
        app.set_settings_category(CATEGORIES[category].0);
        kit::mark_frame_dirty();
    }

    let inner_width = (width - PAGE_PAD).max(1.0);

    // Dedicated VFX tab: embed the live VFX Port + always-on Controls
    // across the full available height (no extra window, no nested scroll).
    let scroll_id = match app.settings_category {
        SettingsCategory::Interface => "settings-interface-scroll",
        SettingsCategory::Library => "settings-library-scroll",
        SettingsCategory::Sfx => "settings-sfx-scroll",
        SettingsCategory::Vfx => {
            let tab_overhead = control::TAB_BAR + space::LG;
            let studio_h = (height - tab_overhead).max(1.0);
            visuals::vfx_studio(
                app,
                frame,
                app_icons,
                inner_width,
                studio_h,
                language,
                artwork,
                stage_host,
            );
            return;
        }
    };

    #[cfg(test)]
    super::tests::record_settings_bounds(frame, scroll_id);
    frame
        .scroll_area(scroll_id)
        .width(width)
        .flex(1.0)
        .padding_insets(Insets {
            top: 0.0,
            right: PAGE_PAD,
            bottom: 0.0,
            left: 0.0,
        })
        .show(|frame| {
            frame
                .column()
                .width(inner_width)
                .gap(space::LG)
                .cross(Align::Stretch)
                .show(|frame| match app.settings_category {
                    SettingsCategory::Vfx => {}
                    SettingsCategory::Sfx => {
                        sfx_settings(app, frame, app_icons, inner_width, language);
                    }
                    SettingsCategory::Library => {
                        library_settings(app, frame, app_icons, inner_width, language);
                    }
                    SettingsCategory::Interface => {
                        section(
                            frame,
                            text(language, Key::General),
                            text(language, Key::InterfaceDesc),
                            |frame| {
                                interface_settings(app, frame, inner_width, language);
                            },
                        );
                        typography::show(fonts, app, frame, app_icons, inner_width, language);
                    }
                });
        });
}

/// A titled card of settings rows.
fn section<R>(
    frame: &mut Frame,
    title: &str,
    description: &str,
    body: impl FnOnce(&mut Frame) -> R,
) -> R {
    kit::card(frame, |frame| {
        frame
            .row()
            .show(|frame| section_heading(frame, title, description));
        body(frame)
    })
}

fn section_heading(frame: &mut Frame, title: &str, description: &str) {
    let p = palette();
    frame.column().flex(1.0).gap(space::XXS).show(|frame| {
        frame
            .text(title)
            .size(type_scale::HEADLINE)
            .weight(650.0)
            .color(p.text)
            .show();
        kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
    });
}

const COMPACT_SETTINGS_WIDTH: f32 = 660.0;

/// General preferences keep their label and control aligned when stacked.
fn row(
    frame: &mut Frame,
    title: &str,
    description: &str,
    compact: bool,
    control: impl FnOnce(&mut Frame),
) {
    let p = palette();
    let copy = |frame: &mut Frame| {
        kit::text_strong(frame, title, type_scale::LABEL, p.text);
        if !description.is_empty() {
            kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
        }
    };
    if compact {
        frame
            .column()
            .gap(space::SM)
            .cross(Align::Stretch)
            .show(|frame| {
                frame
                    .column()
                    .gap(space::XXS)
                    .cross(Align::Stretch)
                    .show(copy);
                frame.row().items_center().show(control);
            });
    } else {
        frame.row().gap(space::MD).items_center().show(|frame| {
            frame.column().flex(1.0).gap(space::XXS).show(copy);
            control(frame);
        });
    }
}

fn sfx_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    let effects = app.audio_effects;
    let content_width = inner_width - 2.0 * kit::CARD_PADDING;
    let mut mutations = EffectsMutation::default();

    kit::card(frame, |frame| {
        frame.row().gap(space::MD).items_center().show(|frame| {
            section_heading(
                frame,
                text(language, Key::Equalizer),
                text(language, Key::SfxEqualizerDesc),
            );
            if !compact {
                equalizer::sfx_equalizer_actions(
                    frame,
                    app_icons,
                    &effects,
                    language,
                    &mut mutations,
                );
            }
        });
        if compact {
            equalizer::sfx_equalizer_actions(frame, app_icons, &effects, language, &mut mutations);
        }
        let spectrum = equalizer::sample_console_spectrum(app);
        equalizer::sfx_equalizer_body(
            frame,
            &effects,
            &spectrum,
            app.analysis_sample_rate(),
            inner_width,
            language,
            &mut mutations,
        );
        // Keep the two continuous controls together as the limiter wraps.
        let gap = space::XXL;
        let pair_min = 2.0 * control::FADER_MIN + gap;
        let fader_width = if content_width >= pair_min + gap + control::LIMITER_WIDTH {
            (content_width - control::LIMITER_WIDTH - 2.0 * gap) / 2.0
        } else if content_width >= pair_min {
            (content_width - gap) / 2.0
        } else {
            content_width
        }
        .min(control::FADER_MAX);
        frame
            .wrap()
            .gap(gap)
            .row_gap(space::MD)
            .items_center()
            .show(|frame| {
                for parameter in [
                    equalizer::Parameter::Preamp,
                    equalizer::Parameter::StereoWidth,
                ] {
                    equalizer::parameter(
                        frame,
                        parameter,
                        &effects,
                        fader_width,
                        language,
                        &mut mutations,
                    );
                }
                frame
                    .column()
                    .width(control::LIMITER_WIDTH.min(content_width))
                    .gap(space::XXS)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        let mut limiter = effects.limiter;
                        if frame.switch(
                            &format!("{}##settings-sfx-limiter", text(language, Key::SoftLimiter)),
                            &mut limiter,
                        ) {
                            mutations.limiter = Some(limiter);
                        }
                        let hint = if effects.is_bypassed() && limiter {
                            Key::LimiterBypassed
                        } else {
                            Key::SoftLimiterDesc
                        };
                        kit::text_clip(
                            frame,
                            text(language, hint),
                            type_scale::CAPTION,
                            palette().text_secondary,
                        );
                    });
            });
    });
    mutations.apply(app);
    playback_controls(app, frame, app_icons, content_width, compact, language);
    kit::card(frame, |frame| {
        kit::text_strong(
            frame,
            text(language, Key::SoundFeedback),
            type_scale::LABEL,
            palette().text,
        );
        for (kind, key) in [
            (SoundKind::Volume, Key::VolumePreview),
            (SoundKind::Fader, Key::FaderPreview),
        ] {
            let mut enabled = app.sound_enabled(kind);
            if frame.switch(text(language, key), &mut enabled) {
                app.set_sound_enabled(kind, enabled);
            }
        }
    });
    if let Some(stats) = app.playback_diagnostics() {
        signal_path(frame, language, stats);
    }
}

fn signal_path(frame: &mut Frame, language: Language, stats: &wavora_media::PlaybackDiagnostics) {
    let src = stats.source;
    let depth = src.bits.map_or_else(String::new, |b| format!(" · {b} bit"));
    let bitrate = src
        .average_kbps
        .map_or_else(String::new, |k| format!(" · ≈{k} kbps"));
    let resampled = if src.sample_rate == stats.rate {
        String::new()
    } else {
        format!(" · {}", text(language, Key::AudioResampled))
    };
    let dropped = stats
        .dropped
        .map_or_else(|| "—".to_owned(), |n| n.to_string());
    let p = palette();
    kit::card(frame, |frame| {
        frame
            .text(text(language, Key::AudioPath))
            .size(type_scale::HEADLINE)
            .weight(650.0)
            .color(p.text)
            .show();
        for line in [
            format!(
                "{}   {} · {} Hz · {} ch{depth}{bitrate}",
                text(language, Key::AudioSource),
                src.codec,
                src.sample_rate,
                src.channels
            ),
            format!(
                "{}   {} · {} Hz · {} ch · {}{resampled}",
                text(language, Key::AudioSink),
                stats.sink,
                stats.rate,
                stats.channels,
                stats.pcm
            ),
            format!(
                "{} {}  ·  {} {dropped}  ·  {} {}",
                text(language, Key::AudioGaps),
                stats.gaps,
                text(language, Key::AudioDrops),
                text(language, Key::AnalysisDrops),
                stats.analysis_drops
            ),
            text(language, Key::AudioSinkNote).to_owned(),
        ] {
            frame
                .text(&line)
                .size(type_scale::CAPTION)
                .color(p.text_secondary)
                .wrap(true)
                .show();
        }
    });
}

fn choices(frame: &mut Frame, id: &str, index: &mut usize, labels: &[&str], width: f32) -> bool {
    kit::segmented_with(
        frame,
        id,
        index,
        labels,
        kit::SegmentedOpts {
            width: Some(width),
            ..Default::default()
        },
    )
}

/// Speed and pitch processing remain available even when effects are bypassed.
fn playback_controls(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    compact: bool,
    language: Language,
) {
    let gap = space::XXL;
    let (speed_width, mode_width) = if width >= control::SPEED_MIN + gap + control::MODE_MIN {
        let extra = width - gap - control::SPEED_MIN - control::MODE_MIN;
        (
            control::SPEED_MIN + extra / 2.0,
            control::MODE_MIN + extra / 2.0,
        )
    } else {
        (width, width)
    };
    let speed_width = speed_width.min(control::SPEED_MAX);
    let mode_width = mode_width.min(control::MODE_MAX);
    kit::card(frame, |frame| {
        frame.wrap().gap(gap).row_gap(space::MD).show(|frame| {
            frame
                .column()
                .width(speed_width)
                .gap(space::XS)
                .show(|frame| {
                    kit::text_strong(
                        frame,
                        text(language, Key::PlaybackSpeed),
                        type_scale::LABEL,
                        palette().text,
                    );
                    speed_choices(app, frame, speed_width);
                });
            frame
                .column()
                .width(mode_width)
                .gap(space::XS)
                .cross(Align::Stretch)
                .show(|frame| {
                    processing_mode(app, frame, mode_width, language);
                });
        });
        row(
            frame,
            text(language, Key::ResetPlayback),
            text(language, Key::ResetPlaybackDesc),
            compact,
            |frame| {
                if kit::button_sm(
                    frame,
                    "btn-reset-playback",
                    text(language, Key::Reset),
                    Some(app_icons.get(Glyph::RotateCcw)),
                    Tone::Filled,
                )
                .clicked
                {
                    app.reset_playback_and_effects();
                    app.set_toast(text(language, Key::PlaybackRestored).to_string(), false);
                }
            },
        );
    });
}

fn speed_choices(app: &mut App, frame: &mut Frame, width: f32) {
    let speeds = PlaybackSpeed::ALL.map(|speed| speed.to_string());
    let labels = speeds.each_ref().map(String::as_str);
    let mut speed = PlaybackSpeed::ALL
        .iter()
        .position(|&s| s == app.playback_speed)
        .expect("all playback speeds");
    if choices(frame, "settings-sfx-speed", &mut speed, &labels, width) {
        app.set_playback_speed(PlaybackSpeed::ALL[speed]);
    }
}

fn processing_mode(app: &mut App, frame: &mut Frame, width: f32, language: Language) {
    let p = palette();
    kit::text_strong(
        frame,
        text(language, Key::TimeStretchMode),
        type_scale::LABEL,
        p.text,
    );
    let labels = TimeStretchMode::ALL.map(|mode| {
        text(
            language,
            match mode {
                TimeStretchMode::Music => Key::StretchModeMusic,
                TimeStretchMode::Speech => Key::StretchModeSpeech,
                TimeStretchMode::Tape => Key::StretchModeTape,
            },
        )
    });
    let mut mode = TimeStretchMode::ALL
        .iter()
        .position(|&m| m == app.time_stretch_mode)
        .expect("all stretch modes");
    if choices(
        frame,
        "settings-sfx-stretch-mode",
        &mut mode,
        &labels,
        width,
    ) {
        app.set_time_stretch_mode(TimeStretchMode::ALL[mode]);
    }
    let hint = match TimeStretchMode::ALL[mode] {
        TimeStretchMode::Music => Key::MusicModeDesc,
        TimeStretchMode::Speech => Key::SpeechModeDesc,
        TimeStretchMode::Tape => Key::TapeModeDesc,
    };
    kit::text_clip(
        frame,
        text(language, hint),
        type_scale::CAPTION,
        p.text_secondary,
    );
}

fn interface_settings(app: &mut App, frame: &mut Frame, inner_width: f32, language: Language) {
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    row(
        frame,
        text(language, Key::Language),
        text(language, Key::LanguageDesc),
        compact,
        |frame| {
            let labels = [
                text(language, Key::FollowSystem),
                text(language, Key::English),
                text(language, Key::SimplifiedChinese),
            ];
            let mut index = match app.language_preference() {
                LanguagePreference::System => 0,
                LanguagePreference::English => 1,
                LanguagePreference::SimplifiedChinese => 2,
            };
            if kit::segmented(frame, "settings-language", &mut index, &labels) {
                app.set_language_preference(match index {
                    1 => LanguagePreference::English,
                    2 => LanguagePreference::SimplifiedChinese,
                    _ => LanguagePreference::System,
                });
            }
        },
    );

    row(
        frame,
        text(language, Key::Appearance),
        text(language, Key::AppearanceDesc),
        compact,
        |frame| {
            let labels = [
                text(language, Key::FollowSystem),
                text(language, Key::AppearanceLight),
                text(language, Key::AppearanceDark),
            ];
            let mut index = match app.appearance() {
                AppearancePreference::System => 0,
                AppearancePreference::Light => 1,
                AppearancePreference::Dark => 2,
            };
            if kit::segmented(frame, "settings-appearance", &mut index, &labels) {
                app.set_appearance(match index {
                    1 => AppearancePreference::Light,
                    2 => AppearancePreference::Dark,
                    _ => AppearancePreference::System,
                });
            }
        },
    );

    row(
        frame,
        text(language, Key::StageTextEdge),
        text(language, Key::StageTextEdgeDesc),
        compact,
        |frame| {
            use wavora_app::StageTextEdge;
            let options = [
                (StageTextEdge::None, Key::EdgeNone),
                (StageTextEdge::SoftHalo, Key::EdgeHalo),
                (StageTextEdge::ThinOutline, Key::EdgeThin),
                (StageTextEdge::HighContrast, Key::EdgeContrast),
            ];
            let labels = options.map(|(_, key)| text(language, key));
            let mut index = options
                .iter()
                .position(|(edge, _)| *edge == app.stage_text_edge())
                .unwrap_or_default();
            if kit::segmented(frame, "settings-stage-text-edge", &mut index, &labels) {
                app.set_stage_text_edge(options[index].0);
            }
        },
    );
}

fn format_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn format_folders_summary(folder_count: usize, track_count: usize, language: Language) -> String {
    let folders_num = format_count(folder_count);
    let tracks_num = format_count(track_count);
    match language {
        Language::English => {
            let folder_unit = if folder_count == 1 {
                "folder"
            } else {
                "folders"
            };
            let track_unit = text(language, Key::Tracks(track_count));
            format!("{folders_num} {folder_unit}  ·  {tracks_num} {track_unit}")
        }
        Language::SimplifiedChinese => {
            format!("{folders_num} 个文件夹  ·  {tracks_num} 首曲目")
        }
    }
}

fn library_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    library_folders_card(app, frame, app_icons, inner_width, language);
    library_scanning_card(app, frame, app_icons, compact, language);
    section(
        frame,
        text(language, Key::LocalStorage),
        text(language, Key::LocalStorageDesc),
        |frame| storage_paths(app, frame, app_icons, language),
    );
    kit::card(frame, |frame| {
        folders::format_gallery(frame, app_icons, inner_width, language);
    });
}

fn library_folders_card(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let folders_summary =
        format_folders_summary(app.library_roots().len(), app.tracks().len(), language);
    // Reserve both actions before laying out the flexible, ellipsized summary.
    // Use this frame's width even on the first frame after a resize or tab switch.
    let content_width = (inner_width - 2.0 * kit::CARD_PADDING).max(1.0);
    let actions_width = [Key::AddFilesShort, Key::AddFolderShort]
        .into_iter()
        .map(|key| {
            frame
                .measure_text(text(language, key), type_scale::LABEL)
                .width
                .ceil()
                + icon::SM
                + space::SM
                + 2.0 * space::MD
                + space::XS
        })
        .sum::<f32>()
        + space::SM;
    let compact = inner_width < COMPACT_SETTINGS_WIDTH
        || content_width
            < actions_width
                + space::MD
                + frame
                    .measure_text(text(language, Key::MonitoredFolders), type_scale::HEADLINE)
                    .width;
    let mut add_folder = false;
    let mut add_files = false;
    let mut render_actions = |frame: &mut Frame| {
        frame
            .row()
            .min_width(actions_width.min(content_width))
            .gap(space::SM)
            .wrapping(actions_width > content_width)
            .items_center()
            .show(|frame| {
                #[cfg(test)]
                super::tests::record_folder_actions(frame);
                if kit::button_sm(
                    frame,
                    "settings-add-files",
                    text(language, Key::AddFilesShort),
                    Some(app_icons.get(Glyph::Music)),
                    Tone::Filled,
                )
                .clicked
                {
                    add_files = true;
                }
                if kit::button_sm(
                    frame,
                    "settings-add-folder",
                    text(language, Key::AddFolderShort),
                    Some(app_icons.get(Glyph::FolderPlus)),
                    Tone::Primary,
                )
                .clicked
                {
                    add_folder = true;
                }
            });
    };
    kit::card(frame, |frame| {
        frame
            .row()
            .width(content_width)
            .gap(space::MD)
            .items_center()
            .show(|frame| {
                section_heading(
                    frame,
                    text(language, Key::MonitoredFolders),
                    &folders_summary,
                );
                if !compact {
                    render_actions(frame);
                }
            });
        if compact {
            render_actions(frame);
        }
        folders::monitored_folder_rows(app, frame, app_icons, language);
    });
    if add_folder
        && let Some(uri) =
            portico_app::window::pick_folder(Some(text(language, Key::AddMusicFolder)))
    {
        app.add_music_folder_by_uri(&uri);
    }
    if add_files
        && let Ok(uris) = portico_app::window::pick_files(Some(text(language, Key::AddFile)))
    {
        for uri in uris {
            app.add_music_file_by_uri(&uri);
        }
    }
}

fn library_scanning_card(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    compact: bool,
    language: Language,
) {
    let rebuild_status = app.index_rebuild_status();
    let rebuild_busy = rebuild_status.busy();
    let library_busy = app.scanning || rebuild_busy;
    section(
        frame,
        text(language, Key::ScanPolicy),
        text(language, Key::ScanningSectionDesc),
        |frame| {
            row(
                frame,
                text(language, Key::ScanCadence),
                text(language, Key::ScanCadenceDesc),
                compact,
                |frame| {
                    let labels = [
                        text(language, Key::ScanPolicyStartup),
                        text(language, Key::ScanPolicyManual),
                    ];
                    let mut index = match app.scan_policy() {
                        ScanPolicy::Startup => 0,
                        ScanPolicy::Manual => 1,
                    };
                    if kit::segmented(frame, "settings-scan-policy", &mut index, &labels) {
                        app.set_scan_policy(if index == 1 {
                            ScanPolicy::Manual
                        } else {
                            ScanPolicy::Startup
                        });
                    }
                },
            );
            row(
                frame,
                text(language, Key::ManualRescan),
                text(language, Key::ManualRescanDesc),
                compact,
                |frame| {
                    let label = if library_busy {
                        text(language, Key::Scanning)
                    } else {
                        text(language, Key::RescanLibrary)
                    };
                    if kit::button_sm(
                        frame,
                        "settings-rescan",
                        label,
                        Some(app_icons.get(Glyph::Refresh)),
                        if library_busy {
                            Tone::Active
                        } else {
                            Tone::Filled
                        },
                    )
                    .clicked
                        && !library_busy
                    {
                        app.rescan_library();
                    }
                },
            );
            row(
                frame,
                text(language, Key::LibraryIndex),
                text(language, Key::LibraryIndexDesc),
                compact,
                |frame| {
                    if rebuild_busy {
                        kit::text_strong(
                            frame,
                            text(language, Key::RebuildingIndex),
                            type_scale::LABEL,
                            palette().accent_ink,
                        );
                    } else if kit::button_sm(
                        frame,
                        "settings-rebuild-index",
                        text(language, Key::RebuildIndex),
                        Some(app_icons.get(Glyph::Refresh)),
                        Tone::Filled,
                    )
                    .clicked
                        && !library_busy
                    {
                        app.rebuild_library_index();
                    }
                },
            );
            if let Some(detail) = format_index_rebuild_detail(rebuild_status, language) {
                kit::text(
                    frame,
                    &detail,
                    type_scale::CAPTION,
                    palette().text_secondary,
                );
            }
        },
    );
}

fn format_index_rebuild_detail(status: IndexRebuild, language: Language) -> Option<String> {
    match status {
        IndexRebuild::Idle => None,
        IndexRebuild::Failed => Some(text(language, Key::IndexRebuildFailed).to_owned()),
        IndexRebuild::Running {
            updated,
            total,
            automatic,
        } => {
            if total == 0 {
                return Some(text(language, Key::RebuildingIndex).to_owned());
            }
            let u = format_count(updated);
            let t = format_count(total);
            Some(match (language, automatic) {
                (Language::English, true) => format!("Updating library index · {u} / {t}"),
                (Language::English, false) => format!("Rebuilding index · {u} / {t}"),
                (Language::SimplifiedChinese, true) => format!("正在更新曲库索引 · {u} / {t}"),
                (Language::SimplifiedChinese, false) => format!("正在重建索引 · {u} / {t}"),
            })
        }
        IndexRebuild::Finished {
            updated,
            skipped,
            automatic,
        } => {
            let u = format_count(updated);
            let s = format_count(skipped);
            Some(match (language, automatic, skipped > 0) {
                (Language::English, true, false) => format!("Library index updated · {u}"),
                (Language::English, true, true) => {
                    format!("Library index updated · {u} · Skipped {s}")
                }
                (Language::English, false, false) => format!("Index rebuilt · Updated {u}"),
                (Language::English, false, true) => {
                    format!("Index rebuilt · Updated {u} · Skipped {s}")
                }
                (Language::SimplifiedChinese, true, false) => {
                    format!("曲库索引已更新 · 已更新 {u} 首")
                }
                (Language::SimplifiedChinese, true, true) => {
                    format!("曲库索引已更新 · 已更新 {u} 首 · 跳过 {s} 首")
                }
                (Language::SimplifiedChinese, false, false) => {
                    format!("索引重建完成 · 已更新 {u} 首")
                }
                (Language::SimplifiedChinese, false, true) => {
                    format!("索引重建完成 · 已更新 {u} 首 · 跳过 {s} 首")
                }
            })
        }
    }
}

fn storage_paths(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let p = palette();
    let paths = [
        (Key::ConfigFile, app.config_path().to_path_buf()),
        (Key::CatalogFile, app.catalog_path().to_path_buf()),
    ];
    let mut copied = None;
    frame
        .column()
        .gap(space::XXS)
        .padding(space::XS)
        .cross(Align::Stretch)
        .bg(p.surface_control)
        .corner_radii(radius::MD)
        .show(|frame| {
            for (key, path) in &paths {
                let path_str = path.display().to_string();
                let detail = format!("{}  ·  {}", format_file_size(path), path_str);
                frame.push_id(text(language, *key));
                frame
                    .row()
                    .gap(space::MD)
                    .padding_xy(space::SM, space::SM)
                    .items_center()
                    .show(|frame| {
                        frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                            kit::text_strong(
                                frame,
                                text(language, *key),
                                type_scale::LABEL,
                                p.text,
                            );
                            kit::text_clip(frame, &detail, type_scale::CAPTION, p.text_secondary);
                        });
                        if kit::icon_button(
                            frame,
                            "btn-copy-path",
                            text(language, Key::CopyPath),
                            app_icons.get(Glyph::Copy),
                            control::SM,
                            icon_size::SM,
                            Tone::Ghost,
                        )
                        .clicked
                        {
                            copied = Some(path_str.clone());
                        }
                    });
                frame.pop_id();
            }
        });
    if let Some(path) = copied {
        frame.copy(&path);
        app.set_toast(text(language, Key::PathCopied).to_string(), false);
    }
}

fn format_file_size(path: &std::path::Path) -> String {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const STAT_CACHE_TTL: Duration = Duration::from_secs(2);
    thread_local! {
        static CACHE: RefCell<HashMap<PathBuf, (Instant, String)>> = RefCell::new(HashMap::new());
    }

    let now = Instant::now();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((captured_at, formatted)) = cache.get(path)
            && now.saturating_duration_since(*captured_at) < STAT_CACHE_TTL
        {
            return formatted.clone();
        }
        let formatted = if let Ok(meta) = std::fs::metadata(path) {
            let bytes = meta.len();
            if bytes < 1024 {
                format!("{bytes} B")
            } else if bytes < 1024 * 1024 {
                format!("{:.1} KB", bytes as f64 / 1024.0)
            } else {
                format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
            }
        } else {
            "—".to_string()
        };
        cache.insert(path.to_path_buf(), (now, formatted.clone()));
        formatted
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_summary_uses_proper_plurals_and_separators() {
        assert_eq!(
            format_folders_summary(1, 1, Language::English),
            "1 folder  ·  1 track"
        );
        assert_eq!(
            format_folders_summary(1, 1_977, Language::English),
            "1 folder  ·  1,977 tracks"
        );
        assert_eq!(
            format_folders_summary(3, 12_345, Language::English),
            "3 folders  ·  12,345 tracks"
        );
        assert_eq!(
            format_folders_summary(1, 1_977, Language::SimplifiedChinese),
            "1 个文件夹  ·  1,977 首曲目"
        );
    }

    #[test]
    fn index_rebuild_detail_formats_manual_and_automatic_states() {
        assert_eq!(
            format_index_rebuild_detail(IndexRebuild::Idle, Language::English),
            None
        );
        assert_eq!(
            format_index_rebuild_detail(
                IndexRebuild::Running {
                    updated: 120,
                    total: 1_980,
                    automatic: false,
                },
                Language::English
            )
            .as_deref(),
            Some("Rebuilding index · 120 / 1,980")
        );
        assert_eq!(
            format_index_rebuild_detail(
                IndexRebuild::Running {
                    updated: 5,
                    total: 10,
                    automatic: true,
                },
                Language::SimplifiedChinese
            )
            .as_deref(),
            Some("正在更新曲库索引 · 5 / 10")
        );
        assert_eq!(
            format_index_rebuild_detail(
                IndexRebuild::Finished {
                    updated: 1_980,
                    skipped: 0,
                    automatic: false,
                },
                Language::SimplifiedChinese
            )
            .as_deref(),
            Some("索引重建完成 · 已更新 1,980 首")
        );
        assert_eq!(
            format_index_rebuild_detail(
                IndexRebuild::Finished {
                    updated: 10,
                    skipped: 2,
                    automatic: false,
                },
                Language::English
            )
            .as_deref(),
            Some("Index rebuilt · Updated 10 · Skipped 2")
        );
    }
}
