//! Headless adapter. Only mutations open a writable catalog.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use wavora_domain::{PlaylistId, Track, TrackId};
use wavora_library::{Catalog, CatalogReader};
use wavora_media::{file_uri_to_path, path_to_file_uri};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const HELP: &str = "  wavora library list | search QUERY
  wavora playlist list | show ID | create NAME | rename ID NAME
  wavora playlist add ID TRACK_ID | remove ID ENTRY_ID | move ID ENTRY_ID POSITION
  wavora playlist delete ID --yes
  wavora playlist import (FILE | --stdin) [--dry-run]
  wavora playlist export ID [--m3u8]

Commands print JSON by default (optional trailing --json). Positions start at 0.
Import UTF-8 .m3u8 paths or JSON v1, e.g. {\"version\":1,\"name\":\"Mix\",\"tracks\":[]}.
Supply a stable playlist UUID in the optional id field for safe retries.
Use ./library or ./playlist to open directories with these names.";

pub fn run() -> Result<()> {
    let args = std::env::args_os()
        .skip(1)
        .map(|a| {
            a.into_string()
                .map_err(|_| "command arguments must be UTF-8")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut args: Vec<_> = args.iter().map(String::as_str).collect();
    if matches!(args.as_slice(), [_] | [_, "--help" | "-h"]) {
        println!("{HELP}");
        return Ok(());
    }
    if args.last() == Some(&"--json") {
        args.pop();
    }
    let path = wavora_app::PersistenceStore::discover()?.catalog_path();
    let mut stdout = std::io::stdout().lock();
    match execute(&path, &args)? {
        Output::Json(value) => {
            serde_json::to_writer(&mut stdout, &value)?;
            writeln!(stdout)?;
        }
        Output::M3u(text) => stdout.write_all(text.as_bytes())?,
    }
    stdout.flush()?;
    Ok(())
}

enum Output {
    Json(Value),
    M3u(String),
}

fn summary(t: &Track) -> Value {
    json!({"id":t.id,"title":t.title,"artist":t.artist,"album":t.album,"duration_ms":t.duration_ms,
        "codec":t.codec,"favorite":t.favorite,"available":t.available})
}

fn execute(path: &Path, args: &[&str]) -> Result<Output> {
    let read = || -> Result<CatalogReader> {
        if !path.try_exists()? {
            return Err("no catalog yet, open Wavora and index your music first".into());
        }
        Ok(CatalogReader::open(path)?)
    };
    let write = || Catalog::open(path);
    let value = match args {
        ["library", "list"] | ["library", "search", _] => {
            let query = args.get(2).map(|q| q.to_lowercase());
            Value::Array(
                read()?
                    .available_tracks()?
                    .iter()
                    .filter(|t| {
                        query.as_ref().is_none_or(|q| {
                            [&t.title, &t.artist, &t.album]
                                .iter()
                                .any(|s| s.to_lowercase().contains(q))
                        })
                    })
                    .map(summary)
                    .collect(),
            )
        }
        ["playlist", "list"] => json!(read()?.playlists()?),
        ["playlist", "show", id] => {
            let (playlist, entries, tracks) = read()?.manual_playlist(id.parse()?)?;
            let items = entries
                .iter()
                .zip(&tracks)
                .map(|(e, t)| json!({"entry_id":e.id,"position":e.position,"track":summary(t)}))
                .collect::<Vec<_>>();
            json!({"playlist":playlist,"items":items})
        }
        ["playlist", "export", id] | ["playlist", "export", id, "--m3u8"] => {
            let (p, entries, tracks) = read()?.manual_playlist(id.parse()?)?;
            if args.len() == 4 {
                let mut text = String::from("#EXTM3U\n");
                for track in tracks {
                    let path = file_uri_to_path(&track.uri).ok_or("expected a local file URI")?;
                    let line = path.to_str().ok_or("non-UTF-8 path")?;
                    if line.contains(['\r', '\n']) || !path.is_absolute() {
                        return Err("invalid M3U8 path".into());
                    }
                    text.push_str(line);
                    text.push('\n');
                }
                return Ok(Output::M3u(text));
            }
            json!({"version":1,"id":p.id,"name":p.name,"tracks":entries.iter().map(|e|json!({"id":e.track_id})).collect::<Vec<_>>()})
        }
        ["playlist", "create", name] => json!(write()?.create_playlist(name)?),
        ["playlist", "import", source] | ["playlist", "import", source, "--dry-run"] => {
            let reader = read()?;
            let plan = load(&reader, source)?;
            if args.len() == 4 {
                reader.validate_playlist(plan.id, &plan.name, &plan.tracks)?;
                json!({"dry_run":true,"id":plan.id,"name":plan.name.trim(),"track_count":plan.tracks.len(),"track_ids":plan.tracks})
            } else {
                let playlist =
                    write()?.create_playlist_with_tracks(plan.id, &plan.name, &plan.tracks)?;
                json!({"playlist":playlist,"track_count":plan.tracks.len()})
            }
        }
        ["playlist", "rename", id, name] => {
            let id: PlaylistId = id.parse()?;
            write()?.rename_playlist(id, name)?;
            json!({"id":id,"name":name.trim()})
        }
        ["playlist", "delete", id, "--yes"] => {
            let id: PlaylistId = id.parse()?;
            write()?.delete_playlist(id)?;
            json!({"deleted":id})
        }
        ["playlist", "add", id, track] => {
            let entry = write()?.add_unique(id.parse()?, track.parse()?)?;
            json!({"added":entry.is_some(),"entry_id":entry.map(|e|e.id)})
        }
        ["playlist", "remove", id, entry] | ["playlist", "move", id, entry, _] => {
            let position = args.get(4).map(|s| s.parse()).transpose()?;
            let entry = entry.parse()?;
            write()?.edit_manual_entry(id.parse()?, entry, position)?;
            json!({"entry_id":entry,"position":position})
        }
        _ => return Err("invalid arguments, see wavora --help".into()),
    };
    Ok(Output::Json(value))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    #[serde(default)]
    id: PlaylistId,
    name: String,
    tracks: Vec<Reference>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Reference {
    ById {
        id: TrackId,
    },
    Metadata {
        title: String,
        artist: String,
        album: Option<String>,
    },
}

struct Plan {
    id: PlaylistId,
    name: String,
    tracks: Vec<TrackId>,
}

const LIMIT: u64 = 16 * 1024 * 1024;

fn load(reader: &CatalogReader, source: &str) -> Result<Plan> {
    let path = Path::new(source);
    let input: Box<dyn Read> = if source == "--stdin" {
        Box::new(std::io::stdin())
    } else {
        Box::new(std::fs::File::open(path)?)
    };
    let mut data = String::new();
    input.take(LIMIT + 1).read_to_string(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("playlist exceeds 16 MiB".into());
    }
    let data = data.trim_start_matches('\u{feff}');
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u8"))
    {
        return load_m3u(reader, path, data);
    }
    let doc: Document = serde_json::from_str(data)?;
    if doc.version != 1 {
        return Err("unsupported playlist version".into());
    }
    // Index metadata only for documents that need it. None records an
    // ambiguity, including different recordings on the same album.
    let mut index = HashMap::new();
    if doc
        .tracks
        .iter()
        .any(|reference| matches!(reference, Reference::Metadata { .. }))
    {
        for track in reader.available_tracks()? {
            for album in [None, Some(track.album)] {
                index
                    .entry((track.title.clone(), track.artist.clone(), album))
                    .and_modify(|id| *id = None)
                    .or_insert(Some(track.id));
            }
        }
    }
    let mut tracks = Vec::with_capacity(doc.tracks.len());
    for (i, reference) in doc.tracks.into_iter().enumerate() {
        tracks.push(match reference {
            Reference::ById { id } => id,
            Reference::Metadata {
                title,
                artist,
                album,
            } => match index.get(&(title, artist, album)) {
                Some(Some(id)) => *id,
                Some(None) => {
                    return Err(format!("tracks[{i}]: ambiguous, specify a track ID").into());
                }
                None => return Err(format!("tracks[{i}]: no exact match").into()),
            },
        });
    }
    Ok(Plan {
        id: doc.id,
        name: doc.name,
        tracks,
    })
}

fn load_m3u(reader: &CatalogReader, path: &Path, data: &str) -> Result<Plan> {
    let name = path
        .file_stem()
        .and_then(|n| n.to_str())
        .ok_or("missing playlist name")?
        .to_owned();
    let base = path.parent().unwrap_or(Path::new("."));
    let mut tracks = Vec::new();
    for (i, line) in data.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.contains("://") && !line.starts_with("file://") {
            return Err(format!("line {}: only local files supported", i + 1).into());
        }
        let candidate = file_uri_to_path(line).unwrap_or_else(|| base.join(line));
        let uri = path_to_file_uri(&candidate.canonicalize()?);
        tracks.push(
            reader
                .track_id_for_uri(&uri)?
                .ok_or_else(|| format!("line {}: track not indexed", i + 1))?,
        );
    }
    Ok(Plan {
        id: PlaylistId::new(),
        name,
        tracks,
    })
}
