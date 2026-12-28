//! Albums derived from the local catalogue.
//!
//! Wavora has no album-artist tag or online release database to lean on, so
//! an album is what a local library actually encodes: tracks that share an
//! album title *and* the folder they live in. Keying on the folder keeps two
//! "Greatest Hits" by different artists apart and keeps a compilation (one
//! folder, many artists) together, which a title-plus-artist key gets wrong
//! both ways.
//!
//! The list is derived lazily and only while a view asks for it. A scan
//! appends tracks on every frame, so a rebuild during a scan is throttled to
//! [`ALBUM_REBUILD_INTERVAL`]: the shelf may trail the scan by that much, but
//! the frame never pays an O(N) walk per tick.

use super::*;

/// Minimum spacing between album rebuilds while the catalogue is changing.
const ALBUM_REBUILD_INTERVAL: Duration = Duration::from_millis(750);

/// One album on the shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSummary {
    /// Stable identity: lowercased title and the folder holding the files.
    pub key: String,
    pub title: String,
    /// The artist credited on most of the album's tracks.
    pub artist: String,
    /// More than one primary artist is credited (a compilation).
    pub various_artists: bool,
    pub duration_ms: u64,
    /// Tracks in disc order (file-name order within the folder).
    pub tracks: Vec<TrackId>,
    /// Source to read cover art from: the first track that carries artwork.
    pub cover_uri: String,
}

impl AlbumSummary {
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }
}

/// The derived album list. Staleness is tracked by
/// `DerivedCaches::albums_dirty`, which every catalogue mutation sets.
#[derive(Debug, Default)]
pub(crate) struct AlbumShelf {
    albums: Vec<AlbumSummary>,
    key_to_album: HashMap<String, usize>,
    track_to_album: HashMap<TrackId, usize>,
    built_at: Option<Instant>,
    query: Option<String>,
    visible: Vec<usize>,
}

impl AlbumShelf {
    fn rebuild(&mut self, tracks: &[Track]) {
        self.albums = build_albums(tracks);
        self.key_to_album.clear();
        self.key_to_album.reserve(self.albums.len());
        self.track_to_album.clear();
        self.track_to_album.reserve(tracks.len());
        for (index, album) in self.albums.iter().enumerate() {
            self.key_to_album.insert(album.key.clone(), index);
            for &track_id in &album.tracks {
                self.track_to_album.insert(track_id, index);
            }
        }
        self.built_at = Some(Instant::now());
        self.query = None;
    }

    fn filter(&mut self, query: &str, tracks: &[Track], index: &HashMap<TrackId, usize>) {
        let query = query.trim();
        if self.query.as_deref() == Some(query) {
            return;
        }
        self.query = Some(query.to_owned());
        let needle = query.to_lowercase();
        self.visible.clear();
        for (i, album) in self.albums.iter().enumerate() {
            // Include all credited artists, even on compilations.
            if needle.is_empty()
                || album.title.to_lowercase().contains(&needle)
                || album.tracks.iter().any(|id| {
                    index
                        .get(id)
                        .and_then(|&n| tracks.get(n))
                        .is_some_and(|track| track.artist.to_lowercase().contains(&needle))
                })
            {
                self.visible.push(i);
            }
        }
    }
}

fn folder_of(uri: &str) -> &str {
    uri.rsplit_once(['/', '\\']).map_or("", |(dir, _)| dir)
}

fn file_name_of(uri: &str) -> &str {
    uri.rsplit_once(['/', '\\']).map_or(uri, |(_, name)| name)
}

fn primary_artist(artist: &str) -> &str {
    artist.split(',').next().unwrap_or("").trim()
}

/// Group `tracks` into albums. Placeholder and blank album titles are not
/// albums (the same rule the header counters use).
#[must_use]
pub fn build_albums(tracks: &[Track]) -> Vec<AlbumSummary> {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        let title = track.album.trim();
        if title.is_empty() || title.eq_ignore_ascii_case("Local music") {
            continue;
        }
        let key = format!("{}\u{1f}{}", title.to_lowercase(), folder_of(&track.uri));
        if let Some(&group) = by_key.get(&key) {
            groups[group].1.push(index);
        } else {
            by_key.insert(key.clone(), groups.len());
            groups.push((key, vec![index]));
        }
    }

    let mut albums: Vec<AlbumSummary> = groups
        .into_iter()
        .map(|(key, mut members)| {
            members
                .sort_by(|a, b| file_name_of(&tracks[*a].uri).cmp(file_name_of(&tracks[*b].uri)));
            let mut artists: Vec<(&str, usize)> = Vec::new();
            for &member in &members {
                let artist = primary_artist(&tracks[member].artist);
                if artist.is_empty() {
                    continue;
                }
                match artists
                    .iter_mut()
                    .find(|(name, _)| name.eq_ignore_ascii_case(artist))
                {
                    Some((_, count)) => *count += 1,
                    None => artists.push((artist, 1)),
                }
            }
            let artist = artists
                .iter()
                .max_by_key(|(_, count)| *count)
                .map_or_else(String::new, |(name, _)| (*name).to_owned());
            let cover = members
                .iter()
                .find(|member| tracks[**member].artwork_hash.is_some())
                .or_else(|| members.first())
                .copied()
                .unwrap_or_default();
            AlbumSummary {
                key,
                title: tracks[members[0]].album.trim().to_owned(),
                artist,
                various_artists: artists.len() > 1,
                duration_ms: members.iter().map(|m| tracks[*m].duration_ms).sum(),
                tracks: members.iter().map(|m| tracks[*m].id).collect(),
                cover_uri: tracks[cover].uri.clone(),
            }
        })
        .collect();
    albums.sort_by_cached_key(|a| (a.title.to_lowercase(), a.key.clone()));
    albums
}

impl App {
    /// Every album in the library, rebuilt when the catalogue changed.
    pub fn albums(&mut self) -> &[AlbumSummary] {
        let throttled = self.active_scans > 0
            && self
                .albums
                .built_at
                .is_some_and(|at| at.elapsed() < ALBUM_REBUILD_INTERVAL);
        if self.derived.albums_dirty && !throttled {
            self.albums.rebuild(&self.tracks);
            self.derived.albums_dirty = false;
        }
        &self.albums.albums
    }

    /// Return the shelf and matching indices without changing the playback order.
    pub fn filtered_albums(&mut self, query: &str) -> (&[AlbumSummary], &[usize]) {
        self.albums();
        self.albums.filter(query, &self.tracks, &self.track_index);
        (&self.albums.albums, &self.albums.visible)
    }

    /// The album list as last derived by [`App::albums`], by shared
    /// reference so callers can borrow other `App` state alongside it.
    #[must_use]
    pub fn derived_albums(&self) -> &[AlbumSummary] {
        &self.albums.albums
    }

    #[must_use]
    pub fn album(&self, key: &str) -> Option<&AlbumSummary> {
        let &index = self.albums.key_to_album.get(key)?;
        self.albums.albums.get(index)
    }

    /// Looks up a track by ID in O(1) using `track_index`.
    #[must_use]
    pub fn track_by_id(&self, id: TrackId) -> Option<&Track> {
        let &index = self.track_index.get(&id)?;
        self.tracks.get(index)
    }

    /// Up to `count` albums of the recently played tracks, most recent first.
    #[must_use]
    pub fn recent_albums(&self, count: usize) -> Vec<&AlbumSummary> {
        let mut out: Vec<&AlbumSummary> = Vec::with_capacity(count);
        for track in &self.recent {
            if out.len() >= count {
                break;
            }
            let Some(&album_idx) = self.albums.track_to_album.get(&track.id) else {
                continue;
            };
            let Some(album) = self.albums.albums.get(album_idx) else {
                continue;
            };
            if !out.iter().any(|seen| seen.key == album.key) {
                out.push(album);
            }
        }
        out
    }

    /// Open an album's detail page.
    pub fn open_album(&mut self, key: &str) {
        let origin = if self.view == View::Recent {
            View::Recent
        } else {
            View::Albums
        };
        self.selected_album = Some((key.to_owned(), origin));
        self.view = View::Albums;
    }

    pub fn close_album(&mut self) {
        self.selected_album = None;
    }

    #[must_use]
    pub fn selected_album(&self) -> Option<&AlbumSummary> {
        self.selected_album
            .as_ref()
            .and_then(|(key, _)| self.album(key))
    }

    /// Play `key`'s tracks in disc order, starting at `start`.
    pub fn play_album(&mut self, key: &str, start: usize) {
        let Some((album_key, album_title, tracks)) = self
            .album(key)
            .map(|album| (album.key.clone(), album.title.clone(), album.tracks.clone()))
        else {
            return;
        };
        self.start_queue(
            QueueSource::Album {
                key: album_key,
                title: album_title,
            },
            tracks,
            start,
        );
    }

    /// Play the favourites in catalogue order, starting at the first.
    pub fn play_favorites(&mut self) {
        let tracks: Vec<TrackId> = self
            .tracks
            .iter()
            .filter(|track| track.favorite)
            .map(|track| track.id)
            .collect();
        self.start_queue(QueueSource::Favorites, tracks, 0);
    }

    /// Play the favourites in catalogue order, starting at `track_id`.
    pub fn play_favorite_track(&mut self, track_id: TrackId) {
        let tracks: Vec<TrackId> = self
            .tracks
            .iter()
            .filter(|track| track.favorite)
            .map(|track| track.id)
            .collect();
        let Some(start) = tracks.iter().position(|&id| id == track_id) else {
            return;
        };
        self.start_queue(QueueSource::Favorites, tracks, start);
    }

    /// Replace the active playback queue with `tracks` from `source` and start
    /// playing `start`.
    pub(crate) fn start_queue(&mut self, source: QueueSource, tracks: Vec<TrackId>, start: usize) {
        let Some(&track_id) = tracks.get(start) else {
            return;
        };
        self.queue_source = source;
        self.playback_queue = PlaybackQueue::new(tracks, Some(start));
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, uri: &str, album: &str, artist: &str) -> Track {
        let mut track = Track::from_path(TrackId::new(), uri, std::path::Path::new(uri));
        track.duration_ms = id;
        album.clone_into(&mut track.album);
        artist.clone_into(&mut track.artist);
        track
    }

    #[test]
    fn albums_group_by_title_and_folder() {
        let tracks = [
            track(1, "/m/a/02 Two.flac", "Hits", "Ana"),
            track(2, "/m/a/01 One.flac", "Hits", "Ana"),
            track(3, "/m/b/01 One.flac", "Hits", "Ben"),
            track(4, "/m/c/01.flac", "Local music", "Cy"),
        ];
        let albums = build_albums(&tracks);
        assert_eq!(albums.len(), 2, "same title in two folders is two albums");
        let ana = albums.iter().find(|a| a.artist == "Ana").expect("ana");
        assert_eq!(
            ana.tracks,
            vec![tracks[1].id, tracks[0].id],
            "tracks follow file-name order"
        );
        assert!(!ana.various_artists);
    }

    #[test]
    fn album_filter_matches_guest_artists_and_refreshes_after_a_scan() {
        let tracks = [
            track(1, "/m/v/01.flac", "Mix", "Ana"),
            track(2, "/m/v/02.flac", "Mix", "Ben, Cy"),
        ];
        let index = crate::app::helpers::build_track_index(&tracks);
        let mut shelf = AlbumShelf::default();
        shelf.rebuild(&tracks);
        shelf.filter(" CY ", &tracks, &index);
        assert_eq!(shelf.visible, [0]);
        shelf.rebuild(&tracks[..1]);
        shelf.filter(" CY ", &tracks[..1], &index);
        assert_eq!(shelf.visible.len(), 0);
    }

    #[test]
    fn a_compilation_folder_stays_one_album() {
        let tracks = [
            track(1, "/m/v/01.flac", "Mix", "Ana"),
            track(2, "/m/v/02.flac", "Mix", "Ben, Cy"),
            track(3, "/m/v/03.flac", "Mix", "Ana"),
        ];
        let albums = build_albums(&tracks);
        assert_eq!(albums.len(), 1);
        assert!(albums[0].various_artists);
        assert_eq!(albums[0].artist, "Ana");
    }
}
