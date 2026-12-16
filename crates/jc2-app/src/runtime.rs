mod calibration;
mod magnetic;
pub(crate) mod study;
mod trial;
use crate::{
    ipc::{self, EngineCommand, Message, Reply},
    storage,
};
use calibration::{CalibrationJob, Session};
use jc2_codec::{BiasCalibration, BiasOrigin, DECODER_REVISION, Decoder, MotionConfig};
use jc2_core::{
    BridgeConfig, Button, ControllerId, MappingEngine, OperatingMode, OutputEvent, RawReport,
    ReportFormat, Side,
};
use jc2_output::{RecordingSink, Sink, ViiperConfig, ViiperSink};
use jc2_transport::{
    AdapterBinding, AdapterState, AdapterWorker, BluetoothAddress, BluetoothAddressKind,
    TransportEvent, TransportOptions,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControllerView {
    pub side: Side,
    pub state: String,
    pub reports: u64,
    #[serde(default)]
    pub report_rate_hz: Option<f64>,
    pub motion_samples: u64,
    pub motion_errors: u64,
    pub last_received_micros: u64,
    pub buttons: Vec<Button>,
    pub stick_raw: [u16; 2],
    pub gyro_rad_s: Option<[f64; 3]>,
    pub accel_m_s2: Option<[f64; 3]>,
    pub config_origin: String,
    pub connection_interval_us: Option<u64>,
    pub att_mtu: Option<u16>,
    pub calibration: String,
    #[serde(default)]
    pub magnetic_status: String,
    #[serde(default)]
    pub magnetic_raw: Option<[i16; 3]>,
    #[serde(default)]
    pub magnetic_corrected: Option<[f64; 3]>,
    #[serde(default)]
    pub disconnects: u64,
    #[serde(default)]
    pub last_disconnect: Option<String>,
    pub last_error: Option<String>,
}

impl ControllerView {
    fn new(side: Side) -> Self {
        Self {
            side,
            state: "waiting".into(),
            reports: 0,
            report_rate_hz: None,
            motion_samples: 0,
            motion_errors: 0,
            last_received_micros: 0,
            buttons: vec![],
            stick_raw: [2048, 2048],
            gyro_rad_s: None,
            accel_m_s2: None,
            config_origin: "assumed".into(),
            connection_interval_us: None,
            att_mtu: None,
            calibration: "not calibrated".into(),
            magnetic_status: "disabled".into(),
            magnetic_raw: None,
            magnetic_corrected: None,
            disconnects: 0,
            last_disconnect: None,
            last_error: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct P0Summary {
    pub comparisons: u64,
    pub matches: u64,
    pub incomplete_searches: u64,
    pub last: BTreeMap<ControllerId, (u64, jc2_codec::P0Analysis)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub version: String,
    pub running: bool,
    pub mock: bool,
    pub mode: OperatingMode,
    pub phase: String,
    pub controllers: BTreeMap<ControllerId, ControllerView>,
    pub output_events: u64,
    pub held_keys: usize,
    pub decoder_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p0_analysis: Option<P0Summary>,
    pub recording: bool,
    pub neutralized: bool,
    pub hardware_verified: bool,
    pub messages: Vec<String>,
}

impl EngineSnapshot {
    pub fn new(mock: bool) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").into(),
            running: true,
            mock,
            mode: OperatingMode::BothControllers,
            phase: "starting".into(),
            controllers: BTreeMap::new(),
            output_events: 0,
            held_keys: 0,
            decoder_revision: DECODER_REVISION.into(),
            p0_analysis: None,
            recording: false,
            neutralized: false,
            hardware_verified: false,
            messages: vec![],
        }
    }
    pub fn note(&mut self, message: impl Into<String>) {
        self.messages.push(message.into());
        if self.messages.len() > 24 {
            self.messages.remove(0);
        }
    }
}

/// This stream records decoder inputs in application order. It intentionally
/// omits peers, setup paths, IPC tokens and the rest of the user's settings.
#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
enum CaptureEvent {
    Start {
        version: u32,
        decoder: String,
    },
    Bias {
        id: ControllerId,
        radians_per_second: Option<[f64; 3]>,
        #[serde(default)]
        automatic: bool,
    },
    Common {
        id: ControllerId,
        micros: u64,
        bytes: Vec<u8>,
    },
    Configuration {
        id: ControllerId,
        bytes: Vec<u8>,
    },
    Report {
        report: RawReport,
    },
    Boundary {
        id: ControllerId,
        disconnected: bool,
        micros: u64,
    },
}

fn write_event(writer: &mut impl Write, event: &impl Serialize) -> Result<(), String> {
    serde_json::to_writer(&mut *writer, event).map_err(|e| e.to_string())?;
    writer.write_all(b"\n").map_err(|e| e.to_string())
}

fn new_jsonl(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

struct MotionExport {
    writer: BufWriter<File>,
    steam_scale: bool,
}

/// Shared by real acquisition, explicit mock mode and offline replay. Tests can
/// inject a sink without opening USB, installing a driver or emitting OS input.
pub struct Processor {
    trial: Option<trial::Trial>,
    pub config: BridgeConfig,
    pub snapshot: EngineSnapshot,
    decoders: BTreeMap<ControllerId, Decoder>,
    mapping: MappingEngine,
    sink: Box<dyn Sink>,
    calibration: BTreeMap<ControllerId, CalibrationJob>,
    sessions: BTreeMap<ControllerId, Session>,
    recording: Option<BufWriter<Box<dyn Write + Send>>>,
    export: Option<MotionExport>,
    config_dirty: bool,
    report_watermarks: BTreeMap<ControllerId, u64>,
    terminal_failure: Option<String>,
}

impl Processor {
    pub fn new(config: BridgeConfig, sink: Box<dyn Sink>, mock: bool) -> Result<Self, String> {
        config.validate().map_err(|e| e.to_string())?;
        let mut snapshot = EngineSnapshot::new(mock);
        snapshot.mode = config.mode;
        let mut decoders = BTreeMap::new();
        for controller in &config.controllers {
            let mut decoder = Decoder::default();
            if controller.gyro_bias_calibrated {
                decoder
                    .set_bias(BiasCalibration {
                        radians_per_second: controller.gyro_bias_radians_per_second,
                        origin: BiasOrigin::ExplicitRestCalibration,
                    })
                    .map_err(|e| e.to_string())?;
            }
            decoders.insert(controller.id.clone(), decoder);
            let mut view = ControllerView::new(controller.side);
            if controller.gyro_bias_calibrated {
                view.calibration = "stored fixed calibration".into();
            }
            if config.mapping.magnetic_input {
                view.magnetic_status = if controller.magnetic_calibration.is_some() {
                    "Stored fit"
                } else {
                    "Waiting for magnetic XYZ"
                }
                .into();
            }
            snapshot.controllers.insert(controller.id.clone(), view);
        }
        let mapping = MappingEngine::new(config.mapping.clone(), config.mode);
        let sessions = decoders
            .keys()
            .map(|id| (id.clone(), Session::default()))
            .collect();
        Ok(Self {
            sessions,
            trial: None,
            config,
            snapshot,
            decoders,
            mapping,
            sink,
            calibration: BTreeMap::new(),
            recording: None,
            export: None,
            config_dirty: false,
            report_watermarks: BTreeMap::new(),
            terminal_failure: None,
        })
    }

    fn output(&mut self, events: Vec<OutputEvent>) -> Result<(), String> {
        if let Some(error) = &self.terminal_failure {
            return Err(error.clone());
        }
        for event in events {
            let began = self.trial.as_ref().map(|_| Instant::now());
            if let Err(error) = self.sink.send(&event) {
                self.snapshot.phase = "output failed".into();
                self.snapshot.note(error.to_string());
                self.terminal_failure = Some(error.to_string());
                self.mapping.release_all();
                self.snapshot.held_keys = 0;
                self.snapshot.neutralized = self.sink.neutralize().is_ok();
                return Err(error.to_string());
            }
            if let (Some(t), Some(start)) = (&mut self.trial, began) {
                t.output(start.elapsed());
            }
            self.snapshot.output_events += 1;
        }
        self.snapshot.held_keys = self.mapping.held_key_count();
        Ok(())
    }

    pub fn report(&mut self, report: RawReport) -> Result<(), String> {
        let configured = self
            .config
            .controllers
            .iter()
            .find(|c| c.id == report.controller_id)
            .ok_or("report from an unconfigured controller")?;
        if configured.side != report.side || configured.adapter_id != report.adapter_id {
            return Err("report identity does not match its configured adapter and side".into());
        }
        if self.sessions[&report.controller_id].sweep.is_some() {
            return Ok(());
        }
        if self
            .report_watermarks
            .get(&report.controller_id)
            .is_some_and(|time| report.received_micros <= *time)
        {
            return Ok(());
        }
        self.report_watermarks
            .insert(report.controller_id.clone(), report.received_micros);
        if let Some(writer) = &mut self.recording {
            write_event(
                writer,
                &CaptureEvent::Report {
                    report: report.clone(),
                },
            )?;
        }
        let id = report.controller_id.clone();
        let decoded = match self.decoders.entry(id.clone()).or_default().decode(&report) {
            Ok(value) => value,
            Err(error) => {
                if let Some(t) = &mut self.trial {
                    t.reset(&id);
                }
                self.reset_window(&id);
                self.snapshot.note(format!("{id}: {error}"));
                return Ok(());
            }
        };
        self.start_auto(&id, report.received_micros);
        let view = self
            .snapshot
            .controllers
            .entry(id.clone())
            .or_insert_with(|| ControllerView::new(report.side));
        view.state = "streaming".into();
        view.reports += 1;
        // Count intervals, not the first sample. Exclude setup, reconnect
        // and stale time. Common reports and motion subsamples never enter.
        let now = report.received_micros;
        let epoch = &mut self.sessions.get_mut(&id).unwrap().rate_epoch;
        if now.saturating_sub(view.last_received_micros) > self.config.input_timeout_ms * 1000 {
            *epoch = None;
            view.report_rate_hz = None;
        }
        let (start, count) = *epoch.get_or_insert((now, view.reports));
        let elapsed = now.saturating_sub(start);
        if elapsed >= 1_000_000 {
            view.report_rate_hz =
                Some((view.reports - count) as f64 * 1_000_000.0 / elapsed as f64);
            *epoch = Some((now, view.reports));
        }
        view.last_received_micros = report.received_micros;
        if let Some(t) = &mut self.trial {
            t.activity(
                &id,
                !view.buttons.iter().eq(decoded.controls.buttons.iter()),
                view.stick_raw
                    .iter()
                    .zip(decoded.controls.stick_raw)
                    .any(|(a, b)| a.abs_diff(b) >= 32),
            );
        }
        view.buttons = decoded.controls.buttons.iter().copied().collect();
        view.stick_raw = decoded.controls.stick_raw;
        if let Some(error) = decoded.motion_error {
            view.motion_errors += 1;
            view.last_error = Some(error.to_string());
        }
        let quiet = decoded.controls.buttons.is_empty()
            && decoded
                .controls
                .stick_raw
                .iter()
                .all(|v| v.abs_diff(2048) < 320)
            && decoded
                .controls
                .optical
                .is_none_or(|o| o.dx == 0 && o.dy == 0);
        if decoded.motion.is_none() || !quiet {
            if let Some(t) = &mut self.trial {
                t.reset(&id);
            }
            self.reset_window(&id);
        }
        let mut gyro = [0; 3];
        let mut accel = [0; 3];
        if let Some(last) = decoded.motion.as_ref().and_then(|m| m.samples.last()) {
            if self.calibration.get(&id).is_none_or(|job| job.automatic)
                && let Some(rate) = last.steam_rot_vel_device_xyz()
            {
                gyro = rate.map(|v| v.round() as i16);
            }
            accel = last
                .acceleration_m_s2
                .map(|v| (v * 4096.0 / 9.80665).round() as i16);
        }
        let events = self.mapping.apply_sample(decoded.controls, gyro, accel);
        self.output(events)?;
        if let Some(motion) = decoded.motion {
            if let Some(export) = &mut self.export {
                let mut row = serde_json::json!({
                    "controller_id":id,
                    "side":report.side,
                    "received_micros":report.received_micros,
                    "session_id":decoded.session_id,
                    "sequence":decoded.sequence,
                    "motion":motion
                });
                if export.steam_scale {
                    row["steam_rot_vel_device_xyz"] = serde_json::json!(
                        motion
                            .samples
                            .iter()
                            .map(jc2_codec::MotionSample::steam_rot_vel_device_xyz)
                            .collect::<Vec<_>>()
                    );
                }
                write_event(&mut export.writer, &row)?;
            }
            if let (Some(summary), Some(observation)) =
                (&mut self.snapshot.p0_analysis, motion.p0_analysis)
            {
                summary.comparisons += 1;
                summary.matches += u64::from(observation.matched);
                summary.incomplete_searches +=
                    u64::from(!observation.matched && !observation.search_complete);
                summary
                    .last
                    .insert(id.clone(), (report.received_micros, observation));
            }
            let view = self
                .snapshot
                .controllers
                .get_mut(&id)
                .expect("inserted view");
            view.config_origin = format!("{:?}", motion.configuration.origin);
            view.motion_samples += motion.samples.len() as u64;
            if let Some(last) = motion.samples.last() {
                view.gyro_rad_s = last.calibrated_angular_velocity_rad_s;
                view.accel_m_s2 = Some(last.acceleration_m_s2);
            }
            for sample in motion.samples {
                if quiet && let Some(t) = &mut self.trial {
                    t.motion(&id, &sample);
                }
                if quiet
                    && let Some(job) = self.calibration.get_mut(&id)
                    && report.received_micros >= job.started
                {
                    job.window.push(&sample);
                }
                if sample.gyro_valid
                    && !sample.recovered_gap
                    && !sample.interval_aliased_possible
                    && self.calibration.get(&id).is_none_or(|job| job.automatic)
                    && let Some(rate) = sample.calibrated_angular_velocity_rad_s
                {
                    let dt = sample.codec_interval_seconds;
                    let events = self
                        .mapping
                        .apply_gyro_delta(&id, rate[1] * dt, rate[0] * dt);
                    self.output(events)?;
                }
            }
        }
        Ok(())
    }

    pub fn event(&mut self, event: TransportEvent, now: u64) -> Result<(), String> {
        let soak = self.trial.as_ref().is_some_and(|t| t.soak.is_some());
        if soak
            && let TransportEvent::Common {
                controller_id,
                adapter_id,
                received_micros,
                bytes,
            } = &event
        {
            if !self
                .config
                .controllers
                .iter()
                .any(|c| c.id == *controller_id && c.adapter_id == *adapter_id)
            {
                return Err("Unexpected common source".into());
            }
            if !matches!(bytes.len(), 60 | 63)
                || *received_micros > now
                || now.saturating_sub(*received_micros) > self.config.input_timeout_ms * 1000
                || self
                    .report_watermarks
                    .get(controller_id)
                    .is_some_and(|t| received_micros <= t)
            {
                return self.tick(now);
            }
        }
        if soak && matches!(event, TransportEvent::Report(_)) {
            return Ok(());
        }
        if let Some(t) = &mut self.trial {
            t.observe(&event, &self.snapshot, now)?;
        }
        match event {
            TransportEvent::Common {
                controller_id,
                adapter_id,
                received_micros,
                bytes,
            } => {
                if (self.trial.is_none() && !self.config.mapping.magnetic_input)
                    || !self
                        .config
                        .controllers
                        .iter()
                        .any(|c| c.id == controller_id && c.adapter_id == adapter_id)
                {
                    return Err("Unexpected common characteristic".into());
                }
                if received_micros <= now
                    && now - received_micros <= self.config.input_timeout_ms * 1000
                    && self
                        .report_watermarks
                        .get(&controller_id)
                        .is_none_or(|t| received_micros > *t)
                {
                    self.common(&controller_id, received_micros, &bytes)?;
                    if soak {
                        let id = &controller_id;
                        let view = self.snapshot.controllers.get_mut(id).unwrap();
                        let Some(frame) =
                            jc2_codec::common::decode(id, view.side, received_micros, &bytes)
                        else {
                            return Ok(());
                        };
                        self.report_watermarks.insert(id.clone(), received_micros);
                        let trial = self.trial.as_mut().unwrap();
                        trial.activity(
                            id,
                            !view.buttons.iter().eq(frame.controls.buttons.iter()),
                            view.stick_raw
                                .iter()
                                .zip(frame.controls.stick_raw)
                                .any(|(a, b)| a.abs_diff(b) >= 32),
                        );
                        view.buttons = frame.controls.buttons.iter().copied().collect();
                        view.stick_raw = frame.controls.stick_raw;
                        view.state = "streaming".into();
                        view.last_received_micros = received_micros;
                        view.reports += 1;
                        view.motion_samples += 1;
                        if !view.config_origin.starts_with("05 nominal") {
                            view.config_origin = "05 nominal ±2000 dps / ±8 g".into();
                            view.calibration = "05 · waiting for stationary reference".into();
                        }
                        view.gyro_rad_s =
                            Some(frame.gyro.map(|v| (v as f64 * 2000. / 32767.).to_radians()));
                        view.accel_m_s2 = Some(frame.accel.map(|v| v as f64 * 9.80665 / 4096.));
                        let (gyro, calibrated) =
                            trial.gyro05(id, frame.gyro, now - received_micros);
                        let status = if calibrated {
                            "05 · session gyro bias applied"
                        } else {
                            "05 · waiting for stationary reference"
                        };
                        if view.calibration != status {
                            view.calibration = status.into();
                        }
                        let events = self.mapping.apply_sample(frame.controls, gyro, frame.accel);
                        self.output(events)?;
                    }
                }
            }
            TransportEvent::Report(report) => {
                if report.received_micros > now
                    || now.saturating_sub(report.received_micros)
                        > self.config.input_timeout_ms * 1000
                {
                    // Expire any held state before considering queued input. A
                    // stalled output must not replay old presses or motion.
                    self.tick(now)?;
                    if self
                        .snapshot
                        .controllers
                        .get(&report.controller_id)
                        .is_some_and(|v| v.state != "streaming")
                    {
                        self.report_watermarks
                            .entry(report.controller_id.clone())
                            .and_modify(|time| *time = (*time).max(now))
                            .or_insert(now);
                    }
                } else {
                    self.report(report)?;
                }
            }
            TransportEvent::State {
                controller_id: Some(id),
                state,
                detail,
                ..
            } => {
                if let Some(view) = self.snapshot.controllers.get_mut(&id) {
                    view.state = format!("{state:?}").to_lowercase();
                    if state == AdapterState::Disconnected {
                        view.disconnects += 1;
                        view.last_disconnect = Some(format!(
                            "{:.1}s · {}",
                            now as f64 / 1e6,
                            detail.as_deref().unwrap_or("link lost")
                        ));
                    }
                    if let Some(detail) = detail {
                        view.last_error = Some(detail);
                    } else if state == AdapterState::Streaming {
                        // Do not show an earlier disconnect as the current failure.
                        view.last_error = None;
                    }
                }
                if matches!(
                    state,
                    AdapterState::Disconnected
                        | AdapterState::Stopped
                        | AdapterState::Failed
                        | AdapterState::Reconnecting
                ) {
                    self.boundary(&id, now, true)?;
                }
            }
            TransportEvent::LinkParameters {
                controller_id,
                interval_us,
                att_mtu,
                ..
            } => {
                if let Some(view) = self.snapshot.controllers.get_mut(&controller_id) {
                    view.connection_interval_us = Some(interval_us);
                    view.att_mtu = Some(att_mtu);
                }
            }
            TransportEvent::MotionConfiguration {
                adapter_id,
                controller_id,
                bytes,
            } => {
                if !self
                    .config
                    .controllers
                    .iter()
                    .any(|c| c.id == controller_id && c.adapter_id == adapter_id)
                {
                    return Err("Motion configuration from an unexpected adapter".into());
                }
                match MotionConfig::parse_response(&bytes) {
                    Ok(config) => self.configure(&controller_id, config)?,
                    Err(error) => self.snapshot.note(format!(
                        "{controller_id}: motion configuration rejected: {error}"
                    )),
                }
            }
            TransportEvent::Diagnostic { message, .. } => self.snapshot.note(message),
            TransportEvent::State {
                detail: Some(detail),
                ..
            } => self.snapshot.note(detail),
            _ => {}
        }
        Ok(())
    }

    fn configure(&mut self, id: &ControllerId, config: MotionConfig) -> Result<(), String> {
        self.reset_window(id);
        let decoder = self
            .decoders
            .get_mut(id)
            .ok_or("Unknown configuration target")?;
        decoder.set_config(config).map_err(|e| e.to_string())?;
        if let Some(writer) = &mut self.recording
            && let Some(bytes) = decoder.config().raw_response.clone()
        {
            write_event(
                writer,
                &CaptureEvent::Configuration {
                    id: id.clone(),
                    bytes,
                },
            )?;
        }
        self.snapshot.controllers.get_mut(id).unwrap().config_origin =
            format!("{:?}", decoder.config().origin);
        Ok(())
    }

    fn boundary(&mut self, id: &ControllerId, now: u64, disconnected: bool) -> Result<(), String> {
        if disconnected {
            self.end_sweep(id, "Magnetic collection interrupted".into());
            self.sessions.get_mut(id).unwrap().gyro_attempted = false;
            self.revert_auto(id)?;
        }
        let decoder = self.decoders.get_mut(id).ok_or("Unknown boundary target")?;
        if disconnected {
            decoder.reset();
        } else {
            decoder.reset_motion_history();
        }
        self.report_watermarks
            .entry(id.clone())
            .and_modify(|t| *t = (*t).max(now))
            .or_insert(now);
        self.calibration.remove(id);
        let view = self.snapshot.controllers.get_mut(id).unwrap();
        self.sessions.get_mut(id).unwrap().rate_epoch = None;
        view.report_rate_hz = None;
        view.buttons.clear();
        view.magnetic_raw = None;
        view.magnetic_corrected = None;
        if !self.snapshot.mock {
            view.calibration = match decoder.bias().origin {
                BiasOrigin::None => "not calibrated",
                BiasOrigin::AutomaticRestCalibration => "Auto calibrated · this connection",
                _ => "stored rest calibration",
            }
            .into();
        }
        view.gyro_rad_s = None;
        view.accel_m_s2 = None;
        view.config_origin = format!("{:?}", decoder.config().origin);
        if !disconnected {
            view.state = "stale".into();
        }
        let events = self.mapping.release_controller(id);
        self.output(events)?;
        if let Some(writer) = &mut self.recording {
            write_event(
                writer,
                &CaptureEvent::Boundary {
                    id: id.clone(),
                    disconnected,
                    micros: now,
                },
            )?;
        }
        Ok(())
    }

    pub fn tick(&mut self, now: u64) -> Result<(), String> {
        let events = self
            .mapping
            .expire(now, self.config.input_timeout_ms * 1000);
        self.output(events)?;
        let stale: Vec<_> = self
            .snapshot
            .controllers
            .iter()
            .filter(|(_, view)| {
                view.state == "streaming"
                    && now.saturating_sub(view.last_received_micros)
                        > self.config.input_timeout_ms * 1000
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.boundary(&id, now, false)?;
        }
        self.check_calibration(now)
    }

    pub fn command(
        &mut self,
        command: EngineCommand,
        now: u64,
        state_dir: &Path,
    ) -> Result<bool, String> {
        if self.trial.is_some()
            && !matches!(
                command,
                EngineCommand::Stop | EngineCommand::Status | EngineCommand::SetRecording { .. }
            )
        {
            return Err("Stop the trial before changing settings.".into());
        }
        match command {
            EngineCommand::Status => {}
            EngineCommand::Stop => return Ok(true),
            EngineCommand::SetMode { mode } => {
                let events = self.mapping.set_mode(mode);
                self.output(events)?;
                self.config.mode = mode;
                self.snapshot.mode = mode;
                self.config_dirty = true;
            }
            EngineCommand::UpdateMapping { settings } => {
                if settings.magnetic_input != self.config.mapping.magnetic_input
                    || settings.auto_magnetic != self.config.mapping.auto_magnetic
                {
                    return Err("Stop the engine to change magnetic collection policy".into());
                }
                let mut candidate = self.config.clone();
                candidate.mapping = settings.clone();
                candidate.validate().map_err(|e| e.to_string())?;
                if settings.auto_gyro != self.config.mapping.auto_gyro {
                    for c in &candidate.controllers {
                        self.sessions.get_mut(&c.id).unwrap().gyro_attempted = false;
                        if !settings.auto_gyro {
                            if self.calibration.get(&c.id).is_some_and(|j| j.automatic) {
                                self.calibration.remove(&c.id);
                            }
                            self.revert_auto(&c.id)?;
                        }
                    }
                }
                let events = self.mapping.set_settings(settings);
                self.output(events)?;
                self.config = candidate;
                self.config_dirty = true;
            }
            EngineCommand::CalibrateMagnetic { controller_id } => {
                if self.snapshot.mock
                    || !self
                        .snapshot
                        .controllers
                        .get(&controller_id)
                        .is_some_and(|v| v.state == "streaming")
                {
                    return Err("A live streaming controller is required".into());
                }
                self.start_sweep(&controller_id, now)?;
            }
            EngineCommand::ClearCalibration { controller_id } => {
                if self.snapshot.mock {
                    return Err("Calibration settings are read-only in preview".into());
                }
                self.clear_calibration(&controller_id)?;
            }
            EngineCommand::CalibrateGyro { controller_id } => {
                if self.snapshot.mock {
                    return Err("Calibration requires real motion".into());
                }
                let view = self
                    .snapshot
                    .controllers
                    .get_mut(&controller_id)
                    .ok_or("unknown controller")?;
                if view.state != "streaming" {
                    return Err("controller must be streaming before calibration".into());
                }
                view.calibration = "Keep still for three seconds".into();
                self.sessions
                    .get_mut(&controller_id)
                    .unwrap()
                    .gyro_attempted = true;
                self.calibration.insert(
                    controller_id,
                    CalibrationJob {
                        started: now,
                        window: Default::default(),
                        automatic: false,
                    },
                );
            }
            EngineCommand::SetRecording { enabled } => {
                if enabled && self.recording.is_none() {
                    let dir = state_dir.join("captures");
                    storage::ensure_private_directory(&dir).map_err(|e| e.to_string())?;
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_millis();
                    let path = dir.join(format!("capture-{stamp}.jsonl"));
                    let mut writer: BufWriter<Box<dyn Write + Send>> =
                        BufWriter::new(Box::new(new_jsonl(&path)?));
                    write_event(
                        &mut writer,
                        &CaptureEvent::Start {
                            version: 3,
                            decoder: DECODER_REVISION.into(),
                        },
                    )?;
                    for c in &self.config.controllers {
                        write_event(
                            &mut writer,
                            &CaptureEvent::Bias {
                                id: c.id.clone(),
                                radians_per_second: (self.decoders[&c.id].bias().origin
                                    != BiasOrigin::None)
                                    .then_some(self.decoders[&c.id].bias().radians_per_second),
                                automatic: self.decoders[&c.id].bias().origin
                                    == BiasOrigin::AutomaticRestCalibration,
                            },
                        )?;
                    }
                    for (id, decoder) in &self.decoders {
                        if let Some(bytes) = decoder.config().raw_response.clone() {
                            write_event(
                                &mut writer,
                                &CaptureEvent::Configuration {
                                    id: id.clone(),
                                    bytes,
                                },
                            )?;
                        }
                    }
                    writer.flush().map_err(|e| e.to_string())?;
                    self.recording = Some(writer);
                    self.snapshot
                        .note(format!("Recording to {}", path.display()));
                } else if !enabled {
                    self.snapshot.recording = false;
                    if let Some(mut writer) = self.recording.take() {
                        writer.flush().map_err(|e| e.to_string())?;
                    }
                }
                self.snapshot.recording = enabled;
            }
        }
        Ok(false)
    }

    pub fn finish(&mut self) -> Result<(), String> {
        let events = self.mapping.release_all();
        let mapped = self.output(events);
        let neutral = self.sink.neutralize().map_err(|e| e.to_string());
        let closed = self.sink.close().map_err(|e| e.to_string());
        let recorded = if let Some(mut writer) = self.recording.take() {
            writer.flush().map_err(|e| e.to_string())
        } else {
            Ok(())
        };
        self.snapshot.neutralized = neutral.is_ok() && closed.is_ok();
        self.snapshot.running = false;
        self.snapshot.held_keys = 0;
        self.snapshot.recording = false;
        self.snapshot.phase = if mapped.is_ok() && recorded.is_ok() && self.snapshot.neutralized {
            "stopped"
        } else {
            "cleanup failed"
        }
        .into();
        mapped.and(neutral).and(closed).and(recorded)
    }

    fn persist(&mut self, path: &Path) -> Result<(), String> {
        if self.config_dirty {
            storage::save_config(path, &self.config)?;
            self.config_dirty = false;
        }
        Ok(())
    }
}

pub struct EngineOptions {
    pub record_input: bool,
    pub trial: bool,
    pub soak05: bool,
    pub config_path: PathBuf,
    pub state_dir: PathBuf,
    pub mock: bool,
    pub run_for_ms: Option<u64>,
}

pub(crate) fn binding(
    config: &BridgeConfig,
    index: usize,
    mock: bool,
) -> Result<(AdapterBinding, TransportOptions), String> {
    let c = &config.controllers[index];
    let a = config
        .adapters
        .iter()
        .find(|a| a.id == c.adapter_id)
        .ok_or("unknown adapter")?;
    let device = if mock {
        format!("mock-{}", a.id)
    } else {
        a.device_id
            .clone()
            .ok_or_else(|| format!("Select USB adapter for {}", a.id))?
    };
    let address = if mock {
        "02:00:00:00:00:01".to_owned()
    } else {
        c.bluetooth_address
            .clone()
            .ok_or_else(|| format!("Select Bluetooth peer for {}", c.id))?
    };
    Ok((
        AdapterBinding {
            adapter_id: a.id.clone(),
            device_id: device,
            controller_id: c.id.clone(),
            side: c.side,
            peer: BluetoothAddress {
                address,
                kind: if c.address_is_random {
                    BluetoothAddressKind::Random
                } else {
                    BluetoothAddressKind::Public
                },
            },
            profile_id: match c.side {
                Side::Left => jc2_transport::profile::LEFT_PROFILE_ID,
                Side::Right => jc2_transport::profile::RIGHT_PROFILE_ID,
            }
            .into(),
        },
        TransportOptions {
            firmware_directory: a
                .firmware_directory
                .clone()
                .or_else(storage::bundled_firmware_directory),
            ..Default::default()
        },
    ))
}

fn mock_scenario(side: Side, duration_ms: u64) -> jc2_transport::mock::MockScenario {
    use jc2_transport::mock::{MockAction, MockScenario, MockStep};
    let mut steps = vec![MockStep {
        at_micros: 0,
        action: MockAction::Connected,
    }];
    let count = (duration_ms / 20).max(2);
    for n in 1..count {
        let mut bytes = vec![0u8; 63];
        bytes[0] = n as u8;
        bytes[5] = 0;
        bytes[6] = 8;
        bytes[7] = 128;
        if n % 20 < 10 {
            bytes[2] = match side {
                Side::Left => 1 << 4,
                Side::Right => 1 << 4,
            };
        }
        if side == Side::Right {
            let x = 2048 + ((n % 20) as u16) * 60;
            bytes[5] = x as u8;
            bytes[6] = (x >> 8) as u8 & 15;
        }
        steps.push(MockStep {
            at_micros: n * 20_000,
            action: MockAction::Report {
                bytes,
                format: ReportFormat::RawGatt,
            },
        });
    }
    steps.push(MockStep {
        at_micros: duration_ms * 1000,
        action: MockAction::Disconnected {
            reason: "explicit mock scenario complete".into(),
        },
    });
    MockScenario { steps }
}

pub fn run_engine(options: EngineOptions) -> Result<EngineSnapshot, String> {
    let _lock = storage::lock_idle_engine(&options.state_dir)?;
    let config = storage::load_config(&options.config_path)?;
    if options.soak05
        && (!options.trial || config.mapping.profile != jc2_core::OutputProfile::JoyConPair)
    {
        return Err("Select Joy-Con pair output for the 05 soak".into());
    }
    let soak: Option<Arc<[jc2_output::HidMeter; 2]>> =
        options.soak05.then(|| Arc::new(Default::default()));
    if options.trial
        && (options.mock
            || options.run_for_ms.is_some()
            || config.mode != OperatingMode::BothControllers
            || !config.missing_setup().is_empty()
            || config.controllers.len() != 2
            || config.controllers[0].side == config.controllers[1].side
            || binding(&config, 0, false)?.0.device_id == binding(&config, 1, false)?.0.device_id)
    {
        return Err("Trial requires a configured pair and two different dedicated UB500s".into());
    }
    let motors: jc2_core::feedback::Motors = Default::default();
    let sink: Box<dyn Sink> = if options.mock {
        Box::new(RecordingSink::default())
    } else {
        let mut path = config.output.viiper_executable.clone();
        if path.is_relative() {
            path = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .parent()
                .ok_or("missing executable directory")?
                .join(path);
        }
        let ledger = options.state_dir.join("driver-ledger.json");
        let ownership =
            jc2_output::installer::OwnershipLedger::load(&ledger).map_err(|e| e.to_string())?;
        if config
            .output
            .managed_controller_instance
            .as_ref()
            .is_some_and(|expected| {
                !expected.eq_ignore_ascii_case(&ownership.controller_instance_id)
            })
        {
            return Err("Configured virtual controller does not match the ownership ledger".into());
        }
        Box::new(
            ViiperSink::connect(ViiperConfig {
                api_addr: config.output.api_address,
                usb_addr: config.output.usbip_address,
                sidecar_executable: config.output.launch_viiper.then_some(path),
                ownership_ledger: ledger,
                operation_timeout_ms: 1500,
                legacy_pro: false,
                trial: options.trial,
                motors: motors.clone(),
                soak_reports: soak.clone(),
            })
            .map_err(|e| e.to_string())?,
        )
    };
    let mut processor = Processor::new(config, sink, options.mock)?;
    if options.trial {
        processor.trial = Some(if let Some(counts) = soak {
            let mut trial =
                trial::Trial::create(&options.state_dir, &processor.snapshot, Some(counts))?;
            trial.set_gyro_source(processor.config.mapping.gyro_source, &processor.snapshot);
            trial
        } else {
            trial::Trial::new(&options.state_dir, &processor.snapshot)?
        });
    }
    if options.record_input {
        processor
            .command(
                EngineCommand::SetRecording { enabled: true },
                jc2_transport::host_micros(),
                &options.state_dir,
            )
            .map_err(|e| format!("Input recording could not start: {e}"))?;
    }
    let shared = Arc::new(Mutex::new(processor.snapshot.clone()));
    let (commands, requests) = mpsc::channel::<Message>();
    let _server = ipc::Server::start(&options.state_dir, shared.clone(), commands)?;
    let (sender, mut receiver) = tokio::sync::mpsc::channel(512);
    let mut workers: Vec<AdapterWorker> = vec![];
    let mock_epoch = jc2_transport::host_micros();
    let start = Instant::now();
    let duration = options.run_for_ms.unwrap_or(60_000).clamp(100, 3_600_000);
    let started = (|| -> Result<(), String> {
        for index in 0..processor.config.controllers.len() {
            let (binding, mut transport) = binding(&processor.config, index, options.mock)?;
            if !options.mock && (!options.trial || options.soak05) {
                transport.motor = Some(motors[usize::from(binding.side == Side::Right)].clone());
            }
            if let Some(t) = &mut processor.trial {
                if let Some(m) = &transport.motor {
                    t.set_motor(&binding.controller_id, m.clone());
                }
                transport.trial = Some(t.probe(&binding.controller_id));
                transport.magnetic_request = Some(Arc::default());
            } else if processor.config.mapping.magnetic_input {
                transport.magnetic_request =
                    Some(processor.sessions[&binding.controller_id].signal.clone());
            }
            let worker = if options.mock {
                jc2_transport::mock::spawn_mock_adapter(
                    binding.clone(),
                    mock_scenario(binding.side, duration),
                    sender.clone(),
                )
            } else {
                jc2_transport::spawn_adapter(binding, transport, sender.clone())
            }
            .map_err(|e| e.to_string())?;
            workers.push(worker);
        }
        Ok(())
    })();
    let mut failure = started.err();
    processor.snapshot.phase = if options.mock {
        "mock demonstration"
    } else {
        "running"
    }
    .into();
    let mut stopping = failure.is_some();
    let mut last_tick = Instant::now();
    while !stopping {
        for _ in 0..128 {
            let Ok(mut event) = receiver.try_recv() else {
                break;
            };
            if options.mock
                && let TransportEvent::Report(report) = &mut event
            {
                report.received_micros = report.received_micros.saturating_add(mock_epoch);
            }
            if let Err(error) = processor.event(event, jc2_transport::host_micros()) {
                failure = Some(error);
                stopping = true;
                break;
            }
        }
        while let Ok(message) = requests.try_recv() {
            let result = processor.command(
                message.command,
                jc2_transport::host_micros(),
                &options.state_dir,
            );
            match result {
                Ok(stop) => {
                    stopping |= stop;
                    let _ = message.reply.send(Reply::accepted());
                }
                Err(error) => {
                    let _ = message.reply.send(Reply::error(error));
                }
            }
            if let Some(error) = &processor.terminal_failure {
                failure.get_or_insert_with(|| error.clone());
                stopping = true;
            }
            if stopping {
                break;
            }
        }
        if last_tick.elapsed() >= Duration::from_millis(10) {
            if let Err(error) = processor.tick(jc2_transport::host_micros()) {
                failure = Some(error);
                stopping = true;
            }
            if let Some(t) = &mut processor.trial {
                match t.tick(&mut processor.snapshot, jc2_transport::host_micros()) {
                    Ok(done) => stopping |= done,
                    Err(e) => {
                        failure = Some(e);
                        stopping = true;
                    }
                }
            }
            if let Err(error) = processor.persist(&options.config_path) {
                failure = Some(format!("Configuration save failed: {error}"));
                stopping = true;
            }
            if let Ok(mut state) = shared.lock() {
                *state = processor.snapshot.clone();
            }
            last_tick = Instant::now();
        }
        if options
            .run_for_ms
            .is_some_and(|ms| start.elapsed() >= Duration::from_millis(ms))
        {
            stopping = true;
        }
        if workers.iter().all(AdapterWorker::is_finished) {
            if !options.mock {
                failure.get_or_insert_with(|| {
                    "All adapter workers stopped; inspect controller diagnostics".into()
                });
            }
            stopping = true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    processor.snapshot.phase = "stopping".into();
    if let Ok(mut state) = shared.lock() {
        *state = processor.snapshot.clone();
    }
    receiver.close();
    for worker in &workers {
        worker.request_stop();
    }
    if let Err(error) = processor.finish() {
        failure.get_or_insert(error);
    }
    if let Err(error) = processor.persist(&options.config_path) {
        failure.get_or_insert_with(|| format!("Configuration save failed: {error}"));
    }
    for worker in workers {
        if let Err(error) = worker.join() {
            failure.get_or_insert_with(|| error.to_string());
        }
    }
    if let Some(t) = &mut processor.trial
        && let Err(e) = t.finish(&processor.snapshot, failure.is_some())
    {
        processor.snapshot.note(e.clone());
        failure.get_or_insert(e);
    }
    if let Some(error) = failure {
        processor.snapshot.note(error);
        processor.snapshot.phase = "failed".into();
    }
    if let Ok(mut state) = shared.lock() {
        *state = processor.snapshot.clone();
    }
    storage::write_json(
        &options.state_dir.join("last-run.json"),
        &processor.snapshot,
    )?;
    Ok(processor.snapshot)
}

pub fn replay(
    path: &Path,
    config: BridgeConfig,
    analyze_p0: bool,
    motion_output: Option<&Path>,
    steam_scale: bool,
) -> Result<(EngineSnapshot, Vec<OutputEvent>), String> {
    let sink = RecordingSink::default();
    let recording = sink.clone();
    let mut processor = Processor::new(config, Box::new(sink), true)?;
    if analyze_p0 {
        for decoder in processor.decoders.values_mut() {
            decoder.set_p0_analysis(true);
        }
        processor.snapshot.p0_analysis = Some(P0Summary {
            comparisons: 0,
            matches: 0,
            incomplete_searches: 0,
            last: BTreeMap::new(),
        });
    }
    let mut versioned = None;
    let mut capture_version = 0;
    let file = File::open(path).map_err(|e| e.to_string())?;
    if let Some(output) = motion_output {
        processor.export = Some(MotionExport {
            writer: BufWriter::new(new_jsonl(output)?),
            steam_scale,
        });
    }
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value =
            serde_json::from_str(&line).map_err(|e| format!("line {}: {e}", index + 1))?;
        let has_tag = value.get("event").is_some();
        if versioned.is_some_and(|expected| expected != has_tag) {
            return Err(format!("line {}: mixed capture formats", index + 1));
        }
        let first = versioned.is_none();
        versioned = Some(has_tag);
        if !has_tag {
            if first {
                processor
                    .snapshot
                    .note("Legacy capture: session and configuration history unavailable");
            }
            processor.report(
                serde_json::from_value(value).map_err(|e| format!("line {}: {e}", index + 1))?,
            )?;
            continue;
        }
        let event: CaptureEvent =
            serde_json::from_value(value).map_err(|e| format!("line {}: {e}", index + 1))?;
        match event {
            CaptureEvent::Start { version, decoder } if first && matches!(version, 1..=3) => {
                capture_version = version;
                if version >= 2 {
                    for c in &mut processor.config.controllers {
                        c.magnetic_calibration = None;
                        processor
                            .snapshot
                            .controllers
                            .get_mut(&c.id)
                            .unwrap()
                            .magnetic_status = "Recorded raw data only".into();
                    }
                    // Never apply the current user's bias to a recording from a
                    // different controller. An explicit record below supplies it.
                    for (id, decoder) in &mut processor.decoders {
                        decoder
                            .set_bias(BiasCalibration::default())
                            .map_err(|e| e.to_string())?;
                        processor
                            .snapshot
                            .controllers
                            .get_mut(id)
                            .unwrap()
                            .calibration = "uncalibrated".into();
                    }
                }
                processor.snapshot.note(format!("Captured with {decoder}"));
            }
            CaptureEvent::Start { .. } => {
                return Err("Unsupported or repeated capture header".into());
            }
            _ if first => return Err("Missing capture header".into()),
            CaptureEvent::Common { id, micros, bytes } => {
                if capture_version != 3 {
                    return Err("Common report requires capture v3".into());
                }
                processor.common(&id, micros, &bytes)?;
            }
            CaptureEvent::Bias {
                id,
                radians_per_second,
                automatic,
            } => {
                if capture_version < 2 || (automatic && capture_version < 3) {
                    return Err("Unsupported bias record version".into());
                }
                let bias = if let Some(rate) = radians_per_second {
                    if rate.iter().any(|v| v.abs() > 1.0) {
                        return Err("Invalid recorded bias".into());
                    }
                    BiasCalibration {
                        radians_per_second: rate,
                        origin: if automatic {
                            BiasOrigin::AutomaticRestCalibration
                        } else {
                            BiasOrigin::ExplicitRestCalibration
                        },
                    }
                } else {
                    BiasCalibration::default()
                };
                processor
                    .decoders
                    .get_mut(&id)
                    .ok_or("Unknown calibration target")?
                    .set_bias(bias)
                    .map_err(|e| e.to_string())?;
                processor
                    .snapshot
                    .controllers
                    .get_mut(&id)
                    .unwrap()
                    .calibration = if radians_per_second.is_some() {
                    "recorded rest calibration"
                } else {
                    "uncalibrated"
                }
                .into();
            }
            CaptureEvent::Configuration { id, bytes } => processor.configure(
                &id,
                MotionConfig::parse_response(&bytes).map_err(|e| e.to_string())?,
            )?,
            CaptureEvent::Report { report } => processor.report(report)?,
            CaptureEvent::Boundary {
                id,
                disconnected,
                micros,
            } => {
                processor.boundary(&id, micros, disconnected)?;
                if disconnected {
                    processor.snapshot.controllers.get_mut(&id).unwrap().state =
                        "disconnected".into();
                }
            }
        }
    }
    if let Some(export) = &mut processor.export {
        export.writer.flush().map_err(|e| e.to_string())?;
    }
    processor.finish()?;
    Ok((processor.snapshot, recording.events()))
}

pub fn demo(duration_ms: u64) -> Result<(EngineSnapshot, Vec<OutputEvent>), String> {
    let sink = RecordingSink::default();
    let recording = sink.clone();
    let config = BridgeConfig::default();
    let mut processor = Processor::new(config.clone(), Box::new(sink), true)?;
    for n in 1..=(duration_ms / 10).clamp(4, 10_000) {
        if n == 3 {
            let mut settings = config.mapping.clone();
            settings.profile = jc2_core::OutputProfile::KeyboardMouse;
            processor.command(
                EngineCommand::UpdateMapping { settings },
                n * 10_000,
                Path::new("."),
            )?;
        }
        for c in &config.controllers {
            let mut bytes = vec![0; 63];
            bytes[0] = n as u8;
            bytes[5] = 0;
            bytes[6] = 8;
            bytes[7] = 128;
            bytes[2] = if n % 4 <= 1 { 1 << 4 } else { 0 };
            processor.report(RawReport {
                adapter_id: c.adapter_id.clone(),
                controller_id: c.id.clone(),
                side: c.side,
                format: ReportFormat::RawGatt,
                received_micros: n * 10_000,
                bytes,
            })?;
        }
    }
    processor.finish()?;
    Ok((processor.snapshot, recording.events()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_mock_pipeline_decodes_both_controllers_and_releases_output() {
        let (snapshot, events) = demo(300).unwrap();
        assert_eq!(snapshot.controllers.len(), 2);
        assert!(snapshot.controllers.values().all(|v| v.reports == 30));
        assert!(snapshot.neutralized);
        assert_eq!(snapshot.held_keys, 0);
        assert!(
            events
                .iter()
                .any(|e| matches!(e,OutputEvent::Keyboard{pressed} if pressed==&[0xe1]))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, OutputEvent::Mouse { buttons: 1, .. }))
        );
        assert!(!snapshot.hardware_verified);
    }
    #[test]
    fn malformed_motion_does_not_drop_a_valid_key_release() {
        let sink = RecordingSink::default();
        let record = sink.clone();
        let mut c = BridgeConfig::default();
        c.mapping.profile = jc2_core::OutputProfile::KeyboardMouse;
        let mut p = Processor::new(c, Box::new(sink), true).unwrap();
        let mut frame = RawReport {
            adapter_id: "adapter-left".into(),
            controller_id: "joycon-left".into(),
            side: Side::Left,
            format: ReportFormat::RawGatt,
            received_micros: 1,
            bytes: vec![0; 63],
        };
        frame.bytes[2] = 1 << 4;
        frame.bytes[5] = 0;
        frame.bytes[6] = 8;
        frame.bytes[7] = 128;
        p.report(frame.clone()).unwrap();
        frame.received_micros = 2;
        frame.bytes[2] = 0;
        frame.bytes[14] = 255;
        p.report(frame).unwrap();
        assert!(
            record
                .events()
                .contains(&OutputEvent::Keyboard { pressed: vec![] })
        );
        assert_eq!(
            p.snapshot.controllers[&ControllerId::from("joycon-left")].motion_errors,
            1
        );
    }
    fn frame(side: Side, time: u64, pressed: bool) -> RawReport {
        let (adapter, id) = match side {
            Side::Left => ("adapter-left", "joycon-left"),
            Side::Right => ("adapter-right", "joycon-right"),
        };
        let mut bytes = vec![0; 63];
        bytes[2] = if pressed { 1 << 4 } else { 0 };
        bytes[6] = 8;
        bytes[7] = 128;
        RawReport {
            adapter_id: adapter.into(),
            controller_id: id.into(),
            side,
            format: ReportFormat::RawGatt,
            received_micros: time,
            bytes,
        }
    }
    #[test]
    fn link_parameters_do_not_imply_input_and_recovery_clears_the_old_error() {
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            false,
        )
        .unwrap();
        for side in [Side::Left, Side::Right] {
            let sample = frame(side, 101, true);
            let id = sample.controller_id.clone();
            let adapter_id = sample.adapter_id.clone();
            let change = |state, detail| TransportEvent::State {
                controller_id: Some(id.clone()),
                adapter_id: adapter_id.clone(),
                state,
                detail,
                mock: false,
            };
            p.event(
                change(AdapterState::Disconnected, Some("startup failed".into())),
                1,
            )
            .unwrap();
            p.event(change(AdapterState::Discovering, None), 2).unwrap();
            p.event(
                TransportEvent::LinkParameters {
                    controller_id: id.clone(),
                    adapter_id: adapter_id.clone(),
                    interval_us: 7500,
                    peripheral_latency: 0,
                    supervision_timeout_ms: 8000,
                    att_mtu: 512,
                },
                3,
            )
            .unwrap();
            let view = &p.snapshot.controllers[&id];
            assert_eq!((view.reports, view.state.as_str()), (0, "discovering"));
            assert!(view.last_error.is_some());
            p.event(change(AdapterState::Streaming, None), 100).unwrap();
            p.event(TransportEvent::Report(sample), 102).unwrap();
            let view = &p.snapshot.controllers[&id];
            assert_eq!((view.reports, view.state.as_str()), (1, "streaming"));
            assert!(view.last_error.is_none());
            assert_eq!(view.disconnects, 1);
            assert!(
                view.last_disconnect
                    .as_deref()
                    .unwrap()
                    .contains("startup failed")
            );
        }
    }

    #[test]
    fn rescan_releases_only_the_disconnected_side_until_new_input() {
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            false,
        )
        .unwrap();
        let left = ControllerId::from("joycon-left");
        let right = ControllerId::from("joycon-right");
        p.report(frame(Side::Left, 10, true)).unwrap();
        p.report(frame(Side::Right, 11, true)).unwrap();
        let held = p.snapshot.controllers[&left].buttons.clone();
        assert!(!held.is_empty() && !p.snapshot.controllers[&right].buttons.is_empty());
        for (time, state) in [
            (20, AdapterState::Disconnected),
            (21, AdapterState::Reconnecting),
            (22, AdapterState::Scanning),
            (30, AdapterState::Connecting),
            (40, AdapterState::Streaming),
        ] {
            p.event(
                TransportEvent::State {
                    controller_id: Some(right.clone()),
                    adapter_id: "adapter-right".into(),
                    state,
                    detail: None,
                    mock: false,
                },
                time,
            )
            .unwrap();
            assert_eq!(p.snapshot.controllers[&left].buttons, held);
            assert!(p.snapshot.controllers[&right].buttons.is_empty());
        }
        p.report(frame(Side::Right, 50, true)).unwrap();
        assert!(!p.snapshot.controllers[&right].buttons.is_empty());
    }
    #[test]
    fn automatic_bias_is_session_only_and_manual_calibration_is_persistent() {
        let id = ControllerId::from("joycon-right");
        let mut config = BridgeConfig::default();
        config.mapping.auto_gyro = true;
        let prior = [0.0003, 0., 0.];
        config.controllers[1].gyro_bias_calibrated = true;
        config.controllers[1].gyro_bias_radians_per_second = prior;
        let mut p = Processor::new(config, Box::new(RecordingSink::default()), false).unwrap();
        let feed = |p: &mut Processor, base: u64| {
            for tick in 1u32..=2401 {
                let t = base + u64::from(tick) * 1250;
                let mut f = frame(Side::Right, t, false);
                f.bytes[15] = 30;
                f.bytes[16..20].copy_from_slice(&(tick | (1 << 12) | (3 << 26)).to_le_bytes());
                f.bytes[20..32].copy_from_slice(
                    &((1u128 << 33) | (1u128 << 64) | (1u128 << 95)).to_le_bytes()[..12],
                );
                f.bytes[40..44].copy_from_slice(&(1i32 << 28).to_le_bytes());
                p.event(TransportEvent::Report(f), t).unwrap();
                p.tick(t).unwrap();
            }
        };
        feed(&mut p, 0);
        assert_eq!(
            p.decoders[&id].bias().origin,
            BiasOrigin::AutomaticRestCalibration,
            "{:?}",
            p.snapshot.controllers[&id]
        );
        assert_eq!(p.config.controllers[1].gyro_bias_radians_per_second, prior);
        assert!(!p.config_dirty);
        p.boundary(&id, 3_002_000, true).unwrap();
        assert_eq!(p.decoders[&id].bias().radians_per_second, prior);
        p.report(frame(Side::Right, 3_003_000, false)).unwrap();
        p.command(
            EngineCommand::CalibrateGyro {
                controller_id: id.clone(),
            },
            3_004_000,
            Path::new("."),
        )
        .unwrap();
        feed(&mut p, 3_004_000);
        assert!(p.config_dirty);
        assert_eq!(
            p.decoders[&id].bias().origin,
            BiasOrigin::ExplicitRestCalibration
        );
        assert_eq!(
            p.config.controllers[1].gyro_bias_radians_per_second,
            [0.0; 3]
        );
        p.command(
            EngineCommand::ClearCalibration {
                controller_id: id.clone(),
            },
            6_009_000,
            Path::new("."),
        )
        .unwrap();
        assert!(!p.config.controllers[1].gyro_bias_calibrated);
        assert_eq!(p.decoders[&id].bias().origin, BiasOrigin::None);
    }
    #[test]
    fn report_rate_counts_only_accepted_intervals_and_resets_at_boundaries() {
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            false,
        )
        .unwrap();
        let id = ControllerId::from("joycon-left");
        for n in 0..=100 {
            let t = 6_000_000 + n * 10_000;
            p.report(frame(Side::Left, t, false)).unwrap();
            p.report(frame(Side::Left, t, true)).unwrap();
            if n < 100 {
                assert_eq!(p.snapshot.controllers[&id].report_rate_hz, None);
            }
        }
        assert_eq!(p.snapshot.controllers[&id].report_rate_hz, Some(100.0));
        assert_eq!(p.snapshot.controllers[&id].reports, 101);
        p.tick(7_500_001).unwrap();
        assert_eq!(p.snapshot.controllers[&id].report_rate_hz, None);
        for n in 0..=134 {
            p.report(frame(Side::Left, 10_000_000 + n * 7500, false))
                .unwrap();
        }
        assert!((p.snapshot.controllers[&id].report_rate_hz.unwrap() - 133.3333).abs() < 0.001);
        p.boundary(&id, 11_100_000, true).unwrap();
        assert_eq!(p.snapshot.controllers[&id].report_rate_hz, None);
    }

    #[test]
    fn automatic_magnetic_fit_never_requests_a_mode_change_or_blocks_either_side() {
        use std::sync::atomic::Ordering;
        let mut config = BridgeConfig::default();
        config.mapping.magnetic_input = true;
        config.mapping.auto_magnetic = true;
        config.mapping.auto_gyro = true;
        let sink = RecordingSink::default();
        let mut p = Processor::new(config, Box::new(sink.clone()), false).unwrap();
        let left = ControllerId::from("joycon-left");
        let right = ControllerId::from("joycon-right");
        for n in 0..360 {
            let t = 1 + n * 20_000;
            for side in [Side::Left, Side::Right] {
                let sample = frame(side, t, n == 0);
                let id = sample.controller_id.clone();
                p.report(sample).unwrap();
                assert!(!p.sessions[&id].signal.load(Ordering::Acquire));
                assert_eq!(p.snapshot.controllers[&id].reports, n + 1);
                assert_eq!(p.snapshot.controllers[&id].state, "streaming");
            }
            if n == 0 {
                assert!(
                    matches!(sink.events().last(),Some(OutputEvent::Gamepad{state}) if !state.buttons.is_empty())
                );
            }
            let z = 2. * (n as f64 + 0.5) / 360. - 1.;
            let r = (1. - z * z).sqrt();
            let (sin, cos) = (n as f64 * 2.39996323).sin_cos();
            let mut data = [0; 63];
            for (b, v) in data[25..31]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip([r * cos, r * sin, z])
            {
                b.copy_from_slice(&((v * 300.).round() as i16).to_le_bytes());
            }
            p.common(&right, t + 1, &data).unwrap();
        }
        assert!(p.config.controllers[1].magnetic_calibration.is_some());
        assert!(p.config.controllers[0].magnetic_calibration.is_none());
        assert!(p.sessions[&left].background.is_some());
        p.check_calibration(60_000_002).unwrap();
        assert!(p.sessions[&left].background.is_none());
        assert_eq!(p.snapshot.controllers[&left].state, "streaming");
        assert!(p.sessions[&left].gyro_attempted);
        assert!(
            matches!(sink.events().last(),Some(OutputEvent::Gamepad{state}) if state.buttons.is_empty())
        );
    }

    #[test]
    fn common_sweep_pauses_only_its_source_and_keeps_prior_fit_on_timeout() {
        use std::sync::atomic::Ordering;
        let id = ControllerId::from("joycon-right");
        let mut config = BridgeConfig::default();
        config.mapping.magnetic_input = true;
        let sink = RecordingSink::default();
        let mut p = Processor::new(config, Box::new(sink.clone()), false).unwrap();
        p.start_sweep(&id, 0).unwrap();
        p.report(frame(Side::Right, 1, true)).unwrap();
        let signal = p.sessions[&id].signal.clone();
        assert!(signal.load(Ordering::Acquire));
        assert!(sink.events().is_empty());
        p.report(frame(Side::Right, 2, true)).unwrap();
        assert!(sink.events().is_empty());
        for n in 0..360 {
            let z = 2.0 * (n as f64 + 0.5) / 360.0 - 1.0;
            let r = (1.0 - z * z).sqrt();
            let (s, c) = (n as f64 * 2.39996323).sin_cos();
            let mut bytes = vec![0; 63];
            for (chunk, v) in bytes[25..31]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip([r * c, r * s, z])
            {
                chunk.copy_from_slice(&((v * 300.0).round() as i16).to_le_bytes());
            }
            let t = (n + 1) * 20000;
            p.event(
                TransportEvent::Common {
                    controller_id: id.clone(),
                    adapter_id: "adapter-right".into(),
                    received_micros: t,
                    bytes,
                },
                t,
            )
            .unwrap();
        }
        assert!(!signal.load(Ordering::Acquire));
        let previous = p.config.controllers[1]
            .magnetic_calibration
            .clone()
            .unwrap();
        assert!(previous.rms < 0.005);
        p.report(frame(Side::Right, 8_000_000, true)).unwrap();
        assert!(!sink.events().is_empty());
        p.command(
            EngineCommand::CalibrateMagnetic {
                controller_id: id.clone(),
            },
            8_000_010,
            Path::new("."),
        )
        .unwrap();
        assert!(signal.load(Ordering::Acquire));
        assert!(
            matches!(sink.events().last(),Some(OutputEvent::Gamepad{state}) if state.buttons.is_empty())
        );
        p.tick(68_000_011).unwrap();
        assert!(!signal.load(Ordering::Acquire));
        assert_eq!(p.config.controllers[1].magnetic_calibration, Some(previous));
    }
    #[test]
    fn versioned_capture_replays_config_stale_disconnect_and_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        let mut bytes = vec![0u8; 29];
        bytes[0] = 1;
        bytes[1..5].copy_from_slice(&960u32.to_le_bytes());
        for i in [13, 17, 21, 25] {
            bytes[i..i + 4].copy_from_slice(&20f32.to_le_bytes());
        }
        let id = ControllerId::from("joycon-right");
        p.event(
            TransportEvent::MotionConfiguration {
                controller_id: id.clone(),
                adapter_id: "adapter-right".into(),
                bytes,
            },
            1,
        )
        .unwrap();
        p.command(EngineCommand::SetRecording { enabled: true }, 2, dir.path())
            .unwrap();
        let sample = |time: u64, tick: u8| {
            let mut f = frame(Side::Right, time, true);
            f.bytes[15] = 30;
            f.bytes[16..20].copy_from_slice(&[tick, 16, 0, 12]);
            f.bytes[20..32].copy_from_slice(
                &((1u128 << 33) | (1u128 << 64) | (1u128 << 95)).to_le_bytes()[..12],
            );
            f
        };
        p.report(sample(100, 1)).unwrap();
        p.tick(600_000).unwrap();
        assert_eq!(p.decoders[&id].config().codec_frequency_hz, 960.);
        p.report(sample(600_010, 2)).unwrap();
        p.report(sample(601_260, 3)).unwrap();
        p.event(
            TransportEvent::State {
                controller_id: Some(id.clone()),
                adapter_id: "adapter-right".into(),
                state: AdapterState::Disconnected,
                detail: None,
                mock: true,
            },
            602_000,
        )
        .unwrap();
        assert_eq!(p.decoders[&id].config(), &MotionConfig::default());
        p.report(sample(603_000, 4)).unwrap();
        p.report(sample(604_250, 5)).unwrap();
        p.command(
            EngineCommand::SetRecording { enabled: false },
            605_000,
            dir.path(),
        )
        .unwrap();
        // Windows also creates a private ownership marker. It must never be
        // parsed or overwritten as a recording, regardless of directory order.
        let captures = dir.path().join("captures");
        std::fs::write(captures.join("another-file.txt"), b"not JSON").unwrap();
        let files: Vec<_> = captures
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "jsonl"))
            .collect();
        assert_eq!(files.len(), 1);
        let path = files.into_iter().next().unwrap();
        let (snapshot, events) = replay(&path, BridgeConfig::default(), true, None, false).unwrap();
        let summary = snapshot.p0_analysis.unwrap();
        assert_eq!((summary.comparisons, summary.matches), (1, 1));
        assert_eq!(summary.last[&id].0, 604_250);
        assert_eq!(snapshot.controllers[&id].reports, 5);
        let (plain, plain_events) =
            replay(&path, BridgeConfig::default(), false, None, false).unwrap();
        assert_eq!(plain_events, events);
        assert!(plain.p0_analysis.is_none());
        std::fs::write(&path, serde_json::to_vec(&sample(42, 6)).unwrap()).unwrap();
        let (legacy, _) = replay(&path, BridgeConfig::default(), true, None, false).unwrap();
        assert_eq!(legacy.controllers[&id].reports, 1);
        assert_eq!(legacy.p0_analysis.unwrap().comparisons, 0);
        std::fs::write(&path, r#"{"event":"start","version":4,"decoder":"future"}"#).unwrap();
        assert!(replay(&path, BridgeConfig::default(), true, None, false).is_err());
    }
    #[test]
    fn export_uses_recorded_bias_only_and_preserves_input_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        let out = dir.path().join("motion.jsonl");
        let mut file = new_jsonl(&path).unwrap();
        let mut config = BridgeConfig::default();
        config.controllers[1].gyro_bias_calibrated = true;
        config.controllers[1].gyro_bias_radians_per_second = [0.5; 3];
        write_event(
            &mut file,
            &CaptureEvent::Start {
                version: 2,
                decoder: DECODER_REVISION.into(),
            },
        )
        .unwrap();
        for tick in 1..=3 {
            if tick == 3 {
                write_event(
                    &mut file,
                    &CaptureEvent::Bias {
                        id: "joycon-right".into(),
                        radians_per_second: Some([0.1, 0., 0.]),
                        automatic: false,
                    },
                )
                .unwrap();
            }
            let mut report = frame(Side::Right, u64::from(tick) * 1250, false);
            report.bytes[15] = 30;
            report.bytes[16..20].copy_from_slice(&[tick, 16, 0, 12]);
            report.bytes[20..32].copy_from_slice(
                &((1u128 << 33) | (1u128 << 64) | (1u128 << 95)).to_le_bytes()[..12],
            );
            write_event(&mut file, &CaptureEvent::Report { report }).unwrap();
        }
        drop(file);
        assert!(replay(&path, config.clone(), false, Some(&path), true).is_err());
        replay(&path, config.clone(), true, Some(&out), true).unwrap();
        assert!(replay(&path, config, false, Some(&out), true).is_err());
        let rows: Vec<serde_json::Value> = std::fs::read_to_string(out)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        assert!(rows[0]["steam_rot_vel_device_xyz"][0].is_null());
        assert_eq!(rows[1]["steam_rot_vel_device_xyz"][0][0], 0.0);
        let last = &rows[2];
        assert_eq!(
            last["motion"]["samples"][0]["angular_velocity_rad_s"][0],
            0.0
        );
        assert_eq!(
            last["motion"]["samples"][0]["calibrated_angular_velocity_rad_s"][0],
            -0.1
        );
        assert!((last["steam_rot_vel_device_xyz"][0][0].as_f64().unwrap() + 93.8734).abs() < 0.001);
        assert_eq!(last["motion"]["p0_analysis"]["matched"], true);
        std::fs::write(&path, r#"{"event":"start","version":1,"decoder":"older"}"#).unwrap();
        assert!(replay(&path, BridgeConfig::default(), false, None, false).is_ok());
    }

    #[test]
    fn delayed_queue_cannot_replay_old_presses_or_relative_motion() {
        let sink = RecordingSink::default();
        let record = sink.clone();
        let mut config = BridgeConfig::default();
        config.mapping.profile = jc2_core::OutputProfile::KeyboardMouse;
        config.mapping.optical_mouse = true;
        let mut p = Processor::new(config, Box::new(sink), true).unwrap();
        p.event(TransportEvent::Report(frame(Side::Left, 10, true)), 10)
            .unwrap();
        p.tick(600_000).unwrap();
        let before = record.events().len();
        p.event(TransportEvent::Report(frame(Side::Left, 20, true)), 600_001)
            .unwrap();
        let mut old_mouse = frame(Side::Right, 20, true);
        old_mouse.bytes[9] = 40;
        p.event(TransportEvent::Report(old_mouse), 600_001).unwrap();
        assert_eq!(record.events().len(), before);
        assert_eq!(p.snapshot.held_keys, 0);
        assert_eq!(
            p.snapshot.controllers[&ControllerId::from("joycon-left")].reports,
            1
        );
        p.event(
            TransportEvent::Report(frame(Side::Left, 600_002, true)),
            600_002,
        )
        .unwrap();
        assert_eq!(p.snapshot.held_keys, 1);
    }
    struct RejectRelease {
        sent: bool,
    }
    impl Sink for RejectRelease {
        fn send(&mut self, _: &OutputEvent) -> jc2_output::Result<()> {
            if self.sent {
                Err(jc2_output::OutputError::Protocol(
                    "injected sink failure".into(),
                ))
            } else {
                self.sent = true;
                Ok(())
            }
        }
        fn neutralize(&mut self) -> jc2_output::Result<()> {
            Ok(())
        }
        fn close(&mut self) -> jc2_output::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn command_output_failure_latches_terminal_state() {
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RejectRelease { sent: false }),
            true,
        )
        .unwrap();
        p.report(frame(Side::Left, 1, true)).unwrap();
        assert!(
            p.command(
                EngineCommand::SetMode {
                    mode: OperatingMode::Paused
                },
                2,
                Path::new("unused")
            )
            .is_err()
        );
        assert!(p.terminal_failure.is_some());
        assert_eq!(p.snapshot.held_keys, 0);
        assert!(p.finish().is_err());
        assert!(!p.snapshot.running);
        assert!(p.snapshot.neutralized);
    }
    struct RejectWrites;
    impl Write for RejectWrites {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("injected full disk"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("injected full disk"))
        }
    }
    #[test]
    fn recording_flush_failure_still_finalizes_lifecycle() {
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        let mut writer: BufWriter<Box<dyn Write + Send>> = BufWriter::new(Box::new(RejectWrites));
        writer.write_all(b"pending").unwrap();
        p.recording = Some(writer);
        p.snapshot.recording = true;
        assert!(p.finish().is_err());
        assert!(!p.snapshot.running);
        assert!(!p.snapshot.recording);
        assert_eq!(p.snapshot.held_keys, 0);
        assert!(p.snapshot.neutralized);
    }
    #[test]
    fn failed_save_stays_dirty_and_shutdown_persists_last_command() {
        let dir = tempfile::tempdir().unwrap();
        let invalid = dir.path().join("file");
        std::fs::write(&invalid, b"not a directory").unwrap();
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        p.command(
            EngineCommand::SetMode {
                mode: OperatingMode::LeftControllerOnly,
            },
            1,
            dir.path(),
        )
        .unwrap();
        assert!(p.persist(&invalid.join("config.json")).is_err());
        assert!(p.config_dirty);
        assert!(p.command(EngineCommand::Stop, 2, dir.path()).unwrap());
        p.finish().unwrap();
        let valid = dir.path().join("config.json");
        p.persist(&valid).unwrap();
        assert!(!p.config_dirty);
        assert_eq!(
            storage::load_config(&valid).unwrap().mode,
            OperatingMode::LeftControllerOnly
        );
    }
    #[test]
    fn common_soak_is_exclusive_measures_output_and_releases_on_loss() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        let counts = Arc::new(Default::default());
        p.trial =
            Some(trial::Trial::create(dir.path(), &p.snapshot, Some(Arc::clone(&counts))).unwrap());
        let start = 10_000_000;
        let left: ControllerId = "joycon-left".into();
        let make = |side, time: u64, down: bool| {
            let f = frame(side, time, false);
            let mut bytes = vec![0; 63];
            bytes[..4].copy_from_slice(&(time as u32).to_le_bytes());
            bytes[6] = if down { 0x80 } else { 0 };
            bytes[10..16].copy_from_slice(&[0, 8, 128, 0, 8, 128]);
            bytes[53] = 16;
            bytes[54] = 2;
            TransportEvent::Common {
                controller_id: f.controller_id,
                adapter_id: f.adapter_id,
                received_micros: time,
                bytes,
            }
        };
        for side in [Side::Left, Side::Right] {
            p.event(make(side, start, true), start).unwrap();
        }
        assert_eq!(p.snapshot.controllers[&left].buttons, [Button::Zl]);
        p.event(
            TransportEvent::Report(frame(Side::Left, start + 1, false)),
            start + 1,
        )
        .unwrap();
        assert_eq!(p.snapshot.controllers[&left].reports, 1);
        let t = p.trial.as_mut().unwrap();
        assert!(t.probe(&left).hz400);
        assert!(!t.tick(&mut p.snapshot, start).unwrap());
        for i in 1..=400 {
            let now = start + i * 2500;
            p.event(make(Side::Left, now, true), now).unwrap();
        }
        counts[0]
            .submitted
            .store(280, std::sync::atomic::Ordering::Relaxed);
        counts[0]
            .ticks
            .store(396, std::sync::atomic::Ordering::Relaxed);
        counts[0]
            .idle
            .store(116, std::sync::atomic::Ordering::Relaxed);
        counts[0]
            .missed
            .store(4, std::sync::atomic::Ordering::Relaxed);
        counts[0]
            .completed
            .store(275, std::sync::atomic::Ordering::Relaxed);
        p.trial
            .as_mut()
            .unwrap()
            .tick(&mut p.snapshot, start + 1_000_000)
            .unwrap();
        assert!(p.snapshot.phase.contains("USB/IP L 275 R 0 Hz"));
        assert_eq!(p.snapshot.controllers[&left].report_rate_hz, Some(400.));
        let now = start + 1_000_001;
        p.event(
            TransportEvent::State {
                adapter_id: "adapter-left".into(),
                controller_id: Some(left.clone()),
                state: AdapterState::Disconnected,
                detail: None,
                mock: true,
            },
            now,
        )
        .unwrap();
        assert!(p.snapshot.controllers[&left].buttons.is_empty());
        p.event(make(Side::Left, start, true), now).unwrap();
        assert!(p.snapshot.controllers[&left].buttons.is_empty());
        let t = p.trial.as_mut().unwrap();
        assert!(t.tick(&mut p.snapshot, start + 3_600_000_000).unwrap());
        t.finish(&p.snapshot, false).unwrap();
        let path = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let data = std::fs::read_to_string(path).unwrap();
        assert!(data.lines().any(|line| {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            v["hz"] == 400.
                && v["usbip_input_hz"] == 275.
                && v["usbip_submit_hz"] == 280.
                && v["usbip_tick_hz"] == 396.
                && v["usbip_empty_slots"] == 116
                && v["usbip_missed_slots"] == 4
                && v["changes_hz"] == 400.
        }));
    }
    #[test]
    fn integrated_trial_crosses_all_phases_without_changing_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = BridgeConfig::default();
        c.mapping.auto_gyro = true;
        c.mapping.magnetic_input = true;
        c.mapping.auto_magnetic = true;
        let before = serde_json::to_value(&c).unwrap();
        let mut p = Processor::new(c, Box::new(RecordingSink::default()), true).unwrap();
        p.trial = Some(trial::Trial::new(dir.path(), &p.snapshot).unwrap());
        let left: ControllerId = "joycon-left".into();
        let right: ControllerId = "joycon-right".into();
        let l = p.trial.as_ref().unwrap().probe(&left);
        let r = p.trial.as_ref().unwrap().probe(&right);
        use std::sync::atomic::Ordering::Relaxed;
        let start = 5_000_000;
        p.event(
            TransportEvent::Report(frame(Side::Left, start - 1, false)),
            start,
        )
        .unwrap();
        assert!(
            !p.trial
                .as_mut()
                .unwrap()
                .tick(&mut p.snapshot, start)
                .unwrap()
        );
        assert!(!l.keep.load(Relaxed));
        p.event(
            TransportEvent::Report(frame(Side::Right, start, false)),
            start,
        )
        .unwrap();
        for sec in 0..=3600u64 {
            let now = start + sec * 1_000_000;
            if sec == 301 {
                p.event(
                    TransportEvent::State {
                        adapter_id: "adapter-left".into(),
                        controller_id: Some(left.clone()),
                        state: AdapterState::Disconnected,
                        detail: Some("synthetic loss".into()),
                        mock: true,
                    },
                    now,
                )
                .unwrap();
                p.event(
                    TransportEvent::Report(frame(Side::Left, now + 1, false)),
                    now + 1,
                )
                .unwrap();
            }
            if sec == 601 {
                for n in 1..4 {
                    let mut bytes = vec![0; 63];
                    bytes[25] = n;
                    p.event(
                        TransportEvent::Common {
                            adapter_id: "adapter-left".into(),
                            controller_id: left.clone(),
                            received_micros: now,
                            bytes,
                        },
                        now,
                    )
                    .unwrap();
                }
            }
            let done = p
                .trial
                .as_mut()
                .unwrap()
                .tick(&mut p.snapshot, now)
                .unwrap();
            assert_eq!(done, sec == 3600);
            if sec == 0 {
                assert!(l.keep.load(Relaxed));
                assert!(!r.keep.load(Relaxed));
                l.sent.store(100, Relaxed);
            }
            if sec == 300 {
                assert!(!l.keep.load(Relaxed));
                assert!(r.keep.load(Relaxed));
            }
            if sec == 600 {
                assert!(l.keep.load(Relaxed));
                assert!(l.fallback.load(Relaxed));
            }
            if sec == 601 {
                assert!(!l.fallback.load(Relaxed));
                assert_eq!(p.snapshot.controllers[&left].reports, 2);
            }
            if sec == 960 {
                assert!(p.snapshot.phase.contains("rotate"));
            }
            if sec == 1200 {
                assert!(!r.fallback.load(Relaxed));
            }
        }
        p.trial
            .as_mut()
            .unwrap()
            .finish(&p.snapshot, false)
            .unwrap();
        assert!(
            p.sessions
                .values()
                .all(|s| !s.signal.load(Relaxed) && s.background.is_none())
        );
        assert_eq!(serde_json::to_value(&p.config).unwrap(), before);
        let data = std::fs::read_to_string(
            std::fs::read_dir(dir.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path(),
        )
        .unwrap();
        assert_eq!(data.matches("\"checkpoint\":1800").count(), 2);
        assert_eq!(data.matches("\"checkpoint\":3600").count(), 2);
        assert!(data.contains("synthetic loss"));
        assert!(!p.snapshot.hardware_verified);
    }
    #[test]
    fn heavy_input_preserves_both_streams_and_measures_queue_delay() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        p.trial = Some(trial::Trial::new(dir.path(), &p.snapshot).unwrap());
        for n in 0..=2000u64 {
            let now = 1000000 + n * 5000;
            for side in [Side::Left, Side::Right] {
                let mut f = frame(side, now, n % 2 == 1);
                f.bytes[0] = n as u8;
                f.bytes[5] = if n % 2 == 1 { 128 } else { 0 };
                p.trial
                    .as_ref()
                    .unwrap()
                    .probe(&f.controller_id)
                    .received
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                p.event(TransportEvent::Report(f), now + 750).unwrap();
            }
            p.trial
                .as_mut()
                .unwrap()
                .tick(&mut p.snapshot, now + 750)
                .unwrap();
        }
        let log = std::fs::read_to_string(
            std::fs::read_dir(dir.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path(),
        )
        .unwrap();
        let rows: Vec<_> = log
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .filter(|r| r.get("sec").is_some())
            .collect();
        assert_eq!(rows.len(), 20);
        for row in rows {
            assert_eq!(row["side_rx"], 200);
            assert_eq!(row["max_queue_us"], 750);
            assert_eq!(row["button_changes"], 200);
            assert_eq!(row["stick_changes"], 200);
            assert_eq!(row["hz"], 200.0);
        }
    }

    #[test]
    fn recording_in_trial_preserves_first_common_and_side_reports() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Processor::new(
            BridgeConfig::default(),
            Box::new(RecordingSink::default()),
            true,
        )
        .unwrap();
        p.trial = Some(trial::Trial::new(dir.path(), &p.snapshot).unwrap());
        p.command(EngineCommand::SetRecording { enabled: true }, 0, dir.path())
            .unwrap();
        let f = frame(Side::Left, 20, true);
        p.event(
            TransportEvent::Common {
                controller_id: f.controller_id.clone(),
                adapter_id: f.adapter_id.clone(),
                received_micros: 10,
                bytes: vec![1; 63],
            },
            10,
        )
        .unwrap();
        p.event(TransportEvent::Report(f), 20).unwrap();
        p.command(
            EngineCommand::SetRecording { enabled: false },
            30,
            dir.path(),
        )
        .unwrap();
        p.event(TransportEvent::Report(frame(Side::Left, 40, false)), 40)
            .unwrap();
        let captures = dir.path().join("captures");
        // Windows keeps a private-directory marker alongside the recording.
        std::fs::write(captures.join("another-file.txt"), b"not JSON").unwrap();
        let files: Vec<_> = captures
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "jsonl"))
            .collect();
        assert_eq!(files.len(), 1);
        let rows = std::fs::read_to_string(&files[0])
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<CaptureEvent>(s).unwrap())
            .collect::<Vec<_>>();
        assert!(matches!(rows.first(), Some(CaptureEvent::Start { .. })));
        let times: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                CaptureEvent::Common { micros, .. } => Some(*micros),
                CaptureEvent::Report { report } => Some(report.received_micros),
                _ => None,
            })
            .collect();
        assert_eq!(times, [10, 20]);
    }
}
