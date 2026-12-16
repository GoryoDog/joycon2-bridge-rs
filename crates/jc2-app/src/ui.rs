//! Native presentation client. The engine owns all input/output timing and keeps
//! running when this window closes.

mod adapters;
mod discovery;
mod jobs;
mod motion;
mod output;
#[cfg(test)]
mod tests;
mod widgets;
mod workspace;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use eframe::egui::{self, Rect, pos2};
use jc2_core::{BridgeConfig, ControllerId, OperatingMode};
use jc2_transport::AdapterInfo;

use crate::{
    ipc::{self, EngineCommand},
    runtime::{ControllerView, EngineSnapshot},
    storage,
};
use jobs::{Background, Completion, DiscoveredPeer, Preferences, SystemPreferences};
use widgets::Effects;

pub struct CaptureOptions {
    pub output: PathBuf,
    pub state: String,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Workspace,
    Output,
    Diagnostics,
}

#[derive(Default)]
struct LayoutProbe {
    primary: Option<Rect>,
    modes: Option<[Rect; 3]>,
    profiles: Option<[Rect; 3]>,
    gyro: Option<[Rect; 3]>,
    bindings: Option<Rect>,
    slider: Option<Rect>,
    controls: Vec<Rect>,
}

struct CaptureState {
    options: CaptureOptions,
    frames: usize,
    requested: bool,
    saving: bool,
    result: Arc<Mutex<Option<Result<(), String>>>>,
}

struct NativeApp {
    config_path: PathBuf,
    state_dir: PathBuf,
    config: BridgeConfig,
    snapshot: Option<EngineSnapshot>,
    background: Background,
    preferences: Preferences,
    preferences_pending: bool,
    preferences_changed: bool,
    preset_name: String,
    pending_delete: Option<String>,
    pending_clear: Option<ControllerId>,
    system_preferences: SystemPreferences,
    adapters: Vec<AdapterInfo>,
    review: Option<adapters::Change>,
    wake_review: Option<(usize, jc2_transport::AdapterBinding)>,
    restart_required: bool,
    reveal_message: bool,
    peers: BTreeMap<ControllerId, Vec<DiscoveredPeer>>,
    scanning: BTreeMap<ControllerId, discovery::Scan>,
    auto_start: bool,
    page: Page,
    appearance_open: bool,
    setup_open: bool,
    loaded: bool,
    status_known: bool,
    status_pending: bool,
    action_pending: bool,
    study_progress: Option<Arc<Mutex<String>>>,
    record_next_start: bool,
    adapters_pending: bool,
    mapping_dirty: bool,
    setup_dirty: bool,
    mock_mode: bool,
    last_status: Instant,
    message: Option<(String, bool)>,
    capture: Option<CaptureState>,
    layout: LayoutProbe,
}

pub fn launch(
    config_path: PathBuf,
    state_dir: PathBuf,
    capture: Option<CaptureOptions>,
) -> Result<(), String> {
    if let Some(options) = &capture {
        if ![
            "setup",
            "winusb",
            "warning",
            "oem",
            "scanning",
            "connected",
            "mode",
            "pressed",
            "slider",
            "presets",
            "optical",
            "sensors",
            "diagnostics",
            "trial",
            "armed",
            "wake",
            "output",
        ]
        .contains(&options.state.as_str())
        {
            return Err(
                "preview state must be setup, winusb, warning, oem, scanning, connected, mode, pressed, slider, presets, optical, sensors, diagnostics, trial, armed, wake or output".into(),
            );
        }
        if !options.width.is_finite()
            || !options.height.is_finite()
            || !options.scale.is_finite()
            || !(880.0..=2560.0).contains(&options.width)
            || !(640.0..=1600.0).contains(&options.height)
            || !(1.0..=2.0).contains(&options.scale)
        {
            return Err(
                "preview dimensions must be 880..2560 by 640..1600 logical points at scale 1..2"
                    .into(),
            );
        }
    }
    let width = capture
        .as_ref()
        .map_or(1120.0, |options| options.width * options.scale);
    let height = capture
        .as_ref()
        .map_or(780.0, |options| options.height * options.scale);
    let result = Arc::new(Mutex::new(None));
    let result_for_app = result.clone();
    let is_capture = capture.is_some();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([width, height])
            .with_min_inner_size([880.0, 640.0])
            .with_title("Joy-Con 2 Bridge"),
        ..Default::default()
    };
    eframe::run_native(
        "Joy-Con 2 Bridge",
        options,
        Box::new(move |creation| {
            widgets::configure(&creation.egui_ctx);
            let mut app = NativeApp::new(config_path, state_dir);
            if let Some(capture) = capture {
                creation.egui_ctx.set_pixels_per_point(capture.scale);
                app.prepare_preview(&capture.state);
                app.capture = Some(CaptureState {
                    options: capture,
                    frames: 0,
                    requested: false,
                    saving: false,
                    result: result_for_app,
                });
            } else {
                app.load(&creation.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| error.to_string())?;
    if is_capture {
        result
            .lock()
            .map_err(|_| "capture result unavailable")?
            .take()
            .unwrap_or_else(|| Err("window closed before a rendered screenshot was saved".into()))
    } else {
        Ok(())
    }
}

impl NativeApp {
    fn new(config_path: PathBuf, state_dir: PathBuf) -> Self {
        Self {
            config_path,
            state_dir,
            config: BridgeConfig::default(),
            snapshot: None,
            background: Background::default(),
            preferences: Preferences::default(),
            preferences_pending: false,
            preferences_changed: false,
            preset_name: String::new(),
            pending_delete: None,
            pending_clear: None,
            system_preferences: SystemPreferences::default(),
            adapters: Vec::new(),
            review: None,
            wake_review: None,
            restart_required: false,
            reveal_message: false,
            peers: BTreeMap::new(),
            scanning: BTreeMap::new(),
            auto_start: false,
            page: Page::Workspace,
            appearance_open: false,
            setup_open: true,
            loaded: false,
            status_known: false,
            status_pending: false,
            action_pending: false,
            study_progress: None,
            record_next_start: false,
            adapters_pending: false,
            mapping_dirty: false,
            setup_dirty: false,
            mock_mode: false,
            last_status: Instant::now() - Duration::from_secs(5),
            message: None,
            capture: None,
            layout: LayoutProbe::default(),
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            reduced_motion: self.preferences.reduced_motion(self.system_preferences),
            reduced_transparency: self
                .preferences
                .reduced_transparency(self.system_preferences),
        }
    }

    fn running(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.running)
    }
    fn preview(&self) -> bool {
        self.capture.is_some()
    }

    fn spawn(
        &mut self,
        context: &egui::Context,
        work: impl FnOnce() -> Completion + Send + 'static,
    ) {
        if let Err(error) = self.background.spawn(context, work) {
            self.message = Some((error, true));
            self.action_pending = false;
        }
    }

    fn load(&mut self, context: &egui::Context) {
        let config = self.config_path.clone();
        let state = self.state_dir.clone();
        self.spawn(context, move || jobs::load(&config, &state));
    }

    fn refresh_adapters(&mut self, context: &egui::Context) {
        if self.preview() || self.adapters_pending {
            return;
        }
        self.review = None;
        match self
            .background
            .spawn(context, || Completion::Adapters(crate::native_adapters()))
        {
            Ok(()) => self.adapters_pending = true,
            Err(error) => {
                self.adapters.clear();
                self.message = Some((error, true));
            }
        }
    }

    fn reload_config(&mut self, context: &egui::Context) {
        self.reload_config_with_notice(context, "Setup reloaded.".into());
    }

    fn reload_config_with_notice(&mut self, context: &egui::Context, notice: String) {
        if self.preview() {
            return;
        }
        self.action_pending = true;
        let path = self.config_path.clone();
        let state = self.state_dir.clone();
        self.spawn(context, move || Completion::ConfigReloaded {
            config: jobs::load_profile(&path, &state),
            notice,
        });
    }

    fn command(&mut self, context: &egui::Context, command: EngineCommand) {
        if self.preview() {
            if let (Some(snapshot), EngineCommand::SetMode { mode }) = (&mut self.snapshot, command)
            {
                snapshot.mode = mode;
            }
            return;
        }
        self.action_pending = true;
        let state = self.state_dir.clone();
        let applied_mapping = matches!(command, EngineCommand::UpdateMapping { .. });
        self.spawn(context, move || Completion::Command {
            reply: ipc::request(&state, command),
            applied_mapping,
        });
    }

    fn change_mode(&mut self, context: &egui::Context, mode: OperatingMode) {
        self.config.mode = mode;
        if self.running() {
            self.command(context, EngineCommand::SetMode { mode });
        } else if !self.preview() {
            self.save_setup(context);
        }
    }

    fn apply_mapping(&mut self, context: &egui::Context) {
        if self.preview() {
            self.mapping_dirty = false;
            return;
        }
        if self.running() {
            self.command(
                context,
                EngineCommand::UpdateMapping {
                    settings: self.config.mapping.clone(),
                },
            );
        } else {
            self.save_setup(context);
        }
    }

    fn save_setup(&mut self, context: &egui::Context) {
        if self.preview() {
            self.setup_dirty = false;
            return;
        }
        if self.running() {
            self.message = Some((
                "Stop the engine before changing connection setup.".into(),
                true,
            ));
            return;
        }
        self.action_pending = true;
        let config = self.config.clone();
        let path = self.config_path.clone();
        self.spawn(context, move || {
            Completion::Saved(storage::save_config(&path, &config))
        });
    }

    fn start_or_stop(&mut self, context: &egui::Context) {
        if self.preview() {
            return;
        }
        if self.running() {
            self.command(context, EngineCommand::Stop);
            return;
        }
        self.launch(context, false, false);
    }
    fn launch(&mut self, context: &egui::Context, trial: bool, soak05: bool) {
        if self.preview() || self.running() {
            return;
        }
        self.action_pending = true;
        self.message = None;
        let config = self.config.clone();
        let path = self.config_path.clone();
        let state = self.state_dir.clone();
        let mock = self.mock_mode;
        let record_input = self.record_next_start;
        self.spawn(context, move || {
            Completion::Started((|| {
                storage::save_config(&path, &config)?;
                let mut child =
                    storage::launch_engine(&path, &state, mock, trial, soak05, record_input)?;
                for _ in 0..50 {
                    if ipc::request(&state, EngineCommand::Status).is_ok_and(|reply| {
                        reply.ok
                            && reply.snapshot.is_some_and(|snapshot| {
                                snapshot.running && (!record_input || snapshot.recording)
                            })
                    }) {
                        return Ok(());
                    }
                    if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                        let log = std::fs::read_to_string(state.join("engine-startup.log"))
                            .unwrap_or_default();
                        let detail: String = log.chars().take(4096).collect();
                        return Err(format!("The engine exited ({status}). {detail}"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(
                    "The engine did not become available. Check its startup log in Diagnostics."
                        .into(),
                )
            })())
        });
    }

    fn setup_driver(&mut self, context: &egui::Context) {
        if self.preview() {
            return;
        }
        self.action_pending = true;
        let config = self.config.clone();
        let path = self.config_path.clone();
        let state = self.state_dir.clone();
        self.spawn(context, move || {
            Completion::SetupOpened((|| {
                storage::save_config(&path, &config)?;
                let bundle = config
                    .output
                    .driver_bundle_directory
                    .clone()
                    .map(Ok)
                    .unwrap_or_else(storage::bundled_driver_directory)?;
                storage::launch_driver_setup(&path, &state, &bundle)
            })())
        });
    }

    fn save_preferences(&mut self, context: &egui::Context) {
        if self.preview() {
            return;
        }
        // A preset save and an appearance change share one preferences file.
        // Serialize writes and flush the newest pending state on completion.
        if self.preferences_pending {
            self.preferences_changed = true;
            return;
        }
        self.preferences_pending = true;
        self.preferences_changed = false;
        let preferences = self.preferences.clone();
        let path = self.state_dir.join("ui-preferences.json");
        if let Err(error) = self.background.spawn(context, move || {
            Completion::PreferencesSaved(storage::write_json(&path, &preferences))
        }) {
            self.preferences_pending = false;
            self.message = Some((error, true));
        }
    }

    fn accept_result(&mut self, result: Result<(), String>, success: Option<&str>) {
        match result {
            Ok(()) => {
                if let Some(message) = success {
                    self.message = Some((message.into(), false));
                }
            }
            Err(error) => self.message = Some((error, true)),
        }
    }

    fn drain_jobs(&mut self, context: &egui::Context) {
        while let Ok(completion) = self.background.receiver.try_recv() {
            match completion {
                Completion::Loaded {
                    config,
                    preferences,
                    system,
                } => {
                    self.preferences = preferences;
                    self.system_preferences = system;
                    context.set_zoom_factor(self.preferences.scale);
                    match config {
                        Ok(config) => {
                            self.setup_open = !config.missing_setup().is_empty();
                            self.config = config;
                            self.loaded = true;
                        }
                        Err(error) => self.message = Some((error, true)),
                    }
                    self.refresh_adapters(context);
                }
                Completion::ConfigReloaded {
                    config: result,
                    notice,
                } => {
                    self.action_pending = false;
                    match result {
                        Ok(config) => {
                            self.config = config;
                            self.loaded = true;
                            self.setup_dirty = false;
                            self.mapping_dirty = false;
                            self.message = Some((notice, false));
                            self.reveal_message = true;
                        }
                        Err(error) => self.message = Some((error, true)),
                    }
                }
                Completion::Status(result) => {
                    self.status_pending = false;
                    self.status_known = true;
                    let was_running = self.running();
                    match result {
                        Ok(reply) if reply.ok => {
                            if let Some(snapshot) = reply.snapshot {
                                self.config.mode = snapshot.mode;
                                self.mock_mode = snapshot.mock;
                                self.snapshot = Some(snapshot);
                            }
                        }
                        _ => self.snapshot = None,
                    }
                    if was_running && !self.running() {
                        self.reload_config(context);
                    }
                }
                Completion::Command {
                    reply: result,
                    applied_mapping,
                } => {
                    self.action_pending = false;
                    let result = result.and_then(|reply| {
                        if reply.ok {
                            Ok(())
                        } else {
                            Err(reply.message.unwrap_or_else(|| {
                                "The engine could not apply this change.".into()
                            }))
                        }
                    });
                    if result.is_ok() && applied_mapping {
                        self.mapping_dirty = false;
                    }
                    self.accept_result(result, None);
                    self.last_status = Instant::now() - Duration::from_secs(5);
                }
                Completion::Wake(result) => {
                    self.action_pending = false;
                    self.reveal_message = true;
                    self.message = Some(match result {
                        Ok(side) => (
                            format!(
                                "{side:?} adapter stored and first input received. After lights go out, test a regular button. Wake is not verified yet."
                            ),
                            false,
                        ),
                        Err(e) => (format!("Registration unconfirmed. {e}"), true),
                    });
                }
                Completion::Saved(result) => {
                    self.action_pending = false;
                    if result.is_ok() {
                        self.setup_dirty = false;
                        self.mapping_dirty = false;
                    }
                    self.accept_result(result, Some("Changes saved."));
                }
                Completion::Protocol(result) => {
                    self.study_progress = None;
                    self.action_pending = false;
                    self.reveal_message = true;
                    self.message = Some(match result {
                        Ok(text) => (text, false),
                        Err(e) => (e, true),
                    });
                }
                Completion::Started(result) => {
                    self.action_pending = false;
                    if result.is_ok() {
                        self.record_next_start = false;
                        self.setup_dirty = false;
                        self.mapping_dirty = false;
                    }
                    self.accept_result(result, None);
                    self.last_status = Instant::now() - Duration::from_secs(5);
                }
                Completion::Adapters(result) => {
                    self.adapters_pending = false;
                    self.accept_inventory(result);
                }
                Completion::UsbChanged(result) => {
                    self.finish_change(result);
                    self.refresh_adapters(context);
                }
                Completion::Scan { controller, result } => {
                    if self.finish_scan(controller, result) {
                        self.auto_start = false;
                        self.start_or_stop(context);
                    }
                }
                Completion::PreferencesSaved(result) => {
                    self.preferences_pending = false;
                    self.accept_result(result, None);
                    if self.preferences_changed {
                        self.save_preferences(context);
                    }
                }
                Completion::SetupOpened(result) => {
                    self.action_pending = false;
                    self.reveal_message = true;
                    self.restart_required |=
                        result.as_ref().is_ok_and(|report| report.restart_required);
                    match result {
                        Ok(report) => self.reload_config_with_notice(context, if report.restart_required {
                            "Output devices are set up. Restart Windows before starting the bridge.".into()
                        } else {
                            "Output devices are set up. Your saved connection settings are ready to use.".into()
                        }),
                        Err(error) => self.message = Some((error, true)),
                    }
                }
                Completion::CaptureSaved(result) => {
                    if let Some(capture) = &self.capture
                        && let Ok(mut slot) = capture.result.lock()
                    {
                        *slot = Some(result);
                    }
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn poll(&mut self, context: &egui::Context) {
        self.drain_jobs(context);
        self.poll_scans();
        if self.preview() {
            return;
        }
        if !self.status_pending && self.last_status.elapsed() >= Duration::from_millis(600) {
            self.status_pending = true;
            self.last_status = Instant::now();
            let state = self.state_dir.clone();
            self.spawn(context, move || {
                Completion::Status(ipc::request(&state, EngineCommand::Status))
            });
        }
        context.request_repaint_after(Duration::from_millis(250));
    }

    fn prepare_preview(&mut self, state: &str) {
        self.loaded = true;
        self.status_known = true;
        self.mock_mode = true;
        self.setup_open = matches!(
            state,
            "setup" | "winusb" | "warning" | "oem" | "scanning" | "wake"
        );
        if self.setup_open {
            self.prepare_adapter_preview(state == "winusb");
            if state == "wake" {
                self.adapters[0].driver = Some("WinUSB".into());
                self.config.controllers[0].bluetooth_address = Some("02:00:00:00:00:01".into());
                self.wake_review = crate::runtime::binding(&self.config, 0, false)
                    .ok()
                    .map(|(b, _)| (0, b));
            }
            if state == "scanning" {
                for (index, controller) in self.config.controllers.iter().enumerate() {
                    self.adapters[index].driver = Some("WinUSB".into());
                    self.scanning.insert(
                        controller.id.clone(),
                        discovery::Scan::preview(self.adapters[index].id.0.clone()),
                    );
                }
            }
            if state == "oem" {
                for (index, adapter) in self.adapters.iter_mut().enumerate() {
                    adapter.driver = Some("BTHUSB".into());
                    adapter.location = format!("Port_#{:04}.Hub_#0012", index + 1);
                    adapter.windows = Some(jc2_transport::WindowsAdapterStatus {
                        problem_code: Some(if index == 0 { 31 } else { 14 }),
                        started: false,
                        transport_visible: false,
                        driver_inf: Some("oem46.inf".into()),
                        setup_blocked: (index == 1)
                            .then(|| "Restart Windows before changing this UB500.".into()),
                    });
                }
            }
            if state == "warning" {
                self.adapters[0].windows = Some(jc2_transport::WindowsAdapterStatus {
                    problem_code: Some(10),
                    started: false,
                    transport_visible: false,
                    driver_inf: Some("bth.inf".into()),
                    setup_blocked: None,
                });
                self.adapters[0].location = "Port_#0002.Hub_#0001".into();
                self.config.adapters[1].device_id = None;
            }
            return;
        }
        for (index, adapter) in self.config.adapters.iter_mut().enumerate() {
            adapter.device_id = Some(format!("preview-usb-{index}"));
        }
        for (index, controller) in self.config.controllers.iter_mut().enumerate() {
            controller.bluetooth_address = Some(format!("02:00:00:00:00:{:02X}", index + 1));
        }
        self.config.output.managed_controller_instance = Some("preview-owned-controller".into());
        let mut snapshot = EngineSnapshot::new(true);
        snapshot.phase = "running".into();
        for controller in &self.config.controllers {
            snapshot.controllers.insert(
                controller.id.clone(),
                ControllerView {
                    side: controller.side,
                    state: "streaming".into(),
                    reports: 0,
                    report_rate_hz: None,
                    motion_samples: 0,
                    motion_errors: 0,
                    last_received_micros: 0,
                    buttons: Vec::new(),
                    stick_raw: [2048, 2048],
                    gyro_rad_s: None,
                    accel_m_s2: None,
                    config_origin: "preview".into(),
                    connection_interval_us: None,
                    att_mtu: None,
                    calibration: "Preview only".into(),
                    magnetic_status: "Preview only".into(),
                    magnetic_raw: None,
                    magnetic_corrected: None,
                    disconnects: 0,
                    last_disconnect: None,
                    last_error: None,
                },
            );
        }
        if state == "armed" || state == "trial" {
            self.record_next_start = state == "armed";
            self.page = Page::Diagnostics;
            self.snapshot = None;
            return;
        }
        if state == "diagnostics" {
            self.page = Page::Diagnostics;
            for view in snapshot.controllers.values_mut() {
                view.connection_interval_us = Some(7500);
                view.att_mtu = Some(512);
                view.report_rate_hz = Some(if view.side == jc2_core::Side::Left {
                    120.0
                } else {
                    132.5
                });
                view.reports = if view.side == jc2_core::Side::Left {
                    1200
                } else {
                    1325
                };
            }
        }
        self.snapshot = Some(snapshot);
        if matches!(state, "slider" | "presets" | "optical" | "output") {
            self.page = Page::Output;
        }
        if matches!(state, "slider" | "presets") {
            self.config.mapping.profile = jc2_core::OutputProfile::KeyboardMouse;
            self.preset_name = "Desktop".into();
            self.preferences
                .presets
                .insert(self.preset_name.clone(), self.config.mapping.clone());
        }
        if state == "sensors" {
            self.config.mapping.magnetic_input = true;
            self.config.mapping.auto_gyro = true;
        }
    }

    fn handle_capture(&mut self, context: &egui::Context) {
        let image = context.input(|input| {
            input.events.iter().find_map(|event| {
                if let egui::Event::Screenshot { image, .. } = event {
                    Some(image.clone())
                } else {
                    None
                }
            })
        });
        let Some(capture) = &mut self.capture else {
            return;
        };
        capture.frames += 1;
        if let Some(image) = image
            && !capture.saving
        {
            capture.saving = true;
            let output = capture.options.output.clone();
            let metadata = serde_json::json!({
                "state": capture.options.state, "logical_width": capture.options.width, "logical_height": capture.options.height,
                "pixels_per_point": capture.options.scale, "pixel_width": image.width(), "pixel_height": image.height(),
                "renderer": "eframe 0.33 / egui_glow", "simulated_preview": true, "hardware_accessed": false,
                "capture_path": "ViewportCommand::Screenshot -> Event::Screenshot", "interaction": match capture.options.state.as_str() {
                    "mode" | "optical" | "presets" => "egui pointer click",
                    "slider" => "egui pointer drag",
                    "pressed" => "egui pointer held",
                    "sensors" => "scroll to calibration controls",
                    _ => "static preview",
                }
            });
            self.spawn(context, move || {
                Completion::CaptureSaved((|| {
                    if let Some(parent) =
                        output.parent().filter(|path| !path.as_os_str().is_empty())
                    {
                        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                    }
                    image::save_buffer(
                        &output,
                        image.as_raw(),
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .map_err(|error| error.to_string())?;
                    storage::write_json(&output.with_extension("json"), &metadata)
                })())
            });
            return;
        }
        if capture.frames >= 20 && !capture.requested {
            capture.requested = true;
            context.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if capture.frames > 300 && !capture.saving {
            if let Ok(mut slot) = capture.result.lock() {
                *slot = Some(Err("the native renderer did not return a screenshot".into()));
            }
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        context.request_repaint_after(Duration::from_millis(16));
    }
}

impl eframe::App for NativeApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(context);
        self.render(context);
        self.handle_capture(context);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [1.0, 1.0, 1.0, 1.0]
    }

    fn raw_input_hook(&mut self, _context: &egui::Context, input: &mut egui::RawInput) {
        let Some(capture) = &self.capture else {
            return;
        };
        input.time = Some(capture.frames as f64 / 60.0);
        input.predicted_dt = 1.0 / 60.0;
        input.focused = true;
        // Native windows may begin with an external cursor outside the viewport.
        // Keep renderer/system events, but make capture interaction deterministic.
        input.events.retain(|event| {
            !matches!(
                event,
                egui::Event::PointerMoved(_)
                    | egui::Event::PointerButton { .. }
                    | egui::Event::PointerGone
                    | egui::Event::MouseMoved(_)
                    | egui::Event::MouseWheel { .. }
                    | egui::Event::Key { .. }
            )
        });
        let frame = capture.frames;
        let target = match capture.options.state.as_str() {
            "pressed" => self.layout.primary.map(|rect| rect.center()),
            "mode" => self.layout.modes.map(|rects| rects[1].center()),
            "presets" => self.layout.bindings.map(|r| r.center()),
            "optical" => self.layout.profiles.map(|rects| rects[1].center()),
            "slider" => self.layout.slider.map(|rect| {
                pos2(
                    rect.left() + rect.width() * if frame < 3 { 0.60 } else { 0.72 },
                    rect.center().y,
                )
            }),
            _ => None,
        };
        if let Some(position) = target
            && frame >= 1
        {
            input.events.push(egui::Event::PointerMoved(position));
            if frame == 2
                || (frame == 3
                    && matches!(
                        capture.options.state.as_str(),
                        "mode" | "optical" | "presets"
                    ))
            {
                input.events.push(egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: frame == 2,
                    modifiers: egui::Modifiers::default(),
                });
            }
        }
    }
}
