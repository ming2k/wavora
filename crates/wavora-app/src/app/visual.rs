//! Visual-stage state: theme activation, layer normalization, the
//! reveal animation, and the shared renderer state handle.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum StageRequest {
    Enter,
    Exit,
    Collapse,
    AwaitingEnter(Instant),
    AwaitingCollapse(Instant),
}

// A compositor can ignore a request without reporting a state change.
// Limit how long a later, unrelated fullscreen transition can open lyrics.
const STAGE_REQUEST_LIFETIME: Duration = Duration::from_secs(2);

impl App {
    /// User-selected shader cadence for all packs and the settings preview.
    #[must_use]
    pub const fn vfx_motion(&self) -> crate::VfxMotion {
        self.config.vfx_motion
    }

    pub fn set_vfx_motion(&mut self, motion: crate::VfxMotion) {
        if self.config.vfx_motion != motion {
            self.config.vfx_motion = motion;
            self.mark_persistence_dirty();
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
            self.lyrics_sheet_open = true;
            // Also discover a sidecar added since playback started.
            self.check_lyrics_on_open();
            self.request_animation_frame();
        }
    }

    /// Opens the Lyrics curtain immediately in its settled state (for CLI
    /// `--lyrics` startup and headless tests).
    pub fn open_lyrics_sheet_immediate(&mut self) {
        self.close_track_menu();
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
            self.stage_request = Some(StageRequest::Collapse);
            return;
        }
        if self.entering_stage() {
            self.exit_stage_fullscreen();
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

    fn entering_stage(&self) -> bool {
        matches!(
            self.stage_request,
            Some(StageRequest::Enter | StageRequest::AwaitingEnter(_))
        )
    }

    /// Request the fullscreen stage without changing the current page.
    pub fn enter_stage_fullscreen(&mut self) {
        if self.stage_fullscreen {
            self.note_fullscreen_activity();
            return;
        }
        self.stage_request = Some(StageRequest::Enter);
    }

    /// Request a windowed stage or cancel an outstanding entry.
    pub fn exit_stage_fullscreen(&mut self) {
        if self.stage_fullscreen
            || matches!(self.stage_request, Some(StageRequest::AwaitingEnter(_)))
        {
            self.stage_request = Some(StageRequest::Exit);
        } else if matches!(self.stage_request, Some(StageRequest::Enter)) {
            // An entry cancelled in the same input batch never reached the host.
            self.stage_request = None;
        }
    }

    /// Drain one host command per user action. An ignored request is safe to
    /// retry immediately because toggles use the confirmed state.
    pub fn take_stage_fullscreen_request(&mut self) -> Option<bool> {
        let request = self.stage_request?;
        self.stage_request = match request {
            StageRequest::Enter => Some(StageRequest::AwaitingEnter(Instant::now())),
            StageRequest::Collapse => Some(StageRequest::AwaitingCollapse(Instant::now())),
            StageRequest::Exit => None,
            StageRequest::AwaitingEnter(_) | StageRequest::AwaitingCollapse(_) => return None,
        };
        // A host already in the target state may not schedule a repaint.
        self.request_animation_frame();
        Some(matches!(request, StageRequest::Enter))
    }

    /// Observe the applied window state before handling new input. The
    /// compositor may grant, ignore or reverse a request without a resize.
    pub fn observe_stage_fullscreen(&mut self, fullscreen: bool) {
        self.observe_stage_fullscreen_at(fullscreen, Instant::now());
    }

    pub(super) fn observe_stage_fullscreen_at(&mut self, fullscreen: bool, now: Instant) {
        if let Some(StageRequest::AwaitingEnter(sent) | StageRequest::AwaitingCollapse(sent)) =
            self.stage_request
            && now.saturating_duration_since(sent) >= STAGE_REQUEST_LIFETIME
        {
            self.stage_request = None;
        }
        if fullscreen {
            if !matches!(self.stage_request, Some(StageRequest::AwaitingEnter(_))) {
                // A window-manager shortcut must not open the lyrics sheet.
                return;
            }
            self.stage_request = None;
            self.fullscreen_opened_lyrics = !self.lyrics_sheet_open;
            self.open_lyrics_sheet();
            self.stage_fullscreen = true;
            self.fullscreen_last_activity = now;
            self.fullscreen_chrome_opacity = 1.0;
            self.request_animation_frame();
            return;
        }
        if !self.stage_fullscreen {
            return;
        }
        let collapse = matches!(
            self.stage_request.take(),
            Some(StageRequest::AwaitingCollapse(_))
        );
        self.stage_fullscreen = false;
        self.fullscreen_chrome_opacity = 1.0;
        if std::mem::take(&mut self.fullscreen_opened_lyrics) || collapse {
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
    /// underlying page), otherwise leaves the Visual Stage.
    pub fn leave_visual_stage(&mut self) {
        if self.stage_fullscreen || self.entering_stage() {
            self.exit_stage_fullscreen();
            return;
        }
        if self.lyrics_sheet_open {
            self.close_lyrics_sheet();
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
    pub fn analysis_sample_rate(&self) -> u32 {
        self.diagnostics
            .as_ref()
            .map_or(self.audio_features.sample_rate, |d| d.source.sample_rate)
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

    #[must_use]
    pub const fn stage_text_edge(&self) -> crate::StageTextEdge {
        self.config.stage_text_edge
    }

    pub fn set_stage_text_edge(&mut self, edge: crate::StageTextEdge) {
        if self.config.stage_text_edge != edge {
            self.config.stage_text_edge = edge;
            self.mark_persistence_dirty();
        }
    }

    #[must_use]
    pub fn typography(&self) -> &wavora_fonts::Typography {
        &self.config.typography
    }

    pub fn set_typography(&mut self, mut value: wavora_fonts::Typography) {
        value.normalize();
        if self.config.typography != value {
            self.config.typography = value;
            self.mark_persistence_dirty();
        }
    }
}
