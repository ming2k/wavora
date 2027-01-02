//! Host-side W3C TTML semantic lyric rasterizer for VFX shaders (ADR-0010 §5).
//!
//! Renders a [`VfxLyricCue`] (main line + optional translation) onto a fixed
//! offscreen RGBA8 canvas using `cosmic-text` (full Unicode, CJK, and `BiDi`
//! shaping via the resolved Wavora families and system fallback). Each pixel encodes:
//! - `A`: crisp anti-aliased glyph coverage (`0..=255`)
//! - `R`: premultiplied normalized syllable start time (`0..=255`)
//! - `G`: premultiplied normalized syllable end time (`0..=255`)
//! - `B`: premultiplied semantic role (`0.0` lead, `0.5` translation, `1.0` backing)

use crate::vfx::abi::{VfxLyricCue, VfxTrackMeta};
use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap,
};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

/// Default offscreen lyric texture width in pixels (`HiDPI` semantic atlas, ADR-0015).
pub const LYRIC_TEX_WIDTH: u32 = 2048;
/// Default offscreen lyric texture height in pixels (`HiDPI` semantic atlas, ADR-0015).
pub const LYRIC_TEX_HEIGHT: u32 = 512;

/// Default offscreen track metadata texture width in pixels (`HiDPI` 3:2 semantic atlas).
pub const TRACK_INFO_TEX_WIDTH: u32 = 1024;
/// Default offscreen track metadata texture height in pixels (`HiDPI` 3:2 semantic atlas).
pub const TRACK_INFO_TEX_HEIGHT: u32 = 682;

/// Rasterized semantic RGBA8 lyric texture ready for GPU upload.
#[derive(Debug, Clone)]
pub struct RasterizedLyric {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rasterized semantic RGBA8 track metadata texture ready for GPU upload.
///
/// Channel encoding:
/// - `R`: premultiplied title glyph coverage (`0..=255`)
/// - `G`: premultiplied artist glyph coverage (`0..=255`)
/// - `B`: premultiplied album glyph coverage (`0..=255`)
/// - `A`: combined anti-aliased glyph coverage (`0..=255`)
#[derive(Debug, Clone)]
pub struct RasterizedTrackInfo {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

const BUNDLED_SANS_ALIAS: &str = "Wavora Sans";

/// Offline fallback chain for `cosmic-text` matching Optics UI's
/// `role -> bundled Noto Sans SC -> platform` ordering (ADR-0023).
struct WavoraFallback {
    bundled_sans: bool,
}

impl cosmic_text::Fallback for WavoraFallback {
    fn common_fallback(&self) -> &[&'static str] {
        if self.bundled_sans {
            &[
                BUNDLED_SANS_ALIAS,
                "Noto Sans",
                "DejaVu Sans",
                "FreeSans",
                "Noto Sans Mono",
                "DejaVu Sans Mono",
                "FreeMono",
                "Noto Sans Symbols",
                "Noto Sans Symbols2",
                "Noto Color Emoji",
            ]
        } else {
            cosmic_text::PlatformFallback.common_fallback()
        }
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        cosmic_text::PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        if self.bundled_sans {
            match script {
                unicode_script::Script::Han | unicode_script::Script::Bopomofo => match locale {
                    "ja" => &[BUNDLED_SANS_ALIAS, "Noto Sans CJK JP"],
                    "ko" => &[BUNDLED_SANS_ALIAS, "Noto Sans CJK KR"],
                    "zh-HK" => &[BUNDLED_SANS_ALIAS, "Noto Sans CJK HK"],
                    "zh-TW" => &[BUNDLED_SANS_ALIAS, "Noto Sans CJK TC"],
                    _ => &[BUNDLED_SANS_ALIAS, "Noto Sans CJK SC"],
                },
                unicode_script::Script::Hiragana | unicode_script::Script::Katakana => {
                    &[BUNDLED_SANS_ALIAS, "Noto Sans CJK JP"]
                }
                _ => cosmic_text::PlatformFallback.script_fallback(script, locale),
            }
        } else {
            cosmic_text::PlatformFallback.script_fallback(script, locale)
        }
    }
}

// Alias the exact face, including its collection index. Family names can
// collide with installed copies or other members of a user collection.
fn register(
    db: &mut cosmic_text::fontdb::Database,
    face: Option<&wavora_fonts::Face>,
    alias: &'static str,
) -> Family<'static> {
    let Some(face) = face else {
        return Family::SansSerif;
    };
    let ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(face.data.clone()));
    let mut found = false;
    for id in ids {
        if let Some(mut info) = db.face(id).cloned()
            && info.index == face.index
        {
            info.families = vec![(
                alias.into(),
                cosmic_text::fontdb::Language::English_UnitedStates,
            )];
            info.style = cosmic_text::fontdb::Style::Normal;
            db.push_face_info(info);
            found = true;
        }
        db.remove_face(id);
    }
    if found {
        Family::Name(alias)
    } else {
        Family::SansSerif
    }
}

/// Reusable text rasterizer (initialized lazily on first lyric cue).
pub struct VfxLyricRasterizer {
    lyric_family: Family<'static>,
    stage_sans: Option<Family<'static>>,
    stage_family: Family<'static>,
    scale: f32,
    font_system: FontSystem,
    swash_cache: SwashCache,
}

impl Default for VfxLyricRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl VfxLyricRasterizer {
    /// Creates a rasterizer with the offline defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::with_fonts(&wavora_fonts::Resolved::default())
    }

    fn with_fonts(fonts: &wavora_fonts::Resolved) -> Self {
        let (locale, mut db) = FontSystem::new().into_locale_and_db();
        let bundled_family = fonts
            .fallback
            .as_ref()
            .map(|face| register(&mut db, Some(face), BUNDLED_SANS_ALIAS));
        let bundled_sans = bundled_family == Some(Family::Name(BUNDLED_SANS_ALIAS));
        let lyric_family = match fonts.lyrics.as_ref() {
            Some(face) if face.source == wavora_fonts::Source::Bundled && bundled_sans => {
                Family::Name(BUNDLED_SANS_ALIAS)
            }
            other => register(&mut db, other, "Wavora Lyrics"),
        };
        let stage_family = match fonts.stage.as_ref() {
            Some(face) if face.source == wavora_fonts::Source::Bundled && bundled_sans => {
                Family::Name(BUNDLED_SANS_ALIAS)
            }
            other => register(&mut db, other, "Wavora Stage"),
        };
        let stage_sans = fonts
            .stage
            .as_ref()
            .filter(|face| face.source == wavora_fonts::Source::Display)
            .map(|_| bundled_family.unwrap_or(Family::SansSerif));
        let font_system = FontSystem::new_with_locale_and_db_and_fallback(
            locale,
            db,
            WavoraFallback { bundled_sans },
        );
        Self {
            stage_sans,
            font_system,
            lyric_family,
            stage_family,
            scale: f32::from(fonts.lyrics_percent) / 100.,
            swash_cache: SwashCache::new(),
        }
    }

    /// Rasterizes `cue` into a premultiplied semantic RGBA8 image of size
    /// `(LYRIC_TEX_WIDTH, LYRIC_TEX_HEIGHT)`, using exact binary-search
    /// vertical auto-fit so dense multi-line cues retain maximum legibility
    /// without clipping even at elevated user typography scales (ADR-0027
    /// `INV-SYNC-08`).
    #[must_use]
    pub fn rasterize(&mut self, cue: &VfxLyricCue) -> RasterizedLyric {
        const MIN_MAIN_FONT_PX: f32 = 36.0;
        let width = LYRIC_TEX_WIDTH;
        let height = LYRIC_TEX_HEIGHT;
        let mut rgba = vec![0_u8; (width * height * 4) as usize];

        let has_translation = cue
            .translation
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        let base_main_size = if has_translation { 104.0 } else { 124.0 } * self.scale;
        let base_trans_size = 60.0_f32 * self.scale;
        let pad_x = 80.0_f32;
        let text_width = (width as f32) - pad_x * 2.0;
        let max_content_h = (height as f32) - 48.0;
        let min_fit = (MIN_MAIN_FONT_PX / base_main_size.max(1.0)).clamp(0.22, 0.42);

        let role_u8 = norm_to_u8(cue.role);
        let base_attrs = Attrs::new().family(self.lyric_family).weight(Weight::BOLD);
        let trans_text = cue.translation.as_deref().filter(|t| !t.trim().is_empty());

        let mut shape_at = |fit: f32| {
            let main_font_size = base_main_size * fit;
            let main_line_height = main_font_size * 1.24;

            let mut mbuf = Buffer::new(
                &mut self.font_system,
                Metrics::new(main_font_size, main_line_height),
            );
            mbuf.set_size(Some(text_width), None);
            mbuf.set_wrap(Wrap::WordOrGlyph);

            if cue.segments.is_empty() {
                let color = Color::rgba(0, 255, role_u8, 255);
                mbuf.set_rich_text(
                    [(cue.text.as_str(), base_attrs.clone().color(color))],
                    &base_attrs,
                    Shaping::Advanced,
                    Some(Align::Center),
                );
            } else {
                let spans: Vec<(&str, Attrs<'_>)> = cue
                    .segments
                    .iter()
                    .map(|seg| {
                        let s = norm_to_u8(seg.start_norm);
                        let e = norm_to_u8(seg.end_norm.max(seg.start_norm));
                        (
                            seg.text.as_str(),
                            base_attrs.clone().color(Color::rgba(s, e, role_u8, 255)),
                        )
                    })
                    .collect();
                mbuf.set_rich_text(spans, &base_attrs, Shaping::Advanced, Some(Align::Center));
            }
            mbuf.shape_until_scroll(&mut self.font_system, false);

            let m_lines = mbuf.layout_runs().count().max(1) as f32;
            let m_h = m_lines * main_line_height;

            let gap = 20.0_f32 * fit;
            let tbuf = trans_text.map(|trans| {
                let trans_size = base_trans_size * fit;
                let trans_lh = trans_size * 1.25;
                let trans_attrs = Attrs::new()
                    .family(self.lyric_family)
                    .weight(Weight::MEDIUM)
                    .color(Color::rgba(0, 255, 128, 255));
                let mut buf =
                    Buffer::new(&mut self.font_system, Metrics::new(trans_size, trans_lh));
                buf.set_size(Some(text_width), None);
                buf.set_wrap(Wrap::WordOrGlyph);
                buf.set_rich_text(
                    [(trans, trans_attrs.clone())],
                    &trans_attrs,
                    Shaping::Advanced,
                    Some(Align::Center),
                );
                buf.shape_until_scroll(&mut self.font_system, false);
                (buf, trans_lh)
            });

            let t_h = tbuf.as_ref().map_or(0.0, |(buf, lh)| {
                buf.layout_runs().count().max(1) as f32 * lh + gap
            });
            (mbuf, m_h, tbuf, gap, m_h + t_h)
        };

        // Fast path: 1–2 line cues fit at 1.0× with zero extra shaping passes.
        let mut best = shape_at(1.0);
        if best.4 > max_content_h {
            let floor_layout = shape_at(min_fit);
            if floor_layout.4 > max_content_h {
                best = floor_layout;
            } else {
                best = floor_layout;
                let mut lo = min_fit;
                let mut hi = 1.0_f32;
                for _ in 0..5 {
                    let mid = f32::midpoint(lo, hi);
                    let candidate = shape_at(mid);
                    if candidate.4 <= max_content_h {
                        best = candidate;
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
            }
        }
        let (mut main_buf, main_block_h, mut trans_buf, trans_gap, total_h) = best;

        let top_y = (((height as f32) - total_h) * 0.5).max(20.0);

        let default_color = Color::rgba(0, 255, role_u8, 255);
        blit_buffer(
            &mut main_buf,
            &mut self.font_system,
            &mut self.swash_cache,
            default_color,
            pad_x as i32,
            top_y as i32,
            width,
            height,
            &mut rgba,
        );

        if let Some((buf, _)) = trans_buf.as_mut() {
            let trans_y = (top_y + main_block_h + trans_gap) as i32;
            blit_buffer(
                buf,
                &mut self.font_system,
                &mut self.swash_cache,
                Color::rgba(0, 255, 128, 255),
                pad_x as i32,
                trans_y,
                width,
                height,
                &mut rgba,
            );
        }

        RasterizedLyric {
            width,
            height,
            rgba,
        }
    }

    /// Rasterizes track metadata (`title`, `artist`, optional `album`) into a
    /// `TRACK_INFO_TEX_WIDTH × TRACK_INFO_TEX_HEIGHT` semantic RGBA8 atlas:
    /// - `R`: premultiplied title coverage
    /// - `G`: premultiplied artist coverage
    /// - `B`: premultiplied album coverage
    /// - `A`: combined anti-aliased glyph coverage
    #[must_use]
    pub fn rasterize_track_info(&mut self, meta: &VfxTrackMeta) -> RasterizedTrackInfo {
        let width = TRACK_INFO_TEX_WIDTH;
        let height = TRACK_INFO_TEX_HEIGHT;
        let mut rgba = vec![0_u8; (width * height * 4) as usize];

        let family = |value: &str| {
            self.stage_sans
                .filter(|_| wavora_fonts::display_needs_sans(value))
                .unwrap_or(self.stage_family)
        };
        let title = meta.title.trim();
        let artist = meta.artist.trim();
        let album = meta
            .album
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case(title));

        if title.is_empty() && artist.is_empty() && album.is_none() {
            return RasterizedTrackInfo {
                width,
                height,
                rgba,
            };
        }

        let pad_x = 56.0_f32;
        let text_width = (width as f32) - pad_x * 2.0;

        let title_size = if title.chars().count() > 16 {
            64.0
        } else {
            82.0
        };
        let title_lh = title_size * 1.24;
        let title_color = Color::rgba(255, 0, 0, 255);
        let mut title_buf = if title.is_empty() {
            None
        } else {
            let attrs = Attrs::new()
                .family(family(title))
                .weight(Weight::BOLD)
                .color(title_color);
            let mut buf = Buffer::new(&mut self.font_system, Metrics::new(title_size, title_lh));
            buf.set_size(Some(text_width), Some(title_lh * 3.2));
            buf.set_wrap(Wrap::WordOrGlyph);
            buf.set_rich_text(
                [(title, attrs.clone())],
                &attrs,
                Shaping::Advanced,
                Some(Align::Center),
            );
            buf.shape_until_scroll(&mut self.font_system, false);
            Some((buf, title_lh))
        };

        let artist_size = 52.0_f32;
        let artist_lh = artist_size * 1.28;
        let artist_color = Color::rgba(0, 255, 0, 255);
        let mut artist_buf = if artist.is_empty() {
            None
        } else {
            let attrs = Attrs::new()
                .family(family(artist))
                .weight(Weight::SEMIBOLD)
                .color(artist_color);
            let mut buf = Buffer::new(&mut self.font_system, Metrics::new(artist_size, artist_lh));
            buf.set_size(Some(text_width), Some(artist_lh * 2.2));
            buf.set_wrap(Wrap::WordOrGlyph);
            buf.set_rich_text(
                [(artist, attrs.clone())],
                &attrs,
                Shaping::Advanced,
                Some(Align::Center),
            );
            buf.shape_until_scroll(&mut self.font_system, false);
            Some((buf, artist_lh))
        };

        let album_size = 38.0_f32;
        let album_lh = album_size * 1.30;
        let album_color = Color::rgba(0, 0, 255, 255);
        let mut album_buf = album.map(|album_str| {
            let attrs = Attrs::new()
                .family(family(album_str))
                .weight(Weight::MEDIUM)
                .color(album_color);
            let mut buf = Buffer::new(&mut self.font_system, Metrics::new(album_size, album_lh));
            buf.set_size(Some(text_width), Some(album_lh * 1.5));
            buf.set_wrap(Wrap::WordOrGlyph);
            buf.set_rich_text(
                [(album_str, attrs.clone())],
                &attrs,
                Shaping::Advanced,
                Some(Align::Center),
            );
            buf.shape_until_scroll(&mut self.font_system, false);
            (buf, album_lh)
        });

        let title_block_h = title_buf.as_ref().map_or(0.0, |(b, lh)| {
            (b.layout_runs().count().clamp(1, 3) as f32) * lh
        });
        let artist_block_h = artist_buf.as_ref().map_or(0.0, |(b, lh)| {
            (b.layout_runs().count().clamp(1, 2) as f32) * lh
        });
        let album_block_h = album_buf.as_ref().map_or(0.0, |(b, lh)| {
            (b.layout_runs().count().clamp(1, 1) as f32) * lh
        });

        let gap_title_artist = if title_block_h > 0.0 && artist_block_h > 0.0 {
            30.0
        } else {
            0.0
        };
        let gap_artist_album =
            if (title_block_h > 0.0 || artist_block_h > 0.0) && album_block_h > 0.0 {
                20.0
            } else {
                0.0
            };
        let total_h =
            title_block_h + gap_title_artist + artist_block_h + gap_artist_album + album_block_h;
        let mut cursor_y = (((height as f32) - total_h) * 0.5).max(20.0);

        if let Some((buf, _)) = title_buf.as_mut() {
            blit_buffer(
                buf,
                &mut self.font_system,
                &mut self.swash_cache,
                title_color,
                pad_x as i32,
                cursor_y as i32,
                width,
                height,
                &mut rgba,
            );
            cursor_y += title_block_h + gap_title_artist;
        }
        if let Some((buf, _)) = artist_buf.as_mut() {
            blit_buffer(
                buf,
                &mut self.font_system,
                &mut self.swash_cache,
                artist_color,
                pad_x as i32,
                cursor_y as i32,
                width,
                height,
                &mut rgba,
            );
            cursor_y += artist_block_h + gap_artist_album;
        }
        if let Some((buf, _)) = album_buf.as_mut() {
            blit_buffer(
                buf,
                &mut self.font_system,
                &mut self.swash_cache,
                album_color,
                pad_x as i32,
                cursor_y as i32,
                width,
                height,
                &mut rgba,
            );
        }

        RasterizedTrackInfo {
            width,
            height,
            rgba,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_buffer(
    buf: &mut Buffer,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    default_color: Color,
    offset_x: i32,
    offset_y: i32,
    width: u32,
    height: u32,
    rgba: &mut [u8],
) {
    buf.draw(
        font_system,
        swash_cache,
        default_color,
        |x, y, _w, _h, color| {
            let px = x + offset_x;
            let py = y + offset_y;
            if px < 0 || py < 0 {
                return;
            }
            let ux = px as u32;
            let uy = py as u32;
            if ux >= width || uy >= height {
                return;
            }
            let a = color.a();
            if a == 0 {
                return;
            }
            let idx = ((uy * width + ux) * 4) as usize;
            // Keep the strongest coverage sample (handles slight glyph overlap cleanly).
            if a >= rgba[idx + 3] {
                let af = f32::from(a) / 255.0;
                rgba[idx] = (f32::from(color.r()) * af).round() as u8;
                rgba[idx + 1] = (f32::from(color.g()) * af).round() as u8;
                rgba[idx + 2] = (f32::from(color.b()) * af).round() as u8;
                rgba[idx + 3] = a;
            }
        },
    );
}

fn norm_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Completed background raster output.
enum RasterDone {
    Lyric(u64, RasterizedLyric),
    TrackInfo(u64, RasterizedTrackInfo),
}

/// Latest-wins prioritized mailbox shared with the background raster worker.
/// Holds pending cues in strict priority order (`current` → `next` → `prev` →
/// `lookahead`) plus at most 1 pending track metadata snapshot so rapid
/// scrubbing or track skipping never builds an obsolete FIFO backlog or
/// suffers priority inversion.
#[derive(Default)]
struct RasterMailbox {
    /// Pending cues ordered from highest to lowest priority.
    pending: Vec<VfxLyricCue>,
    /// Key of the lyric cue currently being rasterized on the worker thread.
    working: Option<u64>,
    /// Latest requested track metadata snapshot (latest-wins).
    pending_track: Option<VfxTrackMeta>,
    shutdown: bool,
}

/// Single-worker asynchronous text rasterizer for zero-hitch 1-cue lookahead
/// lyrics (ADR-0013 `INV-SYNC-04`) and off-thread track metadata atlases.
///
/// Keeps a single reusable [`VfxLyricRasterizer`] (`FontSystem` + `SwashCache`)
/// off the render thread so CPU glyph shaping and RGBA8 blitting never stall
/// frame presentation. Uses a latest-wins prioritized mailbox so rapid seeking
/// or track skipping immediately preempts stale work.
pub struct AsyncLyricRasterizer {
    mailbox: Arc<(Mutex<RasterMailbox>, Condvar)>,
    rx: Receiver<RasterDone>,
    in_flight: HashSet<u64>,
    ready: HashMap<u64, RasterizedLyric>,
    /// Keys belonging to currently visible `{prev, current, next}` GPU slots
    /// that still need a follow-up frame once rasterization finishes. Pure
    /// lookahead keys stay warm in `ready` without keeping paused UI awake.
    urgent_keys: HashSet<u64>,
    track_in_flight: Option<u64>,
    track_ready: Option<(u64, RasterizedTrackInfo)>,
    worker: Option<JoinHandle<()>>,
}

impl Default for AsyncLyricRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncLyricRasterizer {
    /// Spawns a dedicated background thread for off-thread text rasterization.
    #[must_use]
    pub fn new() -> Self {
        Self::with_fonts(wavora_fonts::Resolved::default())
    }

    #[must_use]
    pub fn with_fonts(fonts: wavora_fonts::Resolved) -> Self {
        let mailbox = Arc::new((Mutex::new(RasterMailbox::default()), Condvar::new()));
        let worker_mailbox = Arc::clone(&mailbox);
        let (done_tx, done_rx) = mpsc::channel::<RasterDone>();
        let worker = thread::Builder::new()
            .name("wavora-lyric-raster".to_owned())
            .spawn(move || {
                let mut rasterizer = VfxLyricRasterizer::with_fonts(&fonts);
                let (lock, cvar) = &*worker_mailbox;
                loop {
                    enum Job {
                        Lyric(VfxLyricCue),
                        Track(VfxTrackMeta),
                    }
                    let job = {
                        let mut guard = lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        while guard.pending.is_empty()
                            && guard.pending_track.is_none()
                            && !guard.shutdown
                        {
                            guard = cvar
                                .wait(guard)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                        if guard.shutdown {
                            break;
                        }
                        if !guard.pending.is_empty() {
                            let cue = guard.pending.remove(0);
                            guard.working = Some(cue.key);
                            Job::Lyric(cue)
                        } else if let Some(track) = guard.pending_track.take() {
                            Job::Track(track)
                        } else {
                            continue;
                        }
                    };
                    let (msg, was_lyric) = match job {
                        Job::Lyric(cue) => {
                            let key = cue.key;
                            let raster = rasterizer.rasterize(&cue);
                            (RasterDone::Lyric(key, raster), true)
                        }
                        Job::Track(meta) => {
                            let key = meta.key;
                            let raster = rasterizer.rasterize_track_info(&meta);
                            (RasterDone::TrackInfo(key, raster), false)
                        }
                    };
                    let sent = done_tx.send(msg).is_ok();
                    if was_lyric {
                        let mut guard = lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.working = None;
                    }
                    if !sent {
                        break;
                    }
                }
            })
            .ok();
        Self {
            mailbox,
            rx: done_rx,
            in_flight: HashSet::new(),
            ready: HashMap::new(),
            urgent_keys: HashSet::new(),
            track_in_flight: None,
            track_ready: None,
            worker,
        }
    }

    /// Drains any completed rasters from the background worker without blocking.
    pub fn poll_ready(&mut self) {
        while let Ok(done) = self.rx.try_recv() {
            match done {
                RasterDone::Lyric(key, raster) => {
                    self.in_flight.remove(&key);
                    self.ready.insert(key, raster);
                }
                RasterDone::TrackInfo(key, raster) => {
                    if self.track_in_flight == Some(key) {
                        self.track_in_flight = None;
                    }
                    self.track_ready = Some((key, raster));
                }
            }
        }
    }

    /// Requests off-thread rasterization of `meta` (latest-wins) unless it is
    /// already staged or in flight.
    pub fn request_track_info(&mut self, meta: &VfxTrackMeta) {
        self.poll_ready();
        if self
            .track_ready
            .as_ref()
            .is_some_and(|(k, _)| *k == meta.key)
            || self.track_in_flight == Some(meta.key)
        {
            return;
        }
        self.track_ready = None;
        self.track_in_flight = Some(meta.key);
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.pending_track = Some(meta.clone());
        cvar.notify_one();
    }

    /// Takes a completed track metadata raster matching `key`, if ready.
    #[must_use]
    pub fn take_ready_track_info(&mut self, key: u64) -> Option<RasterizedTrackInfo> {
        if self.track_ready.as_ref().is_some_and(|(k, _)| *k == key) {
            self.track_ready.take().map(|(_, r)| r)
        } else {
            None
        }
    }

    /// Cancels any pending or staged track metadata raster.
    pub fn clear_track_info(&mut self) {
        self.track_in_flight = None;
        self.track_ready = None;
        let (lock, _) = &*self.mailbox;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.pending_track = None;
    }

    /// Replaces the pending mailbox with `prioritized_missing` (ordered
    /// `current`, `next`, `prev`), preempting any obsolete queued cues from
    /// rapid scrubbing and keeping staging memory strictly bounded to
    /// `active_keys`.
    pub fn sync_requests(&mut self, prioritized_missing: &[&VfxLyricCue], active_keys: &[u64]) {
        self.sync_window(prioritized_missing, &[], active_keys);
    }

    /// Synchronizes both urgent visible slot misses (`current → next → prev`)
    /// and non-urgent upcoming lookahead cues (`next + 1`, `next + 2`, ...)
    /// against `active_keys` (ADR-0027 `INV-SYNC-08`).
    ///
    /// Rebuilds the pending queue in strict priority order on every call so a
    /// previously queued lookahead cue promoted into `current` immediately
    /// moves to the head of the queue (zero priority inversion). Lookahead
    /// cues remain cached in `ready` without keeping paused-mode frames awake.
    pub fn sync_window(
        &mut self,
        visible_missing: &[&VfxLyricCue],
        lookahead: &[&VfxLyricCue],
        active_keys: &[u64],
    ) {
        self.poll_ready();
        self.ready.retain(|k, _| active_keys.contains(k));
        self.urgent_keys.clear();
        for &cue in visible_missing {
            if !self.ready.contains_key(&cue.key) {
                self.urgent_keys.insert(cue.key);
            }
        }

        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let working = guard.working;

        let mut next_pending = Vec::with_capacity(visible_missing.len() + lookahead.len());
        for &cue in visible_missing.iter().chain(lookahead.iter()) {
            if !self.ready.contains_key(&cue.key)
                && working != Some(cue.key)
                && !next_pending.iter().any(|c: &VfxLyricCue| c.key == cue.key)
            {
                next_pending.push(cue.clone());
            }
        }

        self.in_flight.clear();
        if let Some(w) = working
            && active_keys.contains(&w)
            && !self.ready.contains_key(&w)
        {
            self.in_flight.insert(w);
        }
        for cue in &next_pending {
            self.in_flight.insert(cue.key);
        }

        guard.pending = next_pending;
        if !guard.pending.is_empty() {
            cvar.notify_one();
        }
    }

    /// Enqueues a single `cue` for background rasterization (convenience helper).
    pub fn request(&mut self, cue: &VfxLyricCue) {
        self.urgent_keys.insert(cue.key);
        if self.ready.contains_key(&cue.key) || self.in_flight.contains(&cue.key) {
            return;
        }
        self.in_flight.insert(cue.key);
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.pending.iter().any(|c| c.key == cue.key) {
            guard.pending.push(cue.clone());
            cvar.notify_one();
        }
    }

    /// Takes a completed raster for `key`, if available.
    #[must_use]
    pub fn take_ready(&mut self, key: u64) -> Option<RasterizedLyric> {
        let out = self.ready.remove(&key);
        if out.is_some() {
            self.urgent_keys.remove(&key);
        }
        out
    }

    /// Whether any requested visible cue or track metadata is still
    /// rasterizing or staged for immediate GPU upload, signaling the host to
    /// schedule another frame (even while paused).
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.has_pending_lyrics() || self.has_pending_track_info()
    }

    /// Whether any currently visible `{prev, current, next}` slot is still
    /// awaiting off-thread rasterization or upload.
    #[must_use]
    pub fn has_pending_lyrics(&self) -> bool {
        self.urgent_keys
            .iter()
            .any(|k| self.in_flight.contains(k) || self.ready.contains_key(k))
    }

    /// Whether any lyric raster (visible or lookahead) is in flight or staged
    /// in memory.
    #[must_use]
    pub fn has_staged_lyrics(&self) -> bool {
        !self.in_flight.is_empty() || !self.ready.is_empty() || !self.urgent_keys.is_empty()
    }

    #[must_use]
    pub fn has_pending_track_info(&self) -> bool {
        self.track_in_flight.is_some() || self.track_ready.is_some()
    }

    /// Drops staged rasters outside `keep` so CPU staging memory remains
    /// strictly bounded.
    pub fn retain_keys(&mut self, keep: &[u64]) {
        self.ready.retain(|k, _| keep.contains(k));
        self.in_flight.retain(|k| keep.contains(k));
        self.urgent_keys.retain(|k| keep.contains(k));
    }

    /// Clears all pending lyric requests and staged lyric rasters.
    pub fn clear_lyrics(&mut self) {
        self.poll_ready();
        self.ready.clear();
        self.in_flight.clear();
        self.urgent_keys.clear();
        let (lock, _) = &*self.mailbox;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.pending.clear();
    }

    /// Clears all pending requests and staged rasters (e.g. on GPU teardown).
    pub fn clear(&mut self) {
        self.clear_lyrics();
        self.clear_track_info();
    }
}

impl Drop for AsyncLyricRasterizer {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.mailbox;
            let mut guard = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.shutdown = true;
            guard.pending.clear();
            cvar.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod typography_tests {
    use super::*;
    #[test]
    fn typography_aliases_resolve_to_distinct_faces() {
        let raster = VfxLyricRasterizer::new();
        assert_eq!(raster.lyric_family, Family::Name(BUNDLED_SANS_ALIAS));
        assert_eq!(raster.stage_sans, Some(Family::Name(BUNDLED_SANS_ALIAS)));
        assert_eq!(raster.stage_family, Family::Name("Wavora Stage"));
        let db = raster.font_system.db();
        let query = |family| {
            db.query(&cosmic_text::fontdb::Query {
                families: &[family],
                ..Default::default()
            })
            .unwrap()
        };
        assert_ne!(query(raster.lyric_family), query(raster.stage_family));
    }

    #[test]
    fn custom_latin_lyrics_face_chains_offline_bundled_han_fallback() {
        let display = wavora_fonts::Face::display().expect("workspace display font");
        let bundled = wavora_fonts::Face::bundled().expect("workspace bundled font");
        let fonts = wavora_fonts::Resolved {
            interface: Some(display.clone()),
            lyrics: Some(display.clone()),
            stage: Some(display),
            fallback: Some(bundled),
            lyrics_percent: 100,
        };
        let mut raster = VfxLyricRasterizer::with_fonts(&fonts);
        assert_eq!(raster.lyric_family, Family::Name("Wavora Lyrics"));
        assert!(
            raster
                .font_system
                .db()
                .query(&cosmic_text::fontdb::Query {
                    families: &[Family::Name(BUNDLED_SANS_ALIAS)],
                    ..Default::default()
                })
                .is_some()
        );
        let cue = VfxLyricCue {
            key: 1,
            text: "Rain 音乐".into(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let out = raster.rasterize(&cue);
        assert!(out.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    }

    #[test]
    fn hermetic_zero_host_font_fallback_rasterizes_han_via_bundled_sans() {
        let display = wavora_fonts::Face::display().expect("workspace display font");
        let bundled = wavora_fonts::Face::bundled().expect("workspace bundled font");

        // Build a FontSystem with ZERO host fonts to prove offline fallback
        // resolves Han glyphs exclusively through `Wavora Sans`.
        let mut db = cosmic_text::fontdb::Database::new();
        let bundled_family = register(&mut db, Some(&bundled), BUNDLED_SANS_ALIAS);
        let lyric_family = register(&mut db, Some(&display), "Wavora Lyrics");
        assert_eq!(bundled_family, Family::Name(BUNDLED_SANS_ALIAS));
        assert_eq!(lyric_family, Family::Name("Wavora Lyrics"));
        let bundled_id = db
            .query(&cosmic_text::fontdb::Query {
                families: &[bundled_family],
                ..Default::default()
            })
            .expect("bundled sans id");
        let lyric_id = db
            .query(&cosmic_text::fontdb::Query {
                families: &[lyric_family],
                ..Default::default()
            })
            .expect("display lyric id");
        assert_ne!(bundled_id, lyric_id);

        let font_system = FontSystem::new_with_locale_and_db_and_fallback(
            "en-US".to_owned(),
            db,
            WavoraFallback { bundled_sans: true },
        );
        let mut raster = VfxLyricRasterizer {
            lyric_family,
            stage_sans: Some(bundled_family),
            stage_family: lyric_family,
            scale: 1.0,
            font_system,
            swash_cache: SwashCache::new(),
        };

        // Pure Han cue: Cormorant Garamond has zero Han glyphs, and no host
        // fonts are loaded, so coverage can come ONLY from `Wavora Sans`.
        let cue = VfxLyricCue {
            key: 2,
            text: "音乐歌词".into(),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let out = raster.rasterize(&cue);
        let lit_pixels = out
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0)
            .count();
        assert!(
            lit_pixels > 500,
            "expected Han glyphs rasterized from offline bundled sans, got {lit_pixels} lit px"
        );
    }

    #[test]
    fn dense_multiline_cue_auto_fits_without_bottom_edge_clipping() {
        let fonts = wavora_fonts::Resolved {
            lyrics_percent: 130,
            ..Default::default()
        };
        let mut raster = VfxLyricRasterizer::with_fonts(&fonts);
        let cue = VfxLyricCue {
            key: 3,
            text: "松木恒秀（E.ギター）、岡沢章（ベース）、坂本龍一（キーボード）、村上\"PONTA\"秀一（ドラムス）、吉田美奈子（コーラス）".into(),
            translation: Some(
                "Matsuki Tsunehide (E. Guitar), Okazawa Akira (Bass), Sakamoto Ryuichi (Keyboards), Murakami Shuichi (Drums), Yoshida Minako (Chorus)".into(),
            ),
            segments: Vec::new(),
            role: 0.0,
        };
        let out = raster.rasterize(&cue);
        let row_stride = (out.width * 4) as usize;
        // Translation glyphs (encoded with B ≈ 128) must appear cleanly and the
        // very bottom 8 pixel rows must remain clear (no bottom-edge clipping),
        // even at 130% user typography scale.
        let has_translation_pixels = out
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] > 32 && px[2] > 16);
        assert!(
            has_translation_pixels,
            "translation line must not be clipped off the bottom of 2048x512 atlas"
        );
        let bottom_band = &out.rgba[(out.height as usize - 8) * row_stride..];
        let bottom_lit = bottom_band
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 8)
            .count();
        assert_eq!(
            bottom_lit, 0,
            "auto-fit must preserve clean bottom margin inside 2048x512 atlas"
        );
    }

    #[test]
    fn sync_window_promotes_queued_lookahead_cue_to_head_without_priority_inversion() {
        let make_cue = |key: u64| VfxLyricCue {
            key,
            text: format!("Cue {key}"),
            translation: None,
            segments: Vec::new(),
            role: 0.0,
        };
        let (done_tx, done_rx) = mpsc::channel::<RasterDone>();
        drop(done_tx);
        let mailbox = Arc::new((Mutex::new(RasterMailbox::default()), Condvar::new()));
        let mut raster = AsyncLyricRasterizer {
            mailbox: Arc::clone(&mailbox),
            rx: done_rx,
            in_flight: HashSet::new(),
            ready: HashMap::new(),
            urgent_keys: HashSet::new(),
            track_in_flight: None,
            track_ready: None,
            worker: None,
        };
        let c1 = make_cue(1);
        let c2 = make_cue(2);
        let c3 = make_cue(3);
        let c4 = make_cue(4);

        // Initially queue c1 and c2 as low-priority lookahead.
        raster.sync_window(&[], &[&c1, &c2], &[1, 2]);
        {
            let guard = mailbox.0.lock().unwrap();
            let keys: Vec<u64> = guard.pending.iter().map(|c| c.key).collect();
            assert_eq!(keys, vec![1, 2]);
        }

        // Rapid jump: c2 is now `current` (urgent), c3 is `next`, c4 is lookahead.
        // c2 must jump directly to index 0 ahead of c3 and c4!
        raster.sync_window(&[&c2, &c3], &[&c4], &[2, 3, 4]);
        {
            let guard = mailbox.0.lock().unwrap();
            let keys: Vec<u64> = guard.pending.iter().map(|c| c.key).collect();
            assert_eq!(keys, vec![2, 3, 4]);
        }
        assert!(raster.has_pending_lyrics());
    }
}
