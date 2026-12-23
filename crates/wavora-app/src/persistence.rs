//! Background persistence writer.
//!
//! `PersistenceStore::write_config_bytes` fsyncs `config.json` and its parent
//! directory. Doing that on the UI thread (as the debounced `tick` follow-up
//! used to) put disk latency directly in the input path — a visible hitch
//! after every slider drag. The saver moves writing and fsync to a dedicated
//! worker; the UI thread only produces a small serialized JSON snapshot and
//! posts it through a mutex + condvar hand-off that cannot block on a busy
//! disk.
//!
//! Ordering guarantees:
//! * Newer snapshots win: the worker keeps only the latest pending snapshot,
//!   so bursts (e.g. dragging a slider) collapse into one durable write and
//!   stale state is never re-applied after newer state.
//! * [`PersistenceSaver::flush`] drains synchronously — teardown calls it
//!   once and knows everything posted before that point is on disk (or the
//!   failure is reported).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use std::{io, thread};

use crate::config::{AppConfig, PersistenceError, PersistenceStore, snapshot_config};

struct Pending {
    payload: Vec<u8>,
    generation: u64,
}

struct Slot {
    pending: Option<Pending>,
    completed: u64,
    last_error: Option<String>,
    shutdown: bool,
}

struct Shared {
    slot: Mutex<Slot>,
    signal: Condvar,
}

/// Owns the writer thread. Cloning is cheap (internal `Arc`).
#[derive(Clone)]
pub struct PersistenceSaver {
    shared: Arc<Shared>,
    generation: Arc<AtomicU64>,
}

impl PersistenceSaver {
    /// Spawns the writer thread.
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn(store: PersistenceStore) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot {
                pending: None,
                completed: 0,
                last_error: None,
                shutdown: false,
            }),
            signal: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("wavora-persistence".to_owned())
            .spawn(move || writer_loop(worker_shared, &store))?;
        Ok(Self {
            shared,
            generation: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Posts a serialized snapshot; returns immediately. A still-queued
    /// older snapshot is replaced by this one.
    pub fn save(&self, payload: Vec<u8>) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut slot = self
            .shared
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slot.pending = Some(Pending {
            payload,
            generation,
        });
        drop(slot);
        self.shared.signal.notify_one();
    }

    /// Waits until every snapshot posted before this call is durable (or the
    /// writer reported an error for it). Runs once, at teardown, where a
    /// bounded disk wait is exactly the desired behavior.
    ///
    /// # Errors
    ///
    /// Returns the writer's failure, or a timeout error if the writer did
    /// not finish within the bounded wait. Reporting a timeout as success
    /// would silently discard the final save on exit while callers believed
    /// the state was durable.
    pub fn flush(&self) -> Result<(), PersistenceError> {
        let target = self.generation.load(Ordering::Acquire);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut slot = self
            .shared
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while slot.completed < target {
            if let Some(error) = slot.last_error.clone() {
                return Err(PersistenceError::Io(io::Error::other(error)));
            }
            if Instant::now() >= deadline {
                return Err(PersistenceError::Io(io::Error::other(
                    "persistence writer did not finish within the 10s flush budget",
                )));
            }
            let (next, timeout) = self
                .shared
                .signal
                .wait_timeout(slot, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner);
            slot = next;
            if timeout.timed_out() && slot.completed >= target {
                break;
            }
        }
        if slot.completed >= target
            && let Some(error) = slot.last_error.clone()
        {
            return Err(PersistenceError::Io(io::Error::other(error)));
        }
        Ok(())
    }

    /// Asks the writer thread to exit after its current write. The thread is
    /// parked in `poll`-style condvar waits between writes, so this returns
    /// promptly; final durability is still the caller's [`Self::flush`].
    fn request_shutdown(&self) {
        let mut slot = self
            .shared
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slot.shutdown = true;
        drop(slot);
        self.shared.signal.notify_one();
    }
}

impl Drop for PersistenceSaver {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}

use std::sync::PoisonError;

#[allow(clippy::needless_pass_by_value)]
fn writer_loop(shared: Arc<Shared>, store: &PersistenceStore) {
    loop {
        let job = {
            let mut slot = match shared.slot.lock() {
                Ok(slot) => slot,
                Err(poisoned) => poisoned.into_inner(),
            };
            loop {
                if let Some(pending) = slot.pending.take() {
                    break Some(pending);
                }
                if slot.shutdown {
                    break None;
                }
                let (next, _) = match shared.signal.wait_timeout(slot, Duration::from_millis(500)) {
                    Ok(waited) => waited,
                    Err(poisoned) => poisoned.into_inner(),
                };
                slot = next;
            }
        };
        let Some(job) = job else {
            return;
        };
        let result = store.write_config_bytes(&job.payload);
        let mut slot = shared.slot.lock().unwrap_or_else(PoisonError::into_inner);
        match result {
            Ok(()) => slot.last_error = None,
            Err(error) => slot.last_error = Some(error.to_string()),
        }
        slot.completed = job.generation;
        drop(slot);
        shared.signal.notify_all();
    }
}

/// Serializes `config` into the JSON payload the writer thread consumes.
/// Kept as a free function so the UI thread never hands live `&mut App` state
/// to the writer.
///
/// # Errors
///
/// Returns a JSON serialization error.
pub fn persistence_payload(config: &AppConfig) -> Result<Vec<u8>, PersistenceError> {
    snapshot_config(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PersistenceStore;

    #[test]
    fn saver_flushes_the_latest_snapshot_before_returning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store.clone()).expect("spawn saver");
        let config = AppConfig::default();
        let payload = persistence_payload(&config).expect("serialize");
        saver.save(payload);
        saver.flush().expect("flush");
        let (reloaded, _) = store.load_resilient().expect("reload");
        #[allow(clippy::float_cmp)]
        let volume_matches = reloaded.volume == config.volume;
        assert!(volume_matches);
        assert!(store.config_path().exists());
    }

    #[test]
    fn saver_coalesces_bursts_into_the_latest_snapshot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store.clone()).expect("spawn saver");
        // Burst: three posts before the writer can drain must leave only the
        // final volume durable.
        for volume in [0.1_f32, 0.5, 0.9] {
            let config = AppConfig {
                volume,
                ..AppConfig::default()
            };
            saver.save(persistence_payload(&config).expect("serialize"));
        }
        saver.flush().expect("flush");
        let (reloaded, _) = store.load_resilient().expect("reload");
        #[allow(clippy::float_cmp)]
        let latest_won = reloaded.volume == 0.9;
        assert!(latest_won, "coalescing must persist the newest snapshot");
    }

    #[test]
    fn saver_survives_an_empty_flush() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store).expect("spawn saver");
        saver.flush().expect("flush with nothing queued");
    }
}
