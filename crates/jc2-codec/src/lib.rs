// SPDX-License-Identifier: GPL-3.0-only
//! Joy-Con 2 controls, reviewed packed motion, and Phase3 envelope boundaries.
//!
//! A Decoder belongs to one controller session. Framing errors reject a report;
//! motion-only errors preserve usable controls and never commit motion history.

mod clock;
pub mod common;
mod error;
mod framing;
mod model;
mod motion;
mod p0;
mod rest;

pub use error::{ConfigError, DecodeError, MotionError};
pub use framing::decode_controls;
pub use model::{
    BiasCalibration, BiasOrigin, ConfigurationOrigin, DECODER_REVISION, DecodedReport,
    MotionConfig, MotionFrame, MotionHeader, MotionSample,
};
pub use motion::parse_header;
pub use p0::{P0Analysis, P0State};
pub use rest::RestWindow;

use jc2_core::{AdapterId, ControllerId, RawReport, Side};

#[derive(Clone, Debug, Default)]
pub struct Decoder {
    config: MotionConfig,
    bias: BiasCalibration,
    motion_state: motion::MotionState,
    identity: Option<(AdapterId, ControllerId, Side)>,
    session_id: u64,
    sequence: u64,
    analyze_p0: bool,
}

impl Decoder {
    pub fn new(config: MotionConfig) -> Result<Self, DecodeError> {
        config.validate()?;
        Ok(Self {
            config,
            ..Self::default()
        })
    }

    pub fn config(&self) -> &MotionConfig {
        &self.config
    }

    /// A new scale cannot share the old orientation or clock history.
    pub fn set_config(&mut self, config: MotionConfig) -> Result<(), DecodeError> {
        config.validate()?;
        self.config = config;
        self.motion_state.reset();
        Ok(())
    }

    /// Current correction and source, for session snapshots and recording.
    pub fn bias(&self) -> &BiasCalibration {
        &self.bias
    }

    /// Sets an explicit fixed correction; ordinary decoding never learns bias.
    pub fn set_bias(&mut self, bias: BiasCalibration) -> Result<(), DecodeError> {
        bias.validate()?;
        self.bias = bias;
        Ok(())
    }

    /// Enable the bounded Integrated 03 inverse check for offline analysis.
    /// Ordinary live input never needs to run a search.
    pub fn set_p0_analysis(&mut self, enabled: bool) {
        self.analyze_p0 = enabled;
    }

    /// Invalidate stale motion while retaining this link's reported scales.
    pub fn reset_motion_history(&mut self) {
        self.motion_state.reset();
    }

    /// Start a new session. A reported scale is valid only on the link that
    /// supplied it. Keep explicit fallback assumptions and fixed calibration.
    pub fn reset(&mut self) {
        self.reset_motion_history();
        if self.config.origin == ConfigurationOrigin::ControllerResponseV1 {
            self.config = MotionConfig::default();
        }
        self.identity = None;
        self.session_id = self.session_id.saturating_add(1);
        self.sequence = 0;
    }

    pub fn decode(&mut self, report: &RawReport) -> Result<DecodedReport, DecodeError> {
        let bytes = framing::gatt_bytes(report)?;
        let identity = (
            report.adapter_id.clone(),
            report.controller_id.clone(),
            report.side,
        );
        if self
            .identity
            .as_ref()
            .is_some_and(|current| *current != identity)
        {
            return Err(DecodeError::SessionIdentityChanged);
        }
        let controls = framing::controls_from_gatt(report, bytes);
        let length_offset = framing::length_offset(report.side);
        let start = length_offset + 1;
        let declared = usize::from(bytes[length_offset]);
        let available = bytes.len() - start;
        let mut motion = None;
        let mut motion_error = None;
        let mut raw_post_motion_tail = Vec::new();
        if declared > available {
            motion_error = Some(MotionError::TruncatedPayload {
                declared,
                available,
            });
        } else {
            raw_post_motion_tail.extend_from_slice(&bytes[start + declared..]);
            if declared == 0 {
                // A missing motion section is a reviewed stream boundary. A
                // four-byte duration-zero header instead keeps motion history.
                self.motion_state.reset();
            } else {
                match self.motion_state.decode(
                    &bytes[start..start + declared],
                    report.received_micros,
                    &self.config,
                    &self.bias,
                    self.analyze_p0 && report.side == Side::Right,
                ) {
                    Ok(frame) => motion = Some(frame),
                    Err(error) => motion_error = Some(error),
                }
            }
        }
        let sequence = self.sequence;
        self.sequence = self.sequence.saturating_add(1);
        self.identity = Some(identity);
        Ok(DecodedReport {
            controls,
            adapter_id: report.adapter_id.clone(),
            session_id: self.session_id,
            sequence,
            report_format: report.format,
            packet_counter: bytes[0],
            raw_bytes: report.bytes.clone(),
            raw_gatt_header: bytes[..start].to_vec(),
            declared_motion_length: bytes[length_offset],
            raw_post_motion_tail,
            motion,
            motion_error,
            decoder_revision: DECODER_REVISION.to_owned(),
        })
    }
}
