//! Live counters are local to one dedicated radio, surviving reconnections.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
#[derive(Debug, Default)]
pub struct Probe {
    pub wake_only: bool,
    /// Separate from the output-free protocol log. Only the first connection runs discovery.
    pub soak: Option<std::sync::Mutex<Vec<serde_json::Value>>>,
    pub advertising: AtomicBool,
    pub hz400: bool,
    pub study: Option<Study>,
    /// Only set for the standalone, output-free protocol diagnostic.
    pub protocol: Option<std::sync::Mutex<Vec<serde_json::Value>>>,
    pub received: AtomicU64,
    pub rssi: std::sync::Mutex<Option<i8>>,
    pub read_failure: std::sync::Mutex<Option<String>>,
    pub rearm_attempts: AtomicU64,
    pub rearm_errors: AtomicU64,
    pub keep: AtomicBool,
    pub fallback: AtomicBool,
    pub sent: AtomicU64,
    pub write_errors: AtomicU64,
    pub notifications: AtomicU64,
    pub reads: AtomicU64,
    pub latest: std::sync::Mutex<Option<(u64, Vec<u8>)>>,
    pub read_errors: AtomicU64,
    pub active: AtomicBool,
    pub armed: AtomicU64,
    pub restored: AtomicU64,
}
impl Probe {
    pub fn counts(&self) -> [u64; 5] {
        [
            &self.sent,
            &self.write_errors,
            &self.notifications,
            &self.reads,
            &self.read_errors,
        ]
        .map(|x| x.load(Relaxed))
    }
}
pub(crate) fn idle(tid: u8) -> [u8; 42] {
    let mut packet = [0; 42];
    packet[1] = 0x50 | (tid & 15);
    packet[4..6].copy_from_slice(&[0x10, 0x1e]);
    packet
}

#[test]
fn idle_has_no_active_amplitude() {
    assert_eq!(&idle(17)[..7], &[0, 81, 0, 0, 16, 30, 0]);
    assert!(idle(15)[7..].iter().all(|x| *x == 0));
}

/// Per-radio bounded raw GATT capture, shared epoch set by the idle CLI.
#[derive(Debug, Default)]
pub struct Study {
    pub start_us: AtomicU64,
    pub last_common_us: AtomicU64,
    pub frames: std::sync::Mutex<Vec<StudyFrame>>,
}

#[derive(Debug)]
pub struct StudyFrame {
    pub us: u64,
    pub common: bool,
    pub bytes: Vec<u8>,
}
