//! Common characteristic only. Fit hard-iron offsets and independent axis gains
//! in sensor counts. No absolute field unit, north or gyro correction is inferred.
use jc2_core::MagneticCalibration;

pub(super) fn xyz(bytes: &[u8]) -> Option<[i16; 3]> {
    // The GATT characteristic supplies framing. Never strip a coincidental 05.
    if !matches!(bytes.len(), 60 | 63) {
        return None;
    }
    let v = std::array::from_fn(|i| i16::from_le_bytes([bytes[25 + i * 2], bytes[26 + i * 2]]));
    (v != [0; 3] && v.iter().all(|n| n.unsigned_abs() < 32767)).then_some(v)
}
fn norm(v: [f64; 3]) -> f64 {
    v.iter().map(|n| n * n).sum::<f64>().sqrt()
}

pub(super) struct Sweep {
    pub started: u64,
    last: u64,
    samples: Vec<[i16; 3]>,
}
impl Sweep {
    pub fn start(now: u64) -> Self {
        Self {
            started: now,
            last: now,
            samples: Vec::new(),
        }
    }
    pub fn count(&self) -> usize {
        self.samples.len()
    }
    pub(super) fn spans(&self) -> [u16; 3] {
        std::array::from_fn(|i| {
            let mut axis = self.samples.iter().map(|p| p[i]);
            let Some(first) = axis.next() else { return 0 };
            let (lo, hi) = axis.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi.abs_diff(lo)
        })
    }
    pub(super) fn collect(&mut self, now: u64, v: [i16; 3]) -> bool {
        if now.saturating_sub(self.last) < 15_000
            || self.samples.last() == Some(&v)
            || self.count() >= 4700
        {
            return false;
        }
        self.last = now;
        self.samples.push(v);
        true
    }
    pub fn push(&mut self, now: u64, v: [i16; 3]) -> Option<MagneticCalibration> {
        if !self.collect(now, v) {
            return None;
        }
        if self.count() < 120 || !self.count().is_multiple_of(20) || now - self.started < 4_000_000
        {
            return None;
        }
        fit(&self.samples)
    }
}

// Least squares, diagonal ellipsoid on centered/scaled data. Reserve every
// fifth observation for validation and reject poorly conditioned solutions.
fn solve(samples: &[[i16; 3]], weight: impl Fn(usize) -> f64) -> Option<MagneticCalibration> {
    if samples.len() < 120 {
        return None;
    }
    let mut lo = [i16::MAX; 3];
    let mut hi = [i16::MIN; 3];
    for (n, p) in samples.iter().enumerate() {
        if weight(n) == 0. {
            continue;
        }
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let origin: [f64; 3] = std::array::from_fn(|i| (hi[i] as f64 + lo[i] as f64) * 0.5);
    let span: [f64; 3] = std::array::from_fn(|i| (hi[i] as f64 - lo[i] as f64) * 0.5);
    if span.iter().any(|x| *x < 16.0) {
        return None;
    }
    let mut a = [[0f64; 7]; 6];
    for (n, p) in samples.iter().enumerate() {
        let w = weight(n);
        if w == 0. {
            continue;
        }
        let [x, y, z] = std::array::from_fn(|i| (p[i] as f64 - origin[i]) / span[i]);
        let r = [x * x, y * y, z * z, x, y, z, 1.0];
        for (i, row) in a.iter_mut().enumerate() {
            for (b, c) in row.iter_mut().zip(r) {
                *b += r[i] * c * w;
            }
        }
    }
    for i in 0..6 {
        let best = (i..6).max_by(|&j, &k| a[j][i].abs().total_cmp(&a[k][i].abs()))?;
        a.swap(i, best);
        let d = a[i][i];
        if d.abs() < 1e-6 * samples.len() as f64 {
            return None;
        }
        let pivot = a[i].map(|v| v / d);
        a[i] = pivot;
        for (j, row) in a.iter_mut().enumerate() {
            if j == i {
                continue;
            }
            let q = row[i];
            for (v, p) in row.iter_mut().zip(pivot) {
                *v -= q * p;
            }
        }
    }
    let b = a.map(|row| row[6]);
    if b[..3].iter().any(|x| *x <= 0.0) {
        return None;
    }
    let c: [f64; 3] = std::array::from_fn(|i| -b[i + 3] / (2.0 * b[i]));
    let k = 1.0 + (0..3).map(|i| b[i] * c[i] * c[i]).sum::<f64>();
    let model = MagneticCalibration {
        center: std::array::from_fn(|i| origin[i] + c[i] * span[i]),
        radius: std::array::from_fn(|i| span[i] * (k / b[i]).sqrt()),
        rms: 0.0,
    };
    let max = model.radius.into_iter().fold(0f64, f64::max);
    if !model.valid() || model.radius.iter().any(|v| *v * 2.5 < max) {
        return None;
    }
    Some(model)
}

pub(super) fn fit(samples: &[[i16; 3]]) -> Option<MagneticCalibration> {
    let mut model = solve(samples, |n| f64::from(n % 5 != 0))?;
    let mut coverage = [0; 8];
    let mut extremes = [0; 6];
    let mut sum = 0.0;
    for (n, p) in samples.iter().enumerate() {
        let v = model.correct(*p);
        let error = (norm(v) - 1.0).abs();
        if error > 0.20 {
            return None;
        }
        if n % 5 == 0 {
            sum += error * error;
        }
        let mut octant = 0;
        for (i, t) in v.into_iter().enumerate() {
            let sign = usize::from(t > 0.0);
            octant |= sign << i;
            if t.abs() > 0.8 {
                extremes[2 * i + sign] += 1;
            }
        }
        coverage[octant] += 1;
    }
    model.rms = (sum / samples.len().div_ceil(5) as f64).sqrt();
    (model.valid() && coverage.iter().all(|n| *n >= 3) && extremes.iter().all(|n| *n >= 3))
        .then_some(model)
}

// Diagnostic only. Do not allow a trimmed fit to overwrite manual or learned data.
#[derive(serde::Serialize, Debug)]
pub(super) struct RobustCandidate {
    pub model: MagneticCalibration,
    retained: usize,
    total: usize,
    validation_retained: usize,
    validation_total: usize,
    validation_all_rms: f64,
    octants: [usize; 8],
}

impl Sweep {
    pub(super) fn strict(&self) -> Option<MagneticCalibration> {
        fit(&self.samples)
    }
    pub(super) fn robust_result(&self) -> Result<RobustCandidate, &'static str> {
        let samples = &self.samples;
        if samples.len() < 1200 || self.last.saturating_sub(self.started) < 20_000_000 {
            return Err("too_few_samples_or_short_sweep");
        }
        // Reserve blocks of 30 samples, not scattered neighboring duplicates.
        let validation = |i: usize| (i / 30) % 5 == 4;
        let mut weights: Vec<_> = (0..samples.len())
            .map(|i| f64::from(!validation(i)))
            .collect();
        let mut model = solve(samples, |i| weights[i]).ok_or("degenerate_axes")?;
        for _ in 0..6 {
            for (i, &p) in samples.iter().enumerate() {
                if !validation(i) {
                    let d = (norm(model.correct(p)) - 1.) / 0.20;
                    weights[i] = (1. - d * d).max(0.).powi(2);
                }
            }
            model = solve(samples, |i| weights[i]).ok_or("degenerate_axes")?;
        }
        let mut octants = [0usize; 8];
        let mut extremes = [0usize; 6];
        let mut retained = 0;
        let mut validation_retained = 0;
        let mut validation_total = 0;
        let mut sum = 0.;
        let mut all = 0.;
        for (i, &p) in samples.iter().enumerate() {
            let v = model.correct(p);
            let error = (norm(v) - 1.).abs();
            if validation(i) {
                validation_total += 1;
                all += error * error;
            }
            if error > 0.15 {
                continue;
            }
            retained += 1;
            if validation(i) {
                validation_retained += 1;
                sum += error * error;
            }
            let mut octant = 0;
            for (j, t) in v.into_iter().enumerate() {
                let sign = usize::from(t > 0.);
                octant |= sign << j;
                if t.abs() > 0.8 {
                    extremes[2 * j + sign] += 1;
                }
            }
            octants[octant] += 1;
        }
        if retained * 5 < samples.len() * 4 || validation_retained * 5 < validation_total * 4 {
            return Err("too_many_outliers");
        }
        if octants.iter().chain(&extremes).any(|&n| n < 8) {
            return Err("incomplete_orientation_coverage");
        }
        model.rms = (sum / validation_retained as f64).sqrt();
        let validation_all_rms = (all / validation_total as f64).sqrt();
        if !model.valid() || validation_all_rms > 0.20 {
            return Err("validation_error");
        }
        Ok(RobustCandidate {
            model,
            retained,
            total: samples.len(),
            validation_retained,
            validation_total,
            validation_all_rms,
            octants,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn robust_blocks_handle_transient_disturbance_but_reject_widespread_errors() {
        let mut sweep = Sweep::start(0);
        for i in 0..2400 {
            let z = ((i * 37) % 2400) as f64 / 1200. - 1.;
            let (s, c) = (i as f64 * 2.39996323).sin_cos();
            let r = (1. - z * z).sqrt();
            let k = if i % 17 < 2 { 0.5 } else { 1. };
            sweep.collect(
                (i + 1) * 20000,
                [
                    20. + k * 200. * r * c,
                    50. + k * 210. * r * s,
                    -30. + k * 231. * z,
                ]
                .map(|x| x.round() as i16),
            );
        }
        assert!(sweep.strict().is_none());
        let result = sweep.robust_result().unwrap();
        assert!(result.retained < result.total && result.model.rms < 0.01);
        assert!(result.validation_all_rms > 0.1);
        for (i, p) in sweep.samples.iter_mut().enumerate() {
            if i % 3 == 0 {
                *p = [21, 51, -31];
            }
        }
        assert!(sweep.robust_result().is_err());
    }
    #[test]
    fn common_payload_is_not_an_id_prefixed_control_report() {
        let mut data = [0; 63];
        data[0] = 5;
        assert_eq!(xyz(&data), None);
        data[25..31].copy_from_slice(&[0x3c, 1, 0xc4, 1, 0xf3, 0xfd]);
        assert_eq!(xyz(&data), Some([316, 452, -525]));
        assert_eq!(xyz(&data[..31]), None);
        assert_eq!(xyz(&[0; 64]), None);
    }
    #[test]
    fn swept_ellipsoid_recovers_offset_and_rejects_partial_or_disturbed_data() {
        let mut job = Sweep::start(0);
        let mut fitted = None;
        for n in 0..360 {
            let z = 2.0 * (n as f64 + 0.5) / 360.0 - 1.0;
            let r = (1.0 - z * z).sqrt();
            let (s, c) = (n as f64 * 2.39996323).sin_cos();
            let p = [
                50.0 + 240.0 * r * c,
                -120.0 + 320.0 * r * s,
                28.0 + 295.0 * z,
            ]
            .map(|x| x.round() as i16);
            fitted = job.push((n + 1) * 20000, p);
        }
        let m = fitted.unwrap();
        for (a, b) in m.center.into_iter().zip([50., -120., 28.]) {
            assert!((a - b).abs() < 1.0);
        }
        assert!(m.rms < 0.005);
        assert!(fit(&job.samples[..140]).is_none());
        job.samples[30] = [1500, 1200, -40];
        assert!(fit(&job.samples).is_none());
        assert!(fit(&[[45, 120, 90]; 120]).is_none());
    }
}
