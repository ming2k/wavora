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
    built_at: Option<Instant>,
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
    albums.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    albums
}

/// A stable 64-bit mix (`SplitMix64`), so a day's selection does not depend
/// on the standard library's unspecified `Hasher`.
fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn key_hash(key: &str, seed: u64) -> u64 {
    key.bytes()
        .fold(mix64(seed), |acc, byte| mix64(acc ^ u64::from(byte)))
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
            self.albums.albums = build_albums(&self.tracks);
            self.derived.albums_dirty = false;
            self.albums.built_at = Some(Instant::now());
        }
        &self.albums.albums
    }

    /// The album list as last derived by [`App::albums`], by shared
    /// reference so callers can borrow other `App` state alongside it.
    #[must_use]
    pub fn derived_albums(&self) -> &[AlbumSummary] {
        &self.albums.albums
    }

    #[must_use]
    pub fn album(&self, key: &str) -> Option<&AlbumSummary> {
        self.albums.albums.iter().find(|album| album.key == key)
    }

    /// Up to `count` albums of the recently played tracks, most recent first.
    #[must_use]
    pub fn recent_albums(&self, count: usize) -> Vec<&AlbumSummary> {
        let mut out: Vec<&AlbumSummary> = Vec::new();
        for track in &self.recent {
            if out.len() >= count {
                break;
            }
            let Some(album) = self
                .albums
                .albums
                .iter()
                .find(|album| album.tracks.contains(&track.id))
            else {
                continue;
            };
            if !out.iter().any(|seen| seen.key == album.key) {
                out.push(album);
            }
        }
        out
    }

    /// A deterministic daily pick of `count` albums from the library:
    /// the offline counterpart of a recommendation shelf. `day` is any
    /// day number (days since the Unix epoch in production).
    #[must_use]
    pub fn rediscover_albums(&self, count: usize, day: u64) -> Vec<&AlbumSummary> {
        let mut ranked: Vec<(u64, &AlbumSummary)> = self
            .albums
            .albums
            .iter()
            .map(|album| (key_hash(&album.key, day), album))
            .collect();
        ranked.sort_by_key(|(rank, _)| *rank);
        ranked
            .into_iter()
            .take(count)
            .map(|(_, album)| album)
            .collect()
    }

    /// Open an album's detail page.
    pub fn open_album(&mut self, key: &str) {
        self.selected_album = Some(key.to_owned());
        self.view = View::Albums;
    }

    pub fn close_album(&mut self) {
        self.selected_album = None;
    }

    #[must_use]
    pub fn selected_album(&self) -> Option<&AlbumSummary> {
        self.selected_album
            .as_deref()
            .and_then(|key| self.album(key))
    }

    /// Play `key`'s tracks in disc order, starting at `start`.
    pub fn play_album(&mut self, key: &str, start: usize) {
        let Some(tracks) = self.album(key).map(|album| album.tracks.clone()) else {
            return;
        };
        self.play_collection(tracks, start);
    }

    /// Play the favourites in catalogue order, starting at the first.
    pub fn play_favorites(&mut self) {
        let tracks: Vec<TrackId> = self
            .tracks
            .iter()
            .filter(|track| track.favorite)
            .map(|track| track.id)
            .collect();
        self.play_collection(tracks, 0);
    }

    /// Replace the queue with a fixed list and start playing `start`.
    pub fn play_collection(&mut self, tracks: Vec<TrackId>, start: usize) {
        let Some(&track_id) = tracks.get(start) else {
            return;
        };
        self.queue_source = QueueSource::Collection;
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

    #[test]
    fn the_daily_pick_is_stable_and_varies_by_day() {
        let a = key_hash("hits\u{1f}/m/a", 20_000);
        assert_eq!(a, key_hash("hits\u{1f}/m/a", 20_000));
        assert_ne!(a, key_hash("hits\u{1f}/m/a", 20_001));
    }
}
