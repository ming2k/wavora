//! Transport and audio-event handling: play/seek/volume/mode, and
//! the audio worker event stream.

use super::*;
use wavora_domain::SkipDirection;

/// An immutable sample of the transport clock, independent of lyric offsets
/// and uncommitted pointer previews.
///
/// Separates the authoritative hardware position anchor (`position_ms`,
/// `position_synced_at`, `advancing`) from the monotonic display floor
/// (`floor_ms`) so minor backward poll jitter is absorbed without ratcheting
/// the hardware anchor forward (ADR-0027 `INV-SYNC-07`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportClock {
    position_ms: u64,
    position_synced_at: Instant,
    duration_ms: u64,
    playback_state: PlaybackState,
    playback_speed: PlaybackSpeed,
    advancing: bool,
    floor_ms: u64,
}

impl TransportClock {
    /// Display-rate interpolated raw transport playhead in milliseconds (before
    /// applying user `av_sync_offset_ms`). Used internally for hardware clock
    /// re-anchoring and jitter absorption.
    #[must_use]
    pub fn position_ms(&self) -> u64 {
        self.position_ms_at(Instant::now())
    }

    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub(crate) fn position_ms_at(&self, now: Instant) -> u64 {
        if self.playback_state != PlaybackState::Playing {
            return self.position_ms;
        }
        let candidate = if self.advancing {
            let elapsed_secs = now
                .saturating_duration_since(self.position_synced_at)
                .as_secs_f64();
            let scaled_ms =
                (elapsed_secs * 1000.0 * f64::from(self.playback_speed.as_f32())).round();
            let extra_ms = (scaled_ms.max(0.0) as u64).min(App::MAX_SMOOTH_EXTRAPOLATION_MS);
            self.position_ms.saturating_add(extra_ms)
        } else {
            self.position_ms
        };
        let pos = candidate.max(self.floor_ms);
        if self.duration_ms > 0 {
            pos.min(self.duration_ms)
        } else {
            pos
        }
    }
}

impl App {
    /// Bound extrapolation between output polls if the audio pipeline stalls.
    pub(super) const MAX_SMOOTH_EXTRAPOLATION_MS: u64 = 250;

    /// Maximum backward jitter (ms) absorbed in `clock_floor_ms` when a
    /// hardware poll arrives slightly behind display-rate extrapolation during
    /// steady playback, while still honoring real backward seeks immediately.
    pub(super) const BACKWARD_JITTER_GUARD_MS: u64 = 40;

    #[must_use]
    pub fn transport_clock(&self) -> TransportClock {
        TransportClock {
            position_ms: self.position_ms,
            position_synced_at: self.position_synced_at,
            duration_ms: self.duration_ms,
            playback_state: self.playback_state,
            playback_speed: self.playback_speed,
            advancing: self.clock_advancing,
            floor_ms: self.clock_floor_ms,
        }
    }

    pub(crate) fn raw_smooth_position_ms(&self) -> u64 {
        self.transport_clock().position_ms()
    }

    #[cfg(test)]
    pub(crate) fn raw_smooth_position_ms_at(&self, now: Instant) -> u64 {
        self.transport_clock().position_ms_at(now)
    }

    /// Commits a hardware position poll at `now`, keeping `self.position_ms`
    /// locked to hardware truth while absorbing minor backward extrapolation
    /// jitter in `self.clock_floor_ms` (ADR-0027 `INV-SYNC-07`).
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn apply_audio_position(
        &mut self,
        position_ms: u64,
        duration_ms: u64,
        now: Instant,
    ) {
        let displayed_before = self.transport_clock().position_ms_at(now);
        let prev_anchor = self.position_ms;
        let playing = self.playback_state == PlaybackState::Playing;

        let (next_advancing, next_floor) = if !playing {
            (false, position_ms)
        } else if position_ms > prev_anchor {
            (true, displayed_before.max(position_ms))
        } else if position_ms == prev_anchor {
            // Stationary hardware poll (preroll, sink-latency drain, or buffer
            // stall): stop wall-clock extrapolation without ever letting the
            // display clock jump backward below what was already shown.
            (false, displayed_before.max(position_ms))
        } else if prev_anchor.saturating_sub(position_ms) <= Self::BACKWARD_JITTER_GUARD_MS {
            (false, displayed_before.max(position_ms))
        } else {
            // Genuine backward seek (> BACKWARD_JITTER_GUARD_MS): honor immediately.
            (false, position_ms)
        };

        self.position_ms = position_ms;
        self.position_synced_at = now;
        self.clock_advancing = next_advancing;
        self.clock_floor_ms = next_floor;
        if duration_ms > 0 {
            self.duration_ms = duration_ms;
        }
        self.seek_ratio = if self.duration_ms == 0 {
            0.0
        } else {
            (self.position_ms as f64 / self.duration_ms as f64) as f32
        };
    }

    /// Selection and timeline generations. A seek changes only the latter.
    #[must_use]
    pub const fn transport_epochs(&self) -> (u64, u64) {
        (self.load_epoch, self.position_epoch)
    }

    #[must_use]
    pub fn can_seek(&self) -> bool {
        self.loaded_uri.is_some() && self.duration_ms > 0 && self.current_track().is_some()
    }

    #[must_use]
    pub fn can_skip(&self, direction: SkipDirection) -> bool {
        self.playback_queue.can_skip(self.playback_mode, direction)
    }

    /// Preserve transport state on explicit queue navigation. An inactive
    /// selection loads lazily on Play, so browsing cannot start audio or
    /// record a play in history.
    pub fn skip_track(&mut self, direction: SkipDirection) {
        let Some(id) = self.select_adjacent(direction) else {
            return;
        };
        if self.playback_state.is_active() {
            self.play_track(id);
        } else if let Some(&index) = self.track_index.get(&id) {
            let state = self.playback_state;
            self.stop_playback();
            self.playback_state = state;
            self.current_index = Some(index);
            self.duration_ms = self.tracks[index].duration_ms;
            self.request_playback_io(false);
        }
    }

    fn select_adjacent(&mut self, direction: SkipDirection) -> Option<TrackId> {
        let id = match direction {
            SkipDirection::Next => self.playback_queue.next(self.playback_mode),
            SkipDirection::Previous => self.playback_queue.previous(self.playback_mode),
        }?;
        self.derived.invalidate_queue();
        Some(id)
    }

    pub fn stop_playback(&mut self) {
        self.load_epoch = self.audio.stop();
        self.position_epoch = self.load_epoch;
        self.loaded_uri = None;
        self.continuation = None;
        self.diagnostics = None;
        self.audio_features = AudioFeatures::default();
        self.timeline_drag = TimelineDrag::Cancelled;
        self.playback_state = PlaybackState::Stopped;
        self.position_ms = 0;
        self.clock_floor_ms = 0;
        self.clock_advancing = false;
        self.position_synced_at = Instant::now();
        self.seek_ratio = 0.0;
        self.transport_changed = true;
    }

    pub fn play(&mut self) {
        if !self.playback_state.is_active() {
            self.resume_or_play_recent();
        }
    }

    pub fn pause(&self) {
        if self.playback_state.is_active() {
            self.audio.pause();
        }
    }

    #[must_use]
    pub fn playback_diagnostics(&self) -> Option<&wavora_media::PlaybackDiagnostics> {
        self.diagnostics.as_ref()
    }

    pub(crate) fn handle_audio_event(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::Diagnostics { epoch, snapshot } => {
                if epoch == self.position_epoch && self.diagnostics.as_ref() != Some(&snapshot) {
                    self.diagnostics = Some(snapshot);
                    self.transport_changed = true;
                }
            }
            AudioEvent::Position {
                position_ms,
                duration_ms,
                epoch,
            } => {
                if epoch != self.position_epoch {
                    return;
                }
                self.apply_audio_position(position_ms, duration_ms, Instant::now());
            }
            AudioEvent::State { epoch, state } => {
                // A queue selection can be parked paused without a pipeline.
                // Its teardown acknowledgement belongs to the discarded audio.
                if self.loaded_uri.is_none() || epoch < self.load_epoch {
                    return;
                }
                if state == PlaybackState::Playing
                    && self.playback_state == PlaybackState::Buffering
                {
                    self.request_playback_io(true);
                }
                if self.playback_state != state {
                    if state == PlaybackState::Paused {
                        let current = self.raw_smooth_position_ms();
                        self.position_ms = current;
                        self.clock_floor_ms = current;
                    } else {
                        self.clock_floor_ms = self.position_ms;
                    }
                    self.clock_advancing = false;
                    self.playback_state = state;
                    self.position_synced_at = Instant::now();
                    self.transport_changed = true;
                }
            }
            AudioEvent::Analysis { epoch, features } => {
                if epoch == self.position_epoch && self.audio.is_analysis_enabled() {
                    self.audio_features = features;
                }
            }
            AudioEvent::Continued { from, epoch } => {
                if from != self.position_epoch {
                    return;
                }
                if let Some((reserved, id)) = self.continuation.take()
                    && reserved == epoch
                    && self.playback_queue.peek_on_end(self.playback_mode) == Some(id)
                    && self.playback_queue.on_end(self.playback_mode) == Some(id)
                {
                    self.derived.invalidate_queue();
                    self.begin_track(id, Some(epoch));
                } else {
                    // A queue edit raced PCM already downstream. Discard it
                    // and resolve the edited successor through normal EOS.
                    let _ = self.audio.stop();
                    self.advance_after_end();
                }
            }
            AudioEvent::EndOfStream { epoch } => {
                if epoch == self.position_epoch && self.loaded_uri.is_some() {
                    self.advance_after_end();
                }
            }
            AudioEvent::Error { epoch, error } => {
                if epoch != 0 && epoch < self.load_epoch {
                    return;
                }
                if let AudioError::Open {
                    path,
                    missing: true,
                    ..
                } = &error
                    && let Some(track) = self.current_track()
                    && file_uri_to_path(&track.uri).as_ref() == Some(path)
                {
                    self.mark_track_unavailable(track.id);
                }
                // A decode/load failure stops the transport outright; a
                // failed seek leaves playback untouched.
                if !matches!(error, AudioError::Seek(_)) {
                    self.playback_state = PlaybackState::Stopped;
                    self.diagnostics = None;
                    self.timeline_drag = TimelineDrag::Cancelled;
                    self.loaded_uri = None;
                    self.transport_changed = true;
                }
                // Failures surface through the transient error toast: it is
                // the single notification channel and already carries every
                // other asynchronous failure.
                self.set_toast(
                    format!("{}: {error}", text(self.language, Key::PlaybackFailed)),
                    true,
                );
            }
        }
    }

    pub fn play_index(&mut self, index: usize) {
        let Some(track_id) = self.tracks.get(index).map(|track| track.id) else {
            return;
        };
        self.queue_source = QueueSource::Library;
        self.playback_queue = PlaybackQueue::new(
            self.tracks.iter().map(|track| track.id).collect(),
            Some(index),
        );
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    pub fn play_recent(&mut self, index: usize) {
        let Some(track_id) = self.recent.get(index).map(|track| track.id) else {
            return;
        };
        self.queue_source = QueueSource::Recent;
        self.playback_queue = PlaybackQueue::new(
            self.recent.iter().map(|track| track.id).collect(),
            Some(index),
        );
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    /// Deterministic track selection fixed for the user's current local day
    /// (unless manually refreshed via [`App::refresh_daily_mix`]).
    ///
    /// Playing tracks never mutates the daily mix, so "For you today" stays
    /// stable throughout the day.
    pub fn daily_mix(&mut self) -> &[TrackId] {
        let now = Instant::now();
        let should_check_day = self
            .daily_mix
            .checked_at
            .is_none_or(|checked| now.saturating_duration_since(checked) >= DAY_CHECK_INTERVAL);
        if should_check_day {
            let today = self.catalog.local_day_seed();
            self.daily_mix.checked_at = Some(now);
            if self.daily_mix.day != today {
                self.daily_mix.day = today;
                self.daily_mix.salt = self.catalog.daily_mix_salt(today).unwrap_or(0);
                self.derived.daily_mix_dirty = true;
            }
        }
        if self.derived.daily_mix_dirty {
            self.daily_mix.tracks = select_daily_mix(
                &self.tracks,
                DAILY_MIX_LIMIT,
                self.daily_mix.day,
                self.daily_mix.salt,
            );
            self.derived.daily_mix_dirty = false;
        }
        &self.daily_mix.tracks
    }

    /// Manually shuffles today's daily mix to a fresh deterministic batch and
    /// persists the salt for the current local day.
    pub fn refresh_daily_mix(&mut self) {
        if self.daily_mix.day == 0 {
            self.daily_mix.day = self.catalog.local_day_seed();
            self.daily_mix.checked_at = Some(Instant::now());
        }
        self.daily_mix.salt = self.daily_mix.salt.wrapping_add(1);
        let _ = self
            .catalog
            .set_daily_mix_salt(self.daily_mix.day, self.daily_mix.salt);
        self.derived.daily_mix_dirty = true;
    }

    /// Starts playing today's daily mix from `start`.
    pub fn play_daily_mix(&mut self, start: usize) {
        let tracks = self.daily_mix().to_vec();
        if tracks.is_empty() {
            return;
        }
        let start = start.min(tracks.len() - 1);
        let track_id = tracks[start];
        self.queue_source = QueueSource::DailyMix;
        self.playback_queue = PlaybackQueue::new(tracks, Some(start));
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    /// Starts playing the most-played track list from `index`.
    pub fn play_most_played(&mut self, index: usize) {
        let Some(track_id) = self.most_played.get(index).map(|entry| entry.track.id) else {
            return;
        };
        self.queue_source = QueueSource::MostPlayed;
        self.playback_queue = PlaybackQueue::new(
            self.most_played
                .iter()
                .map(|entry| entry.track.id)
                .collect(),
            Some(index),
        );
        self.derived.invalidate_queue();
        self.play_track(track_id);
    }

    /// Resumes the current track, or starts the most recent track (falling
    /// back to the first library track when there is no history yet).
    pub fn resume_or_play_recent(&mut self) {
        if self.current_track().is_some() {
            self.toggle_playback();
        } else if !self.recent.is_empty() {
            self.play_recent(0);
        } else if !self.tracks.is_empty() {
            self.play_index(0);
        }
    }

    pub fn play_queue_position(&mut self, position: usize) {
        if let Some(track_id) = self.playback_queue.select(position) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        }
    }

    pub fn play_random(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        self.playback_mode = PlaybackMode::Shuffle;
        self.config.playback_mode = PlaybackMode::Shuffle;
        self.mark_persistence_dirty();
        self.queue_source = QueueSource::Library;
        self.playback_queue =
            PlaybackQueue::new(self.tracks.iter().map(|track| track.id).collect(), None);
        self.playback_queue.restart_shuffle_cycle();
        if let Some(track_id) = self.playback_queue.next(PlaybackMode::Shuffle) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        }
    }

    pub(crate) fn play_track(&mut self, track_id: TrackId) {
        self.begin_track(track_id, None);
    }

    pub(super) fn reserve_next(&mut self) {
        self.continuation = None;
        if self.loaded_uri.is_none() {
            return;
        }
        let next = self
            .playback_queue
            .peek_on_end(self.playback_mode)
            .and_then(|id| {
                self.track_index
                    .get(&id)
                    .map(|&i| (id, self.tracks[i].uri.clone()))
            });
        let (id, uri) = next.unzip();
        let epoch = self.audio.prepare_next(self.position_epoch, uri);
        self.continuation = id.map(|id| (epoch, id));
    }

    fn begin_track(&mut self, track_id: TrackId, continued: Option<u64>) {
        // Resolve through the id→index map the app already maintains for
        // exactly this reason: a linear scan here ran on every play, next,
        // previous, and end-of-stream, and a five-digit library made each one
        // a whole-library walk on the input path.
        let Some(&index) = self.track_index.get(&track_id) else {
            return;
        };
        let track = &self.tracks[index];
        let uri = track.uri.clone();
        let duration_ms = track.duration_ms;
        self.audio_features = AudioFeatures::default();
        self.diagnostics = None;
        self.timeline_drag = TimelineDrag::Cancelled;
        self.current_index = Some(index);
        self.position_ms = 0;
        self.clock_floor_ms = 0;
        self.clock_advancing = continued.is_some();
        self.position_synced_at = Instant::now();
        self.duration_ms = duration_ms;
        self.seek_ratio = 0.0;
        self.playback_state = if continued.is_some() {
            PlaybackState::Playing
        } else {
            PlaybackState::Buffering
        };
        self.transport_changed = true;
        self.position_epoch = continued.unwrap_or_else(|| self.audio.load(uri.clone()));
        self.load_epoch = self.position_epoch;
        self.loaded_uri = Some(uri);
        self.reserve_next();
        if continued.is_some() {
            self.request_playback_io(true);
        } else {
            self.set_lyrics(None);
        }
    }

    /// Preview pointer edits until release. Keyboard adjustments commit immediately.
    pub fn edit_timeline(&mut self, ratio: f32) {
        if !self.pointer_left_down {
            self.seek_to_ratio(ratio);
        } else if self.duration_ms > 0 && !matches!(self.timeline_drag, TimelineDrag::Cancelled) {
            // A held slider can still emit changes after a track transition.
            self.timeline_drag = TimelineDrag::Preview(ratio.clamp(0.0, 1.0));
        }
    }

    #[must_use]
    pub fn timeline_position_ms(&self) -> u64 {
        match self.timeline_drag {
            TimelineDrag::Preview(ratio) => self.position_at_ratio(ratio),
            _ => self.position_ms,
        }
    }

    pub fn toggle_playback(&mut self) {
        let Some(index) = self.current_index else {
            if !self.tracks.is_empty() {
                self.play_index(0);
            }
            return;
        };
        let needs_load = self
            .tracks
            .get(index)
            .is_some_and(|track| self.loaded_uri.as_deref() != Some(track.uri.as_str()));
        if needs_load {
            let track_id = self.tracks[index].id;
            if self.playback_queue.current() == Some(track_id) {
                self.play_track(track_id);
            } else {
                self.play_index(index);
            }
            return;
        }
        if self.playback_state.is_active() {
            self.pause();
        } else {
            self.audio.play();
        }
    }

    pub fn next(&mut self) {
        if let Some(track_id) = self.select_adjacent(SkipDirection::Next) {
            self.play_track(track_id);
        }
    }

    pub fn previous(&mut self) {
        if self.position_ms > 4_000 {
            self.seek_to_ms(0);
            return;
        }
        if let Some(track_id) = self.select_adjacent(SkipDirection::Previous) {
            self.play_track(track_id);
        } else {
            self.seek_to_ms(0);
        }
    }

    pub(crate) fn advance_after_end(&mut self) {
        if let Some(track_id) = self.playback_queue.on_end(self.playback_mode) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        } else {
            // Retire the finished epoch before late output samples arrive.
            // Natural completion keeps the playhead at the end until replay.
            self.stop_playback();
            self.position_ms = self.duration_ms;
            self.clock_floor_ms = self.duration_ms;
            self.seek_ratio = 1.0;
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn position_at_ratio(&self, ratio: f32) -> u64 {
        (f64::from(ratio.clamp(0.0, 1.0)) * self.duration_ms as f64).round() as u64
    }

    pub fn seek_to_ratio(&mut self, ratio: f32) {
        if self.duration_ms > 0 {
            self.seek_to_ms(self.position_at_ratio(ratio));
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn seek_to_ms(&mut self, target_ms: u64) {
        let position = if self.duration_ms > 0 {
            target_ms.min(self.duration_ms)
        } else {
            target_ms
        };
        self.timeline_drag = TimelineDrag::Cancelled;
        self.position_ms = position;
        self.clock_floor_ms = position;
        self.clock_advancing = false;
        self.position_synced_at = Instant::now();
        self.seek_ratio = if self.duration_ms > 0 {
            (position as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.transport_changed = true;
        self.audio_features = AudioFeatures::default();
        self.position_epoch = self.audio.seek(position);
        self.reserve_next();
    }

    /// One percentage point per keyboard or wheel notch.
    pub const VOLUME_STEP: f32 = 0.01;

    pub fn apply_volume(&mut self) {
        self.volume = self.volume.clamp(0.0, 1.0);
        if !wavora_domain::volume_is_muted(self.volume) {
            self.last_audible_volume = self.volume;
        }
        self.audio.set_volume(self.volume);
        self.config.volume = self.volume;
        self.mark_persistence_dirty();
    }

    #[must_use]
    pub fn sound_enabled(&self, kind: SoundKind) -> bool {
        match kind {
            SoundKind::Volume => self.config.volume_preview,
            SoundKind::Fader => self.config.fader_preview,
        }
    }

    pub fn set_sound_enabled(&mut self, kind: SoundKind, enabled: bool) {
        match kind {
            SoundKind::Volume => self.config.volume_preview = enabled,
            SoundKind::Fader => self.config.fader_preview = enabled,
        }
        self.mark_persistence_dirty();
    }

    #[must_use]
    pub fn can_preview_sound(&self, kind: SoundKind) -> bool {
        self.sound_enabled(kind)
            && !wavora_domain::volume_is_muted(self.volume)
            && self.playback_state != PlaybackState::Buffering
    }

    pub fn apply_volume_with_feedback(&mut self) {
        let previous = self.config.volume;
        self.apply_volume();
        if self.can_preview_sound(SoundKind::Volume)
            && (previous - self.volume).abs() > f32::EPSILON
        {
            self.audio.preview_volume(self.volume);
        }
    }

    pub fn toggle_mute(&mut self) {
        if wavora_domain::volume_is_muted(self.volume) {
            self.volume = self.last_audible_volume;
        } else {
            self.last_audible_volume = self.volume;
            self.volume = 0.0;
        }
        self.apply_volume();
    }

    pub fn cycle_playback_mode(&mut self) {
        self.set_playback_mode(self.playback_mode.next());
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) {
        if self.playback_mode != mode {
            self.playback_mode = mode;
            if mode == PlaybackMode::Shuffle {
                self.playback_queue.restart_shuffle_cycle();
            }
            self.derived.invalidate_queue();
            self.reserve_next();
            self.config.playback_mode = mode;
            self.playback_mode_toast = Some((mode, Instant::now()));
            self.request_animation_frame();
            self.mark_persistence_dirty();
        }
    }

    pub fn cycle_playback_speed(&mut self) {
        self.set_playback_speed(self.playback_speed.next());
    }

    pub fn cycle_playback_speed_reverse(&mut self) {
        self.set_playback_speed(self.playback_speed.previous());
    }

    pub fn set_playback_speed(&mut self, speed: PlaybackSpeed) {
        if self.playback_speed != speed {
            // Re-anchor the audible clock before switching speed so the
            // already-elapsed interval is not retroactively rescaled.
            if self.playback_state == PlaybackState::Playing {
                let current = self.raw_smooth_position_ms();
                self.position_ms = current;
                self.clock_floor_ms = current;
                self.position_synced_at = Instant::now();
            }
            self.playback_speed = speed;
            self.audio.set_speed(speed.as_f32());
            self.config.playback_speed = speed;
            self.playback_speed_toast = Some((speed, Instant::now()));
            self.request_animation_frame();
            self.mark_persistence_dirty();
        }
    }

    /// Current signed A/V sync offset in milliseconds (`-500..=500`, ADR-0014 `INV-SYNC-06`).
    #[must_use]
    pub const fn av_sync_offset_ms(&self) -> i32 {
        self.config.av_sync_offset_ms
    }

    /// Live automatic audio output latency snapshot detected from `PipeWire`
    /// (transport/codec profile + auto-compensated ms), if available.
    #[must_use]
    pub fn output_latency_snapshot(&self) -> Option<wavora_media::OutputLatencySnapshot> {
        self.audio.output_latency_snapshot()
    }

    /// Updates the signed A/V sync offset (ms), propagating lock-free to the
    /// audio worker for VFX feature alignment and persisting to config.
    pub fn set_av_sync_offset_ms(&mut self, offset_ms: i32) {
        let clamped = offset_ms.clamp(
            crate::config::MIN_AV_SYNC_OFFSET_MS,
            crate::config::MAX_AV_SYNC_OFFSET_MS,
        );
        if self.config.av_sync_offset_ms != clamped {
            self.config.av_sync_offset_ms = clamped;
            self.audio.set_av_sync_offset_ms(clamped);
            self.transport_changed = true;
            self.mark_persistence_dirty();
            self.request_animation_frame();
        }
    }

    pub fn set_time_stretch_mode(&mut self, mode: TimeStretchMode) {
        if self.time_stretch_mode != mode {
            self.time_stretch_mode = mode;
            self.audio.set_stretch_mode(mode);
            self.config.time_stretch_mode = mode;
            self.mark_persistence_dirty();
        }
    }

    /// Replaces the active audio effects configuration, pushes it to the
    /// audio worker, and marks config persistence dirty when changed.
    pub fn set_audio_effects(&mut self, effects: AudioEffects) {
        let normalized = effects.normalized();
        if self.audio_effects != normalized {
            self.audio_effects = normalized;
            self.audio.set_effects(normalized);
            self.config.audio_effects = normalized;
            self.mark_persistence_dirty();
        }
    }

    pub fn set_eq_enabled(&mut self, enabled: bool) {
        let mut next = self.audio_effects;
        next.enabled = enabled;
        self.set_audio_effects(next);
    }

    pub fn apply_eq_preset(&mut self, preset: EqualizerPreset) {
        let mut next = self.audio_effects;
        next.equalizer.apply_preset(preset);
        if preset != EqualizerPreset::Flat {
            next.enabled = true;
        }
        self.set_audio_effects(next);
    }

    pub fn set_eq_band(&mut self, band: usize, gain_db: f32) {
        let mut next = self.audio_effects;
        next.equalizer.set_band(band, gain_db);
        if next
            .equalizer
            .bands_db
            .get(band)
            .is_some_and(|g| g.abs() >= 0.05)
        {
            next.enabled = true;
        }
        let prev_gain = self.audio_effects.equalizer.bands_db.get(band).copied();
        self.set_audio_effects(next);
        if let Some(actual) = self.audio_effects.equalizer.bands_db.get(band).copied()
            && prev_gain.is_none_or(|prev| (prev - actual).abs() >= 0.05)
        {
            self.preview_fader(actual.abs() < 0.05);
        }
    }

    pub fn set_eq_preamp(&mut self, preamp_db: f32) {
        let mut next = self.audio_effects;
        next.equalizer.set_preamp(preamp_db);
        if next.equalizer.preamp_db.abs() >= 0.05 {
            next.enabled = true;
        }
        let prev = self.audio_effects.equalizer.preamp_db;
        self.set_audio_effects(next);
        let actual = self.audio_effects.equalizer.preamp_db;
        if (prev - actual).abs() >= 0.05 {
            self.preview_fader(actual.abs() < 0.05);
        }
    }

    pub fn set_stereo_width(&mut self, width: f32) {
        let mut next = self.audio_effects;
        next.stereo_width = width;
        next = next.normalized();
        if !next.is_stereo_width_neutral() {
            next.enabled = true;
        }
        let prev = self.audio_effects.stereo_width;
        self.set_audio_effects(next);
        let actual = self.audio_effects.stereo_width;
        if (prev - actual).abs() >= 0.005 {
            self.preview_fader(self.audio_effects.is_stereo_width_neutral());
        }
    }

    fn preview_fader(&self, centered: bool) {
        if self.can_preview_sound(SoundKind::Fader) {
            self.audio.preview_fader(centered, self.volume);
        }
    }

    pub fn set_limiter_enabled(&mut self, enabled: bool) {
        let mut next = self.audio_effects;
        next.limiter = enabled;
        self.set_audio_effects(next);
    }

    pub fn reset_playback_and_effects(&mut self) {
        let defaults = AppConfig::default();
        self.volume = defaults.volume;
        self.apply_volume();
        self.set_playback_mode(defaults.playback_mode);
        self.set_playback_speed(defaults.playback_speed);
        self.set_time_stretch_mode(defaults.time_stretch_mode);
        self.set_audio_effects(defaults.audio_effects);
    }

    pub fn reset_audio_effects(&mut self) {
        self.set_audio_effects(AudioEffects::default());
    }

    /// The track under the playhead, if any.
    #[must_use]
    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|index| self.tracks.get(index))
    }
}

/// Deterministic, artist-diversified, favorite-aware daily mix selection.
///
/// Uses bounded top-K candidate pools (never sorting the full library) so
/// five-digit libraries stay fast, caps each primary artist to 2 tracks when
/// enough distinct artists exist, and blends up to ~1/3 user favorites with
/// the wider library while ordering the final mix by `(rank, index)`.
fn select_daily_mix(tracks: &[Track], count: usize, day: u64, salt: u64) -> Vec<TrackId> {
    const MAX_PER_ARTIST: usize = 2;

    if count == 0 || tracks.is_empty() {
        return Vec::new();
    }
    let pool_limit = count.saturating_mul(6).min(tracks.len());
    let fav_quota = count / 3;

    let mut fav_pool: Vec<(u64, usize)> = Vec::with_capacity(pool_limit + 1);
    let mut all_pool: Vec<(u64, usize)> = Vec::with_capacity(pool_limit + 1);

    for (index, track) in tracks.iter().enumerate() {
        let rank = daily_mix_rank(&track.uri, day, salt);
        push_bounded(&mut all_pool, (rank, index), pool_limit);
        if track.favorite && fav_quota > 0 {
            push_bounded(&mut fav_pool, (rank, index), pool_limit);
        }
    }

    let mut chosen: Vec<(u64, usize, TrackId)> = Vec::with_capacity(count);
    let mut seen_ids: HashSet<TrackId> = HashSet::with_capacity(count);
    let mut artist_counts: HashMap<String, usize> = HashMap::new();

    let try_add = |rank: u64,
                   index: usize,
                   enforce_cap: bool,
                   chosen: &mut Vec<(u64, usize, TrackId)>,
                   seen_ids: &mut HashSet<TrackId>,
                   artist_counts: &mut HashMap<String, usize>|
     -> bool {
        let track = &tracks[index];
        if seen_ids.contains(&track.id) {
            return false;
        }
        let artist_key = normalized_primary_artist(&track.artist);
        if enforce_cap
            && !artist_key.is_empty()
            && artist_counts.get(&artist_key).copied().unwrap_or(0) >= MAX_PER_ARTIST
        {
            return false;
        }
        seen_ids.insert(track.id);
        if !artist_key.is_empty() {
            *artist_counts.entry(artist_key).or_insert(0) += 1;
        }
        chosen.push((rank, index, track.id));
        true
    };

    // Pass 1: seed up to `fav_quota` favorites while respecting artist diversity.
    for &(rank, index) in &fav_pool {
        if chosen.len() >= fav_quota {
            break;
        }
        try_add(
            rank,
            index,
            true,
            &mut chosen,
            &mut seen_ids,
            &mut artist_counts,
        );
    }

    // Pass 2: fill remaining slots from the wider library with artist diversity.
    for &(rank, index) in &all_pool {
        if chosen.len() >= count {
            break;
        }
        try_add(
            rank,
            index,
            true,
            &mut chosen,
            &mut seen_ids,
            &mut artist_counts,
        );
    }

    // Pass 3: relax artist cap only if the library has too few distinct artists.
    if chosen.len() < count {
        for &(rank, index) in &all_pool {
            if chosen.len() >= count {
                break;
            }
            try_add(
                rank,
                index,
                false,
                &mut chosen,
                &mut seen_ids,
                &mut artist_counts,
            );
        }
    }

    // Interleave favorites and library tracks naturally by deterministic rank.
    chosen.sort_unstable_by_key(|&(rank, index, _)| (rank, index));
    chosen.into_iter().map(|(_, _, id)| id).collect()
}

fn push_bounded(pool: &mut Vec<(u64, usize)>, item: (u64, usize), limit: usize) {
    if pool.len() == limit && item >= pool[limit - 1] {
        return;
    }
    let pos = pool.partition_point(|&existing| existing < item);
    pool.insert(pos, item);
    if pool.len() > limit {
        pool.pop();
    }
}

fn normalized_primary_artist(artist: &str) -> String {
    let primary = artist.split(',').next().unwrap_or("").trim();
    if primary.is_empty() || primary.eq_ignore_ascii_case("Unknown artist") {
        String::new()
    } else {
        primary.to_lowercase()
    }
}

fn daily_mix_rank(uri: &str, day: u64, salt: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64
        ^ day.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ salt.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    for byte in uri.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    // SplitMix64 finalizer so consecutive days/salts spread uniformly.
    hash ^= hash >> 30;
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    hash ^= hash >> 27;
    hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
    hash ^ (hash >> 31)
}

#[cfg(test)]
mod daily_mix_tests {
    use super::*;
    use std::path::Path;

    fn sample_tracks(count: usize) -> Vec<Track> {
        (0..count)
            .map(|i| {
                let path = format!("/music/artist-{i}/track-{i:03}.flac");
                let mut track =
                    Track::from_path(TrackId::new(), format!("file://{path}"), Path::new(&path));
                track.artist = format!("Artist {i}");
                track
            })
            .collect()
    }

    #[test]
    fn daily_mix_is_stable_within_day_and_changes_across_days_or_refresh() {
        let tracks = sample_tracks(60);
        let first = select_daily_mix(&tracks, 20, 20_261_216, 0);
        let again = select_daily_mix(&tracks, 20, 20_261_216, 0);
        let refreshed = select_daily_mix(&tracks, 20, 20_261_216, 1);
        let next_day = select_daily_mix(&tracks, 20, 20_261_217, 0);

        assert_eq!(first.len(), 20);
        assert_eq!(first, again);
        assert_ne!(first, refreshed);
        assert_ne!(first, next_day);
    }

    #[test]
    fn daily_mix_enforces_artist_diversity_and_blends_favorites() {
        let mut tracks = Vec::new();
        // 30 tracks by one dominant artist + 30 tracks by distinct artists (6 favorited).
        for i in 0..30 {
            let path = format!("/music/dominant/track-{i:03}.flac");
            let mut track =
                Track::from_path(TrackId::new(), format!("file://{path}"), Path::new(&path));
            track.artist = "Dominant Artist".to_owned();
            tracks.push(track);
        }
        for i in 0..30 {
            let path = format!("/music/other-{i}/track-{i:03}.flac");
            let mut track =
                Track::from_path(TrackId::new(), format!("file://{path}"), Path::new(&path));
            track.artist = format!("Other Artist {i}");
            track.favorite = i < 6;
            tracks.push(track);
        }

        let mix = select_daily_mix(&tracks, 18, 20_261_216, 0);
        assert_eq!(mix.len(), 18);

        let by_id: HashMap<TrackId, &Track> = tracks.iter().map(|t| (t.id, t)).collect();
        let dominant_count = mix
            .iter()
            .filter(|id| by_id[id].artist == "Dominant Artist")
            .count();
        let favorite_count = mix.iter().filter(|id| by_id[id].favorite).count();

        assert!(
            dominant_count <= 2,
            "dominant artist should be capped at 2 tracks, got {dominant_count}"
        );
        assert_eq!(
            favorite_count, 6,
            "favorites quota (18/3 = 6) should be included"
        );
    }
}
