//! Post-process one isolated raw capture. No access to persisted calibration.
use super::*;
use jc2_transport::trial::StudyFrame;
use serde_json::{Value, json};

pub const PLAN: [(u64, &str); 7] = [
    (15, "05 baseline • Place both flat, sticks up"),
    (25, "05 gyro • Leave both still"),
    (55, "Rotate both slowly through all orientations"),
    (70, "Put both back flat, sticks up, and leave still"),
    (80, "Native gyro • Keep both still"),
    (85, "05 recovery • Keep both still"),
    (90, "Native recovery • Keep both still"),
];
pub fn prompt(sec: u64) -> String {
    match PLAN.iter().find(|(end, _)| sec < *end) {
        Some((end, msg)) => format!("{sec:02}/90 s   {msg}   ({} s)", end - sec),
        None => "Restoring radios and saving results…".into(),
    }
}

fn axes(b: &[u8], offset: usize) -> [i16; 3] {
    std::array::from_fn(|i| {
        let j = offset + 2 * i;
        i16::from_le_bytes([b[j], b[j + 1]])
    })
}

// Host-time weighted stationary candidate, nominal 05 ranges only.
pub(super) fn rest(frames: &[&StudyFrame]) -> Option<[f64; 3]> {
    let mut a = [0.; 6];
    let mut squares = [0.; 6];
    let mut total = 0.;
    for pair in frames.windows(2) {
        let dt = pair[1].us.checked_sub(pair[0].us)?;
        if dt > 100_000 {
            return None;
        }
        let b = &pair[0].bytes;
        let g = axes(b, 54).map(|v| v as f64 * 2000. / 32767.);
        let acc = axes(b, 48).map(|v| v as f64 * 9.80665 / 4096.);
        let norm = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm(g) > 4. || !(9.1..=10.5).contains(&norm(acc)) {
            return None;
        }
        for (i, x) in g.into_iter().chain(acc).enumerate() {
            a[i] += x * dt as f64;
            squares[i] += x * x * dt as f64;
        }
        total += dt as f64;
    }
    if total < 2_500_000. || frames.len() < 100 {
        return None;
    }
    for i in 0..6 {
        a[i] /= total;
        if squares[i] / total - a[i] * a[i] > if i < 3 { 0.35 * 0.35 } else { 0.01 } {
            return None;
        }
    }
    Some([a[0], a[1], a[2]])
}

fn native(frames: &[&StudyFrame], side: Side, cfg: MotionConfig) -> Option<[f64; 3]> {
    let mut decoder = Decoder::new(cfg).ok()?;
    let mut window = jc2_codec::RestWindow::default();
    for f in frames {
        let packet = RawReport {
            adapter_id: jc2_core::AdapterId("trial".into()),
            controller_id: ControllerId("trial".into()),
            side,
            format: ReportFormat::RawGatt,
            received_micros: f.us,
            bytes: f.bytes.clone(),
        };
        if let Some(m) = decoder.decode(&packet).ok().and_then(|d| d.motion) {
            for s in &m.samples {
                window.push(s);
                if let Some(v) = window.estimate() {
                    return Some(v.map(f64::to_degrees));
                }
            }
        } else {
            window = Default::default();
        }
    }
    None
}

pub fn analyze(frames: &[StudyFrame], epoch: u64, side: Side, config: MotionConfig) -> Value {
    use std::fmt::Write;
    let mut raw = Vec::with_capacity(frames.len());
    let mut phases = vec![];
    let mut bins = [[0usize; 2]; 90];
    let mut valid = vec![];
    let mut bad = 0;
    for f in frames {
        let id = if f.common {
            5
        } else if side == Side::Left {
            7
        } else {
            8
        };
        let mut row = format!("{} {id:02x} ", f.us);
        for byte in &f.bytes {
            write!(row, "{byte:02x}").unwrap();
        }
        raw.push(row);
        if f.bytes.len() != 63 && !(f.common && f.bytes.len() == 60) {
            bad += 1;
            continue;
        }
        if epoch == 0 || epoch == u64::MAX || f.us < epoch {
            continue;
        }
        let sec = ((f.us - epoch) / 1_000_000) as usize;
        if sec < 90 {
            bins[sec][usize::from(f.common)] += 1;
            valid.push((sec, f));
        }
    }
    let mut begin = 0;
    let mut estimates = [None; 3];
    let mut drift = None;
    let mut fit = None;
    let mut streams = true;
    for (i, (end, name)) in PLAN.iter().enumerate() {
        let end = *end as usize;
        let common = !matches!(i, 4 | 6);
        let block: Vec<_> = valid
            .iter()
            .filter_map(|&(s, f)| ((begin..end).contains(&s) && f.common == common).then_some(f))
            .collect();
        let mut mag = vec![];
        let mut valid_mag = 0;
        let mut gyro_changes = 0;
        let mut last = None;
        let mut counter_changes = 0;
        for f in &block {
            if common {
                if let Some(x) = magnetic::xyz(&f.bytes) {
                    valid_mag += 1;
                    if mag.last() != Some(&x) {
                        mag.push(x);
                    }
                }
                let g = axes(&f.bytes, 54);
                if last.replace(g).is_some_and(|old| old != g) {
                    gyro_changes += 1;
                }
            }
        }
        for pair in block.windows(2) {
            let n = if common { 4 } else { 1 };
            if pair[0].bytes[..n] != pair[1].bytes[..n] {
                counter_changes += 1;
            }
        }
        let live = bins[begin + 1..end]
            .iter()
            .all(|b| b[usize::from(common)] > 0)
            && counter_changes > 1;
        streams &= live;
        let max_gap = block.windows(2).map(|p| p[1].us - p[0].us).max();
        phases.push(json!({"name":name,"from":begin,"to":end,"common":common,"observed":live,
            "hz":block.len() as f64/(end-begin) as f64,"max_gap_us":max_gap,"counter_changes":counter_changes,
            "valid_mag":valid_mag,"mag_changes":mag.len().saturating_sub(1),"gyro_changes_05":gyro_changes}));
        if i == 2 && mag.len() >= 120 {
            fit = magnetic::fit(&mag);
        }
        if live && matches!(i, 1 | 3 | 4) {
            let trimmed: Vec<_> = block
                .into_iter()
                .filter(|f| {
                    let t = (f.us - epoch) / 1_000_000;
                    t >= (begin + 2) as u64 && t < (end - 1) as u64
                })
                .collect();
            match i {
                1 => estimates[0] = rest(&trimmed),
                3 => {
                    estimates[1] = rest(&trimmed);
                    if let (Some(reference), Some(rate)) = (estimates[0], estimates[1]) {
                        let seconds = (trimmed.last().unwrap().us - trimmed[0].us) as f64 / 1e6;
                        let residual: [f64; 3] =
                            std::array::from_fn(|k| (rate[k] - reference[k]) * seconds);
                        drift =
                            Some(json!({"seconds":seconds,"integrated_device_axes_deg":residual}));
                    }
                }
                _ => estimates[2] = native(&trimmed, side, config.clone()),
            }
        }
        begin = end;
    }
    let diff = |a: Option<[f64; 3]>, b: Option<[f64; 3]>| {
        a.zip(b)
            .map(|(x, y)| std::array::from_fn::<_, 3, _>(|i| y[i] - x[i]))
    };
    json!({"streams_observed":streams,"decoder":DECODER_REVISION,"native_config":config,
        "common_gyro_dps_per_count_assumed":2000./32767.,"common_accel_counts_per_g_assumed":4096,
        "before_05_dps":estimates[0],"after_05_dps":estimates[1],"native_dps":estimates[2],
        "after_minus_before_dps":diff(estimates[0],estimates[1]),"native_minus_after_dps":diff(estimates[1],estimates[2]),
        "post_rest_residual":drift,"magnetic_candidate":fit,"phases":phases,"counts_per_sec_native_common":bins.as_slice(),
        "invalid_lengths":bad,"raw_gatt_us_id_hex":raw})
}

#[test]
fn motion_capture_separates_streams_and_rejects_missing_rest() {
    let mut frames = vec![];
    for t in 0..9000 {
        let mut bytes = vec![0; 63];
        bytes[0] = t as u8;
        bytes[53] = 16;
        bytes[54] = if t < 2500 { 1 } else { 3 };
        frames.push(StudyFrame {
            us: 10_000 * t + 100,
            common: t < 7000 || (8000..8500).contains(&t),
            bytes,
        });
    }
    let report = analyze(&frames, 100, Side::Right, MotionConfig::default());
    assert_eq!(report["streams_observed"], true);
    assert_eq!(report["phases"][4]["hz"], 100.);
    assert_eq!(report["counts_per_sec_native_common"][80], json!([0, 100]));
    assert!(
        report["raw_gatt_us_id_hex"][5]
            .as_str()
            .unwrap()
            .starts_with("50100 05 05")
    );
    assert!((report["after_minus_before_dps"][0].as_f64().unwrap() - 4000. / 32767.).abs() < 1e-8);
    assert!(report["magnetic_candidate"].is_null());
    assert!(
        !analyze(&[], 0, Side::Left, MotionConfig::default())["streams_observed"]
            .as_bool()
            .unwrap()
    );
    assert!(report["post_rest_residual"]["seconds"].as_f64().unwrap() > 11.);
    assert!(prompt(25).contains("Rotate"));
    assert!(prompt(55).contains("flat"));
    assert!(prompt(90).contains("Restoring"));
}
