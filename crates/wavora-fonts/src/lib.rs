//! Durable font selections, sidecar font discovery, and renderer-independent
//! font data (ADR-0018, ADR-0023).
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

/// Relative path under the Wavora fonts asset directory for the bundled sans face.
pub const BUNDLED_REL_PATH: &str = "noto-sans-sc/NotoSansSC-Variable.ttf";
/// Relative path under the Wavora fonts asset directory for the bundled display face.
pub const DISPLAY_REL_PATH: &str = "cormorant-garamond/CormorantGaramond-Variable.ttf";

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FACES: u32 = 64;

static BUNDLED_CACHE: OnceLock<Option<Arc<Cow<'static, [u8]>>>> = OnceLock::new();
static DISPLAY_CACHE: OnceLock<Option<Arc<Cow<'static, [u8]>>>> = OnceLock::new();

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Bundled,
    Display,
    Interface,
    System,
    Installed(String),
    Imported {
        digest: String,
        index: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typography {
    pub interface: Source,
    pub lyrics: Source,
    pub stage: Source,
    pub interface_percent: u16,
    pub lyrics_percent: u16,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            interface: Source::Bundled,
            lyrics: Source::Interface,
            stage: Source::Display,
            interface_percent: 100,
            lyrics_percent: 100,
        }
    }
}

impl Typography {
    pub fn normalize(&mut self) {
        if self.interface == Source::Interface {
            self.interface = Source::Bundled;
        }
        self.interface_percent = self.interface_percent.clamp(90, 110);
        self.lyrics_percent = self.lyrics_percent.clamp(80, 120);
    }
}

#[derive(Clone, Debug)]
pub struct Face {
    pub source: Source,
    pub data: Arc<Cow<'static, [u8]>>,
    pub index: u32,
}

impl Face {
    /// Returns `true` when the sidecar bundled sans face exists on disk without
    /// reading font bytes into memory.
    #[must_use]
    pub fn has_bundled() -> bool {
        BUNDLED_CACHE.get().map_or_else(
            || sidecar_exists(&sidecar_search_dirs(), BUNDLED_REL_PATH),
            Option::is_some,
        )
    }

    /// Returns `true` when the sidecar display face exists on disk without
    /// reading font bytes into memory.
    #[must_use]
    pub fn has_display() -> bool {
        DISPLAY_CACHE.get().map_or_else(
            || sidecar_exists(&sidecar_search_dirs(), DISPLAY_REL_PATH),
            Option::is_some,
        )
    }

    /// Load the sidecar bundled sans face (`NotoSansSC-Variable.ttf`) lazily.
    /// Returns `None` on unbundled installations where the file is absent.
    #[must_use]
    pub fn bundled() -> Option<Self> {
        let data = BUNDLED_CACHE
            .get_or_init(|| load_sidecar_from_dirs(&sidecar_search_dirs(), BUNDLED_REL_PATH))
            .clone()?;
        Some(Self {
            source: Source::Bundled,
            data,
            index: 0,
        })
    }

    /// Load the sidecar display face (`CormorantGaramond-Variable.ttf`) lazily.
    /// Returns `None` on unbundled installations where the file is absent.
    #[must_use]
    pub fn display() -> Option<Self> {
        let data = DISPLAY_CACHE
            .get_or_init(|| load_sidecar_from_dirs(&sidecar_search_dirs(), DISPLAY_REL_PATH))
            .clone()?;
        Some(Self {
            source: Source::Display,
            data,
            index: 0,
        })
    }

    fn new(source: Source, data: Cow<'static, [u8]>, index: u32) -> Self {
        Self {
            source,
            data: Arc::new(data),
            index,
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.data.as_ref().as_ref()
    }
}

fn sidecar_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("WAVORA_FONTS_DIR")
        && !dir.is_empty()
    {
        dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(prefix) = exe.parent().and_then(Path::parent)
    {
        dirs.push(prefix.join("share/wavora/fonts"));
    }
    let xdg_data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for entry in std::env::split_paths(&xdg_data_dirs) {
        if !entry.as_os_str().is_empty() {
            dirs.push(entry.join("wavora/fonts"));
        }
    }
    #[cfg(any(debug_assertions, test))]
    dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts"));
    dirs
}

fn sidecar_exists(dirs: &[PathBuf], rel: &str) -> bool {
    dirs.iter().any(|dir| {
        fs::metadata(dir.join(rel)).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_BYTES)
    })
}

fn load_sidecar_from_dirs(dirs: &[PathBuf], rel: &str) -> Option<Arc<Cow<'static, [u8]>>> {
    for dir in dirs {
        let path = dir.join(rel);
        let Ok(bytes) = read(&path) else {
            continue;
        };
        if ttf_parser::Face::parse(&bytes, 0).is_ok() {
            return Some(Arc::new(Cow::Owned(bytes)));
        }
    }
    None
}

fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    Ok(bytes)
}

fn inspect(data: &[u8], digest: &str) -> io::Result<Vec<(Source, String)>> {
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    if !(1..=MAX_FACES).contains(&count) {
        return Err(invalid());
    }
    (0..count)
        .map(|index| {
            let face = ttf_parser::Face::parse(data, index).map_err(|_| invalid())?;
            let name = face
                .names()
                .into_iter()
                .filter(|n| n.name_id == ttf_parser::name_id::FULL_NAME)
                .find_map(|n| n.to_string())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(invalid)?;
            Ok((
                Source::Imported {
                    digest: digest.to_owned(),
                    index,
                },
                name,
            ))
        })
        .collect()
}

fn weight_label(weight: fontdb::Weight) -> Option<&'static str> {
    match weight.0 {
        0..=149 => Some("Thin"),
        150..=249 => Some("ExtraLight"),
        250..=349 => Some("Light"),
        350..=449 => None,
        450..=549 => Some("Medium"),
        550..=649 => Some("SemiBold"),
        650..=749 => Some("Bold"),
        750..=849 => Some("ExtraBold"),
        _ => Some("Black"),
    }
}

fn style_label(style: fontdb::Style) -> Option<&'static str> {
    match style {
        fontdb::Style::Normal => None,
        fontdb::Style::Italic => Some("Italic"),
        fontdb::Style::Oblique => Some("Oblique"),
    }
}

fn stretch_label(stretch: fontdb::Stretch) -> Option<&'static str> {
    match stretch {
        fontdb::Stretch::UltraCondensed => Some("UltraCondensed"),
        fontdb::Stretch::ExtraCondensed => Some("ExtraCondensed"),
        fontdb::Stretch::Condensed => Some("Condensed"),
        fontdb::Stretch::SemiCondensed => Some("SemiCondensed"),
        fontdb::Stretch::Normal => None,
        fontdb::Stretch::SemiExpanded => Some("SemiExpanded"),
        fontdb::Stretch::Expanded => Some("Expanded"),
        fontdb::Stretch::ExtraExpanded => Some("ExtraExpanded"),
        fontdb::Stretch::UltraExpanded => Some("UltraExpanded"),
    }
}

fn format_installed_label(
    families: &[(String, fontdb::Language)],
    weight: fontdb::Weight,
    style: fontdb::Style,
    stretch: fontdb::Stretch,
    post_script_name: &str,
) -> String {
    let preferred = families
        .iter()
        .find(|(name, lang)| {
            *lang == fontdb::Language::English_UnitedStates && !name.trim().is_empty()
        })
        .or_else(|| families.iter().find(|(name, _)| !name.trim().is_empty()))
        .map(|(name, _)| name.trim());

    let Some(family) = preferred else {
        return post_script_name.to_owned();
    };

    let mut label = family.to_owned();
    let lower = family.to_ascii_lowercase();
    if let Some(st) = stretch_label(stretch)
        && !lower.contains(&st.to_ascii_lowercase())
    {
        label.push(' ');
        label.push_str(st);
    }
    if let Some(w) = weight_label(weight)
        && !lower.contains(&w.to_ascii_lowercase())
    {
        label.push(' ');
        label.push_str(w);
    }
    if let Some(s) = style_label(style)
        && !lower.contains(&s.to_ascii_lowercase())
    {
        label.push(' ');
        label.push_str(s);
    }
    label
}

fn disambiguate_installed_labels(entries: &mut [(Source, String)]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, label) in entries.iter() {
        *counts.entry(label.clone()).or_insert(0) += 1;
    }
    for (source, label) in entries.iter_mut() {
        if counts.get(label).copied().unwrap_or(0) > 1
            && let Source::Installed(ps_name) = source
            && ps_name != label
        {
            label.push_str(" (");
            label.push_str(ps_name);
            label.push(')');
        }
    }
}

/// Only content identifiers cross the persistence boundary. No config-supplied paths.
pub struct Catalog {
    root: PathBuf,
    assets_dir: Option<PathBuf>,
    system: Option<fontdb::Database>,
}

impl Catalog {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            assets_dir: None,
            system: None,
        }
    }

    /// Construct a catalog reading sidecar bundled fonts strictly from `assets_dir`
    /// rather than the process-wide search paths.
    #[must_use]
    pub fn with_assets_dir(root: PathBuf, assets_dir: PathBuf) -> Self {
        Self {
            root,
            assets_dir: Some(assets_dir),
            system: None,
        }
    }

    fn bundled_face(&self) -> Option<Face> {
        if let Some(dir) = &self.assets_dir {
            let data = load_sidecar_from_dirs(std::slice::from_ref(dir), BUNDLED_REL_PATH)?;
            return Some(Face {
                source: Source::Bundled,
                data,
                index: 0,
            });
        }
        Face::bundled()
    }

    fn display_face(&self) -> Option<Face> {
        if let Some(dir) = &self.assets_dir {
            let data = load_sidecar_from_dirs(std::slice::from_ref(dir), DISPLAY_REL_PATH)?;
            return Some(Face {
                source: Source::Display,
                data,
                index: 0,
            });
        }
        Face::display()
    }

    fn path(&self, digest: &str) -> io::Result<PathBuf> {
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        Ok(self.root.join(digest))
    }

    fn verified(&self, digest: &str) -> io::Result<Vec<u8>> {
        let data = read(&self.path(digest)?)?;
        if blake3::hash(&data).to_hex().as_str() != digest {
            return Err(invalid());
        }
        Ok(data)
    }

    /// # Errors
    /// Rejects invalid, oversized or unreadable files before publishing any faces.
    pub fn import(&self, path: &Path) -> io::Result<Vec<(Source, String)>> {
        let bytes = read(path)?;
        let digest = blake3::hash(&bytes).to_hex().to_string();
        let faces = inspect(&bytes, &digest)?;
        fs::create_dir_all(&self.root)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(self.path(&digest)?)?;
        Ok(faces)
    }

    /// # Errors
    /// Returns an error for invalid identifiers or failed removal.
    pub fn remove(&self, digest: &str) -> io::Result<()> {
        fs::remove_file(self.path(digest)?)
    }

    #[must_use]
    pub fn imports(&self) -> Vec<(Source, String)> {
        let mut list = Vec::new();
        for entry in fs::read_dir(&self.root).into_iter().flatten().flatten() {
            if let Some(id) = entry.file_name().to_str()
                && let Ok(data) = self.verified(id)
                && let Ok(faces) = inspect(&data, id)
            {
                list.extend(faces);
            }
        }
        list.sort_by(|a, b| a.1.cmp(&b.1));
        list
    }

    fn system(&mut self) -> &fontdb::Database {
        self.system.get_or_insert_with(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            db
        })
    }

    pub fn installed(&mut self) -> Vec<(Source, String)> {
        let mut seen = HashMap::new();
        for face in self.system().faces() {
            if face.post_script_name.is_empty() {
                continue;
            }
            seen.entry(face.post_script_name.clone())
                .or_insert_with(|| {
                    format_installed_label(
                        &face.families,
                        face.weight,
                        face.style,
                        face.stretch,
                        &face.post_script_name,
                    )
                });
        }
        let mut list: Vec<(Source, String)> = seen
            .into_iter()
            .map(|(ps_name, label)| (Source::Installed(ps_name), label))
            .collect();
        disambiguate_installed_labels(&mut list);
        list.sort_by(|a, b| {
            a.1.to_lowercase()
                .cmp(&b.1.to_lowercase())
                .then_with(|| a.1.cmp(&b.1))
        });
        list
    }

    /// Resolve an explicit source. System defaults, inheritance, and absent
    /// unbundled sidecar assets resolve cleanly to `Ok(None)`.
    /// # Errors
    /// Missing or modified user fonts are reported to the caller for visible fallback.
    pub fn resolve(&mut self, source: &Source) -> io::Result<Option<Face>> {
        let (data, index) = match source {
            Source::System | Source::Interface => return Ok(None),
            Source::Bundled => return Ok(self.bundled_face()),
            Source::Display => return Ok(self.display_face()),
            Source::Imported { digest, index } => {
                let bytes = self.verified(digest)?;
                if *index >= MAX_FACES || ttf_parser::Face::parse(&bytes, *index).is_err() {
                    return Err(invalid());
                }
                (Cow::Owned(bytes), *index)
            }
            Source::Installed(name) => {
                let db = self.system();
                let face = db
                    .faces()
                    .find(|f| f.post_script_name == *name)
                    .ok_or_else(invalid)?;
                let bytes = db
                    .with_face_data(face.id, |bytes, _| {
                        (bytes.len() as u64 <= MAX_BYTES).then(|| bytes.to_vec())
                    })
                    .flatten()
                    .ok_or_else(invalid)?;
                (Cow::Owned(bytes), face.index)
            }
        };
        Ok(Some(Face::new(source.clone(), data, index)))
    }
}

/// Immutable inputs shared by native and shader text. `None` selects system sans.
/// `fallback` supplies the offline Noto Sans SC face whenever any role uses a
/// non-system face and the sidecar asset is present.
#[derive(Clone)]
pub struct Resolved {
    pub interface: Option<Face>,
    pub lyrics: Option<Face>,
    pub stage: Option<Face>,
    pub fallback: Option<Face>,
    pub lyrics_percent: u16,
}

impl Default for Resolved {
    fn default() -> Self {
        let bundled = Face::bundled();
        let stage = Face::display();
        let fallback = if bundled.is_some() || stage.is_some() {
            bundled.clone()
        } else {
            None
        };
        Self {
            interface: bundled.clone(),
            lyrics: bundled,
            stage,
            fallback,
            lyrics_percent: 100,
        }
    }
}

/// Cormorant Garamond covers Latin scripts and lacks CJK / Hangul ideographs.
/// Keep each stage title line on one baseline across both rendering engines.
#[must_use]
pub fn display_needs_sans(value: &str) -> bool {
    value.chars().any(|c| {
        matches!(
            c,
            '\u{1100}'..='\u{11ff}'
                | '\u{3000}'..='\u{9fff}'
                | '\u{ac00}'..='\u{d7af}'
                | '\u{f900}'..='\u{faff}'
                | '\u{20000}'..='\u{323af}'
        )
    })
}

impl Catalog {
    /// Return effective roles and whether an unavailable user face needed substitution.
    pub fn resolve_roles(&mut self, prefs: &Typography) -> (Resolved, bool) {
        let mut missing = false;
        let mut cache: HashMap<Source, Option<Face>> = HashMap::new();
        let mut resolve = |source: &Source| {
            cache
                .entry(source.clone())
                .or_insert_with(|| {
                    self.resolve(source).unwrap_or_else(|_| {
                        missing = true;
                        self.bundled_face()
                    })
                })
                .clone()
        };
        let interface = resolve(&prefs.interface);
        let mut role = |source: &Source| {
            if *source == Source::Interface {
                interface.clone()
            } else {
                resolve(source)
            }
        };
        let lyrics = role(&prefs.lyrics);
        let stage = role(&prefs.stage);
        let needs_fallback = interface.is_some() || lyrics.is_some() || stage.is_some();
        let fallback = if needs_fallback {
            cache
                .get(&Source::Bundled)
                .cloned()
                .flatten()
                .or_else(|| self.bundled_face())
        } else {
            None
        };
        (
            Resolved {
                interface,
                lyrics,
                stage,
                fallback,
                lyrics_percent: prefs.lyrics_percent,
            },
            missing,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_coverage_and_stage_policy() {
        assert!(Face::has_bundled());
        assert!(Face::has_display());
        let sans_face = Face::bundled().expect("dev workspace bundled Noto Sans SC");
        let sans = ttf_parser::Face::parse(sans_face.bytes(), 0).unwrap();
        for c in "Wavora音乐歌词设置01:24".chars() {
            assert!(sans.glyph_index(c).is_some(), "{c}");
        }
        assert!(Face::display().is_some());
        assert!(display_needs_sans("Track 一"));
        assert!(display_needs_sans("사랑"));
        assert!(display_needs_sans("東京"));
        assert!(!display_needs_sans("Café"));
    }

    #[test]
    fn pure_system_roles_avoid_loading_bundled_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::new(dir.path().join("fonts"));
        let prefs = Typography {
            interface: Source::System,
            lyrics: Source::Interface,
            stage: Source::System,
            ..Typography::default()
        };
        let (resolved, missing) = catalog.resolve_roles(&prefs);
        assert!(!missing);
        assert!(resolved.interface.is_none());
        assert!(resolved.lyrics.is_none());
        assert!(resolved.stage.is_none());
        assert!(resolved.fallback.is_none());
    }

    #[test]
    fn unbundled_sidecar_dir_degrades_gracefully_without_false_missing_warning() {
        let dir = tempfile::tempdir().unwrap();
        let empty_assets = dir.path().join("empty-assets");
        fs::create_dir_all(&empty_assets).unwrap();
        let mut catalog = Catalog::with_assets_dir(dir.path().join("fonts"), empty_assets);
        let (resolved, missing) = catalog.resolve_roles(&Typography::default());
        assert!(!missing);
        assert!(resolved.interface.is_none());
        assert!(resolved.lyrics.is_none());
        assert!(resolved.stage.is_none());
        assert!(resolved.fallback.is_none());
    }

    #[test]
    fn managed_copy_survives_source_removal_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::new(dir.path().join("fonts"));
        let display = Face::display().expect("dev workspace display font");
        let original = dir.path().join("test.ttf");
        fs::write(&original, display.bytes()).unwrap();
        let faces = catalog.import(&original).unwrap();
        assert_eq!(catalog.import(&original).unwrap(), faces);
        fs::remove_file(original).unwrap();
        assert_eq!(catalog.imports(), faces);
        let source = &faces[0].0;
        let Source::Imported { digest, .. } = source else {
            panic!()
        };
        let prefs = Typography {
            interface: source.clone(),
            ..Typography::default()
        };
        let (fonts, missing) = catalog.resolve_roles(&prefs);
        assert!(!missing);
        assert!(Arc::ptr_eq(
            &fonts.interface.unwrap().data,
            &fonts.lyrics.unwrap().data
        ));
        assert_eq!(fonts.fallback.unwrap().source, Source::Bundled);
        fs::write(catalog.path(digest).unwrap(), b"changed").unwrap();
        let (fonts, missing) = catalog.resolve_roles(&prefs);
        assert!(missing);
        assert_eq!(fonts.lyrics.unwrap().source, Source::Bundled);
        catalog.remove(digest).unwrap();
        assert!(catalog.resolve(source).is_err());
    }

    #[test]
    fn collection_preserves_face_indices() {
        let display = Face::display().expect("dev workspace display font");
        let display_bytes = display.bytes();
        // Two directory entries can share the same tables in a collection.
        let mut bytes = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x14".to_vec();
        bytes.extend_from_slice(display_bytes);
        let tables = u16::from_be_bytes([display_bytes[4], display_bytes[5]]);
        for i in 0..usize::from(tables) {
            let start = 20 + 12 + 16 * i + 8;
            let field = &mut bytes[start..start + 4];
            let old = u32::from_be_bytes(field[..].try_into().unwrap());
            field.copy_from_slice(&(old + 20).to_be_bytes());
        }
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::new(dir.path().join("fonts"));
        let path = dir.path().join("collection.ttc");
        fs::write(&path, bytes).unwrap();
        let faces = catalog.import(&path).unwrap();
        assert_eq!(faces.len(), 2);
        assert_eq!(catalog.resolve(&faces[1].0).unwrap().unwrap().index, 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_sidecar_fonts_resolve_for_distro_packagers() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("share/wavora/fonts");
        fs::create_dir_all(assets.join("noto-sans-sc")).unwrap();
        fs::create_dir_all(assets.join("cormorant-garamond")).unwrap();
        let workspace_fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        std::os::unix::fs::symlink(
            workspace_fonts.join(BUNDLED_REL_PATH),
            assets.join(BUNDLED_REL_PATH),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            workspace_fonts.join(DISPLAY_REL_PATH),
            assets.join(DISPLAY_REL_PATH),
        )
        .unwrap();
        let mut catalog = Catalog::with_assets_dir(dir.path().join("fonts"), assets);
        let (resolved, missing) = catalog.resolve_roles(&Typography::default());
        assert!(!missing);
        assert_eq!(resolved.interface.unwrap().source, Source::Bundled);
        assert_eq!(resolved.stage.unwrap().source, Source::Display);
        assert_eq!(resolved.fallback.unwrap().source, Source::Bundled);
    }

    #[test]
    fn installed_labels_are_human_readable_and_disambiguated() {
        let regular = format_installed_label(
            &[("Inter".into(), fontdb::Language::English_UnitedStates)],
            fontdb::Weight::NORMAL,
            fontdb::Style::Normal,
            fontdb::Stretch::Normal,
            "Inter-Regular",
        );
        assert_eq!(regular, "Inter");

        let condensed_bold_italic = format_installed_label(
            &[("Inter".into(), fontdb::Language::English_UnitedStates)],
            fontdb::Weight::BOLD,
            fontdb::Style::Italic,
            fontdb::Stretch::Condensed,
            "Inter-CondensedBoldItalic",
        );
        assert_eq!(condensed_bold_italic, "Inter Condensed Bold Italic");

        let mut entries = vec![
            (Source::Installed("Foo-Regular".into()), "Foo".to_owned()),
            (Source::Installed("Foo-AltRegular".into()), "Foo".to_owned()),
        ];
        disambiguate_installed_labels(&mut entries);
        assert_eq!(entries[0].1, "Foo (Foo-Regular)");
        assert_eq!(entries[1].1, "Foo (Foo-AltRegular)");
    }

    #[test]
    fn rejects_invalid_files_and_paths_before_publication() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::new(dir.path().join("fonts"));
        let path = dir.path().join("fake.otf");
        fs::write(&path, b"invalid").unwrap();
        assert!(catalog.import(&path).is_err());
        assert!(catalog.remove("../fake.otf").is_err());
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(catalog.import(&path).is_err());
        assert!(!catalog.root.exists());
    }
}
