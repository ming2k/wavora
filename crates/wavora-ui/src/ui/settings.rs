//! Settings: grouped cards of labelled rows, one control per row.

use super::equalizer::{self, EffectsMutation, GAIN_STEP_DB, STEREO_WIDTH_STEP, format_gain_db};
use super::kit::{self, Tone};
use super::*;
use wavora_app::AppearancePreference;
use wavora_domain::{
    DEFAULT_STEREO_WIDTH, EQ_MAX_GAIN_DB, EQ_MIN_GAIN_DB, MAX_STEREO_WIDTH, MIN_STEREO_WIDTH,
};

/// Renders the settings page.
pub(super) fn settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    stage_host: Option<(
        &mut VisualRenderer,
        Option<&optics_gfx::Device>,
        &SharedVisualState,
    )>,
) {
    let category_items = [
        (
            text(language, Key::SettingsVfx),
            Some(app_icons.get(Glyph::Stage)),
        ),
        (
            text(language, Key::SettingsSfx),
            Some(app_icons.get(Glyph::Sliders)),
        ),
        (
            text(language, Key::SettingsLibrary),
            Some(app_icons.get(Glyph::Folder)),
        ),
        (
            text(language, Key::SettingsSystem),
            Some(app_icons.get(Glyph::Drive)),
        ),
    ];
    let mut category = match app.settings_category {
        SettingsCategory::Vfx => 0,
        SettingsCategory::Sfx => 1,
        SettingsCategory::Library => 2,
        SettingsCategory::System => 3,
    };
    if kit::segmented_tabs(
        frame,
        "settings-category-rail",
        &mut category,
        &category_items,
    ) {
        app.set_settings_category(match category {
            1 => SettingsCategory::Sfx,
            2 => SettingsCategory::Library,
            3 => SettingsCategory::System,
            _ => SettingsCategory::Vfx,
        });
    }

    // Dedicated VFX tab: embed the live VFX Port + always-on Controls
    // across the full available height (no extra window, no nested scroll).
    if app.settings_category == SettingsCategory::Vfx {
        let tab_overhead = control::MD + space::LG;
        let studio_h = (height - tab_overhead).max(260.0);
        visuals::vfx_studio(
            app, frame, app_icons, width, studio_h, language, artwork, stage_host,
        );
        return;
    }

    let inner_width = (width - CONTENT_PAD).max(280.0);
    frame
        .scroll_area("settings-scroll")
        .width(width)
        .flex(1.0)
        .padding_insets(Insets {
            top: 0.0,
            right: CONTENT_PAD,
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
                    SettingsCategory::System => {
                        section(
                            frame,
                            app_icons,
                            Glyph::Sun,
                            text(language, Key::Interface),
                            text(language, Key::AppearanceDesc),
                            |frame| {
                                interface_settings(app, frame, app_icons, inner_width, language);
                            },
                        );
                        section(
                            frame,
                            app_icons,
                            Glyph::Drive,
                            text(language, Key::SettingsSystem),
                            text(language, Key::SystemSectionDesc),
                            |frame| system_settings(app, frame, app_icons, inner_width, language),
                        );
                    }
                });
        });
}

/// A titled card of settings rows.
fn section<R>(
    frame: &mut Frame,
    app_icons: &Icons,
    glyph: Glyph,
    title: &str,
    description: &str,
    body: impl FnOnce(&mut Frame) -> R,
) -> R {
    let p = palette();
    kit::card(frame, |frame| {
        frame.row().gap(space::MD).items_center().show(|frame| {
            icon_well(frame, app_icons, glyph);
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                frame
                    .text(title)
                    .size(type_scale::HEADLINE)
                    .weight(650.0)
                    .color(p.text)
                    .show();
                kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
            });
        });
        body(frame)
    })
}

fn icon_well(frame: &mut Frame, app_icons: &Icons, glyph: Glyph) {
    let p = palette();
    frame
        .row()
        .width(control::SM)
        .height(control::SM)
        .items_center()
        .cross(Align::Center)
        .bg(p.accent_soft)
        .corner_radii(radius::SM)
        .show(|frame| {
            kit::fill(frame);
            kit::glyph(frame, app_icons.get(glyph), icon_size::SM, p.accent_ink);
            kit::fill(frame);
        });
}

const COMPACT_SETTINGS_WIDTH: f32 = 660.0;

/// One labelled settings row with a trailing control, resting cleanly on the
/// enclosing card surface so filled controls, chips, and segmented tracks hold
/// crisp borderless figure–ground separation. Stacks the control neatly below
/// the copy when `compact` is true so narrow viewports never clip or overflow.
fn row(
    frame: &mut Frame,
    app_icons: &Icons,
    glyph: Glyph,
    title: &str,
    description: &str,
    compact: bool,
    control: impl FnOnce(&mut Frame),
) {
    let p = palette();
    if compact {
        frame
            .column()
            .gap(space::SM)
            .padding_xy(space::XS, space::XS)
            .cross(Align::Stretch)
            .show(|frame| {
                frame.row().gap(space::MD).items_center().show(|frame| {
                    kit::glyph(frame, app_icons.get(glyph), icon_size::MD, p.text_secondary);
                    frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                        kit::text_strong(frame, title, type_scale::LABEL, p.text);
                        kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
                    });
                });
                frame
                    .row()
                    .padding(Insets {
                        top: 0.0,
                        right: 0.0,
                        bottom: 0.0,
                        left: icon_size::MD + space::MD,
                    })
                    .items_center()
                    .show(|frame| {
                        control(frame);
                    });
            });
    } else {
        frame
            .row()
            .gap(space::MD)
            .padding_xy(space::XS, space::XS)
            .items_center()
            .show(|frame| {
                kit::glyph(frame, app_icons.get(glyph), icon_size::MD, p.text_secondary);
                frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                    kit::text_strong(frame, title, type_scale::LABEL, p.text);
                    kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
                });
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
    let p = palette();
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    let effects = app.audio_effects;
    let eq = effects.equalizer;
    let mut mutations = EffectsMutation::default();

    // Card 1: 10-band Graphic Equalizer & Presets.
    kit::card(frame, |frame| {
        frame.row().gap(space::MD).items_center().show(|frame| {
            icon_well(frame, app_icons, Glyph::Sliders);
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                frame
                    .text(text(language, Key::Equalizer))
                    .size(type_scale::HEADLINE)
                    .weight(650.0)
                    .color(p.text)
                    .show();
                kit::text_clip(
                    frame,
                    text(language, Key::SfxEqualizerDesc),
                    type_scale::CAPTION,
                    p.text_secondary,
                );
            });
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
        let rta_bars = equalizer::sample_console_spectrum(app);
        equalizer::sfx_equalizer_body(
            frame,
            &effects,
            &rta_bars,
            inner_width,
            language,
            &mut mutations,
        );
    });

    // Card 2: Soundstage & Dynamics (Preamp, Stereo Width, Soft Limiter).
    section(
        frame,
        app_icons,
        Glyph::Waveform,
        text(language, Key::SfxDynamicsTitle),
        text(language, Key::SfxDynamicsDesc),
        |frame| {
            row(
                frame,
                app_icons,
                Glyph::VolumeHigh,
                text(language, Key::Preamp),
                text(language, Key::PreampDesc),
                compact,
                |frame| {
                    let mut preamp = eq.preamp_db;
                    let preamp_dirty = preamp.abs() >= 0.05;
                    if equalizer::sfx_slider_control(
                        frame,
                        "##settings-sfx-preamp",
                        text(language, Key::Preamp),
                        &format_gain_db(preamp),
                        &mut preamp,
                        EQ_MIN_GAIN_DB,
                        EQ_MAX_GAIN_DB,
                        GAIN_STEP_DB,
                        preamp_dirty,
                        effects.enabled,
                        0.0,
                        compact,
                        language,
                    ) {
                        mutations.preamp = Some(preamp);
                    }
                },
            );

            row(
                frame,
                app_icons,
                Glyph::Waveform,
                text(language, Key::StereoWidth),
                text(language, Key::StereoWidthDesc),
                compact,
                |frame| {
                    let mut width = effects.stereo_width;
                    let width_dirty = !effects.is_stereo_width_neutral();
                    let width_label = format!("{:.0}%", f64::from(width) * 100.0);
                    if equalizer::sfx_slider_control(
                        frame,
                        "##settings-sfx-stereo-width",
                        text(language, Key::StereoWidth),
                        &width_label,
                        &mut width,
                        MIN_STEREO_WIDTH,
                        MAX_STEREO_WIDTH,
                        STEREO_WIDTH_STEP,
                        width_dirty,
                        effects.enabled,
                        DEFAULT_STEREO_WIDTH,
                        compact,
                        language,
                    ) {
                        mutations.stereo_width = Some(width);
                    }
                },
            );

            row(
                frame,
                app_icons,
                Glyph::Check,
                text(language, Key::SoftLimiter),
                text(language, Key::SoftLimiterDesc),
                compact,
                |frame| {
                    frame.row().gap(space::SM).items_center().show(|frame| {
                        equalizer::console_status_led(frame, effects.enabled && effects.limiter);
                        let labels = [
                            text(language, Key::EffectsOff),
                            text(language, Key::EffectsOn),
                        ];
                        let mut index = usize::from(effects.limiter);
                        if kit::segmented(frame, "settings-sfx-limiter", &mut index, &labels) {
                            mutations.limiter = Some(index == 1);
                        }
                    });
                },
            );
        },
    );

    // Card 3: Time-Stretch Engine (Playback Speed + Music / Speech / Tape).
    section(
        frame,
        app_icons,
        Glyph::Speed,
        text(language, Key::SfxTimeStretchTitle),
        text(language, Key::SfxTimeStretchDesc),
        |frame| {
            row(
                frame,
                app_icons,
                Glyph::Clock,
                text(language, Key::PlaybackSpeed),
                text(language, Key::PlaybackSpeedDesc),
                compact,
                |frame| {
                    let labels = ["0.5×", "0.75×", "1×", "1.25×", "1.5×", "2×"];
                    let mut index = PlaybackSpeed::ALL
                        .iter()
                        .position(|&s| s == app.playback_speed)
                        .unwrap_or(2);
                    if kit::segmented(frame, "settings-sfx-speed", &mut index, &labels)
                        && let Some(&speed) = PlaybackSpeed::ALL.get(index)
                    {
                        app.set_playback_speed(speed);
                    }
                },
            );
            row(
                frame,
                app_icons,
                Glyph::Speed,
                text(language, Key::TimeStretchMode),
                text(language, Key::TimeStretchModeDesc),
                compact,
                |frame| {
                    let labels = [
                        text(language, Key::StretchModeMusic),
                        text(language, Key::StretchModeSpeech),
                        text(language, Key::StretchModeTape),
                    ];
                    let mut index = match app.time_stretch_mode {
                        TimeStretchMode::Music => 0,
                        TimeStretchMode::Speech => 1,
                        TimeStretchMode::Tape => 2,
                    };
                    if kit::segmented(frame, "settings-sfx-stretch-mode", &mut index, &labels) {
                        app.set_time_stretch_mode(match index {
                            1 => TimeStretchMode::Speech,
                            2 => TimeStretchMode::Tape,
                            _ => TimeStretchMode::Music,
                        });
                    }
                },
            );
        },
    );

    mutations.apply(app);
}

fn interface_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    row(
        frame,
        app_icons,
        Glyph::Sun,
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
        app_icons,
        Glyph::Globe,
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
        app_icons,
        Glyph::Grid,
        text(language, Key::PlaylistDisplayStyle),
        text(language, Key::PlaylistDisplayStyleDesc),
        compact,
        |frame| {
            let labels = [
                text(language, Key::ListView),
                text(language, Key::CoverView),
            ];
            let mut index = match app.playlist_display() {
                PlaylistDisplay::List => 0,
                PlaylistDisplay::Covers => 1,
            };
            if kit::segmented(frame, "settings-playlist-display", &mut index, &labels) {
                app.set_playlist_display(if index == 1 {
                    PlaylistDisplay::Covers
                } else {
                    PlaylistDisplay::List
                });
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
            let track_unit = if track_count == 1 { "track" } else { "tracks" };
            format!("{folders_num} {folder_unit}  ·  {tracks_num} {track_unit}")
        }
        Language::SimplifiedChinese => {
            format!("{folders_num} 个文件夹  ·  {tracks_num} 首曲目")
        }
    }
}

fn format_lyrics_desc(coverage: Option<(usize, usize)>, language: Language) -> String {
    let base = text(language, Key::TimedLyricsDesc);
    let Some((matched, total)) = coverage else {
        return base.to_string();
    };
    if total == 0 {
        return base.to_string();
    }
    let matched_s = format_count(matched);
    let total_s = format_count(total);
    match language {
        Language::English => format!("{base}  ·  {matched_s} / {total_s} matched"),
        Language::SimplifiedChinese => format!("{base}  ·  已匹配 {matched_s} / {total_s} 首"),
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
    library_folders_card(app, frame, app_icons, compact, language);
    library_scanning_card(app, frame, app_icons, compact, language);
    library_lyrics_and_formats_card(app, frame, app_icons, compact, language);
}

fn library_folders_card(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    compact: bool,
    language: Language,
) {
    let p = palette();
    let folders_summary =
        format_folders_summary(app.library_roots().len(), app.tracks().len(), language);
    let mut add_folder = false;
    let mut add_files = false;
    let mut render_actions = |frame: &mut Frame| {
        frame.row().gap(space::SM).items_center().show(|frame| {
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
        frame.row().gap(space::MD).items_center().show(|frame| {
            icon_well(frame, app_icons, Glyph::Folder);
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                frame
                    .text(text(language, Key::MonitoredFolders))
                    .size(type_scale::HEADLINE)
                    .weight(650.0)
                    .color(p.text)
                    .show();
                kit::text_clip(
                    frame,
                    &folders_summary,
                    type_scale::CAPTION,
                    p.text_secondary,
                );
            });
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
        && let Some(uri) = optics_window::pick_folder(Some(text(language, Key::AddMusicFolder)))
    {
        app.add_music_folder_by_uri(&uri);
    }
    if add_files && let Ok(uris) = optics_window::pick_files(Some(text(language, Key::AddFile))) {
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
    section(
        frame,
        app_icons,
        Glyph::Refresh,
        text(language, Key::ScanPolicy),
        text(language, Key::ScanningSectionDesc),
        |frame| {
            row(
                frame,
                app_icons,
                Glyph::Clock,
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
                app_icons,
                Glyph::Drive,
                text(language, Key::ManualRescan),
                text(language, Key::ManualRescanDesc),
                compact,
                |frame| {
                    let label = if app.scanning {
                        text(language, Key::Scanning)
                    } else {
                        text(language, Key::RescanLibrary)
                    };
                    if kit::button_sm(
                        frame,
                        "settings-rescan",
                        label,
                        Some(app_icons.get(Glyph::Refresh)),
                        if app.scanning {
                            Tone::Active
                        } else {
                            Tone::Filled
                        },
                    )
                    .clicked
                        && !app.scanning
                    {
                        app.rescan_library();
                    }
                },
            );
        },
    );
}

fn library_lyrics_and_formats_card(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    compact: bool,
    language: Language,
) {
    let p = palette();
    let lyrics_desc = format_lyrics_desc(app.lyrics_coverage(), language);
    section(
        frame,
        app_icons,
        Glyph::DiscPlay,
        text(language, Key::LyricsAndFormats),
        text(language, Key::LyricsAndFormatsDesc),
        |frame| {
            row(
                frame,
                app_icons,
                Glyph::Lyrics,
                text(language, Key::TimedLyricsTitle),
                &lyrics_desc,
                compact,
                |frame| {
                    frame.row().gap(space::XS).items_center().show(|frame| {
                        kit::chip(frame, "W3C TTML", None, p.accent_ink, p.accent_soft);
                        kit::chip(
                            frame,
                            text(language, Key::LyricsCapabilitySyllable),
                            None,
                            p.text_secondary,
                            p.surface_control,
                        );
                        kit::chip(
                            frame,
                            text(language, Key::LyricsCapabilityTranslation),
                            None,
                            p.text_secondary,
                            p.surface_control,
                        );
                    });
                },
            );
            row(
                frame,
                app_icons,
                Glyph::Waveform,
                text(language, Key::AudioDecodersTitle),
                text(language, Key::AudioDecodersDesc),
                compact,
                |frame| {
                    folders::format_chip_pills(frame, compact);
                },
            );
        },
    );
}

fn system_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let p = palette();
    frame
        .row()
        .gap(space::MD)
        .padding(space::MD)
        .items_center()
        .bg(p.accent_soft)
        .corner_radii(radius::MD)
        .show(|frame| {
            kit::glyph(
                frame,
                app_icons.get(Glyph::Check),
                icon_size::MD,
                p.accent_ink,
            );
            frame
                .text(text(language, Key::PrivacyGuarantee))
                .size(type_scale::LABEL)
                .color(p.text)
                .wrap(true)
                .max_width((inner_width - 96.0).max(200.0))
                .show();
        });

    let paths = [
        (Key::ConfigFile, app.config_path().to_path_buf()),
        (Key::StateFile, app.state_path().to_path_buf()),
        (Key::FavoritesFile, app.user_data_path().to_path_buf()),
        (Key::CatalogFile, app.catalog_path().to_path_buf()),
    ];
    let mut copied = None;
    frame
        .column()
        .gap(space::XXS)
        .padding(space::XS)
        .cross(Align::Stretch)
        .bg(p.surface_sunken)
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
                            kit::text_clip(frame, &detail, type_scale::CAPTION, p.text_tertiary);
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

    let specs = [
        (
            text(language, Key::AudioEngine),
            text(language, Key::EngineAudioSpec),
        ),
        (
            text(language, Key::GraphicsStack),
            text(language, Key::EngineGraphicsSpec),
        ),
        (
            text(language, Key::StorageBackend),
            text(language, Key::EngineStorageSpec),
        ),
        (
            text(language, Key::PrivacyModel),
            text(language, Key::PureLocal),
        ),
    ];
    let compact = inner_width < COMPACT_SETTINGS_WIDTH;
    frame
        .column()
        .gap(space::SM)
        .padding(space::MD)
        .cross(Align::Stretch)
        .bg(p.surface_sunken)
        .corner_radii(radius::MD)
        .show(|frame| {
            kit::text_strong(
                frame,
                text(language, Key::EngineSpecs),
                type_scale::LABEL,
                p.text,
            );
            for (title, value) in specs {
                frame.row().gap(space::SM).items_center().show(|frame| {
                    frame
                        .text(title)
                        .size(type_scale::CAPTION)
                        .color(p.text_secondary)
                        .width(130.0)
                        .show();
                    kit::text_clip(frame, value, type_scale::CAPTION, p.text);
                });
            }
        });

    let mut reset_defaults = false;
    row(
        frame,
        app_icons,
        Glyph::RotateCcw,
        text(language, Key::ResetDefaults),
        text(language, Key::ResetDefaultsDesc),
        compact,
        |frame| {
            if kit::button_sm(
                frame,
                "btn-reset-defaults",
                text(language, Key::ResetDefaults),
                Some(app_icons.get(Glyph::RotateCcw)),
                Tone::Filled,
            )
            .clicked
            {
                reset_defaults = true;
            }
        },
    );
    if reset_defaults {
        app.volume = 0.72;
        app.apply_volume();
        app.set_playback_mode(PlaybackMode::Sequential);
        app.set_playback_speed(PlaybackSpeed::NORMAL);
        app.set_time_stretch_mode(TimeStretchMode::Music);
        app.reset_audio_effects();
        app.set_playlist_display(PlaylistDisplay::List);
        app.set_toast(text(language, Key::DefaultsRestored).to_string(), false);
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
    fn lyrics_desc_appends_coverage_when_library_is_non_empty() {
        let base_en = text(Language::English, Key::TimedLyricsDesc);
        assert_eq!(format_lyrics_desc(None, Language::English), base_en);
        assert_eq!(format_lyrics_desc(Some((0, 0)), Language::English), base_en);
        assert_eq!(
            format_lyrics_desc(Some((12, 1_977)), Language::English),
            format!("{base_en}  ·  12 / 1,977 matched")
        );
        let base_zh = text(Language::SimplifiedChinese, Key::TimedLyricsDesc);
        assert_eq!(
            format_lyrics_desc(Some((12, 1_977)), Language::SimplifiedChinese),
            format!("{base_zh}  ·  已匹配 12 / 1,977 首")
        );
    }
}
