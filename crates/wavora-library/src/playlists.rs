//! Manual playlist operations shared by graphical and headless clients.
use super::{
    Catalog, CatalogError, CatalogReader, Playlist, PlaylistEntry, PlaylistId, Track, TrackId,
    ensure_manual_playlist, query_playlist_entries, query_playlist_tracks, unix_time_ms,
};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn ensure_available(db: &Connection, ids: &[TrackId]) -> Result<(), CatalogError> {
    let mut query = db.prepare("SELECT available FROM tracks WHERE id=?1")?;
    for &id in ids {
        if query
            .query_row([id.to_string()], |row| row.get::<_, bool>(0))
            .optional()?
            != Some(true)
        {
            return Err(CatalogError::UnavailableTrack(id));
        }
    }
    Ok(())
}

fn has_descriptions_table(db: &Connection) -> Result<bool, CatalogError> {
    Ok(db
        .prepare(
            "SELECT 1 FROM sqlite_master
             WHERE type = 'table' AND name = 'playlist_descriptions'
             LIMIT 1",
        )?
        .exists([])?)
}

fn query_playlist_description(db: &Connection, id: PlaylistId) -> Result<String, CatalogError> {
    if !has_descriptions_table(db)? {
        return Ok(String::new());
    }
    Ok(db
        .query_row(
            "SELECT description FROM playlist_descriptions WHERE playlist_id=?1",
            [id.to_string()],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

// A caller-supplied UUID identifies one desired playlist. Never silently
// overwrite edits made since the original request.
fn validate(
    db: &Connection,
    id: PlaylistId,
    name: &str,
    description: &str,
    tracks: &[TrackId],
) -> Result<Option<Playlist>, CatalogError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CatalogError::EmptyPlaylistName);
    }
    let description = description.trim();
    let existing = db
        .query_row(
            "SELECT id,name,system_kind,created_at_ms,updated_at_ms FROM playlists WHERE id=?1",
            [id.to_string()],
            super::playlist_from_row,
        )
        .optional()?;
    if let Some(p) = &existing {
        if p.system_kind.is_some() {
            return Err(CatalogError::SystemPlaylist);
        }
        if p.name != name
            || query_playlist_description(db, id)? != description
            || query_playlist_entries(db, id)?
                .iter()
                .map(|e| e.track_id)
                .ne(tracks.iter().copied())
        {
            return Err(CatalogError::PlaylistConflict);
        }
    } else {
        ensure_available(db, tracks)?;
    }
    Ok(existing)
}

/// Read-only summary of a manual playlist and its optional description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualPlaylistSummary {
    pub playlist: Playlist,
    pub description: String,
}

/// Read-only snapshot of a manual playlist, its optional description, and ordered rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualPlaylist {
    pub playlist: Playlist,
    pub description: String,
    pub entries: Vec<PlaylistEntry>,
    pub tracks: Vec<Track>,
}

/// Local metadata and matching ordered rows from one catalog read.
pub struct PlaylistSnapshot {
    pub description: String,
    pub entries: Vec<PlaylistEntry>,
    pub tracks: Vec<Track>,
}

fn query_rows(
    db: &Connection,
    id: PlaylistId,
) -> Result<(Vec<PlaylistEntry>, Vec<Track>), CatalogError> {
    Ok((
        query_playlist_entries(db, id)?,
        query_playlist_tracks(db, id)?,
    ))
}

impl Catalog {
    /// Creates an ordered manual playlist, preserving intentional repetitions.
    /// Replaying the same ID and contents returns the original playlist.
    ///
    /// # Errors
    /// Rejects conflicts, blank names, missing tracks and database errors.
    pub fn create_playlist_with_tracks(
        &mut self,
        id: PlaylistId,
        name: &str,
        tracks: &[TrackId],
    ) -> Result<Playlist, CatalogError> {
        self.insert_playlist(id, name, "", tracks)
    }

    /// Creates an ordered manual playlist with an explicit ID and optional description.
    /// Replaying the same ID, trimmed name, trimmed description, and track order
    /// returns the original playlist without rewriting rows.
    ///
    /// # Errors
    /// Rejects conflicts, blank names, missing tracks and database errors.
    pub fn create_playlist_with_description(
        &mut self,
        id: PlaylistId,
        name: &str,
        description: &str,
        tracks: &[TrackId],
    ) -> Result<Playlist, CatalogError> {
        self.insert_playlist(id, name, description, tracks)
    }

    /// Creates an empty manual playlist and its description atomically.
    ///
    /// # Errors
    /// Rejects blank names and returns database errors.
    pub fn create_described_playlist(
        &mut self,
        name: &str,
        description: &str,
    ) -> Result<Playlist, CatalogError> {
        self.create_described_playlist_with_tracks(name, description, &[])
    }

    /// Creates a manual playlist, description and initial entries in one transaction.
    ///
    /// # Errors
    /// Rejects blank names, unavailable tracks and database failures.
    pub fn create_described_playlist_with_tracks(
        &mut self,
        name: &str,
        description: &str,
        tracks: &[TrackId],
    ) -> Result<Playlist, CatalogError> {
        self.insert_playlist(PlaylistId::new(), name, description, tracks)
    }

    fn insert_playlist(
        &mut self,
        id: PlaylistId,
        name: &str,
        description: &str,
        tracks: &[TrackId],
    ) -> Result<Playlist, CatalogError> {
        let name = name.trim();
        let description = description.trim();
        let tx = self.write_tx()?;
        if let Some(existing) = validate(&tx, id, name, description, tracks)? {
            return Ok(existing);
        }
        let now = unix_time_ms();
        let key = id.to_string();
        tx.execute(
            "INSERT INTO playlists(id,name,created_at_ms,updated_at_ms) VALUES(?1,?2,?3,?3)",
            params![key, name, now],
        )?;
        if !description.is_empty() {
            tx.execute(
                "INSERT INTO playlist_descriptions(playlist_id, description) VALUES(?1,?2)",
                params![key, description],
            )?;
        }
        {
            let mut insert = tx.prepare(
                "INSERT INTO playlist_items(playlist_id,track_id,position,added_at_ms)
                 VALUES(?1,?2,?3,?4)",
            )?;
            for (position, track) in (0_i64..).zip(tracks) {
                insert.execute(params![key, track.to_string(), position, now])?;
            }
        }
        tx.commit()?;
        Ok(Playlist {
            id,
            name: name.to_owned(),
            system_kind: None,
            created_at_ms: now,
            updated_at_ms: now,
        })
    }

    /// Sets the description or clears it when blank.
    ///
    /// # Errors
    /// Rejects missing and system playlists and returns database errors.
    pub fn set_playlist_description(
        &mut self,
        id: PlaylistId,
        description: &str,
    ) -> Result<(), CatalogError> {
        let tx = self.write_tx()?;
        ensure_manual_playlist(&tx, id)?;
        let key = id.to_string();
        let description = description.trim();
        if description.is_empty() {
            tx.execute(
                "DELETE FROM playlist_descriptions WHERE playlist_id=?1",
                [&key],
            )?;
        } else {
            tx.execute(
                "INSERT INTO playlist_descriptions(playlist_id, description) VALUES(?1,?2)
                ON CONFLICT(playlist_id) DO UPDATE SET description=excluded.description",
                params![key, description],
            )?;
        }
        tx.execute(
            "UPDATE playlists SET updated_at_ms=?2 WHERE id=?1",
            params![key, unix_time_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Appends once, returning None for an existing member.
    ///
    /// # Errors
    /// Rejects system playlists, missing records and database errors.
    pub fn add_unique(
        &mut self,
        id: PlaylistId,
        track: TrackId,
    ) -> Result<Option<PlaylistEntry>, CatalogError> {
        self.append_track(id, track, true)
    }

    /// Reads only the distinct playable URIs needed for a collection preview.
    ///
    /// # Errors
    /// Returns query errors.
    pub fn playlist_cover_candidates(
        &self,
        id: PlaylistId,
        limit: u32,
    ) -> Result<Vec<String>, CatalogError> {
        let mut query = self.connection.prepare(
            "SELECT DISTINCT t.uri FROM playlist_items i JOIN tracks t ON i.track_id=t.id
             WHERE i.playlist_id=?1 AND t.available=1 ORDER BY i.position,i.id LIMIT ?2",
        )?;
        let rows = query.query_map(params![id.to_string(), limit], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Detects commits made by other connections. Compare on the same connection only.
    ///
    /// # Errors
    /// Returns database errors.
    pub fn data_version(&self) -> Result<i64, CatalogError> {
        Ok(self
            .connection
            .query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// Reads both ordered views in one snapshot, including during scans.
    ///
    /// # Errors
    /// Returns database errors or a missing playlist.
    pub fn playlist_detail(
        &mut self,
        id: PlaylistId,
    ) -> Result<(Vec<PlaylistEntry>, Vec<Track>), CatalogError> {
        let tx = self.connection.savepoint()?;
        let result = query_rows(&tx, id)?;
        tx.commit()?;
        Ok(result)
    }

    /// Loads the open playlist without mixing edits from concurrent writers.
    ///
    /// # Errors
    /// Returns database errors or a missing playlist.
    pub fn playlist_snapshot(&mut self, id: PlaylistId) -> Result<PlaylistSnapshot, CatalogError> {
        let tx = self.connection.savepoint()?;
        let (entries, tracks) = query_rows(&tx, id)?;
        let description = query_playlist_description(&tx, id)?;
        tx.commit()?;
        Ok(PlaylistSnapshot {
            description,
            entries,
            tracks,
        })
    }

    /// Validates ownership and a zero-based target before editing one occurrence.
    ///
    /// # Errors
    /// Rejects system playlists, stale entry IDs and invalid positions.
    pub fn edit_manual_entry(
        &mut self,
        id: PlaylistId,
        entry: i64,
        destination: Option<usize>,
    ) -> Result<(), CatalogError> {
        self.edit_entry(Some(id), entry, destination)
    }

    // The manual API requires ownership and a strict index. Internal callers
    // also edit Favorites and historically clamp moves to the last position.
    pub(super) fn edit_entry(
        &mut self,
        owner: Option<PlaylistId>,
        entry: i64,
        destination: Option<usize>,
    ) -> Result<(), CatalogError> {
        let tx = self.write_tx()?;
        edit_entry_in_tx(&tx, owner, entry, destination)?;
        tx.commit()?;
        Ok(())
    }
}

pub(super) fn edit_entry_in_tx(
    tx: &Connection,
    owner: Option<PlaylistId>,
    entry: i64,
    destination: Option<usize>,
) -> Result<(), CatalogError> {
    let playlist = tx
        .query_row(
            "SELECT playlist_id FROM playlist_items WHERE id=?1",
            [entry],
            |row| super::parse_playlist_id(row, 0),
        )
        .optional()?;
    if let Some(id) = owner {
        ensure_manual_playlist(tx, id)?;
        if playlist != Some(id) {
            return Err(CatalogError::InvalidEntry);
        }
    }
    let Some(id) = playlist else {
        return if destination.is_none() {
            Ok(())
        } else {
            Err(CatalogError::PlaylistNotFound)
        };
    };
    let key = id.to_string();
    if let Some(target) = destination {
        let old: i64 = tx.query_row(
            "SELECT position FROM playlist_items WHERE id=?1",
            [entry],
            |row| row.get(0),
        )?;
        let last: i64 = tx.query_row(
            "SELECT MAX(position) FROM playlist_items WHERE playlist_id=?1",
            [&key],
            |row| row.get(0),
        )?;
        let target = i64::try_from(target).map_err(|_| CatalogError::InvalidEntry)?;
        if owner.is_some() && target > last {
            return Err(CatalogError::InvalidEntry);
        }
        let target = target.min(last);
        if old == target {
            return Ok(());
        }
        tx.execute(
            "UPDATE playlist_items SET position=CASE WHEN id=?1 THEN ?2 ELSE position+?3 END
            WHERE playlist_id=?4 AND position BETWEEN ?5 AND ?6",
            params![
                entry,
                target,
                (old - target).signum(),
                key,
                old.min(target),
                old.max(target)
            ],
        )?;
    } else {
        tx.execute("DELETE FROM playlist_items WHERE id=?1", [entry])?;
        super::normalize_positions(tx, &key)?;
    }
    tx.execute(
        "UPDATE playlists SET updated_at_ms=?2 WHERE id=?1",
        params![key, unix_time_ms()],
    )?;
    Ok(())
}

impl CatalogReader {
    /// Lists manual playlists together with their optional descriptions in one snapshot.
    ///
    /// # Errors
    /// Returns database errors.
    pub fn manual_playlists(&self) -> Result<Vec<ManualPlaylistSummary>, CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        let playlists = if has_descriptions_table(&tx)? {
            let mut query = tx.prepare(
                "SELECT p.id, p.name, p.system_kind, p.created_at_ms, p.updated_at_ms,
                        COALESCE(d.description, '')
                 FROM playlists p
                 LEFT JOIN playlist_descriptions d ON d.playlist_id = p.id
                 WHERE p.system_kind IS NULL
                 ORDER BY p.name COLLATE NOCASE, p.created_at_ms",
            )?;
            let rows = query.query_map([], |row| {
                Ok(ManualPlaylistSummary {
                    playlist: super::playlist_from_row(row)?,
                    description: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            super::query_playlists(&tx)?
                .into_iter()
                .map(|playlist| ManualPlaylistSummary {
                    playlist,
                    description: String::new(),
                })
                .collect()
        };
        tx.commit()?;
        Ok(playlists)
    }

    /// Preflights the same constraints as creation on a read-only snapshot.
    ///
    /// # Errors
    /// Returns validation or database errors.
    pub fn validate_playlist(
        &self,
        id: PlaylistId,
        name: &str,
        description: &str,
        tracks: &[TrackId],
    ) -> Result<(), CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        validate(&tx, id, name, description, tracks)?;
        tx.commit()?;
        Ok(())
    }

    /// Loads a manual playlist, its optional description, and its occurrences together.
    ///
    /// # Errors
    /// Rejects missing or system playlists and database errors.
    pub fn manual_playlist(&self, id: PlaylistId) -> Result<ManualPlaylist, CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        ensure_manual_playlist(&tx, id)?;
        let playlist = tx.query_row(
            "SELECT id,name,system_kind,created_at_ms,updated_at_ms FROM playlists WHERE id=?1",
            [id.to_string()],
            super::playlist_from_row,
        )?;
        let description = query_playlist_description(&tx, id)?;
        let (entries, tracks) = query_rows(&tx, id)?;
        tx.commit()?;
        Ok(ManualPlaylist {
            playlist,
            description,
            entries,
            tracks,
        })
    }
}
