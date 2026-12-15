//! Transport and audio-event handling: play/seek/volume/mode, and
/// the audio worker event stream.
use super::*;

impl App {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(crate) fn handle_audio_event(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::Position {
                position_ms,
                duration_ms,
            } => {
                self.position_ms = position_ms;
                if duration_ms > 0 {
                    self.duration_ms = duration_ms;
                }
                self.seek_ratio = if self.duration_ms == 0 {
                    0.0
                } else {
                    (self.position_ms as f64 / self.duration_ms as f64) as f32
                };
            }
            AudioEvent::State(state) => {
                if self.playback_state != state {
                    self.playback_state = state;
                    self.transport_changed = true;
                }
            }
            AudioEvent::Analysis(features) => self.audio_features = features,
            AudioEvent::EndOfStream => self.advance_after_end(),
            AudioEvent::Error(error) => {
                // A decode/load failure stops the transport outright; a
                // failed seek leaves playback untouched.
                if !matches!(error, AudioError::Seek(_)) {
                    self.playback_state = PlaybackState::Stopped;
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

    pub fn play_queue_position(&mut self, position: usize) {
        if let Some(track_id) = self.playback_queue.select(position) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        }
    }

    /// Plays one library track by identity, seeding the queue with the whole
    /// library exactly as [`App::play_index`] does.
    ///
    /// The row menus name a track, not a library position, so this resolves
    /// through `track_index` and reuses the library queue shape instead of
    /// duplicating the `play_index` body at every call site.
    pub fn play_library_track(&mut self, track_id: TrackId) {
        let Some(&index) = self.track_index.get(&track_id) else {
            return;
        };
        self.play_index(index);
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
        // Resolve through the id→index map the app already maintains for
        // exactly this reason: a linear scan here ran on every play, next,
        // previous, and end-of-stream, and a five-digit library made each one
        // a whole-library walk on the input path.
        let Some(&index) = self.track_index.get(&track_id) else {
            return;
        };
        let track = &self.tracks[index];
        let uri = track.uri.clone();
        if let Some(path) = file_uri_to_path(&uri)
            && !path.exists()
        {
            self.mark_track_unavailable(track_id);
            self.playback_state = PlaybackState::Stopped;
            self.transport_changed = true;
            self.set_toast(
                format!(
                    "{}: {}",
                    text(self.language, Key::PlaybackFailed),
                    path.display()
                ),
                true,
            );
            return;
        }
        let duration_ms = track.duration_ms;
        self.current_index = Some(index);
        self.position_ms = 0;
        self.duration_ms = duration_ms;
        self.seek_ratio = 0.0;
        self.playback_state = PlaybackState::Buffering;
        self.transport_changed = true;
        self.audio.load(uri.clone());
        self.loaded_uri = Some(uri.clone());
        self.refresh_current_lyrics();
        if let Err(error) = self.catalog.record_played(track_id) {
            self.set_toast(format!("Could not update playback history: {error}"), true);
        } else {
            self.refresh_recent();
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
            self.play_index(index);
            return;
        }
        if self.playback_state.is_active() {
            self.audio.pause();
        } else {
            self.audio.play();
        }
    }

    pub fn next(&mut self) {
        if let Some(track_id) = self.playback_queue.next(self.playback_mode) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        }
    }

    pub fn previous(&mut self) {
        if self.position_ms > 4_000 {
            self.position_ms = 0;
            self.seek_ratio = 0.0;
            self.transport_changed = true;
            self.audio.seek(0);
            return;
        }
        if let Some(track_id) = self.playback_queue.previous(self.playback_mode) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        } else {
            self.position_ms = 0;
            self.seek_ratio = 0.0;
            self.transport_changed = true;
            self.audio.seek(0);
        }
    }

    pub(crate) fn advance_after_end(&mut self) {
        if let Some(track_id) = self.playback_queue.on_end(self.playback_mode) {
            self.derived.invalidate_queue();
            self.play_track(track_id);
        } else {
            self.playback_state = PlaybackState::Stopped;
            self.position_ms = self.duration_ms;
            self.seek_ratio = 1.0;
            self.transport_changed = true;
            // The worker's pipeline stays parked at end-of-stream; forget the
            // loaded URI so the next Play reloads the track from the start
            // instead of "playing" a finished pipeline.
            self.loaded_uri = None;
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn commit_seek(&self) {
        if self.duration_ms > 0 {
            let position = (f64::from(self.seek_ratio) * self.duration_ms as f64) as u64;
            self.audio.seek(position);
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn seek_to_ms(&mut self, target_ms: u64) {
        if self.duration_ms > 0 {
            let position = target_ms.min(self.duration_ms);
            self.position_ms = position;
            self.seek_ratio = (position as f32 / self.duration_ms as f32).clamp(0.0, 1.0);
            self.transport_changed = true;
            self.audio.seek(position);
        }
    }

    pub fn apply_volume(&mut self) {
        self.volume = self.volume.clamp(0.0, 1.0);
        if self.volume > 0.02 {
            self.last_audible_volume = self.volume;
        }
        self.audio.set_volume(self.volume);
        self.config.volume = self.volume;
        self.mark_persistence_dirty();
    }

    pub fn apply_volume_with_feedback(&mut self) {
        self.apply_volume();
        // While a track is loaded, the music itself is immediate level
        // feedback. Opening a second output pipeline here can pre-empt the
        // primary stream on exclusive or fallback audio backends.
        if self.loaded_uri.is_none() {
            self.audio.preview_volume(self.volume);
        }
    }

    pub fn toggle_mute(&mut self) {
        if self.volume <= 0.001 {
            self.volume = self.last_audible_volume.max(0.05);
        } else {
            self.last_audible_volume = self.volume;
            self.volume = 0.0;
        }
        self.apply_volume_with_feedback();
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
            self.playback_speed = speed;
            self.audio.set_speed(speed.as_f32());
            self.config.playback_speed = speed;
            self.playback_speed_toast = Some((speed, Instant::now()));
            self.request_animation_frame();
            self.mark_persistence_dirty();
        }
    }

    /// The track under the playhead, if any.
    #[must_use]
    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|index| self.tracks.get(index))
    }
}
