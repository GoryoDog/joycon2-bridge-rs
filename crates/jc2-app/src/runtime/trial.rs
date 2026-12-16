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

type Counts = Arc<[jc2_output::HidMeter; 2]>;
fn schedule(sec: u64, soak: bool) -> &'static str {
    if !soak {
        return phase(sec);
    }
    match sec {
        0..10 => "05 · Leave both flat and still",
        10..70 => "05 · Slowly rotate both on all axes",
        70..90 => "05 · Rest flat again",
        90..120 => "05 · Test Steam controls and rumble",
        _ => "05 · Use normally",
    }
}
#[derive(Default)]
struct Radio {
    motor: Arc<jc2_core::feedback::Motor>,
    probe: Arc<Probe>,
    hid: u64,
    hid_windows: u64,
    hid_hz: f64,
    hid_stats: [u64; 4],
    counter05: Option<u32>,
    changes05: u64,
    distinct_windows: u64,
    rest: Vec<jc2_transport::trial::StudyFrame>,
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
    robust: Option<magnetic::RobustCandidate>,
    window: jc2_codec::RestWindow,
    bias: [Option<[f64; 3]>; 2],
    last_len: Option<usize>,
    online: bool,
}
fn hid_stats(m: &jc2_output::HidMeter) -> [u64; 4] {
    [&m.submitted, &m.ticks, &m.missed, &m.idle].map(|n| n.load(Relaxed))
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
        if self.probe.soak.is_some() {
            if !matches!(bytes.len(), 60 | 63) {
                return;
            }
            let counter = u32::from_le_bytes(bytes[..4].try_into().unwrap());
            if let Some(prev) = self.counter05.replace(counter) {
                if prev == counter {
                    self.duplicates += 1
                } else {
                    self.changes05 += 1
                }
            }
            if let Some(last) = self.last_us.replace(us) {
                self.max_gap = self.max_gap.max(us.saturating_sub(last));
            }
            self.online = true;
            if (10..70).contains(&sec)
                && self.fit.is_none()
                && let Some(v) = magnetic::xyz(bytes)
            {
                self.sweep
                    .get_or_insert_with(|| magnetic::Sweep::start(us))
                    .collect(us, v);
            }
            if (2..10).contains(&sec) || (73..90).contains(&sec) {
                let i = usize::from(sec >= 73);
                if self.bias[i].is_none() && self.rest.len() < 6000 {
                    self.rest.push(jc2_transport::trial::StudyFrame {
                        us,
                        common: true,
                        bytes: bytes.to_vec(),
                    });
                    if self.rest.len().is_multiple_of(100)
                        && let Some(v) = study::rest(
                            &self
                                .rest
                                .iter()
                                .filter(|f| us.saturating_sub(f.us) <= 3_000_000)
                                .collect::<Vec<_>>(),
                        )
                    {
                        self.bias[i] = Some(v.map(f64::to_radians));
                        self.bias_sec[i] = Some(sec);
                    }
                }
            }
        } else if !read {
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
                if self.probe.soak.is_none() && (960..1020).contains(&sec) && self.fit.is_none() {
                    self.fit = self
                        .sweep
                        .get_or_insert_with(|| magnetic::Sweep::start(us))
                        .push(us, v);
                }
            }
        }
    }
    fn schedule(&self, side: Side, sec: u64, changes: u64) {
        if self.probe.soak.is_some() {
            return;
        }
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
        if let Some(log) = &self.probe.soak {
            let rows = log.lock().unwrap();
            return json!({"source":"05","rumble_columns":["requests","active","sent","errors","unsupported"],"rumble_total":self.motor.counts(),"magnetic_robust_candidate":self.robust,"magnetic_samples":self.sweep.as_ref().map_or(0,magnetic::Sweep::count),"magnetic_span_counts":self.sweep.as_ref().map(magnetic::Sweep::spans),"initial_wake":crate::protocol::wake_summary(&rows),"stages":*rows,"gyro_estimate_sec":self.bias_sec,"gyro_before_after_rad_s":self.bias,"residual_deg_s":residual,"magnetic_candidate":self.fit,"usbip_input_reports":self.hid,"usbip_380_420_windows":self.hid_windows,"near_400hz_at_2_5ms_windows":self.at_target,"advancing_windows":self.distinct_windows,"windows":self.windows,"repeats05":self.duplicates,"armed":self.probe.armed.load(Relaxed),"restored":self.probe.restored.load(Relaxed),"restore_pending":self.probe.active.load(Relaxed)});
        }
        json!({"gyro_estimate_sec":self.bias_sec,"startup_notify05":self.startup_notify05,"live_notify05":self.live_notify05,"other_notify05":self.other_notify05,"near_200hz_at_5ms_windows":self.at_target,"windows":self.windows,"counter_missing":self.missing,"duplicates":self.duplicates,"losses_off_on":self.losses,"gyro_before_after_rad_s":self.bias,"residual_deg_s":residual,"magnetic_candidate":self.fit,
        "armed":self.probe.armed.load(Relaxed),"restored":self.probe.restored.load(Relaxed),"restore_pending":self.probe.active.load(Relaxed),"counts":self.probe.counts()})
    }
}
pub(super) struct Trial {
    pub(super) soak: Option<Counts>,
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
        Self::create(dir, s, None)
    }
    pub(super) fn create(
        dir: &Path,
        s: &EngineSnapshot,
        soak: Option<Counts>,
    ) -> Result<Self, String> {
        let prefix = if soak.is_some() { "soak05" } else { "trial" };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis();
        let mut writer = BufWriter::new(new_jsonl(&dir.join(format!("{prefix}-{stamp}.jsonl")))?);
        write_event(
            &mut writer,
            &json!({"version":s.version,"mock":s.mock,"trial":prefix,"target_us":if soak.is_some(){2500}else{5000},"counts":["keep_sent","keep_errors","notify05","read05","read_errors"]}),
        )?;
        Ok(Self {
            writer,
            radios: s
                .controllers
                .keys()
                .map(|id| {
                    (
                        id.clone(),
                        Radio {
                            probe: Arc::new(Probe {
                                hz400: soak.is_some(),
                                soak: soak.as_ref().map(|_| Default::default()),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
            soak,
            start: None,
            last: 0,
            sec: 0,
            created: jc2_transport::host_micros(),
            max_send_us: 0,
            output_count: 0,
        })
    }
    pub(super) fn set_motor(&mut self, id: &ControllerId, motor: Arc<jc2_core::feedback::Motor>) {
        self.radios.get_mut(id).unwrap().motor = motor;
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
            } => {
                let r = self
                    .radios
                    .get_mut(controller_id)
                    .ok_or("unconfigured trial source")?;
                if self.soak.is_some() {
                    r.max_queue_us = r.max_queue_us.max(now.saturating_sub(*received_micros));
                }
                r.common(self.sec, *received_micros, bytes, false);
            }
            TransportEvent::State {
                controller_id: Some(id),
                state,
                detail,
                ..
            } => {
                let r = self.radios.get_mut(id).unwrap();
                if *state == AdapterState::Disconnected {
                    if self.soak.is_none() && r.online && self.start.is_some() && self.sec < 600 {
                        r.losses[usize::from(r.probe.keep.load(Relaxed))] += 1;
                    }
                    r.counter05 = None;
                    r.rest.clear();
                    r.online = false;
                    r.first_side_us = None;
                    r.last_us = None;
                    r.probe.rssi.lock().unwrap().take();
                    r.last_counter = None;
                    r.last_read = None;
                    r.probe.latest.lock().unwrap().take();
                    r.window = Default::default();
                    if self.soak.is_none() || self.sec < 70 {
                        r.sweep = None;
                    }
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
            if !s.controllers.values().all(|v| v.state == "streaming")
                || (self.soak.is_some() && !self.radios.values().all(|r| r.online))
            {
                s.phase = if self.soak.is_some() {
                    self.radios
                        .iter()
                        .map(|(id, r)| {
                            let view = &s.controllers[id];
                            let step = if r.online {
                                "receiving"
                            } else if view.disconnects > 0 {
                                "retry · hold SYNC"
                            } else {
                                crate::protocol::progress(
                                    &r.probe.soak.as_ref().unwrap().lock().unwrap(),
                                )
                            };
                            format!("{:?}: {step}", view.side)
                        })
                        .collect::<Vec<_>>()
                        .join(" · ")
                } else {
                    "Trial · waiting for both inputs".into()
                };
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
                if let Some(counts) = &self.soak {
                    let m = &counts[usize::from(v.side == Side::Right)];
                    r.hid = m.completed.load(Relaxed);
                    r.hid_stats = hid_stats(m);
                    m.max_gap_us.store(0, Relaxed);
                    r.changes05 = 0;
                    write_event(
                        &mut self.writer,
                        &json!({"side":v.side,"initial_wake":r.summary()["initial_wake"]}),
                    )?;
                }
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
        if sec == self.sec && !s.phase.starts_with("Trial") && self.start != Some(now) {
            return Ok(false);
        }
        if sec != self.sec {
            for (id, r) in &mut self.radios {
                let v = s.controllers.get_mut(id).unwrap();
                let counts = r.probe.counts();
                let delta: Vec<_> = counts.iter().zip(r.last).map(|(a, b)| a - b).collect();
                let hz = (v.reports - r.reports) as f64 * 1e6 / (now - self.last) as f64;
                let rx = r.probe.received.load(Relaxed);
                r.windows += 1;
                if let Some(counts) = &self.soak {
                    let m = &counts[usize::from(v.side == Side::Right)];
                    if self.sec < 70
                        && sec >= 70
                        && let Some(sweep) = &r.sweep
                    {
                        r.fit = sweep.strict();
                        if r.fit.is_none() {
                            r.robust = sweep.robust();
                        }
                    }
                    let total = m.completed.load(Relaxed);
                    let stats = hid_stats(m);
                    let [requests, ticks, missed, idle] =
                        std::array::from_fn(|i| stats[i] - r.hid_stats[i]);
                    r.hid_stats = stats;
                    let scale = 1e6 / (now - self.last) as f64;
                    let output_hz = (total - r.hid) as f64 * scale;
                    r.hid_hz = output_hz;
                    if (380.0..=420.0).contains(&output_hz) {
                        r.hid_windows += 1;
                    }
                    let advancing = r.changes05 as f64 * scale;
                    if r.online && v.state == "streaming" {
                        v.report_rate_hz = Some(hz);
                    }
                    if (340.0..=460.0).contains(&advancing) {
                        r.distinct_windows += 1;
                        if v.connection_interval_us == Some(2500) && (340.0..=460.0).contains(&hz) {
                            r.at_target += 1;
                        }
                    }
                    write_event(
                        &mut self.writer,
                        &json!({"source":"05","rumble_total":r.motor.counts(),"sec":sec,"phase":schedule(self.sec,true),"side":v.side,"at_us":now,"rx05":rx-r.last_rx,"hz":hz,"changes_hz":advancing,"repeats_total":r.duplicates,"usbip_input_hz":output_hz,"usbip_submit_hz":requests as f64*scale,"usbip_tick_hz":ticks as f64*scale,"usbip_missed_slots":missed,"usbip_empty_slots":idle,"usbip_max_gap_us":m.max_gap_us.swap(0,Relaxed),"interval_us":v.connection_interval_us,"max_gap_us":r.max_gap,"max_queue_us":r.max_queue_us,"global_output_events":self.output_count,"global_max_send_us":self.max_send_us,"button_changes":r.button_changes,"stick_changes":r.stick_changes,"valid_mag":r.valid,"mag_changes":r.changed,"disconnects":v.disconnects,"online":r.online,"rssi_dbm":*r.probe.rssi.lock().unwrap(),"refreshes":r.probe.rearm_attempts.load(Relaxed)}),
                    )?;
                    r.hid = total;
                    r.changes05 = 0;
                    if schedule(self.sec, true) != schedule(sec, true) {
                        r.rest.clear();
                    }
                } else {
                    if v.connection_interval_us == Some(5000) && (170.0..=230.0).contains(&hz) {
                        r.at_target += 1;
                    }
                    write_event(
                        &mut self.writer,
                        &json!({"side_rx":rx-r.last_rx,"max_queue_us":r.max_queue_us,"button_changes":r.button_changes,"stick_changes":r.stick_changes,"global_max_send_us":self.max_send_us,"global_output_events":self.output_count,"rssi_dbm":*r.probe.rssi.lock().unwrap(),"common_error":r.probe.read_failure.lock().unwrap().take(),"refreshes":r.probe.rearm_attempts.load(Relaxed),"refresh_errors":r.probe.rearm_errors.load(Relaxed),"counter_missing_total":r.missing,"duplicates_total":r.duplicates,"notify_changes":r.notify_changes,"read_changes":r.read_changes,"sec":sec,"at_us":now,"phase":phase(self.sec),"side":v.side,"hz":hz,"interval_us":v.connection_interval_us,"max_gap_us":r.max_gap,"online":r.online,"disconnects":v.disconnects,"keep":r.probe.keep.load(Relaxed),"counts":delta,"valid05":r.valid,"changes05":r.changed,"length05":r.last_len,"motion_errors":v.motion_errors}),
                    )?;
                }
                if [120, 300, 600, 900, 1200, 1800, 3600][usize::from(self.soak.is_none())..]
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
        s.phase = format!(
            "{} · {:02}:{:02} / 60:00",
            schedule(sec, self.soak.is_some()),
            sec / 60,
            sec % 60
        );
        if self.soak.is_some() && sec > 0 {
            let mut hz = [0.; 2];
            for (id, r) in &self.radios {
                hz[usize::from(s.controllers[id].side == Side::Right)] = r.hid_hz;
            }
            s.phase
                .push_str(&format!(" · USB/IP L {:.0} R {:.0} Hz", hz[0], hz[1]));
        }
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
    fn late_sweep_counts_motion_until_seventy_seconds() {
        let mut r = Radio {
            probe: Arc::new(Probe {
                hz400: true,
                soak: Some(Default::default()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut b = [0; 63];
        for i in 1..=100u8 {
            b[25] = i;
            r.common(50, 50_000_000 + u64::from(i) * 20000, &b, false);
        }
        b[25] = 200;
        r.common(70, 70_000_000, &b, false);
        assert_eq!(r.summary()["magnetic_samples"], 99);
        assert_eq!(r.summary()["magnetic_span_counts"], json!([98, 0, 0]));
        assert!(schedule(69, true).contains("rotate"));
        assert!(schedule(90, true).contains("rumble"));
    }
    #[test]
    fn soak_uses_a_stationary_tail_and_never_enables_reads() {
        let mut r = Radio {
            probe: Arc::new(Probe {
                hz400: true,
                soak: Some(Default::default()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut b = [0; 63];
        b[53] = 16;
        for i in 0..2000u64 {
            b[54] = if i < 300 { 100 } else { 2 };
            r.common(2 + i / 400, 2_000_000 + 2500 * i, &b, false);
        }
        let bias = r.bias[0].unwrap();
        assert!((bias[0].to_degrees() - 4000. / 32767.).abs() < 1e-6);
        assert!(r.bias[1].is_none());
        r.schedule(Side::Left, 700, 0);
        assert!(!r.probe.fallback.load(Relaxed));
        assert!(!r.probe.keep.load(Relaxed));
    }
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
