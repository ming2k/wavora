use crate::artwork::{
    ArtworkCache, ArtworkGallery, clear_resolved_artwork_hashes, configure_artwork_store,
};
use crate::ui::icons::Icons;
use portico_app::ui::{MouseButton, key};
use portico_app::window::{record_mark_static, request_frame_skip_render};
use portico_app::{Application, Config, DevtoolsMode, StartHost, StopHost};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use thiserror::Error;
use wavora_app::{
    App, AppError, OpenMode, PersistenceStore, PresentationDecision, ShortcutAction, View,
    command_line_open_stage, command_line_paths, command_line_view, discover_default_music_dir,
};
use wavora_i18n::{Key, text};
#[cfg(windows)]
pub use wavora_visuals::vfx::check_graphics;
use wavora_visuals::{VisualRenderer, shared_state};

/// Opt-in host present decisions, not compositor or GPU completion times.
/// No timer thread or wakeups are needed while the window is static.
struct PresentLog {
    since: Instant,
    previous: Option<Instant>,
    count: u64,
    intervals: Vec<u128>,
}

impl PresentLog {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            previous: None,
            count: 0,
            intervals: Vec::with_capacity(1200),
        }
    }

    fn record(&mut self, now: Instant, streaming: bool) {
        self.count += 1;
        if streaming && let Some(previous) = self.previous {
            self.intervals
                .push(now.duration_since(previous).as_micros());
        }
        self.previous = streaming.then_some(now);
        let elapsed = now.duration_since(self.since);
        if elapsed >= Duration::from_secs(5) {
            self.intervals.sort_unstable();
            let percentile = |p: usize| {
                self.intervals
                    .get(self.intervals.len().saturating_sub(1) * p / 100)
                    .copied()
                    .unwrap_or(0)
            };
            eprintln!(
                "[wavora] {} presents in {:.2}s, active intervals (µs) n={} p50={} p95={} p99={} max={}",
                self.count,
                elapsed.as_secs_f64(),
                self.intervals.len(),
                percentile(50),
                percentile(95),
                percentile(99),
                percentile(100)
            );
            self.since = now;
            self.intervals.clear();
            self.count = 0;
        }
    }
}

#[derive(Debug, Error)]
pub enum UiError {
    #[error("launch request: {0}")]
    Launch(#[from] std::io::Error),
    #[error(transparent)]
    App(#[from] AppError),
    #[error(
        "the linked {library} is {found}, but this build needs {}.{}.{}. \
         Rebuild the native libraries from the same source as the Rust bindings, then check \
         `pkg-config --modversion portico-app portico-window portico-ui optics-gfx`",
        expected.0,
        expected.1,
        expected.2
    )]
    GraphicsVersionMismatch {
        library: &'static str,
        found: String,
        expected: (u32, u32, u32),
    },
    #[error(transparent)]
    Persistence(#[from] wavora_app::PersistenceError),
    #[error(transparent)]
    Window(#[from] portico_app::RunError),
}

/// Minimum graphics SDK pair for Windows storage kernels and native captions.
pub const MINIMUM_LINKED_OPTICS: (u32, u32, u32) = (0, 0, 143);
pub const MINIMUM_LINKED_PORTICO: (u32, u32, u32) = (0, 0, 7);

// A pre-1.0 patch release may change C descriptor layouts. The dependency
// floor controls the release pin. The selected headers control the binary ABI.
const GFX_VERSION: (u32, u32, u32) = (
    portico_app::gfx::sys::OPTICS_GFX_VERSION_MAJOR,
    portico_app::gfx::sys::OPTICS_GFX_VERSION_MINOR,
    portico_app::gfx::sys::OPTICS_GFX_VERSION_PATCH,
);
const PORTICO_VERSION: (u32, u32, u32) = (
    portico_app::window::sys::PORTICO_WINDOW_VERSION_MAJOR,
    portico_app::window::sys::PORTICO_WINDOW_VERSION_MINOR,
    portico_app::window::sys::PORTICO_WINDOW_VERSION_PATCH,
);

const fn packed_version((major, minor, patch): (u32, u32, u32)) -> u32 {
    (major << 16) | (minor << 8) | patch
}

const PORTICO_ABI: u32 = packed_version(PORTICO_VERSION);
const _: () = {
    assert!(PORTICO_ABI >= packed_version(MINIMUM_LINKED_PORTICO));
    assert!(
        PORTICO_ABI
            == packed_version((
                portico_app::ui::sys::PORTICO_UI_VERSION_MAJOR,
                portico_app::ui::sys::PORTICO_UI_VERSION_MINOR,
                portico_app::ui::sys::PORTICO_UI_VERSION_PATCH,
            ))
    );
    assert!(packed_version(GFX_VERSION) >= packed_version(MINIMUM_LINKED_OPTICS));
};

fn check_library(
    library: &'static str,
    expected: (u32, u32, u32),
    number: u32,
    version: &str,
) -> Result<(), UiError> {
    if number != packed_version(expected) {
        return Err(UiError::GraphicsVersionMismatch {
            library,
            expected,
            found: version.to_owned(),
        });
    }
    Ok(())
}

fn require_supported_graphics() -> Result<(), UiError> {
    for (library, expected, number, version) in [
        (
            "libportico_app",
            PORTICO_VERSION,
            portico_app::version_number(),
            portico_app::version(),
        ),
        (
            "libportico_window",
            PORTICO_VERSION,
            portico_app::window::version_number(),
            portico_app::window::version(),
        ),
        (
            "libportico_ui",
            PORTICO_VERSION,
            portico_app::ui::version_number(),
            portico_app::ui::version(),
        ),
        (
            "liboptics_gfx",
            GFX_VERSION,
            portico_app::gfx::version_number(),
            portico_app::gfx::version(),
        ),
    ] {
        check_library(library, expected, number, version)?;
    }
    Ok(())
}

// Empty Favorites has no search field to receive Ctrl+F.
fn search_view(current: View, favorite_count: usize) -> View {
    if current == View::Albums {
        View::Albums
    } else if current == View::Favorites && favorite_count > 0 {
        View::Favorites
    } else {
        View::Library
    }
}

/// Maps a pressed key to a transport action.
#[must_use]
pub fn shortcut_action(k: i32) -> Option<ShortcutAction> {
    const KEY_SPACE: i32 = b' ' as i32;
    const KEY_MUTE: i32 = b'm' as i32;
    const KEY_FAVORITE: i32 = b'f' as i32;
    const KEY_SPEED_DOWN: i32 = b'[' as i32;
    const KEY_SPEED_UP: i32 = b']' as i32;
    match k {
        KEY_SPACE => Some(ShortcutAction::TogglePlayback),
        key::LEFT => Some(ShortcutAction::Previous),
        key::RIGHT => Some(ShortcutAction::Next),
        key::UP => Some(ShortcutAction::VolumeUp),
        key::DOWN => Some(ShortcutAction::VolumeDown),
        KEY_MUTE => Some(ShortcutAction::ToggleMute),
        KEY_FAVORITE => Some(ShortcutAction::ToggleFavorite),
        KEY_SPEED_DOWN => Some(ShortcutAction::CyclePlaybackSpeedReverse),
        KEY_SPEED_UP => Some(ShortcutAction::CyclePlaybackSpeed),
        key::F11 => Some(ShortcutAction::ToggleFullscreen),
        key::ESCAPE => Some(ShortcutAction::LeaveVisualStage),
        _ => None,
    }
}

/// The runtime `DevTools` activation policy (Optics ADR-0195).
///
/// `Config::inspector` and its built-in `F12` binding were deleted; the
/// replacement is a policy, and the platform shortcut (`Ctrl+Shift+I`, or
/// `Cmd+Option+I` on macOS) belongs to `libportico_app`. Portico compiles
/// `DevTools` out of release builds, so the host only chooses *activation*:
/// a debug host is the build a developer runs, so the shortcut is live
/// immediately, while a release host defers to the operator
/// (`PORTICO_DEVTOOLS=1` or `=open`) if it was linked against a Portico build
/// with `-Ddevtools=enabled`.
const fn devtools_mode() -> DevtoolsMode {
    if cfg!(debug_assertions) {
        DevtoolsMode::On
    } else {
        DevtoolsMode::Env
    }
}

/// Splits CLI path arguments into `(audio_paths, vfx_pack_paths)` so `.wvfx`
/// archives passed on the command line route directly into the VFX installer
/// instead of being rejected as unsupported audio files.
fn partition_cli_paths(
    paths: Vec<std::path::PathBuf>,
) -> (Vec<std::path::PathBuf>, Vec<std::path::PathBuf>) {
    let mut audio = Vec::with_capacity(paths.len());
    let mut vfx = Vec::new();
    for path in paths {
        let is_wvfx = path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wvfx"));
        if is_wvfx {
            vfx.push(path);
        } else {
            audio.push(path);
        }
    }
    (audio, vfx)
}

/// Starts Wavora and runs the Portico event loop until the window closes.
///
/// # Errors
///
/// Returns [`UiError::GraphicsVersionMismatch`] when the linked graphics libraries do not
/// match the build headers, and otherwise when configuration storage,
/// worker creation, or the platform window/event loop cannot be initialized.
pub fn run() -> Result<(), UiError> {
    require_supported_graphics()?;
    let sandbox = std::env::var_os("WAVORA_SANDBOX")
        .map(std::path::PathBuf::from)
        .filter(|dir| dir.is_absolute());
    let store = match &sandbox {
        Some(dir) => PersistenceStore::in_dir(dir),
        None => PersistenceStore::discover()?,
    };
    let (mode, paths) = command_line_paths()?;
    let (paths, cli_vfx_paths) = partition_cli_paths(paths);
    let open_stage = command_line_open_stage();
    let wake_ui = || {
        let _ = Application::post(|| {});
    };
    #[cfg(windows)]
    let Some(instance) = wavora_platform::activation::Instance::start(
        store.cache_dir(),
        &wavora_platform::activation::Launch {
            paths: paths.clone(),
            mode,
            stage: open_stage,
        },
        wake_ui,
    )?
    else {
        return Ok(());
    };
    let (mut config, recovered_file) = store.load_resilient()?;
    if sandbox.is_none()
        && config
            .seed_default_music_root(discover_default_music_dir().as_deref(), !paths.is_empty())
    {
        let _ = store.save(&config);
    }
    let requested_view = command_line_view();
    let visuals = shared_state();
    let paint_visuals = visuals.clone();
    let startup_paths = if mode == OpenMode::Default {
        paths.as_slice()
    } else {
        &[]
    };
    let mut app = App::new(config, store, startup_paths, visuals)?;
    app.set_system_locale(portico_app::window::system_locale());
    app.set_animation_callback(Application::request_frame);
    app.set_wakeup_callback(wake_ui);
    #[cfg(not(windows))]
    if mode != OpenMode::Default {
        app.open_selection(paths, mode == OpenMode::Enqueue);
    }
    #[cfg(any(target_os = "linux", windows))]
    let mut media_session = wavora_platform::Session::start(&app, wake_ui);
    if let Some(view) = requested_view {
        app.view = view;
    }
    if open_stage {
        app.open_lyrics_sheet_immediate();
    }
    if let Some(backup) = recovered_file {
        app.set_toast(
            format!(
                "{} {}",
                text(app.language, Key::RestorePersistence),
                backup.display()
            ),
            true,
        );
    }
    // Wavora paints its own palette every frame; the window follows the
    // desktop scheme so `Application::prefers_dark` stays live for the
    // "System" appearance.
    let mut applied_language = app.language;
    let window = Config::new(text(applied_language, Key::WindowTitle))?
        .app_id(wavora_domain::APP_ID)?
        .size(1380, 860)
        .client_side_decorations()
        .devtools(devtools_mode());
    configure_artwork_store(app.catalog_path(), app.artwork_cache_dir());
    let artwork = Rc::new(RefCell::new(ArtworkCache::default()));
    let build_artwork = Rc::clone(&artwork);
    let playlist_artwork = Rc::new(RefCell::new(ArtworkGallery::default()));
    let build_playlist_artwork = Rc::clone(&playlist_artwork);
    let queue_artwork = Rc::new(RefCell::new(ArtworkGallery::default()));
    let build_queue_artwork = Rc::clone(&queue_artwork);
    // Album covers are drawn as large cards, so they decode at a higher size.
    let album_artwork = Rc::new(RefCell::new(ArtworkGallery::<u64>::with_texture_size(384)));
    let build_album_artwork = Rc::clone(&album_artwork);
    let stop_album_artwork = Rc::clone(&album_artwork);
    let stop_audio = app.audio_handle().clone();
    let stop_artwork = Rc::clone(&artwork);
    let stop_playlist_artwork = Rc::clone(&playlist_artwork);
    let stop_queue_artwork = Rc::clone(&queue_artwork);
    let visual_renderer = Rc::new(RefCell::new(
        sandbox
            .as_deref()
            .map_or_else(VisualRenderer::default, |dir| {
                VisualRenderer::new(wavora_visuals::vfx::VfxPaths::isolated(dir))
            }),
    ));
    visual_renderer
        .borrow_mut()
        .vfx_mut()
        .apply_config(app.vfx_config());
    let startup_notices = visual_renderer
        .borrow_mut()
        .vfx_mut()
        .take_startup_notices();
    for notice in startup_notices {
        let msg = match notice {
            wavora_visuals::vfx::VfxStartupNotice::Quarantined { pack_id } => format!(
                "{}: `{pack_id}`",
                text(app.language, Key::VfxStartupQuarantinedToast)
            ),
            wavora_visuals::vfx::VfxStartupNotice::MissingFallback { pack_id } => format!(
                "{}: `{pack_id}`",
                text(app.language, Key::VfxStartupMissingToast)
            ),
        };
        app.set_toast(msg, true);
    }
    if !cli_vfx_paths.is_empty() {
        let language = app.language;
        let installed = crate::ui::install_vfx_paths(
            &mut app,
            visual_renderer.borrow_mut().vfx_mut(),
            &cli_vfx_paths,
            language,
        );
        if installed {
            let exported = visual_renderer.borrow().vfx().export_config();
            app.set_vfx_config(exported);
        }
    }
    visual_renderer.borrow_mut().vfx_mut().start_warmup();
    let mut shell_built = false;
    let build_visual_renderer = Rc::clone(&visual_renderer);
    let stop_visual_renderer = Rc::clone(&visual_renderer);
    let stage_compositor = Rc::new(RefCell::new(None::<crate::ui::StageCompositor>));
    let build_stage_compositor = Rc::clone(&stage_compositor);
    let stop_stage_compositor = Rc::clone(&stage_compositor);
    let build_visuals = paint_visuals;
    // Device-backed texture uploads happen in the build callback using the
    // device retained from `on_start`, and are released in `on_stop` before
    // Portico tears down the renderer.
    let optics_device = Rc::new(RefCell::new(None::<portico_app::gfx::Device>));
    let start_device = Rc::clone(&optics_device);
    let build_device = Rc::clone(&optics_device);
    let stop_device = Rc::clone(&optics_device);
    let app_icons = Rc::new(Cell::new(Icons::EMPTY));
    let start_icons = Rc::clone(&app_icons);
    let build_icons = Rc::clone(&app_icons);
    let stop_icons = Rc::clone(&app_icons);
    let log_presents = std::env::var_os("WAVORA_LOG_PRESENTS").is_some_and(|v| v != "0");
    let mut present_log = log_presents.then(PresentLog::new);

    let mut search_buf = crate::ui::WindowUi::new(&app.search);
    let mut playlist_dialog = crate::ui::PlaylistDialog::default();

    let mut gestures = crate::ui::window_chrome::Gestures::default();
    let caption = Rc::clone(&gestures.caption);
    let mut previous_window = portico_app::window::WindowState::default();
    let mut edge_cursor = portico_app::window::Cursor::Default;
    let mut observed_artwork_generation = app.artwork_generation();
    Application::builder(window)
        .on_event(move |event| gestures.on_event(event))
        .on_start(move |mut host: StartHost| {
            start_icons.set(Icons::register(host.ui()));
            *start_device.borrow_mut() = host
                .try_optics_gfx_device()
                .map(portico_app::gfx::Device::retain);
            true
        })
        .on_stop(move |mut host: StopHost| {
            stop_icons.get().unregister(host.ui());
            stop_icons.set(Icons::EMPTY);
            let _ = stop_audio.stop();
            stop_artwork.borrow_mut().release();
            stop_playlist_artwork.borrow_mut().release();
            stop_queue_artwork.borrow_mut().release();
            stop_album_artwork.borrow_mut().release();
            stop_visual_renderer.borrow_mut().release();
            if let Some(mut compositor) = stop_stage_compositor.borrow_mut().take() {
                compositor.release();
            }
            *stop_device.borrow_mut() = None;
        })
        .run(move |frame, input| {
            let (width, height) = input.display_size();
            let window = portico_app::window::window_state();
            let window_changed = previous_window != window || app.display_size() != (width, height);
            app.observe_stage_fullscreen(window.fullscreen);
            let can_toggle_fullscreen = crate::ui::window_chrome::can_toggle_fullscreen(window);
            previous_window = window;
            let cursor = crate::ui::window_chrome::cursor(window, (width, height), input.cursor());
            if edge_cursor != cursor {
                portico_app::window::set_cursor(cursor);
                edge_cursor = cursor;
            }
            app.set_display_size(width, height);
            app.set_pointer_state(
                input.cursor(),
                input.mouse_down(MouseButton::Left),
                input.mouse_pressed(MouseButton::Left),
                input.mouse_released(MouseButton::Left),
            );
            app.set_table_pointer(
                input.mouse_down(MouseButton::Right),
                input.mouse_pressed(MouseButton::Right),
                input.mouse_released(MouseButton::Right),
            );
            let (_scroll_x, scroll_y) = input.scroll();
            let (_scroll_pixels_x, scroll_pixels_y) = input.scroll_pixels();
            app.set_wheel_scroll_y(scroll_y + scroll_pixels_y / 40.0);
            let shortcut_mod = frame.key_convention().shortcut_mod();
            if playlist_dialog.is_open() {
                // Let the modal handle typing and Escape without firing app shortcuts.
            } else if app.track_menu().is_some() {
                // Reserve arrows and Escape for Portico. Keep the advertised F binding.
                if input.mods() == 0
                    && !app.text_input_focused
                    && input
                        .pressed_keys()
                        .any(|event| !event.repeat && event.key == i32::from(b'f'))
                {
                    app.handle_action(ShortcutAction::ToggleFavorite);
                }
            } else if input.mods() == portico_app::ui::mods::ALT
                && !app.text_input_focused
                && !app.lyrics_sheet_visible()
                && input
                    .pressed_keys()
                    .any(|event| !event.repeat && event.key == key::LEFT)
            {
                app.go_back();
            } else if input.mods() == shortcut_mod {
                const KEY_F: i32 = b'f' as i32;
                const KEY_K: i32 = b'k' as i32;
                const KEY_O: i32 = b'o' as i32;
                for event in input.pressed_keys() {
                    if event.repeat {
                        continue;
                    }
                    match event.key {
                        KEY_F => {
                            app.close_lyrics_sheet();
                            app.view = search_view(app.view, app.favorite_count());
                            if app.view == View::Albums {
                                app.close_album();
                            }
                            crate::ui::kit::request_search_focus();
                        }
                        KEY_K => {
                            app.close_lyrics_sheet();
                            app.view = View::Library;
                            crate::ui::kit::request_search_focus();
                        }
                        KEY_O => {
                            let language = app.language;
                            if let Ok(uris) =
                                portico_app::window::pick_files(Some(text(language, Key::AddFile)))
                            {
                                for uri in uris {
                                    app.add_music_file_by_uri(&uri);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            } else if app.text_input_focused && input.mods() == 0 {
                for event in input.pressed_keys() {
                    if event.repeat {
                        continue;
                    }
                    if event.key == key::F11 && can_toggle_fullscreen {
                        crate::ui::kit::clear_focus(frame);
                        app.toggle_stage_fullscreen();
                    } else if event.key == key::ESCAPE {
                        if app.view == View::Albums && !search_buf.albums.as_str().is_empty() {
                            search_buf.albums.set("");
                        } else if matches!(app.view, View::Library | View::Favorites)
                            && !search_buf.tracks.as_str().is_empty()
                        {
                            search_buf.tracks.set("");
                            app.set_search("");
                        } else {
                            crate::ui::kit::clear_focus(frame);
                        }
                    }
                }
            } else if !app.text_input_focused && input.mods() == 0 {
                for event in input.pressed_keys() {
                    // Focused Portico sliders already consume arrows, including repeats.
                    if crate::ui::kit::SLIDER_FOCUSED.get()
                        && matches!(event.key, key::UP | key::DOWN | key::LEFT | key::RIGHT)
                    {
                        continue;
                    }
                    if let Some(action) = shortcut_action(event.key)
                        && (!event.repeat
                            || matches!(
                                action,
                                ShortcutAction::VolumeUp | ShortcutAction::VolumeDown
                            ))
                        && (action != ShortcutAction::ToggleFullscreen || can_toggle_fullscreen)
                    {
                        app.handle_action(action);
                    }
                }
            }
            #[cfg(windows)]
            for request in instance.pending() {
                if request.mode != OpenMode::Enqueue {
                    if window.suspended && !window.fullscreen {
                        portico_app::window::window_restore();
                    }
                    portico_app::window::window_focus();
                }
                if request.stage {
                    app.open_lyrics_sheet();
                }
                if !request.paths.is_empty() {
                    app.open_selection(request.paths, request.mode == OpenMode::Enqueue);
                }
            }
            app.tick();
            #[cfg(any(target_os = "linux", windows))]
            let remote_input = media_session
                .as_ref()
                .is_some_and(|session| session.dispatch(&mut app));
            #[cfg(not(any(target_os = "linux", windows)))]
            let remote_input = false;
            frame.set_language(Some(app.language.bcp47()));
            crate::ui::style::set_system_prefers_dark(Application::prefers_dark());
            let is_lyrics_settled = app.lyrics_sheet_settled_open();
            let optics = build_device.borrow();
            // Drain audio, library and input events even when occluded. Keep
            // the widget tree live, but defer texture uploads and offscreen
            // stage passes until the compositor resumes presentation.
            let suspended = window.suspended;
            let optics = optics.as_ref().filter(|_| !suspended);
            // One shared 4 ms synchronous CAS budget across every gallery this
            // frame so cached local covers appear on Frame 1 without ever
            // exceeding the frame budget even when multiple surfaces open at once.
            let frame_sync_deadline = Instant::now() + Duration::from_millis(4);
            let mut artwork_changed = false;
            let current_artwork_generation = app.artwork_generation();
            if current_artwork_generation != observed_artwork_generation {
                observed_artwork_generation = current_artwork_generation;
                clear_resolved_artwork_hashes();
                build_artwork.borrow_mut().invalidate();
                build_playlist_artwork.borrow_mut().invalidate();
                build_queue_artwork.borrow_mut().invalidate();
                build_album_artwork.borrow_mut().invalidate();
                artwork_changed = true;
            }
            let artwork = {
                let mut cache = build_artwork.borrow_mut();
                cache.select(app.current_track().map(|track| track.uri.as_str()));
                if let Some(device) = optics {
                    artwork_changed |= cache.prepare(device);
                }
                cache.texture()
            };
            {
                let mut gallery = build_playlist_artwork.borrow_mut();
                gallery.set_frame_sync_deadline(frame_sync_deadline);
                if app.view != View::Playlists || is_lyrics_settled {
                    gallery.synchronize(std::iter::empty());
                    gallery.set_active(false);
                }
            }
            if app.queue_panel_progress() > f32::EPSILON {
                let mut gallery = build_queue_artwork.borrow_mut();
                gallery.set_frame_sync_deadline(frame_sync_deadline);
                app.queue_items();
                let tracks = app.tracks();
                let queue_items = app.derived_queue();
                let history_items = app.derived_queue_history();
                gallery.synchronize(queue_items.iter().chain(history_items.iter()).filter_map(
                    |(_, track_index)| {
                        tracks
                            .get(*track_index)
                            .map(|track| (track.id, std::slice::from_ref(&track.uri)))
                    },
                ));
                gallery.set_active(true);
                if let Some(device) = optics {
                    artwork_changed |= gallery.prepare(device);
                }
            } else {
                build_queue_artwork.borrow_mut().set_active(false);
            }
            // Upload any album covers whose background decode finished since
            // the previous frame BEFORE `ui::build`, sharing the same 4 ms
            // synchronous CAS budget so cached covers render on Frame 1.
            {
                let mut album_gallery = build_album_artwork.borrow_mut();
                album_gallery.set_frame_sync_deadline(frame_sync_deadline);
                if let Some(device) = optics {
                    artwork_changed |= album_gallery.prepare(device);
                }
            }
            let current_icons = build_icons.get();
            {
                let mut renderer = build_visual_renderer.borrow_mut();
                if shell_built
                    && !app.stage_port_visible()
                    && let Some(device) = optics
                {
                    renderer.vfx_mut().finish_warmup(device);
                }
                shell_built |= !suspended;
                let stage_revision = renderer.stage_revision();
                let mut compositor = build_stage_compositor.borrow_mut();
                let queue_gallery = build_queue_artwork.borrow();
                let action = crate::ui::build(
                    &mut app,
                    frame,
                    &current_icons,
                    width,
                    height,
                    window,
                    crate::ui::Galleries {
                        current: artwork,
                        playlists: &build_playlist_artwork,
                        queue: &queue_gallery,
                        albums: &build_album_artwork,
                        device: optics,
                    },
                    (!suspended).then_some(crate::ui::StageHost {
                        renderer: &mut renderer,
                        device: optics,
                        visuals: &build_visuals,
                        compositor: &mut compositor,
                        input,
                    }),
                    &mut search_buf,
                    &mut playlist_dialog,
                );
                // A modal can open or close while building the current frame.
                // Commit its input policy together with the new caption geometry.
                caption.set(crate::ui::window_chrome::Caption::visible(
                    app.lyrics_sheet_visible(),
                    playlist_dialog.is_open(),
                ));
                #[cfg(windows)]
                crate::ui::window_chrome::publish_caption(window, width, caption.get());
                artwork_changed |= renderer.stage_revision() != stage_revision;
                if let Some(action) = action {
                    action.apply();
                }
            }
            if app.language != applied_language {
                applied_language = app.language;
                frame.set_language(Some(applied_language.bcp47()));
                portico_app::window::set_title(text(applied_language, Key::WindowTitle));
            }
            if let Some(fullscreen) = app.take_stage_fullscreen_request() {
                if fullscreen {
                    portico_app::window::window_fullscreen();
                } else {
                    portico_app::window::window_windowed();
                }
            }
            // Covers the views drew this frame: reconcile the album gallery
            // with exactly that set (decodes land on a later frame).
            {
                let requests = crate::ui::take_album_requests();
                let mut gallery = build_album_artwork.borrow_mut();
                artwork_changed |= gallery.take_sync_uploaded();
                if requests.is_empty() {
                    gallery.synchronize(std::iter::empty::<(u64, &[String])>());
                    gallery.set_active(false);
                } else {
                    let candidates: Vec<(u64, [String; 1])> = requests
                        .into_iter()
                        .map(|(token, uri)| (token, [uri]))
                        .collect();
                    gallery.synchronize(
                        candidates
                            .iter()
                            .map(|(token, uri)| (*token, uri.as_slice())),
                    );
                    gallery.set_active(true);
                    if let Some(device) = optics {
                        artwork_changed |= gallery.prepare(device);
                    }
                }
            }
            if let Some(path) = app.take_path_clipboard_request() {
                frame.copy(&path);
            }
            #[cfg(any(target_os = "linux", windows))]
            if let Some(session) = &mut media_session {
                session.publish(&app);
            }
            let ui_animating = crate::ui::take_ui_animations_pending();
            let ui_frame_dirty = crate::ui::take_ui_frame_dirty();
            let streaming = app.animation_pending() || frame.anim_pending() || ui_animating;
            if !suspended {
                if streaming {
                    Application::request_frame();
                } else if let Some(delay) = app.stage_wake_delay() {
                    let ms = delay.as_micros().div_ceil(1000).max(1);
                    portico_app::window::schedule_wake_ms(u32::try_from(ms).unwrap_or(u32::MAX));
                }
            }
            let decision = app.presentation_decision(
                streaming,
                window_changed || artwork_changed || ui_animating || ui_frame_dirty || remote_input,
            );
            match decision {
                PresentationDecision::Present => {
                    if let Some(log) = &mut present_log {
                        log.record(Instant::now(), streaming);
                    }
                }
                PresentationDecision::SkipRender => request_frame_skip_render(),
                PresentationDecision::MarkStatic => {
                    if let Some(log) = &mut present_log {
                        log.previous = None;
                    }
                    record_mark_static();
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_graphics_libraries_match_the_bindings() {
        assert!(require_supported_graphics().is_ok());
        assert!(!portico_app::window::version_check(1, 0, 0));
        assert!(!portico_app::ui::version_check(1, 0, 0));
        assert!(!portico_app::gfx::version_check(1, 0, 0));
    }

    #[test]
    fn mismatched_native_libraries_are_rejected_in_both_directions() {
        for number in [
            packed_version(GFX_VERSION) - 1,
            packed_version(GFX_VERSION) + 1,
        ] {
            assert!(matches!(
                check_library("liboptics_gfx", GFX_VERSION, number, "mismatched"),
                Err(UiError::GraphicsVersionMismatch {
                    library: "liboptics_gfx",
                    ..
                })
            ));
        }
    }

    #[test]
    fn the_refusal_names_the_library_and_the_required_abi() {
        let message = UiError::GraphicsVersionMismatch {
            library: "libportico_ui",
            expected: PORTICO_VERSION,
            found: "0.0.95".to_owned(),
        }
        .to_string();
        assert!(message.contains("libportico_ui"), "{message}");
        assert!(message.contains("0.0.95"), "{message}");
        let (major, minor, patch) = PORTICO_VERSION;
        assert!(
            message.contains(&format!("needs {major}.{minor}.{patch}")),
            "the message must name the ABI it enforces: {message}"
        );
    }

    #[test]
    fn local_search_targets_a_visible_field() {
        assert_eq!(search_view(View::Albums, 0), View::Albums);
        assert_eq!(search_view(View::Favorites, 0), View::Library);
        assert_eq!(search_view(View::Favorites, 1), View::Favorites);
        assert_eq!(search_view(View::Library, 1), View::Library);
    }

    #[test]
    fn shortcut_action_maps_transport_keys() {
        assert_eq!(
            shortcut_action(i32::from(b' ')),
            Some(ShortcutAction::TogglePlayback)
        );
        assert_eq!(shortcut_action(key::LEFT), Some(ShortcutAction::Previous));
        assert_eq!(shortcut_action(key::RIGHT), Some(ShortcutAction::Next));
        assert_eq!(shortcut_action(key::UP), Some(ShortcutAction::VolumeUp));
        assert_eq!(shortcut_action(key::DOWN), Some(ShortcutAction::VolumeDown));
        assert_eq!(
            shortcut_action(i32::from(b'm')),
            Some(ShortcutAction::ToggleMute)
        );
        assert_eq!(
            shortcut_action(i32::from(b'f')),
            Some(ShortcutAction::ToggleFavorite)
        );
        assert_eq!(
            shortcut_action(i32::from(b'[')),
            Some(ShortcutAction::CyclePlaybackSpeedReverse)
        );
        assert_eq!(
            shortcut_action(i32::from(b']')),
            Some(ShortcutAction::CyclePlaybackSpeed)
        );
        assert_eq!(
            shortcut_action(key::F11),
            Some(ShortcutAction::ToggleFullscreen)
        );
        assert_eq!(
            shortcut_action(key::ESCAPE),
            Some(ShortcutAction::LeaveVisualStage)
        );
    }

    #[test]
    fn shortcut_action_ignores_unbound_keys() {
        assert_eq!(shortcut_action(i32::from(b'x')), None);
        assert_eq!(shortcut_action(key::RETURN), None);
        assert_eq!(shortcut_action(key::TAB), None);
    }

    #[test]
    fn partition_cli_paths_separates_wvfx_packs_from_audio_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let audio = dir.path().join("track.flac");
        let pack = dir.path().join("nebula.wvfx");
        let upper_pack = dir.path().join("aurora.WVFX");
        std::fs::write(&audio, b"flac").expect("write audio");
        std::fs::write(&pack, b"zip").expect("write pack");
        std::fs::write(&upper_pack, b"zip").expect("write upper pack");

        let (audio_paths, vfx_paths) =
            partition_cli_paths(vec![audio.clone(), pack.clone(), upper_pack.clone()]);
        assert_eq!(audio_paths, vec![audio]);
        assert_eq!(vfx_paths, vec![pack, upper_pack]);
    }
}
