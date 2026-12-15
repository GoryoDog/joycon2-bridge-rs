// SPDX-License-Identifier: GPL-3.0-only
//! Private quiet-window comparison. Input columns and interpretation are in
//! docs/research/accuracy.md. The output contains aggregate statistics only.

use jc2_codec::{MotionSample, RestWindow};
use std::{
    collections::BTreeMap,
    error::Error,
    io::{self, BufRead},
};

type Vector = [f64; 3];

#[derive(Default)]
struct Mean {
    sum: Vector,
    weight: f64,
}

impl Mean {
    fn add(&mut self, xyz: Vector, weight: f64) {
        for (s, value) in self.sum.iter_mut().zip(xyz) {
            *s += value * weight;
        }
        self.weight += weight;
    }

    fn value(&self) -> Vector {
        assert!(self.weight > 0.0);
        self.sum.map(|s| s / self.weight)
    }
}

#[derive(Default)]
struct Window {
    end: u64,
    first_two: Mean,
    first_three: Mean,
    rest: RestWindow,
    whole: Mean,
    suffix: Mean,
}

impl Window {
    fn add(&mut self, dt: f64, rate: Vector, acceleration: Vector) {
        let ticks = (dt * 800.).round() as u16;
        assert!(ticks > 0 && (dt * 800. - f64::from(ticks)).abs() < 1e-8);
        self.end += u64::from(ticks);
        self.whole.add(rate, dt);
        if self.end <= 1600 {
            self.first_two.add(rate, 1.);
        }
        if self.end > 2400 {
            self.suffix.add(rate, dt);
            return;
        }
        self.first_three.add(rate, 1.);
        // Only interval lengths, rates and accelerations survive in this
        // export. Simulate contiguous ticks and ideal host delivery.
        self.rest.push(&MotionSample {
            index: 0,
            end_tick: (self.end % 4096) as u16,
            unwrapped_end_tick: self.end,
            tick_epoch: 0,
            encoded_gyro_interval_ticks: ticks,
            effective_gyro_interval_ticks: ticks,
            accel_interval_ticks: ticks,
            codec_interval_seconds: dt,
            sample_time_host_micros: None,
            arrival_time_host_micros: self.end * 1250,
            gyro_valid: true,
            recovered_gap: false,
            interval_aliased_possible: false,
            wire_orientation_wxyz: [1., 0., 0., 0.],
            accel_start_orientation_wxyz: None,
            rotation_delta_rad: None,
            angular_velocity_rad_s: Some(rate),
            calibrated_angular_velocity_rad_s: None,
            acceleration_m_s2: acceleration,
        });
    }
}

fn error_squared(proxy: Vector, bias: Vector) -> f64 {
    proxy
        .into_iter()
        .zip(bias)
        .map(|(x, b)| (x - b).to_degrees().powi(2))
        .sum()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut windows = BTreeMap::new();
    let mut reference = None;
    let mut rows = 0;
    for line in io::stdin().lock().lines() {
        let values = line?
            .split_ascii_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()?;
        let [id, log, dt, x, y, z, ax, ay, az, bx, by, bz] = values[..] else {
            return Err("expected 12 columns".into());
        };
        assert!(values.iter().all(|x| x.is_finite()));
        assert!(id >= 0. && id.fract() == 0. && log >= 0. && log.fract() == 0.);
        assert_eq!(*reference.get_or_insert([bx, by, bz]), [bx, by, bz]);
        let evaluation = log >= 2.;
        rows += usize::from(evaluation);
        windows
            .entry((evaluation, id as u32))
            .or_insert_with(Window::default)
            .add(dt, [x, y, z], [ax, ay, az]);
    }
    let prior = reference.ok_or("empty input")?;
    let mut manual_reference = None;
    let mut training = [Mean::default(), Mean::default()];
    let mut suffix = [0.; 5];
    let mut whole = [0.; 4];
    let (mut count, mut wins, mut auto, mut seconds) = (0, 0, 0, 0.);
    for ((evaluation, _), w) in windows {
        let old = w.first_two.value();
        let weighted = w.rest.estimate().ok_or("manual estimate rejected")?;
        if !evaluation {
            manual_reference.get_or_insert(weighted);
            training[0].add(old, 1.);
            training[1].add(weighted, 1.);
            continue;
        }
        count += 1;
        seconds += w.whole.weight;
        auto += usize::from(
            w.rest
                .automatic(manual_reference.ok_or("missing reference window")?)
                == Some(weighted),
        );
        let errors = [[0.; 3], prior, old, w.first_three.value(), weighted]
            .map(|b| error_squared(w.suffix.value(), b));
        wins += usize::from(errors[4] < errors[2]);
        for (sum, x) in suffix.iter_mut().zip(errors) {
            *sum += x;
        }
        for (sum, bias) in
            whole
                .iter_mut()
                .zip([[0.; 3], prior, training[0].value(), training[1].value()])
        {
            *sum += error_squared(w.whole.value(), bias);
        }
    }
    assert!(count > 0);
    let rms = |x: f64| (x / f64::from(count)).sqrt();
    println!(
        "windows {count}, rows {rows}, seconds {seconds:.5}, wins vs 2s {wins}, auto accepted {auto}"
    );
    println!(
        "suffix RMS deg/s [none, archive, 2s, 3s, weighted] {:.8?}",
        suffix.map(rms)
    );
    println!(
        "whole RMS deg/s [none, archive, 2s, weighted] {:.8?}",
        whole.map(rms)
    );
    Ok(())
}
