//! Visual-stage state: theme activation, layer normalization, the
/// reveal animation, and the shared renderer state handle.
use super::*;

impl App {
    /// Toggles the floating fine-tune panel on the Visual Stage.
    pub fn set_visual_controls_open(&mut self, open: bool) {
        if self.visual_controls_open != open {
            self.visual_controls_open = open;
            self.request_animation_frame();
        }
    }

    /// Persisted external GPU VFX configuration (ADR-0010 / ADR-0011).
    #[must_use]
    pub fn vfx_config(&self) -> &wavora_visuals::vfx::VfxConfig {
        &self.config.vfx
    }

    /// Updates and marks dirty the persisted GPU VFX configuration.
    pub fn set_vfx_config(&mut self, vfx: wavora_visuals::vfx::VfxConfig) {
        if self.config.vfx != vfx {
            self.config.vfx = vfx;
            self.mark_persistence_dirty();
            self.request_animation_frame();
        }
    }

    /// Whether the full-window Lyrics curtain overlay is currently open (or
    /// animating open).
    #[must_use]
    pub fn lyrics_sheet_open(&self) -> bool {
        self.lyrics_sheet_open
    }

    /// Current spring progress (`0.0` = offscreen below, `1.0` = fully open)
    /// of the Lyrics curtain overlay.
    #[must_use]
    pub fn lyrics_sheet_progress(&self) -> f32 {
        self.lyrics_sheet_progress
    }

    /// Whether the Lyrics curtain overlay is visible on screen (open or still
    /// animating out).
    #[must_use]
    pub fn lyrics_sheet_visible(&self) -> bool {
        self.lyrics_sheet_open || self.lyrics_sheet_progress > LYRICS_SHEET_SETTLE_EPSILON
    }

    /// Whether the Lyrics curtain has finished opening and completely covers
    /// the underlying application shell.
    #[must_use]
    pub fn lyrics_sheet_settled_open(&self) -> bool {
        self.lyrics_sheet_open && self.lyrics_sheet_progress >= 1.0 - LYRICS_SHEET_SETTLE_EPSILON
    }

    /// Smoothly raises the Lyrics curtain overlay from the bottom edge over
    /// the current page without disturbing `self.view`.
    pub fn open_lyrics_sheet(&mut self) {
        if !self.lyrics_sheet_open {
            if !self.lyrics_sheet_animating() {
                // Anchor the frame clock so an idle gap never causes a large
                // clamped `dt` jump on Frame 1 of the rise animation.
                self.last_frame = Instant::now();
            }
            self.close_track_menu();
            self.close_playlist_picker();
            self.lyrics_sheet_open = true;
            self.request_animation_frame();
        }
    }

    /// Opens the Lyrics curtain immediately in its settled state (for CLI
    /// `--lyrics` startup and headless tests).
    pub fn open_lyrics_sheet_immediate(&mut self) {
        self.close_track_menu();
        self.close_playlist_picker();
        self.lyrics_sheet_open = true;
        self.lyrics_sheet_progress = 1.0;
        self.lyrics_sheet_velocity = 0.0;
        self.request_animation_frame();
    }

    /// Smoothly lowers the Lyrics curtain overlay back down to reveal the
    /// underlying page. Also leaves fullscreen stage mode so the user never
    /// lands back in library/browse views stuck in fullscreen.
    pub fn close_lyrics_sheet(&mut self) {
        if self.stage_fullscreen {
            self.stage_fullscreen = false;
            self.fullscreen_opened_lyrics = false;
            self.fullscreen_chrome_opacity = 1.0;
        }
        if self.lyrics_sheet_open {
            if !self.lyrics_sheet_animating() {
                // Anchor the frame clock so dismissing via `Esc` after an idle
                // pause starts cleanly from `1.0` with no Frame-1 teleport.
                self.last_frame = Instant::now();
            }
            self.lyrics_sheet_open = false;
            self.lyrics_drag_active = false;
            self.lyrics_drag_moved = false;
            self.request_animation_frame();
        }
    }

    /// Whether the window is currently in fullscreen stage mode.
    #[must_use]
    pub const fn stage_fullscreen(&self) -> bool {
        self.stage_fullscreen
    }

    /// Current smoothed opacity (`0.0..=1.0`) for fullscreen stage chrome.
    /// Always `1.0` while windowed; fades toward `0.0` after pointer stillness
    /// in fullscreen mode.
    #[must_use]
    pub const fn fullscreen_chrome_opacity(&self) -> f32 {
        self.fullscreen_chrome_opacity
    }

    /// Whether fullscreen stage chrome should currently be visible (either not
    /// in fullscreen, actively interacting/hovering chrome, or within the idle
    /// dwell window).
    #[must_use]
    pub fn fullscreen_chrome_active(&self) -> bool {
        !self.stage_fullscreen
            || self.lyrics_drag_active
            || self.pointer_left_down
            || self.fullscreen_chrome_hovered
            || Instant::now().saturating_duration_since(self.fullscreen_last_activity)
                < FULLSCREEN_CHROME_IDLE_DELAY
    }

    /// Marks that the pointer is hovering over an interactive fullscreen chrome
    /// surface this frame so controls never fade out underneath the cursor.
    pub fn mark_fullscreen_chrome_hovered(&mut self) {
        self.fullscreen_chrome_hovered = true;
        self.fullscreen_last_activity = Instant::now();
    }

    /// Records user activity in fullscreen mode so stage chrome reveals and
    /// restarts its idle fade timer.
    pub fn note_fullscreen_activity(&mut self) {
        self.fullscreen_last_activity = Instant::now();
        if self.stage_fullscreen
            && self.fullscreen_chrome_opacity < 1.0 - FULLSCREEN_CHROME_OPACITY_EPSILON
        {
            self.request_animation_frame();
        }
    }

    /// Enters fullscreen stage mode. If the Lyrics curtain is not already open,
    /// opens it automatically and remembers to restore the previous page on exit.
    pub fn enter_stage_fullscreen(&mut self) {
        if self.stage_fullscreen {
            self.note_fullscreen_activity();
            return;
        }
        self.fullscreen_opened_lyrics = !self.lyrics_sheet_open;
        if !self.lyrics_sheet_open {
            self.open_lyrics_sheet();
        }
        self.stage_fullscreen = true;
        self.fullscreen_last_activity = Instant::now();
        self.fullscreen_chrome_opacity = 1.0;
        self.request_animation_frame();
    }

    /// Leaves fullscreen stage mode. If entering fullscreen had automatically
    /// opened the Lyrics curtain, closes it to restore the underlying page;
    /// otherwise stays on the Lyrics curtain.
    pub fn exit_stage_fullscreen(&mut self) {
        if !self.stage_fullscreen {
            return;
        }
        self.stage_fullscreen = false;
        self.fullscreen_chrome_opacity = 1.0;
        if std::mem::take(&mut self.fullscreen_opened_lyrics) && self.lyrics_sheet_open {
            self.close_lyrics_sheet();
        }
        self.request_animation_frame();
    }

    /// Toggles fullscreen stage mode (`F11` or stage fullscreen button).
    pub fn toggle_stage_fullscreen(&mut self) {
        if self.stage_fullscreen {
            self.exit_stage_fullscreen();
        } else {
            self.enter_stage_fullscreen();
        }
    }

    /// Toggles the Lyrics curtain overlay open or closed.
    pub fn toggle_lyrics_sheet(&mut self) {
        if self.lyrics_sheet_open {
            self.close_lyrics_sheet();
        } else {
            self.open_lyrics_sheet();
        }
    }

    /// Esc on the Lyrics curtain or Visual Stage: exits fullscreen first
    /// (layered stack), then closes the Lyrics curtain (preserving the
    /// underlying page), otherwise collapses the fine-tune panel or leaves
    /// the Visual Stage.
    pub fn leave_visual_stage(&mut self) {
        if self.stage_fullscreen {
            self.exit_stage_fullscreen();
            return;
        }
        if self.lyrics_sheet_open {
            self.close_lyrics_sheet();
            return;
        }
        if self.view != View::Visuals {
            return;
        }
        if self.visual_controls_open {
            self.visual_controls_open = false;
        } else {
            self.view = View::Recent;
        }
        self.request_animation_frame();
    }

    /// Activates a bundled visual theme and syncs the persisted scene.
    ///
    /// The theme is the single user-facing control: subject effect, tuning,
    /// and ambience all expand from it, so the stage always reads as one
    /// authored set rather than two independently tuned layers.
    pub fn apply_visual_theme(&mut self, theme: usize) {
        let theme = theme % visual_themes().len();
        if self.visual_stage.theme == theme {
            return;
        }
        self.visual_stage.apply_theme(theme);
        self.selected_light_source = 0;
        self.config.visual_stage = self.visual_stage.clone();
        self.mark_persistence_dirty();
        self.request_animation_frame();
    }

    pub fn apply_subject_layer(&mut self) {
        self.visual_stage.subject = self.visual_stage.subject.normalized();
        self.config
            .visual_stage
            .subject
            .clone_from(&self.visual_stage.subject);
        self.mark_persistence_dirty();
        self.request_animation_frame();
    }

    pub fn apply_ambient_layer(&mut self) {
        self.visual_stage.ambient = std::mem::take(&mut self.visual_stage.ambient).normalized();
        self.selected_light_source = self
            .selected_light_source
            .min(self.visual_stage.ambient.sources.len().saturating_sub(1));
        self.config
            .visual_stage
            .ambient
            .clone_from(&self.visual_stage.ambient);
        self.mark_persistence_dirty();
        self.request_animation_frame();
    }

    pub fn add_light_source(&mut self) {
        if self.visual_stage.ambient.add_source() {
            self.selected_light_source = self.visual_stage.ambient.sources.len() - 1;
            self.apply_ambient_layer();
        }
    }

    pub fn remove_selected_light_source(&mut self) {
        if self
            .visual_stage
            .ambient
            .remove_source(self.selected_light_source)
        {
            self.selected_light_source = self
                .selected_light_source
                .min(self.visual_stage.ambient.sources.len().saturating_sub(1));
            self.apply_ambient_layer();
        }
    }

    pub fn set_visual_viewport(&self, viewport: Option<(f32, f32, f32, f32)>) {
        if let Ok(mut visual) = self.visuals.write() {
            let before = visual.has_stage_viewport();
            visual.set_stage_viewport(viewport);
            if before != visual.has_stage_viewport() {
                // Entering or leaving the stage re-routes the scene between
                // shell and stage rect. The shell is static so nothing else
                // would ever ask for a frame again — the stale pixels would
                // stay presented. Ask for exactly one repaint.
                self.request_animation_frame();
            }
        }
    }

    #[must_use]
    pub fn live_audio_features(&self) -> AudioFeatures {
        if self.playback_state.is_playing() {
            self.audio_features
        } else {
            AudioFeatures::default()
        }
    }

    #[must_use]
    pub fn audio_metric_snapshot(&self) -> AudioMetricSnapshot {
        self.visuals.read().map_or_else(
            |_| AudioMetricSnapshot::default(),
            |state| state.audio_metric_snapshot(),
        )
    }

    #[must_use]
    pub const fn scan_policy(&self) -> ScanPolicy {
        self.config.scan_policy
    }

    #[must_use]
    pub const fn appearance(&self) -> crate::config::AppearancePreference {
        self.config.appearance
    }

    pub fn set_appearance(&mut self, appearance: crate::config::AppearancePreference) {
        if self.config.appearance != appearance {
            self.config.appearance = appearance;
            self.mark_persistence_dirty();
        }
    }
}
