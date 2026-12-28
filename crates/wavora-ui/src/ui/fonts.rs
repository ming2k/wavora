//! Context-local Optics registrations and frame-scoped semantic roles (ADR-0018).
use optics_ui::{FontFaceDesc, FontFamily, Frame, TextBuf};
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

#[derive(Default)]
pub(super) struct Registry {
    handles: HashMap<Source, Option<FontFamily>>,
    pub failed: bool,
}

impl Registry {
    fn family(
        &mut self,
        frame: &mut Frame,
        face: Option<&Face>,
        fallback: FontFamily,
    ) -> FontFamily {
        let Some(face) = face else {
            return FontFamily::Sans;
        };
        if let Some(handle) = self.handles.get(&face.source) {
            self.failed |= handle.is_none();
            return handle.unwrap_or(fallback);
        }
        let mut desc = FontFaceDesc::new(face.bytes());
        desc.face_index = face.index;
        let generic = if face.source == Source::Display {
            FontFamily::Serif
        } else {
            FontFamily::Sans
        };
        if let Ok(handle) = frame.register_font_family(&[desc], generic) {
            self.handles.insert(face.source.clone(), Some(handle));
            handle
        } else {
            self.handles.insert(face.source.clone(), None);
            self.failed = true;
            fallback
        }
    }

    pub fn enter(&mut self, frame: &mut Frame, fonts: &Resolved) -> Scope {
        self.failed = false;
        let sans = if let Some(Some(handle)) = self.handles.get(&Source::Bundled) {
            *handle
        } else {
            self.family(frame, Some(&Face::bundled()), FontFamily::Sans)
        };
        let interface = self.family(frame, fonts.interface.as_ref(), sans);
        let lyrics = self.family(frame, fonts.lyrics.as_ref(), sans);
        let stage = self.family(frame, fonts.stage.as_ref(), sans);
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
    use optics_ui::{Input, Ui};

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
}
