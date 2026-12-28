//! Exercise the actual scanner, app startup, cache worker and playback worker.
use super::*;
use rusqlite::Connection;
use wavora_library::LyricsCache;
use wavora_media::{LyricsOrigin, lyrics_source_key};

fn startup(root: &Path, music: &Path, expect_unchanged: bool) -> App {
    let config = AppConfig {
        library_roots: vec![music.to_owned()],
        scan_policy: ScanPolicy::Startup,
        ..AppConfig::default()
    };
    let mut app = App::new(
        config,
        PersistenceStore::in_dir(root),
        &[],
        SharedVisualState::default(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut unchanged = false;
    loop {
        assert!(Instant::now() < deadline, "startup scan did not finish");
        let Ok(event) = app.scanner.try_recv() else {
            std::thread::yield_now();
            continue;
        };
        if let LibraryEvent::Error(message) = &event {
            panic!("{message}");
        }
        unchanged |= matches!(event, LibraryEvent::TrackUnchanged { .. });
        let finished = matches!(event, LibraryEvent::ScanFinished { .. });
        app.apply_library_events([event]);
        if finished {
            break;
        }
    }
    assert_eq!(app.tracks().len(), 1);
    assert_eq!(unchanged, expect_unchanged);
    app
}

#[test]
fn lyrics_index_v2_startup_backfills_real_flac_and_restores_playback() {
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
    let mut app = startup(root, &music, false);
    let track = app.tracks()[0].clone();
    let signature = app.catalog.audio_signature(track.id).unwrap().unwrap();
    app.catalog.set_favorite(track.id, true).unwrap();
    drop(app);

    // Restore the shipped v2 table shape and discard derived data. No track
    // is selected, so playback cannot populate the cache during backfill.
    Connection::open(store.catalog_path())
        .unwrap()
        .execute_batch("ALTER TABLE tracks DROP COLUMN metadata_version; PRAGMA user_version=2;")
        .unwrap();
    std::fs::remove_dir_all(store.cache_dir()).unwrap();
    let mut upgraded = startup(root, &music, true);
    assert_eq!(upgraded.tracks()[0].id, track.id);
    assert!(upgraded.tracks()[0].favorite);
    assert!(upgraded.current_track().is_none());
    let cache = LyricsCache::open(store.cache_dir()).unwrap();
    let key = lyrics_source_key(&track.uri, track.duration_ms, &signature).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cache.contains(track.id, &key) {
        assert!(Instant::now() < deadline, "no backfill for unchanged FLAC");
        std::thread::yield_now();
    }
    let loaded = cache.lookup(track.id, &key).unwrap().unwrap();
    assert!(matches!(loaded.origin, LyricsOrigin::Embedded { .. }));
    assert_eq!(
        loaded.content.timeline().unwrap().cues[0].texts[0].text,
        "海风"
    );
    upgraded.catalog.set_last_track(track.id).unwrap();
    drop(upgraded);
    drop(cache);

    let mut restored = startup(root, &music, true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while restored.lyrics_text().is_none() {
        assert!(Instant::now() < deadline, "playback did not restore lyrics");
        restored.poll_playback_io();
        std::thread::yield_now();
    }
    assert_eq!(restored.lyrics_text().unwrap().lines().next(), Some("海风"));
    assert_eq!(restored.catalog.recent_tracks(1).unwrap().len(), 0);
}

#[test]
fn lyrics_index_resume_in_manual_mode_and_rebuild_after_sidecar_change() {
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
    let app = startup(root, &music, false);
    let track = app.tracks()[0].clone();
    let signature = app.catalog.audio_signature(track.id).unwrap().unwrap();
    drop(app);

    // Simulate shutdown immediately after the durable reset was committed.
    let mut cache = LyricsCache::open(store.cache_dir()).unwrap();
    cache.begin_rebuild().unwrap();
    drop(cache);
    let config = AppConfig {
        scan_policy: ScanPolicy::Manual,
        ..AppConfig::default()
    };
    let mut app = App::new(config, store.clone(), &[], SharedVisualState::default()).unwrap();
    let cache = LyricsCache::open(store.cache_dir()).unwrap();
    let completed = |app: &mut App| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.poll_lyrics_rebuild();
            match app.lyrics_rebuild_status() {
                LyricsRebuild::Finished { checked, skipped } => {
                    assert_eq!((checked, skipped), (1, 0));
                    break;
                }
                LyricsRebuild::Failed => panic!("rebuild failed"),
                _ => assert!(Instant::now() < deadline, "rebuild timed out"),
            }
            std::thread::yield_now();
        }
        assert!(!cache.rebuild_pending().unwrap());
        let key = lyrics_source_key(&track.uri, track.duration_ms, &signature).unwrap();
        cache.lookup(track.id, &key).unwrap().unwrap().origin
    };
    assert!(matches!(completed(&mut app), LyricsOrigin::Embedded { .. }));
    let sidecar = audio.with_extension("lrc");
    std::fs::write(&sidecar, "[00:00.01]new lyrics").unwrap();
    app.rebuild_lyrics_index();
    assert_eq!(completed(&mut app), LyricsOrigin::Sidecar(sidecar));
    assert_eq!(
        app.catalog.audio_signature(track.id).unwrap(),
        Some(signature)
    );
    assert_eq!(app.catalog.recent_tracks(1).unwrap().len(), 0);
}
