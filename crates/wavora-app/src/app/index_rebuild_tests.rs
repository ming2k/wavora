//! End-to-end tests for unified versioned index backfill, manual rebuild,
//! interrupted-rebuild resumption, retired cache cleanup, and on-demand lyrics.
use super::*;
use rusqlite::Connection;
use wavora_media::{ArtworkDiskCache, LyricsOrigin, METADATA_INDEX_VERSION};

fn drain_until_idle(app: &mut App, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        app.tick();
        if !app.scanning && !app.index_rebuild_status().busy() {
            break;
        }
        assert!(Instant::now() < deadline, "library work timed out");
        std::thread::yield_now();
    }
}

fn seed_library(root: &Path, music: &Path, scan_policy: ScanPolicy) -> App {
    let config = AppConfig {
        library_roots: vec![music.to_owned()],
        scan_policy,
        ..AppConfig::default()
    };
    let mut app = App::new(
        config,
        PersistenceStore::in_dir(root),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    if scan_policy == ScanPolicy::Startup {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            assert!(Instant::now() < deadline, "startup scan timed out");
            let Ok(event) = app.scanner.try_recv() else {
                std::thread::yield_now();
                continue;
            };
            if let LibraryEvent::Error(message) = &event {
                panic!("{message}");
            }
            let finished = matches!(event, LibraryEvent::ScanFinished { .. });
            app.apply_library_events([event]);
            if finished {
                break;
            }
        }
    }
    app
}

#[test]
fn manual_mode_auto_backfills_stale_metadata_without_touching_unimported_files() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let music = root.join("music");
    std::fs::create_dir(&music).unwrap();
    let audio = music.join("song.flac");
    std::fs::write(
        &audio,
        include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
    )
    .unwrap();
    let store = PersistenceStore::in_dir(root);
    let mut app = seed_library(root, &music, ScanPolicy::Startup);
    assert_eq!(app.tracks().len(), 1);
    let track = app.tracks()[0].clone();
    let signature = app.catalog.audio_signature(track.id).unwrap().unwrap();
    app.catalog.set_favorite(track.id, true).unwrap();
    let playlist = app.catalog.create_playlist("Keep").unwrap();
    app.catalog.add_to_playlist(playlist.id, track.id).unwrap();
    drop(app);

    // Simulate a schema/parser upgrade leaving an older metadata_version and
    // outdated title, plus an unimported sibling file in the folder.
    let extra = music.join("new_unscanned.flac");
    std::fs::write(
        &extra,
        include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
    )
    .unwrap();
    Connection::open(store.catalog_path())
        .unwrap()
        .execute(
            "UPDATE tracks SET title = 'Outdated Title', metadata_version = 0",
            [],
        )
        .unwrap();

    // Launch in Manual mode: stale rows must backfill automatically while
    // respecting manual scan policy (the unimported sibling stays undiscovered).
    let mut app = seed_library(root, &music, ScanPolicy::Manual);
    assert!(app.index_rebuild_status().busy());
    drain_until_idle(&mut app, Duration::from_secs(5));

    assert_eq!(
        app.index_rebuild_status(),
        IndexRebuild::Finished {
            updated: 1,
            skipped: 0,
            automatic: true,
        }
    );
    assert_eq!(app.tracks().len(), 1);
    assert_eq!(app.tracks()[0].id, track.id);
    assert_eq!(app.tracks()[0].title, track.title);
    assert!(app.tracks()[0].favorite);
    assert_eq!(
        app.catalog.playlist_tracks(playlist.id).unwrap()[0].id,
        track.id
    );
    assert_eq!(
        app.catalog.audio_signature(track.id).unwrap(),
        Some(signature)
    );
    let evidence = app.catalog.audio_evidence_cache().unwrap();
    assert_eq!(
        evidence[&audio.canonicalize().unwrap()].metadata_version,
        METADATA_INDEX_VERSION
    );
    assert!(!evidence[&audio.canonicalize().unwrap()].needs_index_refresh());
}

#[test]
fn manual_rebuild_refreshes_metadata_artwork_and_on_demand_lyrics_preserving_user_state() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let music = root.join("music");
    std::fs::create_dir(&music).unwrap();
    let audio = music.join("song.flac");
    std::fs::write(
        &audio,
        include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
    )
    .unwrap();
    let store = PersistenceStore::in_dir(root);
    let mut app = seed_library(root, &music, ScanPolicy::Startup);
    assert_eq!(app.tracks().len(), 1);
    let track = app.tracks()[0].clone();
    let signature = app.catalog.audio_signature(track.id).unwrap().unwrap();
    app.catalog.set_favorite(track.id, true).unwrap();
    app.catalog.record_played(track.id).unwrap();
    let playlist = app.catalog.create_playlist("Favorites Plus").unwrap();
    app.catalog.add_to_playlist(playlist.id, track.id).unwrap();

    // Plant a stale thumbnail in the disk artwork cache and a corrupt title in SQLite.
    let artwork_cache = ArtworkDiskCache::new(store.artwork_cache_dir());
    let orphan_hash = [0xEE_u8; 32];
    let orphan_path = artwork_cache.path_for(&orphan_hash);
    std::fs::create_dir_all(orphan_path.parent().unwrap()).unwrap();
    std::fs::write(&orphan_path, b"stale-thumbnail").unwrap();
    assert!(artwork_cache.contains(&orphan_hash));

    Connection::open(store.catalog_path())
        .unwrap()
        .execute("UPDATE tracks SET title = 'Corrupt Cached Title'", [])
        .unwrap();

    // Add a new sidecar lyric while the track is selected.
    let sidecar = audio.with_extension("lrc");
    std::fs::write(&sidecar, "[00:00.01]rebuilt lyric").unwrap();
    app.current_index = Some(0);
    let initial_artwork_gen = app.artwork_generation();

    app.rebuild_library_index();
    assert!(app.index_rebuild_status().busy());
    // Duplicate clicks while busy are ignored.
    app.rebuild_library_index();
    drain_until_idle(&mut app, Duration::from_secs(5));

    assert_eq!(
        app.index_rebuild_status(),
        IndexRebuild::Finished {
            updated: 1,
            skipped: 0,
            automatic: false,
        }
    );
    assert!(app.artwork_generation() > initial_artwork_gen);
    assert!(!artwork_cache.contains(&orphan_hash));
    assert_eq!(app.tracks()[0].id, track.id);
    assert_eq!(app.tracks()[0].title, track.title);
    assert!(app.tracks()[0].favorite);
    assert_eq!(
        app.catalog.playlist_tracks(playlist.id).unwrap()[0].id,
        track.id
    );
    assert_eq!(app.catalog.recent_tracks(1).unwrap().len(), 1);
    assert_eq!(
        app.catalog.audio_signature(track.id).unwrap(),
        Some(signature)
    );

    // On-demand lyrics refresh picks up the newly added sidecar immediately.
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.lyrics_text().as_deref() != Some("rebuilt lyric") {
        assert!(Instant::now() < deadline, "on-demand lyrics did not load");
        app.poll_playback_io();
        std::thread::yield_now();
    }
    assert!(matches!(app.lyrics_origin(), Some(LyricsOrigin::Sidecar(p)) if p == &sidecar));
}

#[test]
fn startup_removes_retired_lyrics_cache_and_loads_embedded_lyrics_on_demand() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let music = root.join("music");
    std::fs::create_dir(&music).unwrap();
    let audio = music.join("song.flac");
    std::fs::write(
        &audio,
        include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
    )
    .unwrap();
    let store = PersistenceStore::in_dir(root);
    std::fs::create_dir_all(store.cache_dir()).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        std::fs::write(
            store.cache_dir().join(format!("lyrics-v1.sqlite3{suffix}")),
            b"retired",
        )
        .unwrap();
    }

    let mut app = seed_library(root, &music, ScanPolicy::Startup);
    for suffix in ["", "-wal", "-shm"] {
        assert!(
            !store
                .cache_dir()
                .join(format!("lyrics-v1.sqlite3{suffix}"))
                .exists(),
            "retired lyrics cache file should be cleaned up on launch"
        );
    }
    let track = app.tracks()[0].clone();
    app.catalog.set_last_track(track.id).unwrap();
    drop(app);

    let mut restored = seed_library(root, &music, ScanPolicy::Manual);
    let deadline = Instant::now() + Duration::from_secs(5);
    while restored.lyrics_text().is_none() {
        assert!(Instant::now() < deadline, "embedded lyrics did not load");
        restored.poll_playback_io();
        std::thread::yield_now();
    }
    assert!(matches!(
        restored.lyrics_origin(),
        Some(LyricsOrigin::Embedded { .. })
    ));
    assert_eq!(restored.lyrics_text().unwrap().lines().next(), Some("海风"));
    assert!(!store.cache_dir().join("lyrics-v1.sqlite3").exists());
}

#[test]
fn interrupted_rebuild_resumes_only_remaining_tracks_on_restart() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let music = root.join("music");
    std::fs::create_dir(&music).unwrap();
    let a = music.join("a.flac");
    let b = music.join("b.flac");
    for path in [&a, &b] {
        std::fs::write(
            path,
            include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
    }
    let store = PersistenceStore::in_dir(root);
    let app = seed_library(root, &music, ScanPolicy::Startup);
    assert_eq!(app.tracks().len(), 2);
    drop(app);

    // Simulate a manual rebuild interrupted after track `a` already committed
    // (`metadata_version = CURRENT`) while track `b` still sits at 0.
    Connection::open(store.catalog_path())
        .unwrap()
        .execute(
            "UPDATE tracks SET title = 'Pending Rebuild', metadata_version = 0 WHERE path = ?1",
            rusqlite::params![b.canonicalize().unwrap().to_string_lossy().as_ref()],
        )
        .unwrap();

    let mut resumed = seed_library(root, &music, ScanPolicy::Manual);
    assert_eq!(
        resumed.index_rebuild_status(),
        IndexRebuild::Running {
            updated: 0,
            total: 1,
            automatic: true,
        }
    );
    drain_until_idle(&mut resumed, Duration::from_secs(5));
    assert_eq!(
        resumed.index_rebuild_status(),
        IndexRebuild::Finished {
            updated: 1,
            skipped: 0,
            automatic: true,
        }
    );
    assert!(
        resumed
            .tracks()
            .iter()
            .all(|t| t.title != "Pending Rebuild")
    );
}

#[test]
fn manual_rebuild_spans_multiple_roots_and_loose_tracks_before_finishing() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let dir_a = root.join("root-a");
    let dir_b = root.join("root-b");
    let loose_dir = root.join("loose");
    for d in [&dir_a, &dir_b, &loose_dir] {
        std::fs::create_dir(d).unwrap();
    }
    let track_a = dir_a.join("a.flac");
    let track_b = dir_b.join("b.flac");
    let track_loose = loose_dir.join("loose.flac");
    for path in [&track_a, &track_b, &track_loose] {
        std::fs::write(
            path,
            include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
    }
    let store = PersistenceStore::in_dir(root);
    let config = AppConfig {
        library_roots: vec![dir_a.clone(), dir_b.clone()],
        scan_policy: ScanPolicy::Startup,
        ..AppConfig::default()
    };
    let mut app = App::new(
        config,
        store.clone(),
        std::slice::from_ref(&track_loose),
        SharedVisualState::default(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.tracks().len() < 3 || app.scanning {
        assert!(
            Instant::now() < deadline,
            "initial multi-root scan timed out"
        );
        app.tick();
        std::thread::yield_now();
    }
    assert_eq!(app.tracks().len(), 3);

    Connection::open(store.catalog_path())
        .unwrap()
        .execute("UPDATE tracks SET title = 'Stale'", [])
        .unwrap();

    app.rebuild_library_index();
    assert!(app.index_rebuild_status().busy());
    drain_until_idle(&mut app, Duration::from_secs(5));

    assert_eq!(
        app.index_rebuild_status(),
        IndexRebuild::Finished {
            updated: 3,
            skipped: 0,
            automatic: false,
        }
    );
    assert!(app.tracks().iter().all(|t| t.title != "Stale"));
}

#[test]
fn manual_mode_stays_idle_when_catalog_index_is_up_to_date() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let music = root.join("music");
    std::fs::create_dir(&music).unwrap();
    let audio = music.join("song.flac");
    std::fs::write(
        &audio,
        include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
    )
    .unwrap();
    let app = seed_library(root, &music, ScanPolicy::Startup);
    assert_eq!(app.tracks().len(), 1);
    drop(app);

    let mut manual = seed_library(root, &music, ScanPolicy::Manual);
    assert_eq!(manual.index_rebuild_status(), IndexRebuild::Idle);
    assert!(!manual.scanning);
    manual.tick();
    assert_eq!(manual.index_rebuild_status(), IndexRebuild::Idle);
    assert!(!manual.scanning);
}

#[test]
fn manual_rebuild_reports_failure_for_offline_root_while_finishing_healthy_roots() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let online = root.join("online");
    let offline = root.join("offline");
    std::fs::create_dir(&online).unwrap();
    std::fs::create_dir(&offline).unwrap();
    let online_audio = online.join("a.flac");
    let offline_audio = offline.join("b.flac");
    for path in [&online_audio, &offline_audio] {
        std::fs::write(
            path,
            include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
    }
    let store = PersistenceStore::in_dir(root);
    let config = AppConfig {
        library_roots: vec![offline.clone(), online.clone()],
        scan_policy: ScanPolicy::Startup,
        ..AppConfig::default()
    };
    let mut app = App::new(config, store.clone(), &[], SharedVisualState::default()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.tracks().len() < 2 || app.scanning {
        assert!(
            Instant::now() < deadline,
            "initial dual-root scan timed out"
        );
        app.tick();
        std::thread::yield_now();
    }

    // Take the first root offline and stale both titles in SQLite.
    std::fs::remove_dir_all(&offline).unwrap();
    Connection::open(store.catalog_path())
        .unwrap()
        .execute("UPDATE tracks SET title = 'Stale'", [])
        .unwrap();

    app.rebuild_library_index();
    assert!(app.index_rebuild_status().busy());
    drain_until_idle(&mut app, Duration::from_secs(5));

    assert_eq!(app.index_rebuild_status(), IndexRebuild::Failed);
    // Offline track was NOT tombstoned, while the online track refreshed cleanly.
    assert_eq!(app.tracks().len(), 2);
    let online_uri = wavora_media::path_to_file_uri(&online_audio.canonicalize().unwrap());
    let online_track = app
        .tracks()
        .iter()
        .find(|t| t.uri == online_uri)
        .expect("online track present");
    assert_ne!(online_track.title, "Stale");
}

#[test]
fn adding_folder_during_rebuild_does_not_corrupt_fifo_completion_boundary() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let initial = root.join("initial");
    let added = root.join("added");
    std::fs::create_dir(&initial).unwrap();
    std::fs::create_dir(&added).unwrap();
    let track_initial = initial.join("first.flac");
    let track_added = added.join("second.flac");
    for path in [&track_initial, &track_added] {
        std::fs::write(
            path,
            include_bytes!("../../../wavora-media/tests/fixtures/lyric.flac"),
        )
        .unwrap();
    }
    let mut app = seed_library(root, &initial, ScanPolicy::Startup);
    assert_eq!(app.tracks().len(), 1);

    app.rebuild_library_index();
    assert!(app.index_rebuild_status().busy());
    app.add_music_folder_by_uri(&wavora_media::path_to_file_uri(&added));

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.tracks().len() < 2 || app.scanning || app.index_rebuild_status().busy() {
        assert!(Instant::now() < deadline, "rebuild + add folder timed out");
        app.tick();
        std::thread::yield_now();
    }
    assert_eq!(
        app.index_rebuild_status(),
        IndexRebuild::Finished {
            updated: 1,
            skipped: 0,
            automatic: false,
        }
    );
    assert_eq!(app.tracks().len(), 2);
}
