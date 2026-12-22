//! Real-time filesystem watcher for library roots.
//!
//! Filesystem notifications are fed into a per-path readiness state machine so
//! files that are still being downloaded or written are not decoded mid-flight:
//!
//! - `Create` and `Modify(Data|Metadata)` on audio files mark a path as
//!   `Writing`. On Linux `inotify`, the watcher waits for `Access(Close(Write))`
//!   (or an atomic `Modify(Name)` rename) before scheduling a scan.
//! - On platforms or writers that do not emit `Close(Write)`, a `Writing` path
//!   falls back to a quiescence window followed by two identical non-zero
//!   `(size, mtime)` probes before being dispatched.
//! - Whole-folder creations, renames, and removals (`mv Album /music/`,
//!   `rm -rf /music/Album`) are tracked explicitly: newly appeared directories
//!   are watched and walked for existing audio files, and vanished directories
//!   are reported for prefix-based removal.
//! - Zero-byte files and hidden dotfiles/dotdirs (e.g. `.song.flac`, `.git`)
//!   are ignored until they hold real data under a visible name.
//! - All due changes (scans, file removals, directory removals) flow through a
//!   single [`LibraryCommand::WatchDelta`] batch into the library worker so
//!   scans and removals are strictly FIFO-ordered.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender, unbounded};
use notify::event::{
    AccessKind, AccessMode, CreateKind, EventKind, MetadataKind, ModifyKind, RemoveKind,
};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use walkdir::WalkDir;

use crate::is_supported_audio;
use crate::library::LibraryCommand;

/// Short debounce after a settled event (`Close(Write)`, rename, remove,
/// directory change) to coalesce burst writes or album copies into one batch.
const READY_DEBOUNCE: Duration = Duration::from_millis(200);
/// Silence window before probing a `Writing` path that never received a
/// `Close(Write)` notification (e.g. macOS/Windows or `mmap` writers).
const WRITING_QUIESCENCE: Duration = Duration::from_secs(2);
/// Interval between consecutive `(size, mtime)` stability probes for the
/// quiescence fallback.
const STABILITY_INTERVAL: Duration = Duration::from_millis(500);

pub(crate) enum WatcherCommand {
    Watch(PathBuf),
    Unwatch(PathBuf),
    Shutdown,
}

pub(crate) struct LibraryWatcher {
    command_tx: Sender<WatcherCommand>,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl LibraryWatcher {
    pub fn spawn(
        scanner_commands: Sender<LibraryCommand>,
        scan_generation: Arc<AtomicU64>,
    ) -> std::io::Result<Self> {
        let (command_tx, command_rx) = unbounded();
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();

        let thread = thread::Builder::new()
            .name("wavora-watcher".to_owned())
            .spawn(move || {
                watcher_worker(
                    &command_rx,
                    &scanner_commands,
                    &worker_shutdown,
                    &scan_generation,
                );
            })?;

        Ok(Self {
            command_tx,
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn watch(&self, path: impl Into<PathBuf>) {
        let _ = self.command_tx.send(WatcherCommand::Watch(path.into()));
    }

    pub fn unwatch(&self, path: impl Into<PathBuf>) {
        let _ = self.command_tx.send(WatcherCommand::Unwatch(path.into()));
    }
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.command_tx.send(WatcherCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventAction {
    Ignore,
    Writing,
    Ready,
}

/// Classifies a filesystem notification into ignore, actively-writing, or
/// settled-ready.
///
/// Linux `inotify` emits `Access(Open)` and `Access(Close(Read))` whenever
/// the artwork worker or audio decoder opens a track file; treating those as
/// library mutations would feed reads back into the scanner in an infinite
/// loop.
fn classify_event(kind: EventKind) -> EventAction {
    match kind {
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime)) => EventAction::Ignore,
        EventKind::Access(AccessKind::Close(AccessMode::Write))
        | EventKind::Modify(ModifyKind::Name(_))
        | EventKind::Remove(_) => EventAction::Ready,
        EventKind::Create(_) | EventKind::Modify(_) => EventAction::Writing,
        _ => EventAction::Ignore,
    }
}

fn is_directory_lifecycle_event(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(CreateKind::Folder | CreateKind::Any)
            | EventKind::Modify(ModifyKind::Name(_))
            | EventKind::Remove(RemoveKind::Folder | RemoveKind::Any)
    )
}

fn is_hidden_name(path: &Path) -> bool {
    path.file_name()
        .is_none_or(|name| name.to_string_lossy().starts_with('.'))
}

fn is_watchable_audio(path: &Path) -> bool {
    !is_hidden_name(path) && is_supported_audio(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    size_bytes: u64,
    modified_ns: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileProbe {
    Missing,
    Directory,
    NotAFile,
    File(FileStamp),
}

fn probe_path(path: &Path) -> FileProbe {
    let Ok(meta) = std::fs::metadata(path) else {
        return FileProbe::Missing;
    };
    if meta.is_dir() {
        return FileProbe::Directory;
    }
    if !meta.is_file() {
        return FileProbe::NotAFile;
    }
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok());
    FileProbe::File(FileStamp {
        size_bytes: meta.len(),
        modified_ns,
    })
}

fn collect_audio_in_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !is_hidden_name(entry.path()))
    {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_file() || !is_watchable_audio(entry.path()) {
            continue;
        }
        if entry.metadata().is_ok_and(|meta| meta.len() > 0) {
            out.push(entry.into_path());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingState {
    Ready {
        deadline: Instant,
    },
    Writing {
        deadline: Instant,
        last_probe: Option<FileStamp>,
    },
}

impl PendingState {
    const fn deadline(self) -> Instant {
        match self {
            Self::Ready { deadline } | Self::Writing { deadline, .. } => deadline,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct DueActions {
    scan: Vec<PathBuf>,
    new_dirs: Vec<PathBuf>,
    removed_files: Vec<PathBuf>,
    removed_dirs: Vec<PathBuf>,
}

#[cfg(test)]
impl DueActions {
    fn is_empty(&self) -> bool {
        self.scan.is_empty()
            && self.new_dirs.is_empty()
            && self.removed_files.is_empty()
            && self.removed_dirs.is_empty()
    }
}

#[derive(Debug, Default)]
struct WatcherState {
    pending_files: HashMap<PathBuf, PendingState>,
    pending_dirs: HashMap<PathBuf, Instant>,
}

impl WatcherState {
    fn record_event(&mut self, kind: EventKind, paths: Vec<PathBuf>, now: Instant) {
        let action = classify_event(kind);
        let dir_event = is_directory_lifecycle_event(kind);
        if action == EventAction::Ignore && !dir_event {
            return;
        }
        for path in paths {
            if is_hidden_name(&path) {
                continue;
            }
            if is_supported_audio(&path) {
                let next_state = match action {
                    EventAction::Ignore => continue,
                    EventAction::Writing => PendingState::Writing {
                        deadline: now + WRITING_QUIESCENCE,
                        last_probe: None,
                    },
                    EventAction::Ready => PendingState::Ready {
                        deadline: now + READY_DEBOUNCE,
                    },
                };
                self.pending_files.insert(path, next_state);
            } else if dir_event {
                self.pending_dirs.insert(path, now + READY_DEBOUNCE);
            }
        }
    }

    fn earliest_deadline(&self) -> Option<Instant> {
        let file_min = self
            .pending_files
            .values()
            .map(|state| state.deadline())
            .min();
        let dir_min = self.pending_dirs.values().copied().min();
        match (file_min, dir_min) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn poll_due<F>(&mut self, now: Instant, mut probe: F) -> DueActions
    where
        F: FnMut(&Path) -> FileProbe,
    {
        let mut actions = DueActions::default();

        let due_files: Vec<PathBuf> = self
            .pending_files
            .iter()
            .filter(|(_, state)| now >= state.deadline())
            .map(|(path, _)| path.clone())
            .collect();

        for path in due_files {
            let Some(state) = self.pending_files.remove(&path) else {
                continue;
            };
            match state {
                PendingState::Ready { .. } => match probe(&path) {
                    FileProbe::Missing => actions.removed_files.push(path),
                    FileProbe::File(stamp) if stamp.size_bytes > 0 => actions.scan.push(path),
                    FileProbe::Directory | FileProbe::NotAFile | FileProbe::File(_) => {}
                },
                PendingState::Writing { last_probe, .. } => match probe(&path) {
                    FileProbe::Missing => actions.removed_files.push(path),
                    FileProbe::Directory | FileProbe::NotAFile => {}
                    FileProbe::File(stamp) if stamp.size_bytes == 0 => {
                        // Drop idle 0-byte placeholders so we do not spin
                        // polling them; subsequent writes will re-enter Writing.
                    }
                    FileProbe::File(stamp) if last_probe == Some(stamp) => {
                        actions.scan.push(path);
                    }
                    FileProbe::File(stamp) => {
                        self.pending_files.insert(
                            path,
                            PendingState::Writing {
                                deadline: now + STABILITY_INTERVAL,
                                last_probe: Some(stamp),
                            },
                        );
                    }
                },
            }
        }

        let due_dirs: Vec<PathBuf> = self
            .pending_dirs
            .iter()
            .filter(|(_, deadline)| now >= **deadline)
            .map(|(path, _)| path.clone())
            .collect();

        for path in due_dirs {
            self.pending_dirs.remove(&path);
            match probe(&path) {
                FileProbe::Directory => actions.new_dirs.push(path),
                FileProbe::Missing => actions.removed_dirs.push(path),
                FileProbe::NotAFile | FileProbe::File(_) => {}
            }
        }

        actions
    }
}

fn handle_watcher_command(
    command: WatcherCommand,
    watcher: &mut Option<RecommendedWatcher>,
) -> bool {
    match command {
        WatcherCommand::Watch(path) => {
            if let Some(w) = watcher.as_mut()
                && path.exists()
            {
                let _ = w.watch(&path, RecursiveMode::Recursive);
            }
            true
        }
        WatcherCommand::Unwatch(path) => {
            if let Some(w) = watcher.as_mut() {
                let _ = w.unwatch(&path);
            }
            true
        }
        WatcherCommand::Shutdown => false,
    }
}

fn watcher_worker(
    commands: &Receiver<WatcherCommand>,
    scanner_commands: &Sender<LibraryCommand>,
    shutdown: &Arc<AtomicBool>,
    scan_generation: &Arc<AtomicU64>,
) {
    let (notify_tx, notify_rx) = unbounded();
    let mut watcher: Option<RecommendedWatcher> =
        notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                let _ = notify_tx.send(event);
            }
        })
        .ok();

    let mut state = WatcherState::default();

    while !shutdown.load(Ordering::Acquire) {
        let now = Instant::now();
        if let Some(deadline) = state.earliest_deadline() {
            if now < deadline {
                let timeout = deadline - now;
                crossbeam_channel::select! {
                    recv(notify_rx) -> event => {
                        if let Ok(event) = event {
                            state.record_event(event.kind, event.paths, Instant::now());
                        }
                    }
                    recv(commands) -> command => {
                        match command {
                            Ok(cmd) => {
                                if !handle_watcher_command(cmd, &mut watcher) {
                                    return;
                                }
                            }
                            Err(_) => return,
                        }
                    }
                    default(timeout) => {}
                }
            }
        } else {
            // When pending is empty, block indefinitely without waking up (zero CPU polling).
            crossbeam_channel::select! {
                recv(notify_rx) -> event => {
                    if let Ok(event) = event {
                        state.record_event(event.kind, event.paths, Instant::now());
                    }
                }
                recv(commands) -> command => {
                    match command {
                        Ok(cmd) => {
                            if !handle_watcher_command(cmd, &mut watcher) {
                                return;
                            }
                        }
                        Err(_) => return,
                    }
                }
            }
        }

        // Drain any burst events that arrived simultaneously.
        let burst_now = Instant::now();
        while let Ok(event) = notify_rx.try_recv() {
            state.record_event(event.kind, event.paths, burst_now);
        }
        while let Ok(command) = commands.try_recv() {
            if !handle_watcher_command(command, &mut watcher) {
                return;
            }
        }

        let mut due = state.poll_due(Instant::now(), probe_path);
        for dir in &due.new_dirs {
            if let Some(w) = watcher.as_mut() {
                let _ = w.watch(dir, RecursiveMode::Recursive);
            }
            collect_audio_in_dir(dir, &mut due.scan);
        }

        if !due.scan.is_empty() || !due.removed_files.is_empty() || !due.removed_dirs.is_empty() {
            if !due.scan.is_empty() {
                scan_generation.fetch_add(1, Ordering::AcqRel);
            }
            let _ = scanner_commands.send(LibraryCommand::WatchDelta {
                scan: due.scan,
                removed_files: due.removed_files,
                removed_dirs: due.removed_dirs,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{
        AccessKind, AccessMode, CreateKind, DataChange, EventKind, MetadataKind, ModifyKind,
        RemoveKind, RenameMode,
    };

    #[test]
    fn classifies_filesystem_events_by_readiness() {
        assert_eq!(
            classify_event(EventKind::Access(AccessKind::Open(AccessMode::Read))),
            EventAction::Ignore
        );
        assert_eq!(
            classify_event(EventKind::Access(AccessKind::Read)),
            EventAction::Ignore
        );
        assert_eq!(
            classify_event(EventKind::Access(AccessKind::Close(AccessMode::Read))),
            EventAction::Ignore
        );
        assert_eq!(
            classify_event(EventKind::Access(AccessKind::Close(AccessMode::Any))),
            EventAction::Ignore
        );
        assert_eq!(
            classify_event(EventKind::Modify(ModifyKind::Metadata(
                MetadataKind::AccessTime
            ))),
            EventAction::Ignore
        );
        assert_eq!(classify_event(EventKind::Other), EventAction::Ignore);

        assert_eq!(
            classify_event(EventKind::Create(CreateKind::File)),
            EventAction::Writing
        );
        assert_eq!(
            classify_event(EventKind::Modify(ModifyKind::Data(DataChange::Content))),
            EventAction::Writing
        );

        assert_eq!(
            classify_event(EventKind::Access(AccessKind::Close(AccessMode::Write))),
            EventAction::Ready
        );
        assert_eq!(
            classify_event(EventKind::Modify(ModifyKind::Name(RenameMode::To))),
            EventAction::Ready
        );
        assert_eq!(
            classify_event(EventKind::Remove(RemoveKind::File)),
            EventAction::Ready
        );
    }

    #[test]
    fn ignores_hidden_dotfiles_and_non_audio_extensions() {
        assert!(is_watchable_audio(Path::new("/music/track.flac")));
        assert!(is_watchable_audio(Path::new("/.hidden-dir/track.mp3")));
        assert!(!is_watchable_audio(Path::new("/music/.track.flac")));
        assert!(!is_watchable_audio(Path::new("/music/track.flac.part")));
    }

    #[test]
    fn does_not_scan_in_progress_download_until_close_write() {
        let mut state = WatcherState::default();
        let path = PathBuf::from("/music/downloading.flac");
        let t0 = Instant::now();

        state.record_event(EventKind::Create(CreateKind::File), vec![path.clone()], t0);
        let t1 = t0 + Duration::from_millis(500);
        assert!(
            state
                .poll_due(t1, |_| FileProbe::File(FileStamp {
                    size_bytes: 1024,
                    modified_ns: Some(1),
                }))
                .is_empty()
        );

        state.record_event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            vec![path.clone()],
            t0 + Duration::from_secs(1),
        );
        assert!(
            state
                .poll_due(t0 + Duration::from_millis(2500), |_| FileProbe::File(
                    FileStamp {
                        size_bytes: 4096,
                        modified_ns: Some(2),
                    }
                ))
                .is_empty()
        );

        let t_close = t0 + Duration::from_secs(3);
        state.record_event(
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            vec![path.clone()],
            t_close,
        );
        assert!(
            state
                .poll_due(t_close + Duration::from_millis(100), |_| FileProbe::File(
                    FileStamp {
                        size_bytes: 8192,
                        modified_ns: Some(3),
                    }
                ))
                .is_empty()
        );

        let due = state.poll_due(t_close + READY_DEBOUNCE, |_| {
            FileProbe::File(FileStamp {
                size_bytes: 8192,
                modified_ns: Some(3),
            })
        });
        assert_eq!(
            due,
            DueActions {
                scan: vec![path],
                ..DueActions::default()
            }
        );
        assert!(state.earliest_deadline().is_none());
    }

    #[test]
    fn quiescence_fallback_waits_for_two_identical_non_zero_probes() {
        let mut state = WatcherState::default();
        let path = PathBuf::from("/music/no-close-write.mp3");
        let t0 = Instant::now();

        state.record_event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            vec![path.clone()],
            t0,
        );

        let t_probe1 = t0 + WRITING_QUIESCENCE;
        assert!(
            state
                .poll_due(t_probe1, |_| FileProbe::File(FileStamp {
                    size_bytes: 2048,
                    modified_ns: Some(10),
                }))
                .is_empty()
        );

        let t_probe2 = t_probe1 + STABILITY_INTERVAL;
        assert!(
            state
                .poll_due(t_probe2, |_| FileProbe::File(FileStamp {
                    size_bytes: 4096,
                    modified_ns: Some(11),
                }))
                .is_empty()
        );

        let t_probe3 = t_probe2 + STABILITY_INTERVAL;
        let due = state.poll_due(t_probe3, |_| {
            FileProbe::File(FileStamp {
                size_bytes: 4096,
                modified_ns: Some(11),
            })
        });
        assert_eq!(due.scan, vec![path]);
        assert!(state.earliest_deadline().is_none());
    }

    #[test]
    fn drops_zero_byte_files_without_scanning_or_polling() {
        let mut state = WatcherState::default();
        let path = PathBuf::from("/music/empty.flac");
        let t0 = Instant::now();

        state.record_event(
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            vec![path.clone()],
            t0,
        );
        assert!(
            state
                .poll_due(t0 + READY_DEBOUNCE, |_| FileProbe::File(FileStamp {
                    size_bytes: 0,
                    modified_ns: Some(1),
                }))
                .is_empty()
        );
        assert!(state.earliest_deadline().is_none());

        state.record_event(EventKind::Create(CreateKind::File), vec![path], t0);
        assert!(
            state
                .poll_due(t0 + WRITING_QUIESCENCE, |_| FileProbe::File(FileStamp {
                    size_bytes: 0,
                    modified_ns: Some(1),
                }))
                .is_empty()
        );
        assert!(state.earliest_deadline().is_none());
    }

    #[test]
    fn atomic_rename_triggers_ready_scan_and_removal() {
        let mut state = WatcherState::default();
        let old = PathBuf::from("/music/old.flac");
        let new = PathBuf::from("/music/new.flac");
        let t0 = Instant::now();

        state.record_event(
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            vec![old.clone(), new.clone()],
            t0,
        );

        let due = state.poll_due(t0 + READY_DEBOUNCE, |p| {
            if p == new {
                FileProbe::File(FileStamp {
                    size_bytes: 5000,
                    modified_ns: Some(42),
                })
            } else {
                FileProbe::Missing
            }
        });
        assert_eq!(due.scan, vec![new]);
        assert_eq!(due.removed_files, vec![old]);
    }

    #[test]
    fn tracks_whole_directory_moves_in_and_out() {
        let mut state = WatcherState::default();
        let moved_in = PathBuf::from("/music/NewAlbum");
        let moved_out = PathBuf::from("/music/OldAlbum");
        let t0 = Instant::now();

        state.record_event(
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            vec![moved_in.clone()],
            t0,
        );
        state.record_event(
            EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            vec![moved_out.clone()],
            t0,
        );

        let due = state.poll_due(t0 + READY_DEBOUNCE, |p| {
            if p == moved_in {
                FileProbe::Directory
            } else {
                FileProbe::Missing
            }
        });
        assert_eq!(due.new_dirs, vec![moved_in]);
        assert_eq!(due.removed_dirs, vec![moved_out]);
    }

    #[test]
    fn collect_audio_in_dir_walks_nested_tracks_and_skips_hidden_or_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let album = dir.path().join("Album");
        let hidden_dir = album.join(".git");
        std::fs::create_dir_all(&hidden_dir).expect("create dirs");
        let valid = album.join("01.flac");
        let empty = album.join("02.flac");
        let hidden_file = album.join(".03.flac");
        let inside_hidden = hidden_dir.join("04.flac");
        let cover = album.join("cover.jpg");

        std::fs::write(&valid, b"audio").expect("write valid");
        std::fs::write(&empty, []).expect("write empty");
        std::fs::write(&hidden_file, b"audio").expect("write hidden");
        std::fs::write(&inside_hidden, b"audio").expect("write inside hidden");
        std::fs::write(&cover, b"jpg").expect("write cover");

        let mut found = Vec::new();
        collect_audio_in_dir(&album, &mut found);
        assert_eq!(found, vec![valid]);
    }
}
