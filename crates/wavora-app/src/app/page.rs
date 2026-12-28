//! One page of library events, applied as a single catalog commit.
//!
//! `App::drain_library_events` drains the scanner channel into a
//! [`LibraryPage`] and applies it once. The shape exists because the catalog's
//! cost per refresh is O(N) while the number of events a page can hold is
//! unbounded by anything but the scanner's own burst size: folding events one
//! at a time made a frame's cost a function of the library size, and a removal
//! burst of 96 events cost 400 ms inside a single tick — which stalls the audio
//! event pump that runs right after it (ADR-0006).
//!
//! A page ends at a *session boundary*, not at an event count, because the
//! commit granularity is the caller's intent. The page itself is deliberately
//! dumb: it accumulates plain data and holds no catalog handle, so draining the
//! channel does no I/O at all. Everything that touches SQLite happens in
//! [`LibraryPage::commit`], once, in one place.

use super::*;

/// One page of library observations, grouped by the catalog call each needs.
#[derive(Debug, Default)]
pub(crate) struct LibraryPage {
    /// Fresh observations to reconcile.
    observations: Vec<ScannedTrack>,
    /// Files whose on-disk evidence is unchanged; only their presence needs
    /// recording, so the catalog keeps (or restores) their availability.
    presences: Vec<String>,
    /// Files that vanished from disk.
    absences: Vec<String>,
    /// Directories that vanished from disk (URI prefixes ending in `/`).
    dir_absences: Vec<String>,
}

impl LibraryPage {
    pub(crate) fn is_empty(&self) -> bool {
        self.observations.is_empty()
            && self.presences.is_empty()
            && self.absences.is_empty()
            && self.dir_absences.is_empty()
    }

    pub(crate) fn push_observation(&mut self, scanned: ScannedTrack) {
        self.observations.push(scanned);
    }

    pub(crate) fn push_presence(&mut self, uri: String) {
        self.presences.push(uri);
    }

    pub(crate) fn push_absence(&mut self, uri: String) {
        self.absences.push(uri);
    }

    pub(crate) fn push_dir_absence(&mut self, uri_prefix: String) {
        self.dir_absences.push(uri_prefix);
    }

    /// Applies the page to `app` as one catalog commit.
    ///
    /// Three batched catalog calls — reconcile, mark-seen, mark-unavailable —
    /// each one transaction, followed by one incremental projection update.
    /// `finish_scan` is not called here: a session ends on its own
    /// `ScanFinished`, which is a singleton event.
    pub(crate) fn commit(self, app: &mut App) {
        if self.is_empty() {
            return;
        }
        // Reconcile first: a file that was retagged and also reported
        // unchanged in the same page must end up reconciled, and presence is
        // recorded by id, so the reconcile creates the row the presence pass
        // then finds.
        if !self.observations.is_empty() {
            match app.catalog.reconcile_batch(&self.observations) {
                Ok(results) => {
                    let written: Vec<Track> = results
                        .into_iter()
                        .filter_map(|result| match result {
                            Ok(track) => Some(track),
                            Err(error) => {
                                app.set_toast(
                                    format!(
                                        "{}: {error}",
                                        text(app.language, Key::CatalogUpdateFailed)
                                    ),
                                    true,
                                );
                                None
                            }
                        })
                        .collect();
                    app.lyrics_index
                        .enqueue(written.iter().map(|t| t.uri.clone()));
                    app.apply_written_tracks(written);
                }
                Err(error) => app.set_toast(
                    format!("{}: {error}", text(app.language, Key::CatalogUpdateFailed)),
                    true,
                ),
            }
        }

        if !self.presences.is_empty() {
            let restored_outside_scan = app.active_scans == 0
                && self
                    .presences
                    .iter()
                    .any(|uri| !app.tracks.iter().any(|track| track.uri == *uri));
            if let Err(error) = app.catalog.mark_seen_uris(&self.presences) {
                app.set_toast(
                    format!("{}: {error}", text(app.language, Key::CatalogUpdateFailed)),
                    true,
                );
            } else {
                // Unchanged audio can still have new sidecars or stale lyrics.
                app.lyrics_index.enqueue(self.presences);
                if restored_outside_scan {
                    app.finish_watched_batch();
                }
            }
        }

        let mut removed_ids: Vec<TrackId> = Vec::new();
        if !self.dir_absences.is_empty() {
            // In-memory prefix match avoids hitting SQLite when a non-audio
            // file (e.g. `.part` or `cover.jpg`) is renamed or deleted.
            for track in &app.tracks {
                if self
                    .dir_absences
                    .iter()
                    .any(|prefix| track.uri.starts_with(prefix.as_str()))
                {
                    removed_ids.push(track.id);
                }
            }
        }

        if !self.absences.is_empty() {
            // One lookup for the whole page, not one per file: the page exists
            // precisely so the number of SQLite round-trips stops tracking the
            // number of events.
            match app.catalog.track_ids_for_uris(&self.absences) {
                Ok(ids) => {
                    removed_ids.extend(ids.into_iter().flatten());
                }
                Err(error) => app.set_toast(
                    format!("{}: {error}", text(app.language, Key::CatalogUpdateFailed)),
                    true,
                ),
            }
        }

        if !removed_ids.is_empty() {
            match app.catalog.set_unavailable(&removed_ids) {
                Ok(changed) if changed > 0 => app.remove_tracks_by_id(&removed_ids),
                Ok(_) => {}
                Err(error) => {
                    app.set_toast(
                        format!("{}: {error}", text(app.language, Key::CatalogUpdateFailed)),
                        true,
                    );
                }
            }
        }
    }
}
