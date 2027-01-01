use super::*;
use std::path::Path;
use wavora_fonts::{Catalog, Source, Typography};

const PAGE: usize = 5;

fn label(source: &Source, picker: &fonts::Picker, language: Language) -> String {
    match source {
        Source::Interface => text(language, Key::FontInherit).into(),
        Source::System => text(language, Key::FollowSystem).into(),
        Source::Bundled => "Noto Sans SC".into(),
        Source::Display => "Cormorant Garamond".into(),
        Source::Installed(name) => picker
            .installed
            .iter()
            .find(|(s, _)| s == source)
            .map_or_else(|| name.clone(), |(_, label)| label.clone()),
        Source::Imported { digest, index } => picker
            .imports
            .iter()
            .find(|(s, _)| s == source)
            .map_or_else(
                || format!("{} · {index}", digest.chars().take(8).collect::<String>()),
                |(_, name)| name.clone(),
            ),
    }
}

fn role(prefs: &mut Typography, index: usize) -> &mut Source {
    match index {
        0 => &mut prefs.interface,
        1 => &mut prefs.lyrics,
        _ => &mut prefs.stage,
    }
}

fn remove(prefs: &mut Typography, digest: &str) {
    let mut defaults = Typography::default();
    for i in 0..3 {
        let selected = role(prefs, i);
        if matches!(selected, Source::Imported { digest: id, .. } if id == digest) {
            *selected = role(&mut defaults, i).clone();
        }
    }
}

pub(super) fn show(
    fonts: &mut fonts::WindowFonts,
    app: &mut App,
    frame: &mut Frame,
    icons: &Icons,
    width: f32,
    language: Language,
) {
    let t = |k| text(language, k);
    let mut prefs = app.typography().clone();
    let picker = fonts.picker.get_or_insert_with(|| fonts::Picker::new(app));
    if picker
        .loading
        .as_ref()
        .is_some_and(std::thread::JoinHandle::is_finished)
        && let Some(job) = picker.loading.take()
        && let Ok((catalog, list)) = job.join()
    {
        picker.catalog = catalog;
        picker.installed = list;
        kit::mark_frame_dirty();
    }
    if picker.loading.is_some() {
        kit::mark_animation_pending();
    }
    if !picker.scanned
        && [&prefs.interface, &prefs.lyrics, &prefs.stage]
            .iter()
            .any(|s| matches!(s, Source::Imported { .. }))
        && picker.open.is_none()
    {
        picker.imports = picker.catalog.imports();
        picker.scanned = true;
    }
    if picker.installed.is_empty()
        && picker.loading.is_none()
        && [&prefs.interface, &prefs.lyrics, &prefs.stage]
            .iter()
            .any(|s| matches!(s, Source::Installed(_)))
    {
        let mut catalog = Catalog::new(app.fonts_dir());
        picker.loading = Some(std::thread::spawn(move || {
            let list = catalog.installed();
            (catalog, list)
        }));
        kit::mark_animation_pending();
    }
    kit::card(frame, |frame| {
        frame.row().gap(space::SM).items_center().show(|frame| {
            section_heading(frame, t(Key::Typography), t(Key::TypographyDesc));
            if kit::button_sm(
                frame,
                "reset-fonts",
                t(Key::ResetToDefault),
                None,
                Tone::Ghost,
            )
            .clicked
            {
                prefs = Typography::default();
                picker.open = None;
            }
        });
        if fonts.missing || fonts.registry.failed {
            kit::text(
                frame,
                t(Key::FontMissing),
                type_scale::CAPTION,
                palette().text_secondary,
            );
        }
        let roles = fonts::roles();
        let lyrics_size = type_scale::TITLE * roles.scale
            / (f32::from(app.typography().interface_percent) / 100.);
        let p = palette();
        frame
            .column()
            .gap(space::XS)
            .padding(space::LG)
            .cross(Align::Stretch)
            .bg(p.surface_sunken)
            .corner_radii(radius::MD)
            .show(|frame| {
                kit::text_clip(
                    frame,
                    t(Key::FontPreview),
                    type_scale::CAPTION,
                    p.text_secondary,
                );
                frame
                    .text(t(Key::StagePreview))
                    .family(roles.stage)
                    .size(type_scale::DISPLAY)
                    .color(p.text)
                    .ellipsis()
                    .show();
                frame
                    .text(t(Key::LyricsPreview))
                    .family(roles.lyrics)
                    .size(lyrics_size)
                    .color(p.text)
                    .ellipsis()
                    .show();
            });
        for (index, key) in [Key::UiFont, Key::LyricsFont, Key::StageFont]
            .into_iter()
            .enumerate()
        {
            frame.push_id(t(key));
            let name = label(role(&mut prefs, index), picker, language);
            row(frame, t(key), &name, false, |frame| {
                let open = picker.open == Some(index);
                if kit::button_sm(
                    frame,
                    "choose",
                    if open {
                        t(Key::Cancel)
                    } else {
                        t(Key::FontChoose)
                    },
                    None,
                    Tone::Filled,
                )
                .clicked
                {
                    picker.open = (!open).then_some(index);
                    picker.page = 0;
                    picker.query.set("");
                    picker.removing = None;
                    if !open {
                        if !picker.scanned {
                            picker.imports = picker.catalog.imports();
                            picker.scanned = true;
                        }
                        if picker.installed.is_empty() && picker.loading.is_none() {
                            let mut catalog = Catalog::new(app.fonts_dir());
                            picker.loading = Some(std::thread::spawn(move || {
                                let list = catalog.installed();
                                (catalog, list)
                            }));
                        }
                    }
                    kit::mark_frame_dirty();
                }
            });
            if picker.open == Some(index) {
                choices_list(
                    picker, app, frame, icons, width, language, &mut prefs, index,
                );
            }
            frame.pop_id();
        }
        for (key, pct, step) in [
            (Key::UiSize, &mut prefs.interface_percent, 5),
            (Key::LyricsSize, &mut prefs.lyrics_percent, 10),
        ] {
            let values = [100 - 2 * step, 100 - step, 100, 100 + step, 100 + 2 * step];
            let names = values.map(|n| format!("{n}%"));
            let mut selected = values.iter().position(|n| n == pct).unwrap_or(2);
            row(frame, t(key), "", width < COMPACT_SETTINGS_WIDTH, |frame| {
                if kit::segmented(
                    frame,
                    t(key),
                    &mut selected,
                    &names.each_ref().map(String::as_str),
                ) {
                    *pct = values[selected];
                }
            });
        }
    });
    if &prefs != app.typography() {
        app.set_typography(prefs);
        kit::mark_frame_dirty();
    }
}

fn choices_list(
    picker: &mut fonts::Picker,
    app: &mut App,
    frame: &mut Frame,
    icons: &Icons,
    width: f32,
    language: Language,
    prefs: &mut Typography,
    index: usize,
) {
    let t = |k| text(language, k);
    if picker.loading.is_some() {
        kit::text(
            frame,
            t(Key::FontLoading),
            type_scale::CAPTION,
            palette().text_secondary,
        );
    }
    if kit::button_sm(frame, "import", t(Key::FontImport), None, Tone::Filled).clicked
        && let Some(path) = portico_app::window::pick_file(Some(t(Key::FontImport)))
            .and_then(|uri| portico_app::window::file_uri_to_path(&uri))
    {
        match picker.catalog.import(Path::new(&path)) {
            Ok(faces) => {
                picker.imported = true;
                picker.imports = picker.catalog.imports();
                picker.query.set("");
                picker.page = 0;
                *role(prefs, index) = faces[0].0.clone();
                picker.open = None;
                kit::mark_frame_dirty();
                return;
            }
            Err(_) => app.set_toast(t(Key::FontError).into(), true),
        }
    }
    let old = picker.query.as_str().into_owned();
    let search = kit::search_field(
        frame,
        "font-search",
        &mut picker.query,
        t(Key::FontSearch),
        t(Key::ClearSearch),
        icons,
        width - kit::CARD_PADDING * 2.,
    );
    app.text_input_focused |= search.focused;
    if old != picker.query.as_str() {
        picker.page = 0;
        picker.removing = None;
    }
    let needle = picker.query.as_str().to_lowercase();
    let selected = role(prefs, index).clone();
    let has_bundled = wavora_fonts::Face::has_bundled();
    let has_display = wavora_fonts::Face::has_display();
    let builtins = [
        Source::Interface,
        Source::Bundled,
        Source::Display,
        Source::System,
    ]
    .into_iter()
    .filter(|s| match s {
        Source::Interface => index != 0,
        Source::Bundled => has_bundled || selected == Source::Bundled,
        Source::Display => has_display || selected == Source::Display,
        _ => true,
    })
    .map(|s| {
        let name = label(&s, picker, language);
        (s, name)
    })
    .collect::<Vec<_>>();
    let rows: Vec<_> = builtins
        .iter()
        .chain(&picker.imports)
        .chain(&picker.installed)
        .filter(|(source, name)| {
            needle.is_empty()
                || name.to_lowercase().contains(&needle)
                || matches!(source, Source::Installed(ps) if ps.to_lowercase().contains(&needle))
        })
        .collect();
    let pages = rows.len().div_ceil(PAGE).max(1);
    picker.page = picker.page.min(pages - 1);
    if rows.is_empty() {
        kit::text(
            frame,
            t(Key::FontNone),
            type_scale::BODY,
            palette().text_secondary,
        );
    }
    let mut deletion = None;
    for (offset, (source, name)) in rows
        .into_iter()
        .skip(picker.page * PAGE)
        .take(PAGE)
        .enumerate()
    {
        frame.push_id(&format!("face-{}-{offset}", picker.page));
        let imported = matches!(source, Source::Imported { .. });
        let description = if imported { t(Key::FontCopy) } else { "" };
        row(
            frame,
            name,
            description,
            width < COMPACT_SETTINGS_WIDTH,
            |frame| {
                let tone = if role(prefs, index) == source {
                    Tone::Active
                } else {
                    Tone::Filled
                };
                if kit::button_sm(frame, "select", t(Key::FontChoose), None, tone).clicked {
                    *role(prefs, index) = source.clone();
                    picker.open = None;
                    kit::mark_frame_dirty();
                }
                if let Source::Imported { digest, .. } = source {
                    let confirm = picker.removing.as_ref() == Some(digest);
                    if kit::button_sm(
                        frame,
                        "delete",
                        t(if confirm {
                            Key::FontConfirm
                        } else {
                            Key::FontRemove
                        }),
                        None,
                        Tone::Danger,
                    )
                    .clicked
                    {
                        if confirm {
                            deletion = Some(digest.clone());
                        } else {
                            picker.removing = Some(digest.clone());
                        }
                    }
                }
            },
        );
        frame.pop_id();
    }
    if let Some(id) = deletion {
        if picker.catalog.remove(&id).is_ok() {
            remove(prefs, &id);
            picker.imports = picker.catalog.imports();
        } else {
            app.set_toast(t(Key::FontError).into(), true);
        }
        picker.removing = None;
        kit::mark_frame_dirty();
    }
    if pages > 1 {
        frame.row().gap(space::SM).items_center().show(|frame| {
            if kit::button_sm_enabled(
                frame,
                "prev",
                t(Key::FontPrev),
                None,
                Tone::Ghost,
                picker.page > 0,
            )
            .clicked
            {
                picker.page = picker.page.saturating_sub(1);
                picker.removing = None;
                kit::mark_frame_dirty();
            }
            kit::text(
                frame,
                &format!("{} / {pages}", picker.page + 1),
                type_scale::LABEL,
                palette().text,
            );
            if kit::button_sm_enabled(
                frame,
                "next",
                t(Key::FontNext),
                None,
                Tone::Ghost,
                picker.page + 1 < pages,
            )
            .clicked
            {
                picker.page += 1;
                picker.removing = None;
                kit::mark_frame_dirty();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typography_removing_a_collection_resets_only_affected_roles() {
        let imported = |index| Source::Imported {
            digest: "a".repeat(64),
            index,
        };
        let mut prefs = Typography {
            interface: imported(0),
            lyrics: Source::System,
            stage: imported(1),
            ..Typography::default()
        };
        remove(&mut prefs, &"a".repeat(64));
        assert_eq!(
            prefs,
            Typography {
                lyrics: Source::System,
                ..Typography::default()
            }
        );
    }
}
