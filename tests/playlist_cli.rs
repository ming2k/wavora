//! Exercise the shipped binary with isolated storage and no display server.
#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use wavora_domain::{PlaylistId, Track, TrackId};
use wavora_library::Catalog;
use wavora_media::{AcousticFingerprint, FileIdentity, ScannedTrack, path_to_file_uri};

fn invoke(root: &Path, args: &[&str], input: &str, success: bool) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_wavora"))
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_DATA_HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_CACHE_HOME", root)
        .env("XDG_STATE_HOME", root)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.success(), success, "{args:?}: {out:?}");
    if !success {
        assert_eq!(out.stdout, b"");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert!(err["error"].is_string());
    }
    String::from_utf8(out.stdout).unwrap()
}

fn seed(root: &Path) -> Vec<TrackId> {
    let mut catalog = Catalog::open(root.join("wavora/library.sqlite3")).unwrap();
    ["A", "B", "B"]
        .into_iter()
        .zip(1_u8..)
        .map(|(title, n)| {
            let path = root.join(format!("曲 {n}.flac"));
            fs::write(&path, [n]).unwrap();
            let mut track = Track::from_path(TrackId::new(), path_to_file_uri(&path), &path);
            track.title = title.into();
            track.artist = "Test".into();
            catalog
                .reconcile(&ScannedTrack {
                    path,
                    track,
                    file: FileIdentity {
                        device: Some(1),
                        inode: Some(n.into()),
                        size_bytes: 1,
                        modified_ns: 1,
                    },
                    audio_signature: [n; 32],
                    acoustic_fingerprint: AcousticFingerprint::from_parts(1, vec![]),
                })
                .unwrap()
                .id
        })
        .collect()
}

#[test]
fn playlist_cli_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ids = seed(root);
    let run = |args: &[&str], input: &str| -> Value {
        serde_json::from_str(&invoke(root, args, input, true)).unwrap()
    };
    assert_eq!(
        run(&["library", "search", "test", "--json"], "")
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let id = PlaylistId::new().to_string();
    let doc=json!({"version":1,"name":"夜","id":id,"tracks":[{"id":ids[1]},{"title":"A","artist":"Test"},{"id":ids[1]}]}).to_string();
    let import = ["playlist", "import", "--stdin"];
    let dry = run(&["playlist", "import", "--stdin", "--dry-run"], &doc);
    assert_eq!(dry["track_ids"], json!([ids[1], ids[0], ids[1]]));
    assert_eq!(run(&["playlist", "list"], ""), json!([]));
    let created = run(&import, &doc);
    assert_eq!(created, run(&import, &doc));
    let show = ["playlist", "show", &id];
    let items = run(&show, "")["items"].clone();
    assert_eq!(items[0]["track"]["id"], json!(ids[1]));
    assert_eq!(items[1]["track"]["id"], json!(ids[0]));
    assert_ne!(items[0]["entry_id"], items[2]["entry_id"]);
    let exported = run(&["playlist", "export", &id], "");
    assert_eq!(created, run(&import, &exported.to_string()));
    let m3u = invoke(root, &["playlist", "export", &id, "--m3u8"], "", true);
    fs::write(root.join("mix.m3u8"), m3u).unwrap();
    assert_eq!(
        run(&["playlist", "import", "mix.m3u8", "--dry-run"], "")["track_ids"],
        dry["track_ids"]
    );
    let entry = items[2]["entry_id"].to_string();
    run(&["playlist", "move", &id, &entry, "0"], "");
    assert_eq!(run(&show, "")["items"][0]["entry_id"], items[2]["entry_id"]);
    run(&["playlist", "remove", &id, &entry], "");
    assert_eq!(
        run(&["playlist", "add", &id, &ids[1].to_string()], "")["added"],
        false
    );
    assert_eq!(
        run(&["playlist", "add", &id, &ids[2].to_string()], "")["added"],
        true
    );
    run(&["playlist", "rename", &id, "Changed"], "");
    invoke(root, &import, &doc, false);
    invoke(root, &["playlist", "delete", &id], "", false);
    assert_eq!(run(&show, "")["playlist"]["name"], "Changed");
    run(&["playlist", "delete", &id, "--yes"], "");
    assert_eq!(run(&["playlist", "list"], ""), json!([]));
}

#[test]
fn playlist_cli_rejects_invalid_documents_without_partial_writes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ids = seed(root);
    for doc in [
        json!({"version":1,"name":"X","tracks":[{"id":ids[0]},{"id":TrackId::new()}]}),
        json!({"version":1,"name":"X","tracks":[{"artist":"Test","title":"B"}]}),
        json!({"version":1,"name":"X","tracks":[{"id":ids[0],"artist":"ignored"}]}),
        json!({"version":2,"name":"X","tracks":[]}),
        json!({"version":1,"name":"  ","tracks":[]}),
    ] {
        invoke(
            root,
            &["playlist", "import", "--stdin"],
            &doc.to_string(),
            false,
        );
    }
    assert_eq!(invoke(root, &["playlist", "list"], "", true).trim(), "[]");
}

#[test]
fn playlist_cli_read_only_preflight_never_initializes_a_catalog() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    invoke(
        root,
        &["playlist", "import", "--stdin", "--dry-run"],
        r#"{"version":1,"name":"New","tracks":[]}"#,
        false,
    );
    assert!(!root.join("wavora/library.sqlite3").exists());
    let created = invoke(root, &["playlist", "create", "First"], "", true);
    assert_eq!(
        serde_json::from_str::<Value>(&created).unwrap()["name"],
        "First"
    );
}

#[test]
fn playlist_cli_m3u8_relative_paths_and_stream_rejection() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ids = seed(root);
    fs::create_dir(root.join("lists")).unwrap();
    let path = root.join("lists/local.m3u8");
    fs::write(&path, "\u{feff}#EXTM3U\r\n../曲 2.flac\r\n../曲 1.flac\r\n").unwrap();
    let args = ["playlist", "import", "lists/local.m3u8"];
    let created: Value = serde_json::from_str(&invoke(root, &args, "", true)).unwrap();
    let id = created["playlist"]["id"].as_str().unwrap();
    let exported: Value =
        serde_json::from_str(&invoke(root, &["playlist", "export", id], "", true)).unwrap();
    assert_eq!(exported["tracks"], json!([{"id":ids[1]},{"id":ids[0]}]));
    fs::write(path, "https://example.invalid/stream\n").unwrap();
    invoke(root, &args, "", false);
}
