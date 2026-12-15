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

    /// Esc on the Visual Stage: collapse the fine-tune panel first, then
    /// leave the page (the reveal plays in reverse on the way out).
    pub fn leave_visual_stage(&mut self) {
        if self.view != View::Visuals && self.view != View::Lyrics {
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
        self.visual_stage.theme = theme;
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

    /// Cheap length probe that never materializes the filtered list when a
    /// filter is not active (the whole library's length is the answer).
    #[must_use]
    pub fn lazy_visuals(&self) -> bool {
        self.config.lazy_visuals
    }

    pub fn set_lazy_visuals(&mut self, lazy: bool) {
        if self.config.lazy_visuals != lazy {
            self.config.lazy_visuals = lazy;
            self.mark_persistence_dirty();
        }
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
