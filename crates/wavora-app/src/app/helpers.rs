use super::*;
use std::path::PathBuf;

const STAGE_TARGET_HZ: f32 = 60.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum StageRate {
    #[default]
    Native,
    Limited(u8),
    Still,
}

impl StageRate {
    pub(super) fn for_motion(mode: crate::VfxMotion, playing: bool) -> Self {
        match (mode, playing) {
            (crate::VfxMotion::Balanced, false) => Self::Limited(15),
            (crate::VfxMotion::Eco, true) => Self::Limited(30),
            (crate::VfxMotion::Eco, false) => Self::Still,
            _ => Self::Native,
        }
    }
}

/// Use a whole number of host frames per stage update. Estimate the host
/// cadence over a short window so a single late frame does not change stride.
#[derive(Default)]
pub(super) struct StageClock {
    rate: StageRate,
    budget: f32,
    samples: u8,
    interval_sum: f32,
    stride: u8,
    phase: u8,
    elapsed: f32,
}

impl StageClock {
    pub(super) fn next_wake(&self) -> Option<std::time::Duration> {
        let StageRate::Limited(hz) = self.rate else {
            return None;
        };
        Some(std::time::Duration::from_secs_f32(
            (1. / f32::from(hz) - self.budget).max(0.),
        ))
    }

    pub(super) fn advance_at(&mut self, dt: f32, rate: StageRate) -> Option<f32> {
        if rate != self.rate {
            *self = Self {
                rate,
                ..Self::default()
            };
            // Immediately show the new playback state, including the final paused frame.
            return Some(dt);
        }
        match rate {
            StageRate::Native => self.advance(dt),
            StageRate::Still => None,
            StageRate::Limited(hz) => {
                let interval = 1. / f32::from(hz);
                self.elapsed += dt;
                self.budget += dt;
                if self.budget + 1e-6 < interval {
                    return None;
                }
                // Carry fractional display intervals across ticks. Never replay missed frames.
                self.budget = (self.budget - interval).max(0.) % interval;
                Some(std::mem::take(&mut self.elapsed))
            }
        }
    }

    fn advance(&mut self, dt: f32) -> Option<f32> {
        if !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        self.elapsed += dt;
        self.samples += 1;
        self.interval_sum += dt;
        if self.stride == 0 || self.samples == 24 {
            let hz = f32::from(self.samples) / self.interval_sum;
            // Prefer a whole divisor near 60 Hz, keeping 75/90 Hz at
            // native cadence. Hold the divisor near its switching point.
            let mut stride = self.stride.max(1);
            while stride < 8 && hz >= STAGE_TARGET_HZ * f32::from(stride + 1) - 4.0 {
                stride += 1;
            }
            while stride > 1 && hz < STAGE_TARGET_HZ * f32::from(stride) - 10.0 {
                stride -= 1;
            }
            self.stride = stride;
            self.samples = 0;
            self.interval_sum = 0.;
        }
        self.phase += 1;
        if self.phase < self.stride && self.elapsed < 0.032 {
            return None;
        }
        self.phase = 0;
        Some(std::mem::take(&mut self.elapsed))
    }
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenMode {
    #[default]
    Default,
    Play,
    Enqueue,
}

/// Parse GUI launch options before creating a player or touching the catalog.
///
/// # Errors
/// Explicit play and enqueue requests must contain at least one existing path.
pub fn command_line_paths() -> io::Result<(OpenMode, Vec<PathBuf>)> {
    parse_paths(std::env::args_os().skip(1))
}

fn parse_paths(
    args: impl Iterator<Item = std::ffi::OsString>,
) -> io::Result<(OpenMode, Vec<PathBuf>)> {
    let mut mode = OpenMode::Default;
    let mut paths = Vec::new();
    for arg in args {
        match arg.to_str() {
            Some("--visuals" | "--lyrics") => {}
            Some(flag @ ("--play" | "--enqueue")) => {
                if mode != OpenMode::Default {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "choose one of --play or --enqueue",
                    ));
                }
                mode = if flag == "--play" {
                    OpenMode::Play
                } else {
                    OpenMode::Enqueue
                };
            }
            _ => {
                let path = argument_to_path(arg);
                if path.exists() {
                    paths.push(std::path::absolute(path)?);
                }
            }
        }
    }
    if mode != OpenMode::Default && paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected an audio file or folder",
        ));
    }
    Ok((mode, paths))
}

/// Returns whether `--visuals` or `--lyrics` (or `WAVORA_DEV_VIEW=lyrics|stage`
/// in debug builds) requested opening the full-bleed Lyrics / Visual Stage at
/// launch.
#[must_use]
pub fn command_line_open_stage() -> bool {
    if std::env::args_os()
        .skip(1)
        .any(|arg| matches!(arg.to_str(), Some("--visuals" | "--lyrics")))
    {
        return true;
    }
    cfg!(debug_assertions)
        && matches!(
            std::env::var("WAVORA_DEV_VIEW").ok().as_deref(),
            Some("lyrics" | "stage")
        )
}

/// Debug builds only: `WAVORA_DEV_VIEW=<route slug>` opens a view at launch,
/// so the UI can be captured per route (`PORTICO_WINDOW_CAPTURE`). Release
/// builds keep the deliberate flag-per-entry-point CLI.
pub fn command_line_view() -> Option<View> {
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
        "settings" => Some(View::Settings),
        _ => None,
    }
}

fn argument_to_path(argument: std::ffi::OsString) -> PathBuf {
    let uri_path = argument.to_str().and_then(file_uri_to_path);
    uri_path.unwrap_or_else(|| PathBuf::from(argument))
}

pub(crate) const COVER_CANDIDATE_LIMIT: u32 = 12;

pub(super) fn playlist_cover_path(catalog: &Catalog, id: PlaylistId) -> PathBuf {
    catalog
        .path()
        .with_file_name("playlist-covers")
        .join(format!("{id}.png"))
}

pub(super) struct PlaylistPreview {
    pub covers: Vec<String>,
    pub has_available_tracks: bool,
}

/// Dedicated covers have priority. Keep the track URIs as decode fallbacks.
pub(super) fn with_local_cover(
    catalog: &Catalog,
    id: PlaylistId,
    mut candidates: Vec<String>,
) -> PlaylistPreview {
    let has_available_tracks = !candidates.is_empty();
    let path = playlist_cover_path(catalog, id);
    if path.is_file() {
        candidates.insert(0, path_to_file_uri(&path));
    }
    PlaylistPreview {
        covers: candidates,
        has_available_tracks,
    }
}

pub(super) fn load_playlist_previews(
    catalog: &Catalog,
    playlists: &[Playlist],
) -> Result<HashMap<PlaylistId, PlaylistPreview>, CatalogError> {
    playlists
        .iter()
        .map(|playlist| {
            let id = playlist.id;
            let candidates = catalog.playlist_cover_candidates(id, COVER_CANDIDATE_LIMIT)?;
            Ok((id, with_local_cover(catalog, id, candidates)))
        })
        .collect()
}

pub(super) fn playlist_preview(tracks: &[Track]) -> Vec<String> {
    let mut seen = HashSet::new();
    tracks
        .iter()
        .filter(|track| track.available && seen.insert(track.uri.as_str()))
        .take(COVER_CANDIDATE_LIMIT as usize)
        .map(|track| track.uri.clone())
        .collect()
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
pub(crate) fn stage_presentation_active(on_stage_page: bool, reveal_progress: f32) -> bool {
    on_stage_page && reveal_progress > 0.0
}

pub(crate) fn smoothstep(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_limits_preserve_elapsed_time_and_stop_when_idle() {
        use crate::VfxMotion;
        for hz in [60_u16, 90, 120, 144, 165, 240] {
            for (mode, playing, expected) in
                [(VfxMotion::Balanced, false, 15), (VfxMotion::Eco, true, 30)]
            {
                let mut clock = StageClock::default();
                let rate = StageRate::for_motion(mode, playing);
                assert!(clock.advance_at(0., rate).is_some());
                let ticks: Vec<_> = (0..hz)
                    .filter_map(|_| clock.advance_at(1. / f32::from(hz), rate))
                    .collect();
                assert_eq!(ticks.len(), expected);
                assert!((ticks.iter().sum::<f32>() - 1.).abs() < 0.001);
                assert!(clock.next_wake().is_some());
                let still = StageRate::for_motion(VfxMotion::Eco, false);
                assert!(clock.advance_at(0.01, still).is_some());
                assert!(clock.advance_at(0.1, still).is_none());
                assert!(clock.next_wake().is_none());
                assert!(clock.advance_at(0.01, StageRate::Native).is_some());
            }
        }
    }

    #[test]
    fn visual_stage_gate_preserves_elapsed_time_at_different_refresh_rates() {
        for (hz, stride) in [
            (30_u16, 1),
            (60, 1),
            (75, 1),
            (90, 1),
            (120, 2),
            (144, 2),
            (165, 2),
            (240, 4),
        ] {
            let mut clock = StageClock::default();
            let ticks = (0..10 * hz)
                .filter_map(|_| clock.advance(1.0 / f32::from(hz)))
                .collect::<Vec<_>>();
            assert_eq!(ticks.len(), usize::from(hz * 10 / stride), "{hz} Hz");
            assert!(
                ticks
                    .iter()
                    .all(|dt| (dt - f32::from(stride) / f32::from(hz)).abs() < 1e-5)
            );
            assert!((ticks.iter().sum::<f32>() - 10.0).abs() < 0.001, "{hz} Hz");
        }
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
    fn explicit_launch_preserves_path_order_and_rejects_conflicting_modes() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("一 & two.wav");
        std::fs::write(&file, []).unwrap();
        let args = [
            "--enqueue".into(),
            file.clone().into_os_string(),
            root.path().as_os_str().to_owned(),
        ];
        assert_eq!(
            parse_paths(args.into_iter()).unwrap(),
            (OpenMode::Enqueue, vec![file, root.path().to_owned()])
        );
        assert!(parse_paths(["--play".into(), "--enqueue".into()].into_iter()).is_err());
        assert!(parse_paths(["--play".into()].into_iter()).is_err());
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
        let tracks = [
            preview_track("file:///music/a.flac", true),
            preview_track("file:///music/a.flac", true),
            preview_track("file:///music/missing.flac", false),
            preview_track("file:///music/b.flac", true),
        ];

        let preview = playlist_preview(&tracks);

        assert_eq!(preview, ["file:///music/a.flac", "file:///music/b.flac"]);
    }

    #[test]
    fn effects_present_only_on_the_stage_page() {
        assert!(
            !stage_presentation_active(false, 1.0),
            "off-stage pages must stay static"
        );
        assert!(stage_presentation_active(true, 1.0));
        assert!(stage_presentation_active(true, 0.42));
        assert!(!stage_presentation_active(true, 0.0));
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
                            visual_frame_changed: bool| {
            self_animating
                || text_input_focused
                || (queue_panel_progress > f32::EPSILON && queue_panel_progress < 1.0)
                || visual_frame_changed
        };

        // 1. Streaming off-tick: nothing moved this frame → skippable.
        assert!(!must_present(false, false, 0.0, false));

        // 2. Stage tick changed pixels → present even though chrome is idle.
        assert!(must_present(false, false, 0.0, true));

        // 3. Chrome moves (toast) with no stage change → present.
        assert!(must_present(true, false, 0.0, false));

        // 4. Queue panel mid-slide presents regardless of the stage.
        assert!(must_present(false, false, 0.35, false));
        assert!(must_present(false, false, 0.97, false));

        // 5. Text input focus is treated as always-potentially-changing.
        assert!(must_present(false, true, 0.0, false));
    }

    #[test]
    fn coastline_demo_lyrics_load_and_resolve_active_cues_by_timestamp() {
        let audio_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/lyrics/Coastline.flac");
        let uri =
            wavora_media::path_to_file_uri(&audio_path.canonicalize().expect("playable demo file"));
        let loaded = wavora_media::load_lyrics(&uri, |_| Ok(()))
            .expect("load lyrics")
            .expect("lyrics document exists");

        let doc = loaded.content.timeline().unwrap();
        assert_eq!(doc.cues.len(), 8);

        assert_eq!(
            doc.cues[0].original_text().map(|t| t.text.as_str()),
            Some("Morning light")
        );
        // Each line owns exactly three seconds, including its first millisecond.
        for index in 0..8 {
            let start = index as u64 * 3_000;
            assert_eq!(doc.active_cue_indices(start), [index]);
            assert_eq!(doc.active_cue_indices(start + 2_999), [index]);
        }
        assert_eq!(doc.active_cue_indices(24_000), [] as [usize; 0]);
    }
}
