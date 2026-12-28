//! Durable font selections and renderer-independent font data (ADR-0018).
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const SANS: &[u8] = include_bytes!("../../../assets/fonts/noto-sans-sc/NotoSansSC-Variable.ttf");
const DISPLAY: &[u8] =
    include_bytes!("../../../assets/fonts/cormorant-garamond/CormorantGaramond-Variable.ttf");
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FACES: u32 = 64;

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
    #[must_use]
    pub fn bundled() -> Self {
        Self::new(Source::Bundled, Cow::Borrowed(SANS), 0)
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

/// Only content identifiers cross the persistence boundary. No config-supplied paths.
pub struct Catalog {
    root: PathBuf,
    system: Option<fontdb::Database>,
}

impl Catalog {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root, system: None }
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
        let mut list: Vec<_> = self
            .system()
            .faces()
            .filter(|face| !face.post_script_name.is_empty())
            .map(|face| {
                (
                    Source::Installed(face.post_script_name.clone()),
                    face.post_script_name.clone(),
                )
            })
            .collect();
        list.sort_by(|a, b| a.1.cmp(&b.1));
        list.dedup();
        list
    }
    /// Resolve an explicit source. System defaults and inheritance have no file.
    /// # Errors
    /// Missing or modified user fonts are reported to the caller for visible fallback.
    pub fn resolve(&mut self, source: &Source) -> io::Result<Option<Face>> {
        let (data, index) = match source {
            Source::System | Source::Interface => return Ok(None),
            Source::Bundled => return Ok(Some(Face::bundled())),
            Source::Display => (Cow::Borrowed(DISPLAY), 0),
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

/// Immutable inputs shared by native and shader text. None selects system sans.
#[derive(Clone)]
pub struct Resolved {
    pub interface: Option<Face>,
    pub lyrics: Option<Face>,
    pub stage: Option<Face>,
    pub lyrics_percent: u16,
}

impl Default for Resolved {
    fn default() -> Self {
        Self {
            interface: Some(Face::bundled()),
            lyrics: Some(Face::bundled()),
            stage: Some(Face::new(Source::Display, Cow::Borrowed(DISPLAY), 0)),
            lyrics_percent: 100,
        }
    }
}

/// Cormorant lacks Han ideographs. Keep each title on a single baseline
/// and make the same whole-line choice in both rendering engines.
#[must_use]
pub fn display_needs_sans(value: &str) -> bool {
    value.chars().any(
        |c| matches!(c,'\u{3000}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{20000}'..='\u{323af}'),
    )
}

impl Catalog {
    /// Return effective roles and whether an unavailable face needed substitution.
    pub fn resolve_roles(&mut self, prefs: &Typography) -> (Resolved, bool) {
        let mut missing = false;
        let mut cache = std::collections::HashMap::new();
        let mut resolve = |source: &Source| {
            cache
                .entry(source.clone())
                .or_insert_with(|| {
                    self.resolve(source).unwrap_or_else(|_| {
                        missing = true;
                        Some(Face::bundled())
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
        (
            Resolved {
                lyrics: role(&prefs.lyrics),
                stage: role(&prefs.stage),
                interface,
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
        let sans = ttf_parser::Face::parse(SANS, 0).unwrap();
        for c in "Wavora音乐歌词设置01:24".chars() {
            assert!(sans.glyph_index(c).is_some(), "{c}");
        }
        assert!(display_needs_sans("Track 一"));
        assert!(!display_needs_sans("Café"));
    }

    #[test]
    fn managed_copy_survives_source_removal_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::new(dir.path().join("fonts"));
        let original = dir.path().join("test.ttf");
        fs::write(&original, DISPLAY).unwrap();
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
        fs::write(catalog.path(digest).unwrap(), b"changed").unwrap();
        let (fonts, missing) = catalog.resolve_roles(&prefs);
        assert!(missing);
        assert_eq!(fonts.lyrics.unwrap().source, Source::Bundled);
        catalog.remove(digest).unwrap();
        assert!(catalog.resolve(source).is_err());
    }

    #[test]
    fn collection_preserves_face_indices() {
        // Two directory entries can share the same tables in a collection.
        let mut bytes = b"ttcf\0\x01\0\0\0\0\0\x02\0\0\0\x14\0\0\0\x14".to_vec();
        bytes.extend_from_slice(DISPLAY);
        let tables = u16::from_be_bytes([DISPLAY[4], DISPLAY[5]]);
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
