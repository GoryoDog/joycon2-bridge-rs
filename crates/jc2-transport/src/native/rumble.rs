//! 17-byte single-actuator BLE output. Fixed conservative carriers,
//! 3 short frames per write. No host bytes are forwarded directly.
use super::*;
use jc2_core::feedback::Motor;

pub(super) fn uuid(side: Side) -> &'static str {
    match side {
        Side::Left => "289326cb-a471-485d-a8f4-240c14f18241",
        Side::Right => "fa19b0fb-cd1f-46a7-84a1-bbb09e00c149",
    }
}
fn packet(seq: u8, levels: [u16; 2]) -> [u8; 17] {
    let [high, low] = levels.map(|n| u64::from(n.min(300)));
    let frame = 0x187u64 | (high << 10) | (0x112 << 20) | (low << 30);
    let mut data = [0; 17];
    data[1] = 0x50 | (seq & 15);
    for f in data[2..].as_chunks_mut::<5>().0 {
        f.copy_from_slice(&frame.to_le_bytes()[..5]);
    }
    data
}
pub(super) async fn run(client: &Client<'_>, ch: &Characteristic<[u8]>, motor: &Motor) {
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut seq = 0u8;
    let mut active = false;
    loop {
        tick.tick().await;
        let levels = motor.levels(std::time::Instant::now());
        if !active && levels == [0; 2] {
            continue;
        }
        let bytes = packet(seq, levels);
        let success = matches!(
            tokio::time::timeout(
                Duration::from_millis(100),
                client.write_characteristic_without_response(ch, &bytes)
            )
            .await,
            Ok(Ok(()))
        );
        motor.write_result(success);
        if !success {
            break;
        }
        active = levels != [0; 2];
        seq = seq.wrapping_add(1);
    }
}
#[test]
fn ble_feedback_is_bounded_repeated_and_silent_on_stop() {
    let b = packet(17, [u16::MAX, 3]);
    assert_eq!(b[..2], [0, 0x51]);
    for f in b[2..].as_chunks::<5>().0 {
        let mut buf = [0; 8];
        buf[..5].copy_from_slice(f);
        let x = u64::from_le_bytes(buf);
        assert_eq!([(x >> 10) & 1023, x >> 30], [300, 3]);
    }
    assert_eq!(packet(0, [0; 2])[2..7], [0x87, 1, 0x20, 0x11, 0]);
}
