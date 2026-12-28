//! Per-frame orchestration: animation gating, the tick loop,
//! presentation decisions, and keyboard shortcuts.
use super::helpers::*;
use super::*;

/// What the host declares about its canvas for one frame.
///
/// The presentation contract accepts exactly one declaration per frame, and
/// the forms are mutually exclusive: a zero-render skip keeps the active
/// cadence (the canvas is unchanged, but the host is still streaming), a
/// static declaration lets the pacer fall back to its idle tick, and
/// declaring neither means a full paint. That contract also fixes the
/// arithmetic around the declaration — a skip can only move the schedule
/// forward and is never re-derived from a render timestamp, and a fresh
/// animation request always outranks a static declaration — so nothing
/// below re-derives a deadline or compensates for a skipped frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationDecision {
    /// Render and present this frame.
    Present,
    /// Content is streaming, but this frame's canvas is pixel-identical to
    /// the presented one: skip begin → clear → paint → present while the
    /// cadence stays active.
    SkipRender,
    /// Nothing is moving: let the pacer decay to its idle tick.
    MarkStatic,
}

/// The signals the single per-frame declaration is derived from.
///
/// Collected as one value so the decision is a pure function of it: `App`
/// reports the signals, [`FrameSignals::decision`] answers, and the render
/// loop only maps that answer onto the platform declarations.
///
/// The fields are independent observations of one frame, not the mutually
/// exclusive phases `struct_excessive_bools` looks for — several are true at
/// once (a playing stage with a live caret), and each is read by a different
/// subsystem, so they stay separate flags rather than collapsing into one
/// state enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub struct FrameSignals {
    /// The transport advanced past a *visibly different* position since the
    /// last presented frame (ADR-0007).
    ///
    /// Deliberately not "playback is active". Presenting on transport state
    /// made a playing application repaint the whole window every display
    /// refresh to advance a timeline knob by a twentieth of a pixel; the
    /// present rate must follow visible change, not transport state. [`App`]
    /// owns the quantization and reports this already-quantized fact, so the
    /// decision below stays a pure function.
    pub transport_advanced: bool,
    /// Host chrome is visually moving (toasts, stage reveal, lyrics scroll).
    pub self_animating: bool,
    /// A text field owns the caret, which blinks on its own clock.
    pub text_input_focused: bool,
    /// Progress of the queue drawer slide, `0.0` (closed) to `1.0` (open).
    pub queue_panel_progress: f32,
    /// The last stage tick changed stage pixels.
    pub visual_frame_changed: bool,
    /// The UI layer produced visible pixel changes this frame (such as newly
    /// uploaded artwork, live RTA spectrum updates, or UI-owned spring motion).
    pub ui_frame_changed: bool,
    /// Host content is still streaming, so the cadence was re-armed for this
    /// frame as well.
    pub streaming: bool,
}

impl FrameSignals {
    /// Whether the presented buffer cannot already show what this frame
    /// would draw.
    #[must_use]
    pub fn must_present(&self) -> bool {
        self.transport_advanced
            || self.self_animating
            || self.text_input_focused
            || queue_panel_moving(self.queue_panel_progress)
            || self.visual_frame_changed
            || self.ui_frame_changed
    }

    /// The one declaration to hand to the platform for this frame.
    #[must_use]
    pub fn decision(&self) -> PresentationDecision {
        if self.must_present() {
            PresentationDecision::Present
        } else if self.streaming {
            PresentationDecision::SkipRender
        } else {
            PresentationDecision::MarkStatic
        }
    }
}

/// Whether the queue drawer is mid-slide; its endpoints are settled states.
fn queue_panel_moving(progress: f32) -> bool {
    progress > f32::EPSILON && progress < 1.0
}

impl App {
    /// Whether a live Visual Stage or VFX Port is currently visible on screen.
    #[must_use]
    pub fn stage_port_visible(&self) -> bool {
        self.lyrics_sheet_visible()
            || (self.view == View::Settings && self.settings_category == SettingsCategory::Vfx)
    }

    /// Whether any visible surface (Visual Stage or Settings → SFX) is
    /// currently consuming live audio analysis.
    #[must_use]
    pub fn audio_analysis_needed(&self) -> bool {
        self.stage_port_visible()
            || (self.view == View::Settings && self.settings_category == SettingsCategory::Sfx)
    }

    /// Reconciles the audio worker's realtime FFT gate with current demand and
    /// clears cached features whenever no consumer is active so stale snapshots
    /// never leak into a later open.
    pub(crate) fn sync_audio_analysis(&mut self) {
        let needed = self.audio_analysis_needed();
        self.audio.set_analysis_enabled(needed);
        if !needed {
            self.audio_features = AudioFeatures::default();
        }
    }

    fn stage_rate(&self) -> StageRate {
        if !self.stage_port_visible() || self.lyrics_sheet_animating() {
            return StageRate::Native;
        }
        StageRate::for_motion(self.vfx_motion(), self.playback_state.is_playing())
    }

    /// The host uses a one-shot deadline instead of spinning at display rate.
    #[must_use]
    pub fn stage_wake_delay(&self) -> Option<Duration> {
        self.stage_port_visible()
            .then(|| self.visual_clock.next_wake())
            .flatten()
            .map(|delay| delay.saturating_sub(self.last_frame.elapsed()))
    }

    /// Whether any time-driven host content is still in flight this frame.
    ///
    /// Gates the *cadence*: while true, `App::tick` keeps re-arming the host
    /// animation request (`animation_callback`) so the platform holds the
    /// active frame rate (smooth hover/caret/input handling) and the stage
    /// clock follows the active host cadence. This is about *when frames run*, not
    /// whether this particular frame presents — see
    /// [`App::presentation_decision`], which is what the render loop acts on.
    #[must_use]
    pub fn animation_pending(&self) -> bool {
        let on_stage_page = self.stage_port_visible();
        if on_stage_page
            && self.stage_rate() == StageRate::Native
            && let Ok(visual) = self.visuals.read()
        {
            // A viewport change (entering/leaving/moving the stage) or live
            // stage animation requires active-rate frames; off-stage playback
            // wakes on demand via AudioController's wakeup callback instead of
            // spinning the UI thread at 60–120 Hz.
            if visual.needs_animation_frame() || visual.content_changed() {
                return true;
            }
        }
        // Chrome sources below are "may start changing pixels within a known
        // window" declarations: they keep active-rate frames flowing while a
        // toast is visible or a queue-card hover dwell has not yet crossed
        // its reveal delay.
        self.self_animating() || self.chrome_animation_window_open()
    }

    /// Host-owned animations that are visually moving right now.
    ///
    /// These change pixels on frames the stage does not touch, so they gate
    /// both the cadence ([`App::animation_pending`]) and whether the current
    /// frame may present ([`App::frame_signals`]).
    pub(crate) fn self_animating(&self) -> bool {
        self.toast_visible_animating()
            || self.playback_mode_toast_visible_animating()
            || self.playback_speed_toast_visible_animating()
            || self.lyrics_sheet_animating()
            || self.lyrics_scroll_animating()
            || self.lyrics_cue_transition_animating()
            || self.fullscreen_chrome_animating()
            || self.lyrics_drag_active
    }

    pub(crate) fn fullscreen_chrome_animating(&self) -> bool {
        let target = f32::from(self.fullscreen_chrome_active());
        (target - self.fullscreen_chrome_opacity).abs() > FULLSCREEN_CHROME_OPACITY_EPSILON
    }

    pub(crate) fn lyrics_sheet_animating(&self) -> bool {
        let target = f32::from(self.lyrics_sheet_open);
        (target - self.lyrics_sheet_progress).abs() > LYRICS_SHEET_SETTLE_EPSILON
            || self.lyrics_sheet_velocity.abs() > LYRICS_SHEET_VELOCITY_EPSILON
    }

    pub(crate) fn lyrics_scroll_animating(&self) -> bool {
        self.lyrics_sheet_visible()
            && ((self.lyrics_scroll_current - self.lyrics_scroll_target).abs() > 0.25
                || self.lyrics_scroll_velocity.abs() > 2.0)
    }

    pub(crate) fn toast_visible_animating(&self) -> bool {
        let Some((_, started_at)) = self.toast.as_ref() else {
            return false;
        };
        toast_animation(
            Instant::now().saturating_duration_since(*started_at),
            self.toast_is_error,
        )
        .is_some()
    }

    pub(crate) fn playback_mode_toast_visible_animating(&self) -> bool {
        self.playback_mode_toast.is_some_and(|(_, started_at)| {
            mode_toast_animation(Instant::now().saturating_duration_since(started_at)).is_some()
        })
    }

    pub(crate) fn playback_speed_toast_visible_animating(&self) -> bool {
        self.playback_speed_toast.is_some_and(|(_, started_at)| {
            mode_toast_animation(Instant::now().saturating_duration_since(started_at)).is_some()
        })
    }
    /// Time windows during which host chrome may change pixels without any
    /// prior signal: a visible toast or the queue-panel slide.
    pub(crate) fn chrome_animation_window_open(&self) -> bool {
        self.toast.is_some()
            || self.playback_mode_toast.is_some()
            || self.playback_speed_toast.is_some()
            || (self.queue_panel_progress > f32::EPSILON && self.queue_panel_progress < 1.0)
            || (self.stage_fullscreen
                && self.fullscreen_chrome_opacity > FULLSCREEN_CHROME_OPACITY_EPSILON)
    }

    /// Whether the *current* frame must actually render and present.
    ///
    /// Evaluated by the build callback after `tick` ran. A false here
    /// promises that the presented buffer already shows exactly what this
    /// build would draw; [`FrameSignals::decision`] then turns that promise,
    /// together with whether the host is still streaming, into the single
    /// declaration the render loop makes.
    #[must_use]
    pub fn frame_needs_present(&self) -> bool {
        self.frame_signals().must_present()
    }

    /// Whether the most recent [`App::tick`] advanced the Visual Stage pixels.
    #[must_use]
    pub fn visual_frame_changed(&self) -> bool {
        self.visual_frame_changed
    }

    /// The signals behind this frame's present/stream decision.
    #[must_use]
    pub fn frame_signals(&self) -> FrameSignals {
        FrameSignals {
            transport_advanced: self.transport_advanced,
            self_animating: self.self_animating() || self.playlists_changed,
            text_input_focused: self.text_input_focused,
            queue_panel_progress: self.queue_panel_progress,
            visual_frame_changed: self.visual_frame_changed,
            ui_frame_changed: self.index_maintenance.ui_changed,
            streaming: false,
        }
    }

    /// Recomputes whether the playhead crossed a *visible* quantum since the
    /// last presented frame (ADR-0007).
    ///
    /// The transport produces visible change, but at a rate of its own: the
    /// elapsed-time text changes once per second, and the timeline knob
    /// travels `timeline_width / duration` per millisecond — 0.07 px per 60 Hz
    /// frame on a three-minute track. Presenting on "playback is active" paid a
    /// full-window GPU pass per display refresh for that, so the decision is
    /// quantized here instead: a frame presents when the text would render a
    /// different string, when the knob would move at least one logical pixel,
    /// or when the transport itself just changed state.
    ///
    /// The quantum is measured against what was last *presented*, not against
    /// the previous tick, so a skipped present cannot accumulate drift: the
    /// next present always shows the true current position.
    fn update_transport_advance(&mut self) {
        let Some(duration_ms) = (self.duration_ms > 0).then_some(self.duration_ms) else {
            self.transport_advanced = std::mem::take(&mut self.transport_changed);
            return;
        };
        let text_changed = self.position_ms / TRANSPORT_TEXT_QUANTUM_MS
            != self.presented_position_ms / TRANSPORT_TEXT_QUANTUM_MS;
        // One logical pixel of knob travel, in milliseconds. A timeline the
        // host has not described yet cannot produce a pixel quantum, so only
        // the text drives presents until the first build reports its width.
        let knob_quantum_ms = if self.timeline_width_px > 0.0 {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            let quantum = (duration_ms as f64 / f64::from(self.timeline_width_px)).ceil() as u64;
            quantum.max(1)
        } else {
            u64::MAX
        };
        let knob_changed = self.position_ms.abs_diff(self.presented_position_ms) >= knob_quantum_ms;
        let advanced = self.transport_changed || text_changed || knob_changed;
        if advanced {
            self.presented_position_ms = self.position_ms;
        }
        self.transport_changed = false;
        self.transport_advanced = advanced;
    }

    /// The playhead ratio to draw on the timeline, quantized to the pixel grid
    /// the knob can actually resolve (ADR-0007).
    ///
    /// A presented frame must be pixel-identical to the previous one when the
    /// playhead moved less than a pixel: handing the widget the raw ratio makes
    /// the UI report damage on the timeline on every audio position event,
    /// which forces a full-window paint no matter what the host declares. Quantizing the
    /// *value* — not just the present decision — is what lets a skipped present
    /// actually skip.
    #[must_use]
    pub fn timeline_ratio(&self) -> f32 {
        // Keep the exact pointer target stable across pixel rounding and audio polls.
        if let TimelineDrag::Preview(ratio) = self.timeline_drag {
            return ratio;
        }
        if self.timeline_width_px <= 0.0 || self.duration_ms == 0 {
            return self.seek_ratio;
        }
        let steps = self.timeline_width_px.max(1.0);
        (self.seek_ratio * steps).round() / steps
    }

    /// Records the drawn width of the timeline, so the knob's pixel quantum
    /// can be computed. Reported by the presentation layer each build; zero
    /// means "not drawn", which falls back to the text quantum alone.
    pub fn set_timeline_width(&mut self, width: f32) {
        self.timeline_width_px = width.max(0.0);
    }

    /// The one canvas declaration to make for this frame (see
    /// [`PresentationDecision`]). `streaming` is the caller's knowledge that
    /// host content is still in flight and the cadence was re-armed this
    /// frame; `ui_frame_changed` reports UI-owned visual updates (artwork
    /// uploads, live RTA spectrum frames, or UI springs) that must present.
    #[must_use]
    pub fn presentation_decision(
        &self,
        streaming: bool,
        ui_frame_changed: bool,
    ) -> PresentationDecision {
        let mut signals = self.frame_signals();
        signals.ui_frame_changed |= ui_frame_changed;
        signals.streaming = streaming;
        signals.decision()
    }

    /// Wheel-step delta of the current frame (captured in [`App::tick`]).
    #[must_use]
    pub fn wheel_scroll_y(&self) -> f32 {
        self.wheel_scroll_y
    }

    pub fn set_wheel_scroll_y(&mut self, scroll_y: f32) {
        self.wheel_scroll_y = scroll_y;
        if self.stage_fullscreen && scroll_y.abs() > f32::EPSILON {
            self.note_fullscreen_activity();
        }
    }

    /// Updates pointer coordinates and primary mouse button transitions for the
    /// current frame (fed by the host runner before `App::tick` and `ui::build`).
    pub fn set_pointer_state(
        &mut self,
        pos: (f32, f32),
        left_down: bool,
        left_pressed: bool,
        left_released: bool,
    ) {
        let moved =
            (pos.0 - self.pointer_pos.0).abs() > 1.0 || (pos.1 - self.pointer_pos.1).abs() > 1.0;
        self.pointer_pos = pos;
        if left_pressed {
            self.timeline_drag = TimelineDrag::Idle;
        }
        self.pointer_left_down = left_down;
        self.pointer_left_pressed = left_pressed;
        self.pointer_left_released = left_released;
        // Capture release even outside the slider. Losing capture cancels the drag.
        if !left_down
            && let TimelineDrag::Preview(ratio) = std::mem::take(&mut self.timeline_drag)
            && left_released
        {
            self.seek_to_ratio(ratio);
        }
        if self.stage_fullscreen && (moved || left_down || left_pressed || left_released) {
            self.note_fullscreen_activity();
        }
    }

    #[must_use]
    pub const fn pointer_pos(&self) -> (f32, f32) {
        self.pointer_pos
    }

    #[must_use]
    pub const fn pointer_left_down(&self) -> bool {
        self.pointer_left_down
    }

    #[must_use]
    pub const fn pointer_left_pressed(&self) -> bool {
        self.pointer_left_pressed
    }

    #[must_use]
    pub const fn pointer_left_released(&self) -> bool {
        self.pointer_left_released
    }

    #[must_use]
    pub const fn last_frame_dt(&self) -> f32 {
        self.last_frame_dt
    }

    pub fn set_text_input_focused(&mut self, focused: bool) {
        self.text_input_focused = focused;
    }

    pub fn handle_action(&mut self, action: ShortcutAction) {
        if action == ShortcutAction::ToggleFullscreen {
            self.toggle_stage_fullscreen();
            return;
        }
        if self.text_input_focused {
            return;
        }
        match action {
            ShortcutAction::TogglePlayback => self.toggle_playback(),
            ShortcutAction::Previous => self.previous(),
            ShortcutAction::Next => self.next(),
            ShortcutAction::VolumeUp => {
                self.volume += Self::VOLUME_STEP;
                self.apply_volume_with_feedback();
            }
            ShortcutAction::VolumeDown => {
                self.volume -= Self::VOLUME_STEP;
                self.apply_volume_with_feedback();
            }
            ShortcutAction::ToggleMute => self.toggle_mute(),
            ShortcutAction::ToggleFavorite => self.toggle_current_favorite(),
            ShortcutAction::ToggleFullscreen => unreachable!("handled above"),
            ShortcutAction::LeaveVisualStage => self.leave_visual_stage(),
            ShortcutAction::CyclePlaybackSpeed => self.cycle_playback_speed(),
            ShortcutAction::CyclePlaybackSpeedReverse => self.cycle_playback_speed_reverse(),
        }
    }

    pub fn tick(&mut self) {
        // The flag above gates on last frame's value; text widgets re-mark it
        // during this frame's build.
        self.text_input_focused = false;
        self.index_maintenance.ui_changed = false;
        // One page, one catalog commit. The drain itself does no I/O and its
        // cost is O(events); everything that touches SQLite happens once, so a
        // frame's library work is a constant number of O(N) refreshes no matter
        // how large the library is or how many events arrived (ADR-0006).
        self.drain_library_events();
        self.playlists_changed = false;
        if self.catalog_checked.elapsed() >= Duration::from_secs(1) {
            self.catalog_checked = Instant::now();
            match self.reload_external_playlists() {
                Ok(changed) => self.playlists_changed = changed,
                Err(error) => self.set_toast(
                    format!("{}: {error}", text(self.language, Key::ReadPlaylistFailed)),
                    true,
                ),
            }
        }
        while let Ok(event) = self.audio.try_recv() {
            self.handle_audio_event(event);
        }

        self.poll_playback_io();
        self.update_transport_advance();

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.last_frame_dt = dt;
        let queue_animation_pending = self.update_queue_panel_animation(dt);
        let lyrics_sheet_pending = self.update_lyrics_sheet_animation(dt);
        let fullscreen_chrome_pending = self.update_fullscreen_chrome_animation(dt);
        // Reset per-frame hover gate after advancing opacity so `ui::build`
        // re-marks it for the next tick whenever the cursor rests on chrome.
        self.fullscreen_chrome_hovered = false;
        if !self.lyrics_sheet_visible() {
            self.reset_lyrics_scroll_anchor();
        }
        let (display_width, display_height) = self.display_size;
        // Independent controls and input keep their normal cadence even when
        // shader motion is limited or frozen.
        let on_stage_page = self.stage_port_visible();
        self.sync_audio_analysis();
        let in_settings_vfx =
            self.view == View::Settings && self.settings_category == SettingsCategory::Vfx;
        let effective_reveal = if self.lyrics_sheet_visible() {
            self.lyrics_sheet_progress
        } else if in_settings_vfx {
            1.0
        } else {
            0.0
        };
        let stage_on_screen = on_stage_page && effective_reveal > 0.0;
        let rate = self.stage_rate();
        let stage_animating =
            stage_presentation_active(on_stage_page, effective_reveal) && rate != StageRate::Still;
        let mut visual_frame_changed = false;
        let animation_pending = if let Some(stage_dt) = self.visual_clock.advance_at(dt, rate) {
            if let Ok(mut visual) = self.visuals.write() {
                // `playing` here drives *presentation* motion (GPU VFX clock,
                // meter ballistics). The measured features flow into the
                // envelopes on every tick regardless of page, so audio
                // awareness never stalls.
                visual.update(
                    stage_dt,
                    display_width,
                    display_height,
                    stage_animating,
                    self.seek_ratio,
                    self.audio_features,
                );
                // One-shot: this stage tick changed pixels whenever the stage
                // is actively animating (time-driven motion for
                // Chroma Wave and external GPU VFX packs) or when audio
                // envelopes are still settling.
                visual_frame_changed =
                    stage_on_screen && (stage_animating || visual.content_changed());
                stage_on_screen && (stage_animating || visual.needs_animation_frame())
            } else {
                false
            }
        } else {
            stage_on_screen
                && self
                    .visuals
                    .read()
                    .is_ok_and(|visual| stage_animating || visual.needs_animation_frame())
        };
        self.visual_frame_changed = visual_frame_changed
            || (stage_on_screen && self.transport_advanced && !self.playback_state.is_playing());
        if (animation_pending && rate == StageRate::Native)
            || queue_animation_pending
            || lyrics_sheet_pending
            || fullscreen_chrome_pending
            || self.lyrics_scroll_animating()
            || self.lyrics_cue_transition_animating()
            || self.lyrics_drag_active
        {
            self.request_animation_frame();
        }
        if self.dirty_persistence && now >= self.persistence_save_due {
            self.save_persistence();
        }
        if let Some(started_at) = self.toast.as_ref().map(|(_, started_at)| *started_at) {
            if toast_animation(
                now.saturating_duration_since(started_at),
                self.toast_is_error,
            )
            .is_some()
            {
                self.request_animation_frame();
            } else {
                self.toast = None;
            }
        }
        if let Some((_, started_at)) = self.playback_mode_toast {
            if mode_toast_animation(now.saturating_duration_since(started_at)).is_some() {
                self.request_animation_frame();
            } else {
                self.playback_mode_toast = None;
            }
        }
        if let Some((_, started_at)) = self.playback_speed_toast {
            if mode_toast_animation(now.saturating_duration_since(started_at)).is_some() {
                self.request_animation_frame();
            } else {
                self.playback_speed_toast = None;
            }
        }
    }

    pub(crate) fn update_queue_panel_animation(&mut self, dt: f32) -> bool {
        let (progress, pending) =
            advance_queue_panel(self.queue_panel_progress, self.queue_panel_open, dt);
        self.queue_panel_progress = progress;
        pending
    }

    /// Advances the critically-damped Lyrics curtain spring by `dt` seconds.
    /// Returns whether more animation frames are required.
    pub fn advance_lyrics_sheet(&mut self, dt: f32) -> bool {
        self.update_lyrics_sheet_animation(dt)
    }

    /// Advances the critically-damped Lyrics curtain spring. Returns whether
    /// more animation frames are required.
    pub(crate) fn update_lyrics_sheet_animation(&mut self, dt: f32) -> bool {
        let (pos, vel, pending) = step_lyrics_sheet_spring(
            self.lyrics_sheet_progress,
            self.lyrics_sheet_velocity,
            self.lyrics_sheet_open,
            dt,
        );
        self.lyrics_sheet_progress = pos;
        self.lyrics_sheet_velocity = vel;
        pending
    }

    /// Advances the fullscreen stage chrome auto-hide opacity. Returns whether
    /// more animation frames are required.
    pub(crate) fn update_fullscreen_chrome_animation(&mut self, dt: f32) -> bool {
        let active = self.fullscreen_chrome_active();
        let (opacity, pending) =
            step_fullscreen_chrome_opacity(self.fullscreen_chrome_opacity, active, dt);
        self.fullscreen_chrome_opacity = opacity;
        pending
    }
}

/// Exact analytical integration of a critically-damped harmonic oscillator
/// (`ζ = 1`) for the bottom-up / top-down Lyrics curtain overlay. Preserves
/// both position and velocity on mid-flight reversals for C1 continuity with
/// zero overshoot or visual snapping.
pub(crate) fn step_lyrics_sheet_spring(
    pos: f32,
    vel: f32,
    open: bool,
    dt: f32,
) -> (f32, f32, bool) {
    let target = f32::from(open);
    let dt = dt.clamp(0.0, 0.1);
    if dt <= 0.0 {
        let pending = (target - pos).abs() > LYRICS_SHEET_SETTLE_EPSILON
            || vel.abs() > LYRICS_SHEET_VELOCITY_EPSILON;
        return (pos, vel, pending);
    }
    let omega = if open {
        LYRICS_SHEET_OPEN_OMEGA
    } else {
        LYRICS_SHEET_CLOSE_OMEGA
    };
    let delta = pos - target;
    let exp = (-omega * dt).exp();
    let next_delta = (delta + (vel + omega * delta) * dt) * exp;
    let next_vel = (vel - (vel + omega * delta) * omega * dt) * exp;
    let next_pos = (target + next_delta).clamp(0.0, 1.0);
    if (target - next_pos).abs() <= LYRICS_SHEET_SETTLE_EPSILON
        && next_vel.abs() <= LYRICS_SHEET_VELOCITY_EPSILON
    {
        (target, 0.0, false)
    } else {
        (next_pos, next_vel, true)
    }
}

/// Smoothly interpolates fullscreen stage chrome opacity toward `1.0` (active)
/// or `0.0` (idle) using frame-rate-independent exponential smoothing.
pub(crate) fn step_fullscreen_chrome_opacity(current: f32, active: bool, dt: f32) -> (f32, bool) {
    let target = f32::from(active);
    let dt = dt.clamp(0.0, 0.1);
    if dt <= 0.0 {
        let pending = (target - current).abs() > FULLSCREEN_CHROME_OPACITY_EPSILON;
        return (current.clamp(0.0, 1.0), pending);
    }
    let alpha = 1.0 - (-dt * FULLSCREEN_CHROME_FADE_RATE).exp();
    let next = (current + (target - current) * alpha).clamp(0.0, 1.0);
    if (target - next).abs() <= FULLSCREEN_CHROME_OPACITY_EPSILON {
        (target, false)
    } else {
        (next, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_curtain_spring_opens_and_closes_without_overshoot_and_closes_faster() {
        let dt = 1.0 / 60.0;
        let mut pos = 0.0;
        let mut vel = 0.0;
        let mut open_frames = 0;
        loop {
            let (next_pos, next_vel, pending) = step_lyrics_sheet_spring(pos, vel, true, dt);
            assert!(
                next_pos >= pos && next_pos <= 1.0,
                "open must be monotonic without overshoot: {pos} -> {next_pos}"
            );
            pos = next_pos;
            vel = next_vel;
            open_frames += 1;
            if !pending {
                break;
            }
            assert!(open_frames < 120, "open spring must settle within 2s");
        }
        assert!((pos - 1.0).abs() < f32::EPSILON && vel.abs() < f32::EPSILON);

        let mut close_frames = 0;
        loop {
            let (next_pos, next_vel, pending) = step_lyrics_sheet_spring(pos, vel, false, dt);
            assert!(
                next_pos <= pos && next_pos >= 0.0,
                "close must be monotonic without undershoot: {pos} -> {next_pos}"
            );
            pos = next_pos;
            vel = next_vel;
            close_frames += 1;
            if !pending {
                break;
            }
            assert!(close_frames < 120, "close spring must settle within 2s");
        }
        assert!(pos.abs() < f32::EPSILON && vel.abs() < f32::EPSILON);
        assert!(
            close_frames < open_frames,
            "close ({close_frames}f) should be snappier than open ({open_frames}f)"
        );
    }

    #[test]
    fn lyrics_curtain_spring_mid_flight_reversal_is_continuous() {
        let dt = 1.0 / 60.0;
        let mut pos = 0.0;
        let mut vel = 0.0;
        // Advance ~120ms into opening (~50% height with strong upward velocity).
        for _ in 0..7 {
            let (next_pos, next_vel, _) = step_lyrics_sheet_spring(pos, vel, true, dt);
            pos = next_pos;
            vel = next_vel;
        }
        assert!(pos > 0.3 && pos < 0.7 && vel > 1.0);
        // Reverse immediately mid-flight: position must not jump on the reversal frame.
        let (rev_pos, rev_vel, pending) = step_lyrics_sheet_spring(pos, vel, false, dt);
        assert!(pending);
        assert!(
            (rev_pos - pos).abs() < 0.08,
            "mid-flight reversal must not jump: {pos} -> {rev_pos}"
        );
        // And after reversal it smoothly settles all the way back to 0.0.
        let mut p = rev_pos;
        let mut v = rev_vel;
        let mut frames = 0;
        loop {
            let (np, nv, still) = step_lyrics_sheet_spring(p, v, false, dt);
            p = np;
            v = nv;
            frames += 1;
            if !still {
                break;
            }
            assert!(frames < 120);
        }
        assert!(p.abs() < f32::EPSILON);
    }

    #[test]
    fn lyrics_curtain_preserves_underlying_view_on_open_and_close() {
        let sandbox = tempfile::tempdir().expect("create app sandbox");
        let store = PersistenceStore::in_dir(sandbox.path());
        let mut app = App::new(
            crate::AppConfig::default(),
            store,
            &[],
            wavora_visuals::SharedVisualState::default(),
        )
        .expect("create app");
        app.view = View::Albums;
        assert!(!app.lyrics_sheet_visible());

        app.open_lyrics_sheet();
        assert_eq!(app.view, View::Albums);
        assert!(app.lyrics_sheet_open());
        assert!(app.lyrics_sheet_visible());
        assert!(!app.lyrics_sheet_settled_open());

        app.open_lyrics_sheet_immediate();
        assert_eq!(app.view, View::Albums);
        assert!(app.lyrics_sheet_settled_open());

        // Closing via Esc / leave_visual_stage keeps underlying view intact and
        // immediately un-settles so the shell renders underneath while sliding down.
        app.leave_visual_stage();
        assert_eq!(app.view, View::Albums);
        assert!(!app.lyrics_sheet_open());
        assert!(!app.lyrics_sheet_settled_open());
        assert!(app.lyrics_sheet_visible());
    }

    #[test]
    fn paused_stage_uses_deadlines_only_in_balanced_mode() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = App::new(
            crate::AppConfig::default(),
            PersistenceStore::in_dir(sandbox.path()),
            &[],
            wavora_visuals::SharedVisualState::default(),
        )
        .unwrap();
        app.open_lyrics_sheet_immediate();
        app.tick();
        assert!(app.stage_wake_delay().is_some());
        assert!(!app.animation_pending());

        app.set_vfx_motion(crate::VfxMotion::Eco);
        app.tick();
        app.tick();
        assert!(app.stage_wake_delay().is_none());
        assert!(!app.animation_pending());
        assert!(!app.visual_frame_changed());

        app.set_vfx_motion(crate::VfxMotion::Smooth);
        app.tick();
        assert!(app.stage_wake_delay().is_none());
        assert!(app.animation_pending());
    }

    #[test]
    fn lyrics_curtain_open_and_close_after_idle_gap_never_teleports_on_frame_1() {
        let sandbox = tempfile::tempdir().expect("create app sandbox");
        let store = PersistenceStore::in_dir(sandbox.path());
        let mut app = App::new(
            crate::AppConfig::default(),
            store,
            &[],
            wavora_visuals::SharedVisualState::default(),
        )
        .expect("create app");

        // Simulate a 5-second idle gap before opening via shortcut/click.
        app.last_frame = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        app.open_lyrics_sheet();
        app.tick();
        assert!(
            app.lyrics_sheet_progress() < 0.15,
            "Frame 1 after idle must not teleport: progress={}",
            app.lyrics_sheet_progress()
        );

        // Simulate a 5-second idle gap while settled open before pressing Esc.
        app.open_lyrics_sheet_immediate();
        app.last_frame = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
        app.close_lyrics_sheet();
        app.tick();
        assert!(
            app.lyrics_sheet_progress() > 0.85,
            "Frame 1 close after idle must not teleport: progress={}",
            app.lyrics_sheet_progress()
        );
    }

    fn sandbox_app() -> (App, tempfile::TempDir) {
        let sandbox = tempfile::tempdir().expect("create app sandbox");
        let store = PersistenceStore::in_dir(sandbox.path());
        let app = App::new(
            crate::AppConfig::default(),
            store,
            &[],
            wavora_visuals::SharedVisualState::default(),
        )
        .expect("create app");
        (app, sandbox)
    }

    #[test]
    fn timeline_release_after_terminal_eos_does_not_restart_playback() {
        let (mut app, sandbox) = sandbox_app();
        app.loaded_uri = Some(format!(
            "file://{}",
            sandbox.path().join("song.flac").display()
        ));
        app.playback_state = PlaybackState::Playing;
        app.duration_ms = 120_000;
        let epoch = app.position_epoch;
        app.set_pointer_state((0.0, 0.0), true, true, false);
        app.edit_timeline(0.25);
        assert_eq!(app.timeline_position_ms(), 30_000);
        app.handle_audio_event(AudioEvent::EndOfStream { epoch });
        let stopped = app.position_epoch;
        assert_ne!(stopped, epoch);
        app.handle_audio_event(AudioEvent::Position {
            epoch,
            position_ms: 119_900,
            duration_ms: 120_000,
        });
        // The native widget can still report motion until the button is released.
        app.edit_timeline(0.5);
        app.set_pointer_state((0.0, 0.0), false, false, true);
        assert_eq!(app.position_epoch, stopped);
        assert_eq!(app.timeline_position_ms(), app.duration_ms);
        assert_eq!(app.playback_state, PlaybackState::Stopped);
        assert!(app.loaded_uri.is_none());
    }

    #[test]
    fn timeline_unknown_duration_does_not_queue_a_future_seek() {
        let (mut app, _sandbox) = sandbox_app();
        let epoch = app.position_epoch;
        app.set_pointer_state((0.0, 0.0), true, true, false);
        app.edit_timeline(0.5);
        app.handle_audio_event(AudioEvent::Position {
            epoch,
            position_ms: 1_000,
            duration_ms: 120_000,
        });
        app.set_pointer_state((0.0, 0.0), false, false, true);
        assert_eq!(app.position_epoch, epoch);
        assert_eq!(app.timeline_position_ms(), 1_000);
    }

    #[test]
    fn timeline_commits_once_and_discards_drags_across_tracks() {
        let (mut app, sandbox) = sandbox_app();
        let path = sandbox.path().join("next.flac");
        let mut next =
            Track::from_path(TrackId::new(), format!("file://{}", path.display()), &path);
        next.duration_ms = 120_000;
        app.insert_track(next);
        app.duration_ms = 120_000;
        let initial = app.position_epoch;
        app.set_pointer_state((0.0, 0.0), true, true, false);
        for ratio in [0.25, 0.5, 0.75] {
            app.edit_timeline(ratio);
            app.handle_audio_event(AudioEvent::Position {
                position_ms: 1000,
                duration_ms: 120_000,
                epoch: initial,
            });
            assert_eq!(app.position_epoch, initial);
            assert!((app.timeline_ratio() - ratio).abs() < f32::EPSILON);
        }
        assert_eq!(app.timeline_position_ms(), 90_000);
        app.set_pointer_state((0.0, 0.0), false, false, true);
        let committed = app.position_epoch;
        assert!(committed > initial);
        assert_eq!(app.position_ms, 90_000);
        app.set_pointer_state((0.0, 0.0), false, false, true);
        assert_eq!(app.position_epoch, committed);
        app.edit_timeline(0.5);
        assert_eq!(app.position_ms, 60_000);

        app.set_pointer_state((0.0, 0.0), true, true, false);
        app.edit_timeline(0.75);
        app.set_pointer_state((0.0, 0.0), false, false, false);
        assert_eq!(app.timeline_position_ms(), 60_000);

        app.set_pointer_state((0.0, 0.0), true, true, false);
        app.edit_timeline(0.25);
        app.play_index(0);
        let next = app.position_epoch;
        app.edit_timeline(0.25);
        app.set_pointer_state((0.0, 0.0), false, false, true);
        assert_eq!(app.position_epoch, next);
        assert_eq!(app.position_ms, 0);
    }

    #[test]
    fn fullscreen_rejection_keeps_browse_and_allows_an_explicit_retry() {
        let (mut app, _sandbox) = sandbox_app();
        app.view = View::Library;
        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        // An ignored request can produce unchanged snapshots or no reply.
        for _ in 0..3 {
            app.observe_stage_fullscreen(false);
            assert!(!app.stage_fullscreen());
            assert!(!app.lyrics_sheet_open());
            assert_eq!(app.take_stage_fullscreen_request(), None);
        }
        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());
        // An external window-manager exit must not send another request.
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());
        assert_eq!(app.view, View::Library);
        assert_eq!(app.take_stage_fullscreen_request(), None);
    }

    #[test]
    fn fullscreen_cancel_does_not_open_lyrics_on_a_late_grant() {
        let (mut app, _sandbox) = sandbox_app();
        app.toggle_stage_fullscreen();
        app.leave_visual_stage();
        assert_eq!(app.take_stage_fullscreen_request(), None);
        app.observe_stage_fullscreen(true);
        assert!(!app.lyrics_sheet_open());
        app.observe_stage_fullscreen(false);
        app.toggle_stage_fullscreen();
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.leave_visual_stage();
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen(true);
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());
        assert_eq!(app.take_stage_fullscreen_request(), None);
    }

    #[test]
    fn fullscreen_rejected_collapse_keeps_the_open_sheet_until_retry_succeeds() {
        let (mut app, _sandbox) = sandbox_app();
        app.open_lyrics_sheet_immediate();
        app.enter_stage_fullscreen();
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);

        app.close_lyrics_sheet();
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_settled_open());
        assert_eq!(app.take_stage_fullscreen_request(), None);

        app.close_lyrics_sheet();
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());
        assert_eq!(app.take_stage_fullscreen_request(), None);
    }

    #[test]
    fn fullscreen_stale_requests_do_not_change_lyrics_on_later_window_manager_actions() {
        let (mut app, _sandbox) = sandbox_app();
        app.enter_stage_fullscreen();
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen_at(true, Instant::now() + Duration::from_secs(30));
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());

        app.open_lyrics_sheet_immediate();
        app.enter_stage_fullscreen();
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        app.close_lyrics_sheet();
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen_at(false, Instant::now() + Duration::from_secs(30));
        assert!(!app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());
    }

    #[test]
    fn fullscreen_from_lyrics_sheet_exits_layered_on_esc() {
        let (mut app, _sandbox) = sandbox_app();
        app.view = View::Albums;
        app.open_lyrics_sheet_immediate();

        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());

        // First Esc exits fullscreen but keeps the Lyrics curtain open.
        app.handle_action(ShortcutAction::LeaveVisualStage);
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());
        assert_eq!(app.take_stage_fullscreen_request(), None);
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());
        assert_eq!(app.view, View::Albums);

        // Second Esc dismisses the Lyrics curtain back to the underlying view.
        app.handle_action(ShortcutAction::LeaveVisualStage);
        assert!(!app.lyrics_sheet_open());
        assert_eq!(app.view, View::Albums);
    }

    #[test]
    fn fullscreen_from_browse_page_opens_and_restores_lyrics_sheet() {
        let (mut app, _sandbox) = sandbox_app();
        app.view = View::Library;
        assert!(!app.lyrics_sheet_open());
        assert!(!app.stage_fullscreen());

        // F11 from browse page opens Lyrics curtain + enters fullscreen.
        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());

        // Exiting fullscreen restores the previous browse page cleanly.
        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());
        assert_eq!(app.view, View::Library);

        // Also works even when a search text input had focus.
        app.set_text_input_focused(true);
        app.handle_action(ShortcutAction::ToggleFullscreen);
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());

        // Closing the lyrics sheet directly also leaves fullscreen.
        app.close_lyrics_sheet();
        assert_eq!(app.take_stage_fullscreen_request(), Some(false));
        assert!(app.stage_fullscreen());
        assert!(app.lyrics_sheet_open());
        app.observe_stage_fullscreen(false);
        assert!(!app.stage_fullscreen());
        assert!(!app.lyrics_sheet_open());
    }

    #[test]
    fn fullscreen_chrome_opacity_fades_smoothly_and_wakes_on_activity() {
        let dt = 1.0 / 60.0;
        let mut opacity = 1.0;
        let mut frames = 0;
        loop {
            let (next, pending) = step_fullscreen_chrome_opacity(opacity, false, dt);
            assert!(next <= opacity && next >= 0.0);
            opacity = next;
            frames += 1;
            if !pending {
                break;
            }
            assert!(frames < 120, "idle fade must settle within 2 seconds");
        }
        assert_eq!(opacity, 0.0);

        let mut wake_frames = 0;
        loop {
            let (next, pending) = step_fullscreen_chrome_opacity(opacity, true, dt);
            assert!(next >= opacity && next <= 1.0);
            opacity = next;
            wake_frames += 1;
            if !pending {
                break;
            }
            assert!(wake_frames < 120, "reveal must settle within 2 seconds");
        }
        assert_eq!(opacity, 1.0);
    }

    #[test]
    fn fullscreen_chrome_stays_visible_while_hovered_even_after_idle_delay() {
        let (mut app, _sandbox) = sandbox_app();
        app.enter_stage_fullscreen();
        assert_eq!(app.take_stage_fullscreen_request(), Some(true));
        app.observe_stage_fullscreen(true);
        assert!(app.fullscreen_chrome_active());

        // Simulate cursor resting still past the idle delay, but hovering chrome.
        app.fullscreen_last_activity = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        assert!(!app.fullscreen_chrome_active());

        app.mark_fullscreen_chrome_hovered();
        assert!(app.fullscreen_chrome_active());
    }

    #[test]
    fn audio_analysis_gates_on_sfx_and_ui_overlays_and_clears_stale_features() {
        let (mut app, _sandbox) = sandbox_app();
        app.view = View::Library;
        app.playback_state = PlaybackState::Playing;
        app.tick();
        assert!(!app.audio_analysis_needed());
        assert!(!app.audio.is_analysis_enabled());

        // Settings -> VFX enables both stage port visibility and live audio analysis.
        app.view = View::Settings;
        app.settings_category = SettingsCategory::Vfx;
        app.tick();
        assert!(app.stage_port_visible());
        assert!(app.audio_analysis_needed());
        assert!(app.audio.is_analysis_enabled());

        // Switching to a non-analysis settings tab (Library/System) disables both.
        app.settings_category = SettingsCategory::Library;
        app.tick();
        assert!(!app.stage_port_visible());
        assert!(!app.audio_analysis_needed());
        assert!(!app.audio.is_analysis_enabled());

        // Settings -> SFX enables live audio analysis on tick without opening the stage port.
        app.settings_category = SettingsCategory::Sfx;
        app.tick();
        assert!(!app.stage_port_visible());
        assert!(app.audio_analysis_needed());
        assert!(app.audio.is_analysis_enabled());

        // A late analysis event must not restore the spectrum after a seek.
        let mut features = AudioFeatures::default();
        features.spectrum[0] = 0.75;
        app.handle_audio_event(AudioEvent::Analysis {
            epoch: app.position_epoch,
            features,
        });
        assert!(app.live_audio_features().spectrum[0] > 0.5);

        let before_seek = app.position_epoch;
        app.seek_to_ms(10);
        app.handle_audio_event(AudioEvent::Analysis {
            epoch: before_seek,
            features,
        });
        assert_eq!(app.live_audio_features().spectrum[0], 0.0);
        app.handle_audio_event(AudioEvent::Analysis {
            epoch: app.position_epoch,
            features,
        });
        assert_eq!(app.live_audio_features().spectrum[0], 0.75);

        app.view = View::Library;
        app.tick();
        assert!(!app.audio_analysis_needed());
        assert!(!app.audio.is_analysis_enabled());
        assert_eq!(
            app.live_audio_features().spectrum[0],
            0.0,
            "stale audio features must be cleared when analysis disables"
        );

        // Switching settings categories reconciles audio analysis immediately
        // without waiting for the next tick().
        app.view = View::Settings;
        app.set_settings_category(SettingsCategory::Library);
        assert!(!app.audio_analysis_needed());
        assert!(!app.audio.is_analysis_enabled());

        app.set_settings_category(SettingsCategory::Sfx);
        assert!(app.audio_analysis_needed());
        assert!(app.audio.is_analysis_enabled());

        app.handle_audio_event(AudioEvent::Analysis {
            epoch: app.position_epoch,
            features,
        });
        assert!(app.live_audio_features().spectrum[0] > 0.5);

        app.set_settings_category(SettingsCategory::Interface);
        assert!(!app.audio_analysis_needed());
        assert!(!app.audio.is_analysis_enabled());
        app.handle_audio_event(AudioEvent::Analysis {
            epoch: app.position_epoch,
            features,
        });
        assert_eq!(app.live_audio_features().spectrum[0], 0.0);
    }

    #[test]
    fn ui_frame_changed_forces_present_over_skip_render() {
        let (mut app, _sandbox) = sandbox_app();
        app.view = View::Library;
        app.tick();

        assert_eq!(
            app.presentation_decision(false, false),
            PresentationDecision::MarkStatic
        );
        assert_eq!(
            app.presentation_decision(true, false),
            PresentationDecision::SkipRender
        );
        assert_eq!(
            app.presentation_decision(true, true),
            PresentationDecision::Present,
            "UI-owned animation/RTA frames must present instead of skipping render"
        );
    }
}
