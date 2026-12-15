//! Settings: grouped cards of labelled rows, one control per row.

use super::kit::{self, Tone};
use super::*;
use wavora_app::AppearancePreference;

/// Renders the settings page.
pub(super) fn settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
) {
    let p = palette();
    let subtitle = format!(
        "v{}  ·  {}",
        env!("CARGO_PKG_VERSION"),
        text(language, Key::PureLocal)
    );
    kit::page_header(
        frame,
        text(language, Key::Settings),
        Some(&subtitle),
        |_| {},
    );

    let category_labels = [
        text(language, Key::SettingsAll),
        text(language, Key::SettingsPlayback),
        text(language, Key::Interface),
        text(language, Key::SettingsLibrary),
        text(language, Key::SettingsSystem),
    ];
    let mut category = match app.settings_category {
        SettingsCategory::All => 0,
        SettingsCategory::Playback => 1,
        SettingsCategory::Visuals => 2,
        SettingsCategory::Library => 3,
        SettingsCategory::System => 4,
    };
    if frame.segmented("settings-category-rail", &mut category, &category_labels) {
        app.set_settings_category(match category {
            1 => SettingsCategory::Playback,
            2 => SettingsCategory::Visuals,
            3 => SettingsCategory::Library,
            4 => SettingsCategory::System,
            _ => SettingsCategory::All,
        });
    }

    let inner_width = (width - space::SM).max(280.0);
    frame.size_next(width, (height - 128.0).max(120.0));
    frame.scroll("settings-scroll", |frame| {
        frame
            .column()
            .width(inner_width)
            .gap(space::LG)
            .cross(Align::Stretch)
            .show(|frame| {
                let current = app.settings_category;
                let shows = |category| current == SettingsCategory::All || current == category;
                if shows(SettingsCategory::Playback) {
                    section(
                        frame,
                        app_icons,
                        Glyph::VolumeHigh,
                        text(language, Key::SettingsPlayback),
                        text(language, Key::PlaybackSectionDesc),
                        |frame| playback_settings(app, frame, app_icons, inner_width, language),
                    );
                }
                if shows(SettingsCategory::Visuals) {
                    section(
                        frame,
                        app_icons,
                        Glyph::Palette,
                        text(language, Key::Interface),
                        text(language, Key::VisualsSectionDesc),
                        |frame| interface_settings(app, frame, app_icons, inner_width, language),
                    );
                }
                if shows(SettingsCategory::Library) {
                    section(
                        frame,
                        app_icons,
                        Glyph::Folder,
                        text(language, Key::SettingsLibrary),
                        text(language, Key::LibrarySectionDesc),
                        |frame| library_settings(app, frame, app_icons, language),
                    );
                }
                if shows(SettingsCategory::System) {
                    section(
                        frame,
                        app_icons,
                        Glyph::Drive,
                        text(language, Key::SettingsSystem),
                        text(language, Key::SystemSectionDesc),
                        |frame| system_settings(app, frame, app_icons, inner_width, language),
                    );
                }
                frame.spacer(space::SM);
                let _ = p;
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

/// One labelled settings row with a trailing control.
fn row(
    frame: &mut Frame,
    app_icons: &Icons,
    glyph: Glyph,
    title: &str,
    description: &str,
    control: impl FnOnce(&mut Frame),
) {
    let p = palette();
    frame
        .row()
        .gap(space::MD)
        .padding_xy(space::MD, space::MD)
        .items_center()
        .bg(p.surface_sunken)
        .corner_radii(radius::MD)
        .show(|frame| {
            kit::glyph(frame, app_icons.get(glyph), icon_size::MD, p.text_secondary);
            frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                kit::text_strong(frame, title, type_scale::LABEL, p.text);
                kit::text_clip(frame, description, type_scale::CAPTION, p.text_secondary);
            });
            control(frame);
        });
}

fn playback_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let p = palette();
    let volume_glyph = if app.volume <= 0.001 {
        Glyph::VolumeMute
    } else if app.volume < 0.5 {
        Glyph::VolumeLow
    } else {
        Glyph::VolumeHigh
    };
    row(
        frame,
        app_icons,
        volume_glyph,
        text(language, Key::DefaultVolume),
        text(language, Key::DefaultVolumeDesc),
        |frame| {
            let slider_width = if inner_width > 560.0 { 180.0 } else { 120.0 };
            frame.size_next(slider_width, 20.0);
            let theme = frame.theme().with_slider_fill_color(p.accent);
            if with_theme(frame, theme, |frame| {
                frame.slider("##settings-volume-slider", &mut app.volume, 0.0, 1.0)
            }) {
                app.apply_volume();
            }
            let percent = (app.volume * 100.0).round() as u32;
            frame.row().width(44.0).items_center().show(|frame| {
                kit::fill(frame);
                kit::text(
                    frame,
                    &format!("{percent}%"),
                    type_scale::CAPTION,
                    p.text_secondary,
                );
            });
        },
    );

    row(
        frame,
        app_icons,
        Glyph::Repeat,
        text(language, Key::PlaybackMode),
        text(language, Key::PlaybackModeDesc),
        |frame| {
            let labels = [
                text(language, Key::Sequential),
                text(language, Key::RepeatOne),
                text(language, Key::Shuffle),
            ];
            let mut index = match app.playback_mode {
                PlaybackMode::Sequential => 0,
                PlaybackMode::RepeatOne => 1,
                PlaybackMode::Shuffle => 2,
            };
            if frame.segmented("settings-playback-mode", &mut index, &labels) {
                app.set_playback_mode(match index {
                    1 => PlaybackMode::RepeatOne,
                    2 => PlaybackMode::Shuffle,
                    _ => PlaybackMode::Sequential,
                });
            }
        },
    );

    row(
        frame,
        app_icons,
        Glyph::Speed,
        text(language, Key::PlaybackSpeed),
        text(language, Key::PlaybackSpeedDesc),
        |frame| {
            let presets = [
                (PlaybackSpeed::HALF, "0.5×"),
                (PlaybackSpeed::THREE_QUARTERS, "0.75×"),
                (PlaybackSpeed::NORMAL, "1×"),
                (PlaybackSpeed::ONE_AND_QUARTER, "1.25×"),
                (PlaybackSpeed::ONE_AND_HALF, "1.5×"),
                (PlaybackSpeed::DOUBLE, "2×"),
            ];
            let mut index = presets
                .iter()
                .position(|(speed, _)| *speed == app.playback_speed)
                .unwrap_or(2);
            let labels: Vec<&str> = presets.iter().map(|(_, label)| *label).collect();
            if frame.segmented("settings-playback-speed", &mut index, &labels)
                && let Some((speed, _)) = presets.get(index)
            {
                app.set_playback_speed(*speed);
            }
        },
    );
}

fn interface_settings(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    inner_width: f32,
    language: Language,
) {
    let p = palette();
    row(
        frame,
        app_icons,
        Glyph::Sun,
        text(language, Key::Appearance),
        text(language, Key::AppearanceDesc),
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
            if frame.segmented("settings-appearance", &mut index, &labels) {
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
            if frame.segmented("settings-language", &mut index, &labels) {
                app.set_language_preference(match index {
                    1 => LanguagePreference::English,
                    2 => LanguagePreference::SimplifiedChinese,
                    _ => LanguagePreference::System,
                });
            }
        },
    );

    // Accent: each visual theme lends the interface its accent colour.
    frame
        .column()
        .gap(space::SM)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .gap(space::MD)
                .padding_xy(space::MD, 0.0)
                .items_center()
                .show(|frame| {
                    kit::glyph(
                        frame,
                        app_icons.get(Glyph::Palette),
                        icon_size::MD,
                        p.text_secondary,
                    );
                    frame.column().flex(1.0).gap(space::XXS).show(|frame| {
                        kit::text_strong(
                            frame,
                            text(language, Key::SubjectEffect),
                            type_scale::LABEL,
                            p.text,
                        );
                        kit::text_clip(
                            frame,
                            text(language, Key::VisualDescription),
                            type_scale::CAPTION,
                            p.text_secondary,
                        );
                    });
                });
            let themes = visual_themes();
            let active = app.visual_stage.theme % themes.len();
            let (columns, item_width) =
                kit::columns_for(inner_width - space::LG * 2.0, 150.0, space::SM, 4);
            let indices: Vec<usize> = (0..themes.len()).collect();
            for chunk in indices.chunks(columns) {
                frame.row().gap(space::SM).show(|frame| {
                    for &index in chunk {
                        let selected = index == active;
                        let accent = themes[index].preset().accent;
                        let copy = visual_theme_text(language, index);
                        let id = format!("theme-card-{index}");
                        let (response, ()) = frame
                            .row()
                            .id_label(&id, copy.name)
                            .width(item_width)
                            .height(control::MD)
                            .padding_xy(space::MD, 0.0)
                            .gap(space::SM)
                            .items_center()
                            .bg(if selected {
                                p.surface_selected
                            } else {
                                p.surface_sunken
                            })
                            .corner_radii(radius::MD)
                            .show(|frame| {
                                frame
                                    .row()
                                    .width(14.0)
                                    .height(14.0)
                                    .bg(Color::rgba(accent[0], accent[1], accent[2], 255))
                                    .corner_radii(radius::PILL)
                                    .show(|_| {});
                                frame
                                    .text(copy.name)
                                    .size(type_scale::CAPTION)
                                    .weight(if selected { 650.0 } else { 500.0 })
                                    .color(if selected { p.text } else { p.text_secondary })
                                    .flex(1.0)
                                    .ellipsis()
                                    .show();
                                if selected {
                                    kit::glyph(frame, app_icons.get(Glyph::Check), 14.0, p.text);
                                }
                            });
                        if response.clicked && !selected {
                            app.apply_visual_theme(index);
                        }
                    }
                });
            }
        });

    row(
        frame,
        app_icons,
        Glyph::Grid,
        text(language, Key::PlaylistDisplayStyle),
        text(language, Key::PlaylistDisplayStyleDesc),
        |frame| {
            let labels = [
                text(language, Key::ListView),
                text(language, Key::CoverView),
            ];
            let mut index = match app.playlist_display() {
                PlaylistDisplay::List => 0,
                PlaylistDisplay::Covers => 1,
            };
            if frame.segmented("settings-playlist-display", &mut index, &labels) {
                app.set_playlist_display(if index == 1 {
                    PlaylistDisplay::Covers
                } else {
                    PlaylistDisplay::List
                });
            }
        },
    );

    row(
        frame,
        app_icons,
        Glyph::Pause,
        text(language, Key::LazyVisuals),
        text(language, Key::LazyVisualsDesc),
        |frame| {
            let mut lazy = app.lazy_visuals();
            frame.size_next(44.0, 24.0);
            if frame.switch("##settings-lazy-visuals", &mut lazy) {
                app.set_lazy_visuals(lazy);
            }
        },
    );

    row(
        frame,
        app_icons,
        Glyph::Stage,
        text(language, Key::OpenFineTune),
        text(language, Key::OpenFineTuneDesc),
        |frame| {
            if kit::button(
                frame,
                "settings-open-stage",
                text(language, Key::OpenVisualStage),
                None,
                Tone::Primary,
            )
            .clicked
            {
                app.view = View::Visuals;
                app.visual_controls_open = true;
            }
        },
    );
}

fn library_settings(app: &mut App, frame: &mut Frame, app_icons: &Icons, language: Language) {
    let folders = format!(
        "{} {}",
        app.library_roots().len(),
        text(language, Key::MusicFolders)
    );
    row(
        frame,
        app_icons,
        Glyph::Folder,
        text(language, Key::MonitoredFolders),
        &folders,
        |frame| {
            if kit::button(
                frame,
                "settings-open-folders",
                text(language, Key::Folders),
                Some(app_icons.get(Glyph::ChevronRight)),
                Tone::Filled,
            )
            .clicked
            {
                app.view = View::Folders;
            }
        },
    );
    row(
        frame,
        app_icons,
        Glyph::Refresh,
        text(language, Key::ScanPolicy),
        text(language, Key::RescanLibraryHint),
        |frame| {
            let labels = [
                text(language, Key::ScanPolicyStartup),
                text(language, Key::ScanPolicyManual),
            ];
            let mut index = match app.scan_policy() {
                ScanPolicy::Startup => 0,
                ScanPolicy::Manual => 1,
            };
            if frame.segmented("settings-scan-policy", &mut index, &labels) {
                app.set_scan_policy(if index == 1 {
                    ScanPolicy::Manual
                } else {
                    ScanPolicy::Startup
                });
            }
            let label = if app.scanning {
                text(language, Key::Scanning)
            } else {
                text(language, Key::RescanLibrary)
            };
            if kit::button(
                frame,
                "settings-rescan",
                label,
                None,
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
    for (key, path) in &paths {
        let path_str = path.display().to_string();
        let detail = format!("{}  ·  {}", format_file_size(path), path_str);
        frame.push_id(text(language, *key));
        row(
            frame,
            app_icons,
            Glyph::Drive,
            text(language, *key),
            &detail,
            |frame| {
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
            },
        );
        frame.pop_id();
    }
    if let Some(path) = copied {
        frame.copy(&path);
        app.set_toast(text(language, Key::PathCopied).to_string(), false);
    }

    let specs = [
        (
            text(language, Key::AudioEngine),
            "Symphonia (FLAC, MP3, WAV, ALAC, OGG, AAC)",
        ),
        (
            text(language, Key::GraphicsStack),
            "Optics (window · immediate UI · GFX canvas)",
        ),
        (
            text(language, Key::StorageBackend),
            "SQLite catalogue · atomic JSON state",
        ),
        (
            text(language, Key::PrivacyModel),
            text(language, Key::PureLocal),
        ),
    ];
    frame
        .column()
        .gap(space::SM)
        .padding(space::MD)
        .cross(Align::Stretch)
        .bg(p.surface_sunken)
        .corner_radii(radius::MD)
        .show(|frame| {
            frame.row().gap(space::SM).items_center().show(|frame| {
                kit::text_strong(
                    frame,
                    text(language, Key::EngineSpecs),
                    type_scale::LABEL,
                    p.text,
                );
                kit::fill(frame);
                if kit::button(
                    frame,
                    "btn-reset-defaults",
                    text(language, Key::ResetDefaults),
                    Some(app_icons.get(Glyph::Refresh)),
                    Tone::Ghost,
                )
                .clicked
                {
                    app.volume = 0.72;
                    app.apply_volume();
                    app.set_playback_mode(PlaybackMode::Sequential);
                    app.set_playback_speed(PlaybackSpeed::NORMAL);
                    app.set_playlist_display(PlaylistDisplay::List);
                    app.set_lazy_visuals(false);
                    app.set_toast(text(language, Key::DefaultsRestored).to_string(), false);
                }
            });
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
