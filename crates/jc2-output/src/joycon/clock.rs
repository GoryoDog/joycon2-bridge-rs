//! A single absolute grid for both interrupt endpoints. Never enqueue a backlog
//! of ticks during scheduler stalls, and never block the async USB/IP worker.
use std::{
    io, thread,
    time::{Duration, Instant},
};
use tokio::sync::watch;

#[cfg(windows)]
struct Wait(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Wait {
    fn new() -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::*;
        // SAFETY: unnamed, non-inheritable handle owned by this thread.
        let h = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(h))
    }
    fn sleep(&self, delay: Duration) -> io::Result<()> {
        use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::*};
        // Negative relative due time in 100 ns units. Re-arm from the absolute
        // grid each time since Windows periodic timers take whole milliseconds.
        let due = -(delay.as_nanos().div_ceil(100) as i64);
        // SAFETY: valid private handle, stack due time and no callback.
        if unsafe { SetWaitableTimer(self.0, &due, 0, None, std::ptr::null(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { WaitForSingleObject(self.0, 500) } != WAIT_OBJECT_0 {
            return Err(io::Error::other("HID timer wait failed"));
        }
        Ok(())
    }
}
#[cfg(windows)]
impl Drop for Wait {
    fn drop(&mut self) {
        // SAFETY: sole owner, no outstanding waits.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
#[cfg(not(windows))]
struct Wait;
#[cfg(not(windows))]
impl Wait {
    fn new() -> io::Result<Self> {
        Ok(Self)
    }
    fn sleep(&self, delay: Duration) -> io::Result<()> {
        thread::sleep(delay);
        Ok(())
    }
}

fn slot(elapsed: Duration, period: Duration) -> u64 {
    (elapsed.as_nanos() / period.as_nanos()) as u64
}
pub(super) type Pulse = watch::Receiver<u64>;
pub(super) fn start(period: Duration) -> io::Result<Pulse> {
    let (tx, rx) = watch::channel(0);
    let (ready, started) = std::sync::mpsc::sync_channel(1);
    thread::Builder::new()
        .name("jc2-hid-clock".into())
        .spawn(move || {
            let wait = match Wait::new() {
                Ok(w) => w,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            if ready.send(Ok(())).is_err() {
                return;
            }
            let origin = Instant::now();
            let mut next = period;
            while !tx.is_closed() {
                let delay = next.saturating_sub(origin.elapsed());
                if !delay.is_zero() && wait.sleep(delay).is_err() {
                    break;
                }
                let elapsed = origin.elapsed();
                if elapsed < next {
                    continue;
                }
                let current = slot(elapsed, period);
                if tx.send(current).is_err() {
                    break;
                }
                next = Duration::from_micros((current + 1) * period.as_micros() as u64);
            }
        })?;
    started
        .recv()
        .map_err(|_| io::Error::other("HID clock startup failed"))??;
    Ok(rx)
}

pub(super) enum Clock {
    Precise(Pulse, u64),
    Normal(tokio::time::Interval),
}
impl Clock {
    pub(super) fn new(pulse: Option<Pulse>, period: Duration) -> Self {
        if let Some(mut rx) = pulse {
            let start = *rx.borrow_and_update();
            return Self::Precise(rx, start);
        }
        let mut timer = tokio::time::interval(period);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        Self::Normal(timer)
    }
    pub(super) async fn tick(&mut self) -> io::Result<u64> {
        match self {
            Self::Precise(rx, prev) => {
                rx.changed()
                    .await
                    .map_err(|_| io::Error::other("HID clock stopped"))?;
                let current = *rx.borrow_and_update();
                let missed = current.saturating_sub(*prev + 1);
                *prev = current;
                Ok(missed)
            }
            Self::Normal(timer) => {
                timer.tick().await;
                Ok(0)
            }
        }
    }
}

#[test]
fn grid_skips_late_slots_without_phase_drift() {
    let p = Duration::from_micros(2500);
    for (us, n) in [
        (2499, 0),
        (2500, 1),
        (15625, 6),
        (17500, 7),
        (1_000_000, 400),
        (3_600_000_000, 1_440_000),
    ] {
        assert_eq!(slot(Duration::from_micros(us), p), n)
    }
}
