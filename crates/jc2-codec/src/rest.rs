// SPDX-License-Identifier: GPL-3.0-only
//! Host-side gyro calibration, kept separate from ordinary decoding.
//! A stationary interval contributes its physical duration, not one vote per
//! report. The caller owns opt-in, inactivity checks, peer identity and expiry.

use crate::MotionSample;

fn norm(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

#[derive(Clone, Debug, Default)]
struct Moments {
    mean: [f64; 3],
    // Trace of the unnormalized time-weighted covariance.
    spread: f64,
}

impl Moments {
    fn add(&mut self, xyz: [f64; 3], dt: f64, total: f64) {
        for (mean, value) in self.mean.iter_mut().zip(xyz) {
            let difference = value - *mean;
            *mean += difference * dt / total;
            self.spread += dt * difference * (value - *mean);
        }
    }
}

/// A bounded run of contiguous measurements for one controller. Supply all
/// samples, including invalid ones. Discard the window on a decoder boundary,
/// user activity, malformed input or expiry. No estimate mutates the Decoder.
#[derive(Clone, Debug, Default)]
pub struct RestWindow {
    gyro: Moments,
    accel: Moments,
    seconds: f64,
    samples: usize,
    last: Option<(u64, u64, u64)>,
    start_us: u64,
}

impl RestWindow {
    pub fn push(&mut self, sample: &MotionSample) {
        let dt = sample.codec_interval_seconds;
        let time = sample.arrival_time_host_micros;
        let end = sample.unwrapped_end_tick;
        let ticks = sample.effective_gyro_interval_ticks;
        let Some(rate) = sample.angular_velocity_rad_s else {
            *self = Self::default();
            return;
        };
        let accel = sample.acceleration_m_s2;
        if !sample.gyro_valid
            || sample.recovered_gap
            || sample.interval_aliased_possible
            || ticks == 0
            || ticks != sample.encoded_gyro_interval_ticks
            || ticks != sample.accel_interval_ticks
            || !(dt > 0.0 && dt <= 0.025)
            || !(0.0..=4.0).contains(&norm(rate).to_degrees())
            || !(9.1..=10.5).contains(&norm(accel))
        {
            *self = Self::default();
            return;
        }
        if self.seconds >= 4.0
            || self.last.is_some_and(|(epoch, previous, at)| {
                sample.tick_epoch != epoch
                    || end.checked_sub(previous) != Some(u64::from(ticks))
                    || time < at
                    || time - at > 100_000
            })
        {
            *self = Self::default();
        }
        if self.last.is_none() {
            self.start_us = time;
        }
        self.last = Some((sample.tick_epoch, end, time));
        self.seconds += dt;
        self.samples += 1;
        self.gyro.add(rate, dt, self.seconds);
        self.accel.add(accel, dt, self.seconds);
    }

    fn stationary(&self, duration: f64, gyro_dps: f64, accel_m_s2: f64) -> bool {
        self.samples >= 100
            && self.seconds + 1e-9 >= duration
            && self.last.is_some_and(|(_, _, end)| {
                let elapsed = (end - self.start_us) as f64 * 1e-6;
                (elapsed - self.seconds).abs() <= 0.15
            })
            && norm(self.gyro.mean).to_degrees() <= 3.0
            && self.gyro.spread <= self.seconds * gyro_dps.to_radians().powi(2)
            && self.accel.spread <= self.seconds * accel_m_s2.powi(2)
    }

    /// Absolute bias (rad/s), never a delta on top of the current correction.
    /// The operator must hold the controller physically still during this job.
    pub fn estimate(&self) -> Option<[f64; 3]> {
        self.stationary(2.5, 0.35, 0.10).then_some(self.gyro.mean)
    }

    /// More conservative one-shot refinement. Only call this with a previously
    /// measured, trusted fixed reference for the same physical device. Constant
    /// very slow yaw and gyro bias cannot be distinguished with a six-axis IMU.
    pub fn automatic(&self, reference: [f64; 3]) -> Option<[f64; 3]> {
        let residual = std::array::from_fn(|i| self.gyro.mean[i] - reference[i]);
        (self.stationary(2.5, 0.20, 0.05)
            && self.accel.mean[2].abs() >= 0.9 * norm(self.accel.mean)
            && norm(residual).to_degrees() <= 0.05)
            .then_some(self.gyro.mean)
    }
}
