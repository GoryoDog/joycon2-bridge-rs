// SPDX-License-Identifier: GPL-3.0-only
//! Values preserve their wire meaning, physical units, and evidence boundaries.

use jc2_core::{AdapterId, ControlInput, ReportFormat};
use serde::{Deserialize, Serialize};

use crate::{ConfigError, MotionError};

/// Phase3 wire decoder with Integrated 04 rest and P0 diagnostics.
pub const DECODER_REVISION: &str = "unified04-2026-12-15-rest-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigurationOrigin {
    /// Explicit fallback; neither its frequency nor its ranges were measured.
    Assumed,
    /// Parsed version-1 data from the normal 0x11/0x03 response.
    ControllerResponseV1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionConfig {
    pub codec_frequency_hz: f64,
    pub acceleration_range_m_s2: f64,
    pub angular_velocity_range_rad_s: f64,
    pub dense_acceleration_range_m_s2: f64,
    pub dense_angular_velocity_range_rad_s: f64,
    pub origin: ConfigurationOrigin,
    /// Includes version and currently uninterpreted bytes 5 through 12.
    pub raw_response: Option<Vec<u8>>,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            codec_frequency_hz: 800.0,
            acceleration_range_m_s2: 78.4532,
            angular_velocity_range_rad_s: 34.906585,
            dense_acceleration_range_m_s2: 19.6133,
            dense_angular_velocity_range_rad_s: 8.726646,
            origin: ConfigurationOrigin::Assumed,
            raw_response: None,
        }
    }
}

impl MotionConfig {
    /// Parse only the 29-byte data section, not a whole command reply.
    pub fn parse_response(data: &[u8]) -> Result<Self, ConfigError> {
        if data.len() != 29 {
            return Err(ConfigError::Length { actual: data.len() });
        }
        if data[0] != 1 {
            return Err(ConfigError::Version { actual: data[0] });
        }
        let word = |offset: usize| {
            [
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]
        };
        let config = Self {
            codec_frequency_hz: f64::from(u32::from_le_bytes(word(1))),
            acceleration_range_m_s2: f64::from(f32::from_le_bytes(word(13))),
            angular_velocity_range_rad_s: f64::from(f32::from_le_bytes(word(17))),
            dense_acceleration_range_m_s2: f64::from(f32::from_le_bytes(word(21))),
            dense_angular_velocity_range_rad_s: f64::from(f32::from_le_bytes(word(25))),
            origin: ConfigurationOrigin::ControllerResponseV1,
            raw_response: Some(data.to_vec()),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.codec_frequency_hz.is_finite()
            || !(100.0..=10_000.0).contains(&self.codec_frequency_hz)
        {
            return Err(ConfigError::InvalidFrequency);
        }
        for (field, value) in [
            ("acceleration_range_m_s2", self.acceleration_range_m_s2),
            (
                "angular_velocity_range_rad_s",
                self.angular_velocity_range_rad_s,
            ),
            (
                "dense_acceleration_range_m_s2",
                self.dense_acceleration_range_m_s2,
            ),
            (
                "dense_angular_velocity_range_rad_s",
                self.dense_angular_velocity_range_rad_s,
            ),
        ] {
            if !value.is_finite() || !(0.0 < value && value <= 10_000.0) {
                return Err(ConfigError::InvalidRange {
                    field: field.to_owned(),
                });
            }
        }
        if self.dense_acceleration_range_m_s2 > self.acceleration_range_m_s2
            || self.dense_angular_velocity_range_rad_s > self.angular_velocity_range_rad_s
        {
            return Err(ConfigError::DenseRangeExceedsNormal);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BiasOrigin {
    #[default]
    None,
    Factory,
    ExplicitRestCalibration,
    AutomaticRestCalibration,
    UserSupplied,
}

/// A fixed correction. This codec never learns bias during ordinary motion.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BiasCalibration {
    pub radians_per_second: [f64; 3],
    pub origin: BiasOrigin,
}

impl BiasCalibration {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self
            .radians_per_second
            .iter()
            .any(|value| !value.is_finite())
        {
            return Err(ConfigError::NonFiniteBias);
        }
        if self.origin == BiasOrigin::None && self.radians_per_second != [0.0; 3] {
            return Err(ConfigError::BiasOriginRequired);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionHeader {
    pub end_tick: u16,
    pub duration_ticks: u16,
    pub pattern: u8,
    /// Preserved without assigning undocumented semantics.
    pub flags: u8,
    pub encoded_bytes: usize,
    pub sample_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionSample {
    pub index: usize,
    pub end_tick: u16,
    /// Increases across 12-bit wrap within this epoch.
    pub unwrapped_end_tick: u64,
    /// A reset, configuration change, or long/backwards host gap starts an epoch.
    pub tick_epoch: u64,
    pub encoded_gyro_interval_ticks: u16,
    pub effective_gyro_interval_ticks: u16,
    pub accel_interval_ticks: u16,
    pub codec_interval_seconds: f64,
    /// Estimated from the minimum-arrival clock; not measured radio latency.
    /// None means the inferred time precedes the host clock origin.
    pub sample_time_host_micros: Option<f64>,
    pub arrival_time_host_micros: u64,
    pub gyro_valid: bool,
    pub recovered_gap: bool,
    /// Conservative range-times-duration bound; not a claim aliasing occurred.
    pub interval_aliased_possible: bool,
    /// Internal accumulated state in w/x/y/z order, not absolute magnetic heading.
    pub wire_orientation_wxyz: [f64; 4],
    /// Candidate acceleration reference at the start of its encoded interval.
    /// Absent on a seed or gap. No sensor fusion or rotation is applied.
    #[serde(default)]
    pub accel_start_orientation_wxyz: Option<[f64; 4]>,
    pub rotation_delta_rad: Option<[f64; 3]>,
    /// A decoded interval average before host bias correction.
    pub angular_velocity_rad_s: Option<[f64; 3]>,
    /// Exactly one subtraction of the fixed calibration recorded on the frame.
    pub calibrated_angular_velocity_rad_s: Option<[f64; 3]>,
    pub acceleration_m_s2: [f64; 3],
}

impl MotionSample {
    /// Integrated 04 numeric rotVel scale in unchanged device axes. The
    /// calibrated interval rate already includes the fixed bias correction.
    /// This diagnostic does not estimate an instantaneous rate or emit input.
    pub fn steam_rot_vel_device_xyz(&self) -> Option<[f32; 3]> {
        if !self.gyro_valid || self.recovered_gap || self.interval_aliased_possible {
            return None;
        }
        let rate = self.calibrated_angular_velocity_rad_s?;
        if rate.iter().any(|v| !v.is_finite()) {
            return None;
        }
        Some(rate.map(|axis| {
            let degrees = axis.to_degrees().clamp(-2000.0, 2000.0);
            let endpoint = if degrees < 0.0 { 32768.0 } else { 32767.0 };
            (degrees * endpoint / 2000.0) as f32
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionFrame {
    pub header: MotionHeader,
    /// Offline model evidence only, never substituted for decoded samples.
    #[serde(default)]
    pub p0_analysis: Option<crate::P0Analysis>,
    /// No selector is encoded for pattern 0 or a no-new-samples frame.
    pub density: Option<u8>,
    pub samples: Vec<MotionSample>,
    pub raw_payload: Vec<u8>,
    /// Raw 16-bit candidate for patterns 0, 1, 2. No Celsius conversion.
    pub scalar_candidate_raw: Option<u16>,
    /// Pattern 3 has one remaining bit; preserve it without interpreting it.
    pub trailing_bits_raw: u8,
    pub trailing_bit_count: u8,
    pub configuration: MotionConfig,
    pub bias: BiasCalibration,
    /// Intentionally unavailable: the experimental slope estimator is not adopted.
    pub observed_ticks_per_host_second: Option<f64>,
    pub decoder_revision: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DecodedReport {
    pub controls: ControlInput,
    pub adapter_id: AdapterId,
    pub session_id: u64,
    pub sequence: u64,
    pub report_format: ReportFormat,
    pub packet_counter: u8,
    /// Original bytes, including a report ID only when format says so.
    pub raw_bytes: Vec<u8>,
    /// GATT prefix through the motion length byte, including unknown fields.
    pub raw_gatt_header: Vec<u8>,
    pub declared_motion_length: u8,
    pub raw_post_motion_tail: Vec<u8>,
    pub motion: Option<MotionFrame>,
    /// Bad motion never prevents a valid button-release report from being used.
    pub motion_error: Option<MotionError>,
    pub decoder_revision: String,
}
