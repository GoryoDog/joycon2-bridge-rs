// SPDX-License-Identifier: GPL-3.0-only
//! Integrated 03 candidate for right P0 at 800 Hz (report-evidence.md).
//! This is a reproducibility check on two received endpoints. No candidate
//! replaces measured wire values or becomes a new input sample.

use crate::ConfigurationOrigin;
use serde::{Deserialize, Serialize};

const EXPONENTS: [u32; 3] = [31, 30, 30];
const LENGTH_TOLERANCE: f64 = 1e-7;
const SEARCH_BUDGET: u32 = 8192;

/// An internal binary32 quaternion. Preserve all four values across steps,
/// including their sign and rounding error, instead of decoding each output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct P0State([f32; 4]);

impl P0State {
    /// Accept a starting witness within the study's norm tolerance.
    pub fn new(wxyz: [f32; 4]) -> Option<Self> {
        let squared = wxyz.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>();
        ((squared.sqrt() - 1.0).abs() <= LENGTH_TOLERANCE).then_some(Self(wxyz))
    }

    pub fn wxyz(self) -> [f32; 4] {
        self.0
    }

    /// One candidate 800 Hz tick, using raw integer hypotheses on all axes.
    pub fn step(&mut self, counts: [i16; 3]) {
        self.apply(increment(counts));
    }

    fn apply(&mut self, [a, b, c, e]: [f32; 4]) {
        let [w, x, y, z] = self.0;
        // The discovery hinges on this exact order of fused operations.
        let w1 = (-z).mul_add(e, (-y).mul_add(c, w.mul_add(a, -x * b)));
        let x1 = (-z).mul_add(c, y.mul_add(e, w.mul_add(b, x * a)));
        let y1 = (-x).mul_add(e, z.mul_add(b, w.mul_add(c, y * a)));
        let z1 = (-y).mul_add(b, x.mul_add(c, w.mul_add(e, z * a)));
        let s = w1.mul_add(w1, z1.mul_add(z1, x1.mul_add(x1, y1 * y1)));
        let h = 1.5 - 0.5 * s;
        self.0 = [w1 * h, x1 * h, y1 * h, z1 * h];
    }

    /// Selector followed by the three unsigned codes. A ratio that rounds up
    /// to the exclusive upper bound cannot be represented at the wire width.
    pub fn code(self) -> Option<[u32; 4]> {
        let q = self.0;
        let largest = (1..4).fold(0, |j, i| if q[i].abs() > q[j].abs() { i } else { j });
        let mut fields = [largest as u32, 0, 0, 0];
        for (i, k) in EXPONENTS.into_iter().enumerate() {
            let value = ratio(q[(largest + i + 1) % 4], q[largest], k);
            if value >= 2u64 << k {
                return None;
            }
            fields[i + 1] = value as u32;
        }
        Some(fields)
    }
}

fn ratio(u: f32, d: f32, k: u32) -> u64 {
    // Direct division is intentional. Multiplication by a rounded reciprocal
    // is distinguishable with the study's 96-bit comparison.
    ((1.0 + u / d) * (1u32 << k) as f32) as u64
}

fn increment(counts: [i16; 3]) -> [f32; 4] {
    let [x, y, z] = counts.map(|n| f32::from(n) * f32::from_bits(0x3a8b_7d79) * (1.0 / 800.0));
    let r = (x * x + y * y + z * z).sqrt();
    let half = f64::from(r) * 0.5;
    let scale = if r == 0.0 { 0.5 } else { half.sin() as f32 / r };
    [half.cos() as f32, x * scale, y * scale, z * scale]
}

/// Bounded diagnostics for a single P0 pair. A match is one witness only.
/// An incomplete negative result is inconclusive. Even an exhaustive miss
/// addresses only the nearest-count hypothesis and this particular recurrence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct P0Analysis {
    /// Every comparison uses 800 Hz. Retain whether this link reported it.
    pub configuration_origin: ConfigurationOrigin,
    pub matched: bool,
    pub search_complete: bool,
    pub counts_candidate: Option<[i16; 3]>,
    pub states_tested: u32,
    pub starting_state_wxyz: Option<[f32; 4]>,
}

// The 96 quaternion bits are byte-aligned immediately after the P0 header.
pub(crate) fn wire_code(payload: &[u8]) -> [u32; 4] {
    let mut bytes = [0; 16];
    bytes[..12].copy_from_slice(&payload[4..16]);
    let word = u128::from_le_bytes(bytes);
    [
        (word & 3) as u32,
        (word >> 2) as u32,
        ((word >> 34) & 0x7fff_ffff) as u32,
        (word >> 65) as u32,
    ]
}

// Float keys increase monotonically over [-D,D], including both signed zeros.
fn key(value: f32) -> u32 {
    if value.is_sign_negative() {
        !value.to_bits()
    } else {
        value.to_bits() ^ (1 << 31)
    }
}
fn float(key: u32) -> f32 {
    f32::from_bits(if key < 1 << 31 { !key } else { key ^ (1 << 31) })
}

#[derive(Clone, Copy)]
struct Axis {
    lo: u32,
    hi: u32, // exclusive
    center: u32,
}

impl Axis {
    fn candidates(d: f32, code: u32, k: u32, earlier: bool) -> Option<Self> {
        // An earlier component with the same absolute value would have won
        // the selector tie, so exclude both equal-magnitude endpoints.
        let lower_bound = |threshold: u64| {
            let mut lo = key(-d) + u32::from(earlier);
            let mut hi = key(d) + u32::from(!earlier);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if ratio(float(mid), d, k) < threshold {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            lo
        };
        let lo = lower_bound(u64::from(code));
        let hi = lower_bound(u64::from(code) + 1);
        if lo == hi {
            return None;
        }
        let center = key((mid_ratio(code, k) * f64::from(d)) as f32).clamp(lo, hi - 1);
        Some(Self { lo, hi, center })
    }

    // Enumerate from the closest value to the decoded center, then alternate
    // sides until only one side has further representable values.
    fn at(self, index: u32) -> f32 {
        let left = self.center - self.lo;
        let right = self.hi - 1 - self.center;
        let common = left.min(right);
        let bits = if index <= 2 * common {
            if index.is_multiple_of(2) {
                self.center + index / 2
            } else {
                self.center - index.div_ceil(2)
            }
        } else if left > right {
            self.center - (index - common)
        } else {
            self.center + (index - common)
        };
        float(bits)
    }
}

fn mid_ratio(code: u32, k: u32) -> f64 {
    f64::from(code) / f64::from(1u32 << k) - 1.0
}

struct Candidates {
    d: f32,
    axes: [Axis; 3],
}

impl Candidates {
    fn at(&self, selector: usize, index: u32) -> Option<[f32; 4]> {
        // A prime stride larger than every axis width permutes the mixed-radix
        // space bijectively. This distributes a capped search over all three
        // axes, including when a single near-zero component has many aliases.
        let mut position = u64::from(index) * 4_294_967_311;
        let mut remaining = index;
        let mut q = [self.d; 4];
        for (i, axis) in self.axes.iter().enumerate() {
            let width = axis.hi - axis.lo;
            q[(selector + i + 1) % 4] = axis.at((position % u64::from(width)) as u32);
            position /= u64::from(width);
            remaining /= width;
        }
        (remaining == 0).then_some(q)
    }
}

fn candidates([selector, x, y, z]: [u32; 4]) -> Vec<Candidates> {
    let mut min_squared = 1.0;
    let mut max_squared = 1.0;
    for (code, k) in [x, y, z].into_iter().zip(EXPONENTS) {
        let center = mid_ratio(code, k).abs();
        let radius = 2f64.powi(-22) + 1.0 / f64::from(1u32 << k);
        min_squared += (center - radius).max(0.0).powi(2);
        max_squared += (center + radius).powi(2);
    }
    // D is positive by sign symmetry. Round the bounds outward before the
    // exact norm test. These narrow bounds give only a few dozen D values.
    let lo = (((1.0 - LENGTH_TOLERANCE) / max_squared.sqrt()) as f32).next_down();
    let hi = (((1.0 + LENGTH_TOLERANCE) / min_squared.sqrt()) as f32).next_up();
    (lo.to_bits()..=hi.to_bits())
        .filter_map(|bits| {
            let d = f32::from_bits(bits);
            Some(Candidates {
                d,
                axes: [
                    Axis::candidates(d, x, 31, selector == 3)?,
                    Axis::candidates(d, y, 30, selector >= 2)?,
                    Axis::candidates(d, z, 30, selector >= 1)?,
                ],
            })
        })
        .collect()
}

pub(crate) fn analyze(
    first: [u32; 4],
    last: [u32; 4],
    rotation: [f64; 3],
    configuration_origin: ConfigurationOrigin,
) -> Option<P0Analysis> {
    let estimate =
        rotation.map(|v| (v * (800.0 * 16.4 * 180.0 / std::f64::consts::PI)).round_ties_even());
    if estimate
        .iter()
        .any(|&n| !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&n))
    {
        return None;
    }
    let counts = estimate.map(|n| n as i16);
    let delta = increment(counts);
    let mut result = P0Analysis {
        configuration_origin,
        matched: false,
        search_complete: false,
        counts_candidate: Some(counts),
        states_tested: 0,
        starting_state_wxyz: None,
    };
    let starts = candidates(first);
    // Round-robin D values before spending the budget on nearly-zero axes
    // that can admit billions of binary32 representations of the same code.
    for index in 0..=SEARCH_BUDGET {
        let mut exhausted = true;
        for start in &starts {
            let Some(q) = start.at(first[0] as usize, index) else {
                continue;
            };
            exhausted = false;
            if result.states_tested == SEARCH_BUDGET {
                return Some(result);
            }
            result.states_tested += 1;
            let Some(mut state) = P0State::new(q) else {
                continue;
            };
            if state.code() != Some(first) {
                continue;
            }
            state.apply(delta);
            if state.code() == Some(last) {
                result.matched = true;
                result.starting_state_wxyz = Some(q);
                return Some(result);
            }
        }
        if exhausted {
            result.search_complete = true;
            break;
        }
    }
    Some(result)
}
