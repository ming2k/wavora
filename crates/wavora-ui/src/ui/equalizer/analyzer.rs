//! Shared log-frequency axis, independent gain and relative energy scales.
//! Retain the expensive DSP response while the spectrum and focus animate.
use super::{
    ANALYZER_BANDS, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES, EQ_MAX_GAIN_DB, EqualizerSettings, Palette,
};
use crate::ui_widgets::tokens::{analyzer::*, space};
use optics_gfx::{CornerRadii, DisplayList, Encoder, Error};
use wavora_domain::EQ_BAND_OCTAVES;
use wavora_media::{ANALYZER_FREQUENCIES, DspChain};

const PER_BAND: usize = 16;
const ZERO: f32 = HEIGHT / 2.0;
const RANGE: f32 = ZERO - space::MD;
const COLUMNS: usize = 5;
const ROWS: usize = 28;
type Point = (f32, f32);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Chart {
    pub eq: EqualizerSettings,
    pub enabled: bool,
    pub width: f32,
    pub first: usize,
    pub count: usize,
    pub sample_rate: u32,
    pub palette: Palette,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Live {
    pub levels: [f32; ANALYZER_BANDS],
    pub emphasis: [f32; EQ_BAND_COUNT],
}

pub(super) struct CachedChart {
    chart: Chart,
    live: Live,
    response: DisplayList,
    pub list: DisplayList,
    pub revision: u64,
}

pub(super) fn update(
    cache: &mut Option<CachedChart>,
    chart: Chart,
    live: Live,
) -> Result<bool, Error> {
    let response = if let Some(old) = cache.as_ref().filter(|old| old.chart == chart) {
        if old.live == live {
            return Ok(false);
        }
        old.response.clone()
    } else {
        chart.response()?
    };
    let list = chart.compose(&live, &response)?;
    let revision = cache.as_ref().map_or(1, |old| old.revision.wrapping_add(1));
    *cache = Some(CachedChart {
        chart,
        live,
        response,
        list,
        revision,
    });
    Ok(true)
}

// Global strip coordinates. The middle of each five-column group sits
// exactly on its EQ center, including when the deck wraps onto two rows.
fn frequency(strip: f32) -> f32 {
    EQ_BAND_FREQUENCIES[0] * ((strip - 0.5) * EQ_BAND_OCTAVES).exp2()
}

fn level_at(levels: &[f32; ANALYZER_BANDS], hz: f32) -> f32 {
    let hi = ANALYZER_FREQUENCIES.partition_point(|&center| center < hz);
    if hi == ANALYZER_BANDS || hz < ANALYZER_FREQUENCIES[0] {
        return 0.0;
    }
    if hi == 0 {
        return levels[0];
    }
    let lo = hi - 1;
    let ratio = (hz / ANALYZER_FREQUENCIES[lo]).log2()
        / (ANALYZER_FREQUENCIES[hi] / ANALYZER_FREQUENCIES[lo]).log2();
    levels[lo] + ratio * (levels[hi] - levels[lo])
}

fn response_y(db: f32) -> f32 {
    ZERO - RANGE * (db / EQ_MAX_GAIN_DB).clamp(-1.0, 1.0)
}

#[allow(clippy::cast_precision_loss)]
impl Chart {
    fn center_x(&self, band: usize) -> f32 {
        (band - self.first) as f32 * self.width / self.count as f32
            + self.width / (2.0 * self.count as f32)
    }

    fn matrix(&self, enc: &mut Encoder, live: &Live) {
        let pitch = self.width / (COLUMNS * self.count) as f32;
        let gap = (pitch * 0.18).clamp(COLUMN_GAP_MIN, COLUMN_GAP_MAX);
        let focus = live.emphasis.into_iter().fold(0.0, f32::max);
        for column in 0..COLUMNS * self.count {
            let strip = (column as f32 + 0.5) / COLUMNS as f32;
            let hz = frequency(self.first as f32 + strip);
            if hz >= self.sample_rate as f32 * 0.49 {
                break;
            }
            let height = level_at(&live.levels, hz) * ROWS as f32;
            let emphasis = live.emphasis[self.first + column / COLUMNS];
            let x = column as f32 * pitch + gap / 2.0;
            for row in 0..height.ceil() as usize {
                // A fractional final segment keeps motion continuous between steps.
                let coverage = (height - row as f32).min(1.0);
                let energy = (row + 1) as f32 / ROWS as f32;
                let y = HEIGHT - space::XS - (row + 1) as f32 * ROW_PITCH;
                let color =
                    self.palette
                        .console_segment(self.enabled, energy, coverage, focus, emphasis);
                enc.fill_rect(x, y, pitch - gap, ROW_PITCH - ROW_GAP, color.raw());
            }
        }
    }

    fn response(&self) -> Result<DisplayList, Error> {
        let mut enc = Encoder::new()?;
        let core = self.palette.console_curve_core(self.enabled).raw();
        // Even subdivision puts a sample exactly at every guide.
        let count = PER_BAND * self.count;
        let response = DspChain::response_db(self.sample_rate, &self.eq);
        let points: Vec<_> = (0..=count)
            .map(|i| {
                let x = i as f32 / PER_BAND as f32;
                (
                    x * self.width / self.count as f32,
                    frequency(self.first as f32 + x),
                )
            })
            .take_while(|&(_, hz)| hz < self.sample_rate as f32 * 0.5)
            .map(|(x, hz)| (x, response_y(response(hz))))
            .collect();
        if points.len() < 2 {
            return enc.finish();
        }
        fill_to(&mut enc, &points, ZERO, |y| {
            self.palette
                .console_gain_fill(self.enabled, (y - ZERO).abs() / RANGE)
                .raw()
        });
        if points
            .iter()
            .all(|p| (p.1 - points[0].1).abs() < f32::EPSILON)
        {
            enc.fill_rect(
                0.0,
                points[0].1 - RESPONSE / 2.0,
                points[points.len() - 1].0,
                RESPONSE,
                core,
            );
        } else {
            for pair in points.windows(2) {
                stroke(&mut enc, pair[0], pair[1], RESPONSE, core);
            }
        }
        enc.finish()
    }

    fn compose(&self, live: &Live, response: &DisplayList) -> Result<DisplayList, Error> {
        let mut enc = Encoder::new()?;
        let p = self.palette;
        for y in [
            ZERO - RANGE,
            ZERO - RANGE / 2.0,
            ZERO + RANGE / 2.0,
            ZERO + RANGE,
        ] {
            enc.fill_rect(0.0, y, self.width, GRID, p.console_grid().raw());
        }
        enc.fill_rect(0.0, ZERO, self.width, GRID, p.console_zero_line().raw());
        for (band, &focus) in live
            .emphasis
            .iter()
            .enumerate()
            .skip(self.first)
            .take(self.count)
        {
            let x = self.center_x(band);
            let w = GRID * (1.0 + focus);
            enc.fill_rect(
                x - w / 2.0,
                space::MD,
                w,
                RANGE * 2.0,
                p.console_guide(self.enabled, focus).raw(),
            );
        }
        if live.levels.iter().any(|&v| v > 0.0) {
            self.matrix(&mut enc, live);
        }
        enc.draw_display_list(response)?;
        for (band, &focus) in live
            .emphasis
            .iter()
            .enumerate()
            .skip(self.first)
            .take(self.count)
        {
            let hz = EQ_BAND_FREQUENCIES[band];
            if focus <= 0.0 || hz >= self.sample_rate as f32 * 0.49 {
                continue;
            }
            let x = self.center_x(band);
            let y = response_y(DspChain::magnitude_response_db(
                hz,
                self.sample_rate,
                &self.eq,
            ));
            for (size, color) in [
                (HALO, p.console_node_halo(self.enabled, focus)),
                (NODE * focus, p.console_curve_core(self.enabled)),
            ] {
                let r = size / 2.0;
                enc.fill_rrect(
                    x - r,
                    y - r,
                    size,
                    size,
                    CornerRadii::uniform(r),
                    0.0,
                    color.raw(),
                );
            }
        }
        enc.finish()
    }
}

/// Optics retained lists expose rectangles, not path fills. Emit disjoint
/// horizontal spans so opacity never accumulates at column boundaries.
fn fill_to(enc: &mut Encoder, points: &[Point], baseline: f32, color: impl Fn(f32) -> u32) {
    let mut row = points.iter().map(|p| p.1).fold(baseline, f32::min).floor();
    let bottom = points.iter().map(|p| p.1).fold(baseline, f32::max);
    while row < bottom {
        let y = row + 0.5;
        let inside = |v: f32| (v < y) == (y < baseline);
        let mut start = inside(points[0].1).then_some(points[0].0);
        let ink = color(y);
        for pair in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            if inside(y0) != inside(y1) {
                let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
                if let Some(left) = start.take() {
                    enc.fill_rect(left, row, x - left, 1.0, ink);
                } else {
                    start = Some(x);
                }
            }
        }
        if let Some(left) = start {
            enc.fill_rect(left, row, points[points.len() - 1].0 - left, 1.0, ink);
        }
        row += 1.0;
    }
}

/// Opaque strokes allow adjacent ends to overlap without a brighter seam.
fn stroke(enc: &mut Encoder, a: Point, b: Point, width: f32, color: u32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let r = width / 2.0;
    enc.save();
    enc.translate(a.0, a.1);
    enc.rotate(dy.atan2(dx));
    enc.fill_rrect(
        -r,
        -r,
        dx.hypot(dy) + width,
        width,
        CornerRadii::uniform(r),
        0.0,
        color,
    );
    enc.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_widgets::Appearance;
    use optics_gfx::{Canvas, CanvasPassOptions};

    fn chart(appearance: Appearance) -> Chart {
        Chart {
            eq: EqualizerSettings::default(),
            enabled: true,
            width: 800.0,
            first: 0,
            count: EQ_BAND_COUNT,
            sample_rate: 48_000,
            palette: Palette::new(appearance, [225, 182, 102]),
        }
    }

    #[test]
    fn column_centers_share_the_fader_axis() {
        assert_eq!(COLUMNS * EQ_BAND_COUNT, 75);
        for (band, hz) in EQ_BAND_FREQUENCIES.into_iter().enumerate() {
            let mid = band * COLUMNS + COLUMNS / 2;
            let center = frequency((mid as f32 + 0.5) / COLUMNS as f32);
            assert!((center / hz - 1.0).abs() < 1e-5);
        }
        for column in 0..COLUMNS * EQ_BAND_COUNT {
            let hz = frequency((column as f32 + 0.5) / COLUMNS as f32);
            assert!((level_at(&[1.0; ANALYZER_BANDS], hz) - 1.0).abs() < 1e-5);
        }
        let levels = std::array::from_fn(|i| i as f32 / ANALYZER_BANDS as f32);
        for (i, hz) in ANALYZER_FREQUENCIES.into_iter().enumerate() {
            assert!((level_at(&levels, hz) - levels[i]).abs() < 1e-5);
        }
        assert!(level_at(&levels, 21_000.0).abs() < f32::EPSILON);
        assert!(level_at(&[1.0; ANALYZER_BANDS], 15.0).abs() < f32::EPSILON);
    }

    #[test]
    fn fractional_top_segment_and_silent_cells() {
        let chart = chart(Appearance::Dark);
        let mut live = Live {
            levels: [0.0; ANALYZER_BANDS],
            emphasis: [0.0; EQ_BAND_COUNT],
        };
        for (level, rows) in [(0.0, 0), (0.5, 14), (0.51, 15), (1.0, 28)] {
            live.levels.fill(level);
            let mut enc = Encoder::new().unwrap();
            chart.matrix(&mut enc, &live);
            let list = enc.finish().unwrap();
            assert_eq!(list.command_count(), rows * 75);
        }
        let alpha = |coverage| {
            chart
                .palette
                .console_segment(true, 0.5, coverage, 0.0, 0.0)
                .a()
        };
        assert_eq!(alpha(0.0), 0);
        assert!(alpha(0.25) < alpha(0.5) && alpha(0.5) < alpha(1.0));
    }

    #[test]
    fn only_response_inputs_rebuild_the_dsp_layer() {
        let mut cache = None;
        let mut chart = chart(Appearance::Dark);
        let mut live = Live {
            levels: [0.0; ANALYZER_BANDS],
            emphasis: [0.0; EQ_BAND_COUNT],
        };
        assert!(update(&mut cache, chart, live).unwrap());
        let first = cache.as_ref().unwrap().response.clone();
        assert!(!update(&mut cache, chart, live).unwrap());
        live.levels[4] = 0.5;
        live.emphasis[2] = 1.0;
        assert!(update(&mut cache, chart, live).unwrap());
        assert_eq!(cache.as_ref().unwrap().response.as_raw(), first.as_raw());
        chart.eq.preamp_db = -3.0;
        assert!(update(&mut cache, chart, live).unwrap());
        assert_ne!(cache.unwrap().response.as_raw(), first.as_raw());
    }

    #[test]
    fn render_analyzer_in_both_appearances() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let mut chart = chart(appearance);
            let mut live = Live {
                levels: [
                    0.25, 0.31, 0.34, 0.41, 0.44, 0.52, 0.49, 0.67, 0.71, 0.63, 0.47, 0.49, 0.44,
                    0.32, 0.35, 0.41, 0.49, 0.43, 0.38, 0.3, 0.35, 0.32, 0.25, 0.38, 0.44, 0.3,
                    0.22, 0.19, 0.23, 0.15, 0.11, 0.12, 0.085, 0.061, 0.037, 0.025, 0.019, 0.01,
                ],
                emphasis: [0.0; EQ_BAND_COUNT],
            };
            if appearance == Appearance::Light {
                chart.eq.bands_db = [
                    3.0, 4.0, 3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -4.0, -1.0, 0.0, 2.0, 3.0, 2.0, 1.0,
                ];
                live.emphasis[8] = 1.0;
            }
            let list = chart.compose(&live, &chart.response().unwrap()).unwrap();
            let mut canvas = Canvas::new_cpu(1600, HEIGHT as u32 * 2, 2.0).unwrap();
            let session = canvas
                .begin_session(
                    (),
                    CanvasPassOptions {
                        clear: Some(chart.palette.console_display().raw()),
                        ..Default::default()
                    },
                )
                .unwrap();
            session.submit_display_list(&list).unwrap();
            session.end().unwrap();
            let (w, h, stride, pixels) = canvas.read_pixels().unwrap();
            let pixel = |x: usize, y: usize| {
                let i = y * stride as usize + x * 4;
                &pixels[i..i + 4]
            };
            assert_ne!(pixel(310, 217), pixel(310, 10));
            if appearance == Appearance::Light {
                // The focused 1 kHz guide is at the center of strip nine.
                assert_ne!(pixel(906, 44), pixel(910, 44));
            } else {
                let center = h as usize / 2;
                assert_ne!(pixel(10, center), pixel(10, 10));
                assert!((1..w as usize - 1).all(|x| pixel(x, center) == pixel(10, center)));
            }
        }
    }
}
