//! A single monotonic schedule. No test ever changes the saved calibration.
use super::*;
use jc2_transport::trial::Probe;
use serde_json::json;
use std::sync::atomic::Ordering::Relaxed;

fn phase(sec: u64) -> &'static str {
    match sec {
        0..300 => "P0 · Left keepalive",
        300..600 => "P0 · Right keepalive",
        600..900 => "P1 · Concurrent 05",
        900..960 => "P2 · Rest both flat",
        960..1020 => "P2 · Slowly rotate both on all axes",
        1020..1200 => "P2 · Rest both flat again",
        _ => "Soak · Use normally",
    }
}

#[derive(Default)]
struct Radio {
    probe: Arc<Probe>,
    last: [u64; 5],
    reports: u64,
    first_side_us: Option<u64>,
    startup_notify05: u64,
    live_notify05: u64,
    other_notify05: u64,
    bias_sec: [Option<u64>; 2],
    last_us: Option<u64>,
    max_gap: u64,
    last_rx: u64,
    max_queue_us: u64,
    button_changes: u64,
    stick_changes: u64,
    last_counter: Option<u8>,
    missing: u64,
    duplicates: u64,
    at_target: u64,
    windows: u64,
    notify_changes: u64,
    read_changes: u64,
    last_read: Option<[i16; 3]>,
    losses: [u64; 2],
    valid: u64,
    changed: u64,
    prev: Option<[i16; 3]>,
    sweep: Option<magnetic::Sweep>,
    fit: Option<jc2_core::MagneticCalibration>,
    window: jc2_codec::RestWindow,
    bias: [Option<[f64; 3]>; 2],
    last_len: Option<usize>,
    online: bool,
}
impl Radio {
    fn counter(&mut self, n: u8) {
        if let Some(last) = self.last_counter.replace(n) {
            match n.wrapping_sub(last) {
                0 => self.duplicates += 1,
                d => self.missing += u64::from(d - 1),
            }
        }
    }
    fn common(&mut self, sec: u64, us: u64, bytes: &[u8], read: bool) {
        if !read {
            if self
                .first_side_us
                .is_none_or(|first| us.saturating_sub(first) < 1_000_000)
            {
                self.startup_notify05 += 1;
            } else if self
                .last_us
                .is_some_and(|last| us.abs_diff(last) <= 100_000)
            {
                self.live_notify05 += 1;
            } else {
                self.other_notify05 += 1;
            }
        }
        self.last_len = Some(bytes.len());
        if let Some(v) = magnetic::xyz(bytes) {
            self.valid += 1;
            let previous = if read {
                &mut self.last_read
            } else {
                &mut self.prev
            };
            if previous.replace(v) != Some(v) {
                if read {
                    self.read_changes += 1;
                } else {
                    self.notify_changes += 1;
                }
                self.changed += 1;
                if (960..1020).contains(&sec) && self.fit.is_none() {
                    self.fit = self
                        .sweep
                        .get_or_insert_with(|| magnetic::Sweep::start(us))
                        .push(us, v);
                }
            }
        }
    }
    fn schedule(&self, side: Side, sec: u64, changes: u64) {
        let enabled = match sec {
            0..300 => side == Side::Left,
            300..600 => side == Side::Right,
            _ => self.losses[1] < self.losses[0] && self.probe.sent.load(Relaxed) > 0,
        };
        self.probe.keep.store(enabled, Relaxed);
        self.probe
            .fallback
            .store((600..1200).contains(&sec) && changes < 2, Relaxed);
    }
    fn summary(&self) -> serde_json::Value {
        let residual = match self.bias {
            [Some(a), Some(b)] => Some(
                b.into_iter()
                    .zip(a)
                    .map(|(x, y)| (x - y).powi(2))
                    .sum::<f64>()
                    .sqrt()
                    .to_degrees(),
            ),
            _ => None,
        };
        json!({"gyro_estimate_sec":self.bias_sec,"startup_notify05":self.startup_notify05,"live_notify05":self.live_notify05,"other_notify05":self.other_notify05,"near_200hz_at_5ms_windows":self.at_target,"windows":self.windows,"counter_missing":self.missing,"duplicates":self.duplicates,"losses_off_on":self.losses,"gyro_before_after_rad_s":self.bias,"residual_deg_s":residual,"magnetic_candidate":self.fit,
        "armed":self.probe.armed.load(Relaxed),"restored":self.probe.restored.load(Relaxed),"restore_pending":self.probe.active.load(Relaxed),"counts":self.probe.counts()})
    }
}
pub(super) struct Trial {
    writer: BufWriter<File>,
    radios: BTreeMap<ControllerId, Radio>,
    start: Option<u64>,
    last: u64,
    sec: u64,
    created: u64,
    max_send_us: u64,
    output_count: u64,
}
impl Trial {
    pub fn new(dir: &Path, s: &EngineSnapshot) -> Result<Self, String> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis();
        let mut writer = BufWriter::new(new_jsonl(&dir.join(format!("trial-{stamp}.jsonl")))?);
        write_event(
            &mut writer,
            &json!({"version":s.version,"mock":s.mock,"target_us":5000,"counts":["keep_sent","keep_errors","notify05","read05","read_errors"]}),
        )?;
        Ok(Self {
            writer,
            radios: s
                .controllers
                .keys()
                .map(|id| (id.clone(), Radio::default()))
                .collect(),
            start: None,
            last: 0,
            sec: 0,
            created: jc2_transport::host_micros(),
            max_send_us: 0,
            output_count: 0,
        })
    }
    pub fn probe(&self, id: &ControllerId) -> Arc<Probe> {
        self.radios[id].probe.clone()
    }
    pub fn output(&mut self, elapsed: Duration) {
        self.max_send_us = self.max_send_us.max(elapsed.as_micros() as u64);
        self.output_count += 1;
    }
    pub fn activity(&mut self, id: &ControllerId, buttons: bool, stick: bool) {
        let r = self.radios.get_mut(id).unwrap();
        r.button_changes += u64::from(buttons);
        r.stick_changes += u64::from(stick);
    }
    pub fn motion(&mut self, id: &ControllerId, sample: &jc2_codec::MotionSample) {
        if (900..960).contains(&self.sec) || (1020..1200).contains(&self.sec) {
            let r = self.radios.get_mut(id).unwrap();
            let i = usize::from(self.sec >= 1020);
            if r.bias[i].is_none() {
                r.window.push(sample);
                r.bias[i] = r.window.estimate();
                r.bias_sec[i] = r.bias[i].map(|_| self.sec);
            }
        }
    }
    pub fn reset(&mut self, id: &ControllerId) {
        if let Some(r) = self.radios.get_mut(id) {
            r.window = Default::default();
        }
    }
    pub fn observe(
        &mut self,
        event: &TransportEvent,
        s: &EngineSnapshot,
        now: u64,
    ) -> Result<(), String> {
        match event {
            TransportEvent::Report(f) => {
                let r = self.radios.get_mut(&f.controller_id).unwrap();
                r.first_side_us.get_or_insert(f.received_micros);
                if let Some(last) = r.last_us.replace(f.received_micros) {
                    r.max_gap = r.max_gap.max(f.received_micros.saturating_sub(last));
                }
                if let Some(n) = f.bytes.first() {
                    r.counter(*n);
                }
                r.max_queue_us = r.max_queue_us.max(now.saturating_sub(f.received_micros));
                r.online = true;
            }
            TransportEvent::Common {
                controller_id,
                received_micros,
                bytes,
                ..
            } => self.radios.get_mut(controller_id).unwrap().common(
                self.sec,
                *received_micros,
                bytes,
                false,
            ),
            TransportEvent::State {
                controller_id: Some(id),
                state,
                detail,
                ..
            } => {
                let r = self.radios.get_mut(id).unwrap();
                if *state == AdapterState::Disconnected {
                    if r.online && self.start.is_some() && self.sec < 600 {
                        r.losses[usize::from(r.probe.keep.load(Relaxed))] += 1;
                    }
                    r.online = false;
                    r.first_side_us = None;
                    r.last_us = None;
                    r.probe.rssi.lock().unwrap().take();
                    r.last_counter = None;
                    r.last_read = None;
                    r.probe.latest.lock().unwrap().take();
                    r.window = Default::default();
                    r.sweep = None;
                    r.prev = None;
                }
                write_event(
                    &mut self.writer,
                    &json!({"at_us":now,"side":s.controllers[id].side,"state":state,"reason":detail}),
                )?;
                if *state == AdapterState::Failed {
                    return Err(format!(
                        "Trial stopped: {}",
                        detail.as_deref().unwrap_or("adapter failure")
                    ));
                }
            }
            TransportEvent::LinkParameters {
                controller_id,
                interval_us,
                att_mtu,
                ..
            } => write_event(
                &mut self.writer,
                &json!({"at_us":now,"side":s.controllers[controller_id].side,"interval_us":interval_us,"mtu":att_mtu}),
            )?,
            _ => {}
        }
        Ok(())
    }
    pub fn tick(&mut self, s: &mut EngineSnapshot, now: u64) -> Result<bool, String> {
        if self.start.is_none() {
            if !s.controllers.values().all(|v| v.state == "streaming") {
                s.phase = "Trial · waiting for both inputs".into();
                if now.saturating_sub(self.created) >= 120_000_000 {
                    return Err("Trial timed out waiting for both inputs".into());
                }
                return Ok(false);
            }
            write_event(
                &mut self.writer,
                &json!({"started_us":now,"schedule_seconds":3600}),
            )?;
            self.start = Some(now);
            self.last = now;
            for (id, r) in &mut self.radios {
                let v = &s.controllers[id];
                r.reports = v.reports;
                r.max_gap = 0;
                r.missing = 0;
                r.duplicates = 0;
                r.notify_changes = 0;
                r.read_changes = 0;
                r.valid = 0;
                r.changed = 0;
                r.last = r.probe.counts();
                r.last_rx = r.probe.received.load(Relaxed);
                r.button_changes = 0;
                r.stick_changes = 0;
                r.max_queue_us = 0;
                r.schedule(v.side, 0, 0);
            }
        }
        let elapsed = now - self.start.unwrap();
        let sec = elapsed / 1_000_000;
        for r in self.radios.values_mut() {
            let read = r.probe.latest.lock().unwrap().take();
            if let Some((us, b)) = read {
                r.common(self.sec, us, &b, true);
            }
        }
        if sec == self.sec && !s.phase.starts_with("Trial") {
            return Ok(false);
        }
        if sec != self.sec {
            for (id, r) in &mut self.radios {
                let v = &s.controllers[id];
                let counts = r.probe.counts();
                let delta: Vec<_> = counts.iter().zip(r.last).map(|(a, b)| a - b).collect();
                let hz = (v.reports - r.reports) as f64 * 1e6 / (now - self.last) as f64;
                let rx = r.probe.received.load(Relaxed);
                r.windows += 1;
                if v.connection_interval_us == Some(5000) && (170.0..=230.0).contains(&hz) {
                    r.at_target += 1;
                }
                write_event(
                    &mut self.writer,
                    &json!({"side_rx":rx-r.last_rx,"max_queue_us":r.max_queue_us,"button_changes":r.button_changes,"stick_changes":r.stick_changes,"global_max_send_us":self.max_send_us,"global_output_events":self.output_count,"rssi_dbm":*r.probe.rssi.lock().unwrap(),"common_error":r.probe.read_failure.lock().unwrap().take(),"refreshes":r.probe.rearm_attempts.load(Relaxed),"refresh_errors":r.probe.rearm_errors.load(Relaxed),"counter_missing_total":r.missing,"duplicates_total":r.duplicates,"notify_changes":r.notify_changes,"read_changes":r.read_changes,"sec":sec,"at_us":now,"phase":phase(self.sec),"side":v.side,"hz":hz,"interval_us":v.connection_interval_us,"max_gap_us":r.max_gap,"online":r.online,"disconnects":v.disconnects,"keep":r.probe.keep.load(Relaxed),"counts":delta,"valid05":r.valid,"changes05":r.changed,"length05":r.last_len,"motion_errors":v.motion_errors}),
                )?;
                if [300, 600, 900, 1200, 1800, 3600]
                    .iter()
                    .any(|&t| self.sec < t && sec >= t)
                {
                    write_event(
                        &mut self.writer,
                        &json!({"checkpoint":sec,"side":v.side,"summary":r.summary()}),
                    )?;
                }
                r.last_rx = rx;
                r.button_changes = 0;
                r.stick_changes = 0;
                r.max_queue_us = 0;
                r.schedule(v.side, sec, r.notify_changes);
                r.notify_changes = 0;
                r.read_changes = 0;
                r.last = counts;
                r.reports = v.reports;
                r.max_gap = 0;
                r.changed = 0;
                r.valid = 0;
                r.last_len = None;
                if phase(self.sec) != phase(sec) {
                    r.window = Default::default();
                }
            }
            self.writer.flush().map_err(|e| e.to_string())?;
            self.max_send_us = 0;
            self.output_count = 0;
            self.last = now;
            self.sec = sec;
        }
        s.phase = format!("{} · {:02}:{:02} / 60:00", phase(sec), sec / 60, sec % 60);
        Ok(sec >= 3600)
    }
    pub fn finish(&mut self, s: &EngineSnapshot, failed: bool) -> Result<(), String> {
        let pending = self.radios.values().any(|r| r.probe.active.load(Relaxed));
        for (id, r) in &self.radios {
            write_event(
                &mut self.writer,
                &json!({"end_sec":self.sec,"completed":self.sec>=3600&&!failed&&!pending,"side":s.controllers[id].side,"summary":r.summary()}),
            )?;
        }
        self.writer.flush().map_err(|e| e.to_string())?;
        if pending {
            return Err(
                "RAM restore unconfirmed. Unplug and reinsert the dedicated UB500 adapters.".into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_duplicates_and_separate_common_sources() {
        let mut r = Radio::default();
        for n in [254, 255, 0, 0, 3] {
            r.counter(n);
        }
        assert_eq!((r.missing, r.duplicates), (2, 1));
        for n in 1..=5 {
            let mut bytes = [0; 60];
            bytes[25] = n;
            r.common(960, 1000000, &bytes, true);
        }
        assert_eq!((r.read_changes, r.notify_changes), (5, 0));
        r.schedule(Side::Left, 960, r.notify_changes);
        assert!(r.probe.fallback.load(Relaxed));
        r.schedule(Side::Left, 1200, 0);
        assert!(!r.probe.fallback.load(Relaxed));
    }

    #[test]
    fn common_notifications_distinguish_startup_stream_and_stall() {
        let mut r = Radio::default();
        r.common(0, 5, &[], false);
        r.first_side_us = Some(10);
        r.last_us = Some(1_000_000);
        r.common(0, 999_999, &[], false);
        r.common(1, 1_000_010, &[], true);
        r.common(1, 1_000_011, &[], false);
        r.common(1, 1_200_000, &[], false);
        assert_eq!(
            (r.startup_notify05, r.live_notify05, r.other_notify05),
            (2, 1, 1)
        );
    }
}
