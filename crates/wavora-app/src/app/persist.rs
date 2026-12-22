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

    #[must_use]
    pub fn artwork_cache_dir(&self) -> PathBuf {
        self.persistence_store.artwork_cache_dir()
    }

    /// Record the OS-provided BCP-47 locale tag (e.g. from
    /// `optics_window::system_locale`) and re-resolve the active language when
    /// following the system locale.
    pub fn set_system_locale(&mut self, locale: Option<String>) {
        self.system_locale = locale;
        self.language = self
            .config
            .language
            .resolve_with_locale(self.system_locale.as_deref());
    }

    pub fn set_language_preference(&mut self, preference: LanguagePreference) {
        if self.config.language != preference {
            self.config.language = preference;
            self.language = preference.resolve_with_locale(self.system_locale.as_deref());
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
        self.config.visual_stage.clone_from(&self.visual_stage);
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
