//! Per-profile Explorer activation. Only the owner opens the player database.
//! A short gate serializes startup and publication. The lifetime lock is
//! released by the OS even after a crash. Idle windows need no polling.
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use wavora_app::OpenMode;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Launch {
    pub paths: Vec<PathBuf>,
    pub mode: OpenMode,
    pub stage: bool,
}

pub struct Instance {
    watcher: Option<notify::RecommendedWatcher>,
    worker: Option<std::thread::JoinHandle<()>>,
    requests: mpsc::Receiver<Launch>,
    _owner: File,
}

fn lock_file(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn gate(dir: &Path) -> io::Result<File> {
    let file = lock_file(&dir.join("gate"))?;
    file.lock()?;
    Ok(file)
}

fn publish(dir: &Path, request: &Launch) -> io::Result<()> {
    let pending = dir.join("pending");
    fs::write(&pending, serde_json::to_vec(request)?)?;
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    fs::rename(
        pending,
        dir.join(format!("request-{id:039}-{}.json", std::process::id())),
    )
}

fn request_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.starts_with("request-")
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
}

fn pending_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && request_file(&entry.path()) {
            files.push(entry.path());
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn drain(dir: &Path) -> io::Result<Vec<Launch>> {
    let _gate = gate(dir)?;
    let mut requests: Vec<Launch> = Vec::new();
    for path in pending_files(dir)? {
        let data = fs::read(&path)?;
        fs::remove_file(path)?;
        let Ok(request) = serde_json::from_slice::<Launch>(&data) else {
            continue;
        };
        if !request.paths.iter().all(|p| p.is_absolute()) {
            continue;
        }
        // Explorer can start one process per selected file. Treat a burst of
        // the same verb as one ordered selection instead of restarting audio.
        if let Some(last) = requests.last_mut()
            && last.mode == request.mode
            && last.stage == request.stage
            && !request.paths.is_empty()
            && !last.paths.is_empty()
        {
            last.paths.extend(request.paths);
        } else {
            requests.push(request);
        }
    }
    Ok(requests)
}

impl Drop for Instance {
    fn drop(&mut self) {
        // Stop the consumer before releasing ownership to the next process.
        drop(self.watcher.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Instance {
    /// Forward to the current owner, or become the owner and watch for requests.
    ///
    /// # Errors
    /// Returns an error when the profile cannot be locked, watched or written.
    pub fn start(
        cache: &Path,
        request: &Launch,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Option<Self>> {
        let dir = cache.join("activation");
        fs::create_dir_all(&dir)?;
        let _gate = gate(&dir)?;
        let owner = lock_file(&dir.join("owner"))?;
        match owner.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                publish(&dir, request)?;
                return Ok(None);
            }
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
        // Do not replay unconsumed actions from an earlier session.
        for path in pending_files(&dir)? {
            fs::remove_file(path)?;
        }
        let (signal, changes) = mpsc::sync_channel(1);
        let initial = signal.clone();
        let mut watch = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.is_err()
                || event.is_ok_and(|e| {
                    !e.kind.is_access()
                        && !e.kind.is_remove()
                        && e.paths.iter().any(|p| request_file(p))
                })
            {
                let _ = signal.try_send(());
            }
        })
        .map_err(io::Error::other)?;
        watch
            .watch(&dir, RecursiveMode::NonRecursive)
            .map_err(io::Error::other)?;
        if request.mode != OpenMode::Default && !request.paths.is_empty() {
            publish(&dir, request)?;
            let _ = initial.try_send(());
        }
        let (tx, requests) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("wavora-activation".into())
            .spawn(move || {
                while changes.recv().is_ok() {
                    // Use a short quiet period, bounded even during a continuous burst.
                    for _ in 0..8 {
                        match changes.recv_timeout(Duration::from_millis(150)) {
                            Ok(()) => {}
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    let batch = match drain(&dir) {
                        Ok(batch) => batch,
                        Err(error) => {
                            eprintln!("Wavora activation: {error}");
                            continue;
                        }
                    };
                    for request in batch {
                        if tx.send(request).is_err() {
                            return;
                        }
                        wake();
                    }
                }
            })?;
        Ok(Some(Self {
            watcher: Some(watch),
            worker: Some(worker),
            requests,
            _owner: owner,
        }))
    }

    pub fn pending(&self) -> impl Iterator<Item = Launch> + '_ {
        self.requests.try_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_bursts_preserve_order_and_separate_verbs() {
        let root = tempfile::tempdir().unwrap();
        for (id, mode) in [
            (1, OpenMode::Play),
            (2, OpenMode::Play),
            (3, OpenMode::Enqueue),
        ] {
            let launch = Launch {
                paths: vec![root.path().join(format!("{id}.flac"))],
                mode,
                stage: false,
            };
            fs::write(
                root.path().join(format!("request-{id}.json")),
                serde_json::to_vec(&launch).unwrap(),
            )
            .unwrap();
        }
        let batch = drain(root.path()).unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(
            batch[0].paths,
            [root.path().join("1.flac"), root.path().join("2.flac")]
        );
        assert_eq!(batch[1].mode, OpenMode::Enqueue);
        assert_eq!(drain(root.path()).unwrap(), Vec::<Launch>::new());
    }

    #[test]
    fn forwards_to_one_profile_and_releases_ownership() {
        let root = tempfile::tempdir().unwrap();
        let request = || Launch {
            paths: Vec::new(),
            mode: OpenMode::Default,
            stage: false,
        };
        let owner = Instance::start(root.path(), &request(), || {})
            .unwrap()
            .unwrap();
        let paths = vec![root.path().join("中文 audio & space.flac")];
        let send = || Launch {
            paths: paths.clone(),
            mode: OpenMode::Enqueue,
            stage: false,
        };
        assert!(
            Instance::start(root.path(), &send(), || {})
                .unwrap()
                .is_none()
        );
        assert_eq!(
            owner.requests.recv_timeout(Duration::from_secs(5)).unwrap(),
            send()
        );
        drop(owner);
        assert!(
            Instance::start(root.path(), &request(), || {})
                .unwrap()
                .is_some()
        );
    }
}
