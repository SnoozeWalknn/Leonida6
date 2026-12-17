//! An opt-in anisotropic filtering level forced on the samplers the title
//! makes (`CreateSampler` and `CreateSamplerX`), off by default: the
//! settings file's `texture_filtering` ([`configure`], before the title
//! runs), or `LARP_ANISO` where nothing configured it. Unset, empty, `off`
//! or `0`/`1`: the title's own filtering, the descriptor untouched. `2` to
//! `16`: that level.
//!
//! The title's own anisotropic samplers ask for 2x to 8x (its immediate
//! samplers, `pipeline::samplers::TITLE`), and trilinear ones for none, so
//! ground and roads at a glancing angle blur within a few metres.
//!
//! - A trilinear sampler (`MIN_MAG_MIP_LINEAR`) becomes `ANISOTROPIC` at the
//!   level.
//! - An anisotropic one keeps its filter and takes the level when the title's
//!   is lower.
//! - Kept as the title made them: comparison samplers (shadow maps), minimum
//!   and maximum reduction samplers, samplers whose LOD range is flat (no mip
//!   filter, or `min_lod >= max_lod`: nothing to filter across), and every
//!   other filter (point, bilinear with point mips, mixed): data and
//!   full-screen reads the title wants exact.
//!
//! Static samplers in root signatures (the immediate samplers of the title's
//! shaders) are not touched: a changed one makes every root signature that
//! holds it a new one, so every such pipeline compiles again. On an
//! RX 9060 XT both runs after that recompile (2026-12-15) removed the device
//! at world entry with a page fault in freed list scratch, and the next run
//! with them as the title made them did not.
//!
//! One INFO line logs the level; once, after 256 samplers or 30 s (checked
//! at each sampler and at the frame statistics' line, [`report`], as the title
//! makes most of its samplers at start), a second counts the samplers raised,
//! made anisotropic and kept, after which the enabled path is lock-free.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

/// The environment variable name.
pub(crate) const SWITCH: &str = "LARP_ANISO";

/// Samplers seen after which the summary is logged (or [`SUMMARY_AFTER`]).
const SUMMARY_SAMPLERS: u64 = 256;
const SUMMARY_AFTER: Duration = Duration::from_secs(30);

static SUMMARISED: AtomicBool = AtomicBool::new(false);

/// The level a value names: `None` for off or anything unreadable.
pub fn parse(value: &str) -> Option<u32> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("off") {
        return None;
    }
    let level = value.strip_suffix(['x', 'X']).unwrap_or(value).parse::<u32>().ok()?;
    (level >= 2).then(|| level.min(D3D12_MAX_MAXANISOTROPY))
}

/// The level the settings gave ([`configure`]); unset where none did.
static CONFIGURED: OnceLock<Option<u32>> = OnceLock::new();

/// Sets the level for this run (`None` off), before the title makes its
/// first sampler; a later call changes nothing.
pub fn configure(level: Option<u32>) {
    let _ = CONFIGURED.set(level.filter(|&l| l >= 2).map(|l| l.min(D3D12_MAX_MAXANISOTROPY)));
}

/// The level of this run, fixed at the first sampler.
static LEVEL: LazyLock<Option<u32>> = LazyLock::new(|| {
    CONFIGURED.get().copied().unwrap_or_else(|| std::env::var(SWITCH).ok().and_then(|v| parse(&v)))
});

/// What became of one sampler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// Trilinear, made anisotropic.
    Upgraded,
    /// Anisotropic below the level, raised to it.
    Raised,
    /// Anisotropic at or above the level already.
    Same,
    Comparison,
    Reduction,
    FlatLod,
    /// Any filter other than trilinear and anisotropic.
    OtherFilter,
}

/// `desc` filtered at `level`, or as it was when it is one of the kinds kept.
fn apply(mut desc: D3D12_SAMPLER_DESC, level: u32) -> (D3D12_SAMPLER_DESC, Verdict) {
    let filter = desc.Filter.0;
    let reduction = (filter >> 7) & 3;
    let verdict = if reduction == 1 || desc.ComparisonFunc != D3D12_COMPARISON_FUNC_NEVER {
        Verdict::Comparison
    } else if reduction != 0 {
        Verdict::Reduction
    } else if !(desc.MinLOD < desc.MaxLOD) {
        Verdict::FlatLod
    } else if desc.Filter == D3D12_FILTER_MIN_MAG_MIP_LINEAR {
        desc.Filter = D3D12_FILTER_ANISOTROPIC;
        desc.MaxAnisotropy = level;
        Verdict::Upgraded
    } else if desc.Filter == D3D12_FILTER_ANISOTROPIC {
        if desc.MaxAnisotropy < level {
            desc.MaxAnisotropy = level;
            Verdict::Raised
        } else {
            Verdict::Same
        }
    } else {
        Verdict::OtherFilter
    };
    (desc, verdict)
}

#[derive(Default)]
struct Stats {
    first: Option<Instant>,
    total: u64,
    upgraded: u64,
    raised: u64,
    same: u64,
    /// Comparison, reduction, flat LOD range, other filter.
    kept: [u64; 4],
    /// The title's levels of the anisotropic samplers it made: 1, 2, 4, 8, 16
    /// (each the bucket of levels up to it).
    title_levels: [u64; 5],
}

impl Stats {
    fn add(&mut self, title: &D3D12_SAMPLER_DESC, verdict: Verdict) {
        self.total += 1;
        if title.Filter == D3D12_FILTER_ANISOTROPIC {
            let bucket = match title.MaxAnisotropy {
                0..=1 => 0,
                2 => 1,
                3..=4 => 2,
                5..=8 => 3,
                _ => 4,
            };
            self.title_levels[bucket] += 1;
        }
        match verdict {
            Verdict::Upgraded => self.upgraded += 1,
            Verdict::Raised => self.raised += 1,
            Verdict::Same => self.same += 1,
            Verdict::Comparison => self.kept[0] += 1,
            Verdict::Reduction => self.kept[1] += 1,
            Verdict::FlatLod => self.kept[2] += 1,
            Verdict::OtherFilter => self.kept[3] += 1,
        }
    }

    fn summary(&self, level: u32) -> String {
        let [l1, l2, l4, l8, l16] = self.title_levels;
        format!(
            "LARP_ANISO={level}x: {} samplers; trilinear made anisotropic {}, anisotropic raised {}, already at the level {}; \
             the title's anisotropic levels: 1x {l1}, 2x {l2}, 4x {l4}, 8x {l8}, 16x {l16}; \
             kept: comparison {}, min/max {}, flat LOD range {}, other filter {}",
            self.total, self.upgraded, self.raised, self.same, self.kept[0], self.kept[1], self.kept[2], self.kept[3]
        )
    }
}

static STATS: LazyLock<Mutex<Stats>> = LazyLock::new(Mutex::default);

/// The sampler the title made, filtered at the switch's level. Off (the
/// default): `desc` as it came, at the cost of one `LazyLock` read.
pub(crate) fn adjust(desc: D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC {
    let Some(level) = *LEVEL else {
        return desc;
    };
    let (out, verdict) = apply(desc, level);
    if SUMMARISED.load(Relaxed) {
        return out;
    }
    let mut stats = STATS.lock().unwrap_or_else(|e| e.into_inner());
    if stats.first.is_none() {
        stats.first = Some(Instant::now());
        tracing::info!("{SWITCH}: trilinear and anisotropic samplers the title makes filtered at {level}x");
    }
    stats.add(&desc, verdict);
    summarise_if_due(&stats, level);
    out
}

/// Logs the summary once it is due and not yet logged.
fn summarise_if_due(stats: &Stats, level: u32) {
    if !SUMMARISED.load(Relaxed)
        && (stats.total >= SUMMARY_SAMPLERS || stats.first.is_some_and(|t| t.elapsed() >= SUMMARY_AFTER))
    {
        SUMMARISED.store(true, Relaxed);
        tracing::info!("{}", stats.summary(level));
    }
}

/// Logs the summary if it is due: called with the frame statistics, so a
/// title that makes fewer than 256 samplers, all at start, still gets it.
pub(crate) fn report() {
    let Some(level) = *LEVEL else {
        return;
    };
    if SUMMARISED.load(Relaxed) {
        return;
    }
    summarise_if_due(&STATS.lock().unwrap_or_else(|e| e.into_inner()), level);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A console sampler: trilinear, a full LOD range, then `words` changed.
    fn desc(words: impl FnOnce(&mut [u32; 27])) -> D3D12_SAMPLER_DESC {
        let mut w = [0u32; 27];
        w[1] = 1; // bilinear magnification
        w[2] = 1; // bilinear minification
        w[3] = 2; // linear mips
        w[10] = 1000.0f32.to_bits();
        words(&mut w);
        crate::sampler::console(&w)
    }

    #[test]
    fn the_switch_parses() {
        for off in ["", "off", "OFF", "0", "1", "1x", "nonsense", "-4", "4.5"] {
            assert_eq!(parse(off), None, "{off:?}");
        }
        assert_eq!(parse("2"), Some(2));
        assert_eq!(parse(" 8 "), Some(8));
        assert_eq!(parse("16x"), Some(16));
        assert_eq!(parse("16X"), Some(16));
        assert_eq!(parse("64"), Some(16));
    }

    #[test]
    fn trilinear_becomes_anisotropic_at_the_level() {
        let title = desc(|w| w[11] = (-0.5f32).to_bits());
        assert_eq!(title.Filter, D3D12_FILTER_MIN_MAG_MIP_LINEAR);
        let (out, v) = apply(title, 16);
        assert_eq!(v, Verdict::Upgraded);
        assert_eq!((out.Filter, out.MaxAnisotropy), (D3D12_FILTER_ANISOTROPIC, 16));
        // Everything else is as the title made it.
        let mut back = out;
        (back.Filter, back.MaxAnisotropy) = (title.Filter, title.MaxAnisotropy);
        assert_eq!(format!("{back:?}"), format!("{title:?}"));
    }

    #[test]
    fn anisotropic_is_raised_never_lowered() {
        let at = |n: u32| desc(|w| (w[1], w[2], w[13]) = (3, 3, n));
        assert_eq!(at(4).Filter, D3D12_FILTER_ANISOTROPIC);
        let (out, v) = apply(at(4), 16);
        assert_eq!((out.MaxAnisotropy, v), (16, Verdict::Raised));
        let (out, v) = apply(at(16), 8);
        assert_eq!((out.MaxAnisotropy, v), (16, Verdict::Same));
        let (out, v) = apply(at(8), 8);
        assert_eq!((out.MaxAnisotropy, v), (8, Verdict::Same));
    }

    #[test]
    fn the_kinds_kept_keep_the_titles_filter() {
        let kept = |d: D3D12_SAMPLER_DESC, why: Verdict| {
            let (out, v) = apply(d, 16);
            assert_eq!(v, why);
            assert_eq!(format!("{out:?}"), format!("{d:?}"));
        };
        // A shadow map's comparison sampler, trilinear or anisotropic.
        kept(desc(|w| w[16] = 4), Verdict::Comparison);
        kept(desc(|w| (w[1], w[2], w[13], w[16]) = (3, 3, 4, 2)), Verdict::Comparison);
        kept(desc(|w| w[5] = 1), Verdict::Reduction);
        kept(desc(|w| w[5] = 2), Verdict::Reduction);
        kept(desc(|w| w[3] = 0), Verdict::FlatLod);
        kept(desc(|w| (w[9], w[10]) = (3.0f32.to_bits(), 3.0f32.to_bits())), Verdict::FlatLod);
        // Point, bilinear with point mips, mixed point/linear.
        kept(desc(|w| (w[1], w[2], w[3]) = (0, 0, 1)), Verdict::OtherFilter);
        kept(desc(|w| w[3] = 1), Verdict::OtherFilter);
        kept(desc(|w| w[1] = 0), Verdict::OtherFilter);
    }

    #[test]
    fn the_summary_counts_and_buckets_the_titles_levels() {
        let mut s = Stats::default();
        for (d, v) in [
            (desc(|_| {}), Verdict::Upgraded),
            (desc(|w| (w[1], w[2], w[13]) = (3, 3, 2)), Verdict::Raised),
            (desc(|w| (w[1], w[2], w[13]) = (3, 3, 4)), Verdict::Raised),
            (desc(|w| (w[1], w[2], w[13]) = (3, 3, 8)), Verdict::Raised),
            (desc(|w| (w[1], w[2], w[13]) = (3, 3, 16)), Verdict::Same),
            (desc(|w| w[16] = 4), Verdict::Comparison),
            (desc(|w| w[3] = 1), Verdict::OtherFilter),
        ] {
            s.add(&d, v);
        }
        assert_eq!(s.title_levels, [0, 1, 1, 1, 1]);
        assert_eq!((s.total, s.upgraded, s.raised, s.same, s.kept), (7, 1, 3, 1, [1, 0, 0, 1]));
        let line = s.summary(16);
        assert!(line.contains("7 samplers") && line.contains("made anisotropic 1") && line.contains("8x 1"), "{line}");
    }
}
