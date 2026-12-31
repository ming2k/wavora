//! Durable media identity, playback history, favorites, and manual playlists.
//!
//! Paths and embedded tags are mutable observations. The catalog assigns a
//! random [`TrackId`] once and keeps playlist references attached to that ID
//! while a scanner reconciles moves and metadata-only edits.

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use wavora_domain::{Playlist, PlaylistId, Track, TrackId};
use wavora_media::{
    AcousticFingerprint, CachedAudioEvidence, FileIdentity, ScannedTrack,
    acoustic_fingerprints_match,
};

mod playlists;
pub use playlists::{ManualPlaylist, ManualPlaylistSummary, PlaylistSnapshot};

const FAVORITES_KIND: &str = "favorites";
const SCHEMA_VERSION: i64 = 4;
const EXACT_DURATION_TOLERANCE_MS: u64 = 1_500;
const MIN_FUZZY_DURATION_TOLERANCE_MS: u64 = 3_000;
const MAX_FUZZY_DURATION_TOLERANCE_MS: u64 = 10_000;
const MAX_FUZZY_CANDIDATES: usize = 32;
/// Upper bound on rows the fuzzy matcher will pull (and stat) per scanned
/// track. Generously above `MAX_FUZZY_CANDIDATES` so genuinely-ambiguous
/// libraries are still detected, while a pathological in-band window can
/// never turn one scanned file into thousands of UI-thread `stat()` calls.
const MAX_FUZZY_LAZY_ROW_WINDOW: usize = 4 * MAX_FUZZY_CANDIDATES;
const MAX_ACOUSTIC_FINGERPRINT_ITEMS: usize = 2_048;
/// A tombstone must stay unavailable for at least this long before it may be
/// reaped. Long enough that a temporarily unmounted drive or a brief rename
/// storm does not lose repairable playlist references, short enough that the
/// table does not grow without bound across months of retagging.
const TOMBSTONE_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("catalog I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("catalog database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("catalog contains an invalid identifier: {0}")]
    InvalidId(#[from] uuid::Error),
    #[error("playlist names cannot be empty")]
    EmptyPlaylistName,
    #[error("the requested playlist does not exist")]
    PlaylistNotFound,
    #[error("system playlists cannot be renamed or deleted")]
    SystemPlaylist,
    #[error("unsupported catalog schema version {0}")]
    UnsupportedSchema(i64),
    #[error("playlist ID already exists with different contents")]
    PlaylistConflict,
    #[error("unknown or unavailable track {0}")]
    UnavailableTrack(TrackId),
    #[error("invalid playlist entry or destination")]
    InvalidEntry,
    #[error("no library scan is active")]
    NoActiveScan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaylistEntry {
    pub id: i64,
    pub playlist_id: PlaylistId,
    pub track_id: TrackId,
    pub position: i64,
    pub added_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MostPlayedTrack {
    pub track: Track,
    pub play_count: u64,
}

struct ScanSession {
    scope: wavora_media::ScanScope,
    epoch: i64,
}

/// Shared busy timeout for every catalog connection (ADR-0002).
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Monotonic ticket for symmetry-breaking jitter during SQLite busy retries.
static BUSY_RETRY_TICKET: AtomicU64 = AtomicU64::new(0);

/// Maximum reconciled tracks per SQLite write transaction in `reconcile_batch`.
/// Keeps each frame's batch atomic (≤ 96 tracks commits in one transaction)
/// while ensuring even a large post-suspend burst releases the WAL write lock
/// every few milliseconds and retains durable progress if interrupted.
const RECONCILE_BATCH_CHUNK: usize = 96;

/// Maximum rows per bulk status update (`mark_seen_uris`, `set_unavailable`)
/// so large warm scans or directory removals never monopolize the WAL writer.
const BULK_UPDATE_CHUNK: usize = 512;

pub struct Catalog {
    connection: Connection,
    path: PathBuf,
    active_scan: Option<ScanSession>,
}

impl Catalog {
    // Acquire the WAL writer slot upfront (`BEGIN IMMEDIATE`) before reading
    // any state that will be modified, so concurrent connections never hit
    // `SQLITE_BUSY_SNAPSHOT` on a deferred write upgrade. Keep every write
    // transaction short-lived and RAII-scoped so scans never starve playback
    // history writes or external CLI edits.
    fn write_tx(&mut self) -> rusqlite::Result<rusqlite::Transaction<'_>> {
        self.connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
    }

    /// Opens or creates the catalog and applies schema migrations.
    ///
    /// # Errors
    ///
    /// Returns an I/O or `SQLite` error when the catalog cannot be prepared.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, CatalogError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            create_private_directory(parent)?;
        }
        prepare_private_file(&path)?;
        let connection = Connection::open(&path)?;
        Self::from_connection(connection, path)
    }

    #[cfg(test)]
    fn in_memory() -> Result<Self, CatalogError> {
        Self::from_connection(Connection::open_in_memory()?, PathBuf::from(":memory:"))
    }

    fn from_connection(mut connection: Connection, path: PathBuf) -> Result<Self, CatalogError> {
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;",
        )?;
        retry_on_busy(|| initialize_connection(&mut connection, &path))?;
        Ok(Self {
            connection,
            path,
            active_scan: None,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens a concurrent read-only connection under SQLite WAL mode.
    ///
    /// The reader executes read queries concurrently with active writer
    /// transactions without acquiring exclusive locks.
    ///
    /// # Errors
    ///
    /// Returns an error when opening the read connection fails.
    pub fn reader(&self) -> Result<CatalogReader, CatalogError> {
        CatalogReader::open(&self.path)
    }

    /// Begins a reconciliation boundary for `scope` with a monotonic
    /// `scan_epoch`.
    ///
    /// Intentionally does **not** hold a SQLite write transaction open across
    /// the scan: each reconciliation batch and [`Self::finish_scan`] run in
    /// short-lived `BEGIN IMMEDIATE` transactions so concurrent writers
    /// (playback history, external CLI commands) never stall on `SQLITE_BUSY`
    /// while a background scan decodes media files.
    pub fn begin_scan(&mut self, scope: impl Into<wavora_media::ScanScope>) {
        self.abort_scan();
        let scope = scope.into();
        let epoch: i64 = self
            .connection
            .query_row(
                "SELECT COALESCE(MAX(scan_epoch), 0) + 1 FROM tracks",
                [],
                |row| row.get(0),
            )
            .unwrap_or(1);
        self.active_scan = Some(ScanSession { scope, epoch });
    }

    /// Cancels the active scan session so [`Self::finish_scan`] will not
    /// tombstone unseen rows after an incomplete walk. Already-committed
    /// batches remain durable so the next scan starts warm.
    pub fn abort_scan(&mut self) {
        self.active_scan = None;
    }

    /// Marks every available track's derived metadata projection as stale
    /// (`metadata_version = 0`) while preserving durable `TrackId`s, playlists,
    /// favorites, playback history, and decoded audio identity evidence.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be updated.
    pub fn invalidate_metadata_index(&mut self) -> Result<usize, CatalogError> {
        let tx = self.write_tx()?;
        let changed = tx.execute(
            "UPDATE tracks SET metadata_version = 0 WHERE available = 1",
            [],
        )?;
        tx.commit()?;
        Ok(changed)
    }

    /// Runs lightweight, non-blocking SQLite maintenance (`PRAGMA optimize`
    /// and a passive WAL checkpoint) after a completed index rebuild.
    pub fn maintenance_checkpoint(&mut self) {
        let _ = self
            .connection
            .execute_batch("PRAGMA optimize; PRAGMA wal_checkpoint(PASSIVE);");
    }

    /// Reconciles a filesystem observation into an immutable catalog ID.
    ///
    /// Exact tag-independent PCM evidence is preferred. A strict, versioned
    /// acoustic match can reconnect one missing candidate after exact matching
    /// fails. Path and inode remain locator hints rather than identities.
    ///
    /// # Errors
    ///
    /// Returns an error when catalog reconciliation or identifier parsing fails.
    pub fn reconcile(&mut self, scanned: &ScannedTrack) -> Result<Track, CatalogError> {
        let now = unix_time_ms();
        let epoch = self.active_scan.as_ref().map_or(0, |scan| scan.epoch);
        let tx = self.write_tx()?;
        let id = reconcile_track(&tx, scanned, now, epoch)?;
        let track = track_query(&tx, "t.id = ?1", params![id.to_string()])?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        tx.commit()?;
        Ok(track)
    }

    /// Reconciles a batch of scan observations in short-lived chunked
    /// transactions, sharing transaction setup overhead while bounding how
    /// long the WAL writer lock is held.
    ///
    /// Individual failures roll back only their own savepoint and do not abort
    /// the rest of the batch: each observation reports its own outcome, and
    /// every returned `Track` is already durably committed before the caller
    /// exposes it to playback or other connections.
    ///
    /// # Errors
    ///
    /// Returns an error only when opening or committing a chunk transaction
    /// fails; per-track errors are reported per item.
    pub fn reconcile_batch(
        &mut self,
        batch: &[ScannedTrack],
    ) -> Result<Vec<Result<Track, CatalogError>>, CatalogError> {
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = Vec::with_capacity(batch.len());
        let now = unix_time_ms();
        let epoch = self.active_scan.as_ref().map_or(0, |scan| scan.epoch);
        for chunk in batch.chunks(RECONCILE_BATCH_CHUNK) {
            let mut tx = self.write_tx()?;
            for scanned in chunk {
                let outcome = (|| -> Result<Track, CatalogError> {
                    let sp = tx.savepoint()?;
                    let id = reconcile_track(&sp, scanned, now, epoch)?;
                    let track = track_query(&sp, "t.id = ?1", params![id.to_string()])?
                        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                    sp.commit()?;
                    Ok(track)
                })();
                results.push(outcome);
            }
            tx.commit()?;
        }
        Ok(results)
    }

    /// Marks an unchanged scan observation as seen so `finish_scan` keeps its
    /// record available, restoring availability when it was previously lost.
    /// Returns the catalog ID, or `None` when the URI has no record yet.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried or updated.
    pub fn mark_seen_uri(&mut self, uri: &str) -> Result<Option<TrackId>, CatalogError> {
        let epoch = self.active_scan.as_ref().map_or(0, |scan| scan.epoch);
        let tx = self.write_tx()?;
        let record: Option<TrackId> = tx
            .query_row(
                "SELECT id FROM tracks WHERE uri = ?1
                 ORDER BY updated_at_ms DESC LIMIT 1",
                params![uri],
                |row| parse_track_id(row, 0),
            )
            .optional()?;
        let Some(id) = record else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE tracks SET available = 1, scan_epoch = ?2 WHERE id = ?1",
            params![id.to_string(), epoch],
        )?;
        tx.commit()?;
        Ok(Some(id))
    }

    /// Marks a batch of URIs as seen in the current scan epoch using a single
    /// prepared statement per short-lived chunk transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried or updated.
    pub fn mark_seen_uris(&mut self, uris: &[String]) -> Result<(), CatalogError> {
        if uris.is_empty() {
            return Ok(());
        }
        let epoch = self.active_scan.as_ref().map_or(0, |scan| scan.epoch);
        for chunk in uris.chunks(BULK_UPDATE_CHUNK) {
            let tx = self.write_tx()?;
            {
                let mut stmt = tx.prepare(
                    "UPDATE tracks SET available = 1, scan_epoch = ?2
                     WHERE id = (
                         SELECT id FROM tracks WHERE uri = ?1
                         ORDER BY updated_at_ms DESC LIMIT 1
                     )",
                )?;
                for uri in chunk {
                    stmt.execute(params![uri, epoch])?;
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// Resolves track IDs for a batch of URIs using one cached statement.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn track_ids_for_uris(
        &self,
        uris: &[String],
    ) -> Result<Vec<Option<TrackId>>, CatalogError> {
        let mut stmt = self
            .connection
            .prepare("SELECT id FROM tracks WHERE uri = ?1 ORDER BY updated_at_ms DESC LIMIT 1")?;
        let mut out = Vec::with_capacity(uris.len());
        for uri in uris {
            let id = stmt
                .query_row(params![uri], |row| parse_track_id(row, 0))
                .optional()?;
            out.push(id);
        }
        Ok(out)
    }

    /// Marks the given tracks unavailable in short-lived chunk transactions
    /// and returns how many rows changed.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be updated.
    pub fn set_unavailable(&mut self, ids: &[TrackId]) -> Result<usize, CatalogError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let now = unix_time_ms();
        let mut changed = 0usize;
        for chunk in ids.chunks(BULK_UPDATE_CHUNK) {
            let tx = self.write_tx()?;
            {
                let mut stmt = tx.prepare(
                    "UPDATE tracks SET available = 0, updated_at_ms = ?2 WHERE id = ?1 AND available = 1",
                )?;
                for id in chunk {
                    changed += stmt.execute(params![id.to_string(), now])?;
                }
            }
            tx.commit()?;
        }
        Ok(changed)
    }

    /// Completes a scan and marks unseen records under its root unavailable.
    /// Records are retained so playlist items become repairable tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error when no scan is active or the catalog cannot be updated.
    pub fn finish_scan(&mut self) -> Result<Vec<TrackId>, CatalogError> {
        let scan = self.active_scan.take().ok_or(CatalogError::NoActiveScan)?;
        // Precompute root file-vs-directory checks outside the SQLite write
        // transaction so no filesystem `stat()` runs while holding the WAL lock.
        let root_matchers: Vec<(&Path, bool)> = scan
            .scope
            .roots()
            .iter()
            .map(|r| {
                let root = r.canonical();
                (root, root.is_file())
            })
            .collect();
        let now = unix_time_ms();
        let tx = self.write_tx()?;
        let missing = {
            let mut statement =
                tx.prepare("SELECT id, path FROM tracks WHERE available = 1 AND scan_epoch < ?1")?;
            let rows = statement.query_map(params![scan.epoch], |row| {
                Ok((
                    parse_track_id(row, 0)?,
                    PathBuf::from(row.get::<_, String>(1)?),
                ))
            })?;
            let mut missing = Vec::new();
            for row in rows {
                let (id, path) = row?;
                let is_in_scan = root_matchers.iter().any(|&(root, is_file)| {
                    if is_file {
                        path == root
                    } else {
                        path.starts_with(root)
                    }
                });
                if is_in_scan {
                    missing.push(id);
                }
            }
            missing
        };
        if !missing.is_empty() {
            let mut update =
                tx.prepare("UPDATE tracks SET available = 0, updated_at_ms = ?2 WHERE id = ?1")?;
            for id in &missing {
                update.execute(params![id.to_string(), now])?;
            }
        }
        // Reap unreferenced tombstones inside the same transaction. Rows are
        // retained as unavailable so playlist items pointing at them stay
        // repairable, but a tombstone that no playlist (or playback history)
        // references and that is past the retention window can never be
        // repaired again — nothing links back to it. Without this sweep the
        // tracks table grows monotonically with every retag/re-encode, and
        // the fuzzy-candidate query slows down with it.
        let _ = reap_stale_tombstones(&tx, now)?;
        tx.commit()?;
        Ok(missing)
    }

    /// Loads one track, including an unavailable tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn track(&self, id: TrackId) -> Result<Option<Track>, CatalogError> {
        track_query(&self.connection, "t.id = ?1", params![id.to_string()])
    }

    /// Loads the exact, tag-independent PCM signature for one track.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried or contains an
    /// invalid signature.
    pub fn audio_signature(&self, id: TrackId) -> Result<Option<[u8; 32]>, CatalogError> {
        query_audio_signature(&self.connection, id)
    }

    /// Loads the currently available track at a file URI.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn track_by_uri(&self, uri: &str) -> Result<Option<Track>, CatalogError> {
        track_query(
            &self.connection,
            "t.uri = ?1 AND t.available = 1",
            params![uri],
        )
    }

    /// Loads all available library tracks.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn available_tracks(&self) -> Result<Vec<Track>, CatalogError> {
        tracks_query(&self.connection, "t.available = 1", [])
    }

    /// Sets the availability flag of a track.
    ///
    /// # Errors
    ///
    /// Returns an error when updating the catalog fails.
    pub fn set_available(
        &mut self,
        track_id: TrackId,
        available: bool,
    ) -> Result<(), CatalogError> {
        self.connection.execute(
            "UPDATE tracks SET available = ?2, updated_at_ms = ?3 WHERE id = ?1",
            params![track_id.to_string(), available, unix_time_ms()],
        )?;
        Ok(())
    }

    /// Looks up a track ID by its file URI.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn track_id_for_uri(&self, uri: &str) -> Result<Option<TrackId>, CatalogError> {
        query_track_id_for_uri(&self.connection, uri)
    }

    /// Loads scanner hints that avoid recomputing unchanged audio evidence,
    /// keyed by path for constant-time lookup during a scan. Only currently
    /// available tracks are loaded so recycled inodes cannot trigger false hits.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog contains invalid audio evidence.
    pub fn audio_evidence_cache(
        &self,
    ) -> Result<HashMap<PathBuf, CachedAudioEvidence>, CatalogError> {
        query_audio_evidence_cache(&self.connection)
    }

    /// Creates an empty manual playlist.
    ///
    /// # Errors
    ///
    /// Returns an error for an empty name or a failed catalog transaction.
    pub fn create_playlist(&mut self, name: &str) -> Result<Playlist, CatalogError> {
        self.create_playlist_with_tracks(PlaylistId::new(), name, &[])
    }

    /// Loads user-created playlists in display order.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn playlists(&self) -> Result<Vec<Playlist>, CatalogError> {
        query_playlists(&self.connection)
    }

    /// Renames a manual playlist.
    ///
    /// # Errors
    ///
    /// Returns an error for an empty name, a system playlist, or a database failure.
    pub fn rename_playlist(
        &mut self,
        playlist_id: PlaylistId,
        name: &str,
    ) -> Result<(), CatalogError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CatalogError::EmptyPlaylistName);
        }
        let tx = self.write_tx()?;
        ensure_manual_playlist(&tx, playlist_id)?;
        tx.execute(
            "UPDATE playlists SET name = ?2, updated_at_ms = ?3 WHERE id = ?1",
            params![playlist_id.to_string(), name, unix_time_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a manual playlist and its items.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing/system playlist or a database failure.
    pub fn delete_playlist(&mut self, playlist_id: PlaylistId) -> Result<(), CatalogError> {
        let tx = self.write_tx()?;
        ensure_manual_playlist(&tx, playlist_id)?;
        tx.execute(
            "DELETE FROM playlists WHERE id = ?1",
            params![playlist_id.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Appends a track to a playlist. Duplicate tracks are allowed.
    ///
    /// # Errors
    ///
    /// Returns an error for missing records or a failed transaction.
    pub fn add_to_playlist(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<PlaylistEntry, CatalogError> {
        self.append_track(playlist_id, track_id, false)?
            .ok_or(CatalogError::InvalidEntry)
    }

    fn append_track(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
        unique: bool,
    ) -> Result<Option<PlaylistEntry>, CatalogError> {
        let transaction = self.write_tx()?;
        let entry = append_track_in_tx(&transaction, playlist_id, track_id, unique)?;
        transaction.commit()?;
        Ok(entry)
    }

    /// Returns whether `track_id` already exists in `playlist_id`.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing playlist or a failed query.
    pub fn playlist_contains_track(
        &self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<bool, CatalogError> {
        ensure_playlist_exists(&self.connection, playlist_id)?;
        let exists: bool = self.connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM playlist_items
                WHERE playlist_id = ?1 AND track_id = ?2
            )",
            params![playlist_id.to_string(), track_id.to_string()],
            |row| row.get(0),
        )?;
        Ok(exists)
    }

    /// Returns the IDs of all user playlists containing `track_id`.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn playlists_containing_track(
        &self,
        track_id: TrackId,
    ) -> Result<Vec<PlaylistId>, CatalogError> {
        let mut statement = self.connection.prepare(
            "SELECT DISTINCT item.playlist_id
             FROM playlist_items item
             JOIN playlists p ON p.id = item.playlist_id
             WHERE item.track_id = ?1 AND p.system_kind IS NULL",
        )?;
        let rows =
            statement.query_map(params![track_id.to_string()], |row| row.get::<_, String>(0))?;
        let mut playlists = Vec::new();
        for row in rows {
            let raw = row?;
            if let Ok(id) = raw.parse::<PlaylistId>() {
                playlists.push(id);
            }
        }
        Ok(playlists)
    }

    /// Removes all occurrences of `track_id` from `playlist_id`.
    ///
    /// Returns the number of removed entries.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing playlist or a failed transaction.
    pub fn remove_track_from_playlist(
        &mut self,
        playlist_id: PlaylistId,
        track_id: TrackId,
    ) -> Result<usize, CatalogError> {
        let playlist_str = playlist_id.to_string();
        let transaction = self.write_tx()?;
        ensure_playlist_exists(&transaction, playlist_id)?;
        let removed = transaction.execute(
            "DELETE FROM playlist_items WHERE playlist_id = ?1 AND track_id = ?2",
            params![&playlist_str, track_id.to_string()],
        )?;
        if removed > 0 {
            normalize_positions(&transaction, &playlist_str)?;
            transaction.execute(
                "UPDATE playlists SET updated_at_ms = ?2 WHERE id = ?1",
                params![&playlist_str, unix_time_ms()],
            )?;
        }
        transaction.commit()?;
        Ok(removed)
    }

    /// Loads stable playlist-entry identities in playback order.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn playlist_entries(
        &self,
        playlist_id: PlaylistId,
    ) -> Result<Vec<PlaylistEntry>, CatalogError> {
        query_playlist_entries(&self.connection, playlist_id)
    }

    /// Returns playlist tracks including unavailable tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing playlist or an invalid catalog record.
    pub fn playlist_tracks(&self, playlist_id: PlaylistId) -> Result<Vec<Track>, CatalogError> {
        query_playlist_tracks(&self.connection, playlist_id)
    }

    /// Removes one occurrence from a playlist and compacts its positions.
    ///
    /// # Errors
    ///
    /// Returns an error when the transaction cannot be committed.
    pub fn remove_playlist_entry(&mut self, entry_id: i64) -> Result<(), CatalogError> {
        self.edit_entry(None, entry_id, None)
    }

    /// Moves one playlist occurrence to a zero-based position.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing entry or a failed transaction.
    pub fn move_playlist_entry(
        &mut self,
        entry_id: i64,
        new_position: usize,
    ) -> Result<(), CatalogError> {
        self.edit_entry(None, entry_id, Some(new_position))
    }

    /// Adds or removes a track from the built-in favorites playlist.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing track or a failed transaction.
    pub fn set_favorite(&mut self, track_id: TrackId, favorite: bool) -> Result<(), CatalogError> {
        let transaction = self.write_tx()?;
        let playlist_id = favorites_playlist_id(&transaction)?;
        let existing: Option<i64> = transaction
            .query_row(
                "SELECT item.id FROM playlist_items item
                 WHERE item.playlist_id = ?1 AND item.track_id = ?2 LIMIT 1",
                params![playlist_id.to_string(), track_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        match (favorite, existing) {
            (true, None) => {
                append_track_in_tx(&transaction, playlist_id, track_id, false)?;
            }
            (false, Some(id)) => {
                playlists::edit_entry_in_tx(&transaction, None, id, None)?;
            }
            _ => {}
        }
        transaction.commit()?;
        Ok(())
    }

    /// Records a play and updates restart state atomically.
    ///
    /// # Errors
    ///
    /// Returns an error when the transaction cannot be committed.
    pub fn record_played(&mut self, track_id: TrackId) -> Result<(), CatalogError> {
        let now = unix_time_ms();
        let transaction = self.write_tx()?;
        let latest_ms: Option<i64> = transaction.query_row(
            "SELECT MAX(last_played_at_ms) FROM playback_history",
            [],
            |row| row.get(0),
        )?;
        let played_at_ms = match latest_ms {
            Some(previous) if previous >= now => previous.saturating_add(1),
            _ => now,
        };
        transaction.execute(
            "INSERT INTO playback_history (track_id, last_played_at_ms, play_count)
             VALUES (?1, ?2, 1)
             ON CONFLICT(track_id) DO UPDATE SET
                 last_played_at_ms = excluded.last_played_at_ms,
                 play_count = playback_history.play_count + 1",
            params![track_id.to_string(), played_at_ms],
        )?;
        transaction.execute(
            "INSERT INTO catalog_state (key, value) VALUES ('last_track_id', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![track_id.to_string()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Imports restart state without incrementing play statistics.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be updated.
    pub fn set_last_track(&mut self, track_id: TrackId) -> Result<(), CatalogError> {
        self.connection.execute(
            "INSERT INTO catalog_state (key, value) VALUES ('last_track_id', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![track_id.to_string()],
        )?;
        Ok(())
    }

    /// Loads recently played tracks, most recent first.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn recent_tracks(&self, limit: usize) -> Result<Vec<Track>, CatalogError> {
        query_recent_tracks(&self.connection, limit)
    }

    /// Loads the most played available tracks with at least `min_plays` plays,
    /// highest play count first, breaking ties by most recent playback.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn most_played_tracks(
        &self,
        limit: usize,
        min_plays: u64,
    ) -> Result<Vec<MostPlayedTrack>, CatalogError> {
        query_most_played_tracks(&self.connection, limit, min_plays)
    }

    /// Local calendar day as `YYYYMMDD` (falling back to UTC epoch day), used
    /// to keep daily mixes stable throughout the user's local day.
    #[must_use]
    pub fn local_day_seed(&self) -> u64 {
        query_local_day_seed(&self.connection)
    }

    /// Reads the persisted daily-mix refresh salt for `day` (`0` when unset or
    /// stored for an earlier day).
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn daily_mix_salt(&self, day: u64) -> Result<u64, CatalogError> {
        query_daily_mix_salt(&self.connection, day)
    }

    /// Persists the daily-mix refresh salt for `day` so manual refreshes
    /// survive app restarts within the same local day.
    ///
    /// # Errors
    ///
    /// Returns an error when updating the catalog fails.
    pub fn set_daily_mix_salt(&self, day: u64, salt: u64) -> Result<(), CatalogError> {
        let encoded = format!("{day}:{salt}");
        self.connection.execute(
            "INSERT INTO catalog_state (key, value) VALUES ('daily_mix_seed', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![encoded],
        )?;
        Ok(())
    }

    /// Returns the set of artwork content hashes currently referenced by
    /// available tracks, used to garbage-collect unreferenced disk cache files.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn active_artwork_hashes(&self) -> Result<HashSet<[u8; 32]>, CatalogError> {
        query_active_artwork_hashes(&self.connection)
    }

    /// Loads the restart track identity.
    ///
    /// # Errors
    ///
    /// Returns an error when the catalog cannot be queried.
    pub fn last_track_id(&self) -> Result<Option<TrackId>, CatalogError> {
        query_last_track_id(&self.connection)
    }
}

fn initialize_connection(connection: &mut Connection, path: &Path) -> Result<(), CatalogError> {
    if path != Path::new(":memory:") {
        // Query journal mode before mutating it so opening an already-WAL
        // database takes only a shared read lock.
        let journal_mode: String =
            connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        if !journal_mode.eq_ignore_ascii_case("wal") {
            connection.pragma_update(None, "journal_mode", "WAL")?;
        }
    }
    migrate(connection)?;
    ensure_favorites_playlist(connection)?;
    Ok(())
}

fn ensure_favorites_playlist(connection: &mut Connection) -> Result<(), CatalogError> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM playlists WHERE system_kind = ?1)",
        params![FAVORITES_KIND],
        |row| row.get(0),
    )?;
    if !exists {
        let now = unix_time_ms();
        let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT OR IGNORE INTO playlists (id, name, system_kind, created_at_ms, updated_at_ms)
             VALUES (?1, 'Favorites', ?2, ?3, ?3)",
            params![PlaylistId::new().to_string(), FAVORITES_KIND, now],
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn is_sqlite_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(err, _)
            if matches!(
                err.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

/// Retries a SQLite initialization operation when SQLite returns an immediate
/// `SQLITE_BUSY`/`SQLITE_LOCKED` (for example, during rollback-to-WAL journal
/// mode transitions where SQLite bypasses `busy_timeout` to avoid a
/// SHARED→EXCLUSIVE upgrade deadlock).
fn retry_on_busy<T, F>(mut op: F) -> Result<T, CatalogError>
where
    F: FnMut() -> Result<T, CatalogError>,
{
    let deadline = Instant::now() + BUSY_TIMEOUT;
    let mut attempt = 0u32;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(CatalogError::Database(err)) if is_sqlite_busy(&err) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(CatalogError::Database(err));
                }
                attempt = attempt.saturating_add(1);
                let base_ms = (1u64 << attempt.min(6)).min(50);
                let ticket = BUSY_RETRY_TICKET.fetch_add(1, Ordering::Relaxed);
                let jitter_ms = (ticket.wrapping_mul(7) % 13) + 1;
                let delay = std::time::Duration::from_millis(base_ms + jitter_ms)
                    .min(deadline.saturating_duration_since(now));
                std::thread::sleep(delay);
            }
            Err(other) => return Err(other),
        }
    }
}

fn favorites_playlist_id(connection: &Connection) -> Result<PlaylistId, CatalogError> {
    connection
        .query_row(
            "SELECT id FROM playlists WHERE system_kind = ?1",
            params![FAVORITES_KIND],
            |row| parse_playlist_id(row, 0),
        )
        .map_err(Into::into)
}

fn append_track_in_tx(
    transaction: &Connection,
    playlist_id: PlaylistId,
    track_id: TrackId,
    unique: bool,
) -> Result<Option<PlaylistEntry>, CatalogError> {
    if unique {
        ensure_manual_playlist(transaction, playlist_id)?;
        if transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id=?1 AND track_id=?2)",
            params![playlist_id.to_string(), track_id.to_string()],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        playlists::ensure_available(transaction, &[track_id])?;
    } else {
        ensure_playlist_exists(transaction, playlist_id)?;
    }
    let position = transaction.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_items WHERE playlist_id = ?1",
        params![playlist_id.to_string()],
        |row| row.get(0),
    )?;
    let added_at_ms = unix_time_ms();
    transaction.execute(
        "INSERT INTO playlist_items (playlist_id, track_id, position, added_at_ms)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            playlist_id.to_string(),
            track_id.to_string(),
            position,
            added_at_ms
        ],
    )?;
    let id = transaction.last_insert_rowid();
    transaction.execute(
        "UPDATE playlists SET updated_at_ms = ?2 WHERE id = ?1",
        params![playlist_id.to_string(), added_at_ms],
    )?;
    Ok(Some(PlaylistEntry {
        id,
        playlist_id,
        track_id,
        position,
        added_at_ms,
    }))
}

/// Deletes tombstones that can no longer be repaired by any future scan.
///
/// A tombstone is repairable only through something that still references
/// it: a playlist item or a playback-history row. A row that is
/// unavailable, past the retention window, and referenced by nothing
/// cannot come back — even if the file reappears, evidence matching
/// inserts (or repairs) by signature, and an orphaned row with no
/// incoming reference would just be dead weight. Deleting those keeps
/// the table (and the fuzzy-candidate query that deliberately scans
/// unavailable rows) bounded across years of retagging and re-encoding.
///
/// Runs inside the caller's transaction; returns the number reaped.
fn reap_stale_tombstones(connection: &Connection, now: i64) -> Result<usize, CatalogError> {
    let reaped = connection.execute(
        "DELETE FROM tracks
         WHERE available = 0
           AND updated_at_ms < ?1
           AND NOT EXISTS (SELECT 1 FROM playlist_items item WHERE item.track_id = tracks.id)
           AND NOT EXISTS (
                SELECT 1 FROM playback_history played WHERE played.track_id = tracks.id
            )",
        params![now.saturating_sub(TOMBSTONE_RETENTION_MS)],
    )?;
    Ok(reaped)
}

/// A dedicated read-only catalog connection that executes queries concurrently
/// with background writes under SQLite WAL mode without lock contention.
pub struct CatalogReader {
    connection: Connection,
}

impl CatalogReader {
    /// Opens a read-only connection to the catalog database file.
    ///
    /// # Errors
    ///
    /// Returns an error when opening the connection fails.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CatalogError> {
        let path = path.as_ref();
        let connection = if path == Path::new(":memory:") {
            Connection::open_in_memory()?
        } else {
            let conn = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.busy_timeout(BUSY_TIMEOUT)?;
            conn.execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA query_only = ON;",
            )?;
            let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            if !matches!(version, 2..=SCHEMA_VERSION) {
                return Err(CatalogError::UnsupportedSchema(version));
            }
            conn
        };
        Ok(Self { connection })
    }

    /// Loads a track by ID.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn track(&self, id: TrackId) -> Result<Option<Track>, CatalogError> {
        track_query(&self.connection, "t.id = ?1", params![id.to_string()])
    }

    /// Loads the audio signature for a track.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn audio_signature(&self, id: TrackId) -> Result<Option<[u8; 32]>, CatalogError> {
        query_audio_signature(&self.connection, id)
    }

    /// Loads a track by its URI.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn track_by_uri(&self, uri: &str) -> Result<Option<Track>, CatalogError> {
        track_query(
            &self.connection,
            "t.uri = ?1 AND t.available = 1",
            params![uri],
        )
    }

    /// Loads all available library tracks.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn available_tracks(&self) -> Result<Vec<Track>, CatalogError> {
        tracks_query(&self.connection, "t.available = 1", [])
    }

    /// Looks up a track ID by its URI.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn track_id_for_uri(&self, uri: &str) -> Result<Option<TrackId>, CatalogError> {
        query_track_id_for_uri(&self.connection, uri)
    }

    /// Loads audio evidence cache for scanner fast-path.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn audio_evidence_cache(
        &self,
    ) -> Result<HashMap<PathBuf, CachedAudioEvidence>, CatalogError> {
        query_audio_evidence_cache(&self.connection)
    }

    /// Loads all playlists in the catalog.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn playlists(&self) -> Result<Vec<Playlist>, CatalogError> {
        query_playlists(&self.connection)
    }

    /// Loads playlist tracks.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn playlist_tracks(&self, playlist_id: PlaylistId) -> Result<Vec<Track>, CatalogError> {
        query_playlist_tracks(&self.connection, playlist_id)
    }

    /// Loads playlist entries.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn playlist_entries(
        &self,
        playlist_id: PlaylistId,
    ) -> Result<Vec<PlaylistEntry>, CatalogError> {
        query_playlist_entries(&self.connection, playlist_id)
    }

    /// Loads recent tracks.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn recent_tracks(&self, limit: usize) -> Result<Vec<Track>, CatalogError> {
        query_recent_tracks(&self.connection, limit)
    }

    /// Loads the most played available tracks with at least `min_plays` plays.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn most_played_tracks(
        &self,
        limit: usize,
        min_plays: u64,
    ) -> Result<Vec<MostPlayedTrack>, CatalogError> {
        query_most_played_tracks(&self.connection, limit, min_plays)
    }

    /// Returns the set of artwork content hashes currently referenced by
    /// available tracks, used to garbage-collect unreferenced disk cache files.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn active_artwork_hashes(&self) -> Result<HashSet<[u8; 32]>, CatalogError> {
        query_active_artwork_hashes(&self.connection)
    }

    /// Loads the last selected track ID.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn last_track_id(&self) -> Result<Option<TrackId>, CatalogError> {
        query_last_track_id(&self.connection)
    }

    /// Returns the cached artwork content hash for `uri`, if recorded in the catalog.
    ///
    /// # Errors
    ///
    /// Returns an error when querying the catalog fails.
    pub fn artwork_hash_by_uri(&self, uri: &str) -> Result<Option<[u8; 32]>, CatalogError> {
        let hash_bytes: Option<Option<Vec<u8>>> = self
            .connection
            .query_row(
                "SELECT artwork_hash
                 FROM tracks
                 WHERE uri = ?1
                 ORDER BY updated_at_ms DESC
                 LIMIT 1",
                params![uri],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hash_bytes
            .flatten()
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()))
    }
}

fn query_active_artwork_hashes(connection: &Connection) -> Result<HashSet<[u8; 32]>, CatalogError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT artwork_hash
         FROM tracks
         WHERE available = 1 AND artwork_hash IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    let mut hashes = HashSet::new();
    for bytes in rows.collect::<Result<Vec<_>, _>>()? {
        if let Ok(hash) = <[u8; 32]>::try_from(bytes) {
            hashes.insert(hash);
        }
    }
    Ok(hashes)
}

fn query_audio_signature(
    connection: &Connection,
    id: TrackId,
) -> Result<Option<[u8; 32]>, CatalogError> {
    connection
        .query_row(
            "SELECT audio_signature FROM tracks WHERE id = ?1",
            params![id.to_string()],
            |row| blob_32(row, 0),
        )
        .optional()
        .map_err(Into::into)
}

fn query_track_id_for_uri(
    connection: &Connection,
    uri: &str,
) -> Result<Option<TrackId>, CatalogError> {
    let id = connection
        .query_row(
            "SELECT id FROM tracks WHERE uri = ?1 ORDER BY updated_at_ms DESC LIMIT 1",
            params![uri],
            |row| parse_track_id(row, 0),
        )
        .optional()?;
    Ok(id)
}

fn query_audio_evidence_cache(
    connection: &Connection,
) -> Result<HashMap<PathBuf, CachedAudioEvidence>, CatalogError> {
    // Read-only CLI connections can precede the first writable upgrade.
    let schema: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let projection = if schema == 2 { "1" } else { "metadata_version" };
    let mut statement = connection.prepare(&format!(
        "SELECT path, device, inode, size_bytes, modified_ns, audio_signature,
                acoustic_fingerprint_algorithm, acoustic_fingerprint, {projection}
         FROM tracks
         WHERE available = 1
         ORDER BY updated_at_ms DESC"
    ))?;
    let rows = statement.query_map([], |row| {
        Ok(CachedAudioEvidence {
            metadata_version: row.get(8)?,
            path: PathBuf::from(row.get::<_, String>(0)?),
            file: FileIdentity {
                device: row
                    .get::<_, Option<i64>>(1)?
                    .and_then(|value| u64::try_from(value).ok()),
                inode: row
                    .get::<_, Option<i64>>(2)?
                    .and_then(|value| u64::try_from(value).ok()),
                size_bytes: u64::try_from(row.get::<_, i64>(3)?).unwrap_or_default(),
                modified_ns: row.get(4)?,
            },
            audio_signature: blob_32(row, 5)?,
            acoustic_fingerprint: optional_acoustic_fingerprint(row, 6, 7)?,
        })
    })?;
    let mut cache = HashMap::new();
    for entry in rows.collect::<Result<Vec<_>, _>>()? {
        cache.entry(entry.path.clone()).or_insert(entry);
    }
    Ok(cache)
}

fn query_playlist_tracks(
    connection: &Connection,
    playlist_id: PlaylistId,
) -> Result<Vec<Track>, CatalogError> {
    ensure_playlist_exists(connection, playlist_id)?;
    let mut statement = connection.prepare(
        "SELECT t.id, t.uri, t.title, t.artist, t.album, t.duration_ms, t.codec,
                    EXISTS (
                        SELECT 1 FROM playlist_items favorite
                        JOIN playlists fp ON fp.id = favorite.playlist_id
                        WHERE favorite.track_id = t.id AND fp.system_kind = 'favorites'
                    ), t.available, t.artwork_hash
             FROM playlist_items item
             JOIN tracks t ON t.id = item.track_id
             WHERE item.playlist_id = ?1
             ORDER BY item.position, item.id",
    )?;
    let rows = statement.query_map(params![playlist_id.to_string()], track_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn query_playlists(connection: &Connection) -> Result<Vec<Playlist>, CatalogError> {
    let mut statement = connection.prepare(
        "SELECT id, name, system_kind, created_at_ms, updated_at_ms
         FROM playlists WHERE system_kind IS NULL
         ORDER BY name COLLATE NOCASE, created_at_ms",
    )?;
    let rows = statement.query_map([], playlist_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn query_playlist_entries(
    connection: &Connection,
    playlist_id: PlaylistId,
) -> Result<Vec<PlaylistEntry>, CatalogError> {
    let mut statement = connection.prepare(
        "SELECT id, playlist_id, track_id, position, added_at_ms
         FROM playlist_items WHERE playlist_id = ?1
         ORDER BY position, id",
    )?;
    let rows = statement.query_map(params![playlist_id.to_string()], |row| {
        Ok(PlaylistEntry {
            id: row.get(0)?,
            playlist_id: parse_playlist_id(row, 1)?,
            track_id: parse_track_id(row, 2)?,
            position: row.get(3)?,
            added_at_ms: row.get(4)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn query_recent_tracks(connection: &Connection, limit: usize) -> Result<Vec<Track>, CatalogError> {
    let mut statement = connection.prepare(
        "SELECT t.id, t.uri, t.title, t.artist, t.album, t.duration_ms, t.codec,
                EXISTS (
                    SELECT 1 FROM playlist_items favorite
                    JOIN playlists fp ON fp.id = favorite.playlist_id
                    WHERE favorite.track_id = t.id AND fp.system_kind = 'favorites'
                ), t.available, t.artwork_hash
         FROM playback_history h
         JOIN tracks t ON t.id = h.track_id
         WHERE t.available = 1
         ORDER BY h.last_played_at_ms DESC
         LIMIT ?1",
    )?;
    let rows = statement.query_map(
        params![i64::try_from(limit).unwrap_or(i64::MAX)],
        track_from_row,
    )?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn query_most_played_tracks(
    connection: &Connection,
    limit: usize,
    min_plays: u64,
) -> Result<Vec<MostPlayedTrack>, CatalogError> {
    let min_plays = i64::try_from(min_plays.max(1)).unwrap_or(i64::MAX);
    let mut statement = connection.prepare(
        "SELECT t.id, t.uri, t.title, t.artist, t.album, t.duration_ms, t.codec,
                EXISTS (
                    SELECT 1 FROM playlist_items favorite
                    JOIN playlists fp ON fp.id = favorite.playlist_id
                    WHERE favorite.track_id = t.id AND fp.system_kind = 'favorites'
                ), t.available, t.artwork_hash,
                h.play_count
         FROM playback_history h
         JOIN tracks t ON t.id = h.track_id
         WHERE t.available = 1 AND h.play_count >= ?1
         ORDER BY h.play_count DESC, h.last_played_at_ms DESC
         LIMIT ?2",
    )?;
    let rows = statement.query_map(
        params![min_plays, i64::try_from(limit).unwrap_or(i64::MAX)],
        |row| {
            let track = track_from_row(row)?;
            let count: i64 = row.get(10)?;
            Ok(MostPlayedTrack {
                track,
                play_count: u64::try_from(count.max(0)).unwrap_or(0),
            })
        },
    )?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn query_daily_mix_salt(connection: &Connection, day: u64) -> Result<u64, CatalogError> {
    let stored: Option<String> = connection
        .query_row(
            "SELECT value FROM catalog_state WHERE key = 'daily_mix_seed'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(raw) = stored else {
        return Ok(0);
    };
    let Some((stored_day, stored_salt)) = raw.split_once(':') else {
        return Ok(0);
    };
    if stored_day.parse::<u64>().ok() == Some(day) {
        Ok(stored_salt.parse::<u64>().unwrap_or(0))
    } else {
        Ok(0)
    }
}

fn query_local_day_seed(connection: &Connection) -> u64 {
    connection
        .query_row(
            "SELECT CAST(strftime('%Y%m%d', 'now', 'localtime') AS INTEGER)",
            [],
            |row| row.get::<_, i64>(0),
        )
        .ok()
        .and_then(|value| u64::try_from(value).ok())
        .filter(|&value| value > 0)
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() / 86_400)
        })
}

fn query_last_track_id(connection: &Connection) -> Result<Option<TrackId>, CatalogError> {
    connection
        .query_row(
            "SELECT value FROM catalog_state WHERE key = 'last_track_id'",
            [],
            |row| parse_track_id(row, 0),
        )
        .optional()
        .map_err(Into::into)
}

// Schema v2 already contains the first metadata projection. Preserve it.
fn upgrade_v2(tx: &rusqlite::Transaction<'_>) -> Result<(), CatalogError> {
    tx.execute_batch("ALTER TABLE tracks ADD COLUMN metadata_version INTEGER NOT NULL DEFAULT 1;")?;
    tx.pragma_update(None, "user_version", 3_i64)?;
    Ok(())
}

// Drop retired pre-ADR-0008 SQLite artwork BLOB tables and ensure optional
// playlist descriptions exist so durable user data stays compact and complete.
fn upgrade_v3(tx: &rusqlite::Transaction<'_>) -> Result<bool, CatalogError> {
    let had_legacy_artwork = tx
        .prepare(
            "SELECT 1 FROM sqlite_master
             WHERE type = 'table'
               AND name IN ('artwork_variant', 'artwork', 'track_artworks', 'artworks')
             LIMIT 1",
        )?
        .exists([])?;
    tx.execute_batch(
        "DROP TABLE IF EXISTS artwork_variant;
         DROP TABLE IF EXISTS artwork;
         DROP TABLE IF EXISTS track_artworks;
         DROP TABLE IF EXISTS artworks;
         CREATE TABLE IF NOT EXISTS playlist_descriptions (
             playlist_id TEXT PRIMARY KEY NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
             description TEXT NOT NULL
         );",
    )?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(had_legacy_artwork)
}

fn migrate(connection: &mut Connection) -> Result<(), CatalogError> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if !matches!(version, 0 | 2 | 3) {
        return Err(CatalogError::UnsupportedSchema(version));
    }
    let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Re-check inside the exclusive writer transaction in case another
    // connection initialized the database concurrently.
    let current: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current == SCHEMA_VERSION {
        tx.commit()?;
        return Ok(());
    }
    if current == 2 {
        upgrade_v2(&tx)?;
        let dropped_legacy = upgrade_v3(&tx)?;
        tx.commit()?;
        if dropped_legacy {
            let _ = connection.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        }
        return Ok(());
    }
    if current == 3 {
        let dropped_legacy = upgrade_v3(&tx)?;
        tx.commit()?;
        if dropped_legacy {
            let _ = connection.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        }
        return Ok(());
    }
    if current != 0 {
        return Err(CatalogError::UnsupportedSchema(current));
    }
    tx.execute_batch(
        "CREATE TABLE tracks (
             id                 TEXT PRIMARY KEY NOT NULL,
             uri                TEXT NOT NULL,
             path               TEXT NOT NULL,
             title              TEXT NOT NULL,
             artist             TEXT NOT NULL,
             album              TEXT NOT NULL,
             duration_ms        INTEGER NOT NULL,
             codec              TEXT NOT NULL,
             artwork_hash       BLOB CHECK(artwork_hash IS NULL OR length(artwork_hash) = 32),
             device             INTEGER,
             inode              INTEGER,
             size_bytes         INTEGER NOT NULL,
             modified_ns        INTEGER NOT NULL,
             audio_signature    BLOB NOT NULL CHECK(length(audio_signature) = 32),
             acoustic_fingerprint_algorithm INTEGER,
             acoustic_fingerprint BLOB,
             available          INTEGER NOT NULL CHECK(available IN (0, 1)),
             scan_epoch         INTEGER NOT NULL DEFAULT 0,
             created_at_ms      INTEGER NOT NULL,
             updated_at_ms      INTEGER NOT NULL,
             metadata_version   INTEGER NOT NULL DEFAULT 1,
             CHECK (
                 (acoustic_fingerprint_algorithm IS NULL
                  AND acoustic_fingerprint IS NULL)
                 OR
                 (acoustic_fingerprint_algorithm IS NOT NULL
                  AND acoustic_fingerprint IS NOT NULL
                  AND length(acoustic_fingerprint) % 4 = 0)
             )
         );
         CREATE INDEX tracks_uri_available ON tracks(uri, available);
         CREATE INDEX tracks_file_identity ON tracks(device, inode, available);
         CREATE INDEX tracks_audio_signature ON tracks(audio_signature, duration_ms);
         CREATE INDEX tracks_fuzzy_candidates ON tracks(duration_ms, available)
             WHERE acoustic_fingerprint IS NOT NULL;
         CREATE INDEX tracks_scan_epoch ON tracks(scan_epoch, available);

         CREATE TABLE playlists (
             id                 TEXT PRIMARY KEY NOT NULL,
             name               TEXT NOT NULL CHECK(length(trim(name)) > 0),
             system_kind        TEXT UNIQUE,
             created_at_ms      INTEGER NOT NULL,
             updated_at_ms      INTEGER NOT NULL
         );
         CREATE TABLE playlist_items (
             id                 INTEGER PRIMARY KEY AUTOINCREMENT,
             playlist_id        TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
             track_id           TEXT NOT NULL REFERENCES tracks(id) ON DELETE RESTRICT,
             position           INTEGER NOT NULL,
             added_at_ms        INTEGER NOT NULL
         );
         CREATE INDEX playlist_items_order ON playlist_items(playlist_id, position, id);
         CREATE INDEX playlist_items_track ON playlist_items(track_id);
         CREATE TABLE playlist_descriptions (
             playlist_id        TEXT PRIMARY KEY NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
             description        TEXT NOT NULL
         );

         CREATE TABLE playback_history (
             track_id           TEXT PRIMARY KEY NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
             last_played_at_ms   INTEGER NOT NULL,
             play_count         INTEGER NOT NULL
         );
         CREATE TABLE catalog_state (
             key                TEXT PRIMARY KEY NOT NULL,
             value              TEXT NOT NULL
         );",
    )?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

fn reconcile_track(
    connection: &Connection,
    scanned: &ScannedTrack,
    now: i64,
    epoch: i64,
) -> Result<TrackId, CatalogError> {
    let identity = find_identity(connection, scanned)?;
    let id = identity.unwrap_or(scanned.track.id);
    if identity.is_none() {
        insert_track(connection, id, scanned, now, epoch)?;
    } else {
        update_track(connection, id, scanned, now, epoch)?;
    }
    Ok(id)
}

fn find_identity(
    connection: &Connection,
    scanned: &ScannedTrack,
) -> Result<Option<TrackId>, CatalogError> {
    let same_path: Option<(TrackId, Vec<u8>, u64)> = connection
        .query_row(
            "SELECT id, audio_signature, duration_ms FROM tracks
             WHERE uri = ?1 AND available = 1
             ORDER BY updated_at_ms DESC LIMIT 1",
            params![scanned.track.uri],
            |row| {
                Ok((
                    parse_track_id(row, 0)?,
                    row.get(1)?,
                    u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                ))
            },
        )
        .optional()?;
    if let Some((id, signature, duration_ms)) = same_path {
        if signature == scanned.audio_signature
            && duration_ms.abs_diff(scanned.track.duration_ms) <= EXACT_DURATION_TOLERANCE_MS
        {
            return Ok(Some(id));
        }
        connection.execute(
            "UPDATE tracks SET available = 0, updated_at_ms = ?2 WHERE id = ?1",
            params![id.to_string(), unix_time_ms()],
        )?;
    }

    if let (Some(device), Some(inode)) = (scanned.file.device, scanned.file.inode) {
        let device = i64::try_from(device).ok();
        let inode = i64::try_from(inode).ok();
        let minimum_duration = sqlite_u64(
            scanned
                .track
                .duration_ms
                .saturating_sub(EXACT_DURATION_TOLERANCE_MS),
        );
        let maximum_duration = sqlite_u64(
            scanned
                .track
                .duration_ms
                .saturating_add(EXACT_DURATION_TOLERANCE_MS),
        );
        let by_file_identity = connection
            .query_row(
                "SELECT id FROM tracks
                 WHERE device = ?1 AND inode = ?2 AND audio_signature = ?3
                   AND duration_ms BETWEEN ?4 AND ?5
                 ORDER BY available DESC, updated_at_ms DESC LIMIT 1",
                params![
                    device,
                    inode,
                    scanned.audio_signature.as_slice(),
                    minimum_duration,
                    maximum_duration
                ],
                |row| parse_track_id(row, 0),
            )
            .optional()?;
        if by_file_identity.is_some() {
            return Ok(by_file_identity);
        }
    }

    let mut statement = connection.prepare(
        "SELECT id, path, available FROM tracks
         WHERE audio_signature = ?1 AND duration_ms BETWEEN ?2 AND ?3
         ORDER BY updated_at_ms DESC",
    )?;
    let minimum_duration = sqlite_u64(
        scanned
            .track
            .duration_ms
            .saturating_sub(EXACT_DURATION_TOLERANCE_MS),
    );
    let maximum_duration = sqlite_u64(
        scanned
            .track
            .duration_ms
            .saturating_add(EXACT_DURATION_TOLERANCE_MS),
    );
    let rows = statement.query_map(
        params![
            scanned.audio_signature.as_slice(),
            minimum_duration,
            maximum_duration
        ],
        |row| {
            Ok((
                parse_track_id(row, 0)?,
                PathBuf::from(row.get::<_, String>(1)?),
                row.get::<_, bool>(2)?,
            ))
        },
    )?;
    let candidates = rows
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|(_, path, available)| !*available || !path.exists())
        .map(|(id, _, _)| id)
        .collect::<Vec<_>>();
    if candidates.len() == 1 {
        return Ok(Some(candidates[0]));
    }
    find_fuzzy_identity(connection, scanned)
}

fn find_fuzzy_identity(
    connection: &Connection,
    scanned: &ScannedTrack,
) -> Result<Option<TrackId>, CatalogError> {
    let tolerance = fuzzy_duration_tolerance_ms(scanned.track.duration_ms);
    let minimum_duration = sqlite_u64(scanned.track.duration_ms.saturating_sub(tolerance));
    let maximum_duration = sqlite_u64(scanned.track.duration_ms.saturating_add(tolerance));
    let mut statement = connection.prepare(
        "SELECT id, path, available, acoustic_fingerprint_algorithm,
                acoustic_fingerprint
         FROM tracks
         WHERE duration_ms BETWEEN ?1 AND ?2
           AND acoustic_fingerprint_algorithm IS NOT NULL
           AND acoustic_fingerprint IS NOT NULL
         ORDER BY updated_at_ms DESC
         LIMIT ?3",
    )?;
    let rows = statement.query_map(
        params![
            minimum_duration,
            maximum_duration,
            i64::try_from(MAX_FUZZY_LAZY_ROW_WINDOW).unwrap_or(i64::MAX)
        ],
        |row| {
            Ok((
                parse_track_id(row, 0)?,
                PathBuf::from(row.get::<_, String>(1)?),
                row.get::<_, bool>(2)?,
                optional_acoustic_fingerprint(row, 3, 4)?,
            ))
        },
    )?;
    // Stats stay bounded: only the (small) row window is examined, never
    // every in-band row. A library whose in-band window is larger than this
    // is treated as ambiguous up front, instead of stat()ing thousands of
    // paths on the UI thread to find that out.
    let mut eligible = Vec::new();
    let mut exhausted = true;
    for row in rows {
        let (id, path, available, fingerprint) = row?;
        if eligible.len() >= MAX_FUZZY_CANDIDATES {
            exhausted = false;
            break;
        }
        if available && path.exists() {
            continue;
        }
        if let Some(fingerprint) = fingerprint {
            eligible.push((id, fingerprint));
        }
    }
    if !exhausted {
        return Ok(None);
    }
    let candidates = eligible
        .into_iter()
        .filter(|(_, fingerprint)| {
            acoustic_fingerprints_match(&scanned.acoustic_fingerprint, fingerprint)
        })
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    Ok((candidates.len() == 1).then(|| candidates[0]))
}

fn fuzzy_duration_tolerance_ms(duration_ms: u64) -> u64 {
    (duration_ms / 100).clamp(
        MIN_FUZZY_DURATION_TOLERANCE_MS,
        MAX_FUZZY_DURATION_TOLERANCE_MS,
    )
}

fn insert_track(
    connection: &Connection,
    id: TrackId,
    scanned: &ScannedTrack,
    now: i64,
    epoch: i64,
) -> Result<(), rusqlite::Error> {
    let acoustic_fingerprint = acoustic_fingerprint_blob(&scanned.acoustic_fingerprint);
    let artwork_hash = scanned
        .track
        .artwork_hash
        .as_ref()
        .map(<[u8; 32]>::as_slice);
    connection.execute(
        "INSERT INTO tracks (
             id, uri, path, title, artist, album, duration_ms, codec, artwork_hash,
             device, inode, size_bytes, modified_ns, audio_signature,
             acoustic_fingerprint_algorithm, acoustic_fingerprint,
             available, created_at_ms, updated_at_ms, scan_epoch, metadata_version
         ) VALUES (
             ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9,
             ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1, ?17, ?17, ?18, ?19
         )",
        params![
            id.to_string(),
            scanned.track.uri,
            scanned.path.to_string_lossy(),
            scanned.track.title,
            scanned.track.artist,
            scanned.track.album,
            sqlite_u64(scanned.track.duration_ms),
            scanned.track.codec,
            artwork_hash,
            scanned
                .file
                .device
                .and_then(|value| i64::try_from(value).ok()),
            scanned
                .file
                .inode
                .and_then(|value| i64::try_from(value).ok()),
            sqlite_u64(scanned.file.size_bytes),
            scanned.file.modified_ns,
            scanned.audio_signature.as_slice(),
            i64::from(scanned.acoustic_fingerprint.algorithm()),
            acoustic_fingerprint,
            now,
            epoch,
            wavora_media::METADATA_INDEX_VERSION
        ],
    )?;
    Ok(())
}

fn update_track(
    connection: &Connection,
    id: TrackId,
    scanned: &ScannedTrack,
    now: i64,
    epoch: i64,
) -> Result<(), rusqlite::Error> {
    let acoustic_fingerprint = acoustic_fingerprint_blob(&scanned.acoustic_fingerprint);
    let artwork_hash = scanned
        .track
        .artwork_hash
        .as_ref()
        .map(<[u8; 32]>::as_slice);
    connection.execute(
        "UPDATE tracks SET
             uri = ?2, path = ?3, title = ?4, artist = ?5, album = ?6,
             duration_ms = ?7, codec = ?8, artwork_hash = ?9, device = ?10, inode = ?11,
             size_bytes = ?12, modified_ns = ?13, audio_signature = ?14,
             acoustic_fingerprint_algorithm = ?15,
             acoustic_fingerprint = ?16, available = 1, updated_at_ms = ?17,
             scan_epoch = ?18, metadata_version = ?19
         WHERE id = ?1",
        params![
            id.to_string(),
            scanned.track.uri,
            scanned.path.to_string_lossy(),
            scanned.track.title,
            scanned.track.artist,
            scanned.track.album,
            sqlite_u64(scanned.track.duration_ms),
            scanned.track.codec,
            artwork_hash,
            scanned
                .file
                .device
                .and_then(|value| i64::try_from(value).ok()),
            scanned
                .file
                .inode
                .and_then(|value| i64::try_from(value).ok()),
            sqlite_u64(scanned.file.size_bytes),
            scanned.file.modified_ns,
            scanned.audio_signature.as_slice(),
            i64::from(scanned.acoustic_fingerprint.algorithm()),
            acoustic_fingerprint,
            now,
            epoch,
            wavora_media::METADATA_INDEX_VERSION
        ],
    )?;
    Ok(())
}

fn track_query<P>(
    connection: &Connection,
    condition: &str,
    parameters: P,
) -> Result<Option<Track>, CatalogError>
where
    P: rusqlite::Params,
{
    let query = format!(
        "SELECT t.id, t.uri, t.title, t.artist, t.album, t.duration_ms, t.codec,
                EXISTS (
                    SELECT 1 FROM playlist_items favorite
                    JOIN playlists fp ON fp.id = favorite.playlist_id
                    WHERE favorite.track_id = t.id AND fp.system_kind = 'favorites'
                ), t.available, t.artwork_hash
         FROM tracks t
         WHERE {condition} ORDER BY t.updated_at_ms DESC LIMIT 1"
    );
    connection
        .query_row(&query, parameters, track_from_row)
        .optional()
        .map_err(Into::into)
}

fn tracks_query<P>(
    connection: &Connection,
    condition: &str,
    parameters: P,
) -> Result<Vec<Track>, CatalogError>
where
    P: rusqlite::Params,
{
    let query = format!(
        "SELECT t.id, t.uri, t.title, t.artist, t.album, t.duration_ms, t.codec,
                EXISTS (
                    SELECT 1 FROM playlist_items favorite
                    JOIN playlists fp ON fp.id = favorite.playlist_id
                    WHERE favorite.track_id = t.id AND fp.system_kind = 'favorites'
                ), t.available, t.artwork_hash
         FROM tracks t
         WHERE {condition}
         ORDER BY lower(t.artist), lower(t.title), t.id"
    );
    let mut statement = connection.prepare(&query)?;
    let rows = statement.query_map(parameters, track_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn track_from_row(row: &Row<'_>) -> Result<Track, rusqlite::Error> {
    let artwork_hash = row
        .get::<_, Option<Vec<u8>>>(9)?
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
    Ok(Track {
        id: parse_track_id(row, 0)?,
        uri: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        duration_ms: u64::try_from(row.get::<_, i64>(5)?).unwrap_or_default(),
        codec: row.get(6)?,
        favorite: row.get(7)?,
        available: row.get(8)?,
        artwork_hash,
    })
}

fn playlist_from_row(row: &Row<'_>) -> Result<Playlist, rusqlite::Error> {
    Ok(Playlist {
        id: parse_playlist_id(row, 0)?,
        name: row.get(1)?,
        system_kind: row.get(2)?,
        created_at_ms: row.get(3)?,
        updated_at_ms: row.get(4)?,
    })
}

fn parse_track_id(row: &Row<'_>, index: usize) -> Result<TrackId, rusqlite::Error> {
    parse_id(row, index)
}

fn parse_playlist_id(row: &Row<'_>, index: usize) -> Result<PlaylistId, rusqlite::Error> {
    parse_id(row, index)
}

fn parse_id<T>(row: &Row<'_>, index: usize) -> Result<T, rusqlite::Error>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let value = row.get::<_, String>(index)?;
    value.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn blob_32(row: &Row<'_>, index: usize) -> Result<[u8; 32], rusqlite::Error> {
    let value = row.get::<_, Vec<u8>>(index)?;
    value.try_into().map_err(|value: Vec<u8>| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Blob,
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "expected 32-byte audio signature, found {} bytes",
                    value.len()
                ),
            )
            .into(),
        )
    })
}

fn acoustic_fingerprint_blob(fingerprint: &AcousticFingerprint) -> Vec<u8> {
    fingerprint
        .items()
        .iter()
        .flat_map(|item| item.to_le_bytes())
        .collect()
}

fn optional_acoustic_fingerprint(
    row: &Row<'_>,
    algorithm_index: usize,
    fingerprint_index: usize,
) -> Result<Option<AcousticFingerprint>, rusqlite::Error> {
    let algorithm = row.get::<_, Option<i64>>(algorithm_index)?;
    let fingerprint = row.get::<_, Option<Vec<u8>>>(fingerprint_index)?;
    let (algorithm, fingerprint) = match (algorithm, fingerprint) {
        (None, None) => return Ok(None),
        (Some(algorithm), Some(fingerprint)) => (algorithm, fingerprint),
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                fingerprint_index,
                rusqlite::types::Type::Blob,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "acoustic fingerprint algorithm and data must both be present",
                )
                .into(),
            ));
        }
    };
    let algorithm = u32::try_from(algorithm).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            algorithm_index,
            rusqlite::types::Type::Integer,
            Box::new(error),
        )
    })?;
    if !fingerprint.len().is_multiple_of(4) {
        return Err(rusqlite::Error::FromSqlConversionFailure(
            fingerprint_index,
            rusqlite::types::Type::Blob,
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "acoustic fingerprint length must be divisible by 4, found {} bytes",
                    fingerprint.len()
                ),
            )
            .into(),
        ));
    }
    if fingerprint.len() / 4 > MAX_ACOUSTIC_FINGERPRINT_ITEMS {
        return Err(rusqlite::Error::FromSqlConversionFailure(
            fingerprint_index,
            rusqlite::types::Type::Blob,
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("acoustic fingerprint exceeds {MAX_ACOUSTIC_FINGERPRINT_ITEMS} items"),
            )
            .into(),
        ));
    }
    let items = fingerprint
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    Ok(Some(AcousticFingerprint::from_parts(algorithm, items)))
}

fn ensure_playlist_exists(
    connection: &Connection,
    playlist_id: PlaylistId,
) -> Result<(), CatalogError> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM playlists WHERE id = ?1)",
        params![playlist_id.to_string()],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(CatalogError::PlaylistNotFound)
    }
}

fn ensure_manual_playlist(
    connection: &Connection,
    playlist_id: PlaylistId,
) -> Result<(), CatalogError> {
    let kind: Option<Option<String>> = connection
        .query_row(
            "SELECT system_kind FROM playlists WHERE id = ?1",
            params![playlist_id.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    match kind {
        Some(None) => Ok(()),
        Some(Some(_)) => Err(CatalogError::SystemPlaylist),
        None => Err(CatalogError::PlaylistNotFound),
    }
}

fn normalize_positions(connection: &Connection, playlist_id: &str) -> Result<(), rusqlite::Error> {
    let ids = {
        let mut statement = connection.prepare(
            "SELECT id FROM playlist_items WHERE playlist_id = ?1 ORDER BY position, id",
        )?;
        statement
            .query_map(params![playlist_id], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    for (position, id) in ids.into_iter().enumerate() {
        connection.execute(
            "UPDATE playlist_items SET position = ?2 WHERE id = ?1",
            params![id, i64::try_from(position).unwrap_or(i64::MAX)],
        )?;
    }
    Ok(())
}

fn create_private_directory(path: &Path) -> std::io::Result<()> {
    wavora_domain::create_private_directory(path)
}

fn prepare_private_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(_) => {
                // Newly created file: no existing SQLite connection can hold
                // POSIX fcntl locks on this inode yet.
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // Never open+close an already-existing SQLite file: POSIX
                // `close(2)` drops every `fcntl` lock held by this process on
                // the same inode across all open connections. `metadata` and
                // `set_permissions` use only `stat(2)`/`chmod(2)`.
                let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
                if mode != 0o600 {
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    #[cfg(not(unix))]
    {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or_default()
}

fn sqlite_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavora_media::{AcousticFingerprint, FileIdentity};

    fn acoustic_fingerprint(seed: u32) -> AcousticFingerprint {
        let mut state = seed;
        let items = (0..800)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state
            })
            .collect();
        AcousticFingerprint::from_parts(1, items)
    }

    fn scanned(path: &Path, title: &str, signature_byte: u8) -> ScannedTrack {
        let uri = format!("file://{}", path.display());
        ScannedTrack {
            track: Track {
                id: TrackId::new(),
                uri,
                title: title.to_owned(),
                artist: "Artist".to_owned(),
                album: "Album".to_owned(),
                duration_ms: 180_000,
                codec: "FLAC".to_owned(),
                favorite: false,
                available: true,
                artwork_hash: None,
            },
            path: path.to_owned(),
            file: FileIdentity {
                device: Some(1),
                inode: Some(u64::from(signature_byte)),
                size_bytes: 1_024,
                modified_ns: 1,
            },
            audio_signature: [signature_byte; 32],
            acoustic_fingerprint: acoustic_fingerprint(u32::from(signature_byte)),
        }
    }

    /// Tombstones referenced by nothing, whose file is gone and that passed
    /// the retention window, must eventually be deleted; ones a playlist
    /// still references must survive so the playlist stays repairable. This
    /// is the guard against the tracks table (and the fuzzy-candidate query)
    /// degrading monotonically across months of retagging.
    #[test]
    fn finish_scan_reaps_unreferenced_stale_tombstones_but_keeps_repairable_ones() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let root = Path::new("/missing");
        let orphan = scanned(&root.join("orphan.flac"), "Orphan", 3);
        let referenced = scanned(&root.join("kept.flac"), "Kept", 5);
        catalog.begin_scan(root);
        let orphan_id = catalog.reconcile(&orphan).expect("orphan track").id;
        let referenced_id = catalog.reconcile(&referenced).expect("kept track").id;
        catalog.finish_scan().expect("finish initial scan");
        let playlist = catalog.create_playlist("Road trip").expect("playlist");
        catalog
            .add_to_playlist(playlist.id, referenced_id)
            .expect("playlist item");

        // Both files vanish: a scan of the now-empty root marks both
        // unavailable, creating two tombstones — one referenced, one not.
        catalog.begin_scan(root);
        catalog.finish_scan().expect("finish vanishing scan");

        // Age both tombstones past the retention window.
        catalog
            .connection
            .execute(
                "UPDATE tracks SET updated_at_ms = ?1 WHERE available = 0",
                params![10_i64],
            )
            .expect("age tombstones");

        // The next scan reaps the unreferenced orphan but keeps the
        // playlist-referenced tombstone.
        catalog.begin_scan(root);
        catalog.finish_scan().expect("finish reaping scan");

        let surviving_orphan = catalog.track(orphan_id).expect("catalog query");
        let surviving_referenced = catalog.track(referenced_id).expect("catalog query");
        assert!(
            surviving_orphan.is_none(),
            "unreferenced stale tombstone was not reaped"
        );
        assert!(
            surviving_referenced.is_some_and(|track| !track.available),
            "playlist-referenced tombstone must survive for repair"
        );
        // And the reaped id must be reusable: a later re-encode of the same
        // evidence inserts fresh instead of colliding with a dead row.
        let resurrected = scanned(&root.join("orphan.flac"), "Orphan reborn", 3);
        catalog.begin_scan(root);
        catalog.reconcile(&resurrected).expect("resurrected track");
        catalog.finish_scan().expect("finish resurrection scan");
    }

    #[test]
    fn move_and_metadata_change_preserve_playlist_identity() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let original = scanned(Path::new("/missing/old.flac"), "Old title", 7);
        catalog.begin_scan(Path::new("/missing"));
        let first = catalog.reconcile(&original).expect("initial track");
        catalog.finish_scan().expect("finish initial scan");
        let playlist = catalog.create_playlist("Road trip").expect("playlist");
        catalog
            .add_to_playlist(playlist.id, first.id)
            .expect("playlist item");
        catalog.set_favorite(first.id, true).expect("favorite");

        let mut moved = scanned(Path::new("/missing/new.flac"), "Edited title", 7);
        moved.file.inode = Some(99);
        catalog.begin_scan(Path::new("/missing"));
        let reconciled = catalog.reconcile(&moved).expect("moved track");
        catalog.finish_scan().expect("finish moved scan");

        assert_eq!(reconciled.id, first.id);
        assert_eq!(reconciled.title, "Edited title");
        assert!(reconciled.favorite);
        let tracks = catalog
            .playlist_tracks(playlist.id)
            .expect("playlist tracks");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, first.id);
        assert_eq!(tracks[0].title, "Edited title");
    }

    #[test]
    fn replacing_a_path_does_not_retarget_existing_playlist_items() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let original = scanned(Path::new("/music/song.flac"), "Original", 1);
        let first = catalog.reconcile(&original).expect("initial track");
        let playlist = catalog.create_playlist("Keep").expect("playlist");
        catalog
            .add_to_playlist(playlist.id, first.id)
            .expect("playlist item");

        let replacement = scanned(Path::new("/music/song.flac"), "Replacement", 2);
        let second = catalog.reconcile(&replacement).expect("replacement");

        assert_ne!(first.id, second.id);
        let tracks = catalog
            .playlist_tracks(playlist.id)
            .expect("playlist tracks");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, first.id);
        assert_eq!(tracks[0].title, "Original");
    }

    #[test]
    fn a_unique_missing_fuzzy_match_preserves_identity_after_reencoding() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let original = scanned(Path::new("/missing/original.flac"), "Original", 21);
        let original_fingerprint = original.acoustic_fingerprint.clone();
        let first = catalog.reconcile(&original).expect("initial track");
        let playlist = catalog.create_playlist("Keep").expect("playlist");
        catalog
            .add_to_playlist(playlist.id, first.id)
            .expect("playlist item");

        let mut reencoded = scanned(Path::new("/missing/reencoded.mp3"), "Reencoded", 22);
        reencoded.file.inode = Some(222);
        reencoded.track.duration_ms += 2_000;
        reencoded.acoustic_fingerprint = original_fingerprint;
        let reconciled = catalog.reconcile(&reencoded).expect("reencoded track");

        assert_eq!(reconciled.id, first.id);
        assert_eq!(reconciled.uri, reencoded.track.uri);
        let playlist_tracks = catalog
            .playlist_tracks(playlist.id)
            .expect("playlist tracks");
        assert_eq!(playlist_tracks[0].id, first.id);
        assert_eq!(playlist_tracks[0].title, "Reencoded");
    }

    #[test]
    fn ambiguous_missing_fuzzy_matches_do_not_merge() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let first_path = root.join("first.flac");
        let second_path = root.join("second.flac");
        std::fs::write(&first_path, b"first").expect("first file");
        std::fs::write(&second_path, b"second").expect("second file");

        let mut catalog = Catalog::in_memory().expect("catalog");
        let first = scanned(&first_path, "First", 31);
        let shared_fingerprint = first.acoustic_fingerprint.clone();
        let first = catalog.reconcile(&first).expect("first track");
        let mut second = scanned(&second_path, "Second", 32);
        second.acoustic_fingerprint = shared_fingerprint.clone();
        let second = catalog.reconcile(&second).expect("second track");
        assert_ne!(first.id, second.id);

        std::fs::remove_file(&first_path).expect("remove first");
        std::fs::remove_file(&second_path).expect("remove second");
        let mut restored = scanned(&root.join("restored.mp3"), "Restored", 33);
        restored.acoustic_fingerprint = shared_fingerprint;
        let restored = catalog.reconcile(&restored).expect("restored track");

        assert_ne!(restored.id, first.id);
        assert_ne!(restored.id, second.id);
    }

    #[test]
    fn playlist_import_rolls_back_on_mid_batch_failure() {
        let mut catalog = Catalog::in_memory().unwrap();
        let track = catalog
            .reconcile(&scanned(Path::new("/music/test.flac"), "Song", 4))
            .unwrap();
        catalog
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER fail_second BEFORE INSERT ON playlist_items
            WHEN NEW.position = 1 BEGIN SELECT RAISE(ABORT, 'injected fault'); END;",
            )
            .unwrap();
        let id = PlaylistId::new();
        assert!(matches!(
            catalog.create_playlist_with_tracks(id, "Mix", &[track.id, track.id]),
            Err(CatalogError::Database(_))
        ));
        assert_eq!(catalog.playlists().unwrap(), []);
        assert_eq!(catalog.playlist_entries(id).unwrap(), []);
        assert!(catalog.connection.is_autocommit());
    }

    #[test]
    fn playlist_manual_edits_reject_wrong_owner_system_and_missing_tracks() {
        let mut catalog = Catalog::in_memory().unwrap();
        let track = catalog
            .reconcile(&scanned(Path::new("/music/test.flac"), "Song", 4))
            .unwrap();
        let a = catalog.create_playlist("A").unwrap();
        let b = catalog.create_playlist("B").unwrap();
        let entry = catalog.add_unique(a.id, track.id).unwrap().unwrap();
        let system = favorites_playlist_id(&catalog.connection).unwrap();
        assert!(matches!(
            catalog.add_unique(system, track.id),
            Err(CatalogError::SystemPlaylist)
        ));
        assert!(matches!(
            catalog.edit_manual_entry(b.id, entry.id, None),
            Err(CatalogError::InvalidEntry)
        ));
        assert!(matches!(
            catalog.edit_manual_entry(a.id, entry.id, Some(1)),
            Err(CatalogError::InvalidEntry)
        ));
        catalog.set_available(track.id, false).unwrap();
        assert!(matches!(
            catalog.add_unique(b.id, track.id),
            Err(CatalogError::UnavailableTrack(_))
        ));
        assert_eq!(catalog.playlist_entries(a.id).unwrap(), [entry]);
    }

    #[test]
    fn playlists_allow_duplicates_and_reordering() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let track = catalog
            .reconcile(&scanned(Path::new("/music/song.flac"), "Song", 3))
            .expect("track");
        let playlist = catalog.create_playlist("Loop").expect("playlist");
        let first = catalog
            .add_to_playlist(playlist.id, track.id)
            .expect("first item");
        let second = catalog
            .add_to_playlist(playlist.id, track.id)
            .expect("second item");

        catalog
            .move_playlist_entry(second.id, 0)
            .expect("move item");
        let entries = catalog.playlist_entries(playlist.id).expect("entries");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, second.id);
        assert_eq!(entries[1].id, first.id);
    }

    #[test]
    fn an_existing_identical_copy_gets_its_own_track_identity() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let first_path = root.join("first.flac");
        let copy_path = root.join("copy.flac");
        std::fs::write(&first_path, b"same audio").expect("first file");
        std::fs::write(&copy_path, b"same audio").expect("copy file");

        let mut catalog = Catalog::in_memory().expect("catalog");
        let first = catalog
            .reconcile(&scanned(&first_path, "First", 8))
            .expect("first track");
        let mut copy = scanned(&copy_path, "Copy", 8);
        copy.file.inode = Some(9);
        let second = catalog.reconcile(&copy).expect("copied track");

        assert_ne!(first.id, second.id);
        assert_eq!(catalog.available_tracks().expect("tracks").len(), 2);
    }

    #[test]
    fn a_missing_file_remains_as_a_playlist_tombstone() {
        let root = Path::new("/missing-library");
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(root);
        let track = catalog
            .reconcile(&scanned(&root.join("song.flac"), "Song", 10))
            .expect("track");
        catalog.finish_scan().expect("initial scan");
        let playlist = catalog.create_playlist("Archive").expect("playlist");
        catalog
            .add_to_playlist(playlist.id, track.id)
            .expect("playlist item");

        catalog.begin_scan(root);
        let missing = catalog.finish_scan().expect("missing scan");

        assert_eq!(missing, [track.id]);
        assert_eq!(
            catalog.available_tracks().expect("tracks"),
            [] as [wavora_domain::Track; 0]
        );
        let playlist_tracks = catalog
            .playlist_tracks(playlist.id)
            .expect("playlist tracks");
        assert_eq!(playlist_tracks.len(), 1);
        assert!(!playlist_tracks[0].available);
    }

    #[test]
    fn interrupted_scan_keeps_checkpointed_batches() {
        // A scan that never reaches finish_scan must still retain every
        // checkpointed batch: dropping the catalog mid-scan (crash/quit)
        // reopens with all reconciled rows present, so the next scan is a
        // cheap warm pass instead of a full cold re-fingerprint.
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let path = root.join("library.sqlite3");
        let expected;
        {
            let mut catalog = Catalog::open(&path).expect("open catalog");
            catalog.begin_scan(Path::new("/music"));
            let batch: Vec<_> = (0..4)
                .map(|index| {
                    scanned(
                        &PathBuf::from(format!("/music/{index}.flac")),
                        &format!("Track {index}"),
                        u8::try_from(index).expect("batch index fits u8"),
                    )
                })
                .collect();
            let results = catalog.reconcile_batch(&batch).expect("batch reconcile");
            expected = results.len();
            // Abort the session the way an interrupted process would: the
            // connection closes with a transaction open. The checkpoint
            // commit already persisted the batch, so the rows survive even
            // though this scan never finished.
            catalog.abort_scan();
        }
        {
            let catalog = Catalog::open(&path).expect("reopen catalog");
            let tracks = catalog.available_tracks().expect("load tracks");
            assert_eq!(tracks.len(), expected, "checkpointed batches must persist");
        }
    }

    #[test]
    fn reconcile_batch_applies_every_observation_and_reports_per_item_errors() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let path = root.join("library.sqlite3");
        let mut catalog = Catalog::open(&path).expect("open catalog");

        catalog.begin_scan(Path::new("/music"));
        let batch = vec![
            scanned(Path::new("/music/a.flac"), "A", 1),
            scanned(Path::new("/music/b.flac"), "B", 2),
            scanned(Path::new("/music/c.flac"), "C", 3),
        ];
        let results = catalog.reconcile_batch(&batch).expect("batch reconcile");
        assert_eq!(results.len(), 3);
        let tracks = results
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .expect("all tracks reconcile");
        catalog.finish_scan().expect("finish scan");

        let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
        assert!(titles.contains(&"A") && titles.contains(&"C"));
        for track in &tracks {
            assert!(track.available);
        }
        drop(catalog);
    }

    #[test]
    fn catalog_and_playlist_ids_survive_reopening_the_database() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let path = root.join("library.sqlite3");
        let (track_id, playlist_id) = {
            let mut catalog = Catalog::open(&path).expect("open catalog");
            let track = catalog
                .reconcile(&scanned(Path::new("/music/song.flac"), "Song", 11))
                .expect("track");
            let playlist = catalog.create_playlist("Persistent").expect("playlist");
            catalog
                .add_to_playlist(playlist.id, track.id)
                .expect("playlist item");
            (track.id, playlist.id)
        };

        let catalog = Catalog::open(&path).expect("reopen catalog");
        assert_eq!(
            catalog.track(track_id).expect("track").unwrap().id,
            track_id
        );
        assert_eq!(
            catalog.playlist_tracks(playlist_id).expect("playlist")[0].id,
            track_id
        );
        let cached = catalog
            .audio_evidence_cache()
            .expect("audio evidence cache");
        assert_eq!(cached.len(), 1);
        let entry = cached
            .get(Path::new("/music/song.flac"))
            .expect("cached entry");
        assert_eq!(entry.acoustic_fingerprint, Some(acoustic_fingerprint(11)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path)
                    .expect("database metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        drop(catalog);
    }

    #[test]
    fn v2_playlist_metadata_is_optional_atomic_and_scoped_to_a_live_id() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("catalog.sqlite");
        let mut catalog = Catalog::open(&path).unwrap();
        let id = catalog.create_playlist("Existing").unwrap().id;
        catalog
            .connection
            .execute_batch(
                "DROP TABLE playlist_descriptions;
                 ALTER TABLE tracks DROP COLUMN metadata_version;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        drop(catalog);

        let reader = CatalogReader::open(&path).unwrap();
        assert_eq!(reader.playlists().unwrap()[0].id, id);
        let summaries = reader.manual_playlists().unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].playlist.id, id);
        assert_eq!(summaries[0].description, "");
        assert_eq!(reader.manual_playlist(id).unwrap().description, "");
        assert!(reader.validate_playlist(id, "Existing", "", &[]).is_ok());
        assert!(matches!(
            reader.validate_playlist(id, "Existing", "note", &[]),
            Err(CatalogError::PlaylistConflict)
        ));
        let mut catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.playlist_snapshot(id).unwrap().description, "");
        let system = favorites_playlist_id(&catalog.connection).unwrap();
        assert!(matches!(
            catalog.set_playlist_description(system, "no"),
            Err(CatalogError::SystemPlaylist)
        ));
        catalog.set_playlist_description(id, "  Local  ").unwrap();
        assert_eq!(catalog.playlist_snapshot(id).unwrap().description, "Local");
        assert_eq!(reader.manual_playlist(id).unwrap().description, "Local");
        assert_eq!(reader.manual_playlists().unwrap()[0].description, "Local");
        assert!(
            reader
                .validate_playlist(id, "Existing", "  Local  ", &[])
                .is_ok()
        );
        assert!(matches!(
            reader.validate_playlist(id, "Existing", "", &[]),
            Err(CatalogError::PlaylistConflict)
        ));
        assert!(matches!(
            catalog.create_playlist_with_description(id, "Existing", "Other", &[]),
            Err(CatalogError::PlaylistConflict)
        ));
        let replayed = catalog
            .create_playlist_with_description(id, "Existing", "Local", &[])
            .unwrap();
        assert_eq!(replayed.id, id);
        catalog.delete_playlist(id).unwrap();
        catalog
            .create_playlist_with_tracks(id, "Reused", &[])
            .unwrap();
        assert_eq!(catalog.playlist_snapshot(id).unwrap().description, "");

        catalog
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER reject_description BEFORE INSERT ON playlist_descriptions
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
            )
            .unwrap();
        assert!(
            catalog
                .create_described_playlist("Partial", "text")
                .is_err()
        );
        assert_eq!(reader.playlists().unwrap().len(), 1);
    }

    #[test]
    fn migrates_v2_without_resetting_identity_history_or_audio_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.db");
        let mut old = Catalog::open(&db).unwrap();
        let path = dir.path().join("old.flac");
        let track = old.reconcile(&scanned(&path, "Old", 4)).unwrap();
        let playlist = old.create_playlist("Keep").unwrap();
        old.add_to_playlist(playlist.id, track.id).unwrap();
        old.set_favorite(track.id, true).unwrap();
        old.record_played(track.id).unwrap();
        old.connection
            .execute_batch(
                "ALTER TABLE tracks DROP COLUMN metadata_version;
                                      PRAGMA user_version = 2;",
            )
            .unwrap();
        drop(old);
        let read = CatalogReader::open(&db).unwrap();
        assert_eq!(
            read.audio_evidence_cache().unwrap()[&path].metadata_version,
            1
        );
        assert_eq!(
            read.connection
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
        drop(read);
        for _ in 0..2 {
            let upgraded = Catalog::open(&db).unwrap();
            assert!(upgraded.track(track.id).unwrap().unwrap().favorite);
            assert_eq!(
                upgraded.playlist_tracks(playlist.id).unwrap()[0].id,
                track.id
            );
            assert_eq!(upgraded.recent_tracks(1).unwrap()[0].id, track.id);
            let evidence = upgraded.audio_evidence_cache().unwrap();
            assert_eq!(evidence[&path].metadata_version, 1);
            assert_eq!(evidence[&path].audio_signature, [4; 32]);
            assert_eq!(
                evidence[&path].acoustic_fingerprint,
                Some(acoustic_fingerprint(4))
            );
            assert!(upgraded.reader().is_ok());
        }
    }

    #[test]
    fn migrates_v3_drops_legacy_artwork_tables_and_reclaims_space() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("catalog.db");
        let mut old = Catalog::open(&db).unwrap();
        let path = dir.path().join("song.flac");
        let track = old.reconcile(&scanned(&path, "Song", 7)).unwrap();
        let playlist = old.create_playlist("Keep").unwrap();
        old.add_to_playlist(playlist.id, track.id).unwrap();
        old.set_favorite(track.id, true).unwrap();
        old.record_played(track.id).unwrap();
        let payload = vec![0xAB_u8; 512 * 1024];
        old.connection
            .execute_batch(
                "CREATE TABLE artwork (hash BLOB PRIMARY KEY NOT NULL);
                 CREATE TABLE artwork_variant (
                     hash BLOB NOT NULL,
                     edge_px INTEGER NOT NULL,
                     mime_type TEXT NOT NULL,
                     bytes BLOB NOT NULL
                 );
                 CREATE TABLE artworks (hash BLOB PRIMARY KEY NOT NULL, data BLOB NOT NULL);
                 CREATE TABLE track_artworks (track_id TEXT PRIMARY KEY NOT NULL, hash BLOB NOT NULL);
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        old.connection
            .execute(
                "INSERT INTO artwork_variant VALUES (x'01', 256, 'image/jpeg', ?1)",
                params![payload],
            )
            .unwrap();
        old.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        drop(old);
        let size_before = std::fs::metadata(&db).unwrap().len();
        assert!(size_before > 400_000);

        let reader = CatalogReader::open(&db).unwrap();
        assert_eq!(reader.available_tracks().unwrap().len(), 1);
        drop(reader);

        let upgraded = Catalog::open(&db).unwrap();
        let version: i64 = upgraded
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let remaining_legacy: i64 = upgraded
            .connection
            .query_row(
                "SELECT count(*) FROM sqlite_master
                 WHERE type = 'table'
                   AND name IN ('artwork_variant', 'artwork', 'track_artworks', 'artworks')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remaining_legacy, 0);
        assert!(upgraded.track(track.id).unwrap().unwrap().favorite);
        assert_eq!(
            upgraded.playlist_tracks(playlist.id).unwrap()[0].id,
            track.id
        );
        assert_eq!(upgraded.recent_tracks(1).unwrap()[0].id, track.id);
        drop(upgraded);
        let size_after = std::fs::metadata(&db).unwrap().len();
        assert!(
            size_after < size_before / 2,
            "VACUUM should reclaim retired artwork BLOBs ({size_before} -> {size_after})"
        );
    }

    #[test]
    fn invalidate_metadata_index_marks_only_available_tracks_and_preserves_user_data() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::open(dir.path().join("catalog.db")).unwrap();
        let live_path = dir.path().join("live.flac");
        let gone_path = dir.path().join("gone.flac");
        let live = catalog.reconcile(&scanned(&live_path, "Live", 1)).unwrap();
        let gone = catalog.reconcile(&scanned(&gone_path, "Gone", 2)).unwrap();
        catalog.set_favorite(live.id, true).unwrap();
        let playlist = catalog.create_playlist("Mix").unwrap();
        catalog.add_to_playlist(playlist.id, live.id).unwrap();
        catalog.record_played(live.id).unwrap();
        catalog.set_available(gone.id, false).unwrap();

        let invalidated = catalog.invalidate_metadata_index().unwrap();
        assert_eq!(invalidated, 1);

        let evidence = catalog.audio_evidence_cache().unwrap();
        assert_eq!(evidence[&live_path].metadata_version, 0);
        assert!(evidence[&live_path].needs_index_refresh());
        assert_eq!(evidence[&live_path].audio_signature, [1; 32]);
        assert_eq!(
            evidence[&live_path].acoustic_fingerprint,
            Some(acoustic_fingerprint(1))
        );
        let gone_version: u32 = catalog
            .connection
            .query_row(
                "SELECT metadata_version FROM tracks WHERE id = ?1",
                params![gone.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(gone_version, wavora_media::METADATA_INDEX_VERSION);
        assert!(catalog.track(live.id).unwrap().unwrap().favorite);
        assert_eq!(catalog.playlist_tracks(playlist.id).unwrap()[0].id, live.id);
        assert_eq!(catalog.recent_tracks(1).unwrap()[0].id, live.id);
    }

    #[test]
    fn initializes_clean_canonical_schema() {
        let mut connection = Connection::open_in_memory().expect("connection");
        migrate(&mut connection).expect("migration");

        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("schema version");
        assert_eq!(version, SCHEMA_VERSION);
        let mut statement = connection
            .prepare("PRAGMA table_info(tracks)")
            .expect("table info");
        let columns = statement
            .query_map([], |row| row.get::<_, String>(1))
            .expect("columns")
            .collect::<Result<Vec<_>, _>>()
            .expect("column names");
        assert!(columns.iter().any(|c| c == "scan_epoch"));
        assert!(columns.iter().any(|c| c == "artwork_hash"));
        assert!(columns.iter().any(|c| c == "acoustic_fingerprint"));
        assert!(columns.iter().any(|c| c == "audio_signature"));
        assert!(columns.iter().any(|c| c == "available"));
    }

    #[test]
    fn rejects_unknown_schema_without_destroying_user_data() {
        let mut connection = Connection::open_in_memory().expect("connection");
        connection
            .execute_batch(
                "CREATE TABLE tracks (id TEXT PRIMARY KEY NOT NULL);
                 CREATE TABLE artworks (hash BLOB PRIMARY KEY NOT NULL, data BLOB NOT NULL);
                 PRAGMA user_version = 99;",
            )
            .expect("outdated schema");

        assert!(matches!(
            migrate(&mut connection),
            Err(CatalogError::UnsupportedSchema(99))
        ));
        connection
            .prepare("SELECT hash FROM artworks")
            .expect("original table");

        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("schema version");
        assert_eq!(version, 99);
    }

    fn seed_history_at(catalog: &Catalog, track_id: TrackId, age_ms: i64) {
        let last_played_at_ms = unix_time_ms().saturating_sub(age_ms);
        catalog
            .connection
            .execute(
                "INSERT INTO playback_history (track_id, last_played_at_ms, play_count)
                 VALUES (?1, ?2, 1)
                 ON CONFLICT(track_id) DO UPDATE SET last_played_at_ms = excluded.last_played_at_ms",
                params![track_id.to_string(), last_played_at_ms],
            )
            .expect("seed history");
    }

    #[test]
    fn recent_tracks_orders_by_last_play_and_honors_limit() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let oldest = catalog
            .reconcile(&scanned(Path::new("/music/oldest.flac"), "Oldest", 31))
            .expect("oldest track");
        let middle = catalog
            .reconcile(&scanned(Path::new("/music/middle.flac"), "Middle", 32))
            .expect("middle track");
        let newest = catalog
            .reconcile(&scanned(Path::new("/music/newest.flac"), "Newest", 33))
            .expect("newest track");
        seed_history_at(&catalog, oldest.id, 2_000);
        seed_history_at(&catalog, middle.id, 1_000);
        seed_history_at(&catalog, newest.id, 0);

        let recent = catalog.recent_tracks(100).expect("recent tracks");
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].id, newest.id);
        assert_eq!(recent[1].id, middle.id);
        assert_eq!(recent[2].id, oldest.id);

        let limited = catalog.recent_tracks(2).expect("limited recent tracks");
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].id, newest.id);
        assert_eq!(limited[1].id, middle.id);
    }

    #[test]
    fn recent_tracks_skips_unavailable_tracks_and_replays_bubble_up() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(Path::new("/music"));
        let kept = catalog
            .reconcile(&scanned(Path::new("/music/kept.flac"), "Kept", 41))
            .expect("kept track");
        let fresh = catalog
            .reconcile(&scanned(Path::new("/music/fresh.flac"), "Fresh", 43))
            .expect("fresh track");
        let dropped = catalog
            .reconcile(&scanned(Path::new("/music/dropped.flac"), "Dropped", 42))
            .expect("dropped track");
        catalog.finish_scan().expect("finish initial scan");
        seed_history_at(&catalog, kept.id, 1_000);
        seed_history_at(&catalog, fresh.id, 500);
        seed_history_at(&catalog, dropped.id, 0);

        catalog.begin_scan(Path::new("/music"));
        catalog
            .reconcile(&scanned(Path::new("/music/kept.flac"), "Kept", 41))
            .expect("kept rescan");
        catalog
            .reconcile(&scanned(Path::new("/music/fresh.flac"), "Fresh", 43))
            .expect("fresh rescan");
        catalog.finish_scan().expect("finish rescan");

        let recent = catalog.recent_tracks(100).expect("recent tracks");
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, fresh.id);
        assert_eq!(recent[1].id, kept.id);

        std::thread::sleep(std::time::Duration::from_millis(2));
        catalog.record_played(kept.id).expect("replay");
        let recent = catalog
            .recent_tracks(100)
            .expect("recent tracks after replay");
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, kept.id);
        assert_eq!(recent[1].id, fresh.id);
    }

    #[test]
    fn most_played_tracks_orders_by_play_count_and_recency() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(Path::new("/music"));
        let once = catalog
            .reconcile(&scanned(Path::new("/music/once.flac"), "Once", 61))
            .expect("once");
        let thrice = catalog
            .reconcile(&scanned(Path::new("/music/thrice.flac"), "Thrice", 62))
            .expect("thrice");
        let twice_newer = catalog
            .reconcile(&scanned(Path::new("/music/twice-new.flac"), "TwiceNew", 63))
            .expect("twice_newer");
        let twice_older = catalog
            .reconcile(&scanned(Path::new("/music/twice-old.flac"), "TwiceOld", 64))
            .expect("twice_older");
        catalog.finish_scan().expect("finish scan");

        catalog.record_played(once.id).expect("once");
        catalog.record_played(twice_older.id).expect("old 1");
        catalog.record_played(twice_older.id).expect("old 2");
        std::thread::sleep(std::time::Duration::from_millis(2));
        catalog.record_played(twice_newer.id).expect("new 1");
        catalog.record_played(twice_newer.id).expect("new 2");
        catalog.record_played(thrice.id).expect("thrice 1");
        catalog.record_played(thrice.id).expect("thrice 2");
        catalog.record_played(thrice.id).expect("thrice 3");

        let top = catalog.most_played_tracks(10, 2).expect("most played");
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].track.id, thrice.id);
        assert_eq!(top[0].play_count, 3);
        assert_eq!(top[1].track.id, twice_newer.id);
        assert_eq!(top[1].play_count, 2);
        assert_eq!(top[2].track.id, twice_older.id);
        assert_eq!(top[2].play_count, 2);
        // Single-play track is excluded when min_plays == 2.
        assert!(!top.iter().any(|entry| entry.track.id == once.id));

        assert!(catalog.local_day_seed() > 20_000_000);
        assert_eq!(catalog.daily_mix_salt(20_261_216).expect("default salt"), 0);
        catalog
            .set_daily_mix_salt(20_261_216, 3)
            .expect("persist salt");
        assert_eq!(
            catalog.daily_mix_salt(20_261_216).expect("same day salt"),
            3
        );
        assert_eq!(
            catalog
                .daily_mix_salt(20_261_217)
                .expect("next day resets salt"),
            0
        );
    }

    #[test]
    fn mark_seen_uri_keeps_unchanged_tracks_available_across_a_scan() {
        let root = Path::new("/music");
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(root);
        let kept = catalog
            .reconcile(&scanned(&root.join("kept.flac"), "Kept", 51))
            .expect("kept track");
        let dropped = catalog
            .reconcile(&scanned(&root.join("dropped.flac"), "Dropped", 52))
            .expect("dropped track");
        catalog.finish_scan().expect("finish initial scan");

        catalog.begin_scan(root);
        assert_eq!(
            catalog.mark_seen_uri(&kept.uri).expect("mark kept seen"),
            Some(kept.id)
        );
        assert_eq!(
            catalog
                .mark_seen_uri("file:///music/unknown.flac")
                .expect("unknown uri"),
            None
        );
        let missing = catalog.finish_scan().expect("finish rescan");

        assert_eq!(missing, [dropped.id]);
        assert!(
            catalog
                .track(kept.id)
                .expect("kept track")
                .is_some_and(|track| track.available)
        );
    }

    #[test]
    fn mark_seen_uri_restores_availability() {
        let root = Path::new("/music");
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(root);
        let track = catalog
            .reconcile(&scanned(&root.join("song.flac"), "Song", 53))
            .expect("track");
        catalog.finish_scan().expect("finish initial scan");
        catalog.begin_scan(root);
        let missing = catalog.finish_scan().expect("finish empty scan");
        assert_eq!(missing, [track.id]);
        assert!(
            catalog
                .track(track.id)
                .expect("tombstone")
                .is_some_and(|track| !track.available)
        );

        catalog.begin_scan(root);
        assert_eq!(
            catalog.mark_seen_uri(&track.uri).expect("mark seen"),
            Some(track.id)
        );
        catalog.finish_scan().expect("finish rescan");

        assert!(
            catalog
                .track(track.id)
                .expect("restored track")
                .is_some_and(|track| track.available)
        );
    }

    #[test]
    fn abort_scan_cancels_session_without_tombstoning_unseen_tracks() {
        let root = Path::new("/music");
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(root);
        let existing = catalog
            .reconcile(&scanned(&root.join("existing.flac"), "Existing", 60))
            .expect("existing track");
        catalog.finish_scan().expect("finish initial scan");

        catalog.begin_scan(root);
        let discovered = catalog
            .reconcile(&scanned(&root.join("discovered.flac"), "Discovered", 61))
            .expect("discovered track");
        catalog.abort_scan();

        // An aborted walk must never tombstone unseen rows.
        assert!(matches!(
            catalog.finish_scan(),
            Err(CatalogError::NoActiveScan)
        ));
        assert!(
            catalog
                .track(existing.id)
                .expect("existing")
                .is_some_and(|track| track.available)
        );
        // Already-committed observations remain durable so the next scan starts warm.
        assert!(
            catalog
                .track(discovered.id)
                .expect("discovered")
                .is_some_and(|track| track.available)
        );

        // The catalog stays usable and a fresh scan session works normally.
        catalog.begin_scan(root);
        catalog.mark_seen_uri(&existing.uri).expect("mark existing");
        catalog
            .mark_seen_uri(&discovered.uri)
            .expect("mark discovered");
        assert_eq!(
            catalog.finish_scan().expect("finish scan after abort"),
            [] as [TrackId; 0]
        );
    }

    #[test]
    fn catalog_writes_succeed_during_active_scan() {
        let root = Path::new("/music");
        let mut catalog = Catalog::in_memory().expect("catalog");
        catalog.begin_scan(root);
        let track = catalog
            .reconcile(&scanned(&root.join("song.flac"), "Song", 63))
            .expect("track");
        catalog.set_favorite(track.id, true).expect("favorite");
        catalog.record_played(track.id).expect("record play");
        catalog.finish_scan().expect("finish scan");

        let loaded = catalog.track(track.id).expect("track").expect("loaded");
        assert!(loaded.favorite);
        assert!(loaded.available);
        assert_eq!(catalog.recent_tracks(10).expect("recent").len(), 1);
    }

    #[test]
    fn set_available_and_lookup_by_uri_isolate_tombstones_from_cache() {
        let mut catalog = Catalog::in_memory().expect("catalog");
        let track = catalog
            .reconcile(&scanned(Path::new("/music/song.flac"), "Song", 64))
            .expect("track");
        assert_eq!(
            catalog.track_id_for_uri(&track.uri).expect("lookup"),
            Some(track.id)
        );
        let cache = catalog.audio_evidence_cache().expect("cache");
        assert_eq!(cache.len(), 1);

        catalog
            .set_available(track.id, false)
            .expect("set unavailable");
        assert_eq!(
            catalog.available_tracks().expect("available"),
            [] as [wavora_domain::Track; 0]
        );
        let cache_after = catalog.audio_evidence_cache().expect("cache after");
        assert!(
            cache_after.is_empty(),
            "tombstones must not be preloaded into cache"
        );
    }

    #[test]
    fn catalog_reader_reads_concurrently_under_wal_without_blocking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("catalog.db");

        let mut catalog = Catalog::open(&db_path).expect("catalog open");
        let track_a = catalog
            .reconcile(&scanned(Path::new("/music/song_a.flac"), "Song A", 10))
            .expect("track a");

        let reader = catalog.reader().expect("reader");
        let initial_tracks = reader.available_tracks().expect("available tracks");
        assert_eq!(initial_tracks.len(), 1);
        assert_eq!(initial_tracks[0].id, track_a.id);

        // During an active scan, committed batches become immediately visible
        // to concurrent WAL readers without blocking.
        catalog.begin_scan(Path::new("/music"));
        catalog.mark_seen_uri(&track_a.uri).expect("mark seen");
        let _track_b = catalog
            .reconcile(&scanned(Path::new("/music/song_b.flac"), "Song B", 20))
            .expect("track b");
        let mid_scan_read = reader.available_tracks().expect("mid-scan read");
        assert_eq!(mid_scan_read.len(), 2);

        // Even while a short-lived `BEGIN IMMEDIATE` write transaction is
        // actively open on the writer connection, the WAL reader reads the
        // pre-transaction snapshot without blocking.
        let tx = catalog.write_tx().expect("open write tx");
        tx.execute(
            "UPDATE tracks SET title = 'Uncommitted' WHERE id = ?1",
            params![track_a.id.to_string()],
        )
        .expect("uncommitted update");
        let snapshot_read = reader
            .track(track_a.id)
            .expect("snapshot read during active write tx")
            .expect("track a exists");
        assert_eq!(snapshot_read.title, "Song A");
        tx.rollback().expect("rollback test tx");

        catalog.finish_scan().expect("finish scan");
        let updated_read = reader.available_tracks().expect("updated read");
        assert_eq!(updated_read.len(), 2);
    }

    #[test]
    fn concurrent_connection_records_playback_history_during_active_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("library.sqlite3");
        let root = Path::new("/music");

        let mut scanner_catalog = Catalog::open(&db_path).expect("open scanner catalog");
        let mut history_catalog = Catalog::open(&db_path).expect("open history catalog");

        scanner_catalog.begin_scan(root);
        let track_a = scanner_catalog
            .reconcile(&scanned(&root.join("a.flac"), "Track A", 11))
            .expect("reconcile track a");
        scanner_catalog.finish_scan().expect("finish initial scan");

        // Start a second scan and leave it active while `history_catalog`
        // writes playback history (the exact concurrency pattern between UI
        // scanning and `PlaybackIo`'s `wavora-history` worker).
        scanner_catalog.begin_scan(root);
        scanner_catalog
            .mark_seen_uris(std::slice::from_ref(&track_a.uri))
            .expect("mark track a seen");
        let batch_results = scanner_catalog
            .reconcile_batch(&[scanned(&root.join("b.flac"), "Track B", 12)])
            .expect("reconcile batch");
        let track_b = batch_results
            .into_iter()
            .next()
            .expect("one item")
            .expect("track b reconciled");

        let started = std::time::Instant::now();
        history_catalog
            .record_played(track_a.id)
            .expect("record existing track during active scan");
        history_catalog
            .record_played(track_b.id)
            .expect("record newly reconciled track during active scan");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "history writes must not stall waiting on an active scan"
        );

        let recent = history_catalog
            .recent_tracks(10)
            .expect("load recent tracks");
        assert_eq!(recent.len(), 2);
        assert!(recent.iter().any(|t| t.id == track_a.id));
        assert!(recent.iter().any(|t| t.id == track_b.id));

        let missing = scanner_catalog.finish_scan().expect("finish active scan");
        assert_eq!(missing, [] as [TrackId; 0]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&db_path)
                .expect("db metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "catalog file must keep private 0600 mode");
        }
    }

    #[test]
    fn concurrent_open_initializes_fresh_catalog_without_races() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("library.sqlite3");
        let threads = 6usize;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));

        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(threads);
            for _ in 0..threads {
                let path = db_path.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                handles.push(scope.spawn(move || {
                    barrier.wait();
                    let catalog = Catalog::open(&path).expect("concurrent Catalog::open");
                    let mode: String = catalog
                        .connection
                        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                        .expect("query journal mode");
                    assert!(mode.eq_ignore_ascii_case("wal"));
                    let fav_count: i64 = catalog
                        .connection
                        .query_row(
                            "SELECT COUNT(*) FROM playlists WHERE system_kind = ?1",
                            params![FAVORITES_KIND],
                            |r| r.get(0),
                        )
                        .expect("count favorites");
                    assert_eq!(fav_count, 1);
                }));
            }
            for handle in handles {
                handle.join().expect("opener thread must not panic");
            }
        });
    }

    #[test]
    fn reconcile_batch_chunks_large_bursts_durably() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("library.sqlite3");
        let root = Path::new("/music");

        let mut scanner_catalog = Catalog::open(&db_path).expect("open scanner catalog");
        let mut history_catalog = Catalog::open(&db_path).expect("open history catalog");

        let total = RECONCILE_BATCH_CHUNK + 15;
        let batch: Vec<_> = (0..total)
            .map(|i| {
                let mut item = scanned(
                    &root.join(format!("track-{i:03}.flac")),
                    &format!("Track {i}"),
                    u8::try_from(i % 251).expect("fits u8"),
                );
                item.audio_signature[1] = u8::try_from(i / 251).expect("fits u8");
                item.file.inode = Some(1_000 + i as u64);
                item
            })
            .collect();

        scanner_catalog.begin_scan(root);
        let outcomes = scanner_catalog
            .reconcile_batch(&batch)
            .expect("chunked reconcile_batch");
        assert_eq!(outcomes.len(), total);
        let tracks: Vec<_> = outcomes
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .expect("all items reconciled");
        assert_eq!(tracks.len(), total);

        // Concurrent writer immediately sees the last chunk's row and can record a play.
        history_catalog
            .record_played(tracks[total - 1].id)
            .expect("record play for track from final chunk");
        assert_eq!(
            scanner_catalog.finish_scan().expect("finish scan"),
            [] as [TrackId; 0]
        );
    }

    #[test]
    fn reconcile_persists_artwork_hash_across_queries_and_active_set() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let db_path = root.join("catalog.db");

        let mut catalog = Catalog::open(&db_path).expect("open catalog");
        let mut item = scanned(Path::new("/music/cover_song.flac"), "Cover Song", 42);
        let payload = vec![0xFF_u8, 0xD8, 0xFF, 0xD9];
        let hash = wavora_media::artwork_hash(&payload);
        item.track.artwork_hash = Some(hash);

        let stored = catalog.reconcile(&item).expect("reconcile");
        assert_eq!(stored.artwork_hash, Some(hash));

        let listed = catalog.available_tracks().expect("available tracks");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].artwork_hash, Some(hash));

        let active = catalog.active_artwork_hashes().expect("active hashes");
        assert_eq!(active, HashSet::from([hash]));

        let reader = catalog.reader().expect("reader");
        let queried = reader
            .artwork_hash_by_uri(&stored.uri)
            .expect("query artwork hash");
        assert_eq!(queried, Some(hash));

        drop(reader);
        drop(catalog);
    }

    #[test]
    fn batch_presence_and_unavailability_update_catalog_atomically() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path();
        let db_path = root.join("catalog.db");

        let mut catalog = Catalog::open(&db_path).expect("open catalog");
        let a = catalog
            .reconcile(&scanned(Path::new("/music/a.flac"), "A", 1))
            .expect("a");
        let b = catalog
            .reconcile(&scanned(Path::new("/music/b.flac"), "B", 2))
            .expect("b");

        let ids = catalog
            .track_ids_for_uris(&[
                a.uri.clone(),
                "file:///music/missing.flac".to_owned(),
                b.uri.clone(),
            ])
            .expect("lookup");
        assert_eq!(ids, vec![Some(a.id), None, Some(b.id)]);

        let changed = catalog.set_unavailable(&[a.id, b.id]).expect("unavailable");
        assert_eq!(changed, 2);
        assert_eq!(
            catalog.available_tracks().expect("available"),
            [] as [Track; 0]
        );

        catalog
            .mark_seen_uris(&[a.uri])
            .expect("mark seen restores availability");
        let restored = catalog.available_tracks().expect("restored");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, a.id);

        drop(catalog);
    }
}
