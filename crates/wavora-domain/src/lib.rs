//! Domain types shared by Wavora's application and media layers.

pub mod effects;

pub use effects::{
    AudioEffects, DEFAULT_STEREO_WIDTH, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES, EQ_BAND_LABELS,
    EQ_BAND_OCTAVES, EQ_MAX_GAIN_DB, EQ_MIN_GAIN_DB, EqualizerPreset, EqualizerSettings,
    MAX_STEREO_WIDTH, MIN_STEREO_WIDTH,
};

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const APP_QUALIFIER: &str = "com";
pub const APP_ORGANIZATION: &str = "hihusky";
pub const APP_NAME: &str = "wavora";
pub const APP_ID: &str = "com.hihusky.wavora";

pub const JSON_SAFE_INTEGER_MAX: u64 = 9_007_199_254_740_991;
pub const MAX_LYRIC_TRACKS: usize = 64;
pub const MAX_LYRIC_CUES: usize = 20_000;
pub const MAX_LYRIC_TEXTS_PER_CUE: usize = 16;
pub const MAX_LYRIC_SEGMENTS_PER_TEXT: usize = 2_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct TrackId(Uuid);

impl TrackId {
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for TrackId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for TrackId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::str::FromStr for TrackId {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse().map(Self)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct PlaylistId(Uuid);

impl PlaylistId {
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for PlaylistId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for PlaylistId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::str::FromStr for PlaylistId {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse().map(Self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    pub system_kind: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Track {
    pub id: TrackId,
    pub uri: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub codec: String,
    pub favorite: bool,
    pub available: bool,
    #[serde(default)]
    pub artwork_hash: Option<[u8; 32]>,
}

impl Track {
    #[must_use]
    pub fn from_path(id: TrackId, uri: impl Into<String>, path: &Path) -> Self {
        let uri = uri.into();
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("Unknown track");
        let (artist, title) = stem
            .split_once(" - ")
            .map_or(("Unknown artist", stem), |(artist, title)| (artist, title));
        Self {
            id,
            uri,
            title: title.trim().to_owned(),
            artist: artist.trim().to_owned(),
            album: "Local music".to_owned(),
            duration_ms: 0,
            codec: "Audio".to_owned(),
            favorite: false,
            available: true,
            artwork_hash: None,
        }
    }
}

/// Ignore floating-point residue after repeated volume steps down to zero.
#[must_use]
pub const fn volume_is_muted(volume: f32) -> bool {
    volume <= 0.001
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Buffering,
    Paused,
    Playing,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackMode {
    #[default]
    Sequential,
    RepeatOne,
    Shuffle,
}

impl PlaybackMode {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Sequential => Self::RepeatOne,
            Self::RepeatOne => Self::Shuffle,
            Self::Shuffle => Self::Sequential,
        }
    }
}

/// Discrete playback speed steps supported by the audio pipeline.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackSpeed {
    Half,
    ThreeQuarters,
    #[default]
    Normal,
    OneAndQuarter,
    OneAndHalf,
    Double,
}

impl PlaybackSpeed {
    pub const HALF: Self = Self::Half;
    pub const THREE_QUARTERS: Self = Self::ThreeQuarters;
    pub const NORMAL: Self = Self::Normal;
    pub const ONE_AND_QUARTER: Self = Self::OneAndQuarter;
    pub const ONE_AND_HALF: Self = Self::OneAndHalf;
    pub const DOUBLE: Self = Self::Double;

    pub const ALL: [Self; 6] = [
        Self::Half,
        Self::ThreeQuarters,
        Self::Normal,
        Self::OneAndQuarter,
        Self::OneAndHalf,
        Self::Double,
    ];

    #[must_use]
    pub const fn as_f32(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::ThreeQuarters => 0.75,
            Self::Normal => 1.0,
            Self::OneAndQuarter => 1.25,
            Self::OneAndHalf => 1.5,
            Self::Double => 2.0,
        }
    }

    #[must_use]
    pub const fn is_normal(self) -> bool {
        matches!(self, Self::Normal)
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Half => Self::ThreeQuarters,
            Self::ThreeQuarters => Self::Normal,
            Self::Normal => Self::OneAndQuarter,
            Self::OneAndQuarter => Self::OneAndHalf,
            Self::OneAndHalf => Self::Double,
            Self::Double => Self::Half,
        }
    }

    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::Half => Self::Double,
            Self::ThreeQuarters => Self::Half,
            Self::Normal => Self::ThreeQuarters,
            Self::OneAndQuarter => Self::Normal,
            Self::OneAndHalf => Self::OneAndQuarter,
            Self::Double => Self::OneAndHalf,
        }
    }
}

impl std::fmt::Display for PlaybackSpeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Half => f.write_str("0.5×"),
            Self::ThreeQuarters => f.write_str("0.75×"),
            Self::Normal => f.write_str("1×"),
            Self::OneAndQuarter => f.write_str("1.25×"),
            Self::OneAndHalf => f.write_str("1.5×"),
            Self::Double => f.write_str("2×"),
        }
    }
}

/// Acoustic algorithm used when playing back at non-unity speed.
///
/// Each mode optimizes for a distinct listening intent:
/// - [`Self::Music`]: stereo phase-locked frequency-domain vocoder with
///   transient phase reset — preserves polyphonic harmony, percussive attacks,
///   and stereo imaging.
/// - [`Self::Speech`]: coarse-to-fine pyramid WSOLA — low-latency time-domain
///   stretching that preserves vocal formants and spoken intelligibility.
/// - [`Self::Tape`]: windowed-sinc varispeed resampling — couples pitch and
///   tempo like analog tape with zero time-stretching artifacts.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum TimeStretchMode {
    #[default]
    Music,
    Speech,
    Tape,
}

impl TimeStretchMode {
    /// All modes in UI display order.
    pub const ALL: [Self; 3] = [Self::Music, Self::Speech, Self::Tape];

    /// Compact discriminant for lock-free atomic propagation to the audio thread.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Music => 0,
            Self::Speech => 1,
            Self::Tape => 2,
        }
    }

    /// Reconstructs a mode from [`Self::to_u8`], defaulting to [`Self::Music`].
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Speech,
            2 => Self::Tape,
            _ => Self::Music,
        }
    }
}

/// An ordered playback context with repeat-one and shuffle-cycle semantics.
///
/// Shuffle visits every other queue position before starting another cycle.
/// Its history is position-based, so duplicate tracks in a playlist remain
/// distinct entries and Previous follows the order the listener heard.
#[derive(Debug, Clone)]
pub struct PlaybackQueue {
    playlist_entries: Option<Vec<i64>>,
    entries: Vec<TrackId>,
    cursor: Option<usize>,
    shuffle_remaining: Vec<usize>,
    shuffle_history: Vec<usize>,
    played_history: Vec<usize>,
    random_state: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipDirection {
    Next,
    Previous,
}

impl PlaybackQueue {
    #[must_use]
    pub fn new(entries: Vec<TrackId>, cursor: Option<usize>) -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9e37_79b9_7f4a_7c15, |duration| {
                u64::try_from(duration.as_nanos()).unwrap_or(duration.as_secs())
            });
        Self::with_seed(entries, cursor, seed)
    }

    #[must_use]
    pub fn with_seed(entries: Vec<TrackId>, cursor: Option<usize>, seed: u64) -> Self {
        let initial_cursor = cursor.unwrap_or_default();
        let resolved_cursor = (initial_cursor < entries.len()).then_some(initial_cursor);
        let mut queue = Self {
            playlist_entries: None,
            entries,
            cursor: resolved_cursor,
            shuffle_remaining: Vec::new(),
            shuffle_history: Vec::new(),
            played_history: Vec::new(),
            random_state: seed.max(1),
        };
        queue.reset_shuffle_cycle();
        queue
    }

    #[must_use]
    pub fn entries(&self) -> &[TrackId] {
        &self.entries
    }

    #[must_use]
    pub fn current_position(&self) -> Option<usize> {
        self.cursor
    }

    /// Stable occurrence identity, even for repeated tracks in a shuffled playlist.
    #[must_use]
    pub fn current_playlist_entry(&self) -> Option<i64> {
        self.playlist_entries
            .as_ref()?
            .get(self.current_position()?)
            .copied()
    }

    #[must_use]
    pub fn current(&self) -> Option<TrackId> {
        self.cursor
            .and_then(|index| self.entries.get(index).copied())
    }

    /// Detach from playlist membership while preserving the exact cursor,
    /// duplicate occurrences, played history and existing shuffle order.
    pub fn append(&mut self, tracks: &[TrackId]) {
        if tracks.is_empty() {
            return;
        }
        self.playlist_entries = None;
        let start = self.entries.len();
        self.entries.extend_from_slice(tracks);
        self.cursor.get_or_insert(0);
        self.shuffle_remaining
            .splice(0..0, (start.max(1)..self.entries.len()).rev());
    }

    /// Reconciles the queue against an updated entry list while preserving the
    /// existing shuffle order for surviving tracks. Returns `true` when the
    /// queue entries or cursor actually changed.
    pub fn replace(&mut self, entries: Vec<TrackId>, preferred: Option<TrackId>) -> bool {
        self.playlist_entries = None;
        let new_cursor = preferred
            .and_then(|id| entries.iter().position(|candidate| *candidate == id))
            .or_else(|| (!entries.is_empty()).then_some(0));

        if self.entries == entries && self.cursor == new_cursor {
            return false;
        }

        if self.entries.is_empty() || entries.is_empty() {
            self.entries = entries;
            self.cursor = new_cursor;
            self.played_history.clear();
            self.reset_shuffle_cycle();
            return true;
        }

        let mut new_positions: HashMap<TrackId, VecDeque<usize>> =
            HashMap::with_capacity(entries.len());
        for (index, &track_id) in entries.iter().enumerate() {
            new_positions.entry(track_id).or_default().push_back(index);
        }

        let mut old_to_new: Vec<Option<usize>> = Vec::with_capacity(self.entries.len());
        for &track_id in &self.entries {
            let mapped = new_positions
                .get_mut(&track_id)
                .and_then(VecDeque::pop_front);
            old_to_new.push(mapped);
        }

        self.remap(entries, new_cursor, &old_to_new);
        true
    }

    /// Builds a playlist queue with stable identities for repeated songs.
    #[must_use]
    pub fn from_playlist(items: Vec<(i64, TrackId)>, cursor: usize) -> Self {
        let (ids, tracks) = items.into_iter().unzip();
        let mut queue = Self::new(tracks, Some(cursor));
        queue.playlist_entries = Some(ids);
        queue
    }

    /// Include every occurrence in the first draw, even the first row.
    #[must_use]
    pub fn shuffled_playlist(items: Vec<(i64, TrackId)>) -> Self {
        let mut queue = Self::from_playlist(items, 0);
        queue.cursor = None;
        queue.reset_shuffle_cycle();
        queue.next(PlaybackMode::Shuffle);
        queue
    }

    /// Reconciles a playlist edit by occurrence, including the shuffle history.
    pub fn replace_playlist(&mut self, items: Vec<(i64, TrackId)>) -> bool {
        let (ids, tracks): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        let Some(previous) = &self.playlist_entries else {
            let changed = self.replace(tracks, self.current());
            self.playlist_entries = Some(ids);
            return changed;
        };
        if *previous == ids && self.entries == tracks {
            return false;
        }
        let positions: HashMap<_, _> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let mapping: Vec<_> = previous
            .iter()
            .map(|id| positions.get(id).copied())
            .collect();
        let cursor = self
            .cursor
            .and_then(|index| mapping[index])
            .or_else(|| {
                self.current()
                    .and_then(|id| tracks.iter().position(|&t| t == id))
            })
            .or_else(|| (!tracks.is_empty()).then_some(0));
        self.playlist_entries = Some(ids);
        self.remap(tracks, cursor, &mapping);
        true
    }

    fn remap(
        &mut self,
        entries: Vec<TrackId>,
        new_cursor: Option<usize>,
        old_to_new: &[Option<usize>],
    ) {
        let mut seen = vec![false; entries.len()];
        if let Some(cursor) = new_cursor {
            seen[cursor] = true;
        }

        let mut remapped_remaining = Vec::with_capacity(self.shuffle_remaining.len());
        for &old_pos in &self.shuffle_remaining {
            if let Some(Some(new_pos)) = old_to_new.get(old_pos)
                && !seen[*new_pos]
            {
                seen[*new_pos] = true;
                remapped_remaining.push(*new_pos);
            }
        }

        // A completed shuffle cycle immediately seeds the next one. An
        // occurrence may be both in history and upcoming in the new cycle.
        let mut remapped_history = Vec::with_capacity(self.shuffle_history.len());
        for &old_pos in &self.shuffle_history {
            if let Some(Some(new_pos)) = old_to_new.get(old_pos)
                && Some(*new_pos) != new_cursor
            {
                seen[*new_pos] = true;
                remapped_history.push(*new_pos);
            }
        }

        // Collect newly added positions, Fisher-Yates shuffle them in O(K),
        // and place them behind the surviving upcoming entries (`shuffle_remaining`
        // pops from the back, so prepending keeps the visible top of the queue
        // completely stable and avoids O(K·N) Vec::insert shifting).
        let mut added: Vec<usize> = seen
            .iter()
            .enumerate()
            .filter_map(|(new_pos, already_placed)| (!already_placed).then_some(new_pos))
            .collect();
        self.shuffle_slice(&mut added);
        added.extend(remapped_remaining);

        let mut remapped_played = Vec::with_capacity(self.played_history.len());
        for &old_pos in &self.played_history {
            if let Some(Some(new_pos)) = old_to_new.get(old_pos)
                && Some(*new_pos) != new_cursor
                && !remapped_played.contains(new_pos)
            {
                remapped_played.push(*new_pos);
            }
        }

        self.entries = entries;
        self.cursor = new_cursor;
        self.shuffle_remaining = added;
        self.shuffle_history = remapped_history;
        self.played_history = remapped_played;
    }

    pub fn select(&mut self, position: usize) -> Option<TrackId> {
        if position >= self.entries.len() {
            self.cursor = None;
            return None;
        }
        if self.cursor == Some(position) {
            return self.current();
        }
        if let Some(previous) = self.cursor {
            self.shuffle_history
                .retain(|candidate| *candidate != previous);
            self.shuffle_history.push(previous);
            self.record_played_position(previous);
        }
        self.played_history
            .retain(|candidate| *candidate != position);
        self.shuffle_history
            .retain(|candidate| *candidate != position);
        self.shuffle_remaining
            .retain(|candidate| *candidate != position);
        self.cursor = Some(position);
        if self.entries.len() > 1 && self.shuffle_remaining.is_empty() {
            self.fill_shuffle_remaining();
        }
        self.current()
    }

    pub fn restart_shuffle_cycle(&mut self) {
        self.reset_shuffle_cycle();
    }

    /// Inspect the same successor as natural EOS without consuming a shuffle
    /// entry, changing history, or cloning a large queue.
    #[must_use]
    pub fn peek_on_end(&self, mode: PlaybackMode) -> Option<TrackId> {
        match mode {
            PlaybackMode::RepeatOne => self.current(),
            PlaybackMode::Sequential => self.entries.get(self.cursor.map_or(0, |i| i + 1)).copied(),
            PlaybackMode::Shuffle if self.entries.len() == 1 => self.entries.first().copied(),
            PlaybackMode::Shuffle => self
                .shuffle_remaining
                .iter()
                .rev()
                .find(|&&i| Some(i) != self.cursor)
                .and_then(|&i| self.entries.get(i))
                .copied(),
        }
    }

    /// Advances after a natural end of stream.
    pub fn on_end(&mut self, mode: PlaybackMode) -> Option<TrackId> {
        if mode == PlaybackMode::RepeatOne {
            self.current()
        } else {
            self.next(mode)
        }
    }

    /// Explicit skips ignore repeat-one. Inspect the cursor without consuming
    /// shuffle history or allocating a projected queue.
    #[must_use]
    pub fn can_skip(&self, mode: PlaybackMode, direction: SkipDirection) -> bool {
        match (direction, mode) {
            (SkipDirection::Next, PlaybackMode::Shuffle) => !self.entries.is_empty(),
            (SkipDirection::Next, _) => self.peek_on_end(PlaybackMode::Sequential).is_some(),
            (SkipDirection::Previous, PlaybackMode::Shuffle) => !self.shuffle_history.is_empty(),
            (SkipDirection::Previous, _) => self.cursor.is_some_and(|i| i > 0),
        }
    }

    /// Advances after an explicit Next action.
    pub fn next(&mut self, mode: PlaybackMode) -> Option<TrackId> {
        if self.entries.is_empty() {
            self.cursor = None;
            return None;
        }
        if mode == PlaybackMode::Shuffle {
            return self.next_shuffled();
        }
        let next = self.cursor.map_or(0, |cursor| cursor.saturating_add(1));
        if next >= self.entries.len() {
            return None;
        }
        if let Some(previous) = self.cursor {
            self.record_played_position(previous);
        }
        self.played_history.retain(|candidate| *candidate != next);
        self.cursor = Some(next);
        self.current()
    }

    pub fn previous(&mut self, mode: PlaybackMode) -> Option<TrackId> {
        if mode == PlaybackMode::Shuffle {
            let previous = self.shuffle_history.pop()?;
            if let Some(current) = self.cursor
                && !self.shuffle_remaining.contains(&current)
            {
                self.shuffle_remaining.push(current);
            }
            self.shuffle_remaining
                .retain(|position| *position != previous);
            self.played_history.retain(|position| *position != previous);
            self.cursor = Some(previous);
            return self.current();
        }
        let previous = self.cursor?.checked_sub(1)?;
        self.played_history.retain(|position| *position != previous);
        self.cursor = Some(previous);
        self.current()
    }

    /// Returns the current entry followed by the known upcoming cycle.
    ///
    /// Short-circuits at `limit`: the sequential and shuffle projections are
    /// lazy, so asking for the next 20 entries of a 100k-entry queue costs
    /// 20 steps, not a full position `Vec` (which callers previously built
    /// and discarded every rebuild).
    #[must_use]
    pub fn upcoming(&self, mode: PlaybackMode, limit: usize) -> Vec<(usize, TrackId)> {
        let Some(cursor) = self.cursor else {
            return Vec::new();
        };
        let positions: Box<dyn Iterator<Item = usize>> = match mode {
            PlaybackMode::Sequential => Box::new(cursor..self.entries.len()),
            PlaybackMode::RepeatOne => Box::new(std::iter::once(cursor)),
            PlaybackMode::Shuffle => Box::new(
                std::iter::once(cursor).chain(self.shuffle_remaining.iter().rev().copied()),
            ),
        };
        positions
            .take(limit)
            .filter_map(|position| self.entries.get(position).copied().map(|id| (position, id)))
            .collect()
    }

    /// Returns tracks previously played or skipped in this queue, most recent first.
    #[must_use]
    pub fn history(&self, limit: usize) -> Vec<(usize, TrackId)> {
        self.played_history
            .iter()
            .rev()
            .take(limit)
            .filter_map(|&position| self.entries.get(position).copied().map(|id| (position, id)))
            .collect()
    }

    fn record_played_position(&mut self, position: usize) {
        self.played_history
            .retain(|candidate| *candidate != position);
        self.played_history.push(position);
    }

    fn next_shuffled(&mut self) -> Option<TrackId> {
        if self.entries.len() == 1 {
            self.cursor = Some(0);
            return self.current();
        }
        if self.shuffle_remaining.is_empty() {
            self.fill_shuffle_remaining();
        }
        if let Some(current) = self.cursor {
            self.shuffle_remaining
                .retain(|position| *position != current);
        }
        let next = self.shuffle_remaining.pop()?;
        if let Some(current) = self.cursor {
            self.shuffle_history
                .retain(|candidate| *candidate != current);
            self.shuffle_history.push(current);
            self.record_played_position(current);
        }
        self.played_history.retain(|candidate| *candidate != next);
        self.cursor = Some(next);
        if self.shuffle_remaining.is_empty() {
            self.fill_shuffle_remaining();
        }
        self.current()
    }

    fn reset_shuffle_cycle(&mut self) {
        self.shuffle_history.clear();
        self.fill_shuffle_remaining();
    }

    fn fill_shuffle_remaining(&mut self) {
        self.shuffle_remaining.clear();
        self.shuffle_remaining
            .extend((0..self.entries.len()).filter(|position| Some(*position) != self.cursor));
        let mut positions = std::mem::take(&mut self.shuffle_remaining);
        self.shuffle_slice(&mut positions);
        self.shuffle_remaining = positions;
    }

    fn shuffle_slice(&mut self, slice: &mut [usize]) {
        for index in (1..slice.len()).rev() {
            let swap_with = usize::try_from(self.next_random()).unwrap_or_default() % (index + 1);
            slice.swap(index, swap_with);
        }
    }

    fn next_random(&mut self) -> u64 {
        let mut value = self.random_state;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.random_state = value;
        value
    }
}

/// Untimed lyrics never enter the playback timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum LyricsContent {
    Plain(String),
    Timed(Box<LyricsDocument>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LyricsTiming {
    Unsynced,
    Line,
    Segment,
}

impl LyricsContent {
    /// Complete human-readable lyrics for text-only consumers. Validated cues
    /// already follow playback order, including simultaneous vocal tracks.
    /// Omit the whole value if it cannot fit the consumer's UTF-8 byte budget.
    #[must_use]
    pub fn plain_text(&self, max_bytes: usize) -> Option<std::borrow::Cow<'_, str>> {
        use std::borrow::Cow;
        match self {
            Self::Plain(text) => {
                (text.len() <= max_bytes && !text.trim().is_empty()).then_some(Cow::Borrowed(text))
            }
            Self::Timed(doc) => {
                let mut output = String::new();
                for cue in &doc.cues {
                    let Some(original) = cue.original_text() else {
                        continue;
                    };
                    let line = original.text.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let separator = usize::from(!output.is_empty());
                    if line.len().saturating_add(separator) > max_bytes - output.len() {
                        return None;
                    }
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(line);
                }
                (!output.is_empty()).then_some(Cow::Owned(output))
            }
        }
    }

    #[must_use]
    pub fn timeline(&self) -> Option<&LyricsDocument> {
        match self {
            Self::Timed(document) => Some(document),
            Self::Plain(_) => None,
        }
    }

    /// Highest available precision. Individual lines can still lack segments.
    #[must_use]
    pub fn timing(&self) -> LyricsTiming {
        match self {
            Self::Plain(_) => LyricsTiming::Unsynced,
            Self::Timed(doc)
                if doc
                    .cues
                    .iter()
                    .flat_map(|cue| &cue.texts)
                    .any(|text| !text.segments.is_empty()) =>
            {
                LyricsTiming::Segment
            }
            Self::Timed(_) => LyricsTiming::Line,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsDocument {
    #[serde(default)]
    pub offset_ms: i64,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub media: Option<LyricsMedia>,
    #[serde(default)]
    pub metadata: LyricsMetadata,
    pub tracks: Vec<LyricTrack>,
    pub cues: Vec<LyricCue>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LyricsMetadata {
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub title: Option<String>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub artist: Option<String>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub album: Option<String>,
    pub contributors: Vec<LyricsContributor>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub source: Option<LyricsSource>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub rights: Option<LyricsRights>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsContributor {
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LyricsSource {
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<String>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub uri: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LyricsRights {
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub copyright: Option<String>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub license: Option<String>,
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub license_uri: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LyricsMedia {
    #[serde(
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub duration_ms: Option<u64>,
    pub fingerprints: Vec<LyricsFingerprint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsFingerprint {
    pub algorithm: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricTrack {
    pub id: String,
    pub role: String,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub label: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub language: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub direction: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricCue {
    pub id: String,
    pub track_id: String,
    pub start_ms: u64,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub end_ms: Option<u64>,
    pub texts: Vec<LyricText>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricText {
    pub kind: String,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub language: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub direction: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<LyricSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

impl LyricCue {
    #[must_use]
    pub fn original_text(&self) -> Option<&LyricText> {
        self.texts.iter().find(|text| text.kind == "original")
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricWindow {
    pub prev: Option<usize>,
    pub current: Option<usize>,
    pub next: Option<usize>,
    /// Normalized progress `[0.0, 1.0]` within `current` (`0.0` when absent).
    pub current_progress: f32,
    /// Elapsed seconds since `current` started (`0.0` when absent).
    pub current_age_sec: f32,
    /// Seconds elapsed since `prev` deactivated (`0.0` when absent).
    pub prev_age_sec: f32,
    /// Seconds remaining until `next` starts (`0.0` when absent).
    pub next_eta_sec: f32,
    /// Active slot duration in seconds of `prev` (`0.0` when absent).
    pub prev_duration_sec: f32,
    /// Active slot duration in seconds of `current` (`0.0` when absent).
    pub current_duration_sec: f32,
    /// Active slot duration in seconds of `next` (`0.0` when absent).
    pub next_duration_sec: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsValidationError(pub String);

impl std::fmt::Display for LyricsValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LyricsValidationError {}

/// Offset-adjusted animation span and exclusive active interval for one cue.
#[derive(Debug, Clone, Copy)]
pub struct LyricTiming {
    pub start_ms: u64,
    pub end_ms: u64,
    pub active_until_ms: u64,
}

/// Immutable lookup tables for repeated queries, including backward seeks.
/// Tracks remain independent so a backing vocal can end before a lead line.
#[derive(Default)]
pub struct LyricIndex {
    timings: Vec<LyricTiming>,
    ends: Vec<(u64, usize)>,
    deactivated: Vec<(u64, usize)>,
    tracks: Vec<(bool, Vec<usize>)>,
}

impl LyricIndex {
    #[must_use]
    pub fn new(doc: &LyricsDocument) -> Self {
        let timings = doc.cue_timings();
        let mut ends: Vec<_> = timings
            .iter()
            .enumerate()
            .map(|(i, t)| (t.end_ms, i))
            .collect();
        ends.sort_unstable();
        let mut deactivated: Vec<_> = timings
            .iter()
            .enumerate()
            .map(|(i, t)| (t.active_until_ms, i))
            .collect();
        deactivated.sort_unstable();
        let mut by_track = HashMap::<&str, Vec<usize>>::new();
        for (i, cue) in doc.cues.iter().enumerate() {
            by_track.entry(&cue.track_id).or_default().push(i);
        }
        let tracks = by_track
            .into_iter()
            .map(|(id, indices)| {
                let main = doc
                    .tracks
                    .iter()
                    .any(|track| track.id == id && track.role == "main");
                (main, indices)
            })
            .collect();
        Self {
            timings,
            ends,
            deactivated,
            tracks,
        }
    }

    #[must_use]
    pub fn timings(&self) -> &[LyricTiming] {
        &self.timings
    }

    // The tuple sorts lead vocals first, then by document order.
    fn active(&self, pos: u64) -> impl Iterator<Item = (bool, usize)> + '_ {
        self.tracks.iter().filter_map(move |(main, indices)| {
            let cutoff = indices.partition_point(|&i| self.timings[i].start_ms <= pos);
            let i = indices[cutoff.checked_sub(1)?];
            (pos < self.timings[i].active_until_ms).then_some((!*main, i))
        })
    }

    #[must_use]
    pub fn active_cue_indices(&self, pos: u64) -> Vec<usize> {
        let mut active: Vec<_> = self.active(pos).map(|(_, i)| i).collect();
        active.sort_unstable();
        active
    }

    // An end cannot precede its start. Sorting (end, index) also resolves
    // simultaneous endings in favor of the later document index.
    fn last_end(&self, pos: u64) -> Option<(u64, usize)> {
        let count = self.ends.partition_point(|&(end, _)| end <= pos);
        Some(self.ends[count.checked_sub(1)?])
    }

    // Most recently deactivated cue (`active_until_ms <= pos`) for seamless
    // single-stage handoff when same-track cues overlap (ADR-0027 INV-SYNC-08).
    fn last_deactivated(&self, pos: u64) -> Option<(u64, usize)> {
        let count = self.deactivated.partition_point(|&(until, _)| until <= pos);
        Some(self.deactivated[count.checked_sub(1)?])
    }

    #[must_use]
    pub fn transitioning(&self, pos: u64, attack: u64, release: u64) -> bool {
        let started = self.timings.partition_point(|span| span.start_ms <= pos);
        (started > 0 && pos - self.timings[started - 1].start_ms < attack)
            || self
                .last_end(pos)
                .is_some_and(|(end, _)| pos - end < release)
    }

    /// Up to `max_extra` upcoming cues strictly after `next` with non-zero
    /// active spans for multi-cue VFX lookahead rasterization.
    #[must_use]
    pub fn lookahead_after(&self, next: Option<usize>, max_extra: usize) -> Vec<usize> {
        let Some(start) = next.map(|i| i + 1) else {
            return Vec::new();
        };
        (start..self.timings.len())
            .filter(|&i| self.timings[i].active_until_ms > self.timings[i].start_ms)
            .take(max_extra)
            .collect()
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn window(&self, pos: u64) -> Option<LyricWindow> {
        if self.timings.is_empty() {
            return None;
        }
        let current = self.active(pos).min().map(|(_, i)| i);
        let prev = self.last_deactivated(pos).map(|(_, i)| i);
        let cutoff = self.timings.partition_point(|span| span.start_ms <= pos);
        let next = (cutoff..self.timings.len())
            .find(|&i| self.timings[i].active_until_ms > self.timings[i].start_ms);
        let active_dur_sec = |idx: Option<usize>| -> f32 {
            idx.map_or(0.0, |i| {
                let span = self.timings[i];
                span.active_until_ms.saturating_sub(span.start_ms) as f32 * 0.001
            })
        };
        let (current_progress, current_age_sec) = current.map_or((0., 0.), |i| {
            let span = self.timings[i];
            let elapsed = (pos - span.start_ms) as f32;
            let span_ms = span.end_ms.saturating_sub(span.start_ms).max(1) as f32;
            (elapsed / span_ms, elapsed * 0.001)
        });
        Some(LyricWindow {
            prev,
            current,
            next,
            current_progress,
            current_age_sec,
            prev_age_sec: prev.map_or(0., |i| {
                (pos - self.timings[i].active_until_ms) as f32 * 0.001
            }),
            next_eta_sec: next.map_or(0., |i| (self.timings[i].start_ms - pos) as f32 * 0.001),
            prev_duration_sec: active_dur_sec(prev),
            current_duration_sec: active_dur_sec(current),
            next_duration_sec: active_dur_sec(next),
        })
    }
}

impl LyricsDocument {
    /// Resolve all spans in one reverse pass, even for interleaved tracks.
    #[must_use]
    pub fn cue_timings(&self) -> Vec<LyricTiming> {
        let mut next = HashMap::new();
        let mut spans = Vec::with_capacity(self.cues.len());
        for cue in self.cues.iter().rev() {
            let start_ms = cue.start_ms.saturating_add_signed(self.offset_ms);
            let following = next.insert(cue.track_id.as_str(), start_ms);
            let end_ms = self.resolve_end(cue, start_ms, following);
            // Explicit ends may overlap, but only the latest cue on a track is active.
            let active_until_ms = following.map_or(end_ms, |time| time.min(end_ms));
            spans.push(LyricTiming {
                start_ms,
                end_ms,
                active_until_ms,
            });
        }
        spans.reverse();
        spans
    }

    /// Validates the v1 format, identifiers, feature negotiation, and timelines.
    ///
    /// # Errors
    ///
    /// Returns a field-specific error when the document cannot be interpreted
    /// deterministically by this reader.
    pub fn validate(&self) -> Result<(), LyricsValidationError> {
        if self.offset_ms.unsigned_abs() > JSON_SAFE_INTEGER_MAX {
            return Err(lyrics_error("offset_ms exceeds the safe-integer range"));
        }
        validate_metadata(&self.metadata)?;
        if let Some(media) = &self.media {
            validate_media(media)?;
        }
        let tracks = validate_tracks(&self.tracks)?;
        validate_cues(self, &tracks)
    }

    /// The exact PCM binding, when the sidecar requests one.
    #[must_use]
    pub fn pcm_signature_binding(&self) -> Option<&str> {
        self.media
            .as_ref()?
            .fingerprints
            .iter()
            .find(|fingerprint| fingerprint.algorithm == PCM_SIGNATURE_ALGORITHM)
            .map(|fingerprint| fingerprint.value.as_str())
    }

    /// Verifies optional duration and exact-fingerprint bindings.
    ///
    /// # Errors
    ///
    /// Returns an error when the sidecar declares a supported binding that
    /// does not match the selected audio file.
    pub fn validate_media_binding(
        &self,
        actual_duration_ms: u64,
        actual_pcm_signature: Option<&str>,
    ) -> Result<(), LyricsValidationError> {
        let Some(media) = &self.media else {
            return Ok(());
        };
        if let Some(expected) = media.duration_ms
            && actual_duration_ms > 0
            && expected.abs_diff(actual_duration_ms) > 1_500
        {
            return Err(lyrics_error(format!(
                "media.duration_ms differs from the audio by more than 1500 ms ({expected} vs {actual_duration_ms})"
            )));
        }
        if let Some(expected) = self.pcm_signature_binding() {
            let Some(actual) = actual_pcm_signature else {
                return Err(lyrics_error(
                    "the selected audio has no verifiable PCM signature",
                ));
            };
            if !expected.eq_ignore_ascii_case(actual) {
                return Err(lyrics_error(
                    "media fingerprint does not match the selected audio",
                ));
            }
        }
        Ok(())
    }

    /// Default fallback duration (ms) for a cue that omits both `end_ms`,
    /// timed segments, and a subsequent cue on the same track.
    pub const DEFAULT_CUE_FALLBACK_DURATION_MS: u64 = 4_000;

    /// Returns the offset-adjusted start time (ms) of cue `index`.
    #[must_use]
    pub fn effective_cue_start_ms(&self, index: usize) -> Option<u64> {
        self.cues
            .get(index)
            .map(|cue| cue.start_ms.saturating_add_signed(self.offset_ms))
    }

    /// Returns the offset-adjusted end time (ms) of cue `index`.
    ///
    /// Resolution order (single source of truth for active-cue lifetime, 2D
    /// fades, and GPU VFX lyric windows):
    /// 1. Explicit `cue.end_ms` (offset-adjusted).
    /// 2. Latest timed segment `end_ms` within the cue's texts (offset-adjusted),
    ///    capped by the next cue's effective start on the same `track_id` if present.
    /// 3. Next cue's effective start time on the **same `track_id`**.
    /// 4. `effective_start + DEFAULT_CUE_FALLBACK_DURATION_MS`.
    #[must_use]
    pub fn effective_cue_end_ms(&self, index: usize) -> Option<u64> {
        let cue = self.cues.get(index)?;
        let start = cue.start_ms.saturating_add_signed(self.offset_ms);
        let next_same_track_start = (index + 1..self.cues.len())
            .find(|&next| self.cues[next].track_id == cue.track_id)
            .and_then(|next| self.effective_cue_start_ms(next));
        Some(self.resolve_end(cue, start, next_same_track_start))
    }

    fn resolve_end(&self, cue: &LyricCue, start: u64, next_same_track_start: Option<u64>) -> u64 {
        let end = cue
            .end_ms
            .map(|end| end.saturating_add_signed(self.offset_ms))
            .or_else(|| {
                let seg_end = cue
                    .texts
                    .iter()
                    .flat_map(|t| t.segments.iter())
                    .map(|seg| seg.end_ms.saturating_add_signed(self.offset_ms))
                    .max()?;
                Some(next_same_track_start.map_or(seg_end, |next_start| seg_end.min(next_start)))
            })
            .or(next_same_track_start)
            .unwrap_or_else(|| start.saturating_add(Self::DEFAULT_CUE_FALLBACK_DURATION_MS));
        end.max(start)
    }

    /// Returns one active cue per track in stable document order.
    ///
    /// Uses [`Self::effective_cue_end_ms`] as the single source of truth so
    /// cues without an explicit `end_ms` (including the final cue) expire
    /// deterministically instead of remaining active indefinitely.
    #[must_use]
    pub fn active_cue_indices(&self, position_ms: u64) -> Vec<usize> {
        let cutoff = self.cues.partition_point(|cue| {
            cue.start_ms.saturating_add_signed(self.offset_ms) <= position_ms
        });
        let mut seen_tracks = HashSet::new();
        let mut active = Vec::new();
        for index in (0..cutoff).rev() {
            let cue = &self.cues[index];
            if seen_tracks.insert(cue.track_id.as_str())
                && self
                    .effective_cue_end_ms(index)
                    .is_some_and(|end| position_ms < end)
            {
                active.push(index);
            }
        }
        active.sort_unstable();
        active
    }

    /// Resolve a single offset-adjusted three-slot window (ADR-0013).
    /// Repeated queries should retain a [`LyricIndex`] per document generation.
    #[must_use]
    pub fn resolve_lyric_window(&self, position_ms: u64) -> Option<LyricWindow> {
        LyricIndex::new(self).window(position_ms)
    }
}

fn validate_metadata(metadata: &LyricsMetadata) -> Result<(), LyricsValidationError> {
    for (name, value) in [
        ("title", &metadata.title),
        ("artist", &metadata.artist),
        ("album", &metadata.album),
    ] {
        if let Some(value) = value {
            validate_text(value, &format!("metadata.{name}"), false)?;
        }
    }
    for (index, contributor) in metadata.contributors.iter().enumerate() {
        validate_text(
            &contributor.name,
            &format!("metadata.contributors[{index}].name"),
            false,
        )?;
        validate_identifier(
            &contributor.role,
            &format!("metadata.contributors[{index}].role"),
        )?;
    }
    if let Some(source) = &metadata.source {
        if source.name.is_none() && source.uri.is_none() {
            return Err(lyrics_error("metadata.source must contain name or uri"));
        }
        validate_optional_text(source.name.as_deref(), "metadata.source.name")?;
        if let Some(uri) = &source.uri {
            validate_absolute_uri(uri, "metadata.source.uri")?;
        }
    }
    if let Some(rights) = &metadata.rights {
        if rights.copyright.is_none() && rights.license.is_none() && rights.license_uri.is_none() {
            return Err(lyrics_error(
                "metadata.rights must contain copyright, license, or license_uri",
            ));
        }
        validate_optional_text(rights.copyright.as_deref(), "metadata.rights.copyright")?;
        validate_optional_text(rights.license.as_deref(), "metadata.rights.license")?;
        if let Some(uri) = &rights.license_uri {
            validate_absolute_uri(uri, "metadata.rights.license_uri")?;
        }
    }
    Ok(())
}

/// Shared identifier for catalog PCM signatures and lyric bindings.
pub const PCM_SIGNATURE_ALGORITHM: &str = "wavora-pcm-signature-v1";

fn validate_media(media: &LyricsMedia) -> Result<(), LyricsValidationError> {
    if media
        .duration_ms
        .is_some_and(|duration| duration > JSON_SAFE_INTEGER_MAX)
    {
        return Err(lyrics_error(
            "media.duration_ms exceeds the JSON safe-integer range",
        ));
    }
    if media.fingerprints.len() > 16 {
        return Err(lyrics_error(
            "media.fingerprints must not exceed 16 entries",
        ));
    }
    let mut algorithms = HashSet::new();
    for (index, fingerprint) in media.fingerprints.iter().enumerate() {
        validate_identifier(
            &fingerprint.algorithm,
            &format!("media.fingerprints[{index}].algorithm"),
        )?;
        validate_text(
            &fingerprint.value,
            &format!("media.fingerprints[{index}].value"),
            false,
        )?;
        if !algorithms.insert(fingerprint.algorithm.as_str()) {
            return Err(lyrics_error(format!(
                "media.fingerprints contains duplicate algorithm {:?}",
                fingerprint.algorithm
            )));
        }
        if fingerprint.algorithm == PCM_SIGNATURE_ALGORITHM
            && (fingerprint.value.len() != 64
                || !fingerprint
                    .value
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(lyrics_error(
                "wavora-pcm-signature-v1 must be exactly 64 hexadecimal characters",
            ));
        }
    }
    Ok(())
}

fn validate_tracks(
    tracks: &[LyricTrack],
) -> Result<HashMap<&str, &LyricTrack>, LyricsValidationError> {
    if tracks.is_empty() || tracks.len() > MAX_LYRIC_TRACKS {
        return Err(lyrics_error(format!(
            "tracks must contain between 1 and {MAX_LYRIC_TRACKS} entries"
        )));
    }
    let mut result = HashMap::new();
    for (index, track) in tracks.iter().enumerate() {
        validate_identifier(&track.id, &format!("tracks[{index}].id"))?;
        validate_identifier(&track.role, &format!("tracks[{index}].role"))?;
        validate_optional_text(track.label.as_deref(), &format!("tracks[{index}].label"))?;
        validate_optional_language(
            track.language.as_deref(),
            &format!("tracks[{index}].language"),
        )?;
        validate_optional_direction(
            track.direction.as_deref(),
            &format!("tracks[{index}].direction"),
        )?;
        if result.insert(track.id.as_str(), track).is_some() {
            return Err(lyrics_error(format!(
                "tracks contains duplicate id {:?}",
                track.id
            )));
        }
    }
    Ok(result)
}

fn validate_cues(
    document: &LyricsDocument,
    tracks: &HashMap<&str, &LyricTrack>,
) -> Result<(), LyricsValidationError> {
    if document.cues.is_empty() || document.cues.len() > MAX_LYRIC_CUES {
        return Err(lyrics_error(format!(
            "cues must contain between 1 and {MAX_LYRIC_CUES} entries"
        )));
    }
    let mut cue_ids = HashSet::new();
    let mut previous_by_track: HashMap<&str, (usize, u64, Option<u64>)> = HashMap::new();
    let mut previous_start = None;
    for (index, cue) in document.cues.iter().enumerate() {
        validate_identifier(&cue.id, &format!("cues[{index}].id"))?;
        if !cue_ids.insert(cue.id.as_str()) {
            return Err(lyrics_error(format!(
                "cues contains duplicate id {:?}",
                cue.id
            )));
        }
        let Some(track) = tracks.get(cue.track_id.as_str()) else {
            return Err(lyrics_error(format!(
                "cues[{index}].track_id references unknown track {:?}",
                cue.track_id
            )));
        };
        validate_timestamp(cue.start_ms, &format!("cues[{index}].start_ms"))?;
        if let Some(end) = cue.end_ms {
            validate_timestamp(end, &format!("cues[{index}].end_ms"))?;
            if end <= cue.start_ms {
                return Err(lyrics_error(format!(
                    "cues[{index}].end_ms must be greater than start_ms"
                )));
            }
        }
        if previous_start.is_some_and(|previous| previous > cue.start_ms) {
            return Err(lyrics_error(format!(
                "cues[{index}].start_ms must not be earlier than the previous cue"
            )));
        }
        previous_start = Some(cue.start_ms);
        if let Some((previous_index, previous_track_start, previous_end)) =
            previous_by_track.insert(cue.track_id.as_str(), (index, cue.start_ms, cue.end_ms))
        {
            if previous_track_start >= cue.start_ms {
                return Err(lyrics_error(format!(
                    "cues[{index}] must start after the previous cue on track {:?}",
                    cue.track_id
                )));
            }
            if previous_end.is_some_and(|end| end > cue.start_ms) {
                return Err(lyrics_error(format!(
                    "cues[{previous_index}] overlaps cues[{index}] on track {:?}",
                    cue.track_id
                )));
            }
            if document.cues[previous_index]
                .texts
                .iter()
                .flat_map(|text| &text.segments)
                .any(|segment| segment.end_ms > cue.start_ms)
            {
                return Err(lyrics_error(format!(
                    "a segment in cues[{previous_index}] extends past its implicit end"
                )));
            }
        }
        if let Some(duration) = document.media.as_ref().and_then(|media| media.duration_ms)
            && (cue.start_ms > duration || cue.end_ms.is_some_and(|end| end > duration))
        {
            return Err(lyrics_error(format!(
                "cues[{index}] extends past media.duration_ms"
            )));
        }
        validate_cue_texts(
            cue,
            track,
            index,
            document.media.as_ref().and_then(|media| media.duration_ms),
        )?;
    }
    Ok(())
}

fn validate_cue_texts(
    cue: &LyricCue,
    track: &LyricTrack,
    cue_index: usize,
    media_duration: Option<u64>,
) -> Result<(), LyricsValidationError> {
    if cue.texts.is_empty() || cue.texts.len() > MAX_LYRIC_TEXTS_PER_CUE {
        return Err(lyrics_error(format!(
            "cues[{cue_index}].texts must contain between 1 and {MAX_LYRIC_TEXTS_PER_CUE} entries"
        )));
    }
    let mut variants = HashSet::new();
    let mut original_count = 0;
    for (text_index, text) in cue.texts.iter().enumerate() {
        let field = format!("cues[{cue_index}].texts[{text_index}]");
        validate_identifier(&text.kind, &format!("{field}.kind"))?;
        validate_optional_language(text.language.as_deref(), &format!("{field}.language"))?;
        validate_optional_direction(text.direction.as_deref(), &format!("{field}.direction"))?;
        validate_text(&text.text, &format!("{field}.text"), false)?;
        if text.kind == "original" {
            original_count += 1;
            if text.language.is_none() && track.language.is_none() {
                return Err(lyrics_error(format!(
                    "{field} needs language because its track has no language"
                )));
            }
        } else if text.language.is_none() {
            return Err(lyrics_error(format!(
                "{field}.language is required for non-original text"
            )));
        }
        let variant = (text.kind.as_str(), text.language.as_deref());
        if !variants.insert(variant) {
            return Err(lyrics_error(format!(
                "{field} duplicates a kind/language variant"
            )));
        }
        validate_segments(text, cue, media_duration, &field)?;
    }
    if original_count != 1 {
        return Err(lyrics_error(format!(
            "cues[{cue_index}] must contain exactly one original text"
        )));
    }
    Ok(())
}

fn validate_segments(
    text: &LyricText,
    cue: &LyricCue,
    media_duration: Option<u64>,
    field: &str,
) -> Result<(), LyricsValidationError> {
    if text.segments.len() > MAX_LYRIC_SEGMENTS_PER_TEXT {
        return Err(lyrics_error(format!(
            "{field}.segments exceeds {MAX_LYRIC_SEGMENTS_PER_TEXT} entries"
        )));
    }
    for (index, segment) in text.segments.iter().enumerate() {
        validate_text(
            &segment.text,
            &format!("{field}.segments[{index}].text"),
            true,
        )?;
        validate_timestamp(
            segment.start_ms,
            &format!("{field}.segments[{index}].start_ms"),
        )?;
        validate_timestamp(segment.end_ms, &format!("{field}.segments[{index}].end_ms"))?;
        if segment.start_ms < cue.start_ms || segment.end_ms <= segment.start_ms {
            return Err(lyrics_error(format!(
                "{field}.segments[{index}] has invalid timing"
            )));
        }
        if cue
            .end_ms
            .or(media_duration)
            .is_some_and(|end| segment.end_ms > end)
        {
            return Err(lyrics_error(format!(
                "{field}.segments[{index}] extends past its cue"
            )));
        }
        if index > 0 && text.segments[index - 1].end_ms > segment.start_ms {
            return Err(lyrics_error(format!(
                "{field}.segments[{index}] overlaps the previous segment"
            )));
        }
    }
    Ok(())
}

fn validate_timestamp(value: u64, field: &str) -> Result<(), LyricsValidationError> {
    if value > JSON_SAFE_INTEGER_MAX {
        Err(lyrics_error(format!(
            "{field} exceeds the JSON safe-integer range"
        )))
    } else {
        Ok(())
    }
}

fn validate_identifier(value: &str, field: &str) -> Result<(), LyricsValidationError> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
    {
        return Err(lyrics_error(format!(
            "{field} must be 1-64 ASCII letters, digits, '.', ':', '_' or '-'"
        )));
    }
    Ok(())
}

fn validate_absolute_uri(value: &str, field: &str) -> Result<(), LyricsValidationError> {
    let Some((scheme, remainder)) = value.split_once(':') else {
        return Err(lyrics_error(format!("{field} must be an absolute URI")));
    };
    if scheme.is_empty()
        || remainder.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        || value.chars().any(char::is_control)
        || value.chars().any(char::is_whitespace)
    {
        return Err(lyrics_error(format!("{field} must be an absolute URI")));
    }
    Ok(())
}

fn validate_optional_language(
    value: Option<&str>,
    field: &str,
) -> Result<(), LyricsValidationError> {
    if value.is_some_and(|tag| !is_language_tag(tag)) {
        Err(lyrics_error(format!(
            "{field} must be a well-formed BCP 47 language tag"
        )))
    } else {
        Ok(())
    }
}

fn validate_optional_direction(
    value: Option<&str>,
    field: &str,
) -> Result<(), LyricsValidationError> {
    if value.is_some_and(|direction| !matches!(direction, "auto" | "ltr" | "rtl")) {
        Err(lyrics_error(format!(
            "{field} must be 'auto', 'ltr', or 'rtl'"
        )))
    } else {
        Ok(())
    }
}

#[allow(clippy::too_many_lines)]
fn is_language_tag(value: &str) -> bool {
    const GRANDFATHERED: &[&str] = &[
        "art-lojban",
        "cel-gaulish",
        "en-gb-oed",
        "i-ami",
        "i-bnn",
        "i-default",
        "i-enochian",
        "i-hak",
        "i-klingon",
        "i-lux",
        "i-mingo",
        "i-navajo",
        "i-pwn",
        "i-tao",
        "i-tay",
        "i-tsu",
        "no-bok",
        "no-nyn",
        "sgn-be-fr",
        "sgn-be-nl",
        "sgn-ch-de",
        "zh-guoyu",
        "zh-hakka",
        "zh-min",
        "zh-min-nan",
        "zh-xiang",
    ];
    if value.len() > 255 {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    if GRANDFATHERED.contains(&lower.as_str()) {
        return true;
    }
    let parts = value.split('-').collect::<Vec<_>>();
    if parts.iter().any(|part| part.is_empty()) {
        return false;
    }
    if parts
        .first()
        .is_some_and(|part| part.eq_ignore_ascii_case("x"))
    {
        return parts.len() > 1
            && parts[1..].iter().all(|part| {
                (1..=8).contains(&part.len())
                    && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
            });
    }
    let Some(language) = parts.first() else {
        return false;
    };
    if !(2..=8).contains(&language.len())
        || !language.bytes().all(|byte| byte.is_ascii_alphabetic())
    {
        return false;
    }
    let mut index = 1;
    if language.len() <= 3 {
        let mut extlangs = 0;
        while extlangs < 3
            && parts.get(index).is_some_and(|part| {
                part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_alphabetic())
            })
        {
            index += 1;
            extlangs += 1;
        }
    }
    if parts
        .get(index)
        .is_some_and(|part| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
    {
        index += 1;
    }
    if parts.get(index).is_some_and(|part| {
        (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_alphabetic()))
            || (part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) {
        index += 1;
    }
    let mut variants = HashSet::new();
    while parts.get(index).is_some_and(|part| {
        ((5..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
            || (part.len() == 4
                && part.as_bytes()[0].is_ascii_digit()
                && part.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    }) {
        if !variants.insert(parts[index].to_ascii_lowercase()) {
            return false;
        }
        index += 1;
    }
    let mut singletons = HashSet::new();
    while parts.get(index).is_some_and(|part| {
        part.len() == 1
            && part.as_bytes()[0].is_ascii_alphanumeric()
            && !part.eq_ignore_ascii_case("x")
    }) {
        let singleton = parts[index].to_ascii_lowercase();
        if !singletons.insert(singleton) {
            return false;
        }
        index += 1;
        let start = index;
        while parts.get(index).is_some_and(|part| {
            (2..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }) {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if parts
        .get(index)
        .is_some_and(|part| part.eq_ignore_ascii_case("x"))
    {
        index += 1;
        let start = index;
        while parts.get(index).is_some_and(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }) {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    index == parts.len()
}

fn validate_optional_text(value: Option<&str>, field: &str) -> Result<(), LyricsValidationError> {
    if let Some(value) = value {
        validate_text(value, field, false)?;
    }
    Ok(())
}

fn validate_text(
    value: &str,
    field: &str,
    allow_whitespace_only: bool,
) -> Result<(), LyricsValidationError> {
    if value.is_empty() || (!allow_whitespace_only && value.trim().is_empty()) {
        return Err(lyrics_error(format!("{field} must not be empty")));
    }
    if value.chars().any(char::is_control) {
        return Err(lyrics_error(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(())
}

fn lyrics_error(message: impl Into<String>) -> LyricsValidationError {
    LyricsValidationError(message.into())
}

fn deserialize_present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl PlaybackState {
    #[must_use]
    pub const fn is_playing(self) -> bool {
        matches!(self, Self::Playing)
    }

    /// Whether audio is playing or about to play. `Buffering` counts because a
    /// load always transitions into playback, so transport controls should
    /// treat it as active.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Playing | Self::Buffering)
    }
}

#[must_use]
pub fn format_duration(milliseconds: u64) -> String {
    let seconds = milliseconds / 1_000;
    let minutes = seconds / 60;
    let seconds = seconds % 60;
    if minutes >= 60 {
        format!("{}:{:02}:{seconds:02}", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_short_and_long_durations() {
        assert_eq!(format_duration(65_000), "1:05");
        assert_eq!(format_duration(3_661_000), "1:01:01");
    }

    #[test]
    fn derives_artist_and_title_from_filename() {
        let track = Track::from_path(
            TrackId::new(),
            "file:///music/Porter%20Robinson%20-%20Look%20at%20the%20Sky.flac",
            Path::new("/music/Porter Robinson - Look at the Sky.flac"),
        );
        assert_eq!(track.artist, "Porter Robinson");
        assert_eq!(track.title, "Look at the Sky");
    }

    #[test]
    fn sequential_and_repeat_one_have_distinct_end_behavior() {
        let first = TrackId::new();
        let second = TrackId::new();
        let mut queue = PlaybackQueue::with_seed(vec![first, second], Some(0), 7);

        assert_eq!(queue.on_end(PlaybackMode::RepeatOne), Some(first));
        assert_eq!(queue.next(PlaybackMode::RepeatOne), Some(second));
        assert_eq!(queue.on_end(PlaybackMode::Sequential), None);
    }

    #[test]
    fn append_keeps_duplicate_cursor_and_history() {
        let a = TrackId::new();
        let b = TrackId::new();
        let mut queue = PlaybackQueue::from_playlist(vec![(1, a), (2, b), (3, a)], 1);
        queue.select(2);
        let history = queue.history(10);
        let upcoming = queue.upcoming(PlaybackMode::Shuffle, 10);
        queue.append(&[b]);
        assert_eq!(queue.current_position(), Some(2));
        assert_eq!(queue.current_playlist_entry(), None);
        assert_eq!(queue.history(10), history);
        assert!(
            queue
                .upcoming(PlaybackMode::Shuffle, 10)
                .starts_with(&upcoming)
        );
        assert_eq!(queue.entries(), &[a, b, a, b]);
    }

    #[test]
    fn shuffle_visits_every_position_before_repeating() {
        let entries = vec![TrackId::new(), TrackId::new(), TrackId::new()];
        let mut queue = PlaybackQueue::with_seed(entries.clone(), Some(0), 19);
        let mut heard = vec![queue.current().expect("current track")];
        heard.push(queue.next(PlaybackMode::Shuffle).expect("second track"));
        heard.push(queue.next(PlaybackMode::Shuffle).expect("third track"));

        heard.sort_by_key(ToString::to_string);
        let mut expected = entries;
        expected.sort_by_key(ToString::to_string);
        assert_eq!(heard, expected);
    }

    #[test]
    fn starting_shuffle_after_sequential_progress_excludes_the_current_entry() {
        let entries = vec![TrackId::new(), TrackId::new(), TrackId::new()];
        let mut queue = PlaybackQueue::with_seed(entries, Some(0), 23);
        queue.next(PlaybackMode::Sequential).expect("second track");
        queue.restart_shuffle_cycle();

        let upcoming = queue.upcoming(PlaybackMode::Shuffle, 10);
        assert_eq!(upcoming.len(), 3);
        assert_eq!(
            upcoming
                .iter()
                .filter(|(position, _)| Some(*position) == queue.current_position())
                .count(),
            1
        );
    }

    #[test]
    fn shuffled_playlist_visits_every_occurrence_before_repeating() {
        let track = TrackId::new();
        let mut queue = PlaybackQueue::shuffled_playlist(vec![(1, track), (2, track), (3, track)]);
        let mut seen = vec![queue.current_playlist_entry().unwrap()];
        for _ in 0..2 {
            assert_eq!(queue.next(PlaybackMode::Shuffle), Some(track));
            seen.push(queue.current_playlist_entry().unwrap());
        }
        seen.sort_unstable();
        assert_eq!(seen, [1, 2, 3]);
        assert_eq!(PlaybackQueue::shuffled_playlist(vec![]).current(), None);
    }

    #[test]
    fn playlist_reorder_preserves_shuffle_history_for_identical_songs() {
        let track = TrackId::new();
        let mut queue = PlaybackQueue::from_playlist(vec![(1, track), (2, track)], 0);
        assert_eq!(queue.next(PlaybackMode::Shuffle), Some(track));
        assert_eq!(queue.current_position(), Some(1));
        assert!(queue.replace_playlist(vec![(2, track), (1, track)]));
        assert_eq!(queue.current_position(), Some(0));
        assert_eq!(queue.previous(PlaybackMode::Shuffle), Some(track));
        assert_eq!(queue.current_position(), Some(1));
    }

    #[test]
    fn queue_positions_preserve_duplicate_playlist_entries() {
        let duplicate = TrackId::new();
        let last = TrackId::new();
        let mut queue = PlaybackQueue::with_seed(vec![duplicate, duplicate, last], Some(1), 3);

        assert_eq!(
            queue.upcoming(PlaybackMode::Sequential, 10),
            vec![(1, duplicate), (2, last)]
        );
        assert_eq!(queue.previous(PlaybackMode::Sequential), Some(duplicate));
        assert_eq!(queue.current_position(), Some(0));
    }

    #[test]
    fn replace_preserves_existing_shuffle_order_across_reloads_and_additions() {
        let first = TrackId::new();
        let second = TrackId::new();
        let third = TrackId::new();
        let fourth = TrackId::new();
        let added = TrackId::new();
        let mut queue = PlaybackQueue::with_seed(vec![first, second, third, fourth], Some(0), 41);
        let initial_upcoming = queue.upcoming(PlaybackMode::Shuffle, 10);

        // Identical reload must be a no-op and keep the exact shuffle order.
        assert!(!queue.replace(vec![first, second, third, fourth], Some(first)));
        assert_eq!(queue.upcoming(PlaybackMode::Shuffle, 10), initial_upcoming);

        // Adding a track keeps the visible upcoming prefix completely unchanged
        // and queues the new track behind it in the same cycle.
        assert!(queue.replace(vec![first, second, third, fourth, added], Some(first)));
        let after_add = queue.upcoming(PlaybackMode::Shuffle, 10);
        assert_eq!(after_add.len(), 5);
        assert_eq!(&after_add[..4], initial_upcoming.as_slice());
        assert_eq!(after_add[4], (4, added));
    }

    #[test]
    fn select_keeps_remaining_shuffle_order_intact() {
        let entries: Vec<TrackId> = (0..5).map(|_| TrackId::new()).collect();
        let mut queue = PlaybackQueue::with_seed(entries, Some(0), 53);
        let before = queue.upcoming(PlaybackMode::Shuffle, 10);
        let chosen_pos = before[2].0;

        queue.select(chosen_pos);
        let after = queue.upcoming(PlaybackMode::Shuffle, 10);
        assert_eq!(after[0].0, chosen_pos);
        let remaining_before: Vec<usize> = before
            .iter()
            .skip(1)
            .map(|(pos, _)| *pos)
            .filter(|pos| *pos != chosen_pos)
            .collect();
        let remaining_after: Vec<usize> = after.iter().skip(1).map(|(pos, _)| *pos).collect();
        assert_eq!(remaining_after, remaining_before);

        // Selecting back and forth does not duplicate history entries.
        queue.select(0);
        queue.select(chosen_pos);
        assert_eq!(
            queue.previous(PlaybackMode::Shuffle),
            Some(queue.entries()[0])
        );
        assert_eq!(queue.previous(PlaybackMode::Shuffle), None);
    }

    #[test]
    fn shuffle_upcoming_never_empties_at_end_of_cycle() {
        let entries: Vec<TrackId> = (0..3).map(|_| TrackId::new()).collect();
        let mut queue = PlaybackQueue::with_seed(entries, Some(0), 71);
        let first = queue.current().expect("first");
        let second = queue.next(PlaybackMode::Shuffle).expect("second");
        let third = queue.next(PlaybackMode::Shuffle).expect("third");
        assert_ne!(first, second);
        assert_ne!(second, third);
        assert_ne!(first, third);

        // On the final track of the cycle, upcoming is already refilled for the
        // next cycle while previous() still walks back cleanly.
        let upcoming = queue.upcoming(PlaybackMode::Shuffle, 10);
        assert_eq!(upcoming.len(), 3);
        assert_eq!(upcoming[0].1, third);
        assert_eq!(queue.previous(PlaybackMode::Shuffle), Some(second));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn lyrics_validate_multi_track_overlap_and_respect_offset() {
        let lyrics = LyricsDocument {
            offset_ms: 100,
            media: Some(LyricsMedia {
                duration_ms: Some(5_000),
                fingerprints: Vec::new(),
            }),
            metadata: LyricsMetadata {
                title: Some("Test".to_owned()),
                ..LyricsMetadata::default()
            },
            tracks: vec![
                LyricTrack {
                    id: "main".to_owned(),
                    role: "main".to_owned(),
                    label: None,
                    language: Some("en".to_owned()),
                    direction: None,
                },
                LyricTrack {
                    id: "backing".to_owned(),
                    role: "background".to_owned(),
                    label: None,
                    language: Some("zh-Hans".to_owned()),
                    direction: None,
                },
            ],
            cues: vec![
                LyricCue {
                    id: "cue-1".to_owned(),
                    track_id: "main".to_owned(),
                    start_ms: 1_000,
                    end_ms: Some(2_000),
                    texts: vec![LyricText {
                        kind: "original".to_owned(),
                        language: None,
                        direction: None,
                        text: "First".to_owned(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "cue-2".to_owned(),
                    track_id: "backing".to_owned(),
                    start_ms: 1_500,
                    end_ms: Some(2_500),
                    texts: vec![LyricText {
                        kind: "original".to_owned(),
                        language: None,
                        direction: None,
                        text: "背景".to_owned(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "cue-3".to_owned(),
                    track_id: "main".to_owned(),
                    start_ms: 3_000,
                    end_ms: None,
                    texts: vec![
                        LyricText {
                            kind: "original".to_owned(),
                            language: None,
                            direction: None,
                            text: "Second".to_owned(),
                            segments: Vec::new(),
                        },
                        LyricText {
                            kind: "translation".to_owned(),
                            language: Some("zh-Hans".to_owned()),
                            direction: None,
                            text: "第二句".to_owned(),
                            segments: Vec::new(),
                        },
                    ],
                },
            ],
        };

        lyrics.validate().expect("valid lyrics");
        let content = LyricsContent::Timed(Box::new(lyrics.clone()));
        let expected = "First\n背景\nSecond";
        assert_eq!(
            content.plain_text(expected.len()).as_deref(),
            Some(expected)
        );
        assert!(content.plain_text(expected.len() - 1).is_none());
        assert_eq!(lyrics.active_cue_indices(1_099), [] as [usize; 0]);
        assert_eq!(lyrics.active_cue_indices(1_100), vec![0]);
        assert_eq!(lyrics.active_cue_indices(1_600), vec![0, 1]);
        assert_eq!(lyrics.active_cue_indices(2_200), vec![1]);
        assert_eq!(lyrics.active_cue_indices(3_100), vec![2]);

        let mut same_track_overlap = lyrics.clone();
        same_track_overlap.cues[1].track_id = "main".to_owned();
        assert!(same_track_overlap.validate().is_err());

        for doc in [&lyrics, &same_track_overlap] {
            let index_table = LyricIndex::new(doc);
            let timings = doc.cue_timings();
            for (index, span) in timings.iter().enumerate() {
                assert_eq!(Some(span.end_ms), doc.effective_cue_end_ms(index));
                for pos in [
                    span.start_ms - 1,
                    span.start_ms,
                    span.end_ms - 1,
                    span.end_ms,
                ] {
                    let active: Vec<_> = timings
                        .iter()
                        .enumerate()
                        .filter_map(|(i, t)| {
                            (t.start_ms..t.active_until_ms).contains(&pos).then_some(i)
                        })
                        .collect();
                    assert_eq!(active, doc.active_cue_indices(pos));
                    assert_eq!(index_table.active_cue_indices(pos), active);
                    let window = index_table.window(pos).unwrap();
                    let prev = timings
                        .iter()
                        .enumerate()
                        .filter_map(|(i, t)| {
                            (t.active_until_ms <= pos).then_some((t.active_until_ms, i))
                        })
                        .max()
                        .map(|(_, i)| i);
                    assert_eq!(window.prev, prev);
                    assert_eq!(
                        window.next,
                        (0..doc.cues.len()).find(|&i| doc.effective_cue_start_ms(i).unwrap() > pos)
                    );
                }
            }
        }

        let mut fingerprint_bound = lyrics;
        fingerprint_bound
            .media
            .as_mut()
            .expect("media binding")
            .fingerprints
            .push(LyricsFingerprint {
                algorithm: "wavora-pcm-signature-v1".to_owned(),
                value: "ab".repeat(32),
            });
        assert!(
            fingerprint_bound
                .validate_media_binding(5_000, Some(&"ab".repeat(32)))
                .is_ok()
        );
        assert!(
            fingerprint_bound
                .validate_media_binding(5_000, Some(&"cd".repeat(32)))
                .is_err()
        );
        assert!(
            fingerprint_bound
                .validate_media_binding(8_000, Some(&"ab".repeat(32)))
                .is_err()
        );
    }

    #[test]
    fn language_tags_cover_scripts_extensions_private_use_and_grandfathered_tags() {
        assert!(is_language_tag("zh-Hans-CN"));
        assert!(is_language_tag("zh-cmn-Hans-CN"));
        assert!(is_language_tag("en-US-u-ca-gregory"));
        assert!(is_language_tag("x-wavora-test"));
        assert!(is_language_tag("i-klingon"));
        assert!(!is_language_tag("en_US"));
        assert!(!is_language_tag("en-u"));
        assert!(!is_language_tag("sl-rozaj-rozaj"));
    }

    #[test]
    fn playback_speed_cycles_and_has_monotonic_rates() {
        let mut s = PlaybackSpeed::NORMAL;
        for _ in 0..PlaybackSpeed::ALL.len() {
            let next = s.next();
            assert_eq!(next.previous(), s);
            s = next;
        }
        assert_eq!(s, PlaybackSpeed::NORMAL);
        assert!(PlaybackSpeed::NORMAL.is_normal());
        assert!(!PlaybackSpeed::DOUBLE.is_normal());
        assert_eq!(PlaybackSpeed::HALF.to_string(), "0.5×");
        assert_eq!(PlaybackSpeed::DOUBLE.to_string(), "2×");
        for pair in PlaybackSpeed::ALL.windows(2) {
            assert!(pair[0].as_f32() < pair[1].as_f32());
        }
    }

    #[test]
    fn playback_queue_tracks_played_history_across_skips_and_replays() {
        let t1 = TrackId(Uuid::from_u128(1));
        let t2 = TrackId(Uuid::from_u128(2));
        let t3 = TrackId(Uuid::from_u128(3));
        let t4 = TrackId(Uuid::from_u128(4));
        let mut queue = PlaybackQueue::with_seed(vec![t1, t2, t3, t4], Some(0), 42);
        assert_eq!(queue.history(10), [] as [(usize, TrackId); 0]);

        // Skipping forward keeps skipped tracks in history, most recent first.
        assert_eq!(queue.next(PlaybackMode::Sequential), Some(t2));
        assert_eq!(queue.history(10), vec![(0, t1)]);

        assert_eq!(queue.select(3), Some(t4));
        assert_eq!(queue.history(10), vec![(1, t2), (0, t1)]);

        // Replaying a track from history moves the current one into history
        // and removes the replayed track from history while it is active.
        assert_eq!(queue.select(0), Some(t1));
        assert_eq!(queue.history(10), vec![(3, t4), (1, t2)]);

        // Updating queue entries preserves surviving history indices.
        assert!(queue.replace(vec![t1, t4], Some(t1)));
        assert_eq!(queue.history(10), vec![(1, t4)]);
    }

    #[test]
    fn resolve_lyric_window_applies_offset_uniformly_across_active_and_gap_states() {
        let doc = LyricsDocument {
            offset_ms: 500,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![
                LyricCue {
                    id: "c1".into(),
                    track_id: "main".into(),
                    start_ms: 1_000,
                    end_ms: Some(3_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Line 1".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "c2".into(),
                    track_id: "main".into(),
                    start_ms: 5_000,
                    end_ms: Some(7_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Line 2".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        };

        // Effective cues are [1500..3500) and [5500..7500).
        // Before first cue (at 1000 ms): next = 0, eta = 0.5s.
        let before = doc.resolve_lyric_window(1_000).expect("window");
        assert_eq!(before.prev, None);
        assert_eq!(before.current, None);
        assert_eq!(before.next, Some(0));
        assert!((before.next_eta_sec - 0.5).abs() < 1e-4);

        // Midpoint of first cue (at 2500 ms): progress = 0.5, age = 1.0s, next = 1, eta = 3.0s.
        let mid = doc.resolve_lyric_window(2_500).expect("window");
        assert_eq!(mid.prev, None);
        assert_eq!(mid.current, Some(0));
        assert_eq!(mid.next, Some(1));
        assert!((mid.current_progress - 0.5).abs() < 1e-4);
        assert!((mid.current_age_sec - 1.0).abs() < 1e-4);
        assert!((mid.next_eta_sec - 3.0).abs() < 1e-4);

        // Gap between cues (at 4500 ms): prev = 0 (age 1.0s), current = None, next = 1 (eta 1.0s).
        let gap = doc.resolve_lyric_window(4_500).expect("window");
        assert_eq!(gap.prev, Some(0));
        assert_eq!(gap.current, None);
        assert_eq!(gap.next, Some(1));
        assert!((gap.prev_age_sec - 1.0).abs() < 1e-4);
        assert!((gap.next_eta_sec - 1.0).abs() < 1e-4);

        // After final cue (at 8500 ms): prev = 1 (age 1.0s), current = None, next = None.
        let after = doc.resolve_lyric_window(8_500).expect("window");
        assert_eq!(after.prev, Some(1));
        assert_eq!(after.current, None);
        assert_eq!(after.next, None);
        assert!((after.prev_age_sec - 1.0).abs() < 1e-4);
    }

    #[test]
    fn open_ended_final_cue_expires_via_effective_end_and_transitions_to_prev() {
        let doc = LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![
                LyricTrack {
                    id: "main".into(),
                    role: "main".into(),
                    label: None,
                    language: None,
                    direction: None,
                },
                LyricTrack {
                    id: "bg".into(),
                    role: "background".into(),
                    label: None,
                    language: None,
                    direction: None,
                },
            ],
            cues: vec![
                // Open-ended main cue followed by a background cue on another track,
                // then the next main cue at 6000 ms.
                LyricCue {
                    id: "m1".into(),
                    track_id: "main".into(),
                    start_ms: 1_000,
                    end_ms: None,
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Lead 1".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "b1".into(),
                    track_id: "bg".into(),
                    start_ms: 2_000,
                    end_ms: Some(3_500),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Backing".into(),
                        segments: Vec::new(),
                    }],
                },
                // Final cue with omitted end_ms -> falls back to start + 4000 ms (10_000 ms).
                LyricCue {
                    id: "m2".into(),
                    track_id: "main".into(),
                    start_ms: 6_000,
                    end_ms: None,
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Final line".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        };

        // Main cue 0 must NOT be truncated by intervening bg cue at 2000 ms;
        // its effective end is the next main cue at 6000 ms.
        assert_eq!(doc.effective_cue_end_ms(0), Some(6_000));
        assert_eq!(doc.active_cue_indices(2_500), vec![0, 1]);
        assert_eq!(doc.active_cue_indices(4_500), vec![0]);

        // Final cue (index 2) is active during [6000, 10000) and expires at 10000 ms.
        assert_eq!(doc.effective_cue_end_ms(2), Some(10_000));
        assert_eq!(doc.active_cue_indices(9_999), vec![2]);
        assert_eq!(doc.active_cue_indices(10_000), Vec::<usize>::new());

        let after_final = doc.resolve_lyric_window(11_200).expect("window");
        assert_eq!(after_final.prev, Some(2));
        assert_eq!(after_final.current, None);
        assert_eq!(after_final.next, None);
        assert!((after_final.prev_age_sec - 1.2).abs() < 1e-4);
    }

    #[test]
    fn open_ended_cue_with_timed_segments_uses_latest_segment_end() {
        let doc = LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![LyricCue {
                id: "c1".into(),
                track_id: "main".into(),
                start_ms: 10_000,
                end_ms: None,
                texts: vec![LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: "Hello world".into(),
                    segments: vec![
                        LyricSegment {
                            start_ms: 10_000,
                            end_ms: 11_000,
                            text: "Hello ".into(),
                        },
                        LyricSegment {
                            start_ms: 11_000,
                            end_ms: 12_500,
                            text: "world".into(),
                        },
                    ],
                }],
            }],
        };

        assert_eq!(doc.effective_cue_end_ms(0), Some(12_500));
        assert_eq!(doc.active_cue_indices(12_499), vec![0]);
        assert_eq!(doc.active_cue_indices(12_500), Vec::<usize>::new());
        let after = doc.resolve_lyric_window(13_000).expect("window");
        assert_eq!(after.prev, Some(0));
        assert_eq!(after.current, None);
        assert!((after.prev_age_sec - 0.5).abs() < 1e-4);
    }

    #[test]
    fn resolve_lyric_window_handles_overlapping_multitrack_cues_without_stale_prev_or_next() {
        let doc = LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![
                LyricTrack {
                    id: "main".into(),
                    role: "main".into(),
                    label: None,
                    language: None,
                    direction: None,
                },
                LyricTrack {
                    id: "bg".into(),
                    role: "background".into(),
                    label: None,
                    language: None,
                    direction: None,
                },
            ],
            cues: vec![
                LyricCue {
                    id: "m1".into(),
                    track_id: "main".into(),
                    start_ms: 1_000,
                    end_ms: Some(5_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Long lead".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "b1".into(),
                    track_id: "bg".into(),
                    start_ms: 2_000,
                    end_ms: Some(3_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Short echo".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        };

        // At 4000 ms: lead (0) is still active, bg (1) already ended at 3000 ms.
        // `next` must be None (never the already-ended bg cue), and `prev` is bg (1).
        let during_lead = doc.resolve_lyric_window(4_000).expect("window");
        assert_eq!(during_lead.current, Some(0));
        assert_eq!(during_lead.prev, Some(1));
        assert_eq!(during_lead.next, None);

        // At 5500 ms: lead (0) just ended at 5000 ms (more recent than bg's 3000 ms).
        // `prev` must be lead (0) with prev_age_sec = 0.5s, NOT stale bg (1).
        let after_lead = doc.resolve_lyric_window(5_500).expect("window");
        assert_eq!(after_lead.current, None);
        assert_eq!(after_lead.prev, Some(0));
        assert_eq!(after_lead.next, None);
        assert!((after_lead.prev_age_sec - 0.5).abs() < 1e-4);
        assert!((after_lead.prev_duration_sec - 4.0).abs() < 1e-4);
    }

    #[test]
    fn lyric_window_reports_active_durations_same_track_handoff_and_lookahead() {
        let doc = LyricsDocument {
            offset_ms: 0,
            media: None,
            metadata: LyricsMetadata::default(),
            tracks: vec![LyricTrack {
                id: "main".into(),
                role: "main".into(),
                label: None,
                language: None,
                direction: None,
            }],
            cues: vec![
                // Explicit end overlaps cue 1: active_until_ms = 2000 (duration 2.0s).
                LyricCue {
                    id: "c0".into(),
                    track_id: "main".into(),
                    start_ms: 0,
                    end_ms: Some(4_000),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Overlap 0".into(),
                        segments: Vec::new(),
                    }],
                },
                // Rapid 250 ms cue [2000..2250).
                LyricCue {
                    id: "c1".into(),
                    track_id: "main".into(),
                    start_ms: 2_000,
                    end_ms: Some(2_250),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Fast 1".into(),
                        segments: Vec::new(),
                    }],
                },
                // Zero-span marker at 2250 ms must be skipped by next/lookahead.
                LyricCue {
                    id: "c2_zero".into(),
                    track_id: "main".into(),
                    start_ms: 2_250,
                    end_ms: Some(2_250),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: String::new(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "c3".into(),
                    track_id: "main".into(),
                    start_ms: 2_250,
                    end_ms: Some(2_500),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Fast 3".into(),
                        segments: Vec::new(),
                    }],
                },
                LyricCue {
                    id: "c4".into(),
                    track_id: "main".into(),
                    start_ms: 2_500,
                    end_ms: Some(2_800),
                    texts: vec![LyricText {
                        kind: "original".into(),
                        language: None,
                        direction: None,
                        text: "Fast 4".into(),
                        segments: Vec::new(),
                    }],
                },
            ],
        };

        let index = LyricIndex::new(&doc);
        // At 2100 ms: c0 deactivated at 2000 ms (prev_age = 0.1s, prev_dur = 2.0s),
        // c1 is current (dur = 0.25s), c3 is next (skipping zero-span c2_zero).
        let w = index.window(2_100).expect("window");
        assert_eq!(w.prev, Some(0));
        assert_eq!(w.current, Some(1));
        assert_eq!(w.next, Some(3));
        assert!((w.prev_age_sec - 0.1).abs() < 1e-4);
        assert!((w.prev_duration_sec - 2.0).abs() < 1e-4);
        assert!((w.current_duration_sec - 0.25).abs() < 1e-4);
        assert!((w.next_duration_sec - 0.25).abs() < 1e-4);
        assert_eq!(index.lookahead_after(w.next, 2), vec![4]);
    }
}
