//! Sidecar lyrics: loading, active-cue resolution, offset adjustment, and
//! non-blocking library coverage statistics.
use super::helpers::*;
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use wavora_media::has_sidecar_lyrics;

/// Lazy, background-computed `.ttml` sidecar coverage cache.
#[derive(Default)]
pub(super) struct LyricsCoverageCache {
    generation: u64,
    computed_generation: Option<u64>,
    matched: usize,
    total: usize,
    pending: Option<(u64, Receiver<(usize, usize)>)>,
}

impl LyricsCoverageCache {
    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

impl App {
    /// Returns `(matched_tracks, total_tracks)` for local `.ttml` sidecar
    /// coverage, computing asynchronously on a background thread whenever the
    /// catalog generation advances. Always O(1) on the UI thread.
    #[must_use]
    pub fn lyrics_coverage(&mut self) -> Option<(usize, usize)> {
        if let Some((pending_gen, rx)) = &self.lyrics_coverage.pending {
            match rx.try_recv() {
                Ok((matched, total)) => {
                    self.lyrics_coverage.matched = matched;
                    self.lyrics_coverage.total = total;
                    self.lyrics_coverage.computed_generation = Some(*pending_gen);
                    self.lyrics_coverage.pending = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.lyrics_coverage.pending = None;
                }
            }
        }

        if self.tracks.is_empty() {
            self.lyrics_coverage.matched = 0;
            self.lyrics_coverage.total = 0;
            self.lyrics_coverage.computed_generation = Some(self.lyrics_coverage.generation);
            self.lyrics_coverage.pending = None;
            return Some((0, 0));
        }

        let target_gen = self.lyrics_coverage.generation;
        if self.lyrics_coverage.computed_generation != Some(target_gen)
            && self.lyrics_coverage.pending.is_none()
            && !self.scanning
        {
            let uris: Vec<String> = self.tracks.iter().map(|t| t.uri.clone()).collect();
            let total = uris.len();
            let (tx, rx) = mpsc::channel();
            let wake = self.animation_callback;
            let _ = std::thread::Builder::new()
                .name("wavora-lyrics-coverage".into())
                .spawn(move || {
                    let matched = uris.iter().filter(|uri| has_sidecar_lyrics(uri)).count();
                    let _ = tx.send((matched, total));
                    if let Some(callback) = wake {
                        callback();
                    }
                });
            self.lyrics_coverage.pending = Some((target_gen, rx));
        }

        self.lyrics_coverage
            .computed_generation
            .map(|_| (self.lyrics_coverage.matched, self.lyrics_coverage.total))
    }

    #[must_use]
    pub fn lyrics(&self) -> Option<&LyricsDocument> {
        self.lyrics.as_ref()
    }

    pub fn set_lyrics(&mut self, document: Option<LyricsDocument>) {
        self.lyrics = document;
        self.lyrics_path = None;
        self.lyrics_scroll_current = 0.0;
        self.lyrics_scroll_target = 0.0;
        self.reset_lyrics_scroll_anchor();
    }

    #[must_use]
    pub fn lyrics_path(&self) -> Option<&Path> {
        self.lyrics_path.as_deref()
    }

    /// Maximum forward extrapolation (in ms) between `GStreamer` position polls.
    /// Keeps lyric animations silky at 60–144 fps without drifting if audio stalls.
    const MAX_SMOOTH_EXTRAPOLATION_MS: u64 = 250;

    /// Crisp fade-in attack window (in ms) for lyric cue emphasis so perceptual
    /// brightness inflection lands right on the first vocal syllable (ADR-0014 `INV-SYNC-05`).
    pub const LYRIC_CUE_ATTACK_MS: u64 = 90;

    /// Smooth fade-out release window (in ms) as completed lyric lines recede.
    pub const LYRIC_CUE_RELEASE_MS: u64 = 280;

    /// Eye-Voice Span anticipatory scroll lead-in (in ms) before the next cue
    /// starts, applied uniformly to both contiguous and gapped cues (ADR-0014 `INV-SYNC-05`).
    const ANTICIPATION_MS: u64 = 220;

    /// Display-rate interpolated raw transport playhead in milliseconds (before
    /// applying user `av_sync_offset_ms`). Used internally for hardware clock
    /// re-anchoring and jitter absorption.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(crate) fn raw_smooth_position_ms(&self) -> u64 {
        if self.playback_state != PlaybackState::Playing {
            return self.position_ms;
        }
        let elapsed_secs = Instant::now()
            .saturating_duration_since(self.position_synced_at)
            .as_secs_f64();
        let scaled_ms = (elapsed_secs * 1000.0 * f64::from(self.playback_speed.as_f32())).round();
        let extra_ms = (scaled_ms.max(0.0) as u64).min(Self::MAX_SMOOTH_EXTRAPOLATION_MS);
        let extrapolated = self.position_ms.saturating_add(extra_ms);
        if self.duration_ms > 0 {
            extrapolated.min(self.duration_ms)
        } else {
            extrapolated
        }
    }

    /// Display-rate interpolated **audible** playhead position in milliseconds,
    /// shifted by `av_sync_offset_ms * playback_speed` (converting wall-clock
    /// hardware latency into source timeline milliseconds) so 2D lyrics, GPU
    /// VFX lyrics, and shader timelines stay locked to what reaches the
    /// listener's ears at any speed (ADR-0014 `INV-SYNC-06`).
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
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
    pub fn active_lyric_cues(&self) -> Vec<usize> {
        self.active_lyric_cues_at(self.position_ms)
    }

    #[must_use]
    pub fn active_lyric_cues_at(&self, position_ms: u64) -> Vec<usize> {
        self.lyrics
            .as_ref()
            .map_or_else(Vec::new, |lyrics| lyrics.active_cue_indices(position_ms))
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
        let doc = self.lyrics.as_ref()?;
        if doc.cues.is_empty() {
            return None;
        }
        // Convert wall-clock Eye-Voice Span anticipation into source timeline ms
        // so the scroll spring always begins ~220 ms of real time before onset.
        let scaled_anticipation_ms =
            ((Self::ANTICIPATION_MS as f64) * f64::from(self.playback_speed.as_f32())).round()
                as u64;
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
        let Some(doc) = self.lyrics.as_ref() else {
            return false;
        };
        let pos = self.smooth_position_ms();
        (0..doc.cues.len()).any(|idx| {
            let start_ms = doc.effective_cue_start_ms(idx).unwrap_or(0);
            let end_ms = doc.effective_cue_end_ms(idx).unwrap_or(start_ms + 4_000);
            let in_attack = pos >= start_ms && pos < start_ms + Self::LYRIC_CUE_ATTACK_MS;
            let in_release = pos >= end_ms && pos < end_ms + Self::LYRIC_CUE_RELEASE_MS;
            in_attack || in_release
        })
    }

    pub fn refresh_current_lyrics(&mut self) {
        self.lyrics = None;
        self.lyrics_path = None;
        self.lyrics_scroll_current = 0.0;
        self.lyrics_scroll_target = 0.0;
        self.reset_lyrics_scroll_anchor();
        let Some((track_id, uri, duration_ms)) = self
            .current_track()
            .map(|track| (track.id, track.uri.clone(), track.duration_ms))
        else {
            return;
        };
        match load_sidecar_lyrics(&uri) {
            Ok(Some(loaded)) => {
                let needs_signature = loaded.document.media.as_ref().is_some_and(|media| {
                    media
                        .fingerprints
                        .iter()
                        .any(|fingerprint| fingerprint.algorithm == "wavora-pcm-signature-v1")
                });
                let signature = if needs_signature {
                    match self.catalog.audio_signature(track_id) {
                        Ok(Some(signature)) => Some(hex_bytes(&signature)),
                        Ok(None) => None,
                        Err(error) => {
                            self.set_toast(
                                format!(
                                    "{}: {}: {error}",
                                    text(self.language, Key::LyricsLoadFailed),
                                    text(self.language, Key::LyricsVerifyBindingFailed),
                                ),
                                true,
                            );
                            return;
                        }
                    }
                } else {
                    None
                };
                if let Err(error) = loaded
                    .document
                    .validate_media_binding(duration_ms, signature.as_deref())
                {
                    self.set_toast(
                        format!("{}: {error}", text(self.language, Key::LyricsLoadFailed)),
                        true,
                    );
                    return;
                }
                self.lyrics = Some(loaded.document);
                self.lyrics_path = Some(loaded.path);
            }
            Ok(None) => {}
            Err(error) => self.set_toast(
                format!("{}: {error}", text(self.language, Key::LyricsLoadFailed)),
                true,
            ),
        }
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
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestSandbox(PathBuf);

    impl TestSandbox {
        fn new(label: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "wavora-lyrics-test-{label}-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("create test sandbox");
            Self(root)
        }

        fn app(&self) -> App {
            let store = PersistenceStore::at(
                self.0.join("config.toml"),
                self.0.join("state.toml"),
                self.0.join("user-data.toml"),
            );
            App::new(
                AppConfig::default(),
                AppState::default(),
                UserData::default(),
                store,
                &[],
                SharedVisualState::default(),
            )
            .expect("create test app")
        }
    }

    impl Drop for TestSandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn lyrics_auto_scroll_snaps_on_first_frame_and_glides_smoothly_to_center() {
        let sandbox = TestSandbox::new("auto-scroll");
        let mut app = sandbox.app();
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
        let sandbox = TestSandbox::new("pointer-drag");
        let mut app = sandbox.app();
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
        let sandbox = TestSandbox::new("smooth-pos");
        let mut app = sandbox.app();
        app.duration_ms = 180_000;
        app.position_ms = 10_000;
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
    }

    #[test]
    fn audio_position_event_guards_small_backward_jitter_but_honors_real_seeks() {
        let sandbox = TestSandbox::new("jitter-guard");
        let mut app = sandbox.app();
        app.duration_ms = 180_000;
        app.playback_state = PlaybackState::Playing;
        app.position_ms = 10_000;
        app.position_synced_at = Instant::now()
            .checked_sub(Duration::from_millis(30))
            .expect("subtract 30ms");

        // Smooth position is ~10_030 ms. A hardware poll slightly behind (10_015 ms,
        // within the 40 ms jitter guard) must not twitch backwards.
        let before = app.smooth_position_ms();
        app.handle_audio_event(AudioEvent::Position {
            position_ms: 10_015,
            duration_ms: 180_000,
        });
        assert!(
            app.position_ms >= before,
            "small backward jitter should be absorbed: before={before} after={}",
            app.position_ms
        );

        // A genuine backward seek (e.g. 5_000 ms, > 40 ms delta) must apply immediately.
        app.handle_audio_event(AudioEvent::Position {
            position_ms: 5_000,
            duration_ms: 180_000,
        });
        assert_eq!(app.position_ms, 5_000);
    }

    #[test]
    fn anchor_lyric_cue_holds_through_instrumental_gaps_and_anticipates_next_cue() {
        use wavora_domain::{LyricCue, LyricText, LyricTrack, LyricsMetadata};

        let sandbox = TestSandbox::new("anchor-cue");
        let mut app = sandbox.app();
        app.lyrics = Some(LyricsDocument {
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
        });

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

        let sandbox = TestSandbox::new("contiguous-and-av-sync");
        let mut app = sandbox.app();
        app.duration_ms = 60_000;
        app.position_ms = 10_000;
        app.playback_state = PlaybackState::Paused;
        app.lyrics = Some(LyricsDocument {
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
        });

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
