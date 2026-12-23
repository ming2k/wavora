//! VFX Studio page (embedded in Settings → VFX and standalone Visual Stage) —
//! ADR-0009 Borderless Tonal UI around a dedicated GPU VFX viewport port
//! (ADR-0010 & ADR-0011), with scrollable dropdown pack pickers and
//! self-explanatory descriptions for every setting.

use super::vfx_port::{
    VfxPortHost, VfxRecoveryAction, apply_vfx_recovery_action, vfx_failure_stage_label,
    vfx_viewport,
};
use super::*;
use wavora_app::{DEFAULT_AV_SYNC_OFFSET_MS, MAX_AV_SYNC_OFFSET_MS, MIN_AV_SYNC_OFFSET_MS};
use wavora_visuals::VisualTuning;
use wavora_visuals::vfx::{AudioConditioningConfig, VfxDiagnostic, VfxFailureStage};

const HEADER_HEIGHT: f32 = control::SM;
const INSPECTOR_WIDTH: f32 = 320.0;
const DROPDOWN_ROW_HEIGHT: f32 = 28.0;
const DROPDOWN_MAX_HEIGHT: f32 = 220.0;

pub(super) fn visuals(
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
    let pad = space::LG;
    let inner_w = (width - pad * 2.0).max(120.0);
    let inner_h = (height - pad * 2.0).max(160.0);
    let p = palette();
    let active_pack_name = stage_host
        .as_ref()
        .and_then(|(r, _, _)| r.vfx().active_pack().map(|pk| pk.manifest.name.clone()));
    let default_copy = builtin_theme_text(language);
    let title = active_pack_name.as_deref().unwrap_or(default_copy.name);
    let is_live = app.playback_state.is_playing();

    frame.size_next(width, height);
    frame
        .column()
        .width(width)
        .height(height)
        .padding(pad)
        .gap(space::MD)
        .cross(Align::Stretch)
        .show(|frame| {
            // Compact studio header: active effect name + live status.
            frame
                .row()
                .width(inner_w)
                .height(HEADER_HEIGHT)
                .gap(space::MD)
                .items_center()
                .show(|frame| {
                    frame
                        .text(title)
                        .size(type_scale::TITLE)
                        .weight(700.0)
                        .color(p.text)
                        .show();
                    frame
                        .text(if is_live {
                            text(language, Key::Live)
                        } else {
                            text(language, Key::WaitingForAudio)
                        })
                        .size(type_scale::CAPTION)
                        .color(p.text_secondary)
                        .show();
                });

            let studio_h = (inner_h - HEADER_HEIGHT - space::MD).max(160.0);
            vfx_studio(
                app, frame, app_icons, inner_w, studio_h, language, artwork, stage_host,
            );
        });
}

/// Embedded live VFX Studio: dedicated rounded VFX Viewport Port on the left
/// and always-visible tonal Controls Inspector on the right.
#[allow(clippy::too_many_arguments)]
pub(super) fn vfx_studio(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    artwork: Option<ArtworkTexture>,
    mut stage_host: Option<(
        &mut VisualRenderer,
        Option<&optics_gfx::Device>,
        &SharedVisualState,
    )>,
) {
    let gap = space::LG;
    let side_by_side = width >= 660.0;
    let (port_w, port_h, inspector_w, inspector_h) = if side_by_side {
        let inspector_w = (width * 0.38).clamp(260.0, INSPECTOR_WIDTH);
        (width - inspector_w - gap, height, inspector_w, height)
    } else {
        // On short windows shrink both panes together instead of overflowing
        // the shell with two independent minimum heights.
        let available = (height - gap).max(2.0);
        let inspector_h = (available * 0.48).clamp(200.0, 300.0).min(available * 0.6);
        (width, available - inspector_h, width, inspector_h)
    };

    frame.size_next(width, height);
    let panes = if side_by_side {
        frame.row()
    } else {
        frame.column()
    };
    panes
        .width(width)
        .height(height)
        .gap(gap)
        .cross(Align::Stretch)
        .show(|frame| {
            let port_host = stage_host
                .as_mut()
                .map(|(renderer, device, visuals)| VfxPortHost {
                    renderer,
                    device: *device,
                    visuals,
                    artwork,
                });
            vfx_viewport(app, frame, port_w, port_h, language, port_host);
            let vfx_mgr = stage_host
                .as_mut()
                .map(|(renderer, _, _)| renderer.vfx_mut());
            vfx_inspector(
                app,
                frame,
                app_icons,
                inspector_w,
                inspector_h,
                language,
                vfx_mgr,
            );
        });
}

fn is_zh(language: Language) -> bool {
    matches!(language, Language::SimplifiedChinese)
}

/// Scrollable settings card with a unified Visual Effect picker followed by
/// pack parameters and well-explained audio/render settings.
fn vfx_inspector(
    app: &mut App,
    frame: &mut Frame,
    app_icons: &Icons,
    width: f32,
    height: f32,
    language: Language,
    mut vfx: Option<&mut wavora_visuals::vfx::VfxManager>,
) {
    // Must cover the vertical scrollbar gutter so overflowing inspector controls
    // (sliders, segmented toggles, dropdown trigger) are never clipped on the right.
    const _: () = assert!(kit::CARD_PADDING >= crate::ui_widgets::SCROLLBAR_RESERVE);

    let p = palette();
    let zh = is_zh(language);
    let pad = kit::CARD_PADDING;
    let inner_w = (width - pad * 2.0).max(160.0);
    let builtin_copy = builtin_theme_text(language);

    // Snapshot pack metadata so closures never fight borrows.
    let all_packs: Vec<(String, String, String, bool)> = vfx
        .as_deref()
        .map(|m| {
            m.packs()
                .iter()
                .map(|pk| {
                    (
                        pk.manifest.id.clone(),
                        pk.manifest.name.clone(),
                        pk.manifest.description.clone(),
                        m.is_quarantined(&pk.manifest.id),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let diagnostics: Vec<VfxDiagnostic> = vfx
        .as_deref()
        .map(|m| m.diagnostics().to_vec())
        .unwrap_or_default();
    let active_failure = vfx
        .as_deref()
        .and_then(wavora_visuals::vfx::VfxManager::load_failure)
        .cloned();
    let active_uninstallable = vfx
        .as_deref()
        .and_then(wavora_visuals::vfx::VfxManager::active_pack)
        .is_some_and(wavora_visuals::vfx::VfxPack::is_uninstallable);

    let active_vfx_id = vfx
        .as_deref()
        .and_then(wavora_visuals::vfx::VfxManager::active_pack_id)
        .map(ToOwned::to_owned);
    let mut conditioning_val = vfx.as_deref().map_or_else(
        AudioConditioningConfig::default,
        wavora_visuals::vfx::VfxManager::conditioning,
    );
    let default_conditioning = vfx
        .as_deref()
        .and_then(wavora_visuals::vfx::VfxManager::active_pack)
        .map_or_else(AudioConditioningConfig::default, |pk| {
            pk.manifest.effective_conditioning()
        });
    let current_scale = vfx
        .as_deref()
        .map_or(0.75, wavora_visuals::vfx::VfxManager::render_scale);

    // Build unified dropdown options for all installed VFX packs.
    let mut effect_items: Vec<(Option<String>, String, bool)> =
        vec![(None, builtin_copy.name.to_owned(), false)];
    for (id, name, _, quarantined) in &all_packs {
        effect_items.push((Some(id.clone()), name.clone(), *quarantined));
    }
    let active_effect_label = active_vfx_id
        .as_deref()
        .and_then(|id| all_packs.iter().find(|(pid, _, _, _)| pid == id))
        .map_or_else(
            || builtin_copy.name.to_owned(),
            |(_, name, _, _)| name.clone(),
        );
    let active_effect_desc = active_vfx_id
        .as_deref()
        .and_then(|id| all_packs.iter().find(|(pid, _, _, _)| pid == id))
        .map(|(_, _, desc, _)| desc.as_str())
        .filter(|d| !d.is_empty())
        .unwrap_or(builtin_copy.subtitle);

    let mut select_req: Option<usize> = None;
    let mut scale_req: Option<f32> = None;
    let mut conditioning_changed = false;
    let mut pack_param_changed = false;
    let mut rescan_clicked = false;
    let mut import_pack_clicked = false;
    let mut import_folder_clicked = false;
    let mut open_folder_clicked = false;
    let mut uninstall_clicked = false;
    let mut recovery_req: Option<VfxRecoveryAction> = None;

    frame.size_next(width, height);
    kit::card_surface(frame)
        .width(width)
        .height(height)
        .show(|frame| {
            #[cfg(test)]
            super::tests::record_settings_bounds(frame, "vfx-inspector-scroll");
            frame
                .scroll_area("vfx-inspector-scroll")
                .width(width)
                .height(height)
                .padding(pad)
                .show(|frame| {
                    frame
                        .column()
                        .gap(space::MD)
                        .cross(Align::Stretch)
                        .show(|frame| {
                        // 1. Unified Visual Effect Dropdown + Pack Actions
                        frame
                            .column()
                            .gap(space::XS)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                frame
                                    .row()
                                    .height(22.0)
                                    .gap(space::XXS)
                                    .items_center()
                                    .show(|frame| {
                                        frame
                                            .text(if zh { "视觉效果" } else { "Visual Effect" })
                                            .size(type_scale::CAPTION)
                                            .weight(650.0)
                                            .color(p.text)
                                            .show();
                                        frame.flex(1.0);
                                        frame.spacer(0.0);
                                        if kit::frameless_icon_button(
                                            frame,
                                            "vfx-import-pack",
                                            text(language, Key::VfxImportPack),
                                            app_icons.get(Glyph::Plus),
                                            22.0,
                                            14.0,
                                            false,
                                        )
                                        .clicked
                                        {
                                            import_pack_clicked = true;
                                        }
                                        if kit::frameless_icon_button(
                                            frame,
                                            "vfx-import-folder",
                                            text(language, Key::VfxImportFolder),
                                            app_icons.get(Glyph::FolderPlus),
                                            22.0,
                                            14.0,
                                            false,
                                        )
                                        .clicked
                                        {
                                            import_folder_clicked = true;
                                        }
                                        if kit::frameless_icon_button(
                                            frame,
                                            "vfx-open-folder",
                                            text(language, Key::VfxOpenFolder),
                                            app_icons.get(Glyph::External),
                                            22.0,
                                            14.0,
                                            false,
                                        )
                                        .clicked
                                        {
                                            open_folder_clicked = true;
                                        }
                                        if active_uninstallable
                                            && kit::frameless_icon_button(
                                                frame,
                                                "vfx-uninstall-pack",
                                                text(language, Key::VfxUninstall),
                                                app_icons.get(Glyph::Trash),
                                                22.0,
                                                14.0,
                                                false,
                                            )
                                            .clicked
                                        {
                                            uninstall_clicked = true;
                                        }
                                        if kit::frameless_icon_button(
                                            frame,
                                            "vfx-rescan",
                                            text(language, Key::VfxRescan),
                                            app_icons.get(Glyph::Refresh),
                                            22.0,
                                            14.0,
                                            false,
                                        )
                                        .clicked
                                        {
                                            rescan_clicked = true;
                                        }
                                    });
                                if let Some(chosen) = vfx_dropdown(
                                    frame,
                                    app_icons,
                                    "vfx-effect-dropdown",
                                    &active_effect_label,
                                    active_vfx_id.as_deref(),
                                    &effect_items,
                                    inner_w,
                                    language,
                                ) {
                                    select_req = Some(chosen);
                                }
                                frame
                                    .text(active_effect_desc)
                                    .size(type_scale::MICRO)
                                    .color(p.text_secondary)
                                    .wrap(true)
                                    .show();
                            });

                        // 1b. Active Load Failure Banner (with recovery actions)
                        if let Some(failure) = &active_failure {
                            frame
                                .column()
                                .padding(space::SM)
                                .gap(space::XS)
                                .cross(Align::Stretch)
                                .bg(p.surface_sunken)
                                .corner_radii(radius::MD)
                                .show(|frame| {
                                    frame
                                        .text(vfx_failure_stage_label(language, failure.stage))
                                        .size(type_scale::CAPTION)
                                        .weight(650.0)
                                        .color(p.danger)
                                        .wrap(true)
                                        .show();
                                    frame
                                        .text(&failure.message)
                                        .size(type_scale::MICRO)
                                        .color(p.text_secondary)
                                        .wrap(true)
                                        .show();
                                    frame.row().gap(space::XS).items_center().show(|frame| {
                                        if failure.stage == VfxFailureStage::Quarantined {
                                            if kit::button_xs(
                                                frame,
                                                "vfx-inspector-clear-quarantine",
                                                text(language, Key::VfxClearQuarantineRetry),
                                                None,
                                                kit::Tone::Primary,
                                            )
                                            .clicked
                                            {
                                                recovery_req =
                                                    Some(VfxRecoveryAction::ClearQuarantine(
                                                        failure.pack_id.clone(),
                                                    ));
                                            }
                                        } else if kit::button_xs(
                                            frame,
                                            "vfx-inspector-retry",
                                            text(language, Key::VfxRetry),
                                            None,
                                            kit::Tone::Primary,
                                        )
                                        .clicked
                                        {
                                            recovery_req = Some(VfxRecoveryAction::Retry);
                                        }
                                        if active_vfx_id.is_some()
                                            && kit::button_xs(
                                                frame,
                                                "vfx-inspector-use-default",
                                                text(language, Key::VfxUseDefault),
                                                None,
                                                kit::Tone::Filled,
                                            )
                                            .clicked
                                        {
                                            recovery_req = Some(VfxRecoveryAction::UseDefault);
                                        }
                                    });
                                });
                        }

                        // 1c. Discovery Diagnostics (invalid manifests / archives)
                        if !diagnostics.is_empty() {
                            frame
                                .column()
                                .padding(space::SM)
                                .gap(space::XS)
                                .cross(Align::Stretch)
                                .bg(p.surface_sunken)
                                .corner_radii(radius::MD)
                                .show(|frame| {
                                    frame
                                        .text(&format!(
                                            "{} ({})",
                                            text(language, Key::VfxDiagnosticsTitle),
                                            diagnostics.len()
                                        ))
                                        .size(type_scale::CAPTION)
                                        .weight(650.0)
                                        .color(p.danger)
                                        .wrap(true)
                                        .show();
                                    for diag in diagnostics.iter().take(4) {
                                        let name = diag
                                            .path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("pack");
                                        frame
                                            .text(&format!("{name}: {}", diag.message))
                                            .size(type_scale::MICRO)
                                            .color(p.text_secondary)
                                            .wrap(true)
                                            .show();
                                    }
                                    if diagnostics.len() > 4 {
                                        let omitted = diagnostics.len() - 4;
                                        frame
                                            .text(&format!(
                                                "… +{omitted} {}",
                                                text(language, Key::VfxDiagnosticsMore)
                                            ))
                                            .size(type_scale::MICRO)
                                            .color(p.text_secondary)
                                            .show();
                                    }
                                });
                        }

                        // 3. VFX Timing Offset (auto-detected audio transport + additive -400..+600 ms user trim)
                        let current_offset_ms = app.av_sync_offset_ms();
                        let mut offset_f = current_offset_ms as f32;
                        let latency_snap = app.output_latency_snapshot();
                        let offset_readout = if let Some(snap) = latency_snap {
                            let effective = i32::try_from(snap.total_ms)
                                .unwrap_or(0)
                                .saturating_add(current_offset_ms);
                            let trim_str = if current_offset_ms > 0 {
                                format!("+{current_offset_ms}")
                            } else {
                                format!("{current_offset_ms}")
                            };
                            let eff_str = if effective > 0 {
                                format!("+{effective}")
                            } else {
                                format!("{effective}")
                            };
                            if zh {
                                format!("追加 {trim_str} ms · 合计 {eff_str} ms")
                            } else {
                                format!("{trim_str} ms · Total {eff_str} ms")
                            }
                        } else if current_offset_ms > 0 {
                            format!("+{current_offset_ms} ms")
                        } else {
                            format!("{current_offset_ms} ms")
                        };
                        let offset_desc = if let Some(snap) = latency_snap {
                            if zh {
                                format!(
                                    "自动识别：{} · 已补偿 +{} ms（系统 {} + 协议 {} + 甜点 {}）。在此基础上追加视觉延迟（正值让 VFX/歌词更晚，负值更早）。",
                                    snap.profile.label(),
                                    snap.total_ms,
                                    snap.pipewire_ms,
                                    snap.headroom_ms,
                                    snap.sweet_spot_ms,
                                )
                            } else {
                                format!(
                                    "Detected: {} · Auto +{} ms (OS {} + codec {} + sweet spot {}). Adds relative visual delay (positive delays VFX/lyrics, negative advances).",
                                    snap.profile.label(),
                                    snap.total_ms,
                                    snap.pipewire_ms,
                                    snap.headroom_ms,
                                    snap.sweet_spot_ms,
                                )
                            }
                        } else {
                            text(language, Key::AvSyncOffsetDesc).to_owned()
                        };
                        explained_slider(
                            frame,
                            "vfx-timing-offset",
                            text(language, Key::AvSyncOffset),
                            &offset_desc,
                            &offset_readout,
                            &mut offset_f,
                            MIN_AV_SYNC_OFFSET_MS as f32,
                            MAX_AV_SYNC_OFFSET_MS as f32,
                            Some(DEFAULT_AV_SYNC_OFFSET_MS as f32),
                            inner_w,
                            language,
                        );
                        #[allow(clippy::cast_possible_truncation)]
                        let snapped_offset = ((offset_f / 10.0).round() as i32) * 10;
                        if snapped_offset != current_offset_ms {
                            app.set_av_sync_offset_ms(snapped_offset);
                        }

                        // 4. Perceptual Audio Conditioning (Smoothing, Onset Sensitivity, Spectrum Tilt & Spatial Smooth)
                        let before_conditioning = conditioning_val;
                        let smooth_tag = if conditioning_val.smoothing < 0.3 {
                            if zh { "灵敏" } else { "Snappy" }
                        } else if conditioning_val.smoothing > 0.72 {
                            if zh { "丝滑" } else { "Fluid" }
                        } else if zh {
                            "均衡"
                        } else {
                            "Balanced"
                        };
                        explained_slider(
                            frame,
                            "vfx-smoothing",
                            if zh { "音频平滑度" } else { "Audio Smoothing" },
                            if zh {
                                "控制色彩与动态跟随响度、音高和音色的柔和程度；越低越紧贴鼓点，越高越柔滑。"
                            } else {
                                "Higher values glide smoothly across pitch & loudness; lower values snap sharply to every beat."
                            },
                            &format!("{smooth_tag} · {:.2}", conditioning_val.smoothing),
                            &mut conditioning_val.smoothing,
                            0.0,
                            1.0,
                            Some(default_conditioning.smoothing),
                            inner_w,
                            language,
                        );
                        explained_slider(
                            frame,
                            "vfx-onset-sensitivity",
                            if zh { "瞬态冲击灵敏度" } else { "Onset Sensitivity" },
                            if zh {
                                "控制鼓点、拨弦等瞬间冲击（Onset）触发脉冲与闪耀的强度，与持续响度分离。"
                            } else {
                                "Scales beat/transient impulse strength independently of sustained loudness."
                            },
                            &format!("{:.2}×", conditioning_val.onset_sensitivity),
                            &mut conditioning_val.onset_sensitivity,
                            0.2,
                            2.0,
                            Some(default_conditioning.onset_sensitivity),
                            inner_w,
                            language,
                        );
                        explained_slider(
                            frame,
                            "vfx-spectrum-tilt",
                            if zh { "高频倾斜补偿" } else { "Spectrum Tilt" },
                            if zh {
                                "补偿音乐天然的 1/f 高频衰减，让中高音区在视觉上与低音更均衡（0 为原始频谱）。"
                            } else {
                                "Compensates natural 1/f spectral rolloff so mids and treble stay balanced with bass (0 = raw)."
                            },
                            &format!("{:.2}", conditioning_val.spectrum_tilt),
                            &mut conditioning_val.spectrum_tilt,
                            0.0,
                            1.5,
                            Some(default_conditioning.spectrum_tilt),
                            inner_w,
                            language,
                        );
                        explained_slider(
                            frame,
                            "vfx-spectrum-spatial",
                            if zh { "频谱空间平滑" } else { "Spectrum Smoothing" },
                            if zh {
                                "融合相邻频段以柔化单频尖刺；调低可获得更锐利的频谱颗粒感。"
                            } else {
                                "Blends neighboring frequency bins to soften jagged spikes; lower for sharper bin detail."
                            },
                            &format!("{:.2}", conditioning_val.spectrum_spatial_smooth),
                            &mut conditioning_val.spectrum_spatial_smooth,
                            0.0,
                            0.8,
                            Some(default_conditioning.spectrum_spatial_smooth),
                            inner_w,
                            language,
                        );
                        conditioning_changed = conditioning_val != before_conditioning;

                        // 4. Render Quality
                        frame
                            .column()
                            .gap(space::XS)
                            .cross(Align::Stretch)
                            .show(|frame| {
                                const SCALES: [f32; 3] = [0.5, 0.75, 1.0];
                                frame
                                    .text(if zh { "渲染分辨率" } else { "Render Quality" })
                                    .size(type_scale::CAPTION)
                                    .weight(650.0)
                                    .color(p.text)
                                    .show();
                                let mut scale_idx = SCALES
                                    .iter()
                                    .position(|&s| (current_scale - s).abs() < 0.05)
                                    .unwrap_or(2);
                                if kit::segmented_with(
                                    frame,
                                    "vfx-render-scale",
                                    &mut scale_idx,
                                    &["0.5×", "0.75×", "1.0×"],
                                    kit::SegmentedOpts {
                                        width: Some(inner_w),
                                        ..kit::SegmentedOpts::default()
                                    },
                                ) {
                                    scale_req = Some(SCALES[scale_idx]);
                                }
                                frame
                                    .text(if zh {
                                        "降低离屏渲染倍率可在核显或高分屏下保持 60fps 流畅。"
                                    } else {
                                        "Lower offscreen scale keeps 60 fps fluid on integrated GPUs."
                                    })
                                    .size(type_scale::MICRO)
                                    .color(p.text_secondary)
                                    .wrap(true)
                                    .show();
                            });

                        // 5. Active Effect Parameters
                        if let Some(mgr) = vfx.as_deref_mut()
                            && let Some(pack) = mgr.active_pack().cloned()
                        {
                            let params = *mgr.params();
                            for (idx, spec) in pack.manifest.params.iter().enumerate() {
                                let mut val = params[idx];
                                explained_slider(
                                    frame,
                                    &format!("vfx-param-{idx}"),
                                    &spec.label,
                                    "",
                                    &format!("{val:.2}"),
                                    &mut val,
                                    spec.min,
                                    spec.max,
                                    Some(spec.default),
                                    inner_w,
                                    language,
                                );
                                if (val - params[idx]).abs() > f32::EPSILON {
                                    mgr.set_param(idx, val);
                                    pack_param_changed = true;
                                }
                            }
                        } else {
                            let default_tuning = VisualTuning::default();
                            let mut tuning = app.visual_stage.subject.tuning;
                            let mut changed = false;
                            let before_int = tuning.intensity;
                            explained_slider(
                                frame,
                                "vfx-builtin-intensity",
                                if zh { "音频响应强度" } else { "Audio Response" },
                                if zh {
                                    "调节音乐响度与低音推动色彩扩张的幅度。"
                                } else {
                                    "How strongly loudness and bass expand the chroma wave."
                                },
                                &format!("{:.2}", tuning.intensity),
                                &mut tuning.intensity,
                                0.2,
                                1.6,
                                Some(default_tuning.intensity),
                                inner_w,
                                language,
                            );
                            changed |= (tuning.intensity - before_int).abs() > f32::EPSILON;

                            let before_glow = tuning.glow;
                            explained_slider(
                                frame,
                                "vfx-builtin-glow",
                                if zh { "光晕亮度" } else { "Glow" },
                                if zh {
                                    "控制背景流光的整体发光强度，保持前景歌词清晰。"
                                } else {
                                    "Overall luminous intensity of the background glow."
                                },
                                &format!("{:.2}", tuning.glow),
                                &mut tuning.glow,
                                0.2,
                                1.6,
                                Some(default_tuning.glow),
                                inner_w,
                                language,
                            );
                            changed |= (tuning.glow - before_glow).abs() > f32::EPSILON;
                            if changed {
                                app.visual_stage.subject.tuning = tuning;
                                app.apply_subject_layer();
                            }
                        }
                    });
            });
        });

    if let Some(mgr) = vfx {
        let mut config_dirty = pack_param_changed;
        if import_pack_clicked
            && let Ok(uris) = optics_window::pick_files(Some(text(language, Key::VfxImportPack)))
        {
            let paths: Vec<std::path::PathBuf> = uris
                .iter()
                .map(|uri| {
                    wavora_media::file_uri_to_path(uri)
                        .unwrap_or_else(|| std::path::PathBuf::from(uri))
                })
                .collect();
            if install_vfx_paths(app, mgr, &paths, language) {
                config_dirty = true;
            }
        }
        if import_folder_clicked
            && let Some(uri) =
                optics_window::pick_folder(Some(text(language, Key::VfxImportFolder)))
        {
            let path = wavora_media::file_uri_to_path(&uri)
                .unwrap_or_else(|| std::path::PathBuf::from(&uri));
            if install_vfx_paths(app, mgr, &[path], language) {
                config_dirty = true;
            }
        }
        if open_folder_clicked {
            let dir = mgr.paths().data_dir.clone();
            if let Err(err) = open_vfx_directory(&dir) {
                app.set_toast(
                    format!("{}: {err}", text(language, Key::VfxOpenFolderFailedToast)),
                    true,
                );
            }
        }
        if uninstall_clicked && let Some(id) = active_vfx_id.as_deref() {
            let removed_name = active_effect_label.clone();
            match mgr.uninstall_pack(id) {
                Ok(()) => {
                    app.apply_visual_theme(0);
                    app.set_toast(
                        format!(
                            "{}: {removed_name}",
                            text(language, Key::VfxUninstalledToast)
                        ),
                        false,
                    );
                    config_dirty = true;
                }
                Err(err) => app.set_toast(err, true),
            }
        }
        if rescan_clicked {
            let (valid_count, diag_count) = mgr.rescan();
            if diag_count > 0 {
                app.set_toast(
                    format!("{}: {diag_count}", text(language, Key::VfxDiagnosticsTitle)),
                    true,
                );
            } else {
                app.set_toast(
                    format!(
                        "{valid_count} {}",
                        text(language, Key::VfxScannedCountToast)
                    ),
                    false,
                );
            }
            app.request_animation_frame();
        }
        if let Some(action) = recovery_req {
            apply_vfx_recovery_action(app, mgr, action);
        }
        if let Some(index) = select_req {
            let req = &effect_items[index].0;
            if req.as_deref() != active_vfx_id.as_deref() {
                if req.is_none() {
                    app.apply_visual_theme(0);
                }
                if let Err(err) = mgr.select_pack(req.as_deref()) {
                    app.set_toast(err, true);
                } else {
                    config_dirty = true;
                }
                app.request_animation_frame();
            }
        }
        if let Some(scale) = scale_req {
            mgr.set_render_scale(scale);
            config_dirty = true;
        }
        if conditioning_changed {
            mgr.set_conditioning(conditioning_val);
            config_dirty = true;
        }
        if config_dirty {
            app.set_vfx_config(mgr.export_config());
        }
    }
}

/// Installs one or more VFX pack paths (archives or folders), emitting a
/// single non-overwriting toast summarizing single or batch outcomes.
/// Returns `true` if at least one pack was installed and activated.
pub(crate) fn install_vfx_paths(
    app: &mut App,
    mgr: &mut wavora_visuals::vfx::VfxManager,
    paths: &[std::path::PathBuf],
    language: Language,
) -> bool {
    let expanded: Vec<std::path::PathBuf> = paths
        .iter()
        .flat_map(|p| wavora_visuals::vfx::expand_import_path(p))
        .collect();
    if expanded.is_empty() {
        return false;
    }
    let mut installed_count = 0usize;
    let mut last_outcome = None;
    let mut failed_count = 0usize;
    let mut first_error = None;

    for path in &expanded {
        match mgr.install_pack(path) {
            Ok(outcome) => {
                installed_count += 1;
                last_outcome = Some(outcome);
            }
            Err(err) => {
                failed_count += 1;
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }

    if expanded.len() == 1 {
        if let Some(outcome) = last_outcome {
            let prefix = if outcome.replaced {
                text(language, Key::VfxUpdatedToast)
            } else {
                text(language, Key::VfxInstalledToast)
            };
            app.set_toast(format!("{prefix}: {}", outcome.pack_name), false);
        } else if let Some(err) = first_error {
            app.set_toast(
                format!("{}: {err}", text(language, Key::VfxInstallFailedToast)),
                true,
            );
        }
    } else if failed_count == 0 {
        app.set_toast(
            format!(
                "{}: {installed_count}",
                text(language, Key::VfxBatchInstallSummary)
            ),
            false,
        );
    } else {
        let detail = first_error.as_deref().unwrap_or("");
        let summary = if matches!(language, Language::SimplifiedChinese) {
            format!(
                "{}：成功 {installed_count}，失败 {failed_count}（{detail}）",
                text(language, Key::VfxBatchInstallSummary)
            )
        } else {
            format!(
                "{}: {installed_count} installed, {failed_count} failed ({detail})",
                text(language, Key::VfxBatchInstallSummary)
            )
        };
        app.set_toast(summary, true);
    }

    if installed_count > 0 {
        app.request_animation_frame();
        true
    } else {
        false
    }
}

fn open_vfx_directory(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("failed to create {}: {err}", dir.display()))?;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(dir);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(dir);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(dir);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|err| err.to_string())
}

/// Computes the exact popup height for `item_count` rows, clamped to `max_h`.
fn dropdown_list_height(item_count: usize, row_h: f32, gap: f32, pad: f32, max_h: f32) -> f32 {
    if item_count == 0 {
        return (row_h + pad * 2.0).min(max_h);
    }
    let total_height = (item_count as f32) * row_h;
    let gaps_h = (item_count.saturating_sub(1) as f32) * gap;
    (total_height + gaps_h + pad * 2.0).min(max_h)
}

/// Expands a trigger rect vertically by `gap` on both top and bottom edges so
/// `PlaceOpts::anchored` detaches the floating popover cleanly with `gap`
/// clearance whether it opens downward or auto-flips above the trigger.
fn detached_dropdown_anchor(trigger: Rect, gap: f32) -> Rect {
    Rect {
        x: trigger.x,
        y: trigger.y - gap,
        w: trigger.w,
        h: trigger.h + gap * 2.0,
    }
}

/// Borderless tonal dropdown with a width-matched, detached floating
/// `Band::Popup` menu (ADR-0009).
#[allow(clippy::too_many_arguments)]
fn vfx_dropdown(
    frame: &mut Frame,
    app_icons: &Icons,
    id: &str,
    current_label: &str,
    current_id: Option<&str>,
    items: &[(Option<String>, String, bool)],
    fallback_width: f32,
    language: Language,
) -> Option<usize> {
    let p = palette();
    let trigger_id = format!("{id}-trigger");
    let popup_id = format!("{id}-popup");
    let trigger_motion = frame.motion(&trigger_id);
    let was_open = frame.place_is_open(&popup_id);

    let list_h = dropdown_list_height(
        items.len(),
        DROPDOWN_ROW_HEIGHT,
        space::XXS,
        space::XS,
        DROPDOWN_MAX_HEIGHT,
    );

    let trigger_bg = if was_open {
        p.surface_selected
            .lerp(p.hover, trigger_motion.hover_t * 0.6)
            .lerp(p.pressed, trigger_motion.active_t * 0.45)
    } else {
        p.surface_control
            .lerp(p.surface_selected, trigger_motion.hover_t)
            .lerp(p.pressed, trigger_motion.active_t * 0.45)
    };
    let chevron_glyph = if was_open {
        Glyph::ChevronUp
    } else {
        Glyph::ChevronDown
    };
    let chevron_color = if was_open {
        p.text
    } else {
        p.text_secondary.lerp(p.text, trigger_motion.hover_t)
    };

    let (resp, ()) = frame
        .row()
        .id_label(&trigger_id, current_label)
        .height(control::SM)
        .padding_xy(space::MD, 0.0)
        .gap(space::SM)
        .items_center()
        .bg(trigger_bg)
        .corner_radii(radius::SM)
        .show(|frame| {
            frame
                .text(current_label)
                .size(type_scale::CAPTION)
                .weight(600.0)
                .color(p.text)
                .flex(1.0)
                .ellipsis()
                .show();
            kit::glyph(
                frame,
                app_icons.get(chevron_glyph),
                icon_size::SM,
                chevron_color,
            );
        });
    if resp.clicked {
        frame.place_toggle(&popup_id);
    }

    let mut chosen: Option<usize> = None;
    if !frame.place_is_open(&popup_id) {
        return None;
    }

    // Match the trigger's actual laid-out width (which accounts for any parent
    // scroll gutter) so the floating menu never overhangs or covers the outer
    // scrollbar.
    let popup_w = if resp.rect.w > 0.0 {
        resp.rect.w
    } else {
        fallback_width
    };

    let opts = PlaceOpts {
        layout: LayoutOpts {
            width: popup_w,
            bg: p.surface_raised,
            corner_radii: radius::MD.into(),
            shadow: p.elevation_popover(),
            ..LayoutOpts::default()
        },
        ..PlaceOpts::anchored(detached_dropdown_anchor(resp.rect, space::XS))
    };

    frame.place(&popup_id, &opts, |frame| {
        frame
            .scroll_area(&format!("{id}-scroll"))
            .width(popup_w)
            .height(list_h)
            .padding(space::XS)
            .show(|frame| {
                frame
                    .column()
                    .gap(space::XXS)
                    .cross(Align::Stretch)
                    .show(|frame| {
                        for (idx, (item_id, name, quarantined)) in items.iter().enumerate() {
                            let selected = item_id.as_deref() == current_id;
                            let item_widget_id = format!("{id}-item-{idx}");
                            if effect_row(
                                frame,
                                &item_widget_id,
                                name,
                                selected,
                                *quarantined,
                                language,
                            ) {
                                chosen = Some(idx);
                                frame.place_close(&popup_id);
                            }
                        }
                    });
            });
    });

    chosen
}

fn effect_row(
    frame: &mut Frame,
    id: &str,
    name: &str,
    selected: bool,
    quarantined: bool,
    language: Language,
) -> bool {
    let p = palette();
    let motion = frame.motion(id);
    let bg = if selected {
        p.surface_selected.lerp(p.pressed, motion.active_t * 0.45)
    } else {
        Color::TRANSPARENT
            .lerp(p.hover, motion.hover_t)
            .lerp(p.pressed, motion.active_t)
    };
    let label_color = if quarantined {
        p.danger
    } else if selected {
        p.accent_ink
    } else {
        p.text_secondary.lerp(p.text, motion.hover_t)
    };
    let (response, ()) = frame
        .row()
        .id_label(id, name)
        .height(DROPDOWN_ROW_HEIGHT)
        // `space::XS` popup padding + `space::SM` row padding == `space::MD` trigger padding
        // so dropdown labels align flush with the trigger label.
        .padding_xy(space::SM, 0.0)
        .gap(space::XS)
        .items_center()
        .bg(bg)
        // Concentric with the popup's `radius::MD` (12px) minus `space::XS` (4px) padding.
        .corner_radii(radius::SM)
        .show(|frame| {
            frame
                .text(name)
                .size(type_scale::CAPTION)
                .weight(if selected { 650.0 } else { 500.0 })
                .color(label_color)
                .flex(1.0)
                .ellipsis()
                .show();
            if quarantined {
                frame
                    .text(text(language, Key::VfxQuarantinedTag))
                    .size(type_scale::MICRO)
                    .color(p.danger)
                    .show();
            }
        });
    response.clicked
}

#[allow(clippy::too_many_arguments)]
fn explained_slider(
    frame: &mut Frame,
    id: &str,
    label: &str,
    description: &str,
    value_label: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    default_value: Option<f32>,
    width: f32,
    language: Language,
) {
    let p = palette();
    let dirty_default = default_value.filter(|&def| (*value - def).abs() > 0.005);
    frame
        .column()
        .gap(space::XXS)
        .cross(Align::Stretch)
        .show(|frame| {
            frame
                .row()
                .height(control::XS)
                .gap(space::XS)
                .items_center()
                .show(|frame| {
                    frame
                        .text(label)
                        .size(type_scale::CAPTION)
                        .weight(650.0)
                        .color(p.text)
                        .show();
                    frame.flex(1.0);
                    frame.spacer(0.0);
                    if let Some(def) = dirty_default {
                        let reset_id = format!("{id}-reset");
                        let resp = kit::button_xs(
                            frame,
                            &reset_id,
                            text(language, Key::Reset),
                            None,
                            kit::Tone::Filled,
                        );
                        kit::track_tooltip(
                            &reset_id,
                            text(language, Key::ResetToDefault),
                            resp.rect,
                            resp.hovered,
                            resp.clicked,
                        );
                        if resp.clicked {
                            *value = def.clamp(min, max);
                        }
                    }
                    frame
                        .text(value_label)
                        .size(type_scale::MICRO)
                        .color(p.text_secondary)
                        .show();
                });
            let _ = kit::slider(
                frame,
                &format!("{label}##{id}"),
                value,
                min,
                max,
                width.max(80.0),
                kit::FaderOpts {
                    active_value: dirty_default.is_some(),
                    ..kit::FaderOpts::unipolar(p.surface_card)
                },
            );
            if !description.is_empty() {
                frame
                    .text(description)
                    .size(type_scale::MICRO)
                    .color(p.text_secondary)
                    .wrap(true)
                    .show();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropdown_list_height_counts_exact_gaps_and_clamps() {
        assert_eq!(
            dropdown_list_height(
                0,
                DROPDOWN_ROW_HEIGHT,
                space::XXS,
                space::XS,
                DROPDOWN_MAX_HEIGHT
            ),
            36.0
        );
        assert_eq!(
            dropdown_list_height(
                1,
                DROPDOWN_ROW_HEIGHT,
                space::XXS,
                space::XS,
                DROPDOWN_MAX_HEIGHT
            ),
            36.0
        );
        assert_eq!(
            dropdown_list_height(
                4,
                DROPDOWN_ROW_HEIGHT,
                space::XXS,
                space::XS,
                DROPDOWN_MAX_HEIGHT
            ),
            126.0
        );
        assert_eq!(
            dropdown_list_height(
                20,
                DROPDOWN_ROW_HEIGHT,
                space::XXS,
                space::XS,
                DROPDOWN_MAX_HEIGHT
            ),
            DROPDOWN_MAX_HEIGHT
        );
    }

    #[test]
    fn dropdown_geometry_preserves_flush_text_and_concentric_radii() {
        // Trigger horizontal padding matches popup padding + row padding.
        assert_eq!(space::XS + space::SM, space::MD);
        // Popup outer radius minus popup padding matches row corner radius.
        assert_eq!(radius::MD - space::XS, radius::SM);
    }

    #[test]
    fn detached_dropdown_anchor_preserves_symmetric_vertical_gap() {
        let trigger = Rect {
            x: 16.0,
            y: 100.0,
            w: 240.0,
            h: 40.0,
        };
        let anchor = detached_dropdown_anchor(trigger, space::XS);
        assert_eq!(anchor.x, trigger.x);
        assert_eq!(anchor.w, trigger.w);
        // Upward flip clears the trigger top by `space::XS`.
        assert_eq!(anchor.y, trigger.y - space::XS);
        // Downward placement clears the trigger bottom by `space::XS`.
        assert_eq!(anchor.y + anchor.h, trigger.y + trigger.h + space::XS);
    }
}
