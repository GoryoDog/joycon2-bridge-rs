// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfigError {
    Length { actual: usize },
    Version { actual: u8 },
    InvalidFrequency,
    InvalidRange { field: String },
    DenseRangeExceedsNormal,
    NonFiniteBias,
    BiasOriginRequired,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length { actual } => {
                write!(f, "motion configuration needs 29 bytes, got {actual}")
            }
            Self::Version { actual } => {
                write!(f, "unsupported motion configuration version {actual}")
            }
            Self::InvalidFrequency => {
                f.write_str("codec frequency must be finite and within 100..=10000 Hz")
            }
            Self::InvalidRange { field } => {
                write!(f, "{field} must be finite, positive, and at most 10000")
            }
            Self::DenseRangeExceedsNormal => {
                f.write_str("dense sensor ranges cannot exceed normal ranges")
            }
            Self::NonFiniteBias => f.write_str("fixed gyro bias must contain only finite values"),
            Self::BiasOriginRequired => {
                f.write_str("a nonzero fixed gyro bias needs an explicit origin")
            }
        }
    }
}
impl std::error::Error for ConfigError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecodeError {
    ReportLength { expected: usize, actual: usize },
    ReportId { expected: u8, actual: u8 },
    SessionIdentityChanged,
    InvalidConfiguration { error: ConfigError },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReportLength { expected, actual } => {
                write!(f, "report needs {expected} bytes, got {actual}")
            }
            Self::ReportId { expected, actual } => {
                write!(f, "report ID must be 0x{expected:02x}, got 0x{actual:02x}")
            }
            Self::SessionIdentityChanged => f.write_str(
                "a decoder belongs to one controller session; reset before rebinding it",
            ),
            Self::InvalidConfiguration { error } => write!(f, "{error}"),
        }
    }
}
impl std::error::Error for DecodeError {}
impl From<ConfigError> for DecodeError {
    fn from(error: ConfigError) -> Self {
        Self::InvalidConfiguration { error }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MotionError {
    UnsupportedLength { declared: usize },
    TruncatedPayload { declared: usize, available: usize },
    LengthMismatch { declared: usize, expected: usize },
    DurationTooShort { duration: u16, samples: usize },
    DuplicateOrReorderedTick { elapsed: u16 },
    InvalidSampleInterval,
    TruncatedField,
}

impl fmt::Display for MotionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedLength { declared } => {
                write!(f, "unsupported packed motion length {declared}")
            }
            Self::TruncatedPayload {
                declared,
                available,
            } => write!(
                f,
                "motion declares {declared} bytes but only {available} remain"
            ),
            Self::LengthMismatch { declared, expected } => write!(
                f,
                "motion header requires {expected} bytes, envelope declares {declared}"
            ),
            Self::DurationTooShort { duration, samples } => write!(
                f,
                "{duration} ticks cannot contain {samples} motion intervals"
            ),
            Self::DuplicateOrReorderedTick { elapsed } => write!(
                f,
                "duplicate or reordered motion tick (modulo elapsed {elapsed})"
            ),
            Self::InvalidSampleInterval => {
                f.write_str("invalid packed motion interval subdivision")
            }
            Self::TruncatedField => f.write_str("truncated packed motion bit field"),
        }
    }
}
impl std::error::Error for MotionError {}
