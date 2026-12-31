//! Headless adapter. Only mutations open a writable catalog.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use wavora_domain::{Playlist, PlaylistId, Track, TrackId};
use wavora_library::{Catalog, CatalogReader};
use wavora_media::{file_uri_to_path, path_to_file_uri};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const PLAYLIST_SCHEMA_VERSION: u32 = 1;

pub const HELP: &str = "  wavora library list | search QUERY
  wavora playlist list | show ID | create NAME | rename ID NAME
  wavora playlist describe ID DESCRIPTION
  wavora playlist add ID TRACK_ID | remove ID ENTRY_ID | move ID ENTRY_ID POSITION
  wavora playlist delete ID --yes
  wavora playlist import (FILE | --stdin) [--dry-run] [--new-id]
  wavora playlist export ID [--m3u8]

Commands print JSON by default (optional trailing --json). Positions start at 0.
Import UTF-8 .m3u/.m3u8 paths or JSON v1, e.g. {\"version\":1,\"name\":\"Mix\",\"tracks\":[]}.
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
    let trailing_json = args.last() == Some(&"--json");
    if trailing_json {
        args.pop();
    }
    let path = wavora_app::PersistenceStore::discover()?.catalog_path();
    let mut stdout = std::io::stdout().lock();
    match execute(&path, &args, trailing_json)? {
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

#[derive(Serialize)]
struct PlaylistView {
    #[serde(flatten)]
    playlist: Playlist,
    description: String,
}

#[derive(Default)]
struct ImportOptions {
    dry_run: bool,
    new_id: bool,
}

fn parse_import_flags(flags: &[&str]) -> Result<ImportOptions> {
    let mut options = ImportOptions::default();
    for &flag in flags {
        match flag {
            "--dry-run" if !options.dry_run => options.dry_run = true,
            "--new-id" if !options.new_id => options.new_id = true,
            _ => return Err("invalid arguments, see wavora --help".into()),
        }
    }
    Ok(options)
}

fn summary(t: &Track) -> Value {
    json!({"id":t.id,"title":t.title,"artist":t.artist,"album":t.album,"duration_ms":t.duration_ms,
        "codec":t.codec,"favorite":t.favorite,"available":t.available})
}

fn execute(path: &Path, args: &[&str], trailing_json: bool) -> Result<Output> {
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
        ["playlist", "list"] => {
            let playlists = read()?
                .manual_playlists()?
                .into_iter()
                .map(|summary| PlaylistView {
                    playlist: summary.playlist,
                    description: summary.description,
                })
                .collect::<Vec<_>>();
            serde_json::to_value(playlists)?
        }
        ["playlist", "show", id] => {
            let manual = read()?.manual_playlist(id.parse()?)?;
            let items = manual
                .entries
                .iter()
                .zip(&manual.tracks)
                .map(|(e, t)| json!({"entry_id":e.id,"position":e.position,"track":summary(t)}))
                .collect::<Vec<_>>();
            json!({
                "playlist": PlaylistView {
                    playlist: manual.playlist,
                    description: manual.description,
                },
                "items": items,
            })
        }
        ["playlist", "export", id] | ["playlist", "export", id, "--m3u8"] => {
            let export_m3u8 = args.len() == 4;
            if export_m3u8 && trailing_json {
                return Err("cannot combine --m3u8 and --json".into());
            }
            let manual = read()?.manual_playlist(id.parse()?)?;
            if export_m3u8 {
                let mut text = String::from("#EXTM3U\n");
                for track in manual.tracks {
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
            let doc = PlaylistDocument {
                version: PLAYLIST_SCHEMA_VERSION,
                id: manual.playlist.id,
                name: manual.playlist.name,
                description: (!manual.description.is_empty()).then_some(manual.description),
                tracks: manual
                    .entries
                    .into_iter()
                    .map(|entry| TrackReference::ById { id: entry.track_id })
                    .collect(),
            };
            serde_json::to_value(doc)?
        }
        ["playlist", "create", name] => serde_json::to_value(PlaylistView {
            playlist: write()?.create_playlist(name)?,
            description: String::new(),
        })?,
        ["playlist", "import", source, flags @ ..] => {
            if matches!(*source, "--dry-run" | "--new-id") {
                return Err("invalid arguments, see wavora --help".into());
            }
            let options = parse_import_flags(flags)?;
            let reader = read()?;
            let mut plan = load(&reader, source)?;
            if options.new_id {
                plan.id = PlaylistId::new();
            }
            let description = plan.description.trim();
            if options.dry_run {
                reader.validate_playlist(plan.id, &plan.name, description, &plan.tracks)?;
                json!({
                    "dry_run": true,
                    "id": plan.id,
                    "name": plan.name.trim(),
                    "description": description,
                    "track_count": plan.tracks.len(),
                    "track_ids": plan.tracks,
                })
            } else {
                let playlist = write()?.create_playlist_with_description(
                    plan.id,
                    &plan.name,
                    description,
                    &plan.tracks,
                )?;
                json!({
                    "playlist": PlaylistView {
                        playlist,
                        description: description.to_owned(),
                    },
                    "track_count": plan.tracks.len(),
                })
            }
        }
        ["playlist", "rename", id, name] => {
            let id: PlaylistId = id.parse()?;
            write()?.rename_playlist(id, name)?;
            json!({"id":id,"name":name.trim()})
        }
        ["playlist", "describe", id, description] => {
            let id: PlaylistId = id.parse()?;
            write()?.set_playlist_description(id, description)?;
            json!({"id":id,"description":description.trim()})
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaylistDocument {
    version: u32,
    #[serde(default)]
    id: PlaylistId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    tracks: Vec<TrackReference>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum TrackReference {
    ById {
        id: TrackId,
    },
    Metadata {
        title: String,
        artist: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        album: Option<String>,
    },
}

struct Plan {
    id: PlaylistId,
    name: String,
    description: String,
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
    if source != "--stdin"
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u8") || ext.eq_ignore_ascii_case("m3u"))
    {
        return load_m3u(reader, path, data);
    }
    let doc: PlaylistDocument = serde_json::from_str(data)?;
    if doc.version != PLAYLIST_SCHEMA_VERSION {
        return Err("unsupported playlist version".into());
    }
    // Index metadata only for documents that need it. None records an
    // ambiguity, including different recordings on the same album.
    let mut index = HashMap::new();
    if doc
        .tracks
        .iter()
        .any(|reference| matches!(reference, TrackReference::Metadata { .. }))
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
            TrackReference::ById { id } => id,
            TrackReference::Metadata {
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
        description: doc.description.unwrap_or_default(),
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
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.contains("://") && !line.starts_with("file://") {
            return Err(format!("line {}: only local files supported", i + 1).into());
        }
        let candidate = file_uri_to_path(line).unwrap_or_else(|| base.join(line));
        let canonical = candidate
            .canonicalize()
            .map_err(|error| format!("line {}: {error}", i + 1))?;
        let uri = path_to_file_uri(&canonical);
        tracks.push(
            reader
                .track_id_for_uri(&uri)?
                .ok_or_else(|| format!("line {}: track not indexed", i + 1))?,
        );
    }
    Ok(Plan {
        id: PlaylistId::new(),
        name,
        description: String::new(),
        tracks,
    })
}
