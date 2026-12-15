//! Persistence plumbing: dirty marking, path resolution, language,
/// and the save cycle.
use super::*;

impl App {
    #[must_use]
    pub fn config_path(&self) -> &Path {
        self.persistence_store.config_path()
    }

    #[must_use]
    pub fn state_path(&self) -> &Path {
        self.persistence_store.state_path()
    }

    #[must_use]
    pub fn user_data_path(&self) -> &Path {
        self.persistence_store.user_data_path()
    }

    #[must_use]
    pub fn catalog_path(&self) -> &Path {
        self.catalog.path()
    }

    pub fn set_language_preference(&mut self, preference: LanguagePreference) {
        if self.config.language != preference {
            self.config.language = preference;
            self.language = preference.resolve();
            self.mark_persistence_dirty();
        }
    }

    pub(crate) fn mark_persistence_dirty(&mut self) {
        self.dirty_persistence = true;
        self.persistence_save_due = Instant::now() + Duration::from_millis(350);
    }

    pub(crate) fn save_persistence(&mut self) {
        self.config.volume = self.volume;
        self.config.playback_mode = self.playback_mode;
        if self.preset_override.is_none() {
            self.config.visual_stage.subject.effect = self.visual_stage.subject.effect;
        }
        self.config.visual_stage.subject.enabled = self.visual_stage.subject.enabled;
        self.config.visual_stage.subject.tuning = self.visual_stage.subject.tuning;
        self.config
            .visual_stage
            .ambient
            .clone_from(&self.visual_stage.ambient);
        self.user_data.normalize();
        let persistent = PersistentApp {
            config: self.config.clone(),
            state: self.state.clone(),
            user_data: self.user_data.clone(),
        };
        // Serialization happens here (cheap, plain data), the triple fsync
        // happens on the persistence writer thread. A still-queued older
        // snapshot is replaced, so bursts collapse into one durable write.
        match crate::persistence::persistence_payload(&persistent) {
            Ok(payload) => {
                self.persistence_saver.save(payload);
                self.dirty_persistence = false;
            }
            Err(error) => {
                self.set_toast(
                    format!(
                        "{}: {error}",
                        text(self.language, Key::SavePersistenceFailed)
                    ),
                    true,
                );
                self.persistence_save_due = Instant::now() + Duration::from_secs(5);
            }
        }
    }
}
