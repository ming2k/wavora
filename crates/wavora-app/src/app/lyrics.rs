//! Lyrics: loading, active-cue resolution and offset adjustment.
use super::*;
use std::sync::Arc;
use wavora_media::{LoadedLyrics, LyricsFormat, LyricsOrigin};

/// Keep the source and its bounded metadata projection in one generation.
pub(super) struct CurrentLyrics {
    pub(super) track: Option<TrackId>,
    generation: u64,
    // Position epoch and start of the cue selected by click or drag.
    cue_seek: Option<(u64, u64)>,
    index: wavora_domain::LyricIndex,
    content: LyricsContent,
    origin: Option<LyricsOrigin>,
    format: Option<LyricsFormat>,
    text: Option<Arc<str>>,
}

impl CurrentLyrics {
    pub(super) fn new(
        track: Option<TrackId>,
        content: LyricsContent,
        origin: Option<LyricsOrigin>,
        format: Option<LyricsFormat>,
    ) -> Self {
        // The UI can reuse geometry until this immutable snapshot changes.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
        // Metadata is retransmitted in full, including on unrelated tag edits.
        const MAX_METADATA_BYTES: usize = 256 * 1024;
        let text = content
            .plain_text(MAX_METADATA_BYTES)
            .filter(|text| !text.contains('\0'))
            .map(|text| Arc::from(text.as_ref()));
        let index = content
            .timeline()
            .map(wavora_domain::LyricIndex::new)
            .unwrap_or_default();
        Self {
            cue_seek: None,
            generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            index,
            track,
            content,
            origin,
            format,
            text,
        }
    }
}

impl App {
    /// A stable cache key and the matching timing table in document order.
    #[must_use]
    pub fn lyric_timings(&self) -> Option<(u64, &[wavora_domain::LyricTiming])> {
        let lyrics = self.lyrics.as_ref()?;
        Some((lyrics.generation, lyrics.index.timings()))
    }

    #[must_use]
    pub fn lyric_window_at(&self, position_ms: u64) -> Option<wavora_domain::LyricWindow> {
        self.lyrics.as_ref()?.index.window(position_ms)
    }

    /// Up to `max_extra` upcoming cue indices strictly after `next` for
    /// multi-cue VFX lookahead rasterization (ADR-0027 `INV-SYNC-08`).
    #[must_use]
    pub fn lyric_lookahead_after(&self, next: Option<usize>, max_extra: usize) -> Vec<usize> {
        self.lyrics.as_ref().map_or_else(Vec::new, |lyrics| {
            lyrics.index.lookahead_after(next, max_extra)
        })
    }

    #[must_use]
    pub fn lyrics(&self) -> Option<&LyricsDocument> {
        self.lyrics.as_ref()?.content.timeline()
    }

    #[must_use]
    pub fn plain_lyrics(&self) -> Option<&str> {
        match &self.lyrics.as_ref()?.content {
            LyricsContent::Plain(text) => Some(text),
            LyricsContent::Timed(_) => None,
        }
    }

    #[must_use]
    pub fn lyrics_origin(&self) -> Option<&wavora_media::LyricsOrigin> {
        self.lyrics.as_ref()?.origin.as_ref()
    }

    #[must_use]
    pub fn lyrics_format(&self) -> Option<LyricsFormat> {
        self.lyrics.as_ref()?.format
    }

    #[must_use]
    pub fn lyrics_timing(&self) -> Option<wavora_domain::LyricsTiming> {
        Some(self.lyrics.as_ref()?.content.timing())
    }

    #[must_use]
    pub fn has_lyrics(&self) -> bool {
        self.plain_lyrics().is_some() || self.lyrics().is_some_and(|doc| !doc.cues.is_empty())
    }

    /// Last lyrics load failure for the currently selected track, if any.
    ///
    /// Scoped to the active track so switching songs never exposes a stale error.
    #[must_use]
    pub fn lyrics_error(&self) -> Option<&wavora_media::LyricsLoadError> {
        let (track, error) = self.lyrics_error.as_ref()?;
        (*track == self.current_track()?.id).then_some(error)
    }

    /// Localized single-line toast summary for a lyrics load failure.
    #[must_use]
    pub fn format_lyrics_error_summary(
        language: Language,
        error: &wavora_media::LyricsLoadError,
    ) -> String {
        super::playback_io::format_lyrics_load_error(language, error)
    }

    /// Localized source and reason for inline lyrics error UI (where the
    /// heading already states the failure prefix).
    #[must_use]
    pub fn format_lyrics_error_detail(
        language: Language,
        error: &wavora_media::LyricsLoadError,
    ) -> String {
        super::playback_io::format_lyrics_load_error_detail(language, error)
    }

    /// Text-only metadata for both timed and untimed lyrics.
    #[must_use]
    pub fn lyrics_text(&self) -> Option<Arc<str>> {
        let lyrics = self.lyrics.as_ref()?;
        if lyrics.track != Some(self.current_track()?.id) {
            return None;
        }
        lyrics.text.clone()
    }

    pub fn set_lyrics(&mut self, document: Option<LyricsDocument>) {
        self.set_lyrics_content(document.map(|doc| LyricsContent::Timed(Box::new(doc))));
    }

    pub fn set_lyrics_content(&mut self, document: Option<LyricsContent>) {
        self.playback_io.invalidate_lyrics();
        self.lyrics_error = None;
        let track = self.current_track().map(|t| t.id);
        self.replace_lyrics(document.map(|content| CurrentLyrics::new(track, content, None, None)));
    }

    pub fn set_loaded_lyrics(&mut self, loaded: Option<LoadedLyrics>) {
        self.playback_io.invalidate_lyrics();
        self.lyrics_error = None;
        let track = self.current_track().map(|t| t.id);
        self.replace_lyrics(loaded.map(|loaded| {
            CurrentLyrics::new(
                track,
                loaded.content,
                Some(loaded.origin),
                Some(loaded.format),
            )
        }));
    }

    pub(super) fn replace_lyrics(&mut self, lyrics: Option<CurrentLyrics>) {
        if lyrics.is_some() {
            self.lyrics_error = None;
        }
        self.lyrics = lyrics;
        self.transport_changed = true;
        self.lyrics_scroll_current = 0.0;
        self.lyrics_scroll_target = 0.0;
        self.reset_lyrics_scroll_anchor();
    }

    #[must_use]
    pub fn lyrics_path(&self) -> Option<&Path> {
        match self.lyrics_origin()? {
            wavora_media::LyricsOrigin::Sidecar(path) => Some(path),
            wavora_media::LyricsOrigin::Embedded { .. } => None,
        }
    }

    /// Crisp fade-in attack window (in ms) for lyric cue emphasis so perceptual
    /// brightness inflection lands right on the first vocal syllable (ADR-0014 `INV-SYNC-05`).
    pub const LYRIC_CUE_ATTACK_MS: u64 = 90;

    /// Smooth fade-out release window (in ms) as completed lyric lines recede.
    pub const LYRIC_CUE_RELEASE_MS: u64 = 280;

    /// Eye-Voice Span anticipatory scroll lead-in (in ms) before the next cue
    /// starts, applied uniformly to both contiguous and gapped cues (ADR-0014 `INV-SYNC-05`).
    const ANTICIPATION_MS: u64 = 220;

    /// Display-rate interpolated **audible** playhead position in milliseconds,
    /// shifted by `av_sync_offset_ms * playback_speed` (converting wall-clock
    /// hardware latency into source timeline milliseconds) so 2D lyrics, GPU
    /// VFX lyrics, and shader timelines stay locked to what reaches the
    /// listener's ears at any speed (ADR-0014 `INV-SYNC-06`).
    #[must_use]
    pub fn smooth_position_ms(&self) -> u64 {
        let raw = self.raw_smooth_position_ms();
        let offset = self.config.av_sync_offset_ms;
        if offset == 0 || (self.playback_state == PlaybackState::Stopped && raw == 0) {
            return raw;
        }
        let source_offset_ms =
            (f64::from(offset) * f64::from(self.playback_speed.as_f32())).round() as i64;
        let shifted = raw.saturating_add_signed(-source_offset_ms);
        if self.duration_ms > 0 {
            shifted.min(self.duration_ms)
        } else {
            shifted
        }
    }

    #[must_use]
    pub fn active_lyric_cues_at(&self, position_ms: u64) -> Vec<usize> {
        self.lyrics.as_ref().map_or_else(Vec::new, |lyrics| {
            lyrics.index.active_cue_indices(position_ms)
        })
    }

    /// Resolves the single cue index that should sit on the optical focal line
    /// at `position_ms`. Never returns `None` when cues exist: applies
    /// [`Self::ANTICIPATION_MS`] uniformly across both contiguous and gapped
    /// cues so incoming lines glide into focus right as the first syllable
    /// sounds, while holding the previous cue through longer instrumental gaps
    /// (ADR-0014 `INV-SYNC-05`).
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn anchor_lyric_cue_at(&self, position_ms: u64) -> Option<usize> {
        let doc = self.lyrics()?;
        if doc.cues.is_empty() {
            return None;
        }
        // Convert wall-clock Eye-Voice Span anticipation into source timeline ms
        // so the scroll spring always begins ~220 ms of real time before onset.
        let scaled_anticipation_ms = ((Self::ANTICIPATION_MS as f64)
            * f64::from(self.playback_speed.as_f32()))
        .round() as u64;
        let lookahead_ms = position_ms.saturating_add(scaled_anticipation_ms);
        let cutoff = doc.cues.partition_point(|cue| {
            cue.start_ms.saturating_add_signed(doc.offset_ms) <= lookahead_ms
        });
        if cutoff > 0 {
            Some(cutoff - 1)
        } else {
            Some(0)
        }
    }

    /// Resets scroll anchoring when leaving the Lyrics page so re-entering
    /// mid-song immediately snaps to the currently playing cue.
    pub(crate) fn reset_lyrics_scroll_anchor(&mut self) {
        self.lyrics_scroll_initialized = false;
        self.lyrics_scroll_velocity = 0.0;
        self.lyrics_drag_active = false;
        self.lyrics_drag_moved = false;
    }

    /// Whether any lyric cue is currently mid-fade on the Lyrics curtain.
    pub(crate) fn lyrics_cue_transition_animating(&self) -> bool {
        if !self.lyrics_sheet_visible() || self.playback_state != PlaybackState::Playing {
            return false;
        }
        let Some(lyrics) = &self.lyrics else {
            return false;
        };
        let pos = self.smooth_position_ms();
        lyrics
            .index
            .transitioning(pos, Self::LYRIC_CUE_ATTACK_MS, Self::LYRIC_CUE_RELEASE_MS)
    }

    pub fn refresh_current_lyrics(&mut self) {
        let track = self.current_track().map(|track| track.id);
        self.playback_io.expect_error_feedback(track);
        self.request_playback_io(false);
    }

    pub fn seek_to_lyric(&mut self, index: usize) {
        let Some(start) = self
            .lyrics()
            .and_then(|doc| doc.effective_cue_start_ms(index))
        else {
            return;
        };
        self.seek_to_ms(start);
        if let Some(lyrics) = &mut self.lyrics {
            lyrics.cue_seek = Some((self.position_epoch, self.position_ms));
        }
    }

    /// A new transport seek or lyric document invalidates the previous selection.
    #[must_use]
    pub fn lyric_seek_start_ms(&self) -> Option<u64> {
        let (epoch, start) = self.lyrics.as_ref()?.cue_seek?;
        (epoch == self.position_epoch).then_some(start)
    }

    /// Minimum pointer travel (logical px) before a press turns into a drag.
    const DRAG_THRESHOLD_PX: f32 = 4.0;

    #[must_use]
    pub const fn lyrics_drag_active(&self) -> bool {
        self.lyrics_drag_active
    }

    #[must_use]
    pub const fn lyrics_drag_moved(&self) -> bool {
        self.lyrics_drag_active && self.lyrics_drag_moved
    }

    pub fn begin_lyrics_drag(&mut self, pointer_y: f32, current_scroll_y: f32) {
        self.lyrics_drag_active = true;
        self.lyrics_drag_start_y = pointer_y;
        self.lyrics_drag_start_scroll = current_scroll_y;
        self.lyrics_drag_moved = false;
    }

    pub fn update_lyrics_drag(&mut self, pointer_y: f32, max_scroll_y: f32) {
        if !self.lyrics_drag_active {
            return;
        }
        let dy = pointer_y - self.lyrics_drag_start_y;
        if dy.abs() >= Self::DRAG_THRESHOLD_PX {
            self.lyrics_drag_moved = true;
        }
        if self.lyrics_drag_moved {
            let next = (self.lyrics_drag_start_scroll - dy).clamp(0.0, max_scroll_y.max(0.0));
            self.lyrics_scroll_current = next;
            self.lyrics_scroll_target = next;
            self.lyrics_scroll_velocity = 0.0;
            self.lyrics_scroll_initialized = true;
            self.request_animation_frame();
        }
    }

    /// Ends an active lyrics pointer drag. Returns `true` if the gesture
    /// crossed the drag threshold so the caller can snap and seek.
    pub fn end_lyrics_drag(&mut self) -> bool {
        let moved = self.lyrics_drag_active && self.lyrics_drag_moved;
        self.lyrics_drag_active = false;
        self.lyrics_drag_moved = false;
        moved
    }

    /// Advances the critically damped spring keeping the active lyric centered
    /// on the focal line. Wheel scrolling is intentionally ignored: the lyrics
    /// stage is a visual centerpiece driven solely by playback and direct drag.
    pub fn update_lyrics_scroll(
        &mut self,
        active_center_y: Option<f32>,
        viewport_height: f32,
        max_scroll_y: f32,
        focal_ratio: f32,
    ) {
        let max_scroll = max_scroll_y.max(0.0);

        if self.lyrics_drag_active && self.lyrics_drag_moved {
            return;
        }

        if let Some(center_y) = active_center_y {
            let focal_y = viewport_height * focal_ratio;
            self.lyrics_scroll_target = (center_y - focal_y).clamp(0.0, max_scroll);
        }

        if self.lyrics_scroll_initialized {
            let x0 = self.lyrics_scroll_current - self.lyrics_scroll_target;
            if x0.abs() > 0.25 || self.lyrics_scroll_velocity.abs() > 2.0 {
                // Exact closed-form critically damped spring (zero overshoot,
                // C1-smooth glide; omega = 12.5 rad/s seats incoming lines onto
                // the focal center right at vocal onset after 220 ms lead-in).
                const OMEGA: f32 = 12.5;
                let dt = self.last_frame_dt.clamp(1.0 / 240.0, 0.05);
                let exp = (-OMEGA * dt).exp();
                let v0 = self.lyrics_scroll_velocity;
                let c2 = v0 + OMEGA * x0;
                let x1 = (x0 + c2 * dt) * exp;
                let v1 = (v0 - c2 * OMEGA * dt) * exp;
                self.lyrics_scroll_current =
                    (self.lyrics_scroll_target + x1).clamp(0.0, max_scroll);
                self.lyrics_scroll_velocity = v1;
            } else {
                self.lyrics_scroll_current = self.lyrics_scroll_target;
                self.lyrics_scroll_velocity = 0.0;
            }
        } else {
            self.lyrics_scroll_current = self.lyrics_scroll_target;
            self.lyrics_scroll_velocity = 0.0;
            self.lyrics_scroll_initialized = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app(root: &Path) -> App {
        App::new(
            AppConfig::default(),
            PersistenceStore::in_dir(root),
            &[],
            SharedVisualState::default(),
        )
        .expect("create test app")
    }

    #[test]
    fn lyrics_auto_scroll_snaps_on_first_frame_and_glides_smoothly_to_center() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.last_frame_dt = 1.0 / 60.0;

        // First frame initializes directly onto vertical center (center 500 - 600*0.5 = 200).
        app.update_lyrics_scroll(Some(500.0), 600.0, 1200.0, 0.50);
        assert!((app.lyrics_scroll_current - 200.0).abs() < 1e-3);

        // Cue advances by 80px -> target becomes 280.0; spring glides smoothly.
        app.update_lyrics_scroll(Some(580.0), 600.0, 1200.0, 0.50);
        assert!(app.lyrics_scroll_current > 200.0 && app.lyrics_scroll_current < 280.0);
        let stepped = app.lyrics_scroll_current;

        app.update_lyrics_scroll(Some(580.0), 600.0, 1200.0, 0.50);
        assert!(app.lyrics_scroll_current > stepped && app.lyrics_scroll_current <= 280.0);
    }

    #[test]
    fn lyrics_pointer_drag_scrolls_and_reports_release_only_past_threshold() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.lyrics_scroll_current = 200.0;
        app.lyrics_scroll_initialized = true;

        // Tiny press/release below drag threshold -> does NOT trigger snap-seek.
        app.begin_lyrics_drag(300.0, 200.0);
        app.update_lyrics_drag(298.0, 1000.0);
        assert!(!app.end_lyrics_drag());

        // Real upward drag of 120px -> scrolls forward by +120px and triggers snap-seek on release.
        app.begin_lyrics_drag(300.0, 200.0);
        app.update_lyrics_drag(180.0, 1000.0);
        assert!((app.lyrics_scroll_current - 320.0).abs() < 1e-3);
        assert!(app.lyrics_drag_moved());
        assert!(app.end_lyrics_drag());
        assert!(!app.lyrics_drag_active());
    }

    #[test]
    fn smooth_position_ms_freezes_when_paused_and_caps_extrapolation_when_playing() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.duration_ms = 180_000;
        app.position_ms = 10_000;
        app.clock_floor_ms = 10_000;
        app.clock_advancing = true;
        app.position_synced_at = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .expect("subtract 2s");

        app.playback_state = PlaybackState::Paused;
        assert_eq!(app.smooth_position_ms(), 10_000);

        app.playback_state = PlaybackState::Playing;
        assert_eq!(
            app.smooth_position_ms(),
            10_000 + App::MAX_SMOOTH_EXTRAPOLATION_MS
        );

        // Before hardware confirms clock movement (e.g., preroll or sink-latency
        // drain), extrapolation must stay pinned at the anchor even while Playing.
        app.clock_advancing = false;
        assert_eq!(app.smooth_position_ms(), 10_000);
    }

    #[test]
    fn audio_position_event_absorbs_jitter_without_ratcheting_anchor_and_honors_real_seeks() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        let t0 = Instant::now();
        app.duration_ms = 180_000;
        app.playback_state = PlaybackState::Playing;
        app.position_ms = 10_000;
        app.clock_floor_ms = 10_000;
        app.clock_advancing = true;
        app.position_synced_at = t0;

        // Smooth position at +30 ms is 10_030 ms. A hardware poll arriving
        // slightly behind at 10_015 ms (within 40 ms guard) must keep the
        // smooth display monotonic without ratcheting `position_ms` ahead of
        // hardware truth.
        let t1 = t0 + Duration::from_millis(30);
        let before = app.raw_smooth_position_ms_at(t1);
        assert_eq!(before, 10_030);
        app.apply_audio_position(10_015, 180_000, t1);
        assert_eq!(
            app.position_ms, 10_015,
            "hardware anchor must stay locked to hardware truth"
        );
        assert_eq!(
            app.raw_smooth_position_ms_at(t1),
            10_030,
            "smooth display must not twitch backward"
        );
        // Once true clock advances +20 ms past t1 (10_015 + 20 = 10_035),
        // display resumes smoothly in lockstep with hardware.
        assert_eq!(
            app.raw_smooth_position_ms_at(t1 + Duration::from_millis(20)),
            10_035
        );

        // A genuine backward seek (e.g. 5_000 ms, > 40 ms delta) applies immediately.
        let t2 = t1 + Duration::from_millis(32);
        app.apply_audio_position(5_000, 180_000, t2);
        assert_eq!(app.position_ms, 5_000);
        assert_eq!(app.raw_smooth_position_ms_at(t2), 5_000);
    }

    #[test]
    fn startup_and_latency_drain_zero_polls_never_sawtooth_oscillate() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        let t0 = Instant::now();
        app.duration_ms = 180_000;
        app.playback_state = PlaybackState::Playing;
        app.position_ms = 0;
        app.clock_floor_ms = 0;
        app.clock_advancing = false;
        app.position_synced_at = t0;

        // Simulate 400 ms of GStreamer preroll + Bluetooth A2DP sink_latency
        // drain where audio_worker polls `Position(0)` every 32 ms while UI
        // renders every 16 ms. Position must stay rock-solid at 0 ms with zero
        // 0 -> 32 -> 64 -> 0 sawtooth oscillation.
        for poll in 1..=12 {
            let poll_t = t0 + Duration::from_millis(poll * 32);
            let mid_t = t0 + Duration::from_millis(poll * 32 - 16);
            assert_eq!(app.raw_smooth_position_ms_at(mid_t), 0);
            assert_eq!(app.raw_smooth_position_ms_at(poll_t), 0);
            app.apply_audio_position(0, 180_000, poll_t);
            assert_eq!(app.position_ms, 0);
            assert_eq!(app.raw_smooth_position_ms_at(poll_t), 0);
        }

        // The moment audible audio crosses 0 ms, extrapolation engages cleanly
        // and stays strictly monotonic across jittery 32 ms polls and a stall.
        let mut last_display = 0_u64;
        let start_live = t0 + Duration::from_millis(13 * 32);
        let live_polls = [18_u64, 45, 72, 108, 108, 108, 108, 155, 190];
        for (idx, &hw_ms) in live_polls.iter().enumerate() {
            let poll_t = start_live + Duration::from_millis((idx as u64) * 32);
            if idx > 0 {
                let mid_t = start_live + Duration::from_millis((idx as u64) * 32 - 16);
                let mid_pos = app.raw_smooth_position_ms_at(mid_t);
                assert!(
                    mid_pos >= last_display,
                    "monotonicity violated mid-frame: {last_display} -> {mid_pos}"
                );
                last_display = mid_pos;
            }
            let pre_poll = app.raw_smooth_position_ms_at(poll_t);
            assert!(
                pre_poll >= last_display,
                "monotonicity violated pre-poll: {last_display} -> {pre_poll}"
            );
            last_display = pre_poll;

            app.apply_audio_position(hw_ms, 180_000, poll_t);
            let post_poll = app.raw_smooth_position_ms_at(poll_t);
            assert!(
                post_poll >= last_display,
                "monotonicity violated post-poll at hw={hw_ms}: {last_display} -> {post_poll}"
            );
            last_display = post_poll;
        }
        assert!(last_display >= 190);

        // Even a >40 ms stall (e.g. 90 ms late stationary poll while hardware
        // held at 190 ms) must never jump display backward; it holds smoothly
        // until hardware overtakes the display floor.
        let stalled_t = start_live + Duration::from_millis((live_polls.len() as u64) * 32 + 90);
        let pre_stall = app.raw_smooth_position_ms_at(stalled_t);
        assert!(pre_stall >= last_display);
        app.apply_audio_position(190, 180_000, stalled_t);
        assert_eq!(app.position_ms, 190);
        assert_eq!(
            app.raw_smooth_position_ms_at(stalled_t),
            pre_stall,
            "late stationary poll must hold display floor without backward snap"
        );
        // Once hardware catches up past the display floor, clock resumes advancing.
        let resumed_t = stalled_t + Duration::from_millis(120);
        app.apply_audio_position(pre_stall + 25, 180_000, resumed_t);
        assert_eq!(app.raw_smooth_position_ms_at(resumed_t), pre_stall + 25);
        assert_eq!(
            app.raw_smooth_position_ms_at(resumed_t + Duration::from_millis(16)),
            pre_stall + 41
        );
    }

    #[test]
    fn stale_position_and_eos_events_from_prior_epoch_are_ignored_after_seek() {
        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.duration_ms = 180_000;
        app.playback_state = PlaybackState::Playing;
        app.position_ms = 10_000;
        app.seek_ratio = 10_000.0 / 180_000.0;
        let prior_epoch = app.position_epoch;

        // User clicks 60 s on the timeline while playing at 10 s.
        app.seek_to_ms(60_000);
        let seek_epoch = app.position_epoch;
        assert!(seek_epoch > prior_epoch);
        assert_eq!(app.position_ms, 60_000);

        // Stale pre-seek Position and EndOfStream events already buffered in the
        // channel must be discarded instead of flashing the playhead back to 10 s
        // or stopping playback.
        app.handle_audio_event(AudioEvent::Position {
            position_ms: 10_032,
            duration_ms: 180_000,
            epoch: prior_epoch,
        });
        assert_eq!(app.position_ms, 60_000);
        assert!((app.seek_ratio - (60_000.0 / 180_000.0)).abs() < 1e-5);

        app.handle_audio_event(AudioEvent::EndOfStream { epoch: prior_epoch });
        assert_eq!(app.playback_state, PlaybackState::Playing);
        assert_eq!(app.position_ms, 60_000);

        // Once the worker settles at the new epoch, Position updates apply normally.
        app.handle_audio_event(AudioEvent::Position {
            position_ms: 60_150,
            duration_ms: 180_000,
            epoch: seek_epoch,
        });
        assert_eq!(app.position_ms, 60_150);

        // Ratio-based seek updates position, ratio, and advances the epoch.
        app.seek_to_ratio(0.5);
        assert_eq!(app.position_ms, 90_000);
        assert!(app.position_epoch > seek_epoch);

        // `previous()` past 4 s restarts the current track at 0 ms and advances
        // the epoch so stale 90 s position polls cannot bounce the playhead back.
        let before_restart = app.position_epoch;
        app.previous();
        assert_eq!(app.position_ms, 0);
        assert!(app.position_epoch > before_restart);
        app.handle_audio_event(AudioEvent::Position {
            position_ms: 90_040,
            duration_ms: 180_000,
            epoch: before_restart,
        });
        assert_eq!(app.position_ms, 0);
    }

    #[test]
    fn anchor_lyric_cue_holds_through_instrumental_gaps_and_anticipates_next_cue() {
        use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsMetadata};

        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.set_lyrics(Some(LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![
                LyricCue {
                    id: "c1".into(),
                    track_id: "main".into(),
                    start_ms: 5_000,
                    end_ms: Some(8_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "First".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "c2".into(),
                    track_id: "main".into(),
                    start_ms: 12_000,
                    end_ms: Some(15_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Second".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        }));

        // Before first cue -> anchors to cue 0.
        assert_eq!(app.anchor_lyric_cue_at(1_000), Some(0));
        // During first cue -> anchors to cue 0.
        assert_eq!(app.anchor_lyric_cue_at(6_000), Some(0));
        // During instrumental gap (8s..11.7s) -> holds cue 0 (never None).
        assert_eq!(app.anchor_lyric_cue_at(10_000), Some(0));
        // Within anticipatory lead-in -> pre-glides to cue 1.
        assert_eq!(app.anchor_lyric_cue_at(11_800), Some(1));
        // During second cue -> anchors to cue 1.
        assert_eq!(app.anchor_lyric_cue_at(13_000), Some(1));
    }

    #[test]
    fn anchor_lyric_cue_pre_glides_across_contiguous_cues_and_av_sync_shifts_audible_clock() {
        use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsMetadata};

        let sandbox = tempfile::tempdir().unwrap();
        let mut app = test_app(sandbox.path());
        app.duration_ms = 60_000;
        app.position_ms = 10_000;
        app.playback_state = PlaybackState::Paused;
        app.set_lyrics(Some(LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![
                LyricCue {
                    id: "c1".into(),
                    track_id: "main".into(),
                    start_ms: 5_000,
                    end_ms: Some(8_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Contiguous 1".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "c2".into(),
                    track_id: "main".into(),
                    start_ms: 8_000,
                    end_ms: Some(11_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Contiguous 2".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        }));

        // Contiguous cues: 500 ms before boundary stays on cue 0; 150 ms before boundary
        // (within 220 ms Eye-Voice Span anticipation) pre-glides to cue 1.
        assert_eq!(app.anchor_lyric_cue_at(7_500), Some(0));
        assert_eq!(app.anchor_lyric_cue_at(7_850), Some(1));

        // Positive av_sync_offset_ms (+180 ms Bluetooth delay) shifts audible clock backward.
        app.set_av_sync_offset_ms(180);
        assert_eq!(app.av_sync_offset_ms(), 180);
        assert_eq!(app.smooth_position_ms(), 9_820);
        assert_eq!(app.raw_smooth_position_ms(), 10_000);

        // At 2.0× speed, 180 ms of wall-clock Bluetooth delay equals 360 ms of source time,
        // and 220 ms of wall-clock scroll anticipation equals 440 ms of source time.
        app.set_playback_speed(PlaybackSpeed::DOUBLE);
        assert_eq!(app.smooth_position_ms(), 9_640);
        assert_eq!(app.anchor_lyric_cue_at(7_600), Some(1));
        app.set_playback_speed(PlaybackSpeed::NORMAL);

        // Negative av_sync_offset_ms (-50 ms) advances audible clock forward, clamped cleanly.
        app.set_av_sync_offset_ms(-50);
        assert_eq!(app.smooth_position_ms(), 10_050);

        // When Stopped at 0:00, negative offset must not advance past 0.
        app.playback_state = PlaybackState::Stopped;
        app.position_ms = 0;
        assert_eq!(app.smooth_position_ms(), 0);

        // Out-of-range offsets clamp to [-400, +600].
        app.set_av_sync_offset_ms(1_500);
        assert_eq!(app.av_sync_offset_ms(), 600);
        app.set_av_sync_offset_ms(-1_500);
        assert_eq!(app.av_sync_offset_ms(), -400);
    }
}
