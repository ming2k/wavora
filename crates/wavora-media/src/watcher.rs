//! Real-time filesystem watcher for library roots.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::is_supported_audio;
use crate::library::{LibraryCommand, LibraryEvent};
use crate::uri::path_to_file_uri;

const DEBOUNCE_INTERVAL: Duration = Duration::from_millis(300);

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
        events: Sender<LibraryEvent>,
    ) -> std::io::Result<Self> {
        let (command_tx, command_rx) = unbounded();
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();

        let thread = thread::Builder::new()
            .name("wavora-watcher".to_owned())
            .spawn(move || {
                watcher_worker(&command_rx, &scanner_commands, &events, &worker_shutdown);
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

fn watcher_worker(
    commands: &Receiver<WatcherCommand>,
    scanner_commands: &Sender<LibraryCommand>,
    events: &Sender<LibraryEvent>,
    shutdown: &Arc<AtomicBool>,
) {
    let (notify_tx, notify_rx) = unbounded();
    let mut watcher: Option<RecommendedWatcher> =
        notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                let _ = notify_tx.send(event);
            }
        })
        .ok();

    let mut pending: HashMap<PathBuf, Instant> = HashMap::new();

    while !shutdown.load(Ordering::Acquire) {
        let now = Instant::now();
        let earliest_deadline = pending.values().min().copied();

        if let Some(deadline) = earliest_deadline {
            if now < deadline {
                let timeout = deadline - now;
                crossbeam_channel::select! {
                    recv(notify_rx) -> event => {
                        if let Ok(event) = event {
                            for path in event.paths {
                                if is_supported_audio(&path) {
                                    pending.insert(path, Instant::now() + DEBOUNCE_INTERVAL);
                                }
                            }
                        }
                    }
                    recv(commands) -> command => {
                        match command {
                            Ok(WatcherCommand::Watch(path)) => {
                                if let Some(w) = watcher.as_mut() && path.exists() {
                                    let _ = w.watch(&path, RecursiveMode::Recursive);
                                }
                            }
                            Ok(WatcherCommand::Unwatch(path)) => {
                                if let Some(w) = watcher.as_mut() {
                                    let _ = w.unwatch(&path);
                                }
                            }
                            Ok(WatcherCommand::Shutdown) | Err(_) => return,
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
                        for path in event.paths {
                            if is_supported_audio(&path) {
                                pending.insert(path, Instant::now() + DEBOUNCE_INTERVAL);
                            }
                        }
                    }
                }
                recv(commands) -> command => {
                    match command {
                        Ok(WatcherCommand::Watch(path)) => {
                            if let Some(w) = watcher.as_mut() && path.exists() {
                                let _ = w.watch(&path, RecursiveMode::Recursive);
                            }
                        }
                        Ok(WatcherCommand::Unwatch(path)) => {
                            if let Some(w) = watcher.as_mut() {
                                let _ = w.unwatch(&path);
                            }
                        }
                        Ok(WatcherCommand::Shutdown) | Err(_) => return,
                    }
                }
            }
        }

        // Drain any burst events that arrived simultaneously
        while let Ok(event) = notify_rx.try_recv() {
            for path in event.paths {
                if is_supported_audio(&path) {
                    pending.insert(path, Instant::now() + DEBOUNCE_INTERVAL);
                }
            }
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                WatcherCommand::Watch(path) => {
                    if let Some(w) = watcher.as_mut()
                        && path.exists()
                    {
                        let _ = w.watch(&path, RecursiveMode::Recursive);
                    }
                }
                WatcherCommand::Unwatch(path) => {
                    if let Some(w) = watcher.as_mut() {
                        let _ = w.unwatch(&path);
                    }
                }
                WatcherCommand::Shutdown => return,
            }
        }

        // Fire debounced actions whose deadlines have elapsed
        let now = Instant::now();
        let mut ready = Vec::new();
        pending.retain(|path, deadline| {
            if now >= *deadline {
                ready.push(path.clone());
                false
            } else {
                true
            }
        });

        for path in ready {
            if path.exists() {
                let _ = scanner_commands.send(LibraryCommand::Scan(path));
            } else {
                let uri = path_to_file_uri(&path);
                let _ = events.send(LibraryEvent::TrackRemoved { uri });
            }
        }
    }
}
