#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ipc;
mod protocol;
#[cfg(any(windows, test))]
mod purge;
mod runtime;
mod storage;
#[cfg(feature = "gui")]
mod ui;
#[cfg(any(windows, test))]
mod uninstall;
#[cfg(windows)]
mod windows_privacy;
mod winusb;

use clap::{Parser, Subcommand, ValueEnum};
use jc2_core::{AdapterId, BridgeConfig, OperatingMode};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "joycon2-bridge",
    version,
    about = "Native Joy-Con 2 keyboard and mouse bridge"
)]
struct Cli {
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,
    #[arg(long, global = true, hide = true)]
    setup_request: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Restricted entry point used by the installed Windows uninstaller.
    #[cfg(windows)]
    #[command(hide = true)]
    UninstallCleanup {
        #[arg(long)]
        purge_data: bool,
    },
    /// Read-only comparison before setup writes the per-user output ledger.
    #[cfg(windows)]
    #[command(hide = true)]
    CheckInstallProfile { local_app_data: PathBuf },
    /// Open the native desktop interface. Closing it leaves the engine running.
    Gui,
    /// Create the initial two-adapter configuration without choosing devices.
    InitConfig {
        #[arg(long)]
        force: bool,
    },
    /// Compare native and common BLE notifications on both radios without HID output.
    ProtocolTrial {
        /// Experimental v28: native 400 Hz control followed by the short 05 test.
        #[arg(long,conflicts_with_all=["motion","wake_only"])]
        hz400: bool,
        /// Only test button wake through first native input, without re-registering.
        #[arg(long, conflicts_with = "motion")]
        wake_only: bool,
        /// Guided 90s raw capture, including buttons and motion, on both radios.
        #[arg(long)]
        motion: bool,
    },
    /// Run the background engine. Mock mode never emits operating-system input.
    Engine {
        #[arg(long)]
        mock: bool,
        #[arg(long)]
        run_for_ms: Option<u64>,
        /// One hour on both dedicated UB500s with temporary v26 RAM firmware.
        #[arg(long,conflicts_with_all=["mock","run_for_ms"])]
        trial: bool,
        /// One hour of 05-only Joy-Con output with a targeted wireless wake attempt.
        #[arg(long,conflicts_with_all=["trial","mock","run_for_ms"])]
        soak05: bool,
        /// Open a private capture before starting either input worker.
        #[arg(long)]
        record_input: bool,
    },
    /// Run a deterministic complete input-to-HID simulation without hardware.
    Demo {
        #[arg(long, default_value_t = 300)]
        duration_ms: u64,
        #[arg(long)]
        json: bool,
    },
    /// Decode a local raw-report JSONL capture without emitting OS input.
    Replay {
        #[arg(long)]
        input: PathBuf,
        /// Compare eligible right P0 pairs with the Integrated 03 candidate model.
        #[arg(long)]
        analyze_p0: bool,
        /// Write per-frame motion and optional research data to a new JSONL file.
        #[arg(long)]
        motion_output: Option<PathBuf>,
        /// Include Integrated 04 device-axis rotVel numbers (no Steam connection).
        #[arg(long, requires = "motion_output")]
        steam_scale: bool,
        #[arg(long)]
        json: bool,
    },
    /// Inspect prerequisites and configuration without installing anything.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// List exact USB adapter identities.
    Adapters,
    /// Scan an explicitly selected, otherwise idle adapter for BLE peers.
    Scan {
        #[arg(long)]
        adapter: String,
        #[arg(long)]
        firmware_directory: Option<PathBuf>,
        #[arg(long, default_value_t = 5000)]
        duration_ms: u64,
    },
    /// Read the background engine status.
    Status,
    /// Release generated inputs and stop the background engine.
    Stop,
    /// Change the active operating mode.
    Mode {
        #[arg(value_enum)]
        mode: Mode,
    },
    /// Bind one exact UB500 to WinUSB or restore its Bluetooth driver (administrator).
    Winusb {
        #[arg(value_enum)]
        action: UsbAction,
        #[arg(long)]
        adapter: String,
        /// Confirm the currently installed INF basename (required for OEM Bluetooth).
        #[arg(long)]
        expected_inf: Option<String>,
    },
    /// Inspect, plan, explicitly provision, or remove this bridge's virtual hub.
    Driver {
        #[command(subcommand)]
        action: DriverAction,
    },
    /// Render a native UI review image using explicit simulated display state.
    Preview {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "setup")]
        state: String,
        #[arg(long, default_value_t = 1120.0)]
        width: f32,
        #[arg(long, default_value_t = 780.0)]
        height: f32,
        #[arg(long, default_value_t = 1.0)]
        scale: f32,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Both,
    Left,
    Pause,
}
impl From<Mode> for OperatingMode {
    fn from(value: Mode) -> Self {
        match value {
            Mode::Both => Self::BothControllers,
            Mode::Left => Self::LeftControllerOnly,
            Mode::Pause => Self::Paused,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum UsbAction {
    Bind,
    Restore,
}

#[derive(Subcommand)]
enum DriverAction {
    Inspect,
    Plan,
    Setup {
        #[arg(long, hide = true, conflicts_with = "bundle")]
        installer: bool,
        #[arg(long)]
        bundle: Option<PathBuf>,
    },
    Remove {
        #[arg(long)]
        bundle: Option<PathBuf>,
    },
}

fn print_json(value: &impl serde::Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn native_adapters() -> Result<Vec<jc2_transport::AdapterInfo>, String> {
    let transport = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(jc2_transport::enumerate_adapters())
        .map_err(|e| e.to_string());
    #[cfg(windows)]
    return winusb::inventory::enumerate(transport);
    #[cfg(not(windows))]
    transport
}

fn run(cli: Cli, completion: &mut Option<storage::SetupReceipt>) -> Result<(), String> {
    let config_path = cli.config.unwrap_or_else(storage::default_config);
    let state_dir = cli.state_dir.unwrap_or_else(storage::state_directory);
    let command = cli.command.unwrap_or(Command::Gui);
    match command {
        #[cfg(windows)]
        Command::UninstallCleanup { .. } => unreachable!("handled before normal startup"),
        #[cfg(windows)]
        Command::CheckInstallProfile { local_app_data } => {
            if directories::BaseDirs::new()
                .is_some_and(|dirs| dirs.data_local_dir() == local_app_data)
            {
                Ok(())
            } else {
                Err("Run Setup from the account that will use Bridge.".into())
            }
        }
        Command::InitConfig { force } => {
            if config_path.exists() && !force {
                return Err(
                    "Configuration already exists; use --force only to replace it intentionally"
                        .into(),
                );
            }
            storage::ensure_private_directory(&state_dir).map_err(|e| e.to_string())?;
            storage::save_config(&config_path, &BridgeConfig::default())?;
            print_json(&serde_json::json!({"created":config_path}))
        }
        Command::Gui => {
            storage::ensure_private_directory(&state_dir).map_err(|e| e.to_string())?;
            if !config_path.exists() {
                storage::save_config(&config_path, &BridgeConfig::default())?;
            }
            #[cfg(feature = "gui")]
            {
                ui::launch(config_path, state_dir, None)
            }
            #[cfg(not(feature = "gui"))]
            {
                Err("This build does not contain the native GUI".into())
            }
        }
        Command::Preview {
            output,
            state,
            width,
            height,
            scale,
        } => {
            #[cfg(feature = "gui")]
            {
                ui::launch(
                    config_path,
                    state_dir,
                    Some(ui::CaptureOptions {
                        output,
                        state,
                        width,
                        height,
                        scale,
                    }),
                )
            }
            #[cfg(not(feature = "gui"))]
            {
                let _ = (output, state, width, height, scale);
                Err("This build does not contain the native GUI".into())
            }
        }
        Command::ProtocolTrial {
            motion,
            wake_only,
            hz400,
        } => protocol::run(&config_path, &state_dir, motion, wake_only, hz400),
        Command::Engine {
            mock,
            run_for_ms,
            trial,
            soak05,
            record_input,
        } => {
            let state = runtime::run_engine(runtime::EngineOptions {
                config_path,
                state_dir,
                mock,
                run_for_ms,
                trial: trial || soak05,
                soak05,
                record_input,
            })?;
            print_json(&state)?;
            if state.phase == "failed" || !state.neutralized {
                Err("Engine stopped with an error; inspect last-run.json".into())
            } else {
                Ok(())
            }
        }
        Command::Demo { duration_ms, json } => {
            let (snapshot, events) = runtime::demo(duration_ms)?;
            if json {
                print_json(&serde_json::json!({"snapshot":snapshot,"events":events}))
            } else {
                println!(
                    "Mock pipeline: {} controllers, {} output events, neutralized={}",
                    snapshot.controllers.len(),
                    events.len(),
                    snapshot.neutralized
                );
                Ok(())
            }
        }
        Command::Replay {
            input,
            json,
            analyze_p0,
            motion_output,
            steam_scale,
        } => {
            let config = if config_path.exists() {
                storage::load_config(&config_path)?
            } else {
                BridgeConfig::default()
            };
            let (snapshot, events) = runtime::replay(
                &input,
                config,
                analyze_p0,
                motion_output.as_deref(),
                steam_scale,
            )?;
            if json {
                print_json(&serde_json::json!({"snapshot":snapshot,"events":events}))
            } else {
                print_json(&snapshot)
            }
        }
        Command::Doctor { json } => {
            let config = if config_path.exists() {
                storage::load_config(&config_path)
            } else {
                Ok(BridgeConfig::default())
            };
            let adapters = native_adapters();
            let drivers = jc2_output::installer::inspect();
            let value = serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"hardware_verified":false,"configuration":config.as_ref().map(|c|serde_json::json!({"valid":true,"missing_setup":c.missing_setup()})).unwrap_or_else(|e|serde_json::json!({"valid":false,"error":e})),"adapters":adapters.as_ref().map(|a|serde_json::json!(a)).unwrap_or_else(|e|serde_json::json!({"error":e})),"drivers":drivers.as_ref().map(|d|serde_json::json!(d)).unwrap_or_else(|e|serde_json::json!({"error":e.to_string()}))});
            if !json {
                println!("Read-only prerequisite report. Hardware acceptance is separate.");
            }
            print_json(&value)
        }
        Command::Adapters => print_json(&native_adapters()?),
        Command::Scan {
            adapter,
            firmware_directory,
            duration_ms,
        } => {
            let (sender, mut receiver) = tokio::sync::mpsc::channel(256);
            let worker = jc2_transport::spawn_scan(
                AdapterId(adapter),
                jc2_transport::TransportOptions {
                    firmware_directory: firmware_directory
                        .or_else(storage::bundled_firmware_directory),
                    ..Default::default()
                },
                duration_ms,
                sender,
            )
            .map_err(|e| e.to_string())?;
            let start = Instant::now();
            let mut failure = None;
            loop {
                while let Ok(event) = receiver.try_recv() {
                    match event {
                        jc2_transport::TransportEvent::Advertisement {
                            peer, name, rssi, ..
                        } => print_json(&serde_json::json!({"peer":peer,"name":name,"rssi":rssi}))?,
                        jc2_transport::TransportEvent::Diagnostic { message, .. } => {
                            eprintln!("{message}")
                        }
                        jc2_transport::TransportEvent::State {
                            state: jc2_transport::AdapterState::Failed,
                            detail,
                            ..
                        } => {
                            failure = Some(detail.unwrap_or_else(|| "Adapter scan failed".into()));
                        }
                        _ => {}
                    }
                }
                if worker.is_finished() && receiver.is_empty() {
                    break;
                }
                if start.elapsed() > Duration::from_millis(duration_ms + 20_000) {
                    failure = Some("Adapter scan exceeded its deadline".into());
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            worker.join().map_err(|e| e.to_string())?;
            failure.map_or(Ok(()), Err)
        }
        Command::Status | Command::Stop => {
            let request = if matches!(command, Command::Status) {
                ipc::EngineCommand::Status
            } else {
                ipc::EngineCommand::Stop
            };
            let reply = ipc::request(&state_dir, request)?;
            print_json(&reply)?;
            if reply.ok {
                Ok(())
            } else {
                Err(reply
                    .message
                    .unwrap_or_else(|| "Engine rejected request".into()))
            }
        }
        Command::Mode { mode } => {
            let reply = ipc::request(
                &state_dir,
                ipc::EngineCommand::SetMode { mode: mode.into() },
            )?;
            print_json(&reply)?;
            if reply.ok {
                Ok(())
            } else {
                Err(reply
                    .message
                    .unwrap_or_else(|| "Engine rejected request".into()))
            }
        }
        Command::Winusb {
            action,
            adapter,
            expected_inf,
        } => {
            let _lock = storage::lock_idle_engine(&state_dir)?;
            let restore = matches!(action, UsbAction::Restore);
            let (notice, restart_required) =
                winusb::apply(&adapter, restore, expected_inf.as_deref())?;
            let receipt = storage::SetupReceipt::Adapter {
                adapter_id: adapter,
                restore,
                notice,
                restart_required,
            };
            print_json(&receipt)?;
            *completion = Some(receipt);
            Ok(())
        }
        Command::Driver { action } => {
            use jc2_output::installer::{self, InstallIntent, OwnershipLedger};
            let _operation_lock = if matches!(
                &action,
                DriverAction::Setup { .. } | DriverAction::Remove { .. }
            ) {
                Some(storage::lock_idle_engine(&state_dir)?)
            } else {
                None
            };
            let inventory = installer::inspect().map_err(|e| e.to_string())?;
            if matches!(action, DriverAction::Inspect) {
                return print_json(&inventory);
            }
            let ledger_path = state_dir.join("driver-ledger.json");
            let ownership = if ledger_path.exists() {
                Some(OwnershipLedger::load(&ledger_path).map_err(|e| e.to_string())?)
            } else {
                None
            };
            let intent = if matches!(action, DriverAction::Remove { .. }) {
                InstallIntent::Remove
            } else {
                InstallIntent::Provision
            };
            let plan = installer::plan(&inventory, ownership.as_ref(), intent)
                .map_err(|e| e.to_string())?;
            match action {
                DriverAction::Plan => print_json(&plan),
                DriverAction::Setup { bundle, .. } | DriverAction::Remove { bundle } => {
                    storage::ensure_private_directory(&state_dir).map_err(|e| e.to_string())?;
                    let bundle = bundle.unwrap_or(storage::bundled_driver_directory()?);
                    let mut config = if config_path.try_exists().map_err(|e| e.to_string())? {
                        storage::load_config(&config_path)?
                    } else {
                        BridgeConfig::default()
                    };
                    let report = installer::apply(&plan, &bundle, &ledger_path)
                        .map_err(|e| e.to_string())?;
                    config.output.managed_controller_instance = report
                        .ownership
                        .as_ref()
                        .map(|l| l.controller_instance_id.clone());
                    config.output.driver_bundle_directory = Some(bundle);
                    storage::save_config(&config_path, &config)?;
                    storage::write_json(&state_dir.join("last-setup.json"), &report)?;
                    print_json(&report)?;
                    *completion = Some(storage::SetupReceipt::Driver(report));
                    Ok(())
                }
                DriverAction::Inspect => unreachable!(),
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some() {
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::Console::{
                ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
            },
        };
        // Preserve redirected CI/helper handles. A CLI invocation from an
        // existing terminal may attach; ordinary GUI launch creates no console.
        let output = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if output.is_null() || output == INVALID_HANDLE_VALUE {
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }
    }
    let cli = Cli::parse();
    #[cfg(windows)]
    if let Some(Command::UninstallCleanup { purge_data }) = &cli.command {
        if cli.state_dir.is_some() || cli.config.is_some() || cli.setup_request.is_some() {
            return std::process::ExitCode::FAILURE;
        }
        return uninstall::run(*purge_data);
    }
    #[cfg(windows)]
    uninstall::signal_running();
    let receipt = if let Some(request) = &cli.setup_request {
        if request.len() != 32
            || !request.bytes().all(|b| b.is_ascii_hexdigit())
            || !matches!(
                &cli.command,
                Some(
                    Command::Driver {
                        action: DriverAction::Setup { .. }
                    } | Command::Winusb { .. }
                )
            )
        {
            eprintln!("Invalid setup receipt request");
            return std::process::ExitCode::FAILURE;
        }
        let state = cli
            .state_dir
            .clone()
            .unwrap_or_else(storage::state_directory);
        Some(state.join(format!("setup-{request}.json")))
    } else {
        None
    };
    let installing = matches!(
        cli.command,
        Some(Command::Driver {
            action: DriverAction::Setup {
                installer: true,
                ..
            }
        })
    );
    if installing
        && (cli.config.is_some() || cli.state_dir.is_some() || cli.setup_request.is_some())
    {
        return std::process::ExitCode::FAILURE;
    }
    let mut completion = None;
    let mut result = run(cli, &mut completion);
    if installing && result.is_ok() {
        return match completion {
            Some(storage::SetupReceipt::Driver(report)) if report.ownership.is_some() => {
                std::process::ExitCode::from(if report.restart_required { 13 } else { 0 })
            }
            _ => std::process::ExitCode::FAILURE,
        };
    }
    if let Some(path) = receipt {
        let receipt = match &result {
            Ok(()) => completion
                .unwrap_or_else(|| storage::SetupReceipt::Error("Missing setup result".into())),
            Err(error) => storage::SetupReceipt::Error(error.clone()),
        };
        let saved =
            storage::ensure_private_directory(path.parent().expect("receipt has state parent"))
                .map_err(|e| e.to_string())
                .and_then(|_| storage::write_json(&path, &receipt));
        if let Err(error) = saved {
            result = Err(format!("Could not save setup completion: {error}"));
        }
    }
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
