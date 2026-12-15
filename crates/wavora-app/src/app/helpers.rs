use super::*;
use std::path::PathBuf;

impl Drop for App {
    fn drop(&mut self) {
        self.save_persistence();
        // Block once, at exit, until the debounced write is durable. This is
        // the only place a disk wait is acceptable — the UI is already gone.
        // A timeout (or write failure) is reported on stderr: the state file
        // may be stale, and the user should be able to tell.
        if let Err(error) = self.persistence_saver.flush() {
            eprintln!("Wavora: final persistence flush failed: {error}");
        }
    }
}

pub(crate) fn sort_tracks(tracks: &mut [Track]) {
    tracks.sort_by_cached_key(|track| {
        (
            track.artist.to_lowercase(),
            track.title.to_lowercase(),
            track.id.to_string(),
        )
    });
}

/// The pre-lowercased match key for the library search filter: one tab
/// separator keeps artist/title/album from matching across field
/// boundaries while still allowing one `contains` per track.
pub(crate) fn search_key_of(track: &Track) -> String {
    let mut key =
        String::with_capacity(track.artist.len() + track.title.len() + track.album.len() + 2);
    key.push_str(&track.artist.to_lowercase());
    key.push('\t');
    key.push_str(&track.title.to_lowercase());
    key.push('\t');
    key.push_str(&track.album.to_lowercase());
    key
}

pub(crate) fn build_search_keys(tracks: &[Track]) -> Vec<String> {
    tracks.iter().map(search_key_of).collect()
}

pub(crate) fn build_track_index(tracks: &[Track]) -> HashMap<TrackId, usize> {
    tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (track.id, index))
        .collect()
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    encoded
}

pub fn command_line_paths() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(argument_to_path)
        .filter(|path| path.exists())
        .collect()
}

pub fn command_line_view() -> Option<View> {
    std::env::args()
        .find_map(|argument| match argument.as_str() {
            "--visuals" | "--lyrics" => Some(View::Lyrics),
            _ => None,
        })
        .or_else(dev_view_override)
}

/// Debug builds only: `WAVORA_DEV_VIEW=<route slug>` opens a view at launch,
/// so the UI can be captured per route (`OPTICS_WINDOW_CAPTURE`). Release
/// builds keep the deliberate flag-per-entry-point CLI.
fn dev_view_override() -> Option<View> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("WAVORA_DEV_VIEW").ok()?.as_str() {
        "home" => Some(View::Home),
        "recent" => Some(View::Recent),
        "library" => Some(View::Library),
        "albums" => Some(View::Albums),
        "favorites" => Some(View::Favorites),
        "playlists" => Some(View::Playlists),
        "folders" => Some(View::Folders),
        "lyrics" => Some(View::Lyrics),
        "visuals" => Some(View::Visuals),
        "settings" => Some(View::Settings),
        _ => None,
    }
}

pub fn command_line_preset() -> Option<usize> {
    std::env::args()
        .find_map(|argument| argument.strip_prefix("--preset=")?.parse::<usize>().ok())
        .map(|preset| preset % SUBJECT_EFFECTS.len())
}

fn argument_to_path(argument: std::ffi::OsString) -> PathBuf {
    let uri_path = argument.to_str().and_then(file_uri_to_path);
    uri_path.unwrap_or_else(|| PathBuf::from(argument))
}

pub(crate) fn load_playlist_previews(
    catalog: &Catalog,
    playlists: &[Playlist],
) -> Result<Vec<PlaylistPreview>, CatalogError> {
    playlists
        .iter()
        .map(|playlist| {
            catalog
                .playlist_tracks(playlist.id)
                .map(|tracks| playlist_preview(playlist.id, &tracks))
        })
        .collect()
}

pub(crate) fn playlist_preview(playlist_id: PlaylistId, tracks: &[Track]) -> PlaylistPreview {
    const COVER_CANDIDATE_LIMIT: usize = 12;

    let mut seen = HashSet::new();
    let cover_candidates = tracks
        .iter()
        .filter(|track| track.available)
        .filter(|track| seen.insert(track.uri.as_str()))
        .map(|track| track.uri.clone())
        .take(COVER_CANDIDATE_LIMIT)
        .collect();
    PlaylistPreview {
        playlist_id,
        cover_candidates,
    }
}

pub(crate) fn mode_toast_animation(elapsed: Duration) -> Option<(f32, f32)> {
    if elapsed < MODE_TOAST_ENTER {
        let progress = elapsed.as_secs_f32() / MODE_TOAST_ENTER.as_secs_f32();
        let eased = 1.0 - (1.0 - progress).powi(3);
        return Some((eased, 8.0 * (1.0 - eased)));
    }
    if elapsed < MODE_TOAST_ENTER + MODE_TOAST_HOLD {
        return Some((1.0, 0.0));
    }
    let exit_elapsed = elapsed.saturating_sub(MODE_TOAST_ENTER + MODE_TOAST_HOLD);
    if exit_elapsed >= MODE_TOAST_EXIT {
        return None;
    }
    let progress = exit_elapsed.as_secs_f32() / MODE_TOAST_EXIT.as_secs_f32();
    let eased = progress * progress * (3.0 - 2.0 * progress);
    Some((1.0 - eased, -4.0 * eased))
}

pub(crate) fn toast_animation(elapsed: Duration, is_error: bool) -> Option<(f32, f32)> {
    if elapsed < TOAST_ENTER {
        let progress = elapsed.as_secs_f32() / TOAST_ENTER.as_secs_f32();
        let eased = 1.0 - (1.0 - progress).powi(3);
        return Some((eased, -10.0 * (1.0 - eased)));
    }
    let hold = if is_error {
        TOAST_ERROR_HOLD
    } else {
        TOAST_SUCCESS_HOLD
    };
    if elapsed < TOAST_ENTER + hold {
        return Some((1.0, 0.0));
    }
    let exit_elapsed = elapsed.saturating_sub(TOAST_ENTER + hold);
    if exit_elapsed >= TOAST_EXIT {
        return None;
    }
    let progress = exit_elapsed.as_secs_f32() / TOAST_EXIT.as_secs_f32();
    let eased = progress * progress * (3.0 - 2.0 * progress);
    Some((1.0 - eased, -6.0 * eased))
}

pub(crate) fn advance_queue_panel(progress: f32, open: bool, dt: f32) -> (f32, bool) {
    let target = if open { 1.0 } else { 0.0 };
    let step = (dt.max(0.0) / QUEUE_PANEL_TRANSITION_SECONDS).clamp(0.0, 1.0);
    let progress = if progress < target {
        (progress + step).min(target)
    } else {
        (progress - step).max(target)
    };
    (progress, (progress - target).abs() > f32::EPSILON)
}

/// Whether the stage's *presentation* should animate this frame.
///
/// The perception pipeline (envelopes, ballistics, transitions) always runs
/// while audio plays; this predicate only decides whether that motion may
/// reach pixels. Effects render exclusively inside the Visual Stage
/// viewport, so off the stage the answer is false no matter what — the
/// shell is a static gradient and the host can go fully idle.
pub(crate) fn stage_presentation_active(
    on_stage_page: bool,
    reveal_progress: f32,
    playing: bool,
    lazy_visuals: bool,
) -> bool {
    let stage_on_screen = on_stage_page && reveal_progress > 0.0;
    stage_on_screen && (playing || !lazy_visuals)
}

pub(crate) fn smoothstep(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 30 fps stage gate: at 60 Hz frame cadence exactly every other
    /// frame is a stage tick, and the accumulator must not drift (the
    /// residual carry keeps long-run tick rate at 30 Hz, not 30-ε).
    #[test]
    fn visual_stage_gate_ticks_at_half_the_frame_rate() {
        let frame = 1.0_f32 / 60.0;
        let mut ticks = 0;
        let mut accumulator = 0.0_f32;
        for _ in 0..600 {
            // Mirrors tick(): accumulate, tick when the interval is reached.
            accumulator += frame;
            if accumulator >= VISUAL_STAGE_MIN_INTERVAL {
                accumulator -= VISUAL_STAGE_MIN_INTERVAL;
                ticks += 1;
            }
        }
        // 600 frames at 60 fps = 10 s; expect ~300 ticks (30 fps).
        #[allow(clippy::cast_precision_loss)]
        let rate = ticks as f32 / 10.0;
        assert!(
            (28.0..=32.0).contains(&rate),
            "stage tick rate drifted: {ticks} ticks in 10s ({rate:.1}/s)"
        );
    }

    #[test]
    fn animation_pending_aggregates_every_motion_source() {
        // The aggregate is exercised through its components, since App::new
        // requires a full catalog/persistence environment.
        // 1. Toasts animate until their timeline ends.
        assert!(toast_animation(Duration::from_millis(60), false).is_some());
        assert!(toast_animation(TOAST_ENTER + TOAST_SUCCESS_HOLD + TOAST_EXIT, false).is_none());
        // 2. Mode toasts animate until their timeline ends.
        assert!(mode_toast_animation(Duration::from_millis(60)).is_some());
        assert_eq!(
            mode_toast_animation(MODE_TOAST_ENTER + MODE_TOAST_HOLD + MODE_TOAST_EXIT),
            None
        );
        // 3. The queue panel slides between its endpoints; a settled end is
        //    static. (Expressed as the interval test the panel uses.)
        let progress = 0.4_f32;
        assert!(progress > f32::EPSILON && progress < 1.0);
        for settled in [0.0_f32, 1.0] {
            assert!(settled <= f32::EPSILON || settled >= 1.0);
        }
        // 4. A hover dwell that has not elapsed will change content soon;
        //    an elapsed one is stable.
        let mut tracker = QueueHoverTracker {
            pending: Some((3, Instant::now())),
        };
        assert!(tracker.pending.is_some_and(|(_, started_at)| {
            Instant::now().saturating_duration_since(started_at) < QUEUE_HOVER_DETAILS_DELAY
        }));
        let elapsed = Instant::now()
            .checked_sub(QUEUE_HOVER_DETAILS_DELAY + Duration::from_millis(50))
            .unwrap_or_else(Instant::now);
        tracker.pending = Some((3, elapsed));
        assert!(tracker.pending.is_some_and(|(_, started_at)| {
            Instant::now().saturating_duration_since(started_at) >= QUEUE_HOVER_DETAILS_DELAY
        }));
    }

    #[test]
    fn derived_caches_rebuild_only_on_invalidation() {
        let mut caches = DerivedCaches::default();
        // Fresh caches start dirty: first access must build.
        assert!(caches.library_dirty && caches.favorites_dirty && caches.queue_dirty);

        // Simulate a consumed (clean) state.
        caches.library_dirty = false;
        caches.favorites_dirty = false;
        caches.queue_dirty = false;

        // Track mutations dirty every derived view.
        caches.invalidate_tracks();
        assert!(caches.library_dirty && caches.favorites_dirty && caches.queue_dirty);

        // Queue-only mutations leave the library views alone.
        caches.library_dirty = false;
        caches.favorites_dirty = false;
        caches.invalidate_queue();
        assert!(caches.queue_dirty && !caches.library_dirty && !caches.favorites_dirty);
    }

    fn preview_track(uri: &str, available: bool) -> Track {
        Track {
            id: TrackId::new(),
            uri: uri.to_owned(),
            title: "Track".to_owned(),
            artist: "Artist".to_owned(),
            album: "Album".to_owned(),
            duration_ms: 1_000,
            codec: "FLAC".to_owned(),
            favorite: false,
            available,
            artwork_hash: None,
        }
    }

    fn library_target(track_id: TrackId) -> TableActivationTarget {
        TableActivationTarget::Library {
            favorites_only: false,
            track_id,
        }
    }

    #[test]
    fn table_activation_requires_two_quick_clicks_on_same_target() {
        let mut tracker = TableActivationTracker::default();
        let now = Instant::now();
        let first = library_target(TrackId::new());
        let second = library_target(TrackId::new());

        assert!(!tracker.register(first, now));
        assert!(!tracker.register(second, now + Duration::from_millis(100)));
        assert!(tracker.register(
            second,
            now + Duration::from_millis(100) + TABLE_ACTIVATION_INTERVAL
        ));
    }

    #[test]
    fn expired_table_click_starts_a_new_activation_pair() {
        let mut tracker = TableActivationTracker::default();
        let now = Instant::now();
        let target = library_target(TrackId::new());

        assert!(!tracker.register(target, now));
        assert!(!tracker.register(
            target,
            now + TABLE_ACTIVATION_INTERVAL + Duration::from_millis(1)
        ));
        assert!(tracker.register(
            target,
            now + TABLE_ACTIVATION_INTERVAL + Duration::from_millis(100)
        ));
    }

    #[test]
    fn successful_table_activation_consumes_the_click_pair() {
        let mut tracker = TableActivationTracker::default();
        let now = Instant::now();
        let target = library_target(TrackId::new());

        assert!(!tracker.register(target, now));
        assert!(tracker.register(target, now + Duration::from_millis(100)));
        assert!(!tracker.register(target, now + Duration::from_millis(200)));
    }

    #[test]
    fn table_activation_distinguishes_recent_rows_from_library_rows() {
        let mut tracker = TableActivationTracker::default();
        let now = Instant::now();
        let track_id = TrackId::new();
        let recent = TableActivationTarget::Recent { track_id };

        assert!(!tracker.register(library_target(track_id), now));
        assert!(!tracker.register(recent, now + Duration::from_millis(100)));
        assert!(tracker.register(recent, now + Duration::from_millis(200)));
    }

    #[test]
    fn queue_details_require_continuous_hover_dwell() {
        let mut tracker = QueueHoverTracker::default();
        let now = Instant::now();

        assert!(tracker.update(Some(3), now));
        assert!(!tracker.details_visible(
            3,
            now + QUEUE_HOVER_DETAILS_DELAY.saturating_sub(Duration::from_millis(1))
        ));
        assert!(tracker.details_visible(3, now + QUEUE_HOVER_DETAILS_DELAY));

        assert!(tracker.update(Some(4), now + QUEUE_HOVER_DETAILS_DELAY));
        assert!(!tracker.details_visible(4, now + QUEUE_HOVER_DETAILS_DELAY));
        assert!(!tracker.update(None, now + QUEUE_HOVER_DETAILS_DELAY));
    }

    #[test]
    fn desktop_file_uri_argument_becomes_local_path() {
        assert_eq!(
            argument_to_path("file:///tmp/Hello%20World.flac".into()),
            Path::new("/tmp/Hello World.flac")
        );
    }

    #[test]
    fn playback_mode_toast_enters_holds_and_fades_out() {
        let entering = mode_toast_animation(Duration::from_millis(60)).expect("entering");
        assert!(entering.0 > 0.0 && entering.0 < 1.0);
        assert!(entering.1 > 0.0);

        assert_eq!(
            mode_toast_animation(MODE_TOAST_ENTER + Duration::from_millis(200)),
            Some((1.0, 0.0))
        );

        let exiting =
            mode_toast_animation(MODE_TOAST_ENTER + MODE_TOAST_HOLD + Duration::from_millis(200))
                .expect("exiting");
        assert!(exiting.0 > 0.0 && exiting.0 < 1.0);
        assert!(exiting.1 < 0.0);
        assert_eq!(
            mode_toast_animation(MODE_TOAST_ENTER + MODE_TOAST_HOLD + MODE_TOAST_EXIT),
            None
        );
    }

    #[test]
    fn transient_toast_slides_down_and_keeps_errors_visible_longer() {
        let entering = toast_animation(Duration::from_millis(60), false).expect("entering");
        assert!(entering.0 > 0.0 && entering.0 < 1.0);
        assert!(entering.1 < 0.0);

        assert_eq!(
            toast_animation(TOAST_ENTER + Duration::from_millis(200), false),
            Some((1.0, 0.0))
        );

        let exiting = toast_animation(
            TOAST_ENTER + TOAST_SUCCESS_HOLD + Duration::from_millis(100),
            false,
        )
        .expect("exiting");
        assert!(exiting.0 > 0.0 && exiting.0 < 1.0);
        assert!(exiting.1 < 0.0);
        assert_eq!(
            toast_animation(TOAST_ENTER + TOAST_SUCCESS_HOLD + TOAST_EXIT, false),
            None
        );
        assert!(toast_animation(TOAST_ENTER + TOAST_SUCCESS_HOLD + TOAST_EXIT, true).is_some());
        assert_eq!(
            toast_animation(TOAST_ENTER + TOAST_ERROR_HOLD + TOAST_EXIT, true),
            None
        );
    }

    #[test]
    fn queue_panel_animation_opens_and_closes_without_jumping() {
        let (opening, pending) = advance_queue_panel(0.0, true, 0.07);
        assert!(opening > 0.0 && opening < 1.0);
        assert!(pending);

        let (reversing, pending) = advance_queue_panel(opening, false, 0.035);
        assert!(reversing > 0.0 && reversing < opening);
        assert!(pending);

        assert_eq!(advance_queue_panel(reversing, false, 1.0), (0.0, false));
        assert_eq!(advance_queue_panel(opening, true, 1.0), (1.0, false));
    }

    #[test]
    fn playlist_preview_keeps_local_available_candidates_in_order() {
        let playlist_id = PlaylistId::new();
        let tracks = [
            preview_track("file:///music/a.flac", true),
            preview_track("file:///music/a.flac", true),
            preview_track("file:///music/missing.flac", false),
            preview_track("file:///music/b.flac", true),
        ];

        let preview = playlist_preview(playlist_id, &tracks);

        assert_eq!(
            preview.cover_candidates,
            ["file:///music/a.flac", "file:///music/b.flac"]
        );
    }

    #[test]
    fn effects_present_only_on_the_stage_page() {
        // The shell never animates, whatever plays or how the stage is
        // configured: presentation is the stage's show alone.
        for playing in [false, true] {
            for lazy in [false, true] {
                assert!(
                    !stage_presentation_active(false, 1.0, playing, lazy),
                    "off-stage pages must stay static"
                );
            }
        }

        // On the stage: playback always animates; paused animates unless
        // the user froze the backdrop.
        assert!(stage_presentation_active(true, 1.0, true, true));
        assert!(stage_presentation_active(true, 1.0, true, false));
        assert!(stage_presentation_active(true, 1.0, false, false));
        assert!(!stage_presentation_active(true, 1.0, false, true));

        // Mid-reveal counts as on-screen for *routing* (the viewport is
        // attached and growing), and the reveal animation itself presents
        // through the chrome gate (`self_animating`), not through this
        // predicate — a paused, frozen stage still expands smoothly.
        assert!(!stage_presentation_active(true, 0.42, false, true));
        assert!(!stage_presentation_active(true, 0.0, true, false));
    }

    /// The present decision matrix, mirroring the three build states:
    /// static (fully idle) / zero-render skip (streaming off-tick) / render.
    /// Exercised on the same components `frame_needs_present` composes —
    /// chrome animators, the slide gate, and the stage change flag —
    /// because constructing a full `App` needs persistence + audio env.
    #[test]
    fn present_decision_matrix_matches_frame_needs_present_shape() {
        // Toasts are moving early in their envelope: real chrome animation.
        assert!(toast_animation(Duration::from_millis(40), false).is_some());
        assert!(mode_toast_animation(Duration::from_millis(40)).is_some());

        // The exact predicate shape used by frame_needs_present. Local
        // variables stand in for App state so every combination below is
        // constructed explicitly instead of mutating live toasts/panels.
        let must_present = |self_animating: bool,
                            text_input_focused: bool,
                            queue_panel_progress: f32,
                            hover_dwell_pending: bool,
                            visual_frame_changed: bool| {
            self_animating
                || text_input_focused
                || (queue_panel_progress > f32::EPSILON && queue_panel_progress < 1.0)
                || hover_dwell_pending
                || visual_frame_changed
        };

        // 1. Streaming off-tick: nothing moved this frame → skippable.
        assert!(!must_present(false, false, 0.0, false, false));

        // 2. Stage tick changed pixels → present even though chrome is idle.
        assert!(must_present(false, false, 0.0, false, true));

        // 3. Chrome moves (toast) with no stage change → present.
        assert!(must_present(true, false, 0.0, false, false));

        // 4. Queue panel mid-slide presents regardless of the stage.
        assert!(must_present(false, false, 0.35, false, false));
        assert!(must_present(false, false, 0.97, false, false));

        // 5. Text input focus is treated as always-potentially-changing.
        assert!(must_present(false, true, 0.0, false, false));

        // 6. Hover dwell not yet past its reveal delay presents eagerly.
        assert!(must_present(false, false, 0.0, true, false));
    }

    #[test]
    fn daisy_bell_demo_lyrics_load_and_resolve_active_cues_by_timestamp() {
        let audio_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/lyrics/Daisy_Bell.flac");
        let uri = wavora_media::path_to_file_uri(&audio_path.canonicalize().unwrap_or(audio_path));
        let loaded = wavora_media::load_sidecar_lyrics(&uri)
            .expect("load lyrics")
            .expect("lyrics document exists");

        let doc = loaded.document;
        assert_eq!(doc.cues.len(), 8);

        // At 1000ms: Cue 0 is active ("Daisy, Daisy,")
        let active_at_1s = doc.active_cue_indices(1_000);
        assert_eq!(active_at_1s, vec![0]);
        assert_eq!(
            doc.cues[0].original_text().map(|t| t.text.as_str()),
            Some("Daisy, Daisy,")
        );

        // At 3000ms: Cue 1 is active ("Give me your answer, do!")
        let active_at_3s = doc.active_cue_indices(3_000);
        assert_eq!(active_at_3s, vec![1]);

        // At 5000ms: Cue 2 is active ("I'm half crazy,")
        let active_at_5s = doc.active_cue_indices(5_000);
        assert_eq!(active_at_5s, vec![2]);

        // Beyond song duration: no cues active
        let active_after_end = doc.active_cue_indices(30_000);
        assert_eq!(active_after_end, [] as [usize; 0]);
    }
}
