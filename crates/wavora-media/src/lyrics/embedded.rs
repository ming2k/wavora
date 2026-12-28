use super::{
    Hint, LyricsFormat, MAX_BYTES, Parsed,
    lines::{self, Line},
    parse_text,
};
use lofty::{
    config::ParseOptions,
    file::{AudioFile, TaggedFileExt},
    id3::v2::Frame,
    mpeg::{Layer, MpegFile, MpegProperties, MpegVersion},
    probe::Probe,
    tag::ItemKey,
};
use std::{fs::File, io::BufReader, path::Path};
use wavora_domain::{LyricsContent, LyricsDocument, MAX_LYRIC_CUES, MAX_LYRIC_SEGMENTS_PER_TEXT};

fn text_tag(field: &str, text: &str, emit: &mut impl FnMut(&str, Parsed)) {
    let ttml = field.eq_ignore_ascii_case("LYRICS_TTML");
    if ttml
        || ["LYRICS", "SYNCEDLYRICS", "UNSYNCEDLYRICS", "USLT", "©lyr"]
            .iter()
            .any(|key| field.eq_ignore_ascii_case(key))
    {
        emit(
            field,
            parse_text(text, if ttml { Hint::Ttml } else { Hint::Auto }),
        );
    }
}

pub(super) fn visit(path: &Path, mut emit: impl FnMut(&str, Parsed)) {
    let mut options = ParseOptions::new().read_cover_art(false);
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
    {
        // Generic tag conversion discards binary SYLT frames. Keep native ID3
        // and MPEG properties for frame-count timestamps.
        let result = File::open(path)
            .map_err(|e| e.to_string())
            .and_then(|file| {
                MpegFile::read_from(&mut BufReader::new(file), options).map_err(|e| e.to_string())
            });
        match result {
            Ok(file) => {
                if let Some(tag) = file.id3v2() {
                    for frame in tag {
                        match frame {
                            Frame::UnsynchronizedText(t) => text_tag("USLT", &t.content, &mut emit),
                            Frame::UserText(t) => text_tag(&t.description, &t.content, &mut emit),
                            Frame::Binary(b)
                                if frame.id_str() == "SYLT"
                                    && b.data.get(5).is_none_or(|&kind| kind <= 1) =>
                            {
                                emit("SYLT", sylt(&b.data, file.properties()));
                            }
                            _ => {}
                        }
                    }
                }
            }
            Err(e) => emit("ID3", Err(e)),
        }
        return;
    }
    let result = Probe::open(path)
        .and_then(|probe| Ok(probe.guess_file_type()?))
        .and_then(|probe| probe.options(options.read_properties(false)).read());
    match result {
        Ok(file) => {
            for tag in file.tags() {
                for item in tag.items() {
                    let field = match item.key() {
                        ItemKey::Lyrics => {
                            if path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("m4a"))
                            {
                                "©lyr"
                            } else {
                                "LYRICS"
                            }
                        }
                        ItemKey::Unknown(name) => name,
                        _ => continue,
                    };
                    if let Some(text) = item.value().text() {
                        text_tag(field, text, &mut emit);
                    }
                }
            }
        }
        Err(e) => emit("metadata", Err(e.to_string())),
    }
}

// A UTF-16 BOM may appear only on the descriptor, or on every string.
// Walk actual terminators so the following binary timestamp stays aligned.
fn read_string(data: &mut &[u8], encoding: u8, little: &mut bool) -> Option<String> {
    if encoding == 0 || encoding == 3 {
        let n = data.iter().position(|&b| b == 0)?;
        let bytes = &data[..n];
        *data = &data[n + 1..];
        return if encoding == 0 {
            Some(bytes.iter().copied().map(char::from).collect())
        } else {
            std::str::from_utf8(bytes).ok().map(str::to_owned)
        };
    }
    let n = data.as_chunks::<2>().0.iter().position(|b| *b == [0, 0])? * 2;
    let mut bytes = &data[..n];
    *data = &data[n + 2..];
    if encoding == 1 && (bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255])) {
        *little = bytes[0] == 255;
        bytes = &bytes[2..];
    }
    let units = bytes.as_chunks::<2>().0.iter().map(|b| {
        if *little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

fn sylt(data: &[u8], props: &MpegProperties) -> Parsed {
    if data.len() > MAX_BYTES || data.len() < 7 || data[0] > 3 {
        return Err("invalid SYLT header".into());
    }
    let (numerator, denominator) = match data[4] {
        2 => (1, 1),
        1 if props.sample_rate() > 0 => {
            let samples = match props.layer() {
                Layer::Layer1 => 384,
                Layer::Layer3 if *props.version() != MpegVersion::V1 => 576,
                _ => 1152,
            };
            (samples * 1000, u64::from(props.sample_rate()))
        }
        _ => return Err("unknown SYLT clock".into()),
    };
    let mut bytes = &data[6..];
    let mut little = false;
    read_string(&mut bytes, data[0], &mut little).ok_or("invalid SYLT descriptor")?;
    let mut lines = Vec::new();
    let mut line = Line::default();
    let mut previous = 0;
    while !bytes.is_empty() {
        let text = read_string(&mut bytes, data[0], &mut little).ok_or("invalid SYLT text")?;
        let (stamp, rest) = bytes
            .split_first_chunk::<4>()
            .ok_or("truncated SYLT timestamp")?;
        bytes = rest;
        let time =
            (u64::from(u32::from_be_bytes(*stamp)) * numerator + denominator / 2) / denominator;
        if time < previous {
            return Err("unordered SYLT timestamps".into());
        }
        previous = time;
        for (i, part) in text.split(['\r', '\n']).enumerate() {
            if i > 0 && !line.text.is_empty() {
                if lines.len() >= MAX_LYRIC_CUES {
                    return Err("too many SYLT lines".into());
                }
                lines.push(std::mem::take(&mut line));
            }
            if part.is_empty() {
                continue;
            }
            if line.text.is_empty() {
                line.start = time;
            }
            if line.marks.last().is_none_or(|&(last, _)| last != time) {
                if line.marks.len() >= MAX_LYRIC_SEGMENTS_PER_TEXT {
                    return Err("too many SYLT segments".into());
                }
                line.marks.push((time, line.text.len()));
            }
            line.text.push_str(part);
        }
    }
    if !line.text.is_empty() {
        lines.push(line);
    }
    for line in &mut lines {
        if line.marks.len() == 1 {
            line.marks.clear();
        }
    }
    let doc = lines::build(LyricsDocument::default(), lines)?;
    Ok((LyricsFormat::Sylt, LyricsContent::Timed(Box::new(doc))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sylt_utf16_descriptor_bom_applies_to_following_words() {
        let frame = b"\x01eng\x02\x01\xff\xfe\0\0A\0\0\0\0\0\0\x0aB\0\0\0\0\0\0\x14";
        let (_, content) = sylt(frame, &MpegProperties::default()).unwrap();
        let word = content.timeline().unwrap().cues[0].original_text().unwrap();
        assert_eq!(word.text, "AB");
        assert_eq!(word.segments[1].start_ms, 20);
        assert!(sylt(&frame[..10], &MpegProperties::default()).is_err());
    }
}
