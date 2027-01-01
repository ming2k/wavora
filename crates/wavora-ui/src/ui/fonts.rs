//! Context-local Optics font registrations, active-set reclamation, and
//! ordered fallback chains (ADR-0018, ADR-0023).
use portico_app::ui::{FontFaceDesc, FontFamily, Frame, TextBuf};
use std::{cell::Cell, collections::HashMap};
use wavora_app::App;
use wavora_fonts::{Catalog, Face, Resolved, Source, Typography};

#[derive(Clone, Copy)]
pub(super) struct Roles {
    pub lyrics: FontFamily,
    pub stage: FontFamily,
    pub sans: FontFamily,
    pub scale: f32,
    pub display_stage: bool,
}
thread_local! {
    static CURRENT: Cell<Roles> = const { Cell::new(Roles {
        lyrics: FontFamily::Sans,
        stage: FontFamily::Serif,
        sans: FontFamily::Sans,
        scale: 1.0,
        display_stage: false,
    }) };
}

pub(super) fn roles() -> Roles {
    CURRENT.get()
}

pub(super) struct Scope(Roles);
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

#[derive(Clone, Copy, Debug)]
struct Registered {
    handle: Option<FontFamily>,
    fallback: FontFamily,
}

#[derive(Default)]
pub(super) struct Registry {
    handles: HashMap<Source, Registered>,
    pub failed: bool,
}

impl Registry {
    fn prune(&mut self, frame: &mut Frame, fonts: &Resolved) {
        let keep = |source: &Source| {
            [
                fonts.fallback.as_ref(),
                fonts.interface.as_ref(),
                fonts.lyrics.as_ref(),
                fonts.stage.as_ref(),
            ]
            .into_iter()
            .flatten()
            .any(|face| face.source == *source)
        };
        let mut stale: Vec<Source> = self
            .handles
            .keys()
            .filter(|source| !keep(source))
            .cloned()
            .collect();
        // Unregister dependents before `Source::Bundled` so surviving families
        // never pay unnecessary teardown when pruning.
        stale.sort_by_key(|source| usize::from(*source == Source::Bundled));
        for source in stale {
            if let Some(Registered {
                handle: Some(family),
                ..
            }) = self.handles.remove(&source)
            {
                frame.unregister_font_family(family);
            }
        }
    }

    fn ensure(&mut self, frame: &mut Frame, face: &Face, fallback: FontFamily) -> FontFamily {
        if let Some(&entry) = self.handles.get(&face.source) {
            if entry.fallback == fallback {
                self.failed |= entry.handle.is_none();
                return entry.handle.unwrap_or(fallback);
            }
            if let Some(old) = entry.handle {
                frame.unregister_font_family(old);
            }
            self.handles.remove(&face.source);
        }
        let mut desc = FontFaceDesc::new(face.bytes());
        desc.face_index = face.index;
        if let Ok(handle) = frame.register_font_family(&[desc], fallback) {
            self.handles.insert(
                face.source.clone(),
                Registered {
                    handle: Some(handle),
                    fallback,
                },
            );
            handle
        } else {
            self.handles.insert(
                face.source.clone(),
                Registered {
                    handle: None,
                    fallback,
                },
            );
            self.failed = true;
            fallback
        }
    }

    fn role_family(
        &mut self,
        frame: &mut Frame,
        face: Option<&Face>,
        sans: FontFamily,
    ) -> FontFamily {
        let Some(face) = face else {
            return FontFamily::Sans;
        };
        if face.source == Source::Bundled {
            return sans;
        }
        let fallback = if face.source == Source::Display && sans == FontFamily::Sans {
            FontFamily::Serif
        } else {
            sans
        };
        self.ensure(frame, face, fallback)
    }

    pub fn enter(&mut self, frame: &mut Frame, fonts: &Resolved) -> Scope {
        self.failed = false;
        self.prune(frame, fonts);
        let sans = match fonts.fallback.as_ref() {
            Some(face) => self.ensure(frame, face, FontFamily::Sans),
            None => FontFamily::Sans,
        };
        let interface = self.role_family(frame, fonts.interface.as_ref(), sans);
        let lyrics = self.role_family(frame, fonts.lyrics.as_ref(), sans);
        let stage = self.role_family(frame, fonts.stage.as_ref(), sans);
        frame.set_text_family(interface);
        Scope(
            CURRENT.replace(Roles {
                lyrics,
                stage,
                sans,
                scale: f32::from(fonts.lyrics_percent) / 100.,
                display_stage: fonts
                    .stage
                    .as_ref()
                    .is_some_and(|f| f.source == Source::Display),
            }),
        )
    }
}

type Scan = std::thread::JoinHandle<(Catalog, Vec<(Source, String)>)>;
pub(super) struct Picker {
    pub query: TextBuf,
    pub open: Option<usize>,
    pub installed: Vec<(Source, String)>,
    pub imports: Vec<(Source, String)>,
    pub catalog: Catalog,
    pub page: usize,
    pub removing: Option<String>,
    pub loading: Option<Scan>,
    pub scanned: bool,
    pub imported: bool,
}

impl Picker {
    pub fn new(app: &App) -> Self {
        let catalog = Catalog::new(app.fonts_dir());
        Self {
            scanned: false,
            imported: false,
            imports: Vec::new(),
            catalog,
            query: TextBuf::new(256, ""),
            open: None,
            installed: Vec::new(),
            page: 0,
            removing: None,
            loading: None,
        }
    }
}

#[derive(Default)]
pub(super) struct WindowFonts {
    pub registry: Registry,
    pub picker: Option<Picker>,
    applied: Option<Typography>,
    pub resolved: Resolved,
    pub missing: bool,
}

impl WindowFonts {
    pub fn sync(&mut self, app: &App) {
        let prefs = app.typography();
        let picker = self.picker.get_or_insert_with(|| Picker::new(app));
        if !std::mem::take(&mut picker.imported)
            && let Some(previous) = self.applied.as_ref()
            && previous.interface == prefs.interface
            && previous.lyrics == prefs.lyrics
            && previous.stage == prefs.stage
        {
            self.resolved.lyrics_percent = prefs.lyrics_percent;
            return;
        }
        (self.resolved, self.missing) = picker.catalog.resolve_roles(prefs);
        self.applied = Some(prefs.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use portico_app::ui::{Input, Ui};

    #[test]
    fn typography_registration_is_context_local_and_reused() {
        let mut main = Ui::headless().unwrap();
        let mut stage = Ui::headless().unwrap();
        let mut registry = Registry::default();
        let mut auxiliary = Registry::default();
        let input = Input::new((640., 480.), 1. / 60.);
        let fonts = Resolved::default();
        for _ in 0..20 {
            main.frame(&input, |frame| {
                let _scope = registry.enter(frame, &fonts);
                let main_stage = roles().stage;
                assert!(matches!(main_stage, FontFamily::Custom(_)));
                assert_eq!(frame.text_family(), roles().lyrics);
                assert_ne!(main_stage, roles().lyrics);
                stage.frame(&input, |inner| {
                    let system = Resolved {
                        stage: None,
                        ..Resolved::default()
                    };
                    let _nested = auxiliary.enter(inner, &system);
                    assert_eq!(roles().stage, FontFamily::Sans);
                });
                assert_eq!(roles().stage, main_stage);
            });
            assert_eq!(roles().stage, FontFamily::Serif);
        }
        assert_eq!(registry.handles.len(), 2);
        assert_eq!(auxiliary.handles.len(), 1);
    }

    #[test]
    fn registry_skips_bundled_on_system_mode_and_reclaims_slots_across_previews() {
        let mut ui = Ui::headless().unwrap();
        let mut registry = Registry::default();
        let input = Input::new((640., 480.), 1. / 60.);

        let pure_system = Resolved {
            interface: None,
            lyrics: None,
            stage: None,
            fallback: None,
            lyrics_percent: 100,
        };
        ui.frame(&input, |frame| {
            let _scope = registry.enter(frame, &pure_system);
            assert_eq!(roles().sans, FontFamily::Sans);
            assert_eq!(frame.text_family(), FontFamily::Sans);
        });
        assert!(registry.handles.is_empty());

        let display = Face::display().expect("workspace display font");
        let bundled = Face::bundled().expect("workspace bundled font");

        // Preview 24 distinct custom sources in a single session (exceeding
        // Optics' 16-slot active cap) without exhausting slots or failing.
        for i in 0..24_u32 {
            let custom_face = Face {
                source: Source::Imported {
                    digest: format!("{i:064x}"),
                    index: 0,
                },
                data: display.data.clone(),
                index: 0,
            };
            let resolved = Resolved {
                interface: Some(custom_face.clone()),
                lyrics: Some(custom_face),
                stage: None,
                fallback: Some(bundled.clone()),
                lyrics_percent: 100,
            };
            ui.frame(&input, |frame| {
                let _scope = registry.enter(frame, &resolved);
                assert!(!registry.failed);
                assert!(matches!(roles().sans, FontFamily::Custom(_)));
                assert!(matches!(frame.text_family(), FontFamily::Custom(_)));
                assert_ne!(frame.text_family(), roles().sans);
                let measured = frame.measure_text("Preview 音乐", 18.0);
                assert!(measured.width > 0.0 && measured.height > 0.0);
            });
            assert_eq!(registry.handles.len(), 2);
        }

        // Switching back to pure system mode unregisters all custom families.
        ui.frame(&input, |frame| {
            let _scope = registry.enter(frame, &pure_system);
        });
        assert!(registry.handles.is_empty());
    }
}
