//! Discovery and selection are independent of decoding and presentation.
mod embedded;
mod lines;
mod ttml;

use crate::file_uri_to_path;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use wavora_domain::{LyricsContent, LyricsDocument, LyricsTiming};

const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LyricsOrigin {
    Sidecar(PathBuf),
    Embedded { audio: PathBuf, field: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LyricsFormat {
    Plain,
    Lrc,
    EnhancedLrc,
    Sylt,
    Ttml,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LoadedLyrics {
    pub content: LyricsContent,
    pub origin: LyricsOrigin,
    pub format: LyricsFormat,
    pub diagnostics: Vec<String>,
}

type Parsed = Result<(LyricsFormat, LyricsContent), String>;

#[derive(Clone, Copy)]
enum Hint {
    Auto,
    Ttml,
    Lrc,
}

fn parse_text(text: &str, hint: Hint) -> Parsed {
    if text.len() > MAX_BYTES {
        return Err("lyrics exceed 4 MiB".into());
    }
    let text = text.trim_start_matches('\u{feff}').trim_matches('\0');
    let head = text.trim_start();
    if matches!(hint, Hint::Ttml)
        || head.starts_with("<?xml")
        || head.starts_with("<tt")
        || head.starts_with("<!DOCTYPE")
    {
        let doc = ttml::parse_ttml(text).map_err(|e| e.to_string())?;
        return Ok((LyricsFormat::Ttml, LyricsContent::Timed(Box::new(doc))));
    }
    if text.trim().is_empty() || text.contains('\0') {
        return Err("empty or invalid lyrics".into());
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.lines().count() > wavora_domain::MAX_LYRIC_CUES {
        return Err("too many lyrics lines".into());
    }
    if let Some(doc) = lines::parse_lrc(&normalized)? {
        let content = LyricsContent::Timed(Box::new(doc));
        let format = if content.timing() == LyricsTiming::Segment {
            LyricsFormat::EnhancedLrc
        } else {
            LyricsFormat::Lrc
        };
        Ok((format, content))
    } else if matches!(hint, Hint::Lrc) {
        Err("missing LRC timestamps".into())
    } else {
        Ok((LyricsFormat::Plain, LyricsContent::Plain(normalized)))
    }
}

fn read_sidecar(path: &Path) -> Parsed {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    parse_text(
        text,
        if path.extension().is_some_and(|ext| ext == "ttml") {
            Hint::Ttml
        } else {
            Hint::Lrc
        },
    )
}

/// Sidecar discovery order, also displayed in Library settings.
pub const LYRIC_SIDECAR_EXTENSIONS: &[&str] = &["ttml", "lrc"];

#[must_use]
pub fn lyric_sidecar_paths(audio: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for &extension in LYRIC_SIDECAR_EXTENSIONS {
        if let Some(name) = audio.file_name() {
            let mut full = name.to_owned();
            full.push(".");
            full.push(extension);
            paths.push(audio.with_file_name(full));
        }
        let stem = audio.with_extension(extension);
        if !paths.contains(&stem) {
            paths.push(stem);
        }
    }
    paths
}

/// Bump for changes to discovery, ranking, parsing, binding or the cache codec.
pub const LYRICS_INDEX_VERSION: u32 = 1;

/// Fingerprint all candidates, including absent slots. Uncertain observations
/// bypass caching. Duration and signature are inputs to TTML validation.
#[must_use]
pub fn lyrics_source_key(uri: &str, duration_ms: u64, signature: &[u8; 32]) -> Option<[u8; 32]> {
    let audio = file_uri_to_path(uri)?;
    let mut hash = blake3::Hasher::new();
    hash.update(uri.as_bytes())
        .update(&duration_ms.to_le_bytes())
        .update(signature);
    for (slot, path) in std::iter::once(audio.clone())
        .chain(lyric_sidecar_paths(&audio))
        .enumerate()
    {
        let metadata = match path.metadata() {
            Ok(m) if m.is_file() => m,
            Err(e) if slot != 0 && e.kind() == std::io::ErrorKind::NotFound => {
                hash.update(&[0]);
                continue;
            }
            _ => return None,
        };
        let file = crate::library::file_identity(&metadata);
        hash.update(&[1])
            .update(&file.size_bytes.to_le_bytes())
            .update(
                &metadata
                    .modified()
                    .ok()?
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_nanos()
                    .to_le_bytes(),
            )
            .update(&file.device.unwrap_or_default().to_le_bytes())
            .update(&file.inode.unwrap_or_default().to_le_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            hash.update(&metadata.ctime().to_le_bytes())
                .update(&metadata.ctime_nsec().to_le_bytes());
        }
    }
    Some(*hash.finalize().as_bytes())
}

/// Resolve the most precise valid candidate, preferring TTML then external
/// files on ties. Discovery order breaks remaining ties (full name first).
///
/// # Errors
/// Returns diagnostics if every available candidate failed decoding or binding.
pub fn load_lyrics(
    uri: &str,
    mut validate: impl FnMut(&LyricsDocument) -> Result<(), String>,
) -> Result<Option<LoadedLyrics>, String> {
    let audio = file_uri_to_path(uri).ok_or("lyrics require a local file URI")?;
    let mut best = None;
    let mut best_rank = None;
    let mut diagnostics = Vec::new();
    let mut consider = |origin: LyricsOrigin, parsed: Parsed| {
        let validated = parsed.and_then(|(format, content)| {
            if let Some(doc) = content.timeline() {
                validate(doc)?;
            }
            Ok((format, content))
        });
        match validated {
            Ok((format, content)) => {
                let rank = (
                    content.timing(),
                    format == LyricsFormat::Ttml,
                    matches!(origin, LyricsOrigin::Sidecar(_)),
                );
                if Some(rank) > best_rank {
                    best_rank = Some(rank);
                    best = Some((origin, format, content));
                }
            }
            Err(e) if diagnostics.len() < 16 => diagnostics.push(format!("{origin:?}: {e}")),
            Err(_) => {}
        }
        best_rank == Some((LyricsTiming::Segment, true, true))
    };
    let optimal = lyric_sidecar_paths(&audio)
        .into_iter()
        .filter(|path| path.is_file())
        .any(|path| {
            let parsed = read_sidecar(&path);
            consider(LyricsOrigin::Sidecar(path), parsed)
        });
    if !optimal && audio.is_file() {
        embedded::visit(&audio, |field, parsed| {
            consider(
                LyricsOrigin::Embedded {
                    audio: audio.clone(),
                    field: field.into(),
                },
                parsed,
            );
        });
    }
    match best {
        Some((origin, format, content)) => Ok(Some(LoadedLyrics {
            content,
            origin,
            format,
            diagnostics,
        })),
        None if diagnostics.is_empty() => Ok(None),
        None => Err(diagnostics.join("\n")),
    }
}
#[cfg(test)]
mod tests {
    use super::ttml::{parse_ttml, parse_ttml_time};
    use super::*;
    use crate::path_to_file_uri;

    #[test]
    fn sidecar_names_prioritize_the_full_audio_filename() {
        assert_eq!(
            lyric_sidecar_paths(Path::new("/music/Signal.flac")),
            vec![
                PathBuf::from("/music/Signal.flac.ttml"),
                PathBuf::from("/music/Signal.ttml"),
                PathBuf::from("/music/Signal.flac.lrc"),
                PathBuf::from("/music/Signal.lrc"),
            ]
        );
    }

    #[test]
    fn ttml_time_parsing_handles_all_standard_formats() {
        assert_eq!(parse_ttml_time("00:00:12.345"), Some(12345));
        assert_eq!(parse_ttml_time("01:23.450"), Some(83450));
        assert_eq!(parse_ttml_time("12.5s"), Some(12500));
        assert_eq!(parse_ttml_time("2500ms"), Some(2500));
        assert_eq!(parse_ttml_time("1m"), Some(60000));
        assert_eq!(parse_ttml_time("1h"), Some(3_600_000));
        assert_eq!(parse_ttml_time("15.5"), Some(15500));
    }

    #[test]
    fn parses_coastline_demo_ttml_with_segments_and_translations() {
        let xml = include_str!("../../../examples/lyrics/Coastline.flac.ttml");
        let doc = parse_ttml(xml).expect("parse Coastline TTML");
        assert_eq!(doc.metadata.title.as_deref(), Some("Coastline"));
        assert_eq!(doc.metadata.artist.as_deref(), Some("Wavora"));
        assert_eq!(doc.cues.len(), 8);
        assert_eq!(doc.tracks.len(), 1);
        assert_eq!(doc.tracks[0].id, "v1");
        assert_eq!(doc.tracks[0].role, "main");

        // Verify word-level segments on first cue
        let first_cue = &doc.cues[0];
        assert_eq!(first_cue.start_ms, 0);
        assert_eq!(first_cue.end_ms, Some(3000));
        let orig = first_cue.original_text().expect("original text");
        assert_eq!(orig.text, "Morning light");
        assert_eq!(orig.segments.len(), 2);
        assert_eq!(orig.segments[0].text, "Morning ");
        assert_eq!(orig.segments[0].start_ms, 0);
        assert_eq!(orig.segments[0].end_ms, 1500);

        // Verify translation text variant
        let trans = first_cue
            .texts
            .iter()
            .find(|t| t.kind == "translation")
            .expect("translation");
        assert_eq!(trans.text, "晨光初现");
    }

    #[test]
    fn parses_signal_demo_ttml_with_multi_agent_and_background_vocals() {
        let xml = include_str!("../../../examples/lyrics/Signal.flac.ttml");
        let doc = parse_ttml(xml).expect("parse signal ttml");
        assert_eq!(doc.metadata.title.as_deref(), Some("Signal"));
        assert_eq!(doc.tracks.len(), 2);
        assert!(
            doc.tracks
                .iter()
                .any(|t| t.id == "lead" && t.role == "main")
        );
        assert!(
            doc.tracks
                .iter()
                .any(|t| t.id == "backing" && t.role == "background")
        );

        // Cue 2 is backing vocal
        assert!(
            doc.cues
                .iter()
                .any(|c| c.track_id == "backing" && c.original_text().unwrap().text == "循着信号")
        );
    }

    #[test]
    fn coastline_demo_sidecar_loads_and_binds() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let audio_path = manifest_dir.join("../../examples/lyrics/Coastline.flac");
        let uri = path_to_file_uri(&audio_path);
        let loaded = load_lyrics(&uri, |_| Ok(()))
            .expect("load sidecar")
            .expect("sidecar exists");
        assert_eq!(
            loaded.content.timeline().unwrap().metadata.title.as_deref(),
            Some("Coastline")
        );
        assert_eq!(loaded.content.timeline().unwrap().cues.len(), 8);
    }

    #[test]
    fn shenandoah_demo_sidecar_loads_and_binds() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let audio_path = manifest_dir.join("../../examples/lyrics/Shenandoah.mp3");
        let uri = path_to_file_uri(&audio_path);
        let loaded = load_lyrics(&uri, |_| Ok(()))
            .expect("load sidecar")
            .expect("sidecar exists");
        assert_eq!(
            loaded.content.timeline().unwrap().metadata.title.as_deref(),
            Some("Shenandoah")
        );
        assert_eq!(loaded.content.timeline().unwrap().cues.len(), 9);
    }
}
