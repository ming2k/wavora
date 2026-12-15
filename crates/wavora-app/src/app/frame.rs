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
    /// An unrevealed queue-card hover dwell will change content at its deadline.
    pub hover_dwell_pending: bool,
    /// The last stage tick changed stage pixels.
    pub visual_frame_changed: bool,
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
            || self.hover_dwell_pending
            || self.visual_frame_changed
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
    /// Whether any time-driven host content is still in flight this frame.
    ///
    /// Gates the *cadence*: while true, `App::tick` keeps re-arming the host
    /// animation request (`animation_callback`) so the platform holds the
    /// active frame rate (smooth hover/caret/input handling) and the stage
    /// clock advances at its 30 fps cap. This is about *when frames run*, not
    /// whether this particular frame presents — see
    /// [`App::presentation_decision`], which is what the render loop acts on.
    #[must_use]
    pub fn animation_pending(&self) -> bool {
        if self.playback_state.is_active() {
            return true;
        }
        if let Ok(visual) = self.visuals.read() {
            // A viewport change (entering/leaving/moving the stage) leaves
            // the presented frame stale even though the shell itself is
            // static — exactly one repaint is required to route the scene
            // to its new rect.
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
            || (self.visuals_reveal_progress > f32::EPSILON && self.visuals_reveal_progress < 1.0)
            || self.lyrics_scroll_animating()
    }

    pub(crate) fn lyrics_scroll_animating(&self) -> bool {
        self.view == View::Lyrics
            && (self.lyrics_scroll_current - self.lyrics_scroll_target).abs() > 0.4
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
    /// prior signal: a visible toast, the queue-panel slide, or a queue-card
    /// hover dwell that could still cross its reveal delay.
    pub(crate) fn chrome_animation_window_open(&self) -> bool {
        let now = Instant::now();
        self.toast.is_some()
            || self.playback_mode_toast.is_some()
            || self.playback_speed_toast.is_some()
            || (self.queue_panel_progress > f32::EPSILON && self.queue_panel_progress < 1.0)
            || self.queue_hover.pending.is_some_and(|(_, started_at)| {
                now.saturating_duration_since(started_at) < QUEUE_HOVER_DETAILS_DELAY
            })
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

    /// The signals behind this frame's present/stream decision.
    #[must_use]
    pub fn frame_signals(&self) -> FrameSignals {
        FrameSignals {
            transport_advanced: self.transport_advanced,
            self_animating: self.self_animating(),
            text_input_focused: self.text_input_focused,
            queue_panel_progress: self.queue_panel_progress,
            hover_dwell_pending: self.chrome_hover_dwell_pending(),
            visual_frame_changed: self.visual_frame_changed,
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
    /// frame; without it the same signals collapse to a static declaration.
    #[must_use]
    pub fn presentation_decision(&self, streaming: bool) -> PresentationDecision {
        FrameSignals {
            streaming,
            ..self.frame_signals()
        }
        .decision()
    }

    pub(crate) fn chrome_hover_dwell_pending(&self) -> bool {
        self.queue_hover.pending.is_some_and(|(_, started_at)| {
            Instant::now().saturating_duration_since(started_at) < QUEUE_HOVER_DETAILS_DELAY
        })
    }

    /// Wheel-step delta of the current frame (captured in [`App::tick`]).
    #[must_use]
    pub fn wheel_scroll_y(&self) -> f32 {
        self.wheel_scroll_y
    }

    pub fn set_wheel_scroll_y(&mut self, scroll_y: f32) {
        self.wheel_scroll_y = scroll_y;
    }

    pub fn set_text_input_focused(&mut self, focused: bool) {
        self.text_input_focused = focused;
    }

    pub fn handle_action(&mut self, action: ShortcutAction) {
        if self.text_input_focused {
            return;
        }
        match action {
            ShortcutAction::TogglePlayback => self.toggle_playback(),
            ShortcutAction::Previous => self.previous(),
            ShortcutAction::Next => self.next(),
            ShortcutAction::VolumeUp => {
                self.volume += 0.05;
                self.apply_volume_with_feedback();
            }
            ShortcutAction::VolumeDown => {
                self.volume -= 0.05;
                self.apply_volume_with_feedback();
            }
            ShortcutAction::ToggleMute => self.toggle_mute(),
            ShortcutAction::ToggleFavorite => self.toggle_current_favorite(),
            ShortcutAction::LeaveVisualStage => self.leave_visual_stage(),
            ShortcutAction::CyclePlaybackSpeed => self.cycle_playback_speed(),
            ShortcutAction::CyclePlaybackSpeedReverse => self.cycle_playback_speed_reverse(),
        }
    }

    pub fn tick(&mut self) {
        // The flag above gates on last frame's value; text widgets re-mark it
        // during this frame's build.
        self.text_input_focused = false;
        // One page, one catalog commit. The drain itself does no I/O and its
        // cost is O(events); everything that touches SQLite happens once, so a
        // frame's library work is a constant number of O(N) refreshes no matter
        // how large the library is or how many events arrived (ADR-0006).
        self.drain_library_events();
        while let Ok(event) = self.audio.try_recv() {
            self.handle_audio_event(event);
        }

        self.update_transport_advance();

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let queue_animation_pending = self.update_queue_panel_animation(dt);
        let visuals_reveal_pending = self.update_visuals_reveal(dt);
        let (display_width, display_height) = self.display_size;
        // Visuals animate whenever audio is playing — the backdrop is the
        // app's identity on every tab, not just the Visual Stage. With
        // `lazy_visuals` unset they also keep drifting while paused.
        // Previously the audio features were zeroed on every non-Visuals
        // tab during playback, leaving a near-black static backdrop that
        // read as "the effects are off".
        // The perception pipeline stays live whenever audio plays — the
        // envelopes, metric ballistics, and preset transitions are the
        // app's audio awareness and must not stall on whatever page is
        // showing. Whether that motion *presents* is a separate question:
        // effects render only inside the Visual Stage viewport, so off the
        // stage nothing visible animates and the host can go fully idle.
        let on_stage_page = self.view == View::Lyrics || self.view == View::Visuals;
        let stage_on_screen = on_stage_page && self.visuals_reveal_progress > 0.0;
        let stage_animating = stage_presentation_active(
            on_stage_page,
            self.visuals_reveal_progress,
            self.playback_state.is_playing(),
            self.config.lazy_visuals,
        );
        // 30 fps cap for the audio-reactive stage. The display runs the
        // event loop at its active rate, but only stage ticks re-render:
        // off-tick frames are declared static (Optics skips the whole
        // acquire → paint → present cycle, GPU idle), which halves the
        // render-engine budget the desktop compositor competes for on a
        // shared iGPU. Without the cap a playing stage redrew the full
        // window at 60 fps (measured 93-99% render-engine busy) and the
        // 120 Hz desktop cursor visibly stuttered. 30 fps is imperceptible
        // for ambient music visuals.
        self.visual_accumulator += dt;
        let visual_tick = self.visual_accumulator >= VISUAL_STAGE_MIN_INTERVAL;
        let mut visual_frame_changed = false;
        let animation_pending = if let Ok(mut visual) = self.visuals.write() {
            if visual_tick {
                let stage_dt = VISUAL_STAGE_MIN_INTERVAL
                    + (self.visual_accumulator - VISUAL_STAGE_MIN_INTERVAL);
                self.visual_accumulator = 0.0;
                // `playing` here drives *presentation* motion (starfield
                // drift, meter ballistics). The measured features flow into
                // the envelopes on every tick regardless of page, so audio
                // awareness never stalls.
                visual.update(
                    stage_dt,
                    display_width,
                    display_height,
                    stage_animating,
                    self.seek_ratio,
                    self.audio_features,
                    &self.visual_stage,
                );
                // One-shot: this stage tick may have changed pixels. The
                // render loop consults it (through frame_signals) to decide
                // between render / zero-render skip on streaming frames.
                // Off-tick frames deliberately leave it false.
                visual_frame_changed = stage_on_screen && visual.content_changed();
            }
            // Cadence only: keep requesting frames while the stage is the
            // show — the starfield drifts even while paused unless the user
            // froze the backdrop. Off the stage nothing animates and the
            // host falls fully idle. Whether any *given* frame presents is
            // the presentation decision's job (build side).
            stage_on_screen && (stage_animating || visual.needs_animation_frame())
        } else {
            false
        };
        self.visual_frame_changed = visual_frame_changed;
        if animation_pending || queue_animation_pending || visuals_reveal_pending {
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

    /// Advances the bottom-up Visual Stage reveal. Returns whether frames
    /// are still animating.
    pub(crate) fn update_visuals_reveal(&mut self, dt: f32) -> bool {
        let target = f32::from(self.view == View::Lyrics || self.view == View::Visuals);
        let step = (dt.max(0.0) / VISUALS_REVEAL_SECONDS).clamp(0.0, 1.0);
        let progress = if self.visuals_reveal_progress < target {
            (self.visuals_reveal_progress + step).min(target)
        } else {
            (self.visuals_reveal_progress - step).max(target)
        };
        let pending = (progress - target).abs() > f32::EPSILON;
        self.visuals_reveal_progress = progress;
        pending
    }

    /// Eased 0→1 progress of the bottom-up Visual Stage reveal.
    /// Eased 0→1 progress of the bottom-up Visual Stage reveal.
    #[must_use]
    pub fn visuals_reveal(&self) -> f32 {
        smoothstep(self.visuals_reveal_progress)
    }
}
