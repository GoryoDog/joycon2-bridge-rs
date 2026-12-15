// SPDX-License-Identifier: GPL-3.0-only
//! Only for raw common characteristic notifications. No packed history or ID prefix.
//! Layout: ndeadly/switch2_controller_research hid_reports.md, input report 05.
use jc2_core::{Button, ControlInput, ControllerId, Side};

pub struct Frame {
    pub controls: ControlInput,
    pub counter: u32,
    pub gyro: [i16; 3],
    pub accel: [i16; 3],
}

pub fn decode(id: &ControllerId, side: Side, received_micros: u64, b: &[u8]) -> Option<Frame> {
    use Button::*;
    if !matches!(b.len(), 60 | 63) {
        return None;
    }
    let (offset, primary, buttons, shared) = match side {
        Side::Left => (
            10,
            b[6],
            [DpadDown, DpadUp, DpadRight, DpadLeft, Sr, Sl, L, Zl],
            [(1, Minus), (8, StickLeft), (32, Capture), (0, Home)],
        ),
        Side::Right => (
            13,
            b[4],
            [Y, X, B, A, Sr, Sl, R, Zr],
            [(2, Plus), (4, StickRight), (16, Home), (64, Chat)],
        ),
    };
    let buttons = buttons
        .into_iter()
        .enumerate()
        .filter_map(|(i, key)| (primary & (1 << i) != 0).then_some(key))
        .chain(
            shared
                .into_iter()
                .filter_map(|(mask, key)| (b[5] & mask != 0).then_some(key)),
        )
        .collect();
    let stick_raw = [
        u16::from(b[offset]) | u16::from(b[offset + 1] & 15) << 8,
        u16::from(b[offset + 1] >> 4) | u16::from(b[offset + 2]) << 4,
    ];
    let axes = |start: usize| {
        std::array::from_fn(|i| {
            let j = start + 2 * i;
            i16::from_le_bytes([b[j], b[j + 1]])
        })
    };
    Some(Frame {
        counter: u32::from_le_bytes(b[..4].try_into().ok()?),
        controls: ControlInput {
            controller_id: id.clone(),
            side,
            received_micros,
            buttons,
            stick_raw,
            optical: None,
        },
        accel: axes(48),
        gyro: axes(54),
    })
}

#[test]
fn common_controls_are_side_scoped_and_keep_raw_imu() {
    let id = ControllerId("fixture".into());
    let mut b = [0; 63];
    b[0] = 5;
    b[4] = 0x88;
    b[5] = 0x6f;
    b[6] = 0x42;
    b[10..16].copy_from_slice(&[0x23, 0x61, 0x45, 0x89, 0xc7, 0xab]);
    b[48..50].copy_from_slice(&4096i16.to_le_bytes());
    b[58..60].copy_from_slice(&(-123i16).to_le_bytes());
    let l = decode(&id, Side::Left, 10, &b[..60]).unwrap();
    let r = decode(&id, Side::Right, 11, &b).unwrap();
    use Button::*;
    assert_eq!(
        l.controls.buttons,
        [L, DpadUp, Minus, StickLeft, Capture].into_iter().collect()
    );
    assert_eq!(
        r.controls.buttons,
        [A, Zr, Plus, StickRight, Chat].into_iter().collect()
    );
    assert_eq!(l.controls.stick_raw, [0x123, 0x456]);
    assert_eq!(r.controls.stick_raw, [0x789, 0xabc]);
    assert_eq!(
        (l.counter, r.gyro, l.accel),
        (5, [0, 0, -123], [4096, 0, 0])
    );
    for n in [0, 59, 61, 62, 64] {
        assert!(decode(&id, Side::Left, 0, &vec![0; n]).is_none())
    }
}
