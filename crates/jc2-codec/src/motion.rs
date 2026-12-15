// SPDX-License-Identifier: GPL-3.0-only
// Rust adaptation of Switch2NativeControllerDriver packed_motion.cpp, 1e5f843,
// with the reviewed 2026-12-15 Phase2 density selector correction.

use std::f64::consts::{PI, TAU};

use crate::clock::SampleClock;
use crate::{
    BiasCalibration, DECODER_REVISION, MotionConfig, MotionError, MotionFrame, MotionHeader,
    MotionSample,
};

const ROTATION_BITS: [[u8; 3]; 4] = [[96, 0, 0], [72, 66, 0], [66, 39, 42], [66, 48, 48]];
const ACCEL_BITS: [[u8; 3]; 4] = [[32, 0, 0], [22, 22, 0], [14, 13, 14], [14, 13, 14]];

#[derive(Clone, Debug)]
pub(crate) struct History {
    orientation: [f64; 4],
    p0_code: Option<[u32; 4]>,
    tick: u16,
    host_micros: u64,
    unwrapped_tick: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MotionState {
    history: Option<History>,
    clock: SampleClock,
    pub(crate) epoch: u64,
}

impl MotionState {
    pub(crate) fn reset(&mut self) {
        self.history = None;
        self.clock = SampleClock::default();
        self.epoch = self.epoch.saturating_add(1);
    }

    /// Decode transactionally: a malformed frame does not modify any history.
    pub(crate) fn decode(
        &mut self,
        payload: &[u8],
        host_micros: u64,
        config: &MotionConfig,
        bias: &BiasCalibration,
        analyze_p0: bool,
    ) -> Result<MotionFrame, MotionError> {
        let header = parse_header(payload)?;
        let mut frame = MotionFrame {
            header: header.clone(),
            p0_analysis: None,
            density: None,
            samples: Vec::with_capacity(header.sample_count),
            raw_payload: payload.to_vec(),
            scalar_candidate_raw: None,
            trailing_bits_raw: 0,
            trailing_bit_count: 0,
            configuration: config.clone(),
            bias: bias.clone(),
            observed_ticks_per_host_second: None,
            decoder_revision: DECODER_REVISION.to_owned(),
        };
        if header.sample_count == 0 {
            return Ok(frame);
        }
        let previous = self
            .history
            .as_ref()
            .filter(|h| host_micros >= h.host_micros && host_micros - h.host_micros < 2_000_000);
        let elapsed = previous.map(|h| header.end_tick.wrapping_sub(h.tick) & 4095);
        if let Some(elapsed) = elapsed
            && (elapsed == 0 || elapsed > 2048)
        {
            return Err(MotionError::DuplicateOrReorderedTick { elapsed });
        }

        // All pending state is local until every encoded field has been checked.
        let reseeded = self.history.is_some() && previous.is_none();
        let epoch = self.epoch.saturating_add(u64::from(reseeded));
        let unwrapped_end = match (previous, elapsed) {
            (Some(history), Some(elapsed)) => history.unwrapped_tick + u64::from(elapsed),
            _ => 4096 + u64::from(header.end_tick),
        };
        let mut bits = Bits::new(&payload[4..]);
        let density = if header.pattern == 0 {
            0
        } else {
            bits.read(2)? as u8
        };
        frame.density = (header.pattern != 0).then_some(density);
        // Phase2 correction: bit 1 is gyro-dense, bit 0 is acceleration-dense.
        let gyro_range = if density & 2 != 0 {
            config.dense_angular_velocity_range_rad_s
        } else {
            config.angular_velocity_range_rad_s
        };
        let accel_range = if density & 1 != 0 {
            config.dense_acceleration_range_m_s2
        } else {
            config.acceleration_range_m_s2
        };
        let pattern = usize::from(header.pattern);
        let end = i32::from(header.end_tick) + 4096;
        let mut start = end - i32::from(header.duration_ticks);
        let mut orientation = previous.map_or([1.0, 0.0, 0.0, 0.0], |h| h.orientation);
        for index in 0..header.sample_count {
            let remaining = (header.sample_count - index) as i32;
            let target = start + (end - start + remaining - 1) / remaining;
            let next = if remaining == 1 {
                end
            } else {
                available_tick(target, end)
            };
            if next <= start || next > end {
                return Err(MotionError::InvalidSampleInterval);
            }
            let encoded_ticks = (next - start) as u16;
            let mut effective_ticks = encoded_ticks;
            let mut recovered_gap = false;
            let (new_orientation, rotation) = if index == 0 {
                let next_orientation = read_orientation(&mut bits, ROTATION_BITS[pattern][index])?;
                let delta = if let Some(elapsed) = elapsed {
                    let actual = i32::from(encoded_ticks) + i32::from(elapsed)
                        - i32::from(header.duration_ticks);
                    if actual <= 0 || actual > i32::from(u16::MAX) {
                        return Err(MotionError::InvalidSampleInterval);
                    }
                    effective_ticks = actual as u16;
                    recovered_gap = elapsed != header.duration_ticks;
                    Some(rotation_between(orientation, next_orientation))
                } else {
                    None
                };
                (next_orientation, delta)
            } else {
                let seconds = f64::from(encoded_ticks) / config.codec_frequency_hz;
                let maximum_angle = (gyro_range * seconds).min(TAU);
                let mut delta = [0.0; 3];
                for axis in &mut delta {
                    *axis =
                        bits.signed_fraction(ROTATION_BITS[pattern][index] / 3)? * maximum_angle;
                }
                (integrate(orientation, delta), Some(delta))
            };
            let mut acceleration = [0.0; 3];
            for axis in &mut acceleration {
                *axis = bits.signed_fraction(ACCEL_BITS[pattern][index])? * accel_range;
            }
            let seconds = f64::from(effective_ticks) / config.codec_frequency_hz;
            let angular_velocity = rotation.map(|delta| delta.map(|axis| axis / seconds));
            let calibrated = angular_velocity.map(|omega| {
                std::array::from_fn(|axis| omega[axis] - bias.radians_per_second[axis])
            });
            let age = (end - next) as u64;
            // A first quaternion represents a shortest arc; long intervals may
            // hide full turns. This upper bound is deliberately conservative.
            let alias_range = if index == 0 {
                config.angular_velocity_range_rad_s
            } else {
                gyro_range
            };
            frame.samples.push(MotionSample {
                index,
                end_tick: (next & 4095) as u16,
                unwrapped_end_tick: unwrapped_end - age,
                tick_epoch: epoch,
                encoded_gyro_interval_ticks: encoded_ticks,
                effective_gyro_interval_ticks: effective_ticks,
                accel_interval_ticks: encoded_ticks,
                codec_interval_seconds: seconds,
                sample_time_host_micros: None,
                arrival_time_host_micros: host_micros,
                gyro_valid: rotation.is_some(),
                recovered_gap,
                interval_aliased_possible: rotation.is_some() && alias_range * seconds >= PI,
                wire_orientation_wxyz: new_orientation,
                accel_start_orientation_wxyz: (rotation.is_some() && !recovered_gap)
                    .then_some(orientation),
                rotation_delta_rad: rotation,
                angular_velocity_rad_s: angular_velocity,
                calibrated_angular_velocity_rad_s: calibrated,
                acceleration_m_s2: acceleration,
            });
            orientation = new_orientation;
            start = next;
        }
        if header.pattern != 3 {
            frame.scalar_candidate_raw = Some(bits.read(16)? as u16);
        }
        let remaining_bits = bits.remaining();
        if remaining_bits > 7 {
            return Err(MotionError::LengthMismatch {
                declared: payload.len(),
                expected: header.encoded_bytes,
            });
        }
        frame.trailing_bit_count = remaining_bits as u8;
        frame.trailing_bits_raw = bits.read(remaining_bits as u8)? as u8;
        let mut clock = if reseeded {
            SampleClock::default()
        } else {
            self.clock.clone()
        };
        let end_time = clock.end_time(header.end_tick, host_micros, config.codec_frequency_hz);
        for sample in &mut frame.samples {
            let age = header.end_tick.wrapping_sub(sample.end_tick) & 4095;
            let time = end_time - f64::from(age) * 1_000_000.0 / config.codec_frequency_hz;
            sample.sample_time_host_micros = (time >= 0.0).then_some(time);
        }
        let p0_code = (analyze_p0 && header.pattern == 0 && config.codec_frequency_hz == 800.0)
            .then(|| crate::p0::wire_code(payload));
        if header.duration_ticks == 1
            && elapsed == Some(1)
            && let Some(first) = previous.and_then(|h| h.p0_code)
            && let Some(last) = p0_code
            && let Some(delta) = frame.samples[0].rotation_delta_rad
        {
            frame.p0_analysis = crate::p0::analyze(first, last, delta, config.origin);
        }
        self.history = Some(History {
            orientation,
            p0_code,
            tick: header.end_tick,
            host_micros,
            unwrapped_tick: unwrapped_end,
        });
        self.clock = clock;
        self.epoch = epoch;
        Ok(frame)
    }
}

/// Validate a complete declared motion section, without changing decoder state.
pub fn parse_header(payload: &[u8]) -> Result<MotionHeader, MotionError> {
    if !matches!(payload.len(), 4 | 30 | 40) {
        return Err(MotionError::UnsupportedLength {
            declared: payload.len(),
        });
    }
    let end_tick = u16::from(payload[0]) | (u16::from(payload[1] & 15) << 8);
    let duration_ticks = u16::from(payload[1] >> 4) | (u16::from(payload[2]) << 4);
    let pattern = payload[3] & 3;
    let sample_count = if duration_ticks == 0 {
        0
    } else {
        [1, 2, 3, 3][usize::from(pattern)]
    };
    let encoded_bytes = if duration_ticks == 0 {
        4
    } else if pattern == 0 {
        30
    } else {
        40
    };
    if payload.len() != encoded_bytes {
        return Err(MotionError::LengthMismatch {
            declared: payload.len(),
            expected: encoded_bytes,
        });
    }
    if usize::from(duration_ticks) < sample_count {
        return Err(MotionError::DurationTooShort {
            duration: duration_ticks,
            samples: sample_count,
        });
    }
    Ok(MotionHeader {
        end_tick,
        duration_ticks,
        pattern,
        flags: payload[3] >> 2,
        encoded_bytes,
        sample_count,
    })
}

fn available_tick(target: i32, end: i32) -> i32 {
    if target >= end - 19 {
        target
    } else {
        let newest_sparse = (end - 20) & !15;
        (newest_sparse - 240).max((target + 15) & !15)
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    position: usize,
}
impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    fn remaining(&self) -> usize {
        self.bytes.len() * 8 - self.position
    }
    fn read(&mut self, width: u8) -> Result<u32, MotionError> {
        if width > 32 || usize::from(width) > self.remaining() {
            return Err(MotionError::TruncatedField);
        }
        let mut result = 0u32;
        for index in 0..width {
            result |=
                u32::from((self.bytes[self.position / 8] >> (self.position % 8)) & 1) << index;
            self.position += 1;
        }
        Ok(result)
    }
    fn signed_fraction(&mut self, width: u8) -> Result<f64, MotionError> {
        if width == 0 {
            return Err(MotionError::TruncatedField);
        }
        let value = i64::from(self.read(width)?);
        let sign = 1i64 << (width - 1);
        let signed = if value & sign != 0 {
            value - sign * 2
        } else {
            value
        };
        Ok(signed as f64 / sign as f64)
    }
}

fn read_orientation(bits: &mut Bits<'_>, budget: u8) -> Result<[f64; 4], MotionError> {
    let largest = bits.read(2)? as usize;
    let base = (budget - 2) / 3;
    let extra = (budget - 2) % 3;
    let mut q = [0.0; 4];
    q[largest] = 1.0;
    let mut norm_squared = 1.0;
    for index in 0..3 {
        let width = base + u8::from(index < usize::from(extra));
        let value = f64::from(bits.read(width)?) / (1u64 << (width - 1)) as f64 - 1.0;
        q[(largest + index + 1) % 4] = value;
        norm_squared += value * value;
    }
    Ok(q.map(|component| component / norm_squared.sqrt()))
}

fn multiply(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

fn rotation_between(previous: [f64; 4], current: [f64; 4]) -> [f64; 3] {
    let mut delta = multiply(
        [previous[0], -previous[1], -previous[2], -previous[3]],
        current,
    );
    if delta[0] < 0.0 {
        delta = delta.map(|v| -v);
    }
    let length = (delta[1] * delta[1] + delta[2] * delta[2] + delta[3] * delta[3]).sqrt();
    let scale = if length > 1e-12 {
        2.0 * length.atan2(delta[0]) / length
    } else {
        2.0
    };
    [delta[1] * scale, delta[2] * scale, delta[3] * scale]
}

fn integrate(previous: [f64; 4], rotation: [f64; 3]) -> [f64; 4] {
    let angle =
        (rotation[0] * rotation[0] + rotation[1] * rotation[1] + rotation[2] * rotation[2]).sqrt();
    let scale = if angle > 1e-12 {
        (angle / 2.0).sin() / angle
    } else {
        0.5
    };
    let q = multiply(
        previous,
        [
            (angle / 2.0).cos(),
            rotation[0] * scale,
            rotation[1] * scale,
            rotation[2] * scale,
        ],
    );
    let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|component| component / norm)
}
