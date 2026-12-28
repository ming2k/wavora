use super::*;
use wavora_app::{AppConfig, PersistenceStore, ScanPolicy};
use wavora_library::Catalog;
use wavora_media::{AcousticFingerprint, FileIdentity, ScannedTrack};

fn sandbox() -> (App, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = PersistenceStore::in_dir(dir.path());
    let mut catalog = Catalog::open(store.catalog_path()).unwrap();
    for n in 1..=2 {
        let path = dir.path().join(format!("Artist - Song {n}.wav"));
        // 30 s of silence at 8 kHz, mono PCM16.
        let mut wav = b"RIFF\x24\x53\x07\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x53\x07\0".to_vec();
        wav.resize(480_044, 0);
        std::fs::write(&path, wav).unwrap();
        let mut track = Track::from_path(
            wavora_domain::TrackId::new(),
            path_to_file_uri(&path),
            &path,
        );
        track.duration_ms = 30_000;
        catalog
            .reconcile(&ScannedTrack {
                track,
                path,
                file: FileIdentity {
                    device: Some(1),
                    inode: Some(n.into()),
                    size_bytes: 480_044,
                    modified_ns: 1,
                },
                audio_signature: [n; 32],
                acoustic_fingerprint: AcousticFingerprint::from_parts(1, vec![]),
            })
            .unwrap();
    }
    drop(catalog);
    let config = AppConfig {
        scan_policy: ScanPolicy::Manual,
        ..AppConfig::default()
    };
    (
        App::new(config, store, &[], wavora_visuals::shared_state()).unwrap(),
        dir,
    )
}

#[test]
fn lyrics_metadata_follows_content_not_the_playhead() {
    use wavora_domain::LyricsContent;
    let (mut app, _dir) = sandbox();
    let cache = ArtworkDiskCache::new(app.artwork_cache_dir());
    app.play_index(0);
    let initial = Snapshot::read(&app, None);
    assert_eq!(initial.metadata(&cache).lyrics(), None);
    let text = "第一行\n\nAnother line";
    app.set_lyrics_content(Some(LyricsContent::Plain(text.into())));
    let loaded = Snapshot::read(&app, None);
    assert!(matches!(loaded.changes(&initial, &cache).as_slice(),
        [Property::Metadata(m)] if m.lyrics() == Some(text)));
    app.seek_to_ms(1234);
    let after_seek = Snapshot::read(&app, None);
    assert!(Arc::ptr_eq(
        loaded.lyrics.as_ref().unwrap(),
        after_seek.lyrics.as_ref().unwrap()
    ));
    assert_eq!(after_seek.changes(&loaded, &cache), Vec::<Property>::new());
    app.set_lyrics_content(Some(LyricsContent::Plain(text.into())));
    let refreshed = Snapshot::read(&app, None);
    assert_eq!(refreshed.changes(&loaded, &cache), Vec::<Property>::new());
    app.set_lyrics(None);
    let cleared = Snapshot::read(&app, None);
    assert!(matches!(cleared.changes(&refreshed, &cache).as_slice(),
        [Property::Metadata(m)] if m.lyrics().is_none()));
    for invalid in ["  \n".into(), "bad\0text".into(), "大".repeat(90_000)] {
        app.set_lyrics_content(Some(LyricsContent::Plain(invalid.clone())));
        assert_eq!(app.plain_lyrics(), Some(invalid.as_str()));
        assert_eq!(Snapshot::read(&app, None).metadata(&cache).lyrics(), None);
    }
}

#[test]
fn metadata_only_links_existing_cached_covers() {
    let (mut app, dir) = sandbox();
    app.play_index(0);
    let mut snapshot = Snapshot::read(&app, None);
    let hash = [42; 32];
    let cache = ArtworkDiskCache::new(dir.path().join("cover art"));
    Arc::make_mut(snapshot.track.as_mut().unwrap()).artwork_hash = Some(hash);
    assert!(snapshot.metadata(&cache).art_url().is_none());
    let path = cache.path_for(&hash);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, []).unwrap();
    let url = snapshot.metadata(&cache).art_url().unwrap();
    assert_eq!(url, path_to_file_uri(&path));
}

#[test]
fn stale_seek_and_clock_ticks_do_not_change_properties() {
    let (mut app, _dir) = sandbox();
    app.play_index(0);
    let old = Snapshot::read(&app, None);
    let cache = ArtworkDiskCache::new(app.artwork_cache_dir());
    let metadata = old.metadata(&cache);
    assert_eq!(metadata.length().unwrap().as_micros(), 30_000_000);
    let id = metadata.trackid().unwrap();
    Command::SetPosition(id.clone(), 2_000_000).apply(&mut app);
    assert_eq!(app.position_ms, 2000);
    let new = Snapshot::read(&app, None);
    assert_eq!(new.changes(&old, &cache), Vec::<Property>::new());
    assert_ne!(new.timeline, old.timeline);
    for invalid in [-1, 30_000_001, i64::MAX] {
        Command::SetPosition(id.clone(), invalid).apply(&mut app);
        assert_eq!(app.position_ms, 2000);
    }
    Command::Seek(i64::MIN).apply(&mut app);
    assert_eq!(app.position_ms, 0);
    Command::Seek(i64::MAX).apply(&mut app);
    assert_eq!(app.playback_queue_position(), Some(1));
    Command::Previous.apply(&mut app);
    Command::SetPosition(id, 1_000_000).apply(&mut app);
    assert_eq!(app.position_ms, 0);
    assert_eq!(app.current_track().unwrap().id, old.track.unwrap().id);
}

#[test]
fn inactive_skips_do_not_start_playback() {
    let (mut app, _dir) = sandbox();
    app.play_index(0);
    app.playback_state = PlaybackState::Paused;
    Command::Next.apply(&mut app);
    assert_eq!(app.playback_state, PlaybackState::Paused);
    assert!(!app.can_skip(SkipDirection::Next));
    assert!(app.can_skip(SkipDirection::Previous));
    assert!(!app.can_seek());
    Command::Stop.apply(&mut app);
    Command::Previous.apply(&mut app);
    app.tick();
    assert_eq!(app.playback_state, PlaybackState::Stopped);
    assert_eq!(app.position_ms, 0);
    assert_eq!(app.playback_queue_position(), Some(0));
    Command::Play.apply(&mut app);
    assert!(app.can_seek());
}

#[test]
#[ignore = "requires a private dbus-run-session and gdbus, see ADR-0019"]
fn private_bus() {
    assert_eq!(std::env::var("WAVORA_PRIVATE_BUS").as_deref(), Ok("1"));
    let (mut app, dir) = sandbox();
    std::fs::write(
        dir.path().join("Artist - Song 1.lrc"),
        "[ar:Artist]\n[00:00.00][00:03.00]First line\n[00:01.00]Next line\n",
    )
    .unwrap();
    let event_loop = std::thread::current();
    let wake = move || event_loop.unpark();
    app.set_wakeup_callback(wake.clone());
    let session = Session::start(&app, wake.clone()).unwrap();
    let name = format!(
        "org.mpris.MediaPlayer2.wavora.instance{}",
        std::process::id()
    );
    let mut client = std::process::Command::new("timeout")
        .args([
            "15",
            "bash",
            "-ec",
            include_str!("verify.sh"),
            "verify",
            &name,
        ])
        .current_dir(dir.path())
        .spawn()
        .unwrap();
    let (tx, rx) = crossbeam_channel::bounded(1);
    let waiter = std::thread::spawn(move || {
        let _ = tx.send(client.wait());
        wake();
    });
    let status = loop {
        app.tick();
        session.dispatch(&mut app);
        session.publish(&app);
        if let Ok(status) = rx.try_recv() {
            break status.unwrap();
        }
        std::thread::park();
    };
    waiter.join().unwrap();
    drop(session);
    assert!(status.success());
    assert_eq!(app.playback_state, PlaybackState::Stopped);
    assert_eq!(app.playback_speed, PlaybackSpeed::OneAndHalf);
    assert_eq!(app.playback_mode, PlaybackMode::RepeatOne);
    let result = std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.NameHasOwner",
            &name,
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "(false,)");
}
