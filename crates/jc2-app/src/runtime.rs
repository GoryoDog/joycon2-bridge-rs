use crate::{
    ipc::{self, EngineCommand, Message, Reply},
    storage,
};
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
    pub last_error: Option<String>,
}

impl ControllerView {
    fn new(side: Side) -> Self {
        Self {
            side,
            state: "waiting".into(),
            reports: 0,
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

struct CalibrationJob {
    started: u64,
    sum: [f64; 3],
    squares: [f64; 3],
    count: u64,
}

/// Shared by real acquisition, explicit mock mode and offline replay. Tests can
/// inject a sink without opening USB, installing a driver or emitting OS input.
pub struct Processor {
    pub config: BridgeConfig,
    pub snapshot: EngineSnapshot,
    decoders: BTreeMap<ControllerId, Decoder>,
    mapping: MappingEngine,
    sink: Box<dyn Sink>,
    calibration: BTreeMap<ControllerId, CalibrationJob>,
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
            snapshot.controllers.insert(controller.id.clone(), view);
        }
        let mapping = MappingEngine::new(config.mapping.clone(), config.mode);
        Ok(Self {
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
            if let Err(error) = self.sink.send(&event) {
                self.snapshot.phase = "output failed".into();
                self.snapshot.note(error.to_string());
                self.terminal_failure = Some(error.to_string());
                self.mapping.release_all();
                self.snapshot.held_keys = 0;
                self.snapshot.neutralized = self.sink.neutralize().is_ok();
                return Err(error.to_string());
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
                self.snapshot.note(format!("{id}: {error}"));
                return Ok(());
            }
        };
        let view = self
            .snapshot
            .controllers
            .entry(id.clone())
            .or_insert_with(|| ControllerView::new(report.side));
        view.state = "streaming".into();
        view.reports += 1;
        view.last_received_micros = report.received_micros;
        view.buttons = decoded.controls.buttons.iter().copied().collect();
        view.stick_raw = decoded.controls.stick_raw;
        if let Some(error) = decoded.motion_error {
            view.motion_errors += 1;
            view.last_error = Some(error.to_string());
        }
        let events = self.mapping.apply(decoded.controls);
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
                if sample.gyro_valid && !sample.recovered_gap && !sample.interval_aliased_possible {
                    if let Some(rate) = sample.angular_velocity_rad_s
                        && let Some(job) = self.calibration.get_mut(&id)
                    {
                        job.count += 1;
                        for axis in 0..3 {
                            job.sum[axis] += rate[axis];
                            job.squares[axis] += rate[axis] * rate[axis];
                        }
                    }
                    // During an explicit calibration the corresponding mouse is
                    // still, regardless of accidental small sensor fluctuations.
                    if !self.calibration.contains_key(&id)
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
        }
        Ok(())
    }

    pub fn event(&mut self, event: TransportEvent, now: u64) -> Result<(), String> {
        match event {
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
                    if let Some(detail) = detail {
                        view.last_error = Some(detail);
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
        view.buttons.clear();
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
        let ready: Vec<_> = self
            .calibration
            .iter()
            .filter(|(_, job)| now.saturating_sub(job.started) >= 2_000_000)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ready {
            let job = self.calibration.remove(&id).expect("existing calibration");
            let n = job.count as f64;
            let mean = job.sum.map(|v| v / n.max(1.0));
            let stable = job.count >= 100
                && (0..3).all(|axis| {
                    let variance = (job.squares[axis] / n - mean[axis] * mean[axis]).max(0.0);
                    variance.sqrt() < 0.035 && mean[axis].abs() < 0.25
                });
            if stable {
                let bias = BiasCalibration {
                    radians_per_second: mean,
                    origin: BiasOrigin::ExplicitRestCalibration,
                };
                self.decoders
                    .get_mut(&id)
                    .ok_or("missing decoder")?
                    .set_bias(bias)
                    .map_err(|e| e.to_string())?;
                if let Some(c) = self.config.controllers.iter_mut().find(|c| c.id == id) {
                    c.gyro_bias_radians_per_second = mean;
                    c.gyro_bias_calibrated = true;
                }
                if let Some(writer) = &mut self.recording {
                    write_event(
                        writer,
                        &CaptureEvent::Bias {
                            id: id.clone(),
                            radians_per_second: Some(mean),
                        },
                    )?;
                }
                self.config_dirty = true;
                if let Some(v) = self.snapshot.controllers.get_mut(&id) {
                    v.calibration = "fixed rest calibration saved".into();
                }
            } else if let Some(v) = self.snapshot.controllers.get_mut(&id) {
                v.calibration = "calibration rejected: hold still with valid motion input".into();
            }
        }
        Ok(())
    }

    pub fn command(
        &mut self,
        command: EngineCommand,
        now: u64,
        state_dir: &Path,
    ) -> Result<bool, String> {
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
                let mut candidate = self.config.clone();
                candidate.mapping = settings.clone();
                candidate.validate().map_err(|e| e.to_string())?;
                let events = self.mapping.set_settings(settings);
                self.output(events)?;
                self.config = candidate;
                self.config_dirty = true;
            }
            EngineCommand::CalibrateGyro { controller_id } => {
                let view = self
                    .snapshot
                    .controllers
                    .get_mut(&controller_id)
                    .ok_or("unknown controller")?;
                if view.state != "streaming" {
                    return Err("controller must be streaming before calibration".into());
                }
                view.calibration = "keep still for two seconds".into();
                self.calibration.insert(
                    controller_id,
                    CalibrationJob {
                        started: now,
                        sum: [0.0; 3],
                        squares: [0.0; 3],
                        count: 0,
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
                            version: 2,
                            decoder: DECODER_REVISION.into(),
                        },
                    )?;
                    for c in &self.config.controllers {
                        write_event(
                            &mut writer,
                            &CaptureEvent::Bias {
                                id: c.id.clone(),
                                radians_per_second: c
                                    .gyro_bias_calibrated
                                    .then_some(c.gyro_bias_radians_per_second),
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
    pub config_path: PathBuf,
    pub state_dir: PathBuf,
    pub mock: bool,
    pub run_for_ms: Option<u64>,
}

fn binding(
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
            })
            .map_err(|e| e.to_string())?,
        )
    };
    let mut processor = Processor::new(config, sink, options.mock)?;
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
            let (binding, transport) = binding(&processor.config, index, options.mock)?;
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
            CaptureEvent::Start { version, decoder } if first && matches!(version, 1 | 2) => {
                capture_version = version;
                if version == 2 {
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
            CaptureEvent::Bias {
                id,
                radians_per_second,
            } => {
                if capture_version != 2 {
                    return Err("Bias record requires capture v2".into());
                }
                let bias = if let Some(rate) = radians_per_second {
                    if rate.iter().any(|v| v.abs() > 1.0) {
                        return Err("Invalid recorded bias".into());
                    }
                    BiasCalibration {
                        radians_per_second: rate,
                        origin: BiasOrigin::ExplicitRestCalibration,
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
        let c = BridgeConfig::default();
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
        std::fs::write(&path, r#"{"event":"start","version":3,"decoder":"future"}"#).unwrap();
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
}
