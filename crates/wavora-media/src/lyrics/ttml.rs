use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::collections::HashMap;
use wavora_domain::{
    LyricCue, LyricSegment, LyricText, LyricTrack, LyricsDocument, LyricsMetadata, LyricsRights,
    LyricsValidationError,
};

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn round_ms(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let ms = value.round() as u64;
    (ms <= wavora_domain::JSON_SAFE_INTEGER_MAX).then_some(ms)
}

/// Parses a TTML time expression into milliseconds.
///
/// Supports clock time (`HH:MM:SS.mmm`, `MM:SS.mmm`), and metric offsets
/// (`12.345s`, `12345ms`, `2m`, `1h`).
#[must_use]
pub fn parse_ttml_time(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(ms_str) = s.strip_suffix("ms") {
        return ms_str.trim().parse::<f64>().ok().and_then(round_ms);
    }
    if let Some(s_str) = s.strip_suffix('s') {
        return s_str
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|sec| round_ms(sec * 1000.0));
    }
    if let Some(m_str) = s.strip_suffix('m') {
        return m_str
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|min| round_ms(min * 60_000.0));
    }
    if let Some(h_str) = s.strip_suffix('h') {
        return h_str
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|hr| round_ms(hr * 3_600_000.0));
    }
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        match parts.len() {
            2 => {
                let minutes = parts[0].trim().parse::<f64>().ok()?;
                let seconds = parts[1].trim().parse::<f64>().ok()?;
                return round_ms((minutes * 60.0 + seconds) * 1000.0);
            }
            3 => {
                let hours = parts[0].trim().parse::<f64>().ok()?;
                let minutes = parts[1].trim().parse::<f64>().ok()?;
                let seconds = parts[2].trim().parse::<f64>().ok()?;
                return round_ms((hours * 3600.0 + minutes * 60.0 + seconds) * 1000.0);
            }
            _ => return None,
        }
    }
    if let Ok(sec) = s.parse::<f64>() {
        return round_ms(sec * 1000.0);
    }
    None
}

fn local_name(name: &str) -> &str {
    if let Some(pos) = name.rfind(':') {
        &name[pos + 1..]
    } else {
        name
    }
}

fn attr_val(attr: &quick_xml::events::attributes::Attribute<'_>) -> String {
    attr.value.to_string()
}

fn clean_text(s: &str) -> String {
    let mut cleaned = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() {
            if !cleaned.ends_with(' ') && !cleaned.is_empty() {
                cleaned.push(' ');
            }
        } else {
            cleaned.push(c);
        }
    }
    cleaned.trim().to_owned()
}

fn clean_segment_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

#[derive(Debug, Clone)]
struct TtmlAgent {
    id: String,
    name: String,
    role: String,
}

#[derive(Debug, Default)]
struct PendingSpan {
    is_bg: bool,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    text: String,
}

#[derive(Debug)]
struct RawCueItem {
    id: String,
    track_id: String,
    start_ms: u64,
    end_ms: Option<u64>,
    lang: Option<String>,
    text: String,
    segments: Vec<LyricSegment>,
}

/// Parses a W3C TTML timed-text document into Wavora's canonical [`LyricsDocument`].
///
/// Supported TTML and Apple Music timed text features include
/// - `<ttm:agent>` declarations map to logical tracks (`main`, `background`);
/// - `<p>` tags map to timed cues;
/// - Timed `<span>` tags map to word-level segments;
/// - `<span ttm:role="x-bg">` maps to background vocal tracks;
/// - Multi-language paragraphs / spans map to translated text variants.
///
/// # Errors
///
/// Returns [`LyricsValidationError`] when the document contains invalid XML or fails timeline constraints.
pub fn parse_ttml(xml: &str) -> Result<LyricsDocument, LyricsValidationError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut doc_lang = "und".to_owned();
    let mut title: Option<String> = None;
    let mut copyright: Option<String> = None;
    let mut duration_ms: Option<u64> = None;
    let offset_ms: i64 = 0;

    let mut agents: Vec<TtmlAgent> = Vec::new();
    let mut current_agent_id: Option<String> = None;
    let mut current_agent_role: Option<String> = None;
    let mut current_agent_name = String::new();

    let mut current_tag_name = String::new();
    let mut in_metadata = false;
    let mut in_agent = false;

    let mut in_p = false;
    let mut p_start_ms: u64 = 0;
    let mut p_end_ms: Option<u64> = None;
    let mut p_track_id = "main".to_owned();
    let mut p_lang: Option<String> = None;
    let mut p_id: Option<String> = None;

    let mut main_text = String::new();
    let mut main_segments: Vec<LyricSegment> = Vec::new();
    let mut bg_text = String::new();
    let mut bg_segments: Vec<LyricSegment> = Vec::new();
    let mut span_stack: Vec<PendingSpan> = Vec::new();

    let mut raw_cues: Vec<RawCueItem> = Vec::new();
    let mut cue_counter: usize = 1;

    let mut buf = Vec::new();
    let mut depth = 0;
    let mut rooted = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let local = local_name(e.name().into_inner()).to_owned();
                if depth == 0 {
                    if rooted || local != "tt" {
                        return Err(LyricsValidationError("expected a single tt root".into()));
                    }
                    rooted = true;
                }
                depth += 1;
                if depth > 128 || raw_cues.len() > wavora_domain::MAX_LYRIC_CUES {
                    return Err(LyricsValidationError(
                        "TTML nesting or cue limit exceeded".into(),
                    ));
                }
                match local.as_str() {
                    "tt" => {
                        for attr in e.attributes().flatten() {
                            let attr_local = local_name(attr.key.into_inner());
                            if attr_local == "lang" {
                                let val = attr_val(&attr);
                                doc_lang = val;
                            }
                        }
                    }
                    "metadata" => in_metadata = true,
                    "agent" => {
                        in_agent = true;
                        current_agent_name.clear();
                        let mut aid = None;
                        let mut arole = "main".to_owned();
                        for attr in e.attributes().flatten() {
                            let k = local_name(attr.key.into_inner());
                            if k == "id" {
                                {
                                    let v = attr_val(&attr);
                                    aid = Some(v);
                                }
                            } else if k == "role" {
                                let v = attr_val(&attr);
                                arole = v;
                            }
                        }
                        current_agent_id = aid;
                        current_agent_role = Some(arole);
                    }
                    "p" => {
                        in_p = true;
                        main_text.clear();
                        main_segments.clear();
                        bg_text.clear();
                        bg_segments.clear();
                        span_stack.clear();

                        p_start_ms = 0;
                        p_end_ms = None;
                        let default_main = agents
                            .iter()
                            .find(|a| a.role == "main")
                            .map_or("main", |a| a.id.as_str());
                        default_main.clone_into(&mut p_track_id);
                        p_lang = None;
                        p_id = None;

                        let mut dur_ms = None;

                        for attr in e.attributes().flatten() {
                            let k = local_name(attr.key.into_inner());
                            if k == "begin" || k == "start" {
                                let v = attr_val(&attr);
                                p_start_ms = parse_ttml_time(&v).ok_or_else(|| {
                                    LyricsValidationError("invalid paragraph begin".into())
                                })?;
                            } else if k == "end" {
                                {
                                    let v = attr_val(&attr);
                                    p_end_ms = parse_ttml_time(&v);
                                }
                            } else if k == "dur" {
                                {
                                    let v = attr_val(&attr);
                                    dur_ms = parse_ttml_time(&v);
                                }
                            } else if k == "agent" {
                                {
                                    let v = attr_val(&attr);
                                    p_track_id = v;
                                }
                            } else if k == "lang" {
                                {
                                    let v = attr_val(&attr);
                                    p_lang = Some(v);
                                }
                            } else if k == "id" {
                                let v = attr_val(&attr);
                                p_id = Some(v);
                            }
                        }

                        if p_end_ms.is_none()
                            && let Some(dur) = dur_ms
                        {
                            p_end_ms = Some(p_start_ms + dur);
                        }
                    }
                    "span" if in_p => {
                        let mut is_bg = span_stack.iter().any(|s| s.is_bg);
                        let mut start_ms = None;
                        let mut end_ms = None;
                        for attr in e.attributes().flatten() {
                            let k = local_name(attr.key.into_inner());
                            if k == "role" {
                                let v = attr_val(&attr);
                                if v == "x-bg" || v == "background" {
                                    is_bg = true;
                                }
                            } else if k == "begin" || k == "start" {
                                let v = attr_val(&attr);
                                start_ms = parse_ttml_time(&v);
                            } else if k == "end" {
                                let v = attr_val(&attr);
                                end_ms = parse_ttml_time(&v);
                            }
                        }
                        span_stack.push(PendingSpan {
                            is_bg,
                            start_ms,
                            end_ms,
                            text: String::new(),
                        });
                    }
                    _ => {}
                }
                current_tag_name = local;
            }
            Ok(Event::Text(ref t)) => {
                let text: &str = t.as_ref();
                if !text.is_empty() {
                    if in_agent && current_tag_name == "name" {
                        current_agent_name.push_str(text.trim());
                    } else if in_metadata && current_tag_name == "title" {
                        let t = title.get_or_insert_with(String::new);
                        t.push_str(text.trim());
                    } else if in_metadata && current_tag_name == "copyright" {
                        let c = copyright.get_or_insert_with(String::new);
                        c.push_str(text.trim());
                    } else if in_metadata && current_tag_name == "duration" {
                        if let Some(ms) = parse_ttml_time(text) {
                            duration_ms = Some(ms);
                        }
                    } else if in_p {
                        if let Some(top) = span_stack.last_mut() {
                            top.text.push_str(text);
                        } else {
                            main_text.push_str(text);
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                depth -= 1;
                let local = local_name(e.name().into_inner());
                match local {
                    "metadata" => in_metadata = false,
                    "agent" => {
                        in_agent = false;
                        if let Some(id) = current_agent_id.take() {
                            let role = current_agent_role
                                .take()
                                .unwrap_or_else(|| "main".to_owned());
                            agents.push(TtmlAgent {
                                id,
                                name: std::mem::take(&mut current_agent_name),
                                role,
                            });
                        }
                    }
                    "span" => {
                        if let Some(span) = span_stack.pop() {
                            let clean_seg = clean_segment_text(&span.text);
                            if !clean_seg.is_empty() {
                                if span.is_bg {
                                    bg_text.push_str(&clean_seg);
                                    if let (Some(s), Some(e)) = (span.start_ms, span.end_ms) {
                                        bg_segments.push(LyricSegment {
                                            start_ms: s,
                                            end_ms: e,
                                            text: clean_seg,
                                        });
                                    }
                                } else {
                                    main_text.push_str(&clean_seg);
                                    if let (Some(s), Some(e)) = (span.start_ms, span.end_ms) {
                                        main_segments.push(LyricSegment {
                                            start_ms: s,
                                            end_ms: e,
                                            text: clean_seg,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    "p" => {
                        in_p = false;
                        let cid = p_id.take().unwrap_or_else(|| {
                            let id = format!("cue-{cue_counter:05}");
                            cue_counter += 1;
                            id
                        });

                        let final_main = if main_segments.is_empty() {
                            main_text.clone()
                        } else {
                            main_segments
                                .iter()
                                .map(|s| s.text.as_str())
                                .collect::<String>()
                        };
                        let clean_main = clean_text(&final_main);
                        if !clean_main.is_empty() {
                            raw_cues.push(RawCueItem {
                                id: cid.clone(),
                                track_id: p_track_id.clone(),
                                start_ms: p_start_ms,
                                end_ms: p_end_ms,
                                lang: p_lang.clone(),
                                text: clean_main,
                                segments: std::mem::take(&mut main_segments),
                            });
                        }

                        let final_bg = if bg_segments.is_empty() {
                            bg_text.clone()
                        } else {
                            bg_segments
                                .iter()
                                .map(|s| s.text.as_str())
                                .collect::<String>()
                        };
                        let clean_bg = clean_text(&final_bg);
                        if !clean_bg.is_empty() {
                            raw_cues.push(RawCueItem {
                                id: format!("{cid}-bg"),
                                track_id: "backing".to_owned(),
                                start_ms: p_start_ms,
                                end_ms: p_end_ms,
                                lang: p_lang.clone(),
                                text: clean_bg,
                                segments: std::mem::take(&mut bg_segments),
                            });
                        }
                    }
                    _ => {}
                }
                current_tag_name.clear();
            }
            Ok(Event::Eof) if depth != 0 => {
                return Err(LyricsValidationError("unclosed TTML element".into()));
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(LyricsValidationError(format!("invalid XML in TTML: {e}")));
            }
            _ => {}
        }
        buf.clear();
    }

    let mut tracks = Vec::new();
    let mut track_ids = std::collections::HashSet::new();

    for agent in agents {
        let role = if agent.role.eq_ignore_ascii_case("background")
            || agent.role.eq_ignore_ascii_case("x-bg")
            || agent.id.contains("bg")
            || agent.id.contains("backing")
        {
            "background".to_owned()
        } else {
            "main".to_owned()
        };
        track_ids.insert(agent.id.clone());
        tracks.push(LyricTrack {
            id: agent.id,
            role,
            label: if agent.name.is_empty() {
                None
            } else {
                Some(agent.name)
            },
            language: Some(doc_lang.clone()),
            direction: Some("ltr".to_owned()),
        });
    }

    let mut cues: Vec<LyricCue> = Vec::new();

    let mut by_start = HashMap::<u64, usize>::new();
    for item in raw_cues {
        if track_ids.insert(item.track_id.clone()) {
            let role = if item.track_id.contains("bg") || item.track_id.contains("backing") {
                "background".to_owned()
            } else {
                "main".to_owned()
            };
            let label = if role == "background" {
                "Backing vocal".to_owned()
            } else {
                "Lead".to_owned()
            };
            tracks.push(LyricTrack {
                id: item.track_id.clone(),
                role,
                label: Some(label),
                language: Some(doc_lang.clone()),
                direction: Some("ltr".to_owned()),
            });
        }

        let item_lang = item.lang.clone().unwrap_or_else(|| doc_lang.clone());

        let existing = by_start
            .get(&item.start_ms)
            .filter(|_| item.lang.as_deref().is_some_and(|l| l != doc_lang))
            .and_then(|&index| cues.get_mut(index));

        if let Some(existing_cue) = existing {
            existing_cue.texts.push(LyricText {
                kind: "translation".to_owned(),
                language: Some(item_lang),
                direction: Some("ltr".to_owned()),
                text: item.text,
                segments: item.segments,
            });
        } else {
            let end_ms = item.end_ms.map(|e| {
                if e <= item.start_ms {
                    item.start_ms + 100
                } else {
                    e
                }
            });
            let mut segments = item.segments;
            for seg in &mut segments {
                seg.start_ms = seg.start_ms.max(item.start_ms);
                if let Some(end) = end_ms {
                    seg.end_ms = seg.end_ms.min(end);
                }
                seg.end_ms = seg.end_ms.max(seg.start_ms);
            }
            by_start.entry(item.start_ms).or_insert(cues.len());
            cues.push(LyricCue {
                id: item.id,
                track_id: item.track_id,
                start_ms: item.start_ms,
                end_ms,
                texts: vec![LyricText {
                    kind: "original".to_owned(),
                    language: Some(item_lang),
                    direction: Some("ltr".to_owned()),
                    text: item.text,
                    segments,
                }],
            });
        }
    }

    if tracks.is_empty() {
        tracks.push(LyricTrack {
            id: "main".to_owned(),
            role: "main".to_owned(),
            label: Some("Lead".to_owned()),
            language: Some(doc_lang.clone()),
            direction: Some("ltr".to_owned()),
        });
    }

    cues.sort_by_key(|c| c.start_ms);

    let mut last_index_by_track: HashMap<String, usize> = HashMap::new();
    for i in 0..cues.len() {
        let tid = cues[i].track_id.clone();
        let cur_start = cues[i].start_ms;
        if let Some(&prev_i) = last_index_by_track.get(&tid)
            && let Some(prev_end) = cues[prev_i].end_ms
            && prev_end > cur_start
        {
            cues[prev_i].end_ms = Some(cur_start);
            for text in &mut cues[prev_i].texts {
                for seg in &mut text.segments {
                    seg.end_ms = seg.end_ms.min(cur_start);
                }
            }
        }
        last_index_by_track.insert(tid, i);
    }

    let rights = copyright.map(|c| LyricsRights {
        copyright: Some(c),
        license: None,
        license_uri: None,
    });

    let media = duration_ms.map(|d| wavora_domain::LyricsMedia {
        duration_ms: Some(d),
        fingerprints: Vec::new(),
    });

    let doc = LyricsDocument {
        offset_ms,
        media,
        metadata: LyricsMetadata {
            title,
            artist: tracks.first().and_then(|t| t.label.clone()),
            album: None,
            contributors: Vec::new(),
            source: None,
            rights,
        },
        tracks,
        cues,
    };

    doc.validate()?;
    Ok(doc)
}
