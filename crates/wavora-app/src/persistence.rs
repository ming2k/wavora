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

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use std::{io, thread};

use crate::config::{PersistenceError, PersistenceStore};

#[derive(Default)]
struct Slot {
    pending: Option<Vec<u8>>,
    posted: u64,
    completed: u64,
    last_error: Option<String>,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    signal: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The application owns the writer's lifetime. Only the worker shares the slot.
pub struct PersistenceSaver {
    shared: Arc<Shared>,
}

impl PersistenceSaver {
    /// Spawns the writer thread.
    ///
    /// # Errors
    ///
    /// Returns the operating-system thread creation error.
    pub fn spawn(store: PersistenceStore) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("wavora-persistence".to_owned())
            .spawn(move || writer_loop(&worker, &store))?;
        Ok(Self { shared })
    }

    /// Posts a serialized snapshot; returns immediately. A still-queued
    /// older snapshot is replaced by this one.
    pub fn save(&self, payload: Vec<u8>) {
        let mut slot = self.shared.lock();
        slot.posted += 1;
        slot.pending = Some(payload);
        drop(slot);
        self.shared.signal.notify_all();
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
        let slot = self.shared.lock();
        let target = slot.posted;
        let (slot, _) = self
            .shared
            .signal
            .wait_timeout_while(slot, Duration::from_secs(10), |slot| {
                slot.completed < target
            })
            .unwrap_or_else(PoisonError::into_inner);
        if slot.completed < target {
            return Err(PersistenceError::Io(io::Error::other(
                "persistence writer did not finish within the 10s flush budget",
            )));
        }
        // An earlier write may have failed while the latest was still pending.
        if let Some(error) = &slot.last_error {
            return Err(PersistenceError::Io(io::Error::other(error.clone())));
        }
        Ok(())
    }
}

impl Drop for PersistenceSaver {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.signal.notify_all();
    }
}

fn writer_loop(shared: &Shared, store: &PersistenceStore) {
    loop {
        let mut slot = shared
            .signal
            .wait_while(shared.lock(), |slot| {
                slot.pending.is_none() && !slot.shutdown
            })
            .unwrap_or_else(PoisonError::into_inner);
        let Some(payload) = slot.pending.take() else {
            return;
        };
        let generation = slot.posted;
        drop(slot);

        let result = store.write_config_bytes(&payload);
        let mut slot = shared.lock();
        slot.last_error = result.err().map(|error| error.to_string());
        slot.completed = generation;
        drop(slot);
        shared.signal.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, snapshot_config};

    #[test]
    fn saver_flushes_the_latest_snapshot_before_returning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store.clone()).expect("spawn saver");
        let config = AppConfig::default();
        let payload = snapshot_config(&config).expect("serialize");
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
            saver.save(snapshot_config(&config).expect("serialize"));
        }
        saver.flush().expect("flush");
        let (reloaded, _) = store.load_resilient().expect("reload");
        #[allow(clippy::float_cmp)]
        let latest_won = reloaded.volume == 0.9;
        assert!(latest_won, "coalescing must persist the newest snapshot");
    }

    #[test]
    fn flush_waits_for_recovery_after_a_failed_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store.clone()).unwrap();
        // A directory cannot be replaced by the config file, even as root.
        std::fs::create_dir(store.config_path()).unwrap();
        saver.save(b"{}".to_vec());
        assert!(saver.flush().is_err());
        std::fs::remove_dir(store.config_path()).unwrap();

        let payload = snapshot_config(&AppConfig::default()).unwrap();
        saver.save(payload.clone());
        saver.flush().unwrap();
        assert_eq!(std::fs::read(store.config_path()).unwrap(), payload);
    }

    #[test]
    fn saver_survives_an_empty_flush() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = PersistenceStore::in_dir(dir.path());
        let saver = PersistenceSaver::spawn(store).expect("spawn saver");
        saver.flush().expect("flush with nothing queued");
    }
}
