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
    assert!(exported.get("description").is_none());
    assert_eq!(created, run(&import, &exported.to_string()));
    let m3u = invoke(root, &["playlist", "export", &id, "--m3u8"], "", true);
    invoke(
        root,
        &["playlist", "export", &id, "--m3u8", "--json"],
        "",
        false,
    );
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
fn playlist_cli_json_backup_round_trip_preserves_description_and_supports_new_id() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ids = seed(root);
    let run = |args: &[&str], input: &str| -> Value {
        serde_json::from_str(&invoke(root, args, input, true)).unwrap()
    };

    let id = PlaylistId::new().to_string();
    let doc = json!({
        "version": 1,
        "id": id,
        "name": "  Night Drive  ",
        "description": "  Late ambient backup  ",
        "tracks": [{"id": ids[0]}, {"id": ids[1]}, {"id": ids[0]}]
    })
    .to_string();

    let dry = run(&["playlist", "import", "--stdin", "--dry-run"], &doc);
    assert_eq!(dry["name"], "Night Drive");
    assert_eq!(dry["description"], "Late ambient backup");
    assert_eq!(dry["track_ids"], json!([ids[0], ids[1], ids[0]]));

    let created = run(&["playlist", "import", "--stdin"], &doc);
    assert_eq!(created["playlist"]["description"], "Late ambient backup");
    // Exact retry with trimmed description is idempotent.
    let canonical = json!({
        "version": 1,
        "id": id,
        "name": "Night Drive",
        "description": "Late ambient backup",
        "tracks": [{"id": ids[0]}, {"id": ids[1]}, {"id": ids[0]}]
    })
    .to_string();
    assert_eq!(created, run(&["playlist", "import", "--stdin"], &canonical));

    // List, show, and export all expose the description.
    let list = run(&["playlist", "list"], "");
    assert_eq!(list[0]["id"], id);
    assert_eq!(list[0]["description"], "Late ambient backup");
    let shown = run(&["playlist", "show", &id], "");
    assert_eq!(shown["playlist"]["description"], "Late ambient backup");

    let exported = run(&["playlist", "export", &id], "");
    assert_eq!(
        exported,
        json!({
            "version": 1,
            "id": id,
            "name": "Night Drive",
            "description": "Late ambient backup",
            "tracks": [{"id": ids[0]}, {"id": ids[1]}, {"id": ids[0]}]
        })
    );

    // Editing description via CLI blocks stale replay with the same ID.
    let described = run(&["playlist", "describe", &id, "  Updated note  "], "");
    assert_eq!(described, json!({"id": id, "description": "Updated note"}));
    invoke(
        root,
        &["playlist", "import", "--stdin"],
        &exported.to_string(),
        false,
    );
    invoke(
        root,
        &["playlist", "import", "--stdin", "--dry-run"],
        &exported.to_string(),
        false,
    );

    // --new-id imports the backup as an independent copy despite the live ID conflict
    // (accepting flags in either order).
    let copy_dry = run(
        &["playlist", "import", "--stdin", "--new-id", "--dry-run"],
        &exported.to_string(),
    );
    assert_ne!(copy_dry["id"], id);
    assert_eq!(copy_dry["description"], "Late ambient backup");
    let copy_dry_rev = run(
        &["playlist", "import", "--stdin", "--dry-run", "--new-id"],
        &exported.to_string(),
    );
    assert_ne!(copy_dry_rev["id"], id);
    assert_ne!(copy_dry_rev["id"], copy_dry["id"]);
    assert_eq!(copy_dry_rev["description"], "Late ambient backup");
    let copy = run(
        &["playlist", "import", "--stdin", "--new-id"],
        &exported.to_string(),
    );
    let copy_id = copy["playlist"]["id"].as_str().unwrap().to_owned();
    assert_ne!(copy_id, id);
    assert_eq!(copy["playlist"]["name"], "Night Drive");
    assert_eq!(copy["playlist"]["description"], "Late ambient backup");
    assert_eq!(copy["track_count"], 3);

    // Clearing description omits the field on export and treats null/empty identically on import.
    let cleared = run(&["playlist", "describe", &id, "   "], "");
    assert_eq!(cleared, json!({"id": id, "description": ""}));
    let cleared_export = run(&["playlist", "export", &id], "");
    assert!(cleared_export.get("description").is_none());
    let null_desc = json!({
        "version": 1,
        "id": id,
        "name": "Night Drive",
        "description": null,
        "tracks": [{"id": ids[0]}, {"id": ids[1]}, {"id": ids[0]}]
    })
    .to_string();
    assert_eq!(
        run(&["playlist", "import", "--stdin"], &null_desc)["playlist"]["description"],
        ""
    );

    // Deleting the original playlist allows lossless backup restore under the same UUID.
    run(&["playlist", "delete", &id, "--yes"], "");
    let restored = run(&["playlist", "import", "--stdin"], &exported.to_string());
    assert_eq!(restored["playlist"]["id"], id);
    assert_eq!(restored["playlist"]["description"], "Late ambient backup");
    assert_eq!(run(&["playlist", "export", &id], ""), exported);

    // Reject malformed/duplicate import flags, missing source, and unknown describe target.
    for bad in [
        &["playlist", "import"][..],
        &["playlist", "import", "--dry-run"][..],
        &["playlist", "import", "--new-id"][..],
        &["playlist", "import", "--stdin", "--dry-run", "--dry-run"][..],
        &["playlist", "import", "--stdin", "--new-id", "--new-id"][..],
        &["playlist", "import", "--stdin", "--unknown"][..],
        &[
            "playlist",
            "describe",
            &PlaylistId::new().to_string(),
            "note",
        ][..],
    ] {
        invoke(root, bad, &exported.to_string(), false);
    }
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
        json!({"version":1,"name":"X","unknown":"nope","tracks":[]}),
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
    let created: Value = serde_json::from_str(&created).unwrap();
    assert_eq!(created["name"], "First");
    assert_eq!(created["description"], "");
}

#[test]
fn playlist_cli_m3u_and_m3u8_relative_paths_and_error_handling() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let ids = seed(root);
    fs::create_dir(root.join("lists")).unwrap();
    let m3u8_path = root.join("lists/local.m3u8");
    fs::write(
        &m3u8_path,
        "\u{feff}#EXTM3U\r\n  #EXTINF:120,Test - B\r\n   \r\n../曲 2.flac\r\n../曲 1.flac\r\n",
    )
    .unwrap();
    let args = ["playlist", "import", "lists/local.m3u8"];
    let created: Value = serde_json::from_str(&invoke(root, &args, "", true)).unwrap();
    let id = created["playlist"]["id"].as_str().unwrap();
    let exported: Value =
        serde_json::from_str(&invoke(root, &["playlist", "export", id], "", true)).unwrap();
    assert_eq!(exported["tracks"], json!([{"id":ids[1]},{"id":ids[0]}]));

    // UTF-8 .m3u files are also accepted on the CLI.
    let m3u_path = root.join("lists/utf8.m3u");
    let uri_track = path_to_file_uri(&root.join("曲 1.flac"));
    fs::write(&m3u_path, format!("#EXTM3U\n{uri_track}\n../曲 2.flac\n")).unwrap();
    let m3u_created: Value = serde_json::from_str(&invoke(
        root,
        &["playlist", "import", "lists/utf8.m3u"],
        "",
        true,
    ))
    .unwrap();
    assert_eq!(m3u_created["playlist"]["name"], "utf8");
    assert_eq!(m3u_created["track_count"], 2);

    // Non-UTF-8 .m3u files fail cleanly without guessing legacy encodings.
    let bad_utf8 = root.join("lists/legacy.m3u");
    fs::write(&bad_utf8, b"\xff\xfe../song.flac\n").unwrap();
    invoke(root, &["playlist", "import", "lists/legacy.m3u"], "", false);

    // Streams and nonexistent paths fail cleanly (with line numbers for broken paths).
    fs::write(&m3u8_path, "https://example.invalid/stream\n").unwrap();
    invoke(root, &args, "", false);
    fs::write(&m3u8_path, "#EXTM3U\n../missing.flac\n").unwrap();
    let missing_out = Command::new(env!("CARGO_BIN_EXE_wavora"))
        .args(args)
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_DATA_HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_CACHE_HOME", root)
        .env("XDG_STATE_HOME", root)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    assert!(!missing_out.status.success());
    let missing_err: Value = serde_json::from_slice(&missing_out.stderr).unwrap();
    assert!(
        missing_err["error"]
            .as_str()
            .unwrap()
            .starts_with("line 2:")
    );
}
