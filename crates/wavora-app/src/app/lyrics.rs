//! Sidecar lyrics: loading, active-cue resolution, and offset
use super::helpers::*;
/// adjustment.
use super::*;

impl App {
    #[must_use]
    pub fn lyrics(&self) -> Option<&LyricsDocument> {
        self.lyrics.as_ref()
    }

    #[must_use]
    pub fn lyrics_path(&self) -> Option<&Path> {
        self.lyrics_path.as_deref()
    }

    #[must_use]
    pub fn active_lyric_cues(&self) -> Vec<usize> {
        self.lyrics.as_ref().map_or_else(Vec::new, |lyrics| {
            lyrics.active_cue_indices(self.position_ms)
        })
    }

    pub fn refresh_current_lyrics(&mut self) {
        self.lyrics = None;
        self.lyrics_path = None;
        let Some((track_id, uri, duration_ms)) = self
            .current_track()
            .map(|track| (track.id, track.uri.clone(), track.duration_ms))
        else {
            return;
        };
        match load_sidecar_lyrics(&uri) {
            Ok(Some(loaded)) => {
                let needs_signature = loaded.document.media.as_ref().is_some_and(|media| {
                    media
                        .fingerprints
                        .iter()
                        .any(|fingerprint| fingerprint.algorithm == "wavora-pcm-signature-v1")
                });
                let signature = if needs_signature {
                    match self.catalog.audio_signature(track_id) {
                        Ok(Some(signature)) => Some(hex_bytes(&signature)),
                        Ok(None) => None,
                        Err(error) => {
                            self.set_toast(
                                format!(
                                    "{}: could not verify media binding: {error}",
                                    text(self.language, Key::LyricsLoadFailed)
                                ),
                                true,
                            );
                            return;
                        }
                    }
                } else {
                    None
                };
                if let Err(error) = loaded
                    .document
                    .validate_media_binding(duration_ms, signature.as_deref())
                {
                    self.set_toast(
                        format!("{}: {error}", text(self.language, Key::LyricsLoadFailed)),
                        true,
                    );
                    return;
                }
                self.lyrics = Some(loaded.document);
                self.lyrics_path = Some(loaded.path);
            }
            Ok(None) => {}
            Err(error) => self.set_toast(
                format!("{}: {error}", text(self.language, Key::LyricsLoadFailed)),
                true,
            ),
        }
    }

    pub fn update_lyrics_scroll(
        &mut self,
        active_top: Option<f32>,
        current_offset_y: f32,
        viewport_height: f32,
        is_centered: bool,
    ) {
        let delta = (current_offset_y - self.lyrics_scroll_current).abs();
        if delta > 3.0 {
            self.lyrics_scroll_current = current_offset_y;
            self.lyrics_scroll_target = current_offset_y;
            self.lyrics_user_scroll_until = Some(Instant::now() + Duration::from_secs(3));
        }

        if let Some(until) = self.lyrics_user_scroll_until
            && Instant::now() >= until
        {
            self.lyrics_user_scroll_until = None;
        }

        if self.lyrics_user_scroll_until.is_none() {
            if is_centered {
                self.lyrics_scroll_target = 0.0;
            } else if let Some(top) = active_top {
                self.lyrics_scroll_target = (top - (viewport_height * 0.36)).max(0.0);
            }

            let diff = self.lyrics_scroll_target - self.lyrics_scroll_current;
            if diff.abs() > 0.4 {
                self.lyrics_scroll_current += diff * 0.16;
            } else {
                self.lyrics_scroll_current = self.lyrics_scroll_target;
            }
        }
    }
}
