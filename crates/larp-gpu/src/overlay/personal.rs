//! The **PERSONAL** quick-select wheel tab overlay:
//! - In [`WheelMode::TabOnly`], draws only a matching `[ PERSONAL ]` tab pill
//!   right beside the game's `ITEMS` tab at the top of the quick-select wheel.
//! - In [`WheelMode::Active`], draws the full 3-tab header (`WEAPONS` | `ITEMS` |
//!   `PERSONAL`), a frosted translucent dark radial wheel masking the game's
//!   underlying `ITEMS` slots, 8 crisp clothing-piece cards with custom vector
//!   icons and status bars, a center readout, and bottom action prompts.
//!
//! Rasterized on CPU into premultiplied RGBA8 only when the snapshot or output
//! size changes, uploaded once, and GPU-composited over the swap-chain back
//! buffer (SDR, HDR10 PQ, or linear FP16) with optional frosted backdrop blur.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

use fontdue::{Font, FontSettings, Metrics};

/// The 8 radial slots on the Personal clothing wheel, clockwise from 12 o'clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SlotKind {
    Outerwear = 0,
    Shirt = 1,
    Bra = 2,
    Accessories = 3,
    Shoes = 4,
    Underwear = 5,
    Pants = 6,
    All = 7,
}

impl SlotKind {
    pub const ALL: [Self; 8] = [
        Self::Outerwear,
        Self::Shirt,
        Self::Bra,
        Self::Accessories,
        Self::Shoes,
        Self::Underwear,
        Self::Pants,
        Self::All,
    ];

    pub const fn from_index(idx: u8) -> Option<Self> {
        match idx {
            0 => Some(Self::Outerwear),
            1 => Some(Self::Shirt),
            2 => Some(Self::Bra),
            3 => Some(Self::Accessories),
            4 => Some(Self::Shoes),
            5 => Some(Self::Underwear),
            6 => Some(Self::Pants),
            7 => Some(Self::All),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Outerwear => "OUTERWEAR",
            Self::Shirt => "SHIRT / TOP",
            Self::Bra => "BRA / TOP",
            Self::Accessories => "ACCESSORIES",
            Self::Shoes => "SHOES",
            Self::Underwear => "UNDERWEAR",
            Self::Pants => "PANTS",
            Self::All => "ALL CLOTHES",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Outerwear => "OUTERWEAR",
            Self::Shirt => "SHIRT",
            Self::Bra => "BRA",
            Self::Accessories => "ACCESSORIES",
            Self::Shoes => "SHOES",
            Self::Underwear => "UNDERWEAR",
            Self::Pants => "PANTS",
            Self::All => "ALL",
        }
    }
}

/// Live clothing status for one slot on the Personal wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotStatus {
    /// Currently worn on the character; activating removes it.
    Worn,
    /// Removed by Personal tab and saved; activating puts it back on.
    Removed,
    /// Neither worn nor saved in this slot.
    Empty,
}

/// Snapshot of a single radial slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSnapshot {
    pub kind: SlotKind,
    pub status: SlotStatus,
    pub count: u8,
    pub detail: String,
}

impl SlotSnapshot {
    pub fn empty(kind: SlotKind) -> Self {
        Self { kind, status: SlotStatus::Empty, count: 0, detail: String::new() }
    }
}

/// Which visual state the Personal overlay should render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelMode {
    Hidden,
    /// Game's own WEAPONS or ITEMS tab is active; only show the `[ PERSONAL ]` pill.
    TabOnly,
    /// Personal tab is active; show full radial clothing wheel and 3-tab header.
    Active,
}

/// Complete immutable snapshot pushed from `larp-hle` to `larp-gpu`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalWheelSnapshot {
    pub mode: WheelMode,
    pub selected: Option<u8>,
    pub mnk: bool,
    pub busy: bool,
    pub notice: String,
    pub slots: [SlotSnapshot; 8],
}

impl Default for PersonalWheelSnapshot {
    fn default() -> Self {
        Self {
            mode: WheelMode::Hidden,
            selected: None,
            mnk: false,
            busy: false,
            notice: String::new(),
            slots: SlotKind::ALL.map(SlotSnapshot::empty),
        }
    }
}

static STATE: LazyLock<Mutex<(u64, PersonalWheelSnapshot)>> =
    LazyLock::new(|| Mutex::new((0, PersonalWheelSnapshot::default())));
static GEN: AtomicU64 = AtomicU64::new(0);

/// Publishes a new snapshot for the Personal overlay. Returns whether the
/// overlay should be visible (`mode != Hidden`).
pub fn publish(snapshot: PersonalWheelSnapshot) -> bool {
    let visible = snapshot.mode != WheelMode::Hidden;
    let changed = {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.1 != snapshot {
            let next = GEN.fetch_add(1, Ordering::Relaxed) + 1;
            guard.0 = next;
            guard.1 = snapshot;
            true
        } else {
            false
        }
    };
    if !visible {
        worker::clear();
    } else if changed {
        worker::wake();
    }
    visible
}

fn current_snapshot() -> (u64, PersonalWheelSnapshot) {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Drawn premultiplied RGBA8 bitmap ready for GPU upload, positioned at
/// `(dst_x, dst_y)` on the swap-chain back buffer.
pub(super) struct Drawn {
    pub(super) dst_x: u32,
    pub(super) dst_y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixels: Vec<u32>,
}

/// Off-thread CPU rasterizer so `Host::present` never stalls on software
/// drawing or font rasterization when entering/navigating the Personal tab.
mod worker {
    use super::*;

    pub(super) struct Rasterized {
        pub(super) revision: u64,
        pub(super) mode: WheelMode,
        pub(super) out_w: u32,
        pub(super) out_h: u32,
        pub(super) drawn: Drawn,
    }

    #[derive(Default)]
    struct Shared {
        started: bool,
        want_size: (u32, u32),
        wake_seq: u64,
        ready: Option<Arc<Rasterized>>,
    }

    static SHARED: LazyLock<(Mutex<Shared>, Condvar)> =
        LazyLock::new(|| (Mutex::new(Shared::default()), Condvar::new()));

    fn ensure_started(guard: &mut Shared) {
        if guard.started {
            return;
        }
        guard.started = true;
        let _ = std::thread::Builder::new()
            .name("personal-overlay".into())
            .spawn(run);
    }

    pub(super) fn clear() {
        let (lock, _) = &*SHARED;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.ready = None;
    }

    pub(super) fn wake() {
        let (lock, cv) = &*SHARED;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if g.want_size.0 == 0 || g.want_size.1 == 0 {
            return;
        }
        ensure_started(&mut g);
        g.wake_seq = g.wake_seq.wrapping_add(1);
        cv.notify_one();
    }

    /// Returns the latest rasterized bitmap matching `(out_w, out_h)` without
    /// blocking `Host::present`. If the snapshot or output size changed, kicks
    /// the background worker and returns the previous matching bitmap (if any)
    /// for this frame.
    pub(super) fn latest(out_w: u32, out_h: u32) -> Option<Arc<Rasterized>> {
        let rev = GEN.load(Ordering::Acquire);
        let cur_mode = STATE.lock().unwrap_or_else(|e| e.into_inner()).1.mode;
        if cur_mode == WheelMode::Hidden {
            return None;
        }
        let (lock, cv) = &*SHARED;
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        let size_changed = g.want_size != (out_w, out_h);
        if size_changed {
            g.want_size = (out_w, out_h);
        }
        let up_to_date = g.ready.as_ref().is_some_and(|r| {
            r.revision == rev && r.mode == cur_mode && r.out_w == out_w && r.out_h == out_h
        });
        if !up_to_date {
            ensure_started(&mut g);
            g.wake_seq = g.wake_seq.wrapping_add(1);
            cv.notify_one();
        }
        g.ready
            .as_ref()
            .filter(|r| r.mode == cur_mode && r.out_w == out_w && r.out_h == out_h)
            .cloned()
    }

    fn run() {
        // Warm embedded Inter fonts once off the Present thread.
        let _ = &*FONTS;
        let (lock, cv) = &*SHARED;
        let mut seen_seq = 0u64;
        loop {
            let (out_w, out_h) = {
                let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                while g.wake_seq == seen_seq {
                    g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                }
                seen_seq = g.wake_seq;
                g.want_size
            };
            if out_w < 320 || out_h < 240 {
                continue;
            }
            let (revision, snap) = current_snapshot();
            if snap.mode == WheelMode::Hidden {
                continue;
            }
            if let Some(drawn) = draw(&snap, out_w, out_h) {
                let item = Arc::new(Rasterized { revision, mode: snap.mode, out_w, out_h, drawn });
                let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                // Drop stale rasterizations if the wheel closed or changed revision mid-draw.
                if GEN.load(Ordering::Acquire) == revision {
                    g.ready = Some(item);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Weight {
    SemiBold,
    Bold,
}

static FONTS: LazyLock<[Font; 2]> = LazyLock::new(|| {
    let load = |bytes: &'static [u8]| {
        Font::from_bytes(bytes, FontSettings::default()).expect("embedded Inter font parses")
    };
    [
        load(include_bytes!("fonts/Inter-SemiBold.ttf")),
        load(include_bytes!("fonts/Inter-Bold.ttf")),
    ]
});

type GlyphCache = HashMap<(Weight, char, u32), Arc<(Metrics, Vec<u8>)>>;
static GLYPHS: LazyLock<Mutex<GlyphCache>> = LazyLock::new(Mutex::default);

fn glyph(weight: Weight, c: char, px: f32) -> Arc<(Metrics, Vec<u8>)> {
    let key = (weight, c, (px * 4.0).round() as u32);
    let mut cache = GLYPHS.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(key)
        .or_insert_with(|| Arc::new(FONTS[weight as usize].rasterize(c, key.2 as f32 / 4.0)))
        .clone()
}

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

const WHITE: [f32; 3] = rgb(0xF6, 0xF5, 0xFA);
const DARK_INK: [f32; 3] = rgb(0x11, 0x10, 0x17);
const SOFT_TEXT: [f32; 3] = rgb(0xDF, 0xDD, 0xEA);
const MUTED_TEXT: [f32; 3] = rgb(0x94, 0x90, 0xA6);
const NATIVE_TAB_FILL: [f32; 3] = rgb(0x29, 0x29, 0x34);
const NATIVE_TAB_BORDER: [f32; 3] = rgb(0x16, 0x16, 0x20);
const NATIVE_TAB_WHITE: [f32; 3] = rgb(0xF9, 0xF9, 0xF9);
const CARD_BG: [f32; 3] = rgb(0x1D, 0x1C, 0x28);
const CARD_EMPTY_BG: [f32; 3] = rgb(0x16, 0x15, 0x20);
const CARD_SEL_BG: [f32; 3] = rgb(0x28, 0x26, 0x39);
const TEAL: [f32; 3] = rgb(0x60, 0xE2, 0xC4);
const CORAL: [f32; 3] = rgb(0xEC, 0x8F, 0x7A);
const PINK_RIM: [f32; 3] = rgb(0xF2, 0x8B, 0xB0);
const LAVENDER: [f32; 3] = rgb(0x9B, 0x79, 0xF2);
const EMPTY_PILL: [f32; 3] = rgb(0x2B, 0x29, 0x38);
const DISC_TINT: [f32; 3] = rgb(0x0E, 0x0D, 0x15);
const HUB_TINT: [f32; 3] = rgb(0x11, 0x10, 0x19);
const TRACK_DARK: [f32; 3] = rgb(0x2B, 0x29, 0x3A);
const BTN_A_GREEN: [f32; 3] = rgb(0x4C, 0xC4, 0x62);
const BTN_X_BLUE: [f32; 3] = rgb(0x3F, 0x92, 0xEA);
const BTN_Y_YELLOW: [f32; 3] = rgb(0xEC, 0xBF, 0x38);

#[inline]
fn lerp_col(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Self { w: w as usize, h: h as usize, px: vec![[0.0; 4]; w as usize * h as usize] }
    }

    #[inline]
    fn over(&mut self, x: i32, y: i32, col: [f32; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.001 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let dst = &mut self.px[y as usize * self.w + x as usize];
        let inv = 1.0 - a;
        dst[0] = col[0] * a + dst[0] * inv;
        dst[1] = col[1] * a + dst[1] * inv;
        dst[2] = col[2] * a + dst[2] * inv;
        dst[3] = a + dst[3] * inv;
    }

    fn fill_rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, col: [f32; 3], alpha: f32) {
        let ix0 = (x0.floor() as i32 - 1).max(0);
        let iy0 = (y0.floor() as i32 - 1).max(0);
        let ix1 = (x1.ceil() as i32 + 1).min(self.w as i32 - 1);
        let iy1 = (y1.ceil() as i32 + 1).min(self.h as i32 - 1);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hx = ((x1 - x0) * 0.5 - radius).max(0.0);
        let hy = ((y1 - y0) * 0.5 - radius).max(0.0);
        for y in iy0..=iy1 {
            let py = y as f32 + 0.5;
            let qy = (py - cy).abs() - hy;
            let qy_pos = qy.max(0.0);
            let qy2 = qy_pos * qy_pos;
            for x in ix0..=ix1 {
                let px = x as f32 + 0.5;
                let qx = (px - cx).abs() - hx;
                let d = if qx > 0.0 && qy > 0.0 {
                    (qx * qx + qy2).sqrt() - radius
                } else {
                    qx.max(qy) - radius
                };
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn stroke_rrect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        thickness: f32,
        col: [f32; 3],
        alpha: f32,
    ) {
        let pad = thickness.ceil() as i32 + 2;
        let ix0 = (x0.floor() as i32 - pad).max(0);
        let iy0 = (y0.floor() as i32 - pad).max(0);
        let ix1 = (x1.ceil() as i32 + pad).min(self.w as i32 - 1);
        let iy1 = (y1.ceil() as i32 + pad).min(self.h as i32 - 1);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hx = ((x1 - x0) * 0.5 - radius).max(0.0);
        let hy = ((y1 - y0) * 0.5 - radius).max(0.0);
        let half = thickness * 0.5;
        for y in iy0..=iy1 {
            let py = y as f32 + 0.5;
            let qy = (py - cy).abs() - hy;
            for x in ix0..=ix1 {
                let px = x as f32 + 0.5;
                let qx = (px - cx).abs() - hx;
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
                let cov = (half + 0.5 - d.abs()).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn stroke_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, thickness: f32, col: [f32; 3], alpha: f32) {
        let pad = thickness.ceil() as i32 + 2;
        let ix0 = ((cx - rx).floor() as i32 - pad).max(0);
        let iy0 = ((cy - ry).floor() as i32 - pad).max(0);
        let ix1 = ((cx + rx).ceil() as i32 + pad).min(self.w as i32 - 1);
        let iy1 = ((cy + ry).ceil() as i32 + pad).min(self.h as i32 - 1);
        let avg_r = (rx + ry) * 0.5;
        let half = thickness * 0.5;
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let band = (half + 1.5) / avg_r;
        let r_min2 = (1.0 - band).max(0.0).powi(2);
        let r_max2 = (1.0 + band).powi(2);
        for y in iy0..=iy1 {
            let ny = (y as f32 + 0.5 - cy) * inv_ry;
            let ny2 = ny * ny;
            for x in ix0..=ix1 {
                let nx = (x as f32 + 0.5 - cx) * inv_rx;
                let r2 = nx * nx + ny2;
                if r2 < r_min2 || r2 > r_max2 {
                    continue;
                }
                let dist = (r2.sqrt() - 1.0).abs() * avg_r;
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn fill_circle_disc_with_vice_rim(&mut self, cx: f32, cy: f32, r: f32) {
        let shadow_pad = (r * 0.045).max(14.0);
        let max_r = r + shadow_pad;
        let ix0 = ((cx - max_r).floor() as i32).max(0);
        let iy0 = ((cy - max_r).floor() as i32).max(0);
        let ix1 = ((cx + max_r).ceil() as i32).min(self.w as i32 - 1);
        let iy1 = ((cy + max_r).ceil() as i32).min(self.h as i32 - 1);
        let max_r2 = max_r * max_r;
        let inner_ring_r = r - 7.5;
        for y in iy0..=iy1 {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            if dy2 > max_r2 {
                continue;
            }
            for x in ix0..=ix1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy2;
                if d2 > max_r2 {
                    continue;
                }
                let dist = d2.sqrt();
                if dist <= r + 0.5 {
                    // Deep solid charcoal-violet interior (subtle radial vignette so center is richer).
                    let norm = (dist / r).clamp(0.0, 1.0);
                    let interior_col = lerp_col(HUB_TINT, DISC_TINT, norm);
                    let edge_cov = (r + 0.5 - dist).clamp(0.0, 1.0);
                    self.over(x, y, interior_col, 0.965 * edge_cov);
                    // Subtle inner hairline ring.
                    let in_ring = (1.1 - (dist - inner_ring_r).abs()).clamp(0.0, 1.0);
                    if in_ring > 0.0 {
                        self.over(x, y, WHITE, 0.12 * in_ring);
                    }
                } else {
                    // Soft dark outer shadow so the disc lifts off the blurred game background.
                    let t = ((max_r - dist) / shadow_pad).clamp(0.0, 1.0);
                    self.over(x, y, [0.02, 0.02, 0.04], 0.52 * t * t);
                }
                // Vice City Teal -> Coral Pink outer rim stroke + subtle halo.
                let rim_dist = (dist - r).abs();
                if rim_dist < 10.0 {
                    // Horizontal + diagonal sweep: teal on left/top-left, coral-pink on right/bottom-right.
                    let grad_t = (dx / r.max(1.0) * 0.42 + dy / r.max(1.0) * 0.18 + 0.5).clamp(0.0, 1.0);
                    let rim_col = lerp_col(TEAL, PINK_RIM, grad_t);
                    let core = (1.9 - rim_dist).clamp(0.0, 1.0);
                    let glow = ((10.0 - rim_dist) / 10.0).clamp(0.0, 1.0).powi(2) * 0.22;
                    let a = (core * 0.85 + glow).clamp(0.0, 1.0);
                    if a > 0.002 {
                        self.over(x, y, rim_col, a);
                    }
                }
            }
        }
    }

    fn fill_radial_wedge(
        &mut self,
        cx: f32,
        cy: f32,
        r_inner: f32,
        r_outer: f32,
        center_angle: f32,
        half_span: f32,
        col: [f32; 3],
        peak_alpha: f32,
    ) {
        let ix0 = ((cx - r_outer).floor() as i32).max(0);
        let iy0 = ((cy - r_outer).floor() as i32).max(0);
        let ix1 = ((cx + r_outer).ceil() as i32).min(self.w as i32 - 1);
        let iy1 = ((cy + r_outer).ceil() as i32).min(self.h as i32 - 1);
        let r_in2 = (r_inner - 1.0).max(0.0).powi(2);
        let r_out2 = (r_outer + 1.0).powi(2);
        let span_r = (r_outer - r_inner).max(1.0);
        for y in iy0..=iy1 {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            for x in ix0..=ix1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy2;
                if d2 < r_in2 || d2 > r_out2 {
                    continue;
                }
                // Clockwise angle from 12 o'clock (+X = right, -Y = up).
                let ang = dx.atan2(-dy);
                let mut diff = (ang - center_angle).rem_euclid(std::f32::consts::TAU);
                if diff > std::f32::consts::PI {
                    diff = std::f32::consts::TAU - diff;
                }
                if diff > half_span + 0.02 {
                    continue;
                }
                let dist = d2.sqrt();
                let ang_cov = ((half_span - diff) * dist).clamp(0.0, 1.0);
                let rad_cov = (dist - r_inner).clamp(0.0, 1.0) * (r_outer - dist).clamp(0.0, 1.0);
                let radial_fade = 0.25 + 0.75 * ((dist - r_inner) / span_r).clamp(0.0, 1.0);
                let a = peak_alpha * radial_fade * ang_cov * rad_cov;
                if a > 0.002 {
                    self.over(x, y, col, a);
                }
            }
        }
    }

    fn stroke_arc_segment(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        thickness: f32,
        center_angle: f32,
        half_span: f32,
        col: [f32; 3],
        alpha: f32,
    ) {
        let half_t = thickness * 0.5;
        let r_min = (r - half_t - 1.5).max(0.0);
        let r_max = r + half_t + 1.5;
        let ix0 = ((cx - r_max).floor() as i32).max(0);
        let iy0 = ((cy - r_max).floor() as i32).max(0);
        let ix1 = ((cx + r_max).ceil() as i32).min(self.w as i32 - 1);
        let iy1 = ((cy + r_max).ceil() as i32).min(self.h as i32 - 1);
        let r_min2 = r_min * r_min;
        let r_max2 = r_max * r_max;
        for y in iy0..=iy1 {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            for x in ix0..=ix1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy2;
                if d2 < r_min2 || d2 > r_max2 {
                    continue;
                }
                let ang = dx.atan2(-dy);
                let mut diff = (ang - center_angle).rem_euclid(std::f32::consts::TAU);
                if diff > std::f32::consts::PI {
                    diff = std::f32::consts::TAU - diff;
                }
                if diff > half_span + 0.04 {
                    continue;
                }
                let dist = d2.sqrt();
                let rad_cov = (half_t + 0.5 - (dist - r).abs()).clamp(0.0, 1.0);
                let ang_cov = ((half_span - diff) * dist + 0.5).clamp(0.0, 1.0);
                let cov = rad_cov * ang_cov;
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn fill_rrect_glow(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        spread: f32,
        col: [f32; 3],
        alpha: f32,
    ) {
        let pad = spread.ceil() as i32 + 2;
        let ix0 = (x0.floor() as i32 - pad).max(0);
        let iy0 = (y0.floor() as i32 - pad).max(0);
        let ix1 = (x1.ceil() as i32 + pad).min(self.w as i32 - 1);
        let iy1 = (y1.ceil() as i32 + pad).min(self.h as i32 - 1);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let hx = ((x1 - x0) * 0.5 - radius).max(0.0);
        let hy = ((y1 - y0) * 0.5 - radius).max(0.0);
        for y in iy0..=iy1 {
            let py = y as f32 + 0.5;
            let qy = (py - cy).abs() - hy;
            let qy_pos = qy.max(0.0);
            let qy2 = qy_pos * qy_pos;
            for x in ix0..=ix1 {
                let px = x as f32 + 0.5;
                let qx = (px - cx).abs() - hx;
                let d = if qx > 0.0 && qy > 0.0 {
                    (qx * qx + qy2).sqrt() - radius
                } else {
                    qx.max(qy) - radius
                };
                if d > 0.0 && d < spread {
                    let t = 1.0 - d / spread;
                    self.over(x, y, col, alpha * t * t);
                }
            }
        }
    }

    /// Antialiased filled polygon using 3x3 supersampling inside the polygon's tight bounding box.
    fn fill_polygon(&mut self, pts: &[(f32, f32)], col: [f32; 3], alpha: f32) {
        if pts.len() < 3 || alpha <= 0.001 {
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let ix0 = (min_x.floor() as i32).max(0);
        let iy0 = (min_y.floor() as i32).max(0);
        let ix1 = (max_x.ceil() as i32).min(self.w as i32 - 1);
        let iy1 = (max_y.ceil() as i32).min(self.h as i32 - 1);
        const OFFSETS: [f32; 3] = [1.0 / 6.0, 0.5, 5.0 / 6.0];
        let n = pts.len();
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                let mut hits = 0u32;
                for &oy in &OFFSETS {
                    let sy = y as f32 + oy;
                    for &ox in &OFFSETS {
                        let sx = x as f32 + ox;
                        let mut inside = false;
                        let mut j = n - 1;
                        for i in 0..n {
                            let (xi, yi) = pts[i];
                            let (xj, yj) = pts[j];
                            if ((yi > sy) != (yj > sy))
                                && (sx < (xj - xi) * (sy - yi) / (yj - yi) + xi)
                            {
                                inside = !inside;
                            }
                            j = i;
                        }
                        if inside {
                            hits += 1;
                        }
                    }
                }
                if hits > 0 {
                    self.over(x, y, col, alpha * (hits as f32 / 9.0));
                }
            }
        }
    }

    fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, thickness: f32, col: [f32; 3], alpha: f32) {
        self.stroke_ellipse(cx, cy, r, r, thickness, col, alpha);
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, col: [f32; 3], alpha: f32) {
        let ix0 = ((cx - r).floor() as i32 - 1).max(0);
        let iy0 = ((cy - r).floor() as i32 - 1).max(0);
        let ix1 = ((cx + r).ceil() as i32 + 1).min(self.w as i32 - 1);
        let iy1 = ((cy + r).ceil() as i32 + 1).min(self.h as i32 - 1);
        for y in iy0..=iy1 {
            let dy = y as f32 + 0.5 - cy;
            for x in ix0..=ix1 {
                let dx = x as f32 + 0.5 - cx;
                let cov = (r + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, col: [f32; 3], alpha: f32) {
        let pad = thickness.ceil() as i32 + 2;
        let ix0 = (x0.min(x1).floor() as i32 - pad).max(0);
        let iy0 = (y0.min(y1).floor() as i32 - pad).max(0);
        let ix1 = (x0.max(x1).ceil() as i32 + pad).min(self.w as i32 - 1);
        let iy1 = (y0.max(y1).ceil() as i32 + pad).min(self.h as i32 - 1);
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let half = thickness * 0.5;
        for y in iy0..=iy1 {
            let py = y as f32 + 0.5;
            for x in ix0..=ix1 {
                let px = x as f32 + 0.5;
                let t = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0);
                let dist = (px - (x0 + t * dx)).hypot(py - (y0 + t * dy));
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.over(x, y, col, alpha * cov);
                }
            }
        }
    }

    fn measure_text(text: &str, weight: Weight, size: f32, track: f32) -> f32 {
        let mut width = 0.0_f32;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let g = glyph(weight, c, size);
            width += g.0.advance_width;
            if chars.peek().is_some() {
                width += track;
            }
        }
        width
    }

    fn draw_text_centered(
        &mut self,
        text: &str,
        cx: f32,
        cy: f32,
        weight: Weight,
        size: f32,
        track: f32,
        col: [f32; 3],
        alpha: f32,
    ) {
        let total_w = Self::measure_text(text, weight, size, track);
        let mut cursor_x = cx - total_w * 0.5;
        let baseline_y = cy + size * 0.34;
        for c in text.chars() {
            let g = glyph(weight, c, size);
            let m = &g.0;
            let gx0 = (cursor_x + m.xmin as f32).round() as i32;
            let gy0 = (baseline_y - m.ymin as f32 - m.height as f32).round() as i32;
            for row in 0..m.height {
                for col_x in 0..m.width {
                    let cov = g.1[row * m.width + col_x] as f32 / 255.0;
                    if cov > 0.0 {
                        self.over(gx0 + col_x as i32, gy0 + row as i32, col, alpha * cov);
                    }
                }
            }
            cursor_x += m.advance_width + track;
        }
    }

    fn measure_text_condensed(text: &str, weight: Weight, size: f32, scale_x: f32, track: f32) -> f32 {
        let mut width = 0.0_f32;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let g = glyph(weight, c, size);
            width += g.0.advance_width * scale_x;
            if chars.peek().is_some() {
                width += track;
            }
        }
        width
    }

    /// Draws horizontally condensed uppercase UI text (matching GTA VI's native
    /// tall condensed tab bar typography) using exact box-filter area resampling.
    fn draw_text_condensed_centered(
        &mut self,
        text: &str,
        cx: f32,
        cy: f32,
        weight: Weight,
        size: f32,
        scale_x: f32,
        track: f32,
        col: [f32; 3],
        alpha: f32,
    ) {
        let total_w = Self::measure_text_condensed(text, weight, size, scale_x, track);
        let mut cursor_x = cx - total_w * 0.5;
        let baseline_y = cy + size * 0.36;
        let inv_sx = 1.0 / scale_x.max(0.1);
        for c in text.chars() {
            let g = glyph(weight, c, size);
            let m = &g.0;
            if m.width > 0 && m.height > 0 {
                let sw = ((m.width as f32 * scale_x).ceil() as usize).max(1);
                let gx0 = (cursor_x + m.xmin as f32 * scale_x).round() as i32;
                let gy0 = (baseline_y - m.ymin as f32 - m.height as f32).round() as i32;
                for row in 0..m.height {
                    let row_off = row * m.width;
                    for ox in 0..sw {
                        let sx0 = ox as f32 * inv_sx;
                        let sx1 = ((ox + 1) as f32 * inv_sx).min(m.width as f32);
                        let span = (sx1 - sx0).max(1e-4);
                        let i0 = (sx0.floor() as usize).min(m.width - 1);
                        let i1 = ((sx1.ceil() as usize).saturating_sub(1)).min(m.width - 1);
                        let mut sum = 0.0f32;
                        for ix in i0..=i1 {
                            let lo = sx0.max(ix as f32);
                            let hi = sx1.min((ix + 1) as f32);
                            let w = (hi - lo).max(0.0);
                            if w > 0.0 {
                                sum += w * (g.1[row_off + ix] as f32 / 255.0);
                            }
                        }
                        let cov = (sum / span).clamp(0.0, 1.0);
                        if cov > 0.002 {
                            self.over(gx0 + ox as i32, gy0 + row as i32, col, alpha * cov);
                        }
                    }
                }
            }
            cursor_x += m.advance_width * scale_x + track;
        }
    }

    /// Draws a sharp-cornered GTA VI native tab trapezoid (`y in [y0, y1]`) with
    /// optional slanted left/right edges and a non-overlapping 1px crisp outer border.
    #[allow(clippy::too_many_arguments)]
    fn draw_native_tab(
        &mut self,
        x_tl: f32,
        x_tr: f32,
        x_br: f32,
        x_bl: f32,
        y0: f32,
        y1: f32,
        fill_col: [f32; 3],
        fill_alpha: f32,
        border_col: Option<([f32; 3], f32)>,
        border_px: f32,
    ) {
        let h = (y1 - y0).max(1.0);
        let ix0 = (x_tl.min(x_bl).floor() as i32 - 1).max(0);
        let ix1 = (x_tr.max(x_br).ceil() as i32 + 1).min(self.w as i32 - 1);
        let iy0 = (y0.floor() as i32 - 1).max(0);
        let iy1 = (y1.ceil() as i32 + 1).min(self.h as i32 - 1);
        // Perpendicular scale factors for slanted left/right edges so border thickness is uniform.
        let l_norm = (1.0 + ((x_bl - x_tl) / h).powi(2)).sqrt();
        let r_norm = (1.0 + ((x_br - x_tr) / h).powi(2)).sqrt();
        for y in iy0..=iy1 {
            let py = y as f32 + 0.5;
            let ty = ((py - y0) / h).clamp(0.0, 1.0);
            let lx = x_tl + (x_bl - x_tl) * ty;
            let rx = x_tr + (x_br - x_tr) * ty;
            let d_top = py - y0;
            let d_bot = y1 - py;
            for x in ix0..=ix1 {
                let px = x as f32 + 0.5;
                let d_left = (px - lx) / l_norm;
                let d_right = (rx - px) / r_norm;
                let d_in = d_top.min(d_bot).min(d_left).min(d_right);
                let outer_cov = (d_in + 0.5).clamp(0.0, 1.0);
                if outer_cov <= 0.001 {
                    continue;
                }
                if let Some((b_col, b_alpha)) = border_col {
                    let inner_cov = (d_in - border_px + 0.5).clamp(0.0, 1.0);
                    let ring_cov = (outer_cov - inner_cov).max(0.0);
                    if inner_cov > 0.001 {
                        self.over(x, y, fill_col, fill_alpha * inner_cov);
                    }
                    if ring_cov > 0.001 {
                        self.over(x, y, b_col, b_alpha * ring_cov);
                    }
                } else {
                    self.over(x, y, fill_col, fill_alpha * outer_cov);
                }
            }
        }
    }

    fn pack_premul(&self) -> Vec<u32> {
        self.px
            .iter()
            .map(|&[r, g, b, a]| {
                let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
                u(r) | (u(g) << 8) | (u(b) << 16) | (u(a) << 24)
            })
            .collect()
    }
}

/// Draws a crisp filled vector clothing silhouette centered at `(cx, cy)` with half-size `s`.
fn draw_slot_icon(
    c: &mut Canvas,
    kind: SlotKind,
    cx: f32,
    cy: f32,
    s: f32,
    col: [f32; 3],
    bg_cut: [f32; 3],
    alpha: f32,
    removed: bool,
) {
    let lw = (s * 0.11).max(1.4);
    let p = |x: f32, y: f32| (cx + x * s, cy + y * s);
    match kind {
        SlotKind::Outerwear => {
            // Crisp structured zip-up jacket silhouette with collar & center zipper seam.
            c.fill_polygon(
                &[
                    p(-0.28, -0.70),
                    p(0.28, -0.70),
                    p(0.60, -0.54),
                    p(0.92, -0.06),
                    p(0.86, 0.58),
                    p(0.60, 0.58),
                    p(0.54, 0.02),
                    p(0.54, 0.66),
                    p(-0.54, 0.66),
                    p(-0.54, 0.02),
                    p(-0.60, 0.58),
                    p(-0.86, 0.58),
                    p(-0.92, -0.06),
                    p(-0.60, -0.54),
                ],
                col,
                alpha,
            );
            // V-neck collar opening, center zipper, and sleeve/pocket seams.
            c.fill_polygon(&[p(-0.20, -0.72), p(0.20, -0.72), p(0.0, -0.34)], bg_cut, 0.96);
            c.stroke_line(cx, cy - s * 0.36, cx, cy + s * 0.66, lw * 0.85, bg_cut, 0.92);
            c.stroke_line(cx - s * 0.54, cy - s * 0.02, cx - s * 0.54, cy + s * 0.58, lw * 0.65, bg_cut, 0.78);
            c.stroke_line(cx + s * 0.54, cy - s * 0.02, cx + s * 0.54, cy + s * 0.58, lw * 0.65, bg_cut, 0.78);
        }
        SlotKind::Shirt => {
            // Crisp filled T-shirt silhouette with curved crew-neck cutout (matching the mockup).
            c.fill_polygon(
                &[
                    p(-0.28, -0.62),
                    p(0.28, -0.62),
                    p(0.56, -0.50),
                    p(0.96, -0.14),
                    p(0.74, 0.14),
                    p(0.52, -0.04),
                    p(0.52, 0.68),
                    p(-0.52, 0.68),
                    p(-0.52, -0.04),
                    p(-0.74, 0.14),
                    p(-0.96, -0.14),
                    p(-0.56, -0.50),
                ],
                col,
                alpha,
            );
            // Crew-neck scoop cutout.
            c.fill_circle(cx, cy - s * 0.68, s * 0.25, bg_cut, 0.96);
        }
        SlotKind::Bra => {
            // Crisp filled twin-cup bra silhouette with thin shoulder straps & clean band.
            c.stroke_line(cx - s * 0.48, cy - s * 0.68, cx - s * 0.56, cy - s * 0.06, lw * 1.05, col, alpha);
            c.stroke_line(cx + s * 0.48, cy - s * 0.68, cx + s * 0.56, cy - s * 0.06, lw * 1.05, col, alpha);
            c.fill_polygon(
                &[
                    p(-0.58, -0.18),
                    p(-0.20, 0.04),
                    p(0.0, 0.22),
                    p(0.20, 0.04),
                    p(0.58, -0.18),
                    p(0.86, 0.14),
                    p(0.88, 0.52),
                    p(-0.88, 0.52),
                    p(-0.86, 0.14),
                ],
                col,
                alpha,
            );
            // Clean center cleavage notch & underband separation.
            c.fill_polygon(&[p(-0.14, 0.00), p(0.14, 0.00), p(0.0, 0.28)], bg_cut, 0.96);
            c.stroke_line(cx - s * 0.84, cy + s * 0.36, cx + s * 0.84, cy + s * 0.36, lw * 0.55, bg_cut, 0.72);
        }
        SlotKind::Accessories => {
            // Solid retro Wayfarer sunglasses silhouette.
            c.fill_rrect(cx - s * 0.92, cy - s * 0.34, cx - s * 0.10, cy + s * 0.34, s * 0.24, col, alpha);
            c.fill_rrect(cx + s * 0.10, cy - s * 0.34, cx + s * 0.92, cy + s * 0.34, s * 0.24, col, alpha);
            // Top brow bar & bridge.
            c.fill_rrect(cx - s * 0.98, cy - s * 0.34, cx + s * 0.98, cy - s * 0.14, s * 0.08, col, alpha);
            // Clean nose-bridge cutout below brow.
            c.fill_polygon(&[p(-0.14, -0.12), p(0.14, -0.12), p(0.18, 0.38), p(-0.18, 0.38)], bg_cut, 0.95);
        }
        SlotKind::Shoes => {
            // Solid low-top sneaker profile with crisp midsole stripe.
            c.fill_polygon(
                &[
                    p(-0.80, -0.34),
                    p(-0.46, -0.38),
                    p(-0.30, -0.22),
                    p(-0.12, -0.36),
                    p(0.32, 0.02),
                    p(0.76, 0.10),
                    p(0.92, 0.24),
                    p(0.90, 0.48),
                    p(-0.84, 0.48),
                ],
                col,
                alpha,
            );
            // Midsole groove + angled lace notches.
            c.stroke_line(cx - s * 0.84, cy + s * 0.30, cx + s * 0.90, cy + s * 0.30, lw * 0.75, bg_cut, 0.92);
            c.stroke_line(cx - s * 0.08, cy - s * 0.18, cx + s * 0.04, cy - s * 0.06, lw * 0.65, bg_cut, 0.85);
            c.stroke_line(cx + s * 0.10, cy - s * 0.06, cx + s * 0.22, cy + s * 0.04, lw * 0.65, bg_cut, 0.85);
        }
        SlotKind::Underwear => {
            // Solid briefs / bikini bottom silhouette with curved leg openings & waistband seam.
            c.fill_polygon(
                &[
                    p(-0.82, -0.42),
                    p(0.82, -0.42),
                    p(0.82, -0.06),
                    p(0.46, 0.16),
                    p(0.24, 0.56),
                    p(-0.24, 0.56),
                    p(-0.46, 0.16),
                    p(-0.82, -0.06),
                ],
                col,
                alpha,
            );
            c.stroke_line(cx - s * 0.82, cy - s * 0.20, cx + s * 0.82, cy - s * 0.20, lw * 0.70, bg_cut, 0.90);
        }
        SlotKind::Pants => {
            // Solid trousers silhouette with clean center leg gap & pocket details.
            c.fill_polygon(
                &[
                    p(-0.48, -0.68),
                    p(0.48, -0.68),
                    p(0.56, 0.68),
                    p(0.14, 0.68),
                    p(0.03, -0.08),
                    p(-0.03, -0.08),
                    p(-0.14, 0.68),
                    p(-0.56, 0.68),
                ],
                col,
                alpha,
            );
            c.stroke_line(cx - s * 0.48, cy - s * 0.50, cx + s * 0.48, cy - s * 0.50, lw * 0.65, bg_cut, 0.85);
            c.stroke_line(cx, cy - s * 0.50, cx, cy - s * 0.18, lw * 0.65, bg_cut, 0.85);
        }
        SlotKind::All => {
            // Solid stylized standing person icon (exact match to mockup).
            c.fill_circle(cx, cy - s * 0.50, s * 0.20, col, alpha);
            c.fill_rrect(cx - s * 0.30, cy - s * 0.22, cx + s * 0.30, cy + s * 0.24, s * 0.14, col, alpha);
            c.fill_rrect(cx - s * 0.24, cy + s * 0.12, cx - s * 0.04, cy + s * 0.68, s * 0.08, col, alpha);
            c.fill_rrect(cx + s * 0.04, cy + s * 0.12, cx + s * 0.24, cy + s * 0.68, s * 0.08, col, alpha);
        }
    }
    if removed {
        // Crisp diagonal slash with subtle dark halo so it reads clearly over the silhouette.
        c.stroke_line(cx - s * 0.72, cy - s * 0.58, cx + s * 0.72, cy + s * 0.58, lw * 2.1, bg_cut, 0.90);
        c.stroke_line(cx - s * 0.72, cy - s * 0.58, cx + s * 0.72, cy + s * 0.58, lw * 1.15, SOFT_TEXT, 0.92);
    }
}

/// Draws a sleek rounded status pill badge (e.g. `● WORN`, `○ REMOVED`, `STRIP ALL`, `EMPTY`).
fn draw_status_pill(
    c: &mut Canvas,
    cx: f32,
    cy: f32,
    s: f32,
    fill_col: [f32; 3],
    fill_alpha: f32,
    text_col: [f32; 3],
    text_alpha: f32,
    text: &str,
    dot: Option<bool>, // Some(true) = filled dot, Some(false) = hollow ring, None = no dot
) {
    let font_sz = 11.2 * s;
    let track = 0.6 * s;
    let text_w = Canvas::measure_text(text, Weight::Bold, font_sz, track);
    let dot_space = if dot.is_some() { 11.0 * s } else { 0.0 };
    let pill_w = (text_w + dot_space + 22.0 * s).max(74.0 * s);
    let pill_h = 21.0 * s;
    let x0 = cx - pill_w * 0.5;
    let y0 = cy - pill_h * 0.5;
    let x1 = cx + pill_w * 0.5;
    let y1 = cy + pill_h * 0.5;
    c.fill_rrect(x0, y0, x1, y1, pill_h * 0.5, fill_col, fill_alpha);
    if let Some(filled) = dot {
        let content_x0 = cx - (dot_space + text_w) * 0.5;
        let dot_cx = content_x0 + 3.8 * s;
        if filled {
            c.fill_circle(dot_cx, cy, 3.0 * s, text_col, text_alpha);
        } else {
            c.stroke_circle(dot_cx, cy, 3.1 * s, (1.4 * s).max(1.2), text_col, text_alpha);
        }
        c.draw_text_centered(text, content_x0 + dot_space + text_w * 0.5, cy, Weight::Bold, font_sz, track, text_col, text_alpha);
    } else {
        c.draw_text_centered(text, cx, cy, Weight::Bold, font_sz, track, text_col, text_alpha);
    }
}

/// Computes the screen-space layout and rasterizes the Personal overlay for
/// an output back buffer of `out_w x out_h`.
pub(super) fn draw(snap: &PersonalWheelSnapshot, out_w: u32, out_h: u32) -> Option<Drawn> {
    if snap.mode == WheelMode::Hidden || out_w < 320 || out_h < 240 {
        return None;
    }
    let s = (out_h as f32 / 1080.0).clamp(0.5, 3.0);

    // Shared native GTA VI tab strip metrics (pixel-measured at 1920x1080):
    //   WEAPONS: x=[cx-103 .. cx+13(top)/cx+9(bot)]  y=[95..130] (h=35, interior 33 + 1px border)
    //   ITEMS:   x=[cx+20(top)/cx+16(bot) .. cx+103] y=[95..130] (6px slanted gap)
    //   PERSONAL:x=[cx+109 .. cx+231]                y=[95..130] (6px gap, exact same height/style/font)
    let tab_screen_y0 = 95.0 * s;
    let tab_h = 35.0 * s;
    let tab_font_sz = 24.8 * s;
    let tab_scale_x = 0.62;
    let tab_track = 1.1 * s;
    let tab_border = (1.0 * s).max(1.0);
    let pers_w = 122.0 * s;

    if snap.mode == WheelMode::TabOnly {
        // Place the inactive `[ PERSONAL ]` tab cleanly to the right of the
        // game's `[ ITEMS ]` tab, matching its exact vertical alignment, height,
        // sharp corners, translucent slate fill, 1px border, and condensed font.
        let pad = (2.0 * s).ceil() as u32;
        let w = (pers_w.ceil() as u32 + pad * 2).min(out_w);
        let h = (tab_h.ceil() as u32 + pad * 2).min(out_h);
        let screen_cx = out_w as f32 * 0.5;
        let dst_x = ((screen_cx + 109.0 * s).floor() as i32 - pad as i32)
            .clamp(0, (out_w - w) as i32) as u32;
        let dst_y = (tab_screen_y0.floor() as i32 - pad as i32)
            .clamp(0, (out_h - h) as i32) as u32;

        let mut c = Canvas::new(w, h);
        let x0 = (screen_cx + 109.0 * s) - dst_x as f32;
        let x1 = x0 + pers_w;
        let y0 = tab_screen_y0 - dst_y as f32;
        let y1 = y0 + tab_h;
        c.draw_native_tab(
            x0,
            x1,
            x1,
            x0,
            y0,
            y1,
            NATIVE_TAB_FILL,
            0.78,
            Some((NATIVE_TAB_BORDER, 0.88)),
            tab_border,
        );
        c.draw_text_condensed_centered(
            "PERSONAL",
            (x0 + x1) * 0.5,
            (y0 + y1) * 0.5,
            Weight::Bold,
            tab_font_sz,
            tab_scale_x,
            tab_track,
            WHITE,
            0.98,
        );
        return Some(Drawn {
            dst_x,
            dst_y,
            width: w,
            height: h,
            pixels: c.pack_premul(),
        });
    }

    // Active mode: full Vice City circular radial wheel + pixel-matched native 3-tab strip + prompt bar.
    // Canvas starts at y = 90*s (just below GTA VI's native `[RB]` glyph at y=62..90) so the game's
    // own `[RB]` icon stays completely untouched with zero double-render or shift across tab switches.
    let w = (1020.0 * s).round().min(out_w as f32) as u32;
    let h = (960.0 * s).round().min(out_h as f32) as u32;
    let dst_x = (out_w - w) / 2;
    let dst_y = ((90.0 * s).floor() as u32).min(out_h - h);

    let mut c = Canvas::new(w, h);
    let cx = w as f32 * 0.5;
    let tab_y0 = tab_screen_y0 - dst_y as f32;
    let tab_y1 = tab_y0 + tab_h;

    // 1. Native-aligned 3-tab strip: WEAPONS / ITEMS | PERSONAL.
    // Exact same screen coordinates as GTA VI's native WEAPONS & ITEMS plus TabOnly PERSONAL so
    // cycling RB -> RB -> RB produces zero pixel shift.
    let weap_l = cx - 103.5 * s;
    let weap_rt = cx + 14.0 * s;
    let weap_rb = cx + 10.0 * s;
    let item_lt = cx + 19.2 * s;
    let item_lb = cx + 15.2 * s;
    let item_r = cx + 103.5 * s;
    let pers_l = cx + 109.0 * s;
    let pers_r = pers_l + pers_w;

    // Inactive WEAPONS (opaque slate so underlying native WEAPONS never bleeds through).
    c.draw_native_tab(
        weap_l,
        weap_rt,
        weap_rb,
        weap_l,
        tab_y0,
        tab_y1,
        NATIVE_TAB_FILL,
        0.99,
        Some((NATIVE_TAB_BORDER, 1.0)),
        tab_border,
    );
    c.draw_text_condensed_centered(
        "WEAPONS",
        (weap_l + (weap_rt + weap_rb) * 0.5) * 0.5,
        (tab_y0 + tab_y1) * 0.5,
        Weight::Bold,
        tab_font_sz,
        tab_scale_x,
        tab_track,
        WHITE,
        0.98,
    );

    // Inactive ITEMS (fully opaque slate so underlying active white ITEMS is 100% masked).
    c.draw_native_tab(
        item_lt,
        item_r,
        item_r,
        item_lb,
        tab_y0,
        tab_y1,
        NATIVE_TAB_FILL,
        0.99,
        Some((NATIVE_TAB_BORDER, 1.0)),
        tab_border,
    );
    c.draw_text_condensed_centered(
        "ITEMS",
        ((item_lt + item_lb) * 0.5 + item_r) * 0.5,
        (tab_y0 + tab_y1) * 0.5,
        Weight::Bold,
        tab_font_sz,
        tab_scale_x,
        tab_track,
        WHITE,
        0.98,
    );

    // Active PERSONAL: crisp native white tab with thin Miami-teal bottom accent bar.
    c.draw_native_tab(
        pers_l,
        pers_r,
        pers_r,
        pers_l,
        tab_y0,
        tab_y1,
        NATIVE_TAB_WHITE,
        0.99,
        None,
        0.0,
    );
    c.fill_rrect(pers_l, tab_y1 - 2.5 * s, pers_r, tab_y1, 0.5 * s, TEAL, 0.98);
    c.draw_text_condensed_centered(
        "PERSONAL",
        (pers_l + pers_r) * 0.5,
        (tab_y0 + tab_y1) * 0.5,
        Weight::Bold,
        tab_font_sz,
        tab_scale_x,
        tab_track,
        DARK_INK,
        1.0,
    );

    // 3. Large Vice City circular wheel disc with Teal -> Coral Pink rim gradient.
    let wheel_cy = (out_h as f32 * 0.525) - dst_y as f32;
    let disc_r = 398.0 * s;
    let hub_r = 160.0 * s;
    c.fill_circle_disc_with_vice_rim(cx, wheel_cy, disc_r);

    // 4. Directional radial selection wedge pointing from the center hub to the selected card.
    if let Some(sel_idx) = snap.selected {
        let sel_angle = (sel_idx as f32) * std::f32::consts::FRAC_PI_4;
        let wedge_col = match snap.slots.get(sel_idx as usize).map(|sl| (sl.kind, sl.status)) {
            Some((_, SlotStatus::Removed)) => CORAL,
            Some((SlotKind::All, SlotStatus::Worn)) => LAVENDER,
            _ => TEAL,
        };
        c.fill_radial_wedge(
            cx,
            wheel_cy,
            hub_r + 2.0 * s,
            disc_r - 8.0 * s,
            sel_angle,
            std::f32::consts::FRAC_PI_8 * 0.92,
            wedge_col,
            0.24,
        );
    }

    // 5. Eight sleek square-rounded radial clothing cards clockwise from 12 o'clock.
    let ring_r = 282.0 * s;
    let card_w = 144.0 * s;
    let card_h = 132.0 * s;
    let card_rad = 11.0 * s;
    for (idx, slot) in snap.slots.iter().enumerate() {
        let angle = (idx as f32) * std::f32::consts::FRAC_PI_4;
        let sx = cx + angle.sin() * ring_r;
        let sy = wheel_cy - angle.cos() * ring_r;
        let x0 = sx - card_w * 0.5;
        let y0 = sy - card_h * 0.5;
        let x1 = sx + card_w * 0.5;
        let y1 = sy + card_h * 0.5;
        let selected = snap.selected == Some(idx as u8);

        let (bg_col, bg_alpha) = if selected {
            (CARD_SEL_BG, 0.96)
        } else if slot.status == SlotStatus::Empty {
            (CARD_EMPTY_BG, 0.78)
        } else {
            (CARD_BG, 0.90)
        };

        if selected {
            let glow_col = match (slot.kind, slot.status) {
                (_, SlotStatus::Removed) => CORAL,
                (SlotKind::All, SlotStatus::Worn) => LAVENDER,
                _ => TEAL,
            };
            c.fill_rrect_glow(x0, y0, x1, y1, card_rad, 16.0 * s, glow_col, 0.34);
        }

        c.fill_rrect(x0, y0, x1, y1, card_rad, bg_col, bg_alpha);

        // Filled garment silhouette icon.
        let icon_alpha = match (slot.kind, slot.status) {
            (_, SlotStatus::Empty) => if selected { 0.65 } else { 0.36 },
            (_, SlotStatus::Removed) => 0.58,
            _ => if selected { 1.0 } else { 0.94 },
        };
        let icon_col = if selected { WHITE } else { SOFT_TEXT };
        draw_slot_icon(
            &mut c,
            slot.kind,
            sx,
            y0 + 44.0 * s,
            24.0 * s,
            icon_col,
            bg_col,
            icon_alpha,
            slot.kind != SlotKind::All && slot.status == SlotStatus::Removed,
        );

        // Bold uppercase slot label.
        let title = if slot.count > 1 && slot.kind != SlotKind::All {
            format!("{} ({})", slot.kind.short_label(), slot.count)
        } else {
            slot.kind.short_label().to_string()
        };
        c.draw_text_centered(
            &title,
            sx,
            y0 + 86.0 * s,
            Weight::Bold,
            13.5 * s,
            0.6 * s,
            if selected { WHITE } else { SOFT_TEXT },
            if slot.status == SlotStatus::Empty && !selected { 0.58 } else { 0.96 },
        );

        // Rounded status pill badge at the bottom of the card.
        let pill_y = y1 - 21.0 * s;
        match (slot.kind, slot.status) {
            (SlotKind::All, SlotStatus::Worn) => {
                draw_status_pill(&mut c, sx, pill_y, s, LAVENDER, 0.96, DARK_INK, 0.98, "STRIP ALL", None);
            }
            (SlotKind::All, SlotStatus::Removed) => {
                draw_status_pill(&mut c, sx, pill_y, s, CORAL, 0.96, DARK_INK, 0.98, "RESTORE ALL", None);
            }
            (SlotKind::All, SlotStatus::Empty) => {
                draw_status_pill(&mut c, sx, pill_y, s, EMPTY_PILL, 0.72, MUTED_TEXT, 0.80, "NO CLOTHES", None);
            }
            (_, SlotStatus::Worn) => {
                draw_status_pill(&mut c, sx, pill_y, s, TEAL, 0.96, DARK_INK, 0.98, "WORN", Some(true));
            }
            (_, SlotStatus::Removed) => {
                draw_status_pill(&mut c, sx, pill_y, s, CORAL, 0.96, DARK_INK, 0.98, "REMOVED", Some(false));
            }
            (_, SlotStatus::Empty) => {
                draw_status_pill(&mut c, sx, pill_y, s, EMPTY_PILL, 0.70, MUTED_TEXT, 0.78, "EMPTY", None);
            }
        }

        // Crisp card frame.
        if selected {
            c.stroke_rrect(x0, y0, x1, y1, card_rad, (2.6 * s).max(2.0), WHITE, 0.99);
        } else {
            c.stroke_rrect(x0, y0, x1, y1, card_rad, (1.1 * s).max(1.0), WHITE, 0.16);
        }
    }

    // 6. Center Circular Hub with 8-segment status ring + selected silhouette icon + live summary.
    c.fill_circle(cx, wheel_cy, hub_r, HUB_TINT, 0.97);
    c.stroke_circle(cx, wheel_cy, hub_r, (1.3 * s).max(1.0), WHITE, 0.16);

    let arc_r = hub_r - 16.0 * s;
    let arc_t = 9.0 * s;
    let seg_half = std::f32::consts::FRAC_PI_8 * 0.80;
    for (idx, slot) in snap.slots.iter().enumerate() {
        let angle = (idx as f32) * std::f32::consts::FRAC_PI_4;
        let is_sel = snap.selected == Some(idx as u8);
        let (seg_col, seg_a) = match (slot.kind, slot.status) {
            (SlotKind::All, SlotStatus::Worn) => (LAVENDER, if is_sel { 0.98 } else { 0.72 }),
            (SlotKind::All, SlotStatus::Removed) => (CORAL, if is_sel { 0.98 } else { 0.78 }),
            (_, SlotStatus::Worn) => (TEAL, if is_sel { 1.0 } else { 0.84 }),
            (_, SlotStatus::Removed) => (CORAL, if is_sel { 1.0 } else { 0.84 }),
            (_, SlotStatus::Empty) => (TRACK_DARK, if is_sel { 0.92 } else { 0.68 }),
        };
        c.stroke_arc_segment(
            cx,
            wheel_cy,
            arc_r,
            if is_sel { arc_t + 2.4 * s } else { arc_t },
            angle,
            seg_half,
            seg_col,
            seg_a,
        );
    }

    // Live worn/removed slot counts across the 7 clothing slots.
    let worn_slots = snap.slots[..7].iter().filter(|sl| sl.status == SlotStatus::Worn).count();
    let removed_slots = snap.slots[..7].iter().filter(|sl| sl.status == SlotStatus::Removed).count();
    let summary_text = if snap.busy {
        "UPDATING OUTFIT...".to_string()
    } else if !snap.notice.is_empty() {
        snap.notice.clone()
    } else if removed_slots > 0 {
        format!("{worn_slots} WORN · {removed_slots} REMOVED")
    } else {
        format!("{worn_slots} WORN")
    };

    if let Some(sel) = snap.selected.and_then(|i| snap.slots.get(i as usize)) {
        draw_slot_icon(
            &mut c,
            sel.kind,
            cx,
            wheel_cy - 52.0 * s,
            30.0 * s,
            WHITE,
            HUB_TINT,
            if sel.status == SlotStatus::Empty { 0.62 } else { 0.98 },
            sel.kind != SlotKind::All && sel.status == SlotStatus::Removed,
        );
        let sub = if !sel.detail.is_empty() {
            sel.detail.clone()
        } else {
            match (sel.kind, sel.status) {
                (SlotKind::All, SlotStatus::Worn) => "PRESS TO STRIP ALL CLOTHES".into(),
                (SlotKind::All, SlotStatus::Removed) => "PRESS TO RESTORE ALL".into(),
                (SlotKind::All, SlotStatus::Empty) => "NO CLOTHING DETECTED".into(),
                (_, SlotStatus::Worn) => {
                    if snap.mnk { "WORN · CLICK TO REMOVE".into() } else { "WORN · PRESS A TO REMOVE".into() }
                }
                (_, SlotStatus::Removed) => {
                    if snap.mnk { "REMOVED · CLICK TO WEAR".into() } else { "REMOVED · PRESS A TO WEAR".into() }
                }
                (_, SlotStatus::Empty) => "NOTHING IN THIS SLOT".into(),
            }
        };
        let sub_col = match (sel.kind, sel.status) {
            (SlotKind::All, SlotStatus::Worn) => LAVENDER,
            (_, SlotStatus::Worn) => TEAL,
            (_, SlotStatus::Removed) => CORAL,
            (_, SlotStatus::Empty) => MUTED_TEXT,
        };
        c.draw_text_centered(sel.kind.label(), cx, wheel_cy + 10.0 * s, Weight::Bold, 23.0 * s, 0.9 * s, WHITE, 0.99);
        c.draw_text_centered(&sub, cx, wheel_cy + 36.0 * s, Weight::SemiBold, 12.2 * s, 0.5 * s, sub_col, 0.96);
    } else {
        c.draw_text_centered("PERSONAL", cx, wheel_cy - 6.0 * s, Weight::Bold, 24.0 * s, 1.0 * s, WHITE, 0.99);
        c.draw_text_centered(
            if snap.mnk { "MOVE MOUSE TO SELECT" } else { "AIM STICK TO SELECT" },
            cx,
            wheel_cy + 22.0 * s,
            Weight::SemiBold,
            12.5 * s,
            0.5 * s,
            TEAL,
            0.94,
        );
    }
    c.draw_text_centered(
        &summary_text,
        cx,
        wheel_cy + 62.0 * s,
        Weight::SemiBold,
        11.8 * s,
        0.5 * s,
        if snap.busy { TEAL } else { MUTED_TEXT },
        0.92,
    );

    // 7. Bottom Controller / M&K Prompt Bar with authentic circular Xbox face-button badges.
    let bar_y = (wheel_cy + disc_r + 34.0 * s).min(h as f32 - 22.0 * s);
    let bar_h = 38.0 * s;
    let prompt_font = 13.0 * s;
    let prompt_track = 0.6 * s;

    enum Badge<'a> {
        Circle(&'a str, [f32; 3]),
        Pill(&'a str),
    }
    let items: [(Badge<'_>, &str); 4] = if snap.mnk {
        [
            (Badge::Pill("CLICK"), "TOGGLE PIECE"),
            (Badge::Pill("R"), "STRIP ALL"),
            (Badge::Pill("F"), "RESTORE ALL"),
            (Badge::Pill("E"), "WEAPONS"),
        ]
    } else {
        [
            (Badge::Circle("A", BTN_A_GREEN), "TOGGLE PIECE"),
            (Badge::Circle("X", BTN_X_BLUE), "STRIP ALL"),
            (Badge::Circle("Y", BTN_Y_YELLOW), "RESTORE ALL"),
            (Badge::Pill("RB"), "WEAPONS"),
        ]
    };

    let item_gap = 24.0 * s;
    let badge_text_gap = 8.0 * s;
    let mut item_widths = [0.0f32; 4];
    let mut badge_widths = [0.0f32; 4];
    for (i, (badge, label)) in items.iter().enumerate() {
        let bw = match badge {
            Badge::Circle(_, _) => 22.0 * s,
            Badge::Pill(k) => (Canvas::measure_text(k, Weight::Bold, 11.5 * s, 0.4 * s) + 14.0 * s).max(26.0 * s),
        };
        let lw = Canvas::measure_text(label, Weight::SemiBold, prompt_font, prompt_track);
        badge_widths[i] = bw;
        item_widths[i] = bw + badge_text_gap + lw;
    }
    let content_w: f32 = item_widths.iter().sum::<f32>() + item_gap * 3.0;
    let bar_w = (content_w + 36.0 * s).min(w as f32 - 16.0);
    let bx0 = cx - bar_w * 0.5;
    let by0 = bar_y - bar_h * 0.5;
    c.fill_rrect(bx0, by0, bx0 + bar_w, by0 + bar_h, bar_h * 0.5, DISC_TINT, 0.94);
    c.stroke_rrect(bx0, by0, bx0 + bar_w, by0 + bar_h, bar_h * 0.5, (1.1 * s).max(1.0), WHITE, 0.14);

    let mut pen_x = cx - content_w * 0.5;
    for (i, (badge, label)) in items.iter().enumerate() {
        let bw = badge_widths[i];
        let badge_cx = pen_x + bw * 0.5;
        match badge {
            Badge::Circle(ch, col) => {
                c.fill_circle(badge_cx, bar_y, 11.5 * s, *col, 0.99);
                c.draw_text_centered(ch, badge_cx, bar_y, Weight::Bold, 13.0 * s, 0.0, DARK_INK, 1.0);
            }
            Badge::Pill(k) => {
                let ph = 20.0 * s;
                c.fill_rrect(pen_x, bar_y - ph * 0.5, pen_x + bw, bar_y + ph * 0.5, 6.0 * s, WHITE, 0.96);
                c.draw_text_centered(k, badge_cx, bar_y, Weight::Bold, 11.5 * s, 0.4 * s, DARK_INK, 1.0);
            }
        }
        let label_w = item_widths[i] - bw - badge_text_gap;
        c.draw_text_centered(
            label,
            pen_x + bw + badge_text_gap + label_w * 0.5,
            bar_y,
            Weight::SemiBold,
            prompt_font,
            prompt_track,
            SOFT_TEXT,
            0.96,
        );
        pen_x += item_widths[i] + item_gap;
    }

    Some(Drawn {
        dst_x,
        dst_y,
        width: w,
        height: h,
        pixels: c.pack_premul(),
    })
}

/// Lightweight D3D12 hardware alpha-blended compositing pass for the Personal
/// overlay. Keeps the current bitmap in a single `DEFAULT`-heap `Texture2D`,
/// updates it via `CopyTextureRegion` only when the snapshot changes, and
/// blends it directly over `back` with zero backdrop copies, zero blur loops,
/// and zero PCIe reads during draw.
pub(super) mod gpu {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{Drawn, worker};
    use crate::host::transition;

    const SHADER: &str = r#"
Texture2D<float4> panel : register(t0);
cbuffer PersonalPanel : register(b0) {
    float2 origin;
    uint flags;
    float paper_white_nits;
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
    int2 ip = int2(at.xy - origin);
    float4 col = panel.Load(int3(ip, 0));
    if (col.a <= 0.0001) {
        discard;
    }
    if (flags != 0u) {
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
    return col;
}
"#;

    const VIEWS: u32 = 64;

    struct PanelTex {
        texture: ID3D12Resource,
        width: u32,
        height: u32,
        revision: u64,
    }

    pub(super) struct Pass {
        pub(super) views: ID3D12DescriptorHeap,
        pub(super) cpu: usize,
        pub(super) gpu: u64,
        pub(super) step: u32,
        next: AtomicU32,
        pub(super) root: ID3D12RootSignature,
        made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
        panel_tex: Mutex<Option<PanelTex>>,
    }

    // SAFETY: D3D12 interfaces are thread-safe.
    unsafe impl Send for Pass {}
    unsafe impl Sync for Pass {}

    fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| match Pass::new(device) {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!(error = %e, "personal wheel: failed to create overlay pass");
                None
            }
        })
        .as_ref()
    }

    impl Pass {
        pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let range = D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
            };
            let params = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                            NumDescriptorRanges: 1,
                            pDescriptorRanges: &range,
                        },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Constants: D3D12_ROOT_CONSTANTS {
                            ShaderRegister: 0,
                            RegisterSpace: 0,
                            Num32BitValues: 4,
                        },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 0,
                pStaticSamplers: std::ptr::null(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            };
            unsafe {
                let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
                let blob = blob.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
                let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
                let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS,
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
                    panel_tex: Mutex::new(None),
                })
            }
        }

        pub(super) fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
            let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, pso)) = made.iter().find(|m| m.0 == format.0) {
                return pso.clone();
            }
            let pso = self
                .make(device, format)
                .inspect_err(|e| tracing::warn!(error = %e, format = format.0, "personal wheel: failed to build PSO"))
                .ok();
            made.push((format.0, pso.clone()));
            pso
        }

        fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> windows::core::Result<ID3D12PipelineState> {
            use windows::core::s;
            let vs = crate::host::compile(SHADER, s!("corner"), s!("vs_5_1"))?;
            let ps = crate::host::compile(SHADER, s!("texel"), s!("ps_5_1"))?;
            let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            };
            let mut blending = D3D12_BLEND_DESC::default();
            blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                LogicOpEnable: false.into(),
                SrcBlend: D3D12_BLEND_ONE,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ZERO,
                DestBlendAlpha: D3D12_BLEND_ONE,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                LogicOp: D3D12_LOGIC_OP_NOOP,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = format;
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

        /// Ensures the persistent `DEFAULT`-heap `Texture2D` holds `drawn` for
        /// `revision`, recording a `CopyTextureRegion` from a staging buffer
        /// only when `revision` or dimensions changed. Always leaves the
        /// returned texture in `D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE`.
        pub(super) fn sync_texture<F>(
            &self,
            device: &ID3D12Device,
            list: &ID3D12GraphicsCommandList,
            revision: u64,
            drawn: &Drawn,
            mut alloc_staging: F,
            keep: &mut Vec<ID3D12Resource>,
        ) -> Option<ID3D12Resource>
        where
            F: FnMut(u64) -> Option<(ID3D12Resource, *mut u8)>,
        {
            let (w, h) = (drawn.width, drawn.height);
            let mut guard = self.panel_tex.lock().unwrap_or_else(|e| e.into_inner());
            let same_dims = guard.as_ref().is_some_and(|p| p.width == w && p.height == h);
            if same_dims && guard.as_ref().is_some_and(|p| p.revision == revision) {
                return guard.as_ref().map(|p| p.texture.clone());
            }

            let row_bytes = (w as usize) * 4;
            let row_pitch = (row_bytes as u64).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
            let total_bytes = row_pitch * u64::from(h);
            let Some((staging, dst_ptr)) = alloc_staging(total_bytes.max(4)) else {
                // Keep drawing previous matching texture if upload allocation failed transiently.
                return same_dims.then(|| guard.as_ref().map(|p| p.texture.clone())).flatten();
            };

            unsafe {
                let src = drawn.pixels.as_ptr().cast::<u8>();
                for row in 0..h as usize {
                    std::ptr::copy_nonoverlapping(
                        src.add(row * row_bytes),
                        dst_ptr.add(row * row_pitch as usize),
                        row_bytes,
                    );
                }
            }

            let (tex, newly_created) = if same_dims {
                (guard.as_ref().unwrap().texture.clone(), false)
            } else {
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(w),
                    Height: h,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                let res = unsafe {
                    device.CreateCommittedResource(
                        &heap,
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        None,
                        &mut made,
                    )
                };
                let texture = match res {
                    Ok(()) => made?,
                    Err(e) => {
                        tracing::warn!(error = %e, w, h, "personal wheel: failed to allocate panel texture");
                        return None;
                    }
                };
                crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &heap, &texture);
                (texture, true)
            };

            let src_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(&staging) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            Width: w,
                            Height: h,
                            Depth: 1,
                            RowPitch: row_pitch as u32,
                        },
                    },
                },
            };
            let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(&tex) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };

            unsafe {
                if !newly_created {
                    list.ResourceBarrier(&[transition(
                        &tex,
                        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
                list.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, None);
                list.ResourceBarrier(&[transition(
                    &tex,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                )]);
            }

            if newly_created {
                if let Some(old) = guard.replace(PanelTex { texture: tex.clone(), width: w, height: h, revision }) {
                    keep.push(old.texture);
                }
            } else if let Some(entry) = guard.as_mut() {
                entry.revision = revision;
            }
            keep.push(staging);
            Some(tex)
        }

        pub(super) fn draw_onto(
            &self,
            device: &ID3D12Device,
            list: &ID3D12GraphicsCommandList,
            back: &ID3D12Resource,
            target: D3D12_CPU_DESCRIPTOR_HANDLE,
            pipeline: &ID3D12PipelineState,
            tex: &ID3D12Resource,
            rect: (u32, u32, u32, u32),
            flags: u32,
            paper_white_nits: f32,
        ) {
            let (x, y, w, h) = rect;
            let slot = self.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
            let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + (slot * self.step) as usize };
            let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(slot * self.step) };
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
                },
            };
            let constants: [u32; 4] = [
                (x as f32).to_bits(),
                (y as f32).to_bits(),
                flags,
                paper_white_nits.to_bits(),
            ];
            unsafe {
                list.ResourceBarrier(&[transition(
                    back,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                )]);
                device.CreateShaderResourceView(tex, Some(&srv), cpu);
                crate::shows::wrote(cpu, Some(tex), "as the personal wheel panel");
                list.SetDescriptorHeaps(&[Some(self.views.clone())]);
                list.SetGraphicsRootSignature(&self.root);
                list.SetPipelineState(pipeline);
                list.SetGraphicsRootDescriptorTable(0, table);
                list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
                list.OMSetRenderTargets(1, Some(&target), false, None);
                list.RSSetViewports(&[D3D12_VIEWPORT {
                    TopLeftX: x as f32,
                    TopLeftY: y as f32,
                    Width: w as f32,
                    Height: h as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]);
                list.RSSetScissorRects(&[RECT {
                    left: x as i32,
                    top: y as i32,
                    right: (x + w) as i32,
                    bottom: (y + h) as i32,
                }]);
                list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
                list.DrawInstanced(3, 1, 0, 0);
                list.ResourceBarrier(&[transition(
                    back,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
            }
        }
    }

    pub(in crate::overlay) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        size: [u32; 2],
    ) -> Vec<ID3D12Resource> {
        let mut keep = Vec::new();
        let Some(item) = worker::latest(size[0], size[1]) else {
            return keep;
        };
        let drawn = &item.drawn;
        let (x, y, w, h) = (drawn.dst_x, drawn.dst_y, drawn.width, drawn.height);
        if w == 0 || h == 0 || x.saturating_add(w) > size[0] || y.saturating_add(h) > size[1] {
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
        let Some(tex) = pass.sync_texture(
            &host.device,
            list,
            item.revision,
            drawn,
            |bytes| host.upload_buffer(crate::hostmem::Pool::Upload, bytes),
            &mut keep,
        ) else {
            return keep;
        };
        let target = host.rtv(0, Some(back), None);
        pass.draw_onto(
            &host.device,
            list,
            back,
            target,
            &pipeline,
            &tex,
            (x, y, w, h),
            flags,
            crate::hdr::paper_white(),
        );
        keep.push(tex);
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_tab_only_and_active_wheels_inside_bounds() {
        let mut snap = PersonalWheelSnapshot::default();
        assert!(draw(&snap, 1920, 1080).is_none());

        snap.mode = WheelMode::TabOnly;
        let tab = draw(&snap, 1920, 1080).expect("tab pill renders");
        assert!(tab.dst_x + tab.width <= 1920);
        assert!(tab.dst_y + tab.height <= 1080);
        assert!(tab.pixels.iter().any(|&p| (p >> 24) > 200));

        snap.mode = WheelMode::Active;
        snap.selected = Some(SlotKind::Shirt as u8);
        snap.slots[SlotKind::Shirt as usize].status = SlotStatus::Worn;
        snap.slots[SlotKind::Shirt as usize].count = 1;
        snap.slots[SlotKind::Bra as usize].status = SlotStatus::Removed;
        snap.slots[SlotKind::Bra as usize].count = 1;
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440)] {
            let active = draw(&snap, w, h).expect("active wheel renders");
            assert!(active.dst_x + active.width <= w);
            assert!(active.dst_y + active.height <= h);
            assert!(active.pixels.iter().any(|&p| (p >> 24) > 240));
        }
    }

    #[test]
    fn gpu_pass_validates_on_warp_with_d3d12_debug_layer() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory4};

        unsafe {
            let mut debug: Option<ID3D12Debug> = None;
            if D3D12GetDebugInterface(&mut debug).is_ok() {
                if let Some(d) = debug {
                    d.EnableDebugLayer();
                }
            }
            let factory: IDXGIFactory4 = CreateDXGIFactory1().expect("DXGI factory");
            let warp: windows::Win32::Graphics::Dxgi::IDXGIAdapter =
                factory.EnumWarpAdapter().expect("WARP adapter");
            let mut dev: Option<ID3D12Device> = None;
            D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_12_0, &mut dev).expect("WARP D3D12 device");
            let dev = dev.unwrap();
            let info_queue: Option<ID3D12InfoQueue> = windows::core::Interface::cast(&dev).ok();

            let pass = gpu::Pass::new(&dev).expect("Pass::new");
            let fmt = DXGI_FORMAT_R8G8B8A8_UNORM;
            let pso = pass.pipeline(&dev, fmt).expect("Pass::pipeline");

            let queue: ID3D12CommandQueue = dev
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .expect("queue");
            let alloc: ID3D12CommandAllocator =
                dev.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("alloc");
            let list: ID3D12GraphicsCommandList = dev
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .expect("list");

            // Create 1920x1080 back buffer in COPY_DEST + RTV heap.
            let def_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let back_desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1920,
                Height: 1080,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: fmt,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut back: Option<ID3D12Resource> = None;
            dev.CreateCommittedResource(
                &def_heap,
                D3D12_HEAP_FLAG_NONE,
                &back_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut back,
            )
            .expect("back");
            let back = back.unwrap();
            let rtv_heap: ID3D12DescriptorHeap = dev
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    ..Default::default()
                })
                .expect("rtv heap");
            let rtv = rtv_heap.GetCPUDescriptorHandleForHeapStart();
            dev.CreateRenderTargetView(&back, None, rtv);

            // Validate multi-frame TabOnly -> Active -> Active (selection change, same size!) ->
            // Active (steady, zero copy!) -> TabOnly transitions through the exact GPU pass!
            let make_staging = |bytes: u64| -> Option<(ID3D12Resource, *mut u8)> {
                let up_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
                let buf_desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: bytes,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                };
                let mut up: Option<ID3D12Resource> = None;
                dev.CreateCommittedResource(
                    &up_heap,
                    D3D12_HEAP_FLAG_NONE,
                    &buf_desc,
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                    &mut up,
                )
                .ok()?;
                let up = up?;
                let mut mapped = std::ptr::null_mut();
                up.Map(0, None, Some(&mut mapped)).ok()?;
                Some((up, mapped.cast::<u8>()))
            };

            let mut tab_snap = PersonalWheelSnapshot::default();
            tab_snap.mode = WheelMode::TabOnly;
            let mut active1 = PersonalWheelSnapshot::default();
            active1.mode = WheelMode::Active;
            active1.selected = Some(1);
            let mut active2 = active1.clone();
            active2.selected = Some(2);

            let sequence = [
                (1u64, draw(&tab_snap, 1920, 1080).unwrap()),
                (1u64, draw(&tab_snap, 1920, 1080).unwrap()),
                (2u64, draw(&active1, 1920, 1080).unwrap()),
                (3u64, draw(&active2, 1920, 1080).unwrap()),
                (3u64, draw(&active2, 1920, 1080).unwrap()),
                (4u64, draw(&tab_snap, 1920, 1080).unwrap()),
            ];

            let mut keep = Vec::new();
            for (rev, drawn) in &sequence {
                let tex = pass
                    .sync_texture(&dev, &list, *rev, drawn, make_staging, &mut keep)
                    .expect("sync_texture");
                pass.draw_onto(
                    &dev,
                    &list,
                    &back,
                    rtv,
                    &pso,
                    &tex,
                    (drawn.dst_x, drawn.dst_y, drawn.width, drawn.height),
                    0,
                    200.0,
                );
                keep.push(tex);
            }
            list.Close().expect("close");
            let cmd: ID3D12CommandList = windows::core::Interface::cast(&list).unwrap();
            queue.ExecuteCommandLists(&[Some(cmd)]);
            let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("fence");
            queue.Signal(&fence, 1).expect("signal");
            while fence.GetCompletedValue() < 1 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if let Some(iq) = info_queue {
                let n = iq.GetNumStoredMessages();
                for i in 0..n {
                    let mut len = 0usize;
                    let _ = iq.GetMessage(i, None, &mut len);
                    if len > 0 {
                        let mut buf = vec![0u8; len];
                        let msg = buf.as_mut_ptr().cast::<D3D12_MESSAGE>();
                        if iq.GetMessage(i, Some(msg), &mut len).is_ok() {
                            let m = &*msg;
                            let text = std::ffi::CStr::from_ptr(m.pDescription.cast()).to_string_lossy();
                            eprintln!("D3D12[{:?}]: {}", m.Severity, text);
                            assert!(
                                m.Severity != D3D12_MESSAGE_SEVERITY_ERROR
                                    && m.Severity != D3D12_MESSAGE_SEVERITY_CORRUPTION
                                    && m.Severity != D3D12_MESSAGE_SEVERITY_WARNING,
                                "D3D12 validation issue: {text}"
                            );
                        }
                    }
                }
            }
            assert_eq!(dev.GetDeviceRemovedReason(), Ok(()));
        }
    }
}
