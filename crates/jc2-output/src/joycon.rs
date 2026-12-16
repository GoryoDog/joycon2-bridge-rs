//! Two independent first-generation Switch Joy-Con HID interfaces.
//! See docs/research/pad.md for wire references and axis conventions.
mod clock;
mod usbip;
use jc2_core::{Button, GamepadState, Side};
use std::collections::VecDeque;
pub(crate) use usbip::Pair;

type Report = [u8; 64];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Sample {
    buttons: [u8; 3],
    sticks: [u8; 6],
    imu: [i16; 6],
}

fn pack([x, y]: [u16; 2]) -> [u8; 3] {
    [x as u8, ((x >> 8) | (y << 4)) as u8, (y >> 4) as u8]
}

impl Sample {
    fn encode(side: Side, state: &GamepadState) -> Self {
        use Button::*;
        let mut sticks = [0, 8, 128, 0, 8, 128];
        let bit = |button, n: u8| u8::from(state.buttons.contains(&button)) << n;
        let (buttons, accel, gyro) = match side {
            Side::Left => {
                sticks[..3].copy_from_slice(&pack(state.left));
                (
                    [
                        0,
                        bit(Minus, 0) | bit(StickLeft, 3) | bit(Capture, 5),
                        bit(DpadDown, 0)
                            | bit(DpadUp, 1)
                            | bit(DpadRight, 2)
                            | bit(DpadLeft, 3)
                            | (state.rails[0] & 0x30)
                            | bit(L, 6)
                            | bit(Zl, 7),
                    ],
                    state.left_accel,
                    state.left_gyro,
                )
            }
            Side::Right => {
                sticks[3..].copy_from_slice(&pack(state.right));
                (
                    [
                        bit(Y, 0)
                            | bit(X, 1)
                            | bit(B, 2)
                            | bit(A, 3)
                            | (state.rails[1] & 0x30)
                            | bit(R, 6)
                            | bit(Zr, 7),
                        bit(Plus, 1) | bit(StickRight, 2) | bit(Home, 4),
                        0,
                    ],
                    state.accel,
                    state.gyro,
                )
            }
        };
        // Match Switch 2 common XYZ -> X,Z,-Y after a Switch host applies
        // its -Y,Z,-X mapping and the right-hand X/Y sign correction.
        let axes = |[x, y, z]: [i16; 3]| {
            if side == Side::Left {
                [y, x.saturating_neg(), z]
            } else {
                [y, x, z.saturating_neg()]
            }
        };
        let [ax, ay, az] = axes(accel);
        let [gx, gy, gz] = axes(gyro);
        Self {
            buttons,
            sticks,
            imu: [ax, ay, az, gx, gy, gz],
        }
    }
}

// Preserve short presses between host reads while coalescing analog updates.
// Stop and an inactive source must never replay a backlog of held controls.
struct Samples {
    latest: Sample,
    edges: VecDeque<([u8; 3], std::time::Instant)>,
    closed: bool,
}
impl Samples {
    fn new(side: Side) -> Self {
        Self {
            latest: Sample::encode(side, &GamepadState::default()),
            edges: VecDeque::new(),
            closed: false,
        }
    }
    // A host can close its HID handle while the bridge keeps running.
    // Only bridge short gaps between interrupt reads. Never replay old taps.
    fn expire(&mut self) {
        while self
            .edges
            .front()
            .is_some_and(|(_, at)| at.elapsed() > std::time::Duration::from_millis(100))
        {
            self.edges.pop_front();
        }
    }
    fn update(&mut self, value: Sample, reset: bool) -> bool {
        if reset {
            self.edges.clear();
        } else if value.buttons != self.latest.buttons {
            self.expire();
            if self.edges.len() >= 64 {
                return false;
            }
            self.edges
                .push_back((value.buttons, std::time::Instant::now()));
        }
        self.latest = value;
        true
    }
    fn next(&mut self) -> Sample {
        self.expire();
        let mut fresh = self.latest;
        if let Some((buttons, _)) = self.edges.pop_front() {
            fresh.buttons = buttons;
        }
        fresh
    }
}

// Classic Switch HID 01 and 10 use separate four-byte motor words.
// Translate absolute amplitude codes to two limited nominal bands.
// A zero word carries no update. Explicit neutral is 00 01 40 40.
fn steam_feedback(side: Side, bytes: &[u8]) -> Option<[u16; 2]> {
    if !matches!(bytes.first(), Some(1 | 0x10)) || bytes.len() < 10 {
        return None;
    }
    let offset = if side == Side::Left { 2 } else { 6 };
    let word = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
    if word >> 30 != 1 || word & 3 != 0 {
        return None;
    }
    let level = |code: u32| {
        let n = (code & 127) as f32;
        let amplitude = if n < 16. {
            n / 136.
        } else if n < 32. {
            (n / 16.).exp2() / 17.
        } else {
            (n / 32.).exp2() / 8.7
        };
        (amplitude * 300.).round().min(300.) as u16
    };
    Some([level(word >> 9), level(word >> 23)])
}
#[test]
fn steam_rumble_routes_by_side_and_honors_disable() {
    let mut b = [0x10, 0, 0, 0x81, 0x40, 0x60, 0, 1, 0x40, 0x40, 0, 0];
    assert_eq!(steam_feedback(Side::Left, &b), Some([138, 138]));
    assert_eq!(steam_feedback(Side::Right, &b), Some([0, 0]));
    assert_eq!(steam_feedback(Side::Left, &b[..9]), None);
    let mut h = Hid::new(Side::Left);
    let motor = std::sync::Arc::new(jc2_core::feedback::Motor::default());
    h.motor = Some(motor.clone());
    h.output(&b, Sample::default(), 0);
    assert!(h.replies.is_empty());
    assert_eq!(motor.counts(), [1, 1, 0, 0, 0]);
    b[2] = 1;
    h.output(&b, Sample::default(), 0);
    assert_eq!(motor.counts()[4], 1);
    b[2] = 0;
    b[0] = 1;
    b[10] = 0x48;
    h.output(&b, Sample::default(), 0);
    assert_eq!(motor.levels(std::time::Instant::now()), [0, 0]);
}
struct Hid {
    side: Side,
    imu: bool,
    motor: Option<std::sync::Arc<jc2_core::feedback::Motor>>,
    vibration: bool,
    leds: u8,
    replies: VecDeque<Report>,
}
impl Hid {
    fn new(side: Side) -> Self {
        Self {
            side,
            imu: false,
            motor: None,
            vibration: true,
            leds: 0,
            replies: VecDeque::new(),
        }
    }
    fn kind(&self) -> u8 {
        if self.side == Side::Left { 1 } else { 2 }
    }
    fn mac(&self) -> [u8; 6] {
        [0x02, 0x4a, 0x43, 0x32, 0x10, self.kind()]
    }

    fn input(&self, sample: Sample, timer: u8) -> Report {
        let mut b = [0; 64];
        b[..3].copy_from_slice(&[0x30, timer, 0x81]);
        b[3..6].copy_from_slice(&sample.buttons);
        b[6..12].copy_from_slice(&sample.sticks);
        b[12] = 0x80;
        if self.imu {
            for frame in b[13..49].as_chunks_mut::<12>().0 {
                for (word, value) in frame.as_chunks_mut::<2>().0.iter_mut().zip(sample.imu) {
                    word.copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        b
    }

    // Read-only synthetic calibration. Never forward host requests to the
    // physical devices or expose pairing material.
    fn factory(&self, address: u32) -> u8 {
        const IMU: [i16; 12] = [0, 0, 0, 16384, 16384, 16384, 0, 0, 0, 15335, 15335, 15335];
        match address {
            0x6012 => self.kind(),
            0x601b => 1,
            0x6020..=0x6037 => {
                IMU[(address as usize - 0x6020) / 2].to_le_bytes()[address as usize % 2]
            }
            0x603d..=0x604e => {
                let i = (address - 0x603d) as usize;
                let axis = match i / 3 {
                    1 | 3 => 2048,
                    _ => 2047,
                };
                pack([axis; 2])[i % 3]
            }
            0x6050..=0x6052 => {
                (if self.side == Side::Left {
                    [0, 0xba, 0xd8]
                } else {
                    [0xff, 0x46, 0x55]
                })[(address - 0x6050) as usize]
            }
            0x6053..=0x6055 => 0x25,
            0x6086..=0x609d => [
                0x0f, 0x30, 0x61, 0x60, 0x30, 0x70, 0xe0, 0x2e, 0xf0, 0x1f, 0x30, 0x61,
            ][(address as usize - 0x6086) % 12],
            _ => 0xff,
        }
    }

    fn output(&mut self, bytes: &[u8], sample: Sample, timer: u8) {
        if let Some(motor) = &self.motor {
            if bytes.first() == Some(&1)
                && bytes.get(10) == Some(&0x48)
                && let Some(v) = bytes.get(11)
            {
                self.vibration = *v != 0;
                if !self.vibration {
                    motor.reset();
                }
            }
            if self.vibration && matches!(bytes.first(), Some(1 | 0x10)) && bytes.len() >= 10 {
                let offset = if self.side == Side::Left { 2 } else { 6 };
                if let Some(levels) = steam_feedback(self.side, bytes) {
                    motor.publish(std::time::Instant::now(), levels);
                } else if bytes[offset..offset + 4] != [0; 4] {
                    motor.unsupported();
                }
            }
        }
        if self.replies.len() >= 32 {
            return;
        }
        let mut b = [0; 64];
        match bytes {
            [0x80, op @ 1..=3, ..] => {
                b[0] = 0x81;
                b[1] = *op;
                if *op == 1 {
                    b[3] = self.kind();
                    let mut mac = self.mac();
                    mac.reverse();
                    b[4..10].copy_from_slice(&mac);
                }
            }
            [0x01, ..] if bytes.len() >= 11 => {
                b = self.input(sample, timer);
                b[0] = 0x21;
                b[13..].fill(0);
                b[13] = 0x80;
                b[14] = bytes[10];
                let params = &bytes[11..];
                match bytes[10] {
                    0x02 => {
                        b[13] = 0x82;
                        b[15..19].copy_from_slice(&[4, 1, self.kind(), 2]);
                        b[19..25].copy_from_slice(&self.mac());
                        b[25..27].copy_from_slice(&[1, 1]);
                    }
                    0x10 if params.len() >= 5 && params[4] <= 29 => {
                        let base = u32::from_le_bytes(params[..4].try_into().unwrap());
                        b[13] = 0x90;
                        b[15..20].copy_from_slice(&params[..5]);
                        for i in 0..params[4] as usize {
                            b[20 + i] = self.factory(base.saturating_add(i as u32));
                        }
                    }
                    0x40 if !params.is_empty() => self.imu = params[0] != 0,
                    0x30 if !params.is_empty() => self.leds = params[0],
                    0x31 => {
                        b[13] = 0xb0;
                        b[15] = self.leds;
                    }
                    0x03 if params.first() == Some(&0x30) => {}
                    0x04 => b[13] = 0x83,
                    0x08 | 0x22 | 0x38 | 0x41 | 0x48 => {}
                    _ => b[13] = 0,
                }
            }
            _ => return, // feedback-only and unknown reports need no reply
        }
        self.replies.push_back(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_presses_keep_edges_but_do_not_replay_stale_motion_or_holds() {
        let mut queue = Samples::new(Side::Left);
        let rest = queue.latest;
        let down = Sample {
            buttons: [0, 1, 0],
            imu: [10; 6],
            ..rest
        };
        assert!(queue.update(down, false));
        assert!(queue.update(rest, false));
        assert_eq!(
            queue.next(),
            Sample {
                buttons: down.buttons,
                ..rest
            }
        );
        assert_eq!(queue.next(), rest);
        queue.edges.push_back((
            down.buttons,
            std::time::Instant::now() - std::time::Duration::from_secs(1),
        ));
        assert_eq!(queue.next(), rest);
        assert!(queue.update(down, false));
        assert!(queue.update(rest, true));
        assert_eq!(queue.next(), rest);
    }
}
