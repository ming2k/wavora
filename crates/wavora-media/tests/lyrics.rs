use std::{fs, path::Path};
use wavora_domain::LyricsTiming;
use wavora_media::{LyricsFailureKind, LyricsFormat, LyricsOrigin, load_lyrics, path_to_file_uri};

fn fixture(ext: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/lyric.{ext}"))
}

// 80 ms mono silence generated with ffmpeg -f lavfi -i anullsrc=r=44100:cl=mono
// -t 0.08 -metadata lyrics='[00:00.01]海风' lyric.EXT. MP3 uses native ID3v2.4 USLT.
#[test]
fn lyrics_from_supported_containers() {
    for ext in ["flac", "m4a", "mp3", "ogg", "opus"] {
        let audio = fixture(ext);
        let loaded = load_lyrics(&path_to_file_uri(&audio), |_| Ok(()))
            .unwrap_or_else(|e| panic!("{ext}: {e}"))
            .unwrap_or_else(|| panic!("missing {ext}"));
        assert!(matches!(loaded.origin, LyricsOrigin::Embedded { .. }));
        assert_eq!(loaded.format, LyricsFormat::Lrc);
        let doc = loaded.content.timeline().unwrap();
        assert_eq!(doc.cues[0].start_ms, 10);
        assert_eq!(doc.cues[0].original_text().unwrap().text, "海风");
    }
}

#[test]
fn lyrics_selection_validates_before_ranking_and_preserves_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.flac");
    fs::copy(fixture("flac"), &path).unwrap();
    let uri = path_to_file_uri(&path);
    fs::write(dir.path().join("song.flac.ttml"), "<tt>").unwrap();
    fs::write(
        path.with_extension("ttml"),
        r#"<tt><body><p begin="0s" end="1s">test</p></body></tt>"#,
    )
    .unwrap();
    let lrc = path.with_extension("lrc");
    fs::write(&lrc, "[00:00.01]local").unwrap();
    let best = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
    assert_eq!(best.format, LyricsFormat::Ttml);
    assert_eq!(best.diagnostics.len(), 1);
    let bound = load_lyrics(&uri, |doc| {
        if doc.cues[0].start_ms == 0 {
            Err("invalid binding".into())
        } else {
            Ok(())
        }
    })
    .unwrap()
    .unwrap();
    assert_eq!(bound.origin, LyricsOrigin::Sidecar(lrc.clone()));
    assert_eq!(bound.diagnostics.len(), 2);
    fs::write(&lrc, "[00:00.01]<00:00.01>海<00:00.02>风<00:00.03>").unwrap();
    let best = load_lyrics(&uri, |_| Ok(())).unwrap().unwrap();
    assert_eq!(best.content.timing(), LyricsTiming::Segment);
    assert_eq!(best.format, LyricsFormat::EnhancedLrc);
}

#[test]
fn lyrics_mp3_sylt_wins_over_uslt_and_truncation_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.mp3");
    let original = fs::read(fixture("mp3")).unwrap();
    let data = b"\x03und\x02\x01\0hi \0\0\0\0\x0aworld\0\0\0\0\x14\nbye\0\0\0\0\x32";
    let mut mpeg = *data;
    mpeg[4] = 1;
    for payload in [&data[..], &mpeg[..], &data[..data.len() - 1]] {
        // Both the frame and tag fit in one synchsafe byte.
        let mut audio = original[..10].to_vec();
        let size = u8::try_from(payload.len()).unwrap();
        audio[9] += 10 + size;
        audio.extend_from_slice(b"SYLT\0\0\0");
        audio.extend_from_slice(&[size, 0, 0]);
        audio.extend_from_slice(payload);
        audio.extend_from_slice(&original[10..]);
        fs::write(&path, audio).unwrap();
        let loaded = load_lyrics(&path_to_file_uri(&path), |_| Ok(()))
            .unwrap()
            .unwrap();
        if payload.len() == data.len() {
            assert_eq!(loaded.format, LyricsFormat::Sylt);
            let doc = loaded.content.timeline().unwrap();
            assert_eq!(doc.cues.len(), 2);
            let text = doc.cues[0].original_text().unwrap();
            assert_eq!(text.text, "hi world");
            // MPEG-1 layer III, 1152 samples per frame at 44100 Hz.
            assert_eq!(
                text.segments[1].end_ms,
                if payload[4] == 1 { 1306 } else { 50 }
            );
        } else {
            assert_eq!(loaded.format, LyricsFormat::Lrc);
            assert_eq!(loaded.diagnostics.len(), 1);
        }
    }
}

#[test]
fn lyrics_flac_selects_custom_tags_by_content_and_keeps_plain_paragraphs() {
    use lofty::{config::WriteOptions, ogg::VorbisComments, tag::TagExt};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.flac");
    fs::copy(fixture("flac"), &path).unwrap();
    let uri = path_to_file_uri(&path);
    let mut tags = VorbisComments::default();
    let read = |tags: &VorbisComments| {
        tags.save_to_path(&path, WriteOptions::default()).unwrap();
        load_lyrics(&uri, |_| Ok(())).unwrap().unwrap()
    };
    tags.insert("UNSYNCEDLYRICS".into(), "海风\r\n\r\nSea breeze".into());
    let plain = read(&tags);
    assert_eq!(plain.content.timing(), LyricsTiming::Unsynced);
    assert!(
        matches!(plain.content, wavora_domain::LyricsContent::Plain(ref text) if text == "海风\n\nSea breeze")
    );
    tags.insert("SyncedLyrics".into(), "[00:00.01]同步".into());
    assert_eq!(read(&tags).format, LyricsFormat::Lrc);
    tags.insert(
        "LYRICS_TTML".into(),
        r#"<tt><body><p begin="0s" end="1s">海风</p></body></tt>"#.into(),
    );
    assert_eq!(read(&tags).format, LyricsFormat::Ttml);
    tags.insert("LYRICS".into(), "[00:00.01]<00:00.01>海<00:00.02>风".into());
    assert_eq!(read(&tags).format, LyricsFormat::EnhancedLrc);
}

#[test]
fn lyrics_probes_container_by_content_when_extension_mismatches() {
    use lofty::{config::WriteOptions, ogg::VorbisComments, tag::TagExt};

    let dir = tempfile::tempdir().unwrap();

    // FLAC with embedded Vorbis lyrics saved under an `.mp3` extension.
    let flac_as_mp3 = dir.path().join("misnamed-flac.mp3");
    fs::copy(fixture("flac"), &flac_as_mp3).unwrap();
    let loaded = load_lyrics(&path_to_file_uri(&flac_as_mp3), |_| Ok(()))
        .expect("probe FLAC content despite .mp3 extension")
        .expect("embedded FLAC lyrics present");
    assert_eq!(loaded.format, LyricsFormat::Lrc);
    assert_eq!(
        loaded.content.timeline().unwrap().cues[0]
            .original_text()
            .unwrap()
            .text,
        "海风"
    );

    // FLAC without embedded lyrics saved under an `.mp3` extension must return Ok(None).
    let stripped_flac = dir.path().join("stripped.flac");
    fs::copy(fixture("flac"), &stripped_flac).unwrap();
    VorbisComments::default()
        .save_to_path(&stripped_flac, WriteOptions::default())
        .unwrap();
    let empty_flac_as_mp3 = dir.path().join("stripped-flac.mp3");
    fs::rename(&stripped_flac, &empty_flac_as_mp3).unwrap();
    let empty = load_lyrics(&path_to_file_uri(&empty_flac_as_mp3), |_| Ok(()))
        .expect("FLAC without lyrics under .mp3 extension should not error");
    assert!(empty.is_none());

    // MP4/M4A saved under an `.mp3` extension must load and report the MP4 `©lyr` tag field.
    let m4a_as_mp3 = dir.path().join("misnamed-m4a.mp3");
    fs::copy(fixture("m4a"), &m4a_as_mp3).unwrap();
    let loaded = load_lyrics(&path_to_file_uri(&m4a_as_mp3), |_| Ok(()))
        .expect("probe MP4 content despite .mp3 extension")
        .expect("embedded MP4 lyrics present");
    assert!(matches!(
        loaded.origin,
        LyricsOrigin::Embedded { ref field, .. } if field == "©lyr"
    ));

    // Real MP3 saved under a `.flac` extension must still read native ID3v2 USLT.
    let mp3_as_flac = dir.path().join("misnamed-mp3.flac");
    fs::copy(fixture("mp3"), &mp3_as_flac).unwrap();
    let loaded = load_lyrics(&path_to_file_uri(&mp3_as_flac), |_| Ok(()))
        .expect("probe MP3 content despite .flac extension")
        .expect("embedded MP3 lyrics present");
    assert!(matches!(
        loaded.origin,
        LyricsOrigin::Embedded { ref field, .. } if field == "USLT"
    ));
}

#[test]
fn lyrics_mp3_reads_uslt_even_with_corrupt_mpeg_frames() {
    let dir = tempfile::tempdir().unwrap();
    let original = fs::read(fixture("mp3")).unwrap();
    assert_eq!(&original[..3], b"ID3");
    let tag_size = ((usize::from(original[6]) & 0x7f) << 21)
        | ((usize::from(original[7]) & 0x7f) << 14)
        | ((usize::from(original[8]) & 0x7f) << 7)
        | (usize::from(original[9]) & 0x7f);
    let id3_end = 10 + tag_size;

    // Valid ID3v2 tag with USLT followed by non-MPEG garbage bytes.
    let broken_audio = dir.path().join("corrupt-frames.mp3");
    let mut bytes = original[..id3_end].to_vec();
    bytes.extend_from_slice(b"not valid mpeg audio frames at all");
    fs::write(&broken_audio, &bytes).unwrap();
    let loaded = load_lyrics(&path_to_file_uri(&broken_audio), |_| Ok(()))
        .expect("USLT must load without requiring valid MPEG audio frames")
        .expect("USLT present");
    assert_eq!(loaded.format, LyricsFormat::Lrc);
    assert_eq!(loaded.diagnostics, []);

    // Frame-clocked SYLT (data[4] == 1) requires MPEG properties; when frames
    // are corrupt, SYLT fails cleanly with InvalidSylt and falls back to USLT.
    let payload = b"\x03und\x01\x01\0hi\0\0\0\0\x0a";
    let mut with_sylt = original[..10].to_vec();
    let size = u8::try_from(payload.len()).unwrap();
    with_sylt[9] += 10 + size;
    with_sylt.extend_from_slice(b"SYLT\0\0\0");
    with_sylt.extend_from_slice(&[size, 0, 0]);
    with_sylt.extend_from_slice(payload);
    with_sylt.extend_from_slice(&original[10..id3_end]);
    with_sylt.extend_from_slice(b"not valid mpeg audio frames at all");
    fs::write(&broken_audio, &with_sylt).unwrap();
    let loaded = load_lyrics(&path_to_file_uri(&broken_audio), |_| Ok(()))
        .expect("USLT fallback should succeed when frame-clocked SYLT cannot read MPEG properties")
        .expect("USLT fallback present");
    assert_eq!(loaded.format, LyricsFormat::Lrc);
    assert_eq!(loaded.diagnostics.len(), 1);
    assert_eq!(loaded.diagnostics[0].kind, LyricsFailureKind::InvalidSylt);
}

#[test]
fn lyrics_load_error_reports_structured_failure_kinds_without_debug_syntax() {
    let dir = tempfile::tempdir().unwrap();

    let err = load_lyrics("https://example.com/song.mp3", |_| Ok(())).unwrap_err();
    assert_eq!(
        err.primary().unwrap().kind,
        LyricsFailureKind::UnsupportedUri
    );

    let audio = dir.path().join("broken.flac");
    fs::write(&audio, b"not a valid audio container").unwrap();
    let uri = path_to_file_uri(&audio);

    let err = load_lyrics(&uri, |_| Ok(())).unwrap_err();
    assert_eq!(
        err.primary().unwrap().kind,
        LyricsFailureKind::InvalidAudioMetadata
    );
    assert!(!err.to_string().contains("Embedded {"));

    let lrc = audio.with_extension("lrc");
    fs::write(&lrc, [0xff, 0xfe]).unwrap();
    let err = load_lyrics(&uri, |_| Ok(())).unwrap_err();
    assert_eq!(
        err.primary().unwrap().kind,
        LyricsFailureKind::InvalidEncoding
    );
    assert_eq!(
        err.primary().unwrap().origin,
        Some(LyricsOrigin::Sidecar(lrc.clone()))
    );
    assert!(!err.to_string().contains("Sidecar("));

    fs::write(&lrc, "plain text without lrc timestamps").unwrap();
    let err = load_lyrics(&uri, |_| Ok(())).unwrap_err();
    assert_eq!(err.primary().unwrap().kind, LyricsFailureKind::InvalidLrc);

    fs::write(&lrc, "[00:00.01]hello").unwrap();
    let err = load_lyrics(&uri, |_| Err("duration mismatch".into())).unwrap_err();
    assert_eq!(
        err.primary().unwrap().kind,
        LyricsFailureKind::MediaBindingMismatch
    );
    fs::remove_file(&lrc).unwrap();

    let ttml = audio.with_extension("ttml");
    fs::write(&ttml, "   \r\n").unwrap();
    let err = load_lyrics(&uri, |_| Ok(())).unwrap_err();
    assert_eq!(
        err.primary().unwrap().kind,
        LyricsFailureKind::EmptyOrInvalidText
    );

    fs::write(&ttml, "<tt>").unwrap();
    let err = load_lyrics(&uri, |_| Ok(())).unwrap_err();
    assert_eq!(err.primary().unwrap().kind, LyricsFailureKind::InvalidTtml);
}

#[test]
fn lyrics_ignores_blank_embedded_placeholder_tags_and_reads_mp3_ape_tags() {
    use lofty::{
        ape::{ApeItem, ApeTag},
        config::WriteOptions,
        ogg::VorbisComments,
        tag::{ItemValue, TagExt},
    };

    let dir = tempfile::tempdir().unwrap();

    // Blank / whitespace / NUL-padded embedded FLAC LYRICS tag is treated as absent.
    let flac = dir.path().join("blank-tag.flac");
    fs::copy(fixture("flac"), &flac).unwrap();
    let mut tags = VorbisComments::default();
    tags.insert("LYRICS".into(), " \t\r\n\0".into());
    tags.save_to_path(&flac, WriteOptions::default()).unwrap();
    assert!(
        load_lyrics(&path_to_file_uri(&flac), |_| Ok(()))
            .expect("blank embedded placeholder tag must not error")
            .is_none()
    );

    // MP3 carrying lyrics in an APEv2 tag (without ID3v2) still loads cleanly.
    let original = fs::read(fixture("mp3")).unwrap();
    let tag_size = ((usize::from(original[6]) & 0x7f) << 21)
        | ((usize::from(original[7]) & 0x7f) << 14)
        | ((usize::from(original[8]) & 0x7f) << 7)
        | (usize::from(original[9]) & 0x7f);
    let mp3 = dir.path().join("ape-lyrics.mp3");
    fs::write(&mp3, &original[10 + tag_size..]).unwrap();
    let mut ape = ApeTag::new();
    ape.insert(ApeItem::new("LYRICS".into(), ItemValue::Text("[00:00.05]潮汐".into())).unwrap());
    ape.save_to_path(&mp3, WriteOptions::default()).unwrap();

    let loaded = load_lyrics(&path_to_file_uri(&mp3), |_| Ok(()))
        .expect("APEv2 lyrics on MP3 should load")
        .expect("APEv2 lyrics present");
    assert_eq!(loaded.format, LyricsFormat::Lrc);
    assert_eq!(
        loaded.content.timeline().unwrap().cues[0]
            .original_text()
            .unwrap()
            .text,
        "潮汐"
    );
}
