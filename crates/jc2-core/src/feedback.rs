//! Per-controller, latest-value feedback. No USB or Bluetooth wire types cross this boundary.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
#[derive(Debug, Default)]
pub struct Motor {
    value: Mutex<Option<(Instant, [u16; 2])>>,
    requests: AtomicU64,
    unsupported: AtomicU64,
    active: AtomicU64,
    sent: AtomicU64,
    failures: AtomicU64,
}
pub type Motors = [Arc<Motor>; 2];
impl Motor {
    pub fn publish(&self, now: Instant, levels: [u16; 2]) {
        self.requests.fetch_add(1, Relaxed);
        if levels != [0; 2] {
            self.active.fetch_add(1, Relaxed);
        }
        *self.value.lock().unwrap() = Some((now, levels));
    }
    pub fn reset(&self) {
        self.value.lock().unwrap().take();
    }
    pub fn levels(&self, now: Instant) -> [u16; 2] {
        self.value
            .lock()
            .unwrap()
            .filter(|(at, _)| now.saturating_duration_since(*at) < Duration::from_millis(180))
            .map_or([0; 2], |(_, v)| v)
    }
    pub fn write_result(&self, ok: bool) {
        if ok { &self.sent } else { &self.failures }.fetch_add(1, Relaxed);
    }
    pub fn unsupported(&self) {
        self.unsupported.fetch_add(1, Relaxed);
    }
    pub fn counts(&self) -> [u64; 5] {
        [
            &self.requests,
            &self.active,
            &self.sent,
            &self.failures,
            &self.unsupported,
        ]
        .map(|v| v.load(Relaxed))
    }
}
#[test]
fn stale_feedback_expires_and_disconnect_clears_both_bands() {
    let m = Motor::default();
    let t = Instant::now();
    m.publish(t, [1, 2]);
    assert_eq!(m.levels(t), [1, 2]);
    assert_eq!(m.levels(t + Duration::from_millis(180)), [0, 0]);
    m.reset();
    assert_eq!(m.levels(t), [0, 0]);
}
