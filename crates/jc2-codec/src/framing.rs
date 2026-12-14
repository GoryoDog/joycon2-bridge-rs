// SPDX-License-Identifier: GPL-3.0-only
// Format reference: Switch2NativeControllerDriver, pinned in docs/research/codec.md.

use std::collections::BTreeSet;

use jc2_core::{Button, ControlInput, OpticalInput, RawReport, ReportFormat, Side};

use crate::DecodeError;

pub(crate) fn gatt_bytes(report: &RawReport) -> Result<&[u8], DecodeError> {
    let expected = match report.format {
        ReportFormat::RawGatt => 63,
        ReportFormat::ReportIdPrefixed => 64,
    };
    if report.bytes.len() != expected {
        return Err(DecodeError::ReportLength {
            expected,
            actual: report.bytes.len(),
        });
    }
    match report.format {
        ReportFormat::RawGatt => Ok(&report.bytes),
        ReportFormat::ReportIdPrefixed => {
            let expected = match report.side {
                Side::Left => 7,
                Side::Right => 8,
            };
            if report.bytes[0] != expected {
                return Err(DecodeError::ReportId {
                    expected,
                    actual: report.bytes[0],
                });
            }
            Ok(&report.bytes[1..])
        }
    }
}

/// Decode controls independently of motion. No transport or calibration I/O occurs.
pub fn decode_controls(report: &RawReport) -> Result<ControlInput, DecodeError> {
    let bytes = gatt_bytes(report)?;
    Ok(controls_from_gatt(report, bytes))
}

pub(crate) fn controls_from_gatt(report: &RawReport, bytes: &[u8]) -> ControlInput {
    let mapping = match report.side {
        Side::Right => [
            Button::B,
            Button::A,
            Button::Y,
            Button::X,
            Button::R,
            Button::Zr,
            Button::Plus,
            Button::StickRight,
        ],
        Side::Left => [
            Button::DpadDown,
            Button::DpadRight,
            Button::DpadLeft,
            Button::DpadUp,
            Button::L,
            Button::Zl,
            Button::Minus,
            Button::StickLeft,
        ],
    };
    let mut buttons = BTreeSet::new();
    for (bit, button) in mapping.into_iter().enumerate() {
        if bytes[2] & (1 << bit) != 0 {
            buttons.insert(button);
        }
    }
    if bytes[3] & 1 != 0 {
        buttons.insert(match report.side {
            Side::Left => Button::Capture,
            Side::Right => Button::Home,
        });
    }
    if report.side == Side::Right && bytes[3] & 0x10 != 0 {
        buttons.insert(Button::Chat);
    }
    if bytes[3] & 0x40 != 0 {
        buttons.insert(Button::Sr);
    }
    if bytes[3] & 0x80 != 0 {
        buttons.insert(Button::Sl);
    }
    let stick_raw = [
        u16::from(bytes[5]) | (u16::from(bytes[6] & 15) << 8),
        u16::from(bytes[6] >> 4) | (u16::from(bytes[7]) << 4),
    ];
    ControlInput {
        controller_id: report.controller_id.clone(),
        side: report.side,
        received_micros: report.received_micros,
        buttons,
        stick_raw,
        optical: Some(OpticalInput {
            dx: i16::from_le_bytes([bytes[9], bytes[10]]),
            dy: i16::from_le_bytes([bytes[11], bytes[12]]),
            surface: bytes[13],
        }),
    }
}

pub(crate) fn length_offset(side: Side) -> usize {
    match side {
        Side::Left => 14,
        Side::Right => 15,
    }
}
