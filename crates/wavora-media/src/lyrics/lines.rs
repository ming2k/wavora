//! LRC and ID3 SYLT both supply starts. Resolve segment ends only after
//! sorting lines and expanding repeated timestamps.
use super::{LyricsFailureKind, ParseFailure};
use wavora_domain::{
    LyricCue, LyricSegment, LyricText, LyricTrack, LyricsDocument, MAX_LYRIC_CUES,
    MAX_LYRIC_SEGMENTS_PER_TEXT, MAX_LYRIC_TRACKS,
};

#[derive(Clone, Default)]
pub(super) struct Line {
    pub start: u64,
    pub text: String,
    // Timestamp and byte offset into text, including an optional end marker.
    pub marks: Vec<(u64, usize)>,
}

fn timestamp(s: &str) -> Option<u64> {
    let (minutes, rest) = s.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    if seconds.len() != 2
        || fraction.len() > 3
        || ![minutes, seconds, fraction]
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let seconds: u64 = seconds.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    let ms = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u64>().ok()? * 100,
        2 => fraction.parse::<u64>().ok()? * 10,
        _ => fraction.parse::<u64>().ok()?,
    };
    minutes
        .parse::<u64>()
        .ok()?
        .checked_mul(60_000)?
        .checked_add(seconds * 1000 + ms)
}

fn enhanced(start: u64, mut text: &str) -> Result<Line, ParseFailure> {
    let mut line = Line {
        start,
        ..Line::default()
    };
    while let Some((prefix, rest)) = text.split_once('<') {
        line.text.push_str(prefix);
        if let Some((tag, _)) = rest[..rest.floor_char_boundary(24)].split_once('>')
            && let Some(time) = timestamp(tag)
        {
            if line.marks.len() > MAX_LYRIC_SEGMENTS_PER_TEXT {
                return Err((LyricsFailureKind::TooLarge, "too many segments".into()));
            }
            if line.marks.is_empty() && !line.text.trim().is_empty() && time > start {
                line.marks.push((start, 0));
            }
            line.marks.push((time, line.text.len()));
            text = &rest[tag.len() + 1..];
        } else {
            line.text.push('<');
            text = rest;
        }
    }
    line.text.push_str(text);
    Ok(line)
}

pub(super) fn parse_lrc(input: &str) -> Result<Option<LyricsDocument>, ParseFailure> {
    let mut lines = Vec::new();
    let mut doc = LyricsDocument::default();
    let mut budget = super::MAX_BYTES;
    for raw in input.lines() {
        let mut body = raw.trim();
        let mut times = Vec::new();
        while let Some((tag, rest)) = body.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(time) = timestamp(tag) {
                if lines.len() + times.len() >= MAX_LYRIC_CUES {
                    return Err((LyricsFailureKind::TooLarge, "too many lyrics lines".into()));
                }
                times.push(time);
            } else if let Some((key, value)) = tag.split_once(':') {
                let value = value.trim();
                match key.to_ascii_lowercase().as_str() {
                    "offset" => {
                        // LRC positive offsets advance the words. Domain offsets delay them.
                        doc.offset_ms = value
                            .parse::<i64>()
                            .ok()
                            .and_then(i64::checked_neg)
                            .ok_or_else(|| {
                                (LyricsFailureKind::InvalidLrc, "invalid LRC offset".into())
                            })?;
                    }
                    "ti" if !value.is_empty() => doc.metadata.title = Some(value.into()),
                    "ar" if !value.is_empty() => doc.metadata.artist = Some(value.into()),
                    "al" if !value.is_empty() => doc.metadata.album = Some(value.into()),
                    _ => break,
                }
            } else {
                break;
            }
            body = rest.trim_start();
        }
        let Some(&base) = times.first() else { continue };
        let line = enhanced(base, &body.replace('\t', " "))?;
        for time in times {
            budget = budget.checked_sub(body.len()).ok_or_else(|| {
                (
                    LyricsFailureKind::TooLarge,
                    "expanded lyrics exceed 4 MiB".into(),
                )
            })?;
            let mut copy = line.clone();
            copy.start = time;
            for (mark, _) in &mut copy.marks {
                *mark = mark
                    .checked_sub(base)
                    .and_then(|delta| time.checked_add(delta))
                    .ok_or_else(|| {
                        (LyricsFailureKind::InvalidLrc, "segment outside line".into())
                    })?;
            }
            lines.push(copy);
        }
    }
    if lines.is_empty() {
        return Ok(None);
    }
    build(doc, lines, LyricsFailureKind::InvalidLrc).map(Some)
}

pub(super) fn build(
    mut doc: LyricsDocument,
    mut lines: Vec<Line>,
    syntax_kind: LyricsFailureKind,
) -> Result<LyricsDocument, ParseFailure> {
    if lines.len() > MAX_LYRIC_CUES {
        return Err((LyricsFailureKind::TooLarge, "too many lyrics lines".into()));
    }
    lines.sort_by_key(|line| line.start);
    let mut remaining = lines.as_mut_slice();
    while let Some(first) = remaining.first() {
        let start = first.start;
        let count = remaining.iter().take_while(|l| l.start == start).count();
        let (group, rest) = remaining.split_at_mut(count);
        remaining = rest;
        let next = remaining.first().map(|l| l.start);
        // Simultaneous lines (e.g. translations) must not replace each other.
        for (track, line) in group
            .iter_mut()
            .filter(|l| !l.text.trim().is_empty())
            .enumerate()
        {
            if track >= MAX_LYRIC_TRACKS {
                return Err((
                    LyricsFailureKind::TooLarge,
                    "too many simultaneous lines".into(),
                ));
            }
            let track_id = format!("voice{track}");
            if track == doc.tracks.len() {
                doc.tracks.push(LyricTrack {
                    id: track_id.clone(),
                    role: "main".into(),
                    language: Some("und".into()),
                    label: None,
                    direction: None,
                });
            }
            let mut segments = Vec::new();
            for (i, &(time, pos)) in line.marks.iter().enumerate() {
                let (end, stop) = line.marks.get(i + 1).copied().unwrap_or_else(|| {
                    (
                        next.unwrap_or_else(|| {
                            time.saturating_add(LyricsDocument::DEFAULT_CUE_FALLBACK_DURATION_MS)
                        }),
                        line.text.len(),
                    )
                });
                if pos != stop {
                    segments.push(LyricSegment {
                        start_ms: time,
                        end_ms: end,
                        text: line.text[pos..stop].into(),
                    });
                }
            }
            let end_ms = segments.last().map(|s| s.end_ms).or(next);
            if let (Some(end), Some(limit)) = (end_ms, next)
                && end > limit
            {
                return Err((syntax_kind, "segment overlaps next line".into()));
            }
            doc.cues.push(LyricCue {
                id: format!("line{}", doc.cues.len()),
                track_id,
                start_ms: start,
                end_ms,
                texts: vec![LyricText {
                    kind: "original".into(),
                    language: None,
                    direction: None,
                    text: std::mem::take(&mut line.text),
                    segments,
                }],
            });
        }
    }
    doc.validate().map_err(|e| (syntax_kind, e.to_string()))?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_enhanced_lines_shift_segments_and_apply_offset_once() {
        let doc = parse_lrc("[ti:Title]\n[offset:+200]\n[00:01.2][00:05.2]<00:01.20>海<00:01.745>风<00:02.00>\n[00:03]rest").unwrap().unwrap();
        assert_eq!(doc.metadata.title.as_deref(), Some("Title"));
        assert_eq!(doc.effective_cue_start_ms(0), Some(1000));
        assert_eq!(doc.effective_cue_end_ms(0), Some(1800));
        assert_eq!(doc.active_cue_indices(2000), [] as [usize; 0]);
        let text = doc.cues[2].original_text().unwrap();
        assert_eq!(text.text, "海风");
        assert_eq!(text.segments[1].start_ms, 5745);
        assert_eq!(doc.effective_cue_end_ms(2), Some(5800));
    }

    #[test]
    fn simultaneous_lines_and_instrumental_gaps() {
        let doc = parse_lrc("[00:02]two\n[00:01]one\n[00:01]一\n[00:01.5]")
            .unwrap()
            .unwrap();
        assert_eq!(doc.active_cue_indices(1000), [0, 1]);
        assert_eq!(doc.active_cue_indices(1500), [] as [usize; 0]);
        assert_eq!(doc.active_cue_indices(2000), [2]);
    }

    #[test]
    fn rejects_overlapping_segments_and_expansion_bombs() {
        assert!(parse_lrc("[00:01]<00:01>stay<00:04>\n[00:03]next").is_err());
        assert!(parse_lrc(&format!("{}{}", "[00:01]".repeat(512), "a".repeat(9000))).is_err());
    }
}
