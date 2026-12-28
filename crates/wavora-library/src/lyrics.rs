//! Disposable derived data lives outside the catalog so cache writes cannot
//! invalidate playlist projections or compete with history for the WAL writer.
use super::{CatalogError, create_private_directory, prepare_private_file};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use wavora_domain::TrackId;
use wavora_media::{LYRICS_INDEX_VERSION, LoadedLyrics, lyrics_source_key};

/// Limit allocation even when a cache database has been damaged.
const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

pub struct LyricsCache(Connection);

impl LyricsCache {
    /// Opens the rebuildable index in the application's cache directory.
    ///
    /// # Errors
    /// Returns an error if the cache cannot be opened or initialized.
    pub fn open(dir: &Path) -> Result<Self, CatalogError> {
        create_private_directory(dir)?;
        let path = dir.join("lyrics-v1.sqlite3");
        prepare_private_file(&path)?;
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_millis(100))?;
        // Two independent workers may open a new database simultaneously.
        super::retry_on_busy(|| {
            let mode: String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
            if !mode.eq_ignore_ascii_case("wal") {
                db.pragma_update(None, "journal_mode", "WAL")?;
            }
            Ok(())
        })?;
        db.execute_batch(
            "
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS lyrics_rebuild (
                id INTEGER PRIMARY KEY CHECK(id=1)
            );
            CREATE TABLE IF NOT EXISTS lyrics (
                track_id TEXT PRIMARY KEY NOT NULL,
                version INTEGER NOT NULL,
                source_key BLOB NOT NULL CHECK(length(source_key) = 32),
                payload BLOB NOT NULL
            );",
        )?;
        // A competing writer can win. Never queue playback behind cache writes.
        db.busy_timeout(std::time::Duration::ZERO)?;
        Ok(Self(db))
    }

    /// Atomically discard all derived results (including negative hits) and
    /// remember the explicit request until the worker finishes its sweep.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot commit the reset.
    pub fn begin_rebuild(&mut self) -> Result<(), CatalogError> {
        super::retry_on_busy(|| {
            let tx = self.0.transaction()?;
            tx.execute("INSERT OR IGNORE INTO lyrics_rebuild VALUES(1)", [])?;
            tx.execute("DELETE FROM lyrics", [])?;
            tx.commit()?;
            Ok(())
        })
    }

    /// # Errors
    /// Returns an error if SQLite cannot read the pending request.
    pub fn rebuild_pending(&self) -> Result<bool, CatalogError> {
        super::retry_on_busy(|| Ok(self.0.prepare("SELECT 1 FROM lyrics_rebuild")?.exists([])?))
    }

    /// # Errors
    /// Returns an error if SQLite cannot acknowledge the completed sweep.
    pub fn finish_rebuild(&self) -> Result<(), CatalogError> {
        super::retry_on_busy(|| {
            self.0.execute("DELETE FROM lyrics_rebuild", [])?;
            Ok(())
        })
    }

    /// Discard entries for identities reaped by the catalog. Use short reads
    /// so a long sweep cannot pin either WAL. Keep repairable tombstones.
    ///
    /// # Errors
    /// Returns an error if a database is unavailable during maintenance.
    pub fn prune(
        &mut self,
        catalog: &super::CatalogReader,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), CatalogError> {
        let mut exists = catalog
            .connection
            .prepare("SELECT 1 FROM tracks WHERE id=?1")?;
        let mut cursor = String::new();
        while !cancelled() {
            let ids = self
                .0
                .prepare(
                    "SELECT track_id FROM lyrics WHERE track_id>?1 ORDER BY track_id LIMIT 256",
                )?
                .query_map([&cursor], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let Some(last) = ids.last() else { break };
            cursor.clone_from(last);
            let mut removed = Vec::new();
            for id in ids {
                if !exists.exists([&id])? {
                    removed.push(id);
                }
            }
            if !removed.is_empty() {
                let tx = self.0.transaction()?;
                for id in removed {
                    tx.execute("DELETE FROM lyrics WHERE track_id=?1", [id])?;
                }
                tx.commit()?;
            }
        }
        Ok(())
    }

    /// Check the key without reading or deserializing the payload on warm scans.
    #[must_use]
    pub fn contains(&self, id: TrackId, key: &[u8; 32]) -> bool {
        self.0
            .query_row(
                "SELECT 1 FROM lyrics WHERE track_id=?1 AND version=?2 AND source_key=?3",
                params![id.to_string(), LYRICS_INDEX_VERSION, key],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// A hit can represent a successful search with no lyrics (JSON null).
    #[must_use]
    pub fn lookup(&self, id: TrackId, key: &[u8; 32]) -> Option<Option<LoadedLyrics>> {
        let bytes: Vec<u8> = self
            .0
            .query_row(
                "SELECT payload FROM lyrics
             WHERE track_id=?1 AND version=?2 AND source_key=?3 AND length(payload)<=?4",
                params![
                    id.to_string(),
                    LYRICS_INDEX_VERSION,
                    key,
                    i64::try_from(MAX_PAYLOAD).ok()?
                ],
                |row| row.get(0),
            )
            .ok()?;
        let loaded: Option<LoadedLyrics> = serde_json::from_slice(&bytes).ok()?;
        if let Some(doc) = loaded.as_ref().and_then(|l| l.content.timeline()) {
            doc.validate().ok()?;
        }
        Some(loaded)
    }

    /// Commit only a successful, stable observation. Failed candidates may be
    /// transient read errors, even when a lower-ranked fallback was usable.
    /// Returns whether a row was written.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot commit the observation.
    pub fn store(
        &self,
        id: TrackId,
        key: &[u8; 32],
        uri: &str,
        duration_ms: u64,
        signature: &[u8; 32],
        loaded: Option<&LoadedLyrics>,
    ) -> Result<bool, CatalogError> {
        if loaded.is_some_and(|l| !l.diagnostics.is_empty()) {
            return Ok(false);
        }
        let Ok(bytes) = serde_json::to_vec(&loaded) else {
            return Ok(false);
        };
        if bytes.len() > MAX_PAYLOAD
            || lyrics_source_key(uri, duration_ms, signature).as_ref() != Some(key)
        {
            return Ok(false);
        }
        let written = self.0.execute(
            "INSERT INTO lyrics(track_id, version, source_key, payload) VALUES(?1,?2,?3,?4)
             ON CONFLICT(track_id) DO UPDATE SET
                 version=excluded.version, source_key=excluded.source_key, payload=excluded.payload
             WHERE lyrics.version <= excluded.version",
            params![id.to_string(), LYRICS_INDEX_VERSION, key, bytes],
        )?;
        Ok(written != 0)
    }
}

/// Minimal input for an independent lyrics projection.
pub struct LyricsSource {
    pub id: TrackId,
    pub uri: String,
    pub duration_ms: u64,
    pub signature: [u8; 32],
}

impl super::CatalogReader {
    /// Read one bounded page, releasing the catalog snapshot before tag I/O.
    ///
    /// # Errors
    /// Returns an error if the catalog cannot be queried or decoded.
    pub fn lyrics_sources_after(
        &self,
        after: Option<TrackId>,
    ) -> Result<Vec<LyricsSource>, CatalogError> {
        let cursor = after.map(|id| id.to_string()).unwrap_or_default();
        let rows = self
            .connection
            .prepare(
                "SELECT id,uri,duration_ms,audio_signature FROM tracks
             WHERE available=1 AND id>?1 ORDER BY id LIMIT 128",
            )?
            .query_map([cursor], |row| {
                Ok(LyricsSource {
                    id: super::parse_track_id(row, 0)?,
                    uri: row.get(1)?,
                    duration_ms: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                    signature: super::blob_32(row, 3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Resolve the committed identity in one snapshot after scan reconciliation.
    ///
    /// # Errors
    /// Returns an error if the catalog cannot be queried.
    pub fn lyrics_source(&self, uri: &str) -> Result<Option<LyricsSource>, CatalogError> {
        self.connection
            .prepare(
                "SELECT id,duration_ms,audio_signature FROM tracks WHERE uri=?1 AND available=1",
            )?
            .query_row([uri], |row| {
                Ok(LyricsSource {
                    id: super::parse_track_id(row, 0)?,
                    uri: uri.to_owned(),
                    duration_ms: u64::try_from(row.get::<_, i64>(1)?).unwrap_or_default(),
                    signature: super::blob_32(row, 2)?,
                })
            })
            .optional()
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavora_media::{load_lyrics, path_to_file_uri};

    #[test]
    fn lyrics_rebuild_clears_all_versions_and_keeps_committed_progress_on_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut cache = LyricsCache::open(root.path()).unwrap();
        let reader = LyricsCache::open(root.path()).unwrap();
        let audio = root.path().join("song.flac");
        std::fs::write(
            &audio,
            include_bytes!("../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
        let uri = path_to_file_uri(&audio);
        let key = lyrics_source_key(&uri, 80, &[1; 32]).unwrap();
        let loaded = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
        let id = TrackId::new();
        let store = |cache: &LyricsCache| {
            cache
                .store(id, &key, &uri, 80, &[1; 32], Some(&loaded))
                .unwrap()
        };
        assert!(store(&cache));
        cache
            .0
            .execute(
                "INSERT INTO lyrics VALUES ('orphan', 0, zeroblob(32), x'ff')",
                [],
            )
            .unwrap();
        assert!(reader.lookup(id, &key).unwrap().is_some());
        cache.begin_rebuild().unwrap();
        assert!(reader.rebuild_pending().unwrap());
        assert!(
            !reader
                .0
                .prepare("SELECT 1 FROM lyrics")
                .unwrap()
                .exists([])
                .unwrap()
        );
        assert!(store(&cache));
        drop(reader);
        drop(cache);
        let reopened = LyricsCache::open(root.path()).unwrap();
        assert!(reopened.rebuild_pending().unwrap());
        assert!(reopened.lookup(id, &key).unwrap().is_some());
        reopened.finish_rebuild().unwrap();
        assert!(!reopened.rebuild_pending().unwrap());
    }

    #[test]
    fn lyrics_cache_resumes_after_interrupted_upgrade_per_track() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("song.flac");
        std::fs::write(
            &audio,
            include_bytes!("../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
        let uri = path_to_file_uri(&audio);
        let key = lyrics_source_key(&uri, 80, &[1; 32]).unwrap();
        let loaded = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
        let store =
            |cache: &LyricsCache, id| cache.store(id, &key, &uri, 80, &[1; 32], Some(&loaded));
        let done = TrackId::new();
        let pending = TrackId::new();
        {
            let cache = LyricsCache::open(dir.path()).unwrap();
            store(&cache, done).unwrap();
            store(&cache, pending).unwrap();
            cache.0.execute("UPDATE lyrics SET version=0", []).unwrap();
            store(&cache, done).unwrap();
            let competing = LyricsCache::open(dir.path()).unwrap();
            competing.0.execute_batch("BEGIN IMMEDIATE").unwrap();
            assert!(store(&cache, pending).is_err());
            assert!(cache.lookup(done, &key).is_some());
        }
        let cache = LyricsCache::open(dir.path()).unwrap();
        assert!(cache.contains(done, &key));
        assert!(!cache.contains(pending, &key));
        store(&cache, pending).unwrap();
        assert!(cache.contains(pending, &key));
    }

    #[test]
    fn lyrics_cache_tracks_missing_candidates_versions_corruption_and_binding() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("track.flac");
        std::fs::write(
            &audio,
            include_bytes!("../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
        let uri = path_to_file_uri(&audio);
        let id = TrackId::new();
        let key = || lyrics_source_key(&uri, 80, &[1; 32]).unwrap();
        let first = key();
        assert_ne!(first, lyrics_source_key(&uri, 81, &[1; 32]).unwrap());
        assert_ne!(first, lyrics_source_key(&uri, 80, &[2; 32]).unwrap());
        let cache = LyricsCache::open(dir.path()).unwrap();
        let loaded = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
        cache
            .store(id, &first, &uri, 80, &[1; 32], Some(&loaded))
            .unwrap();
        drop(cache);
        let cache = LyricsCache::open(dir.path()).unwrap();
        let hit = cache.lookup(id, &first).unwrap().unwrap();
        assert_eq!(hit.origin, loaded.origin);
        assert_eq!(hit.content.timeline(), loaded.content.timeline());
        let sidecar = dir.path().join("track.flac.ttml");
        std::fs::write(
            &sidecar,
            "<tt><body><p begin=\"0s\" end=\"1s\">new</p></body></tt>",
        )
        .unwrap();
        let added = key();
        assert!(!cache.contains(id, &added));
        std::fs::write(&sidecar, "invalid").unwrap();
        assert_ne!(key(), added);
        cache.store(id, &added, &uri, 80, &[1; 32], None).unwrap();
        assert!(cache.contains(id, &first), "racing write was discarded");
        let fallback = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
        cache
            .store(id, &key(), &uri, 80, &[1; 32], Some(&fallback))
            .unwrap();
        assert!(!cache.contains(id, &key()), "partial reads are retryable");
        std::fs::remove_file(sidecar).unwrap();
        assert_eq!(first, key());
        cache.0.execute("UPDATE lyrics SET version=0", []).unwrap();
        assert!(!cache.contains(id, &first));
        assert!(cache.lookup(id, &first).is_none());
        cache
            .store(id, &first, &uri, 80, &[1; 32], Some(&loaded))
            .unwrap();
        cache
            .0
            .execute("UPDATE lyrics SET payload=x'ff'", [])
            .unwrap();
        assert!(cache.lookup(id, &first).is_none());
        std::fs::write(&audio, "changed tags").unwrap();
        assert_ne!(first, key());
        let catalog = super::super::Catalog::open(dir.path().join("catalog.sqlite3")).unwrap();
        let mut cache = cache;
        cache.prune(&catalog.reader().unwrap(), || false).unwrap();
        assert!(!cache.contains(id, &first));
        std::fs::remove_file(audio).unwrap();
        assert!(lyrics_source_key(&uri, 80, &[1; 32]).is_none());
    }
}
