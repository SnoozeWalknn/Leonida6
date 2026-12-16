//! The performance panel (F9, [`super::perf`]) as a pane of frosted glass
//! in the output's top left corner: rounded, the frame behind it blurred
//! and tinted, a soft shadow around it and a light along its top edge, its
//! figures in the Inter typeface. Two layouts: simple (the frame rate with
//! a line of the last frames' times, the 1% low and the render size) and
//! full (that, a bar graph of the frames' times, the lows, the processors,
//! the memory and the card's memory by the layer's pools).
//!
//! The panel is drawn on the processor ([`draw`], on the panel's worker)
//! into premultiplied eight-bit colours with coverage, in the display's
//! values, and kept in an upload buffer ([`upload`]). Each present while it
//! shows ([`record`]) copies the part of the back buffer under it into a
//! texture of ours, and one draw lays the panel over the back buffer: under
//! the glass the copy blurred, elsewhere the copy as it was, the panel's
//! pixels over either.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use fontdue::{Font, FontSettings, Metrics};

/// What the panel shows, gathered by [`super::perf`].
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hud {
    /// The full layout, not the simple one.
    pub(crate) full: bool,
    /// The title's frames over the last second: the rate and the mean time.
    pub(crate) rate: Option<(f32, f32)>,
    /// The rate the swap chain shows at while frame generation runs.
    pub(crate) shown: Option<f64>,
    /// The last frames' times (ms), oldest first.
    pub(crate) times: Vec<f32>,
    /// A frame longer than this (ms) is a hitch in the graph.
    pub(crate) hitch_ms: f32,
    /// Render and output size (`crate::dlss::dispatch_sizes`).
    pub(crate) render: Option<[u32; 4]>,
    /// The last minute's 1% low, 0.1% low and longest frame (ms).
    pub(crate) lows: Option<[f32; 3]>,
    /// The card's busy share (%) and the megabytes a frame copied.
    pub(crate) gpu: Option<[f32; 2]>,
    /// This process's and the PC's processor use (%), the busiest thread's.
    pub(crate) cpu: Option<(f32, f32, Option<f32>)>,
    /// The process's private memory in the PC's (bytes).
    pub(crate) ram: u64,
    pub(crate) card: Option<Card>,
    /// Further rows (Frame Warp's): label, value, whether it warns.
    pub(crate) extra: Vec<(&'static str, String, bool)>,
    /// Host pipelines made and loaded, and (made now, queued) while any is.
    pub(crate) pipelines: u64,
    pub(crate) compiling: Option<(u64, u64)>,
    /// What limits the frame rate (`super::advisor`); in the simple layout
    /// only a memory problem.
    pub(crate) limiter: Option<Limiter>,
}

/// The advisor's limiter: its figure, the tone it is said in, and what
/// helps.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Limiter {
    pub(crate) figure: String,
    pub(crate) tone: super::Tone,
    pub(crate) tip: Option<&'static str>,
}

/// The card's memory (bytes).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Card {
    pub(crate) used: u64,
    pub(crate) target: Option<u64>,
    pub(crate) budget: u64,
    /// The meter's parts, left to right, and its whole.
    pub(crate) meter: Vec<(u64, [u8; 3])>,
    pub(crate) scale: u64,
    /// The legend's rows: name, size, colour.
    pub(crate) legend: Vec<(&'static str, u64, [u8; 3])>,
    /// The PC's memory shared with the card: used, budget.
    pub(crate) shared: (u64, u64),
}

/// The panel drawn: premultiplied RGBA8 (red in the low byte), rows top to
/// bottom, the glass's rectangle in it and its corners' radius, and how far
/// the frame behind the glass is blurred, in its pixels.
pub(super) struct Drawn {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixels: Vec<u32>,
    pub(super) glass: [f32; 4],
    pub(super) radius: f32,
    pub(super) blur: f32,
}

// The design's colours, display values.
const WHITE: [f32; 3] = rgb(0xF6, 0xF3, 0xFC);
const DIM: [f32; 3] = rgb(0x9A, 0x94, 0xA8);
const LABEL: [f32; 3] = rgb(0x8E, 0x88, 0x9E);
const LAVENDER: [f32; 3] = rgb(0xCD, 0xBB, 0xFA);
const SOURCE: [f32; 3] = rgb(0xA6, 0x88, 0xF0);
const ACCENT: [f32; 3] = rgb(0x95, 0x74, 0xEF);
const GLOW: [f32; 3] = rgb(0xB0, 0x96, 0xFF);
const WARN: [f32; 3] = rgb(0xFB, 0xBF, 0x24);
const LEGEND: [f32; 3] = rgb(0xD9, 0xD4, 0xE4);
const TINT: [f32; 3] = rgb(0x18, 0x13, 0x24);
const BAR_TOP: [f32; 3] = rgb(0xA9, 0x8D, 0xF8);
const BAR_FOOT: [f32; 3] = rgb(0x6A, 0x4D, 0xC8);
const BAR_NEW: [f32; 3] = rgb(0xD4, 0xC5, 0xFF);

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

fn from_bytes([r, g, b]: [u8; 3]) -> [f32; 3] {
    rgb(r, g, b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

static FONTS: LazyLock<[Font; 4]> = LazyLock::new(|| {
    let load = |bytes: &'static [u8]| Font::from_bytes(bytes, FontSettings::default()).expect("the embedded Inter font parses");
    [
        load(include_bytes!("fonts/Inter-Regular.ttf")),
        load(include_bytes!("fonts/Inter-Medium.ttf")),
        load(include_bytes!("fonts/Inter-SemiBold.ttf")),
        load(include_bytes!("fonts/Inter-Bold.ttf")),
    ]
});

fn font(weight: Weight) -> &'static Font {
    &FONTS[weight as usize]
}

type Glyphs = HashMap<(Weight, char, u32), Arc<(Metrics, Vec<u8>)>>;
static GLYPHS: LazyLock<Mutex<Glyphs>> = LazyLock::new(Mutex::default);

/// A glyph's coverage, rasterized once for each weight and size (in
/// quarters of a pixel).
fn glyph(weight: Weight, c: char, px: f32) -> Arc<(Metrics, Vec<u8>)> {
    let key = (weight, c, (px * 4.0).round() as u32);
    let mut cache = GLYPHS.lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(key).or_insert_with(|| Arc::new(font(weight).rasterize(c, key.2 as f32 / 4.0))).clone()
}

#[derive(Debug, Clone, Copy)]
struct Style {
    size: f32,
    weight: Weight,
    /// Added after each character but the last, in pixels.
    track: f32,
    colour: [f32; 3],
}

/// A run of text in one style, for a row's value.
struct Run {
    text: String,
    style: Style,
}

fn run(text: impl Into<String>, style: Style) -> Run {
    Run { text: text.into(), style }
}

/// Premultiplied colours being drawn into.
struct Paint {
    width: usize,
    height: usize,
    px: Vec<[f32; 4]>,
}

impl Paint {
    fn over(&mut self, x: usize, y: usize, colour: [f32; 3], alpha: f32) {
        if alpha <= 0.0 || x >= self.width || y >= self.height {
            return;
        }
        let alpha = alpha.min(1.0);
        let p = &mut self.px[y * self.width + x];
        let keep = 1.0 - alpha;
        for n in 0..3 {
            p[n] = colour[n] * alpha + p[n] * keep;
        }
        p[3] = alpha + p[3] * keep;
    }

    /// Lays `shade(x, y)` (at each pixel's middle) over the pixels of the
    /// box from (x0, y0) to (x1, y1).
    fn area(&mut self, [x0, y0, x1, y1]: [f32; 4], mut shade: impl FnMut(f32, f32) -> Option<([f32; 3], f32)>) {
        let clamp = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
        let (xa, xb) = (clamp(x0.floor(), self.width), clamp(x1.ceil(), self.width));
        let (ya, yb) = (clamp(y0.floor(), self.height), clamp(y1.ceil(), self.height));
        for y in ya..yb {
            for x in xa..xb {
                if let Some((colour, alpha)) = shade(x as f32 + 0.5, y as f32 + 0.5) {
                    self.over(x, y, colour, alpha);
                }
            }
        }
    }
}

/// The signed distance from (x, y) to a rounded rectangle's edge, negative
/// inside.
fn rounded([x0, y0, x1, y1]: [f32; 4], radius: f32, x: f32, y: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hx, hy) = ((x1 - x0) / 2.0 - radius, (y1 - y0) / 2.0 - radius);
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius
}

/// How much of a pixel at `distance` from an edge (negative inside) is in.
fn cover(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn smooth(edge0: f32, edge1: f32, v: f32) -> f32 {
    let t = ((v - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * t)
}

/// Lays out (and, with a paint, draws) the panel; returns the glass's
/// height. Lengths are the design's, times `s`.
struct Layout<'a> {
    paint: Option<&'a mut Paint>,
    s: f32,
    /// The text sizes' factor: the simple layout's are larger.
    k: f32,
    left: f32,
    top: f32,
    width: f32,
    pad: f32,
    y: f32,
}

impl Layout<'_> {
    fn u(&self, v: f32) -> f32 {
        v * self.s
    }

    fn style(&self, size: f32, weight: Weight, track: f32, colour: [f32; 3]) -> Style {
        Style { size: self.u(size * self.k), weight, track: self.u(track * self.k), colour }
    }

    fn label(&self) -> Style {
        self.style(14.5, Weight::Medium, 0.9, LABEL)
    }

    fn value(&self, colour: [f32; 3]) -> Style {
        self.style(16.5, Weight::Regular, 0.0, colour)
    }

    /// Draws `text` with its baseline at `baseline` from `x`; its width.
    fn text(&mut self, x: f32, baseline: f32, text: &str, style: Style) -> f32 {
        let font = font(style.weight);
        let mut pen = x;
        let mut previous = None;
        let count = text.chars().count();
        for (i, c) in text.chars().enumerate() {
            if let Some(p) = previous {
                pen += font.horizontal_kern(p, c, style.size).unwrap_or(0.0);
            }
            let g = glyph(style.weight, c, style.size);
            let (m, coverage) = (&g.0, &g.1);
            if let Some(paint) = self.paint.as_deref_mut()
                && m.width > 0
            {
                let gx = (pen + m.xmin as f32).round() as i64;
                let gy = (baseline.round() as i64) - (m.height as i64 + i64::from(m.ymin));
                for row in 0..m.height {
                    for col in 0..m.width {
                        let a = f32::from(coverage[row * m.width + col]) / 255.0;
                        let (x, y) = (gx + col as i64, gy + row as i64);
                        if a > 0.0 && x >= 0 && y >= 0 {
                            paint.over(x as usize, y as usize, style.colour, a);
                        }
                    }
                }
            }
            pen += m.advance_width;
            if i + 1 < count {
                pen += style.track;
            }
            previous = Some(c);
        }
        pen - x
    }

    fn measure(&mut self, text: &str, style: Style) -> f32 {
        let paint = self.paint.take();
        let width = self.text(0.0, 0.0, text, style);
        self.paint = paint;
        width
    }

    /// Runs right-aligned to `right` at `baseline`, with `gap` between them.
    fn runs_right(&mut self, right: f32, baseline: f32, runs: &[Run], gap: f32) -> f32 {
        let widths: Vec<f32> = runs.iter().map(|r| self.measure(&r.text, r.style)).collect();
        let total = widths.iter().sum::<f32>() + gap * runs.len().saturating_sub(1) as f32;
        let mut x = right - total;
        for (r, w) in runs.iter().zip(&widths) {
            self.text(x, baseline, &r.text, r.style);
            x += w + gap;
        }
        right - total
    }

    fn right(&self) -> f32 {
        self.left + self.width - self.pad
    }

    fn inner(&self) -> f32 {
        self.left + self.pad
    }

    /// A label at the left and runs at the right, in a row of its own.
    fn row(&mut self, label: &str, runs: &[Run]) {
        let height = self.u(32.0 * self.k);
        let baseline = self.y + self.u(21.0 * self.k);
        let style = self.label();
        let x = self.inner();
        self.text(x, baseline, &label.to_uppercase(), style);
        let right = self.right();
        self.runs_right(right, baseline, runs, self.u(5.0 * self.k));
        self.y += height;
    }

    fn divider(&mut self) {
        self.y += self.u(13.0 * self.k);
        let (x0, x1, y) = (self.inner(), self.right(), self.y);
        let one = self.u(1.0).max(1.0);
        if let Some(paint) = self.paint.as_deref_mut() {
            paint.area([x0, y, x1, y + one], |_, _| Some(([1.0; 3], 0.085)));
        }
        self.y += one + self.u(10.0 * self.k);
    }

    /// "<value> · <value>", the dot dim.
    fn pair(&self, a: String, b: String, colour: [f32; 3]) -> Vec<Run> {
        vec![run(a, self.value(colour)), run("·", self.value(DIM)), run(b, self.value(colour))]
    }

    fn rate_and_time(&self, ms: f32, colour: [f32; 3]) -> Vec<Run> {
        let time = if ms < 99.95 { format!("{ms:.1} ms") } else { format!("{ms:.0} ms") };
        self.pair(format!("{:.0} fps", 1000.0 / ms.max(0.001)), time, colour)
    }

    fn header(&mut self, hud: &Hud) {
        let baseline = self.y + self.u(47.0 * self.k);
        let x = self.inner();
        let (dot_x, dot_y, dot_r) = (x + self.u(6.0 * self.k), baseline - self.u(20.0 * self.k), self.u(5.5 * self.k));
        if let Some(paint) = self.paint.as_deref_mut() {
            let reach = dot_r * 3.0;
            paint.area([dot_x - reach, dot_y - reach, dot_x + reach, dot_y + reach], |px, py| {
                let d = ((px - dot_x).powi(2) + (py - dot_y).powi(2)).sqrt();
                let halo = 0.28 * (1.0 - smooth(dot_r, reach, d));
                let disc = cover(d - dot_r);
                Some((ACCENT, disc + halo * (1.0 - disc)))
            });
        }
        let number = self.style(58.0, Weight::Bold, -1.2, WHITE);
        let unit = self.style(21.0, Weight::Regular, 0.4, DIM);
        let mut pen = x + self.u(22.0 * self.k);
        match hud.rate {
            Some((rate, _)) => pen += self.text(pen, baseline, &format!("{rate:.0}"), number),
            None => pen += self.text(pen, baseline, "–", number),
        }
        pen += self.u(8.0 * self.k);
        pen += self.text(pen, baseline, "FPS", unit);
        if let Some(shown) = hud.shown {
            pen += self.u(8.0 * self.k);
            pen += self.text(pen, baseline, &format!("({shown:.0})"), self.style(21.0, Weight::Regular, 0.0, LAVENDER));
        }
        let ms = self.style(33.0, Weight::SemiBold, -0.4, LAVENDER);
        let unit_ms = self.style(19.0, Weight::Regular, 0.0, DIM);
        let right = self.right();
        let time = hud.rate.map_or("–".to_owned(), |(_, ms)| format!("{ms:.1}"));
        let left = self.runs_right(right, baseline, &[run(time, ms), run("ms", unit_ms)], self.u(6.0 * self.k));
        if !hud.full {
            let (x0, x1) = (pen + self.u(34.0 * self.k), left - self.u(30.0 * self.k));
            if x1 - x0 > self.u(60.0) {
                self.spark(&hud.times, [x0, baseline - self.u(30.0 * self.k), x1, baseline + self.u(2.0 * self.k)]);
            }
        }
        self.y += self.u(62.0 * self.k);
    }

    /// A line of the last frames' times across `band`, the space under it
    /// filled with a fading tint.
    fn spark(&mut self, times: &[f32], [x0, y0, x1, y1]: [f32; 4]) {
        let s = self.s;
        let Some(paint) = self.paint.as_deref_mut() else { return };
        let width = x1 - x0;
        let count = ((width / (3.0 * s)).max(2.0) as usize).min(times.len());
        if count < 2 {
            return;
        }
        let shown = &times[times.len() - count..];
        let mut sorted = shown.to_vec();
        sorted.sort_by(f32::total_cmp);
        let median = sorted[sorted.len() / 2];
        let spread = (sorted[sorted.len() - 1] - sorted[0]).max(median * 0.25).max(2.0);
        let (line_top, line_bottom) = (y0 + 4.0 * s, y1 - 12.0 * s);
        let at = |x: f32| {
            let t = ((x - x0) / width * (count - 1) as f32).clamp(0.0, (count - 1) as f32);
            let i = (t.floor() as usize).min(count - 2);
            let f = t - i as f32;
            let ms = shown[i] + (shown[i + 1] - shown[i]) * f;
            let mid = (line_top + line_bottom) / 2.0;
            (mid - (ms - median) / spread * (line_bottom - line_top)).clamp(line_top, line_bottom)
        };
        let thick = (1.1 * s).max(0.8);
        paint.area([x0, y0, x1, y1], |px, py| {
            let line = at(px);
            let edge = smooth(0.0, 6.0 * s, (px - x0).min(x1 - px));
            let stroke = (thick + 0.5 - (py - line).abs()).clamp(0.0, 1.0);
            let fill = if py > line { 0.42 * (1.0 - smooth(line, y1, py)) } else { 0.0 };
            let alpha = edge * (stroke + fill * (1.0 - stroke));
            (alpha > 0.0).then_some((ACCENT, alpha))
        });
    }

    /// The frames' times as bars in an inset box, the newest at the right.
    fn graph(&mut self, hud: &Hud) {
        let s = self.s;
        self.y += self.u(4.0);
        let height = self.u(96.0);
        let rect = [self.inner(), self.y, self.right(), self.y + height];
        if let Some(paint) = self.paint.as_deref_mut() {
            let radius = 9.0 * s;
            paint.area(rect, |px, py| {
                let d = rounded(rect, radius, px, py);
                let inside = cover(d) * 0.035;
                let line = (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0) * 0.09;
                Some(([1.0; 3], inside + line))
            });
            let inset = 8.0 * s;
            let [x0, y0, x1, y1] = [rect[0] + inset, rect[1] + inset, rect[2] - inset, rect[3] - inset];
            let (bar, gap) = (4.0 * s, 2.5 * s);
            let count = (((x1 - x0) + gap) / (bar + gap)).floor().max(0.0) as usize;
            let shown = &hud.times[hud.times.len().saturating_sub(count)..];
            let longest = shown.iter().copied().fold(0.0f32, f32::max);
            let top = (longest * 1.12).max(1000.0 / 30.0);
            let mut x = x1 - shown.len() as f32 * (bar + gap) + gap;
            for (i, &ms) in shown.iter().enumerate() {
                let tall = ((ms / top) * (y1 - y0)).clamp(1.0 * s, y1 - y0);
                let newest = i + 1 == shown.len();
                let hitch = ms > hud.hitch_ms;
                let b = [x, y1 - tall, x + bar, y1];
                paint.area(b, |px, py| {
                    let d = rounded(b, (bar / 2.0).min(1.5 * s), px, py);
                    let t = ((py - b[1]) / (y1 - y0)).clamp(0.0, 1.0);
                    let colour = if hitch {
                        WARN
                    } else if newest {
                        BAR_NEW
                    } else {
                        mix(BAR_TOP, BAR_FOOT, t)
                    };
                    Some((colour, cover(d) * 0.95))
                });
                x += bar + gap;
            }
        }
        self.y += height + self.u(10.0);
    }

    /// The card's memory: its pools stacked on a rounded meter with a mark
    /// at the budget, then a row for each, its colour a dot.
    fn memory(&mut self, card: &Card) {
        let s = self.s;
        self.y += self.u(6.0);
        let height = self.u(11.0);
        let meter = [self.inner(), self.y, self.right(), self.y + height];
        if let Some(paint) = self.paint.as_deref_mut() {
            let radius = height / 2.0;
            let width = meter[2] - meter[0];
            let mut edges = Vec::with_capacity(card.meter.len());
            let mut at = 0u64;
            for &(bytes, colour) in &card.meter {
                let a = meter[0] + width * (at as f32 / card.scale as f32);
                at = (at + bytes).min(card.scale);
                let b = meter[0] + width * (at as f32 / card.scale as f32);
                edges.push((a, b, from_bytes(colour)));
            }
            let gap = 1.2 * s;
            paint.area(meter, |px, py| {
                let inside = cover(rounded(meter, radius, px, py));
                if inside <= 0.0 {
                    return None;
                }
                for &(a, b, colour) in &edges {
                    if b - a > 0.0 && px >= a && px < b {
                        let edge = ((px - a).min(b - px) - gap / 2.0 + 0.5).clamp(0.0, 1.0);
                        let track = [1.0; 3];
                        return Some((mix(track, colour, edge), inside * (0.06 + 0.94 * edge)));
                    }
                }
                Some(([1.0; 3], inside * 0.06))
            });
            let mark = meter[0] + width * (card.budget.min(card.scale) as f32 / card.scale as f32);
            let mark = mark.min(meter[2] - s);
            let line = [mark - 0.9 * s, meter[1] - 5.0 * s, mark + 0.9 * s, meter[3] + 5.0 * s];
            paint.area(line, |px, py| Some((WHITE, cover(rounded(line, 0.9 * s, px, py)))));
        }
        self.y += height + self.u(10.0);
        for &(name, bytes, colour) in &card.legend {
            let baseline = self.y + self.u(19.0);
            let (cx, cy, r) = (self.inner() + self.u(5.0), baseline - self.u(5.0), self.u(4.5));
            if let Some(paint) = self.paint.as_deref_mut() {
                let colour = from_bytes(colour);
                paint.area([cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0], |px, py| {
                    let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r;
                    Some((colour, cover(d)))
                });
            }
            let x = self.inner() + self.u(19.0);
            let style = self.style(15.5, Weight::Regular, 0.0, LEGEND);
            self.text(x, baseline, name, style);
            let right = self.right();
            let value = self.style(15.5, Weight::Regular, 0.0, WHITE);
            self.runs_right(right, baseline, &[run(size(bytes), value)], 0.0);
            self.y += self.u(26.5);
        }
    }

    /// The limiter's row, and under it what helps, dim.
    fn limiter(&mut self, limiter: &Limiter) {
        let colour = match limiter.tone {
            super::Tone::Rgb(c) => from_bytes(c),
            super::Tone::Fixed | super::Tone::Later => WARN,
            super::Tone::Dim => DIM,
            _ => WHITE,
        };
        let runs = vec![run(limiter.figure.clone(), self.value(colour))];
        self.row("Limiter", &runs);
        if let Some(tip) = limiter.tip {
            let runs = vec![run(tip, self.value(DIM))];
            self.row("", &runs);
        }
    }

    fn body(&mut self, hud: &Hud) {
        self.y += self.u(10.0 * self.k);
        self.header(hud);
        self.divider();
        let lows = |l: &Self| match hud.lows {
            Some([one, _, _]) => l.rate_and_time(one, LAVENDER),
            None => vec![run("–", l.value(DIM))],
        };
        let render = |l: &Self| match hud.render {
            Some([rw, rh, ow, oh]) => vec![
                run(format!("{rw}×{rh}"), l.value(SOURCE)),
                run("→", l.value(DIM)),
                run(format!("{ow}×{oh}"), l.value(WHITE)),
            ],
            None => vec![run("–", l.value(DIM))],
        };
        if !hud.full {
            let runs = lows(self);
            self.row("1% low", &runs);
            if hud.render.is_some() {
                let runs = render(self);
                self.row("Render", &runs);
            }
            if let Some(limiter) = &hud.limiter {
                self.limiter(limiter);
            }
            self.y += self.u(12.0 * self.k);
            return;
        }
        if hud.render.is_some() {
            let runs = render(self);
            self.row("Render", &runs);
        }
        self.graph(hud);
        match hud.lows {
            Some([one, tenth, longest]) => {
                for (label, ms, colour) in [("1% low", one, WHITE), ("0.1% low", tenth, WHITE), ("Longest", longest, WHITE)] {
                    let runs = self.rate_and_time(ms, colour);
                    self.row(label, &runs);
                }
            }
            None => {
                for label in ["1% low", "0.1% low", "Longest"] {
                    let runs = vec![run("–", self.value(DIM))];
                    self.row(label, &runs);
                }
            }
        }
        if let Some(limiter) = &hud.limiter {
            self.limiter(limiter);
        }
        self.divider();
        if let Some([busy, copied]) = hud.gpu {
            let runs = self.pair(format!("{busy:.0}%"), format!("{copied:.0} MB/frame"), WHITE);
            self.row("GPU", &runs);
        }
        if let Some((own, pc, busiest)) = hud.cpu {
            let colour = if pc >= 90.0 { WARN } else { WHITE };
            let runs = self.pair(format!("{own:.0}%"), format!("PC {pc:.0}%"), colour);
            self.row("CPU", &runs);
            let runs = match busiest {
                Some(b) => vec![run(format!("{b:.0}%"), self.value(if b >= 90.0 { WARN } else { WHITE }))],
                None => vec![run("–", self.value(DIM))],
            };
            self.row("Busiest thread", &runs);
        }
        let runs = vec![run(format!("{:.1} GB", gb(hud.ram)), self.value(WHITE))];
        self.row("RAM", &runs);
        if let Some(card) = &hud.card {
            self.divider();
            let colour = if card.used > card.budget { WARN } else { WHITE };
            let runs = match card.target {
                Some(target) => vec![
                    run(format!("{:.1} / {:.1} GB", gb(card.used), gb(target)), self.value(colour)),
                    run("target", self.style(14.0, Weight::Regular, 0.0, DIM)),
                ],
                None => vec![run(format!("{:.1} GB", gb(card.used)), self.value(colour))],
            };
            self.row("VRAM", &runs);
            let runs = vec![run(format!("{:.1} GB", gb(card.budget)), self.value(WHITE))];
            self.row("DXGI budget", &runs);
            self.memory(card);
            self.divider();
            let (used, budget) = card.shared;
            let colour = if used > budget { WARN } else { WHITE };
            let runs = vec![run(format!("{:.1} / {:.1} GB", gb(used), gb(budget)), self.value(colour))];
            self.row("Shared", &runs);
        } else {
            self.divider();
        }
        for (label, value, warns) in &hud.extra {
            let runs = vec![run(value.clone(), self.value(if *warns { WARN } else { WHITE }))];
            self.row(label, &runs);
        }
        let runs = vec![run(format!("{}", hud.pipelines), self.value(WHITE))];
        self.row("Pipelines", &runs);
        if let Some((now, queued)) = hud.compiling {
            let runs = vec![run(format!("{now} now, {queued} queued"), self.value(WARN))];
            self.row("Compiling", &runs);
        }
        self.y += self.u(10.0);
    }
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

/// A size as the legend gives it: GB with a decimal from 1 GB on, else MB.
pub(crate) fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
}

/// The design's glass width for each layout.
fn glass_width(hud: &Hud) -> f32 {
    if hud.full { 420.0 } else { 560.0 }
}

/// The glass's corners' radius and the space around it for its shadow, in
/// the design's lengths.
const RADIUS: f32 = 20.0;
const SHADOW: f32 = 34.0;

fn layout<'a>(hud: &Hud, s: f32, inset: f32, paint: Option<&'a mut Paint>) -> Layout<'a> {
    Layout {
        paint,
        s,
        k: if hud.full { 1.0 } else { 1.12 },
        left: inset,
        top: inset,
        width: (glass_width(hud) * s).round(),
        pad: (26.0 * s * if hud.full { 1.0 } else { 1.12 }).round(),
        y: inset,
    }
}

/// The picture's size for `hud` at scale `s`, the glass `inset` pixels
/// from its top and left edges.
pub(super) fn size_of(hud: &Hud, s: f32, inset: u32) -> (u32, u32) {
    let mut l = layout(hud, s, inset as f32, None);
    l.body(hud);
    let shadow = (SHADOW * s).ceil();
    ((l.left + l.width + shadow).ceil() as u32, (l.y + shadow).ceil() as u32)
}

/// Draws `hud` at scale `s`, the glass `inset` pixels from the picture's top
/// and left edges.
pub(super) fn draw(hud: &Hud, s: f32, inset: u32) -> Drawn {
    let (width, height) = size_of(hud, s, inset);
    let mut paint = Paint { width: width as usize, height: height as usize, px: vec![[0.0; 4]; (width * height) as usize] };
    let glass = {
        let l = layout(hud, s, inset as f32, None);
        let mut sized = layout(hud, s, inset as f32, None);
        sized.body(hud);
        [l.left, l.top, l.left + l.width, sized.y]
    };
    let radius = RADIUS * s;
    // The shadow, outside the glass only; the tint, its light from above
    // and its edge.
    let lit = [glass[0], glass[1] + 10.0 * s, glass[2], glass[3] + 10.0 * s];
    paint.area([0.0, 0.0, width as f32, height as f32], |x, y| {
        let d = rounded(glass, radius, x, y);
        let inside = cover(d);
        let shadow = 0.5 * (1.0 - smooth(-6.0 * s, 30.0 * s, rounded(lit, radius, x, y))) * (1.0 - inside);
        if inside <= 0.0 {
            return (shadow > 0.0).then_some(([0.0; 3], shadow));
        }
        let from_top = (y - glass[1]) / (120.0 * s);
        let light = 0.045 * (1.0 - from_top).clamp(0.0, 1.0);
        // Dark enough that the dim labels read over a bright sky or sand.
        let tint = 0.74;
        let colour = mix(TINT, [1.0; 3], light / (tint + light));
        Some((colour, inside * (tint + light) + shadow * (1.0 - inside)))
    });
    paint.area([0.0, 0.0, width as f32, height as f32], |x, y| {
        let d = rounded(glass, radius, x, y);
        let edge = (1.0 - (d + 0.5).abs()).clamp(0.0, 1.0);
        let upper = 1.0 - smooth(glass[1], glass[1] + 80.0 * s, y);
        (edge > 0.0).then_some(([1.0; 3], edge * (0.09 + 0.07 * upper)))
    });
    // The light along the top edge: brightest in the middle, glowing out.
    let span = glass[2] - glass[0];
    paint.area([glass[0], glass[1] - 24.0 * s, glass[2], glass[1] + 28.0 * s], |x, y| {
        let t = ((x - glass[0]) / span).clamp(0.0, 1.0);
        let profile = (1.0 - (2.0 * t - 1.0).powi(2)).max(0.0).powf(1.1);
        let d = rounded(glass, radius, x, y);
        let line = (1.6 * s.max(0.8) - (d + 0.6).abs()).clamp(0.0, 1.0);
        let above = y < glass[1];
        let glow = if above {
            0.6 * (-(glass[1] - y) / (6.0 * s)).exp() * (1.0 - cover(d))
        } else {
            0.2 * (-(y - glass[1]) / (9.0 * s)).exp() * cover(d)
        };
        let alpha = profile * (line + glow * (1.0 - line));
        (alpha > 0.0).then_some((GLOW, alpha))
    });
    let mut l = layout(hud, s, inset as f32, Some(&mut paint));
    l.body(hud);
    let pixels = paint
        .px
        .iter()
        .map(|p| {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            byte(p[0]) | byte(p[1]) << 8 | byte(p[2]) << 16 | byte(p[3]) << 24
        })
        .collect();
    Drawn { width, height, pixels, glass, radius, blur: 22.0 * s }
}

pub(super) use gpu::{Ready, record, upload};

/// Laying the drawn panel over the back buffer (D3D12).
mod gpu {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::Drawn;
    use crate::host::transition;

    const SHADER: &str = r#"
ByteAddressBuffer panel : register(t0);
Texture2D<float4> under : register(t1);
SamplerState soft : register(s0);
cbuffer Glass : register(b0) {
    float4 glass;
    float2 size;
    float radius;
    float blur;
    uint flags;
    float paper_white_nits;
    uint stride;
    uint unused;
};
float4 corner(uint i : SV_VertexID) : SV_Position {
    float2 uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}
float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}
float3 srgb_to_linear(float3 c) {
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}
float4 texel(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy;
    int2 ip = int2(p);
    float4 back = under.Load(int3(ip, 0));
    float2 c = (glass.xy + glass.zw) * 0.5;
    float2 h = (glass.zw - glass.xy) * 0.5 - radius;
    float2 q = abs(p - c) - h;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    float inside = saturate(0.5 - d);
    float3 base = back.rgb;
    [branch] if (inside > 0.0) {
        float3 sum = 0.0;
        float weights = 0.0;
        [loop] for (uint k = 0; k < 56; k++) {
            float r = blur * sqrt((float(k) + 0.5) / 56.0);
            float a = float(k) * 2.39996323;
            float w = exp(-2.5 * r * r / (blur * blur));
            sum += under.SampleLevel(soft, (p + r * float2(cos(a), sin(a))) / size, 0).rgb * w;
            weights += w;
        }
        base = lerp(back.rgb, sum / weights, inside);
    }
    uint u = panel.Load(4 * (uint(ip.y) * stride + uint(ip.x)));
    float4 col = float4(u & 0xff, (u >> 8) & 0xff, (u >> 16) & 0xff, u >> 24) / 255.0;
    // flags 1: an HDR10 PQ back buffer; 2: a linear float one.
    if (flags != 0u && col.a > 0.0) {
        float3 straight = saturate(col.rgb / col.a);
        if (flags == 1u) {
            float3 lin709 = pow(straight, 2.2);
            float3 lin2020 = float3(
                0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
                0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
                0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
            );
            col.rgb = linear_to_pq(lin2020 * paper_white_nits) * col.a;
        } else {
            col.rgb = srgb_to_linear(straight) * col.a;
        }
    }
    return float4(col.rgb + (1.0 - col.a) * base, back.a);
}
"#;

    /// The panel in an upload buffer, ready to be laid over back buffers.
    #[derive(Clone)]
    pub(in crate::overlay) struct Ready {
        buffer: ID3D12Resource,
        width: u32,
        height: u32,
        glass: [f32; 4],
        radius: f32,
        blur: f32,
    }

    impl Ready {
        /// The picture's width and height, laid from the back buffer's top
        /// left corner.
        pub(in crate::overlay) fn size(&self) -> [u32; 2] {
            [self.width, self.height]
        }
    }

    pub(in crate::overlay) fn upload(host: &crate::host::Host, drawn: &Drawn) -> Option<Ready> {
        let bytes = u64::from(drawn.width) * u64::from(drawn.height) * 4;
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes.max(4))?;
        // SAFETY: the new mapped buffer holds `bytes` bytes, the pixels' count times four.
        unsafe { std::ptr::copy_nonoverlapping(drawn.pixels.as_ptr().cast::<u8>(), data, bytes as usize) };
        Some(Ready {
            buffer,
            width: drawn.width,
            height: drawn.height,
            glass: drawn.glass,
            radius: drawn.radius,
            blur: drawn.blur,
        })
    }

    /// Pairs of views (the panel's buffer, the copy under it) in a heap of
    /// ours used as a ring: a pair lasts until its list has run.
    const VIEWS: u32 = 64;
    /// Copies of what is under the panel, used in turn, so that a list
    /// still running on another queue keeps its own.
    const SCRATCH: usize = 4;

    struct Scratch {
        texture: ID3D12Resource,
        size: (u32, u32),
        format: DXGI_FORMAT,
    }

    struct Pass {
        views: ID3D12DescriptorHeap,
        cpu: usize,
        gpu: u64,
        step: u32,
        next: AtomicU32,
        root: ID3D12RootSignature,
        made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
        scratch: Mutex<[Option<Scratch>; SCRATCH]>,
        turn: AtomicU32,
    }

    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Pass {}
    // SAFETY: as above.
    unsafe impl Sync for Pass {}

    fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| match Pass::new(device) {
            Ok(pass) => Some(pass),
            Err(e) => {
                tracing::warn!(error = %e, "performance panel: nothing to draw its glass with, it is not shown");
                None
            }
        })
        .as_ref()
    }

    impl Pass {
        fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let range = D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 2,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
            };
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 12 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
            ];
            let sampler = D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                MaxLOD: f32::MAX,
                ShaderRegister: 0,
                RegisterSpace: 0,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                ..Default::default()
            };
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            };
            // SAFETY: the description points at the live parameters, range and
            // sampler; the blob's bytes are used before it is dropped.
            unsafe {
                let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
                let blob = blob.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
                let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
                let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS * 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
                Ok(Pass {
                    cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                    gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                    step: device.GetDescriptorHandleIncrementSize(kind),
                    views,
                    next: AtomicU32::new(0),
                    root,
                    made: Mutex::default(),
                    scratch: Mutex::new([const { None }; SCRATCH]),
                    turn: AtomicU32::new(0),
                })
            }
        }

        fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
            let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, pipeline)) = made.iter().find(|m| m.0 == format.0) {
                return pipeline.clone();
            }
            let pipeline = self
                .make(device, format)
                .inspect_err(|e| tracing::warn!(error = %e, format = format.0, "performance panel: no pipeline for its glass, it is not shown"))
                .ok();
            made.push((format.0, pipeline.clone()));
            pipeline
        }

        fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> windows::core::Result<ID3D12PipelineState> {
            use windows::core::s;
            let vs = crate::host::compile(SHADER, s!("corner"), s!("vs_5_1"))?;
            let ps = crate::host::compile(SHADER, s!("texel"), s!("ps_5_1"))?;
            let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
            let mut blending = D3D12_BLEND_DESC::default();
            blending.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = format;
            // SAFETY: the description points at live data through the call.
            unsafe {
                let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&self.root),
                    VS: code(&vs[..]),
                    PS: code(&ps[..]),
                    BlendState: blending,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC {
                        FillMode: D3D12_FILL_MODE_SOLID,
                        CullMode: D3D12_CULL_MODE_NONE,
                        DepthClipEnable: true.into(),
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: targets,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                };
                device.CreateGraphicsPipelineState(&desc)
            }
        }

        /// The next copy in turn for `size` and `format`, made anew when it
        /// had another; the replaced one is pushed to `keep`.
        fn scratch(&self, device: &ID3D12Device, size: (u32, u32), format: DXGI_FORMAT, keep: &mut Vec<ID3D12Resource>) -> Option<ID3D12Resource> {
            let turn = self.turn.fetch_add(1, Ordering::Relaxed) as usize % SCRATCH;
            let mut all = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = &all[turn]
                && s.size == size
                && s.format == format
            {
                return Some(s.texture.clone());
            }
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size.0),
                Height: size.1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: plain creation of a texture, at rest as a copy's destination.
            let result = unsafe {
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made)
            };
            let texture = match result {
                Ok(()) => made?,
                Err(e) => {
                    tracing::warn!(error = %e, ?size, "performance panel: no texture for what is under its glass");
                    return None;
                }
            };
            crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &heap, &texture);
            if let Some(old) = all[turn].replace(Scratch { texture: texture.clone(), size, format }) {
                keep.push(old.texture);
            }
            Some(texture)
        }
    }

    /// Records into `list` the panel laid over the top left of `back` (`size`
    /// of `format`, in the copy-destination state, which it is left in).
    /// Returns what the list uses, for the caller to keep until it has run;
    /// empty if nothing was recorded.
    pub(in crate::overlay) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        size: [u32; 2],
        ready: &Ready,
    ) -> Vec<ID3D12Resource> {
        let mut keep = Vec::new();
        let (w, h) = (ready.width, ready.height);
        if w > size[0] || h > size[1] {
            return keep;
        }
        let flags: u32 = match format {
            DXGI_FORMAT_R16G16B16A16_FLOAT => 2,
            DXGI_FORMAT_R10G10B10A2_UNORM if crate::hdr::hdr_active() => 1,
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM => 0,
            _ => return keep,
        };
        let Some(pass) = pass(&host.device) else { return keep };
        let Some(pipeline) = pass.pipeline(&host.device, format) else { return keep };
        let Some(under) = pass.scratch(&host.device, (w, h), format, &mut keep) else { return keep };
        let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
        let at = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot * 2 + i) * pass.step) as usize };
        let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * 2 * pass.step) };
        let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: w * h, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
            },
        };
        let picture = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
            },
        };
        let constants: [u32; 12] = [
            ready.glass[0].to_bits(),
            ready.glass[1].to_bits(),
            ready.glass[2].to_bits(),
            ready.glass[3].to_bits(),
            (w as f32).to_bits(),
            (h as f32).to_bits(),
            ready.radius.to_bits(),
            ready.blur.max(1.0).to_bits(),
            flags,
            crate::hdr::paper_white().to_bits(),
            w,
            0,
        ];
        let target = host.rtv(0, Some(back), None);
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(&under) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let region = D3D12_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        // SAFETY: an open list; the back buffer in the copy-destination
        // state as the caller has it; our copy at rest as a copy's
        // destination; slots of our heap; live resources the caller keeps.
        unsafe {
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&region));
            list.ResourceBarrier(&[
                transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET),
                transition(&under, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE),
            ]);
            host.device.CreateShaderResourceView(&ready.buffer, Some(&raw), at(0));
            crate::shows::wrote(at(0), Some(&ready.buffer), "as the performance panel's pixels");
            host.device.CreateShaderResourceView(&under, Some(&picture), at(1));
            crate::shows::wrote(at(1), Some(&under), "as what is under the performance panel");
            list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
            list.SetGraphicsRootSignature(&pass.root);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRootDescriptorTable(0, table);
            list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }]);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[
                transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST),
                transition(&under, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
            ]);
        }
        keep.push(ready.buffer.clone());
        keep.push(under);
        keep
    }
}
