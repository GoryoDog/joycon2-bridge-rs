use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::time::Duration;

use bt_hci::controller::ExternalController;
use jc2_core::{AdapterId, RawReport, ReportFormat, Side};
use tokio::sync::{mpsc, watch};
use trouble_host::prelude::*;

use crate::packet_pool::PacketPool521;
use crate::profile::{ControllerCommand, GattProfile, response_payload};
use crate::{
    AdapterBinding, AdapterInfo, AdapterState, BluetoothAddress, BluetoothAddressKind,
    TransportError, TransportEvent, TransportOptions, cancelled, emit, hci, host_micros,
};

mod protocol;
mod rumble;
mod study;
mod wake;

const UB500_VID: u16 = 0x2357;
const UB500_PID: u16 = 0x0604;
type UsbController = ExternalController<bt_hci_usb::Transport, 8>;
type Client<'a> = GattClient<'a, UsbController, PacketPool521, 16>;

fn ble(error: impl std::fmt::Debug) -> TransportError {
    TransportError::Bluetooth(format!("{error:?}"))
}

fn usb_identity(info: &nusb::DeviceInfo) -> String {
    #[cfg(target_os = "windows")]
    {
        format!(
            "usb:{:04x}:{:04x}:{}",
            info.vendor_id(),
            info.product_id(),
            info.instance_id().to_string_lossy().to_ascii_lowercase()
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!(
            "usb:{:04x}:{:04x}:{}:{:?}",
            info.vendor_id(),
            info.product_id(),
            info.bus_id(),
            info.port_chain()
        )
    }
}

fn adapter_info(info: &nusb::DeviceInfo) -> AdapterInfo {
    #[cfg(target_os = "windows")]
    let driver = info.driver().map(str::to_owned);
    #[cfg(not(target_os = "windows"))]
    let driver = None;
    AdapterInfo {
        id: AdapterId(usb_identity(info)),
        vendor_id: info.vendor_id(),
        product_id: info.product_id(),
        manufacturer: info.manufacturer_string().map(str::to_owned),
        product: info.product_string().map(str::to_owned),
        serial_number: info.serial_number().map(str::to_owned),
        location: format!("{}:{:?}", info.bus_id(), info.port_chain()),
        driver,
        windows: None,
    }
}

pub async fn enumerate_adapters() -> Result<Vec<AdapterInfo>, TransportError> {
    let devices = nusb::list_devices()
        .await
        .map_err(|error| TransportError::Usb(error.to_string()))?;
    let mut adapters: Vec<_> = devices
        .filter(|device| device.vendor_id() == UB500_VID && device.product_id() == UB500_PID)
        .map(|device| adapter_info(&device))
        .collect();
    adapters.sort_by(|left, right| left.id.0.cmp(&right.id.0));
    Ok(adapters)
}

async fn open_adapter(device_id: &str) -> Result<bt_hci_usb::Transport, TransportError> {
    let devices = nusb::list_devices()
        .await
        .map_err(|error| TransportError::Usb(error.to_string()))?;
    let mut matching = devices.filter(|device| {
        device.vendor_id() == UB500_VID
            && device.product_id() == UB500_PID
            && usb_identity(device) == device_id
    });
    let info = matching.next().ok_or(TransportError::AdapterNotFound)?;
    if matching.next().is_some() {
        return Err(TransportError::AmbiguousAdapter);
    }
    #[cfg(target_os = "windows")]
    if !info
        .driver()
        .is_some_and(|driver| driver.eq_ignore_ascii_case("winusb"))
    {
        return Err(TransportError::Configuration("Select this dedicated UB500 under Connection setup and use Set up WinUSB before scanning.".into()));
    }
    let device = info
        .open()
        .await
        .map_err(|error| TransportError::Usb(error.to_string()))?;
    bt_hci_usb::Transport::new(device)
        .await
        .map_err(|error| TransportError::Usb(error.to_string()))
}

async fn state(
    events: &mpsc::Sender<TransportEvent>,
    binding: &AdapterBinding,
    value: AdapterState,
    detail: Option<String>,
) -> Result<(), TransportError> {
    emit(
        events,
        TransportEvent::State {
            adapter_id: binding.adapter_id.clone(),
            controller_id: Some(binding.controller_id.clone()),
            state: value,
            detail,
            mock: false,
        },
    )
    .await
}

/// Explicit, single-use host registration. The GUI holds the idle engine lock.
/// The adapter lease is independent of the ordinary streaming worker.
pub async fn register_wake_host(
    binding: &AdapterBinding,
    options: &TransportOptions,
) -> Result<(), TransportError> {
    options.validate()?;
    if !cfg!(windows) {
        return Err(TransportError::Configuration(
            "Verified wake registration requires Windows CNG".into(),
        ));
    }
    if options.trial.is_some() || options.magnetic_request.is_some() || binding.device_id.is_empty()
    {
        return Err(TransportError::Configuration(
            "Host registration requires an idle dedicated adapter".into(),
        ));
    }
    let _lease = crate::AdapterLease::acquire(&AdapterId(binding.device_id.clone()))?;
    let (events, _rx) = mpsc::channel(64);
    let (_keep, mut shutdown) = watch::channel(false);
    run_session(binding, options, &events, &mut shutdown, Purpose::Register).await
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Start,
    Recover,
    Register,
}
impl Purpose {
    fn discovery(self) -> Duration {
        match self {
            Self::Start => Duration::ZERO,
            Self::Recover => Duration::from_millis(150),
            Self::Register => Duration::from_secs(30),
        }
    }
}
fn valid_wake_reply(step: u8, reply: &[u8], peer: [u8; 6]) -> bool {
    reply.first() == Some(&1)
        && match step {
            1 => reply.get(3..9) == Some(peer.as_slice()),
            4 | 2 => reply.len() >= 17,
            3 => true,
            _ => false,
        }
}
fn wake_commands(host: [u8; 6], keys: [[u8; 16]; 2]) -> [ControllerCommand; 4] {
    // HCI Read_BD_ADDR and the Joy-Con vendor command both use LE octets.
    let mut address = vec![0, 2];
    address.extend(host);
    address.extend(host);
    let key = |sub, k: [u8; 16]| {
        let mut p = [0; 17];
        p[1..].copy_from_slice(&k);
        ControllerCommand::new(0x15, sub, &p)
    };
    [
        ControllerCommand::new(0x15, 1, &address),
        key(4, keys[0]),
        key(2, keys[1]),
        ControllerCommand::new(0x15, 3, &[0]),
    ]
}

pub(crate) async fn run_adapter(
    binding: AdapterBinding,
    options: TransportOptions,
    events: mpsc::Sender<TransportEvent>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut failed = false;
    let mut purpose = Purpose::Start;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let result = run_session(&binding, &options, &events, &mut shutdown, purpose).await;
        if let Some(motor) = &options.motor {
            motor.reset();
        }
        if *shutdown.borrow() {
            break;
        }
        match result {
            Ok(()) => break,
            Err(error) => {
                // Disconnection is a control event: the engine must retire this
                // source's held state before a new connection can emit reports.
                if state(
                    &events,
                    &binding,
                    AdapterState::Disconnected,
                    Some(error.to_string()),
                )
                .await
                .is_err()
                {
                    break;
                }
                if !options.reconnect || !error.retryable() {
                    failed = true;
                    let _ = state(
                        &events,
                        &binding,
                        AdapterState::Failed,
                        Some(error.to_string()),
                    )
                    .await;
                    break;
                }
                let delay = recovery_delay(&options, purpose);
                purpose = Purpose::Recover;
                if state(&events, &binding, AdapterState::Reconnecting, None)
                    .await
                    .is_err()
                {
                    break;
                }
                tokio::select! {
                    biased;
                    _ = cancelled(&mut shutdown) => break,
                    _ = tokio::time::sleep(delay) => {}
                }
            }
        }
    }
    if let Some(probe) = &options.trial
        && probe.active.load(SeqCst)
    {
        let result = async {
            let t = open_adapter(&binding.device_id).await?;
            let stopped = if probe.advertising.load(SeqCst) {
                hci::stop_search(&t).await
            } else {
                Ok(())
            };
            hci::restore(&t, probe.hz400).await.and(stopped)
        }
        .await;
        if result.is_ok() {
            probe.active.store(false, SeqCst);
            probe.restored.fetch_add(1, SeqCst);
        }
    }
    if !failed {
        let _ = state(&events, &binding, AdapterState::Stopped, None).await;
    }
}

// Only shorten the first pre-ATT recovery. Do not turn a recurring
// connection failure into a rapid reset loop or change the SYNC policy.
fn recovery_delay(options: &TransportOptions, purpose: Purpose) -> Duration {
    let early = purpose == Purpose::Start
        && options
            .trial
            .as_ref()
            .and_then(|p| p.soak.as_ref())
            .is_some_and(|log| {
                let rows = log.lock().unwrap();
                rows.iter().any(|r| r["wake_stage"] == "connected")
                    && !rows.iter().any(|r| r["wake_stage"] == "att_ready")
            });
    Duration::from_millis(options.reconnect_delay_ms.min(if early { 50 } else { 250 }))
}
fn needs_initial_update(hz400: bool, interval: u64, latency: u16) -> bool {
    !hz400 || interval != 2500 || latency != 0
}

fn requested_params(options: &TransportOptions) -> RequestedConnParams {
    RequestedConnParams {
        min_connection_interval: embassy_time::Duration::from_micros(
            options.connection_interval_us,
        ),
        max_connection_interval: embassy_time::Duration::from_micros(
            options.connection_interval_us,
        ),
        max_latency: 0,
        min_event_length: embassy_time::Duration::from_micros(0),
        max_event_length: embassy_time::Duration::from_micros(0),
        supervision_timeout: embassy_time::Duration::from_secs(8),
    }
}

fn peer_address(peer: &BluetoothAddress) -> Result<Address, TransportError> {
    Ok(Address::new(
        match peer.kind {
            BluetoothAddressKind::Public => AddrKind::PUBLIC,
            BluetoothAddressKind::Random => AddrKind::RANDOM,
        },
        BdAddr::new(peer.hci_octets()?),
    ))
}

async fn link_parameters(
    events: &mpsc::Sender<TransportEvent>,
    binding: &AdapterBinding,
    connection: &Connection<'_, PacketPool521>,
    log: Option<&protocol::Log>,
) -> Result<(), TransportError> {
    let params = connection.params();
    if let Some(log) = log {
        protocol::record(
            log,
            serde_json::json!({"link_interval_us":params.conn_interval.as_micros(),"at_us":host_micros()}),
        );
    }
    emit(
        events,
        TransportEvent::LinkParameters {
            adapter_id: binding.adapter_id.clone(),
            controller_id: binding.controller_id.clone(),
            interval_us: params.conn_interval.as_micros(),
            peripheral_latency: params.peripheral_latency,
            supervision_timeout_ms: params.supervision_timeout.as_millis(),
            att_mtu: connection.att_mtu(),
        },
    )
    .await
}

// Only the engine owns recovery. Scan on the same fresh HCI host that
// will initiate the connection. Never route advertisements through the UI.
struct RecoveryScan<'a> {
    diagnostic: Option<(&'a protocol::Log, [u8; 6])>,
    registration: bool,
    expected: Address,
    side: Side,
    sync_phase: std::sync::atomic::AtomicBool,
    search_phase: std::sync::atomic::AtomicBool,
    seen: tokio::sync::Notify,
}

impl EventHandler for RecoveryScan<'_> {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        use bt_hci::param::LeAdvEventKind::{AdvDirectInd, AdvInd};
        for report in reports.flatten() {
            let exact = report.addr == self.expected.addr && report.addr_kind == self.expected.kind;
            let fields = joycon_advertisement(report.data);
            let connectable = matches!(report.event_kind, AdvInd | AdvDirectInd);
            if let Some((log, local)) = self.diagnostic {
                let sync = self.sync_phase.load(SeqCst);
                let search = self.search_phase.load(SeqCst);
                if !exact || !connectable {
                    // Redacted evidence only. Never promote nearby candidates to connection targets.
                    if fields.is_some_and(|(side, _)| side == self.side) {
                        protocol::stage(
                            log,
                            if search {
                                "search_candidate"
                            } else if sync {
                                "sync_candidate"
                            } else {
                                "button_candidate"
                            },
                            serde_json::json!({
                        "same_address":report.addr==self.expected.addr,"same_kind":report.addr_kind==self.expected.kind,
                        "connectable":connectable,"target":wake_target(report.data,local)}),
                        );
                    }
                    continue;
                }
                if fields.is_some_and(|(side, _)| side != self.side) {
                    continue;
                }
                let target = wake_target(report.data, local);
                protocol::stage(
                    log,
                    if search {
                        "search_advertisement"
                    } else if sync {
                        "sync_advertisement"
                    } else {
                        "advertisement"
                    },
                    serde_json::json!({"target":target,"directed":report.event_kind==AdvDirectInd,"rssi_dbm":report.rssi}),
                );
                if target == "other_host" {
                    continue;
                }
                self.seen.notify_one();
                break;
            }
            if connectable
                && exact
                && if self.registration {
                    report.event_kind == AdvInd && fields == Some((self.side, true))
                } else {
                    fields.is_none_or(|(side, _)| side == self.side)
                }
            {
                self.seen.notify_one();
                break;
            }
        }
    }
}

async fn run_session(
    binding: &AdapterBinding,
    options: &TransportOptions,
    events: &mpsc::Sender<TransportEvent>,
    shutdown: &mut watch::Receiver<bool>,
    purpose: Purpose,
) -> Result<(), TransportError> {
    state(events, binding, AdapterState::Opening, None).await?;
    let bootstrap = async {
        let transport = open_adapter(&binding.device_id).await?;
        state(events, binding, AdapterState::Initializing, None).await?;
        let detail = hci::initialize_realtek(&transport, options).await?;
        emit(
            events,
            TransportEvent::Diagnostic {
                adapter_id: binding.adapter_id.clone(),
                message: detail,
            },
        )
        .await?;
        Ok::<_, TransportError>(transport)
    };
    let transport = if options.trial.is_some() {
        bootstrap.await?
    } else {
        tokio::select! {
            biased;
            _ = cancelled(shutdown) => return Ok(()),
            result = bootstrap => result?,
        }
    };
    if *shutdown.borrow() {
        return Ok(());
    }
    let soak = options.trial.as_ref().filter(|p| p.soak.is_some());
    let log = options.trial.as_ref().and_then(|p| {
        p.protocol
            .as_ref()
            .or_else(|| p.soak.as_ref().filter(|_| purpose == Purpose::Start))
    });
    // Never pass the diagnostic address to initialize_and_stream's registration path.
    let diagnostic = if let Some(log) = log {
        Some((log, hci::public_address(&transport).await?))
    } else {
        None
    };
    let host = if purpose == Purpose::Register {
        Some(hci::public_address(&transport).await?)
    } else {
        None
    };
    let controller = ExternalController::<_, 8>::new(transport);
    let mut resources: HostResources<PacketPool521, 1, 3> = HostResources::new();
    // Use the dongle's actual public Bluetooth address. No synthesized shared
    // address is assigned to the two independent controllers.
    let stack = trouble_host::new(controller, &mut resources).build();
    let mut runner = stack.runner();
    let mut central = stack.central();
    let peers = [peer_address(&binding.peer)?];
    let connect = ConnectConfig {
        connect_params: requested_params(options),
        scan_config: ScanConfig {
            interval: embassy_time::Duration::from_millis(30),
            window: embassy_time::Duration::from_millis(30),
            filter_accept_list: &peers,
            ..Default::default()
        },
    };
    let recovery = RecoveryScan {
        diagnostic,
        registration: host.is_some(),
        expected: peers[0],
        side: binding.side,
        sync_phase: Default::default(),
        search_phase: Default::default(),
        seen: tokio::sync::Notify::new(),
    };
    let operation = async {
        if purpose != Purpose::Start || log.is_some() {
            let mut scanner = Scanner::new(&mut central);
            let config = ScanConfig {
                filter_accept_list: if log.is_some() { &[] } else { &peers },
                active: false,
                interval: embassy_time::Duration::from_millis(100),
                window: embassy_time::Duration::from_millis(100),
                ..Default::default()
            };
            let scan = tokio::time::timeout(Duration::from_secs(10), scanner.scan(&config))
                .await
                .map_err(|_| TransportError::Timeout("starting recovery scan"))?
                .map_err(ble)?;
            state(events, binding, AdapterState::Scanning, None).await?;
            // Directed wake adverts can be too brief for a passive scan followed
            // by a second scan. Switch quickly to targeted LE Create Connection.
            let duration = if let Some(log) = log {
                protocol::stage(log, "scan_started", serde_json::json!({"window_ms":8000}));
                Duration::from_secs(8)
            } else {
                purpose.discovery()
            };
            let mut detected = tokio::time::timeout(duration, recovery.seen.notified())
                .await
                .is_ok();
            if !detected && let (Some(log), Some(probe)) = (log, soak) {
                recovery.search_phase.store(true, SeqCst);
                protocol::stage(log, "search_started", serde_json::json!({}));
                probe.advertising.store(true, SeqCst);
                let enabled = matches!(
                    tokio::time::timeout(
                        Duration::from_secs(2),
                        wake::search(&stack, binding.peer.hci_octets()?)
                    )
                    .await,
                    Ok(Ok(()))
                );
                if enabled {
                    detected =
                        tokio::time::timeout(Duration::from_secs(3), recovery.seen.notified())
                            .await
                            .is_ok();
                }
                let stopped = matches!(
                    tokio::time::timeout(
                        Duration::from_secs(2),
                        stack.command(bt_hci::cmd::le::LeSetAdvEnable::new(false))
                    )
                    .await,
                    Ok(Ok(()))
                );
                protocol::stage(
                    log,
                    "search_finished",
                    serde_json::json!({"enabled":enabled,"disabled":stopped,"detected":detected}),
                );
                if !stopped {
                    return Err(TransportError::Configuration(
                        "Cannot confirm search stop. Reinsert this UB500.".into(),
                    ));
                }
                probe.advertising.store(false, SeqCst);
                recovery.search_phase.store(false, SeqCst);
            }
            if !detected && let Some(log) = log {
                recovery.sync_phase.store(true, SeqCst);
                protocol::stage(log, "sync_prompt", serde_json::json!({"window_ms":10000}));
                detected = tokio::time::timeout(Duration::from_secs(10), recovery.seen.notified())
                    .await
                    .is_ok();
            }
            tokio::time::timeout(Duration::from_secs(2), scan.stop())
                .await
                .map_err(|_| TransportError::Timeout("stopping recovery scan"))?;
            if let Some(log) = log {
                protocol::stage(
                    log,
                    "scan_finished",
                    serde_json::json!({"notified":detected}),
                );
            }
            if !detected && host.is_some() {
                return Err(TransportError::Timeout(
                    "hold SYNC on the selected Joy-Con 2 and retry registration",
                ));
            }
        }
        state(events, binding, AdapterState::Connecting, None).await?;
        if let Some(log) = log {
            protocol::stage(
                log,
                "connect_requested",
                serde_json::json!({"timeout_ms":options.connect_timeout_ms}),
            );
        }
        let connection = tokio::time::timeout(
            Duration::from_millis(options.connect_timeout_ms),
            central.connect(&connect),
        )
        .await
        .map_err(|_| TransportError::Timeout("connecting to controller"))?
        .map_err(ble)?;
        if let Some(log) = log {
            protocol::stage(log, "connected", serde_json::json!({}));
        }
        link_parameters(events, binding, &connection, log).await?;
        let connection_events = async {
            loop {
                match connection.next().await {
                    ConnectionEvent::Disconnected { reason } => {
                        return Err(TransportError::Bluetooth(format!(
                            "controller disconnected: {reason:?}"
                        )));
                    }
                    ConnectionEvent::ConnectionParamsUpdated { .. } => {
                        link_parameters(events, binding, &connection, log).await?
                    }
                    ConnectionEvent::RequestConnectionParams(request) => {
                        let params = requested_params(options);
                        if request.params().min_connection_interval
                            <= params.min_connection_interval
                            && request.params().max_connection_interval
                                >= params.max_connection_interval
                        {
                            request.accept(Some(&params), &stack).await.map_err(ble)?;
                        } else {
                            request.reject(&stack).await.map_err(ble)?;
                        }
                    }
                    _ => {}
                }
            }
        };
        let acquisition = async {
            // v28 may already have shortened the link before MTU exchange.
            // Do not start a redundant link update during synchronization.
            let params = connection.params();
            let update = needs_initial_update(
                options.trial.as_ref().is_some_and(|p| p.hz400),
                params.conn_interval.as_micros(),
                params.peripheral_latency,
            );
            if let Some(log) = log {
                protocol::record(
                    log,
                    serde_json::json!({"initial_interval_update":update,"at_us":host_micros()}),
                );
            }
            if update {
                connection
                    .update_connection_params(&stack, &requested_params(options))
                    .await
                    .map_err(ble)?;
            }
            let client = tokio::time::timeout(
                Duration::from_millis(options.command_timeout_ms),
                Client::new(&stack, &connection),
            )
            .await
            .map_err(|_| TransportError::Timeout("ATT MTU exchange"))?
            .map_err(ble)?;
            if connection.att_mtu() < 66 {
                return Err(TransportError::Bluetooth(format!(
                    "negotiated ATT MTU {} cannot carry a 63-byte input notification",
                    connection.att_mtu()
                )));
            }
            link_parameters(events, binding, &connection, log).await?;
            state(events, binding, AdapterState::Discovering, None).await?;
            if let Some(log) = log {
                protocol::stage(
                    log,
                    "att_ready",
                    serde_json::json!({"mtu":connection.att_mtu()}),
                );
            }
            let first_input = tokio::sync::Notify::new();
            let signal = async {
                let Some(probe) = &options.trial else {
                    return std::future::pending::<()>().await;
                };
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let sample = connection.rssi(&stack).await.ok().filter(|v| *v != 127);
                    *probe.rssi.lock().unwrap() = sample;
                }
            };
            let retry_interval = async {
                first_input.notified().await;
                tokio::time::sleep(Duration::from_secs(1)).await;
                let target = if options.trial.as_ref().is_some_and(|p| p.hz400) {
                    2500
                } else {
                    5000
                };
                if connection.params().conn_interval.as_micros() != target {
                    // The v26 trace requests six units again during streaming.
                    // Keep servicing incoming notifications throughout the update.
                    if let Err(e) = connection
                        .update_connection_params(&stack, &requested_params(options))
                        .await
                    {
                        let _ = events.try_send(TransportEvent::Diagnostic {
                            adapter_id: binding.adapter_id.clone(),
                            message: format!("Trial connection update rejected: {e:?}"),
                        });
                    }
                }
                std::future::pending::<()>().await
            };
            tokio::select! {
                _=signal, if options.trial.is_some()=>unreachable!(),
                _=retry_interval, if options.trial.is_some()=>unreachable!(),
                result = client.task() => Err(ble(result.err().map_or_else(|| "GATT task ended".into(), |error| format!("{error:?}")))),
                result = initialize_and_stream(&client, binding, options, events,&first_input,host,diagnostic) => result,
            }
        };
        tokio::select! {
            result = connection_events => result,
            result = acquisition => result,
        }
    };
    let outcome = tokio::select! {
        biased;
        _ = cancelled(shutdown) => Ok(()),
        result = runner.run_with_handler(&recovery) => Err(ble(result.err().map_or_else(|| "HCI runner ended".into(), |error| format!("{error:?}")))),
        result = operation => result,
    };
    // Dropping the connection schedules HCI disconnect. Keep the same runner
    // alive briefly so it can drain that command before the USB handles close.
    let _ = tokio::time::timeout(Duration::from_millis(200), runner.run()).await;
    outcome
}

fn gatt_uuid(value: &str) -> Result<Uuid, TransportError> {
    uuid::Uuid::parse_str(value)
        .map(|value| Uuid::from(value.as_u128()))
        .map_err(|_| TransportError::Configuration("invalid GATT UUID".into()))
}

async fn find_characteristic(
    client: &Client<'_>,
    services: &[ServiceHandle],
    uuid: &str,
) -> Result<Characteristic<[u8]>, TransportError> {
    let uuid = gatt_uuid(uuid)?;
    for service in services {
        match client.characteristic_by_uuid::<[u8]>(service, &uuid).await {
            Ok(characteristic) => return Ok(characteristic),
            Err(BleHostError::BleHost(trouble_host::Error::NotFound)) => {}
            Err(error) => return Err(ble(error)),
        }
    }
    Err(TransportError::Bluetooth(
        "required GATT characteristic not found for this profile".into(),
    ))
}

async fn enable_notifications(
    client: &Client<'_>,
    characteristic: &Characteristic<[u8]>,
) -> Result<(), TransportError> {
    let handle = characteristic.cccd_handle.ok_or_else(|| {
        TransportError::Bluetooth("required notification characteristic has no CCCD".into())
    })?;
    client.write_handle(handle, &[1, 0]).await.map_err(ble)
}

async fn transact<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    command_characteristic: &Characteristic<[u8]>,
    responses: &[(u16, usize)],
    profile: &GattProfile,
    command: &ControllerCommand,
    timeout_ms: u64,
) -> Result<Vec<u8>, TransportError> {
    // Discard completed-transaction duplicates before sending the next command.
    // Input is either disabled during startup or explicitly retired during
    // a report-mode transition. Always acknowledge discarded indications.
    for _ in 0..32 {
        let Ok(n) = tokio::time::timeout(Duration::ZERO, listener.next()).await else {
            break;
        };
        if n.is_indication() {
            client.confirm_indication().await.map_err(ble)?;
        }
    }
    tokio::time::timeout(Duration::from_millis(timeout_ms), async {
        let wire = profile.frame_command(command);
        if command_characteristic
            .props
            .any(&[CharacteristicProp::WriteWithoutResponse])
        {
            client
                .write_characteristic_without_response(command_characteristic, &wire)
                .await
                .map_err(ble)?;
        } else {
            client
                .write_characteristic(command_characteristic, &wire)
                .await
                .map_err(ble)?;
        }
        loop {
            let notification = listener.next().await;
            if notification.is_indication() {
                client.confirm_indication().await.map_err(ble)?;
            }
            if let Some((_, prefix)) = responses
                .iter()
                .find(|(handle, _)| *handle == notification.handle())
                && let Some(response) =
                    response_payload(notification.as_ref(), *prefix, command.id, command.bytes[3])
            {
                return response.map(<[u8]>::to_vec);
            }
        }
    })
    .await
    .map_err(|_| {
        TransportError::Bluetooth(format!(
            "timed out waiting for Joy-Con command 0x{:02x}/0x{:02x}",
            command.id, command.bytes[3]
        ))
    })?
}

// The side-specific report is the power-on default. Only a negative
// response to its explicit startup selection can fall back to observing it.
// A missing ACK, a different command and calibration transitions stay strict.
fn startup_response(response: Result<Vec<u8>, TransportError>) -> Result<bool, TransportError> {
    match response {
        Ok(_) => Ok(false),
        Err(TransportError::CommandRejected {
            command: 0x03,
            subcommand: 0x0a,
            status: 0x02,
        }) => Ok(true),
        Err(error) => Err(error),
    }
}

fn is_packed_input(handle: u16, input_handle: u16, len: usize, collecting: bool) -> bool {
    !collecting && handle == input_handle && len == 63
}

// Do not tear down a live link on the first notification gap. Release of
// held input is independently enforced by the engine's shorter stale timer.
// Only shorten a gap after the first 05 notification. Initial discovery,
// manual calibration and the packed path keep their original budgets.
fn stream_budget(common_only: bool, configured_ms: u64) -> [Duration; 3] {
    if common_only {
        [configured_ms.min(1000), 300, 900]
    } else {
        [configured_ms, 1000, 6000]
    }
    .map(Duration::from_millis)
}
#[derive(Default)]
struct InputWatch {
    rearmed: bool,
}
impl InputWatch {
    fn may_rearm(&mut self, streaming: bool, calibrating: bool) -> bool {
        if !streaming || calibrating || self.rearmed {
            return false;
        }
        self.rearmed = true;
        true
    }

    fn received(&mut self) -> bool {
        std::mem::take(&mut self.rearmed)
    }
}

async fn initialize_and_stream(
    client: &Client<'_>,
    binding: &AdapterBinding,
    options: &TransportOptions,
    events: &mpsc::Sender<TransportEvent>,
    first_input: &tokio::sync::Notify,
    host: Option<[u8; 6]>,
    diagnostic: Option<(&protocol::Log, [u8; 6])>,
) -> Result<(), TransportError> {
    let mut selected = options
        .profiles
        .resolve(&binding.profile_id, binding.side)?
        .clone();
    if options.magnetic_request.is_some() {
        selected.feature_flags |= 0x80;
    }
    let profile = &selected;
    let services = client.services().await.map_err(ble)?;
    let expected_service = gatt_uuid(&profile.service_uuid)?;
    if !services
        .iter()
        .any(|service| service.uuid() == expected_service)
    {
        return Err(TransportError::Bluetooth(
            "selected controller does not expose the expected Joy-Con service".into(),
        ));
    }
    let input = find_characteristic(client, &services, &profile.input_uuid).await?;
    let control = find_characteristic(client, &services, &profile.control_uuid).await?;
    let command = find_characteristic(client, &services, &profile.command_uuid).await?;
    let mut responses = Vec::new();
    // A single listener exists before any CCCD is enabled, so a fast ACK cannot
    // race subscriber creation. The listener dispatches both established ACKs.
    let mut listener = client.listen_all().map_err(ble)?;
    for response in &profile.responses {
        let characteristic = find_characteristic(client, &services, &response.uuid).await?;
        enable_notifications(client, &characteristic).await?;
        responses.push((characteristic.handle, response.prefix_bytes));
    }
    client
        .write_characteristic(&control, &[1, 0])
        .await
        .map_err(ble)?;
    if let Some(address) = host {
        for step in wake::prelude() {
            let reply = transact(
                client,
                &mut listener,
                &command,
                &responses,
                profile,
                &step,
                options.command_timeout_ms,
            )
            .await
            .map_err(|e| {
                ble(format!(
                    "Registration preparation 0x{:02x} failed before pairing: {e}",
                    step.id
                ))
            })?;
            if step.id == 2
                && (reply.len() < 72 || reply.get(..8) != Some(&[64, 0, 0, 0, 0, 48, 1, 0]))
            {
                return Err(ble(
                    "Device information response was incomplete before pairing",
                ));
            }
        }
        let mut keys = [[0; 16]; 2];
        for key in &mut keys {
            getrandom::fill(key).map_err(|_| {
                TransportError::Worker("Could not create registration material".into())
            })?;
        }
        // No retries or persistent secrets. Only a matching response advances
        // the four-step exchange. Never start the normal report stream here.
        let mut component = [0u8; 16];
        let mut verified = None;
        for step in wake_commands(address, keys) {
            if step.bytes[3] == 3 && verified.is_none() {
                return Err(ble(
                    "Wake challenge did not verify. Registration stopped before commit.",
                ));
            }
            let reply = transact(
                client,
                &mut listener,
                &command,
                &responses,
                profile,
                &step,
                options.command_timeout_ms,
            )
            .await?;
            if !valid_wake_reply(step.bytes[3], &reply, binding.peer.hci_octets()?) {
                return Err(TransportError::Bluetooth(
                    "Invalid registration reply for the selected controller".into(),
                ));
            }
            match step.bytes[3] {
                4 => component.copy_from_slice(&reply[1..17]),
                2 => verified = wake::confirmed_key(keys[0], component, keys[1], &reply),
                _ => {}
            }
        }
        // 15/03 commits the host and key. Switch 2 can additionally provision
        // its second radio with 03/07 + 03/09. A single UB500 has no second radio.
        for step in wake::finish_setup(profile.feature_flags) {
            transact(client,&mut listener,&command,&responses,profile,&step,options.command_timeout_ms).await
            .map_err(|e|ble(format!("Already committed. Post-pair setup failed: {e}. Test wake before registering again.")))?;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let saved = wake::inspect(
            client,
            &mut listener,
            &command,
            &responses,
            profile,
            address,
        )
        .await;
        if saved["status"] != "matched" {
            return Err(ble(
                "Commands acknowledged. Stored address unconfirmed. Run Test button wake before retrying.",
            ));
        }
        let rate: Descriptor<[u8]> = client
            .descriptor_by_uuid(&input, &gatt_uuid(&profile.report_rate_descriptor_uuid)?)
            .await
            .map_err(|_| {
                ble("Host stored. Rate descriptor unavailable. Test button wake before retrying.")
            })?;
        client
            .write_descriptor(&rate, &profile.report_rate_value.to_le_bytes())
            .await
            .map_err(|_| {
                ble("Host stored. Rate setup failed. Test button wake before retrying.")
            })?;
        let log = protocol::Log::default();
        protocol::wake_only(client, &mut listener, &input, &log)
            .await
            .map_err(|_| {
                ble("Host stored. First input unconfirmed. Test button wake before retrying.")
            })?;
        // Leave control and notification characteristics ready until disconnect.
        return Ok(());
    }
    if let Some((log, address)) = diagnostic {
        let saved = wake::inspect(
            client,
            &mut listener,
            &command,
            &responses,
            profile,
            address,
        )
        .await;
        protocol::stage(log, "storage", saved);
    }
    let mut vibration = None;
    if let Some(motor) = &options.motor {
        motor.reset();
        let setup = async {
            let ch = find_characteristic(client, &services, rumble::uuid(binding.side)).await?;
            if !ch.props.any(&[CharacteristicProp::WriteWithoutResponse]) {
                return Err(ble("Missing vibration output property"));
            }
            transact(
                client,
                &mut listener,
                &command,
                &responses,
                profile,
                &wake::vibration_setup(),
                800,
            )
            .await?;
            Ok::<_, TransportError>(ch)
        };
        if let Ok(Ok(ch)) = tokio::time::timeout(Duration::from_millis(1500), setup).await {
            vibration = Some(ch);
        } else {
            motor.write_result(false);
            let _ = events.try_send(TransportEvent::Diagnostic {
                adapter_id: binding.adapter_id.clone(),
                message: format!("{:?}: vibration setup unavailable", binding.side),
            });
        }
    }
    let mut waiting_for_default = false;
    for startup in profile.startup_commands() {
        let response = transact(
            client,
            &mut listener,
            &command,
            &responses,
            profile,
            &startup,
            options.command_timeout_ms,
        )
        .await;
        if startup_response(response)? {
            waiting_for_default = true;
            let message = format!(
                "{:?}: 0x03/0x0a returned 0x02 for report 0x{:02x}. Waiting for the default 63-byte input.",
                binding.side, profile.input_mode
            );
            emit(
                events,
                TransportEvent::Diagnostic {
                    adapter_id: binding.adapter_id.clone(),
                    message,
                },
            )
            .await?;
        }
    }
    if profile.request_motion_configuration {
        match transact(
            client,
            &mut listener,
            &command,
            &responses,
            profile,
            &ControllerCommand::new(0x11, 0x03, &[]),
            options.command_timeout_ms,
        )
        .await
        {
            Ok(bytes) => {
                emit(
                    events,
                    TransportEvent::MotionConfiguration {
                        adapter_id: binding.adapter_id.clone(),
                        controller_id: binding.controller_id.clone(),
                        bytes,
                    },
                )
                .await?
            }
            Err(error) => emit(
                events,
                TransportEvent::Diagnostic {
                    adapter_id: binding.adapter_id.clone(),
                    message: format!(
                        "motion configuration unavailable; using assumed motion settings: {error}"
                    ),
                },
            )
            .await?,
        }
    }
    if let Some(probe) = options.trial.as_ref()
        && let Some(log) = &probe.protocol
    {
        protocol::stage(log, "input_ready", serde_json::json!({}));
        if probe.wake_only {
            return protocol::wake_only(client, &mut listener, &input, log).await;
        }
    }
    if let Some(probe) = options.trial.as_ref()
        && let (Some(study), Some(log)) = (&probe.study, &probe.protocol)
    {
        let uuid = profile
            .common_input_uuid
            .as_ref()
            .ok_or_else(|| ble("missing common UUID"))?;
        let common = find_characteristic(client, &services, uuid).await?;
        return study::run(
            client,
            &mut listener,
            [&input, &common],
            first_input,
            study,
            log,
            waiting_for_default,
        )
        .await;
    }
    let common_only = options.trial.as_ref().is_some_and(|p| p.soak.is_some());
    if common_only {
        let handle = input.cccd_handle.ok_or_else(|| ble("missing side CCCD"))?;
        client.write_handle(handle, &[0, 0]).await.map_err(ble)?;
    } else {
        let rate: Descriptor<[u8]> = client
            .descriptor_by_uuid(&input, &gatt_uuid(&profile.report_rate_descriptor_uuid)?)
            .await
            .map_err(ble)?;
        if let Some(log) = options.trial.as_ref().and_then(|p| p.protocol.as_ref()) {
            let uuid = profile
                .common_input_uuid
                .as_ref()
                .ok_or_else(|| ble("missing common UUID"))?;
            let common = find_characteristic(client, &services, uuid).await?;
            return protocol::run(
                client,
                &mut listener,
                &input,
                &common,
                &command,
                &responses,
                profile,
                &rate,
                first_input,
                log,
                waiting_for_default,
                options.trial.as_ref().is_some_and(|p| p.hz400),
            )
            .await;
        }
        client
            .write_descriptor(&rate, &profile.report_rate_value.to_le_bytes())
            .await
            .map_err(ble)?;
    }
    let common = async {
        if let (Some(_), Some(uuid)) = (&options.magnetic_request, &profile.common_input_uuid) {
            let ch = find_characteristic(client, &services, uuid).await?;
            if let Err(e) = enable_notifications(client, &ch).await {
                if let Some(probe) = &options.trial {
                    *probe.read_failure.lock().unwrap() = Some("Common subscription failed".into());
                    probe.read_errors.fetch_add(1, Relaxed);
                } else {
                    return Err(e);
                }
            }
            Ok::<_, TransportError>(Some(ch))
        } else {
            Ok(None)
        }
    };
    let (common, output) = if common_only {
        let uuid = profile
            .common_input_uuid
            .as_ref()
            .ok_or_else(|| ble("missing common UUID"))?;
        let ch = tokio::time::timeout(Duration::from_secs(3), async {
            let ch = find_characteristic(client, &services, uuid).await?;
            enable_notifications(client, &ch).await?;
            Ok::<_, TransportError>(ch)
        })
        .await
        .map_err(|_| TransportError::Timeout("05 subscription"))??;
        (Some(ch), None)
    } else if let Some(probe) = &options.trial {
        let common = match tokio::time::timeout(Duration::from_secs(2), common).await {
            Ok(Ok(ch)) => ch,
            _ => {
                *probe.read_failure.lock().unwrap() =
                    Some("Common discovery failed or timed out".into());
                probe.read_errors.fetch_add(1, Relaxed);
                None
            }
        };
        let uuid = match binding.side {
            Side::Left => "289326cb-a471-485d-a8f4-240c14f18241",
            Side::Right => "fa19b0fb-cd1f-46a7-84a1-bbb09e00c149",
        };
        let output = tokio::time::timeout(
            Duration::from_secs(2),
            find_characteristic(client, &services, uuid),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|ch| ch.props.any(&[CharacteristicProp::WriteWithoutResponse]));
        if output.is_none() {
            probe.write_errors.fetch_add(1, Relaxed);
        }
        (common, output)
    } else {
        (common.await?, None)
    };
    let common_handle = common.as_ref().map(|c| c.handle);
    let input = if common_only {
        common.as_ref().unwrap()
    } else {
        &input
    };
    // Pin the optional GATT tasks across notification arrivals. Never consume
    // listener entries here or reset the side watchdog from a read response.
    let auxiliary = async {
        let Some(probe) = &options.trial else {
            return std::future::pending::<()>().await;
        };
        let keep = async {
            let Some(ch) = output else { return };
            let mut clock = tokio::time::interval(Duration::from_millis(20));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut tid = 0u8;
            loop {
                clock.tick().await;
                if !probe.keep.load(Relaxed) {
                    continue;
                }
                let packet = crate::trial::idle(tid);
                if !matches!(
                    tokio::time::timeout(
                        Duration::from_millis(100),
                        client.write_characteristic_without_response(&ch, &packet)
                    )
                    .await,
                    Ok(Ok(()))
                ) {
                    probe.write_errors.fetch_add(1, Relaxed);
                    break;
                }
                probe.sent.fetch_add(1, Relaxed);
                tid = tid.wrapping_add(1);
            }
        };
        let read = async {
            let Some(ch) = common.as_ref() else { return };
            let mut bytes = [0u8; 128];
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if !probe.fallback.load(Relaxed) {
                    continue;
                }
                match tokio::time::timeout(
                    Duration::from_millis(400),
                    client.read_characteristic(ch, &mut bytes),
                )
                .await
                {
                    Ok(Ok(n)) if n > 0 => {
                        *probe.latest.lock().unwrap() = Some((host_micros(), bytes[..n].to_vec()));
                        probe.reads.fetch_add(1, Relaxed);
                    }
                    failure => {
                        *probe.read_failure.lock().unwrap() = Some(match failure {
                            Err(_) => "ATT read timeout".into(),
                            Ok(Err(e)) => format!("ATT read: {e:?}"),
                            Ok(Ok(_)) => "Empty ATT read".into(),
                        });
                        probe.read_errors.fetch_add(1, Relaxed);
                        break;
                    }
                }
            }
        };
        tokio::join!(keep, read);
        std::future::pending::<()>().await
    };
    tokio::pin!(auxiliary);
    let feedback = async {
        if let (Some(ch), Some(motor)) = (&vibration, &options.motor) {
            rumble::run(client, ch, motor).await;
            let _ = events.try_send(TransportEvent::Diagnostic {
                adapter_id: binding.adapter_id.clone(),
                message: format!("{:?}: vibration write failed", binding.side),
            });
        }
        std::future::pending::<()>().await
    };
    tokio::pin!(feedback);
    let mut collecting = false;
    if !common_only {
        enable_notifications(client, input).await?;
    }
    // One best-effort write per connection, polled alongside the reader only
    // after the first complete side report. Never drain input to wait for an LED ACK.
    let light = async {
        let bytes = profile.player_one_light();
        client
            .write_characteristic_without_response(&command, &bytes)
            .await
    };
    tokio::pin!(light);
    let mut light_pending = command
        .props
        .any(&[CharacteristicProp::WriteWithoutResponse]);
    let mut watch = InputWatch::default();
    let [gap, ack, grace] = stream_budget(common_only, options.input_timeout_ms);
    let mut reported_bad_length = false;
    let mut streaming = false;
    let mut deadline =
        tokio::time::Instant::now() + Duration::from_millis(options.input_timeout_ms);
    loop {
        let requested = options
            .magnetic_request
            .as_ref()
            .is_some_and(|r| r.load(std::sync::atomic::Ordering::Acquire));
        if requested != collecting {
            let select = profile.select_for_calibration(requested);
            transact(
                client,
                &mut listener,
                &command,
                &responses,
                profile,
                &select,
                options.command_timeout_ms,
            )
            .await?;
            collecting = requested;
            deadline =
                tokio::time::Instant::now() + Duration::from_millis(options.input_timeout_ms);
        }
        let notification = tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline) => {
                if watch.may_rearm(streaming, collecting) {
                    let _ = events.try_send(TransportEvent::Diagnostic {
                        adapter_id: binding.adapter_id.clone(),
                        message: format!("{:?}: no control input for {} ms, restarting notifications on this link", binding.side, gap.as_millis()),
                    });
                    if let Some(p)=&options.trial{p.rearm_attempts.fetch_add(1,Relaxed);}
                    // Reassert the active CCCD once. A missing ACK alone never
                    // retires the connection. Accept a recovered input during grace.
                    let rearm=tokio::time::timeout(ack,enable_notifications(client,input)).await;
                    if !matches!(rearm,Ok(Ok(()))) {
                        if let Some(p)=&options.trial{p.rearm_errors.fetch_add(1,Relaxed);}
                        let _=events.try_send(TransportEvent::Diagnostic{adapter_id:binding.adapter_id.clone(),message:format!("{:?}: notification refresh not acknowledged, waiting for input or link loss",binding.side)});
                    }
                    deadline = tokio::time::Instant::now() + grace;
                    continue;
                }
                return Err(TransportError::Timeout(if common_only {"05-only input"}else if collecting {
                    "common input during manual magnetic calibration"
                } else if watch.rearmed {
                    "packed controller input after restarting notifications"
                } else if waiting_for_default && !streaming {
                    "no side input after 0x03/0x0a returned 0x02"
                } else if !streaming {
                    "first 63-byte Joy-Con 2 input"
                } else {
                    "packed controller input"
                }));
            }
            _ = &mut feedback, if streaming && vibration.is_some() => unreachable!(),
            _ = &mut auxiliary, if streaming && options.trial.is_some() => unreachable!(),
            result = &mut light, if streaming && light_pending => {
                light_pending = false;
                if result.is_err() {
                    let _ = events.try_send(TransportEvent::Diagnostic {
                        adapter_id: binding.adapter_id.clone(),
                        message: format!("{:?}: could not write player light", binding.side),
                    });
                }
                continue;
            }
            value = listener.next() => value,
        };
        let received_micros = host_micros();
        if notification.is_indication() {
            client.confirm_indication().await.map_err(ble)?;
        }
        if (common_only || options.magnetic_request.is_some())
            && Some(notification.handle()) == common_handle
        {
            if let Some(probe) = &options.trial {
                probe.notifications.fetch_add(1, Relaxed);
            }
            if common_only {
                let bytes = notification.as_ref();
                if !matches!(bytes.len(), 60 | 63) {
                    continue;
                }
                let probe = options.trial.as_ref().unwrap();
                probe.received.fetch_add(1, Relaxed);
                watch.received();
                if !streaming {
                    if let Some((log, _)) = diagnostic {
                        protocol::input(log, 1, bytes.len());
                    }
                    state(events, binding, AdapterState::Streaming, None).await?;
                    streaming = true;
                    first_input.notify_one();
                }
                deadline = tokio::time::Instant::now() + gap;
                events
                    .try_send(TransportEvent::Common {
                        controller_id: binding.controller_id.clone(),
                        adapter_id: binding.adapter_id.clone(),
                        received_micros,
                        bytes: bytes.to_vec(),
                    })
                    .map_err(|_| ble("05 control queue full"))?;
                continue;
            }
            if collecting {
                deadline =
                    tokio::time::Instant::now() + Duration::from_millis(options.input_timeout_ms);
            }
            // Common notifications never advance the packed report watchdog.
            // Loss of an optional diagnostic is preferable to starving controls.
            if collecting || events.capacity() > 64 {
                let _ = events.try_send(TransportEvent::Common {
                    controller_id: binding.controller_id.clone(),
                    adapter_id: binding.adapter_id.clone(),
                    received_micros,
                    bytes: notification.as_ref().to_vec(),
                });
            }
            continue;
        }
        if common_only {
            continue;
        }
        let len = notification.as_ref().len();
        if !is_packed_input(notification.handle(), input.handle, len, collecting) {
            if !collecting && notification.handle() == input.handle && !reported_bad_length {
                reported_bad_length = true;
                let _ = events.try_send(TransportEvent::Diagnostic {
                    adapter_id: binding.adapter_id.clone(),
                    message: format!(
                        "{:?}: expected 63 bytes on the side input, received {len}",
                        binding.side
                    ),
                });
            }
            continue;
        }
        if let Some(p) = &options.trial {
            p.received.fetch_add(1, Relaxed);
        }
        if watch.received() {
            let _ = events.try_send(TransportEvent::Diagnostic {
                adapter_id: binding.adapter_id.clone(),
                message: format!("{:?}: input resumed without disconnecting", binding.side),
            });
        }
        if !streaming {
            state(events, binding, AdapterState::Streaming, None).await?;
            streaming = true;
            first_input.notify_one();
        }
        deadline = tokio::time::Instant::now() + Duration::from_millis(options.input_timeout_ms);
        // Do not stall the GATT reader behind a GUI or output consumer. A full
        // queue terminates this connection, explicitly retiring its held state.
        events
            .try_send(TransportEvent::Report(RawReport {
                adapter_id: binding.adapter_id.clone(),
                controller_id: binding.controller_id.clone(),
                side: binding.side,
                format: ReportFormat::RawGatt,
                received_micros,
                bytes: notification.as_ref().to_vec(),
            }))
            .map_err(|_| TransportError::ConsumerUnavailable)?;
    }
}

fn advertisement_name(data: &[u8]) -> Option<String> {
    let mut offset = 0;
    let mut short_name = None;
    while offset < data.len() {
        let length = usize::from(data[offset]);
        if length == 0 {
            break;
        }
        let field = data.get(offset + 1..offset.checked_add(length + 1)?)?;
        if field[0] == 0x09 {
            return std::str::from_utf8(&field[1..]).ok().map(str::to_owned);
        }
        if field[0] == 0x08 {
            short_name = std::str::from_utf8(&field[1..]).ok().map(str::to_owned);
        }
        offset += length + 1;
    }
    short_name
}

/// Parse Nintendo manufacturer data from a complete legacy AD payload.
/// Returns side and whether this is open discovery (not another host's
/// reconnection or console wake). No name, address prefix or RSSI inference.
/// See ndeadly/switch2_controller_research, bluetooth_interface.md.
pub fn joycon_advertisement(data: &[u8]) -> Option<(Side, bool)> {
    advertisement_fields(data).map(|(side, slot)| (side, slot == [0; 7]))
}
fn wake_target(data: &[u8], local: [u8; 6]) -> &'static str {
    let Some((_, slot)) = advertisement_fields(data) else {
        return "unknown";
    };
    if slot == [0; 7] {
        "open_pairing"
    } else if slot[1..] == [0; 6] || slot[1..] == [255; 6] {
        "unknown"
    } else if slot[1..] == local {
        "this_adapter"
    } else {
        "other_host"
    }
}
fn advertisement_fields(mut data: &[u8]) -> Option<(Side, [u8; 7])> {
    let mut found = None;
    while let Some((&len, rest)) = data.split_first() {
        if len == 0 {
            return rest.iter().all(|&b| b == 0).then_some(found).flatten();
        }
        let (field, tail) = rest.split_at_checked(len as usize)?;
        data = tail;
        if field[0] != 0xff {
            continue;
        }
        let m = &field[1..];
        if found.is_some() || m.len() != 26 || m[..7] != [0x53, 0x05, 1, 0, 3, 0x7e, 0x05] {
            return None;
        }
        let side = match u16::from_le_bytes([m[7], m[8]]) {
            0x2067 => Side::Left,
            0x2066 => Side::Right,
            _ => return None,
        };
        found = Some((side, m[11..18].try_into().ok()?));
    }
    found
}

struct ScanEvents<'a> {
    connectable_only: bool,
    adapter_id: &'a AdapterId,
    events: &'a mpsc::Sender<TransportEvent>,
}

impl EventHandler for ScanEvents<'_> {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        for report in reports.flatten() {
            if self.connectable_only && report.event_kind != bt_hci::param::LeAdvEventKind::AdvInd {
                continue;
            }
            let kind = if report.addr_kind == AddrKind::PUBLIC {
                BluetoothAddressKind::Public
            } else if report.addr_kind == AddrKind::RANDOM {
                BluetoothAddressKind::Random
            } else {
                continue;
            };
            let address = report
                .addr
                .raw()
                .iter()
                .rev()
                .map(|octet| format!("{octet:02X}"))
                .collect::<Vec<_>>()
                .join(":");
            // Advertisement scans may coalesce observations; controller input
            // reports use a separate path with explicit overflow failure.
            let _ = self.events.try_send(TransportEvent::Advertisement {
                adapter_id: self.adapter_id.clone(),
                peer: BluetoothAddress { address, kind },
                name: advertisement_name(report.data),
                rssi: report.rssi,
                data: report.data.to_vec(),
            });
        }
    }
}

async fn wait_for_scan_end(duration_ms: Option<u64>, shutdown: &mut watch::Receiver<bool>) {
    if let Some(ms) = duration_ms {
        tokio::select! {
            _ = cancelled(shutdown) => {},
            _ = tokio::time::sleep(Duration::from_millis(ms)) => {},
        }
    } else {
        cancelled(shutdown).await;
    }
}

pub(crate) async fn run_scan(
    adapter_id: AdapterId,
    options: TransportOptions,
    duration_ms: Option<u64>,
    events: mpsc::Sender<TransportEvent>,
    mut shutdown: watch::Receiver<bool>,
) {
    let operation = async {
        let bootstrap = async {
            let transport = open_adapter(&adapter_id.0).await?;
            let message = hci::initialize_realtek(&transport, &options).await?;
            emit(
                &events,
                TransportEvent::Diagnostic {
                    adapter_id: adapter_id.clone(),
                    message,
                },
            )
            .await?;
            Ok::<_, TransportError>(transport)
        };
        let transport = tokio::select! {
            biased;
            _ = cancelled(&mut shutdown) => return Ok(()),
            result = tokio::time::timeout(Duration::from_secs(120), bootstrap) =>
                result.map_err(|_|TransportError::Timeout("adapter initialization"))??,
        };
        let controller = ExternalController::<_, 8>::new(transport);
        let mut resources: HostResources<PacketPool521, 1, 3> = HostResources::new();
        let stack = trouble_host::new(controller, &mut resources).build();
        let mut runner = stack.runner();
        let mut central = stack.central();
        let mut scanner = Scanner::new(&mut central);
        let handler = ScanEvents {
            connectable_only: duration_ms.is_none(),
            adapter_id: &adapter_id,
            events: &events,
        };
        let scan = async {
            let config = ScanConfig {
                active: true,
                interval: embassy_time::Duration::from_millis(100),
                window: embassy_time::Duration::from_millis(100),
                ..Default::default()
            };
            let session = tokio::select! {
                biased;
                _ = cancelled(&mut shutdown) => return Ok(()),
                result = tokio::time::timeout(Duration::from_secs(10), scanner.scan(&config)) =>
                    result.map_err(|_|TransportError::Timeout("enabling BLE scan"))?.map_err(ble)?,
            };
            emit(
                &events,
                TransportEvent::State {
                    adapter_id: adapter_id.clone(),
                    controller_id: None,
                    state: AdapterState::Scanning,
                    detail: None,
                    mock: false,
                },
            )
            .await?;
            wait_for_scan_end(duration_ms, &mut shutdown).await;
            tokio::time::timeout(Duration::from_secs(2), session.stop())
                .await
                .map_err(|_| TransportError::Timeout("stopping BLE scan"))?;
            Ok::<_, TransportError>(())
        };
        tokio::select! {
            result = runner.run_with_handler(&handler) => Err(ble(result.err().map_or_else(|| "HCI scan runner ended".into(), |error| format!("{error:?}")))),
            result = scan => result,
        }
    };
    let detail = operation.await.err().map(|error| error.to_string());
    let state = if detail.is_some() {
        AdapterState::Failed
    } else {
        AdapterState::Stopped
    };
    let _ = emit(
        &events,
        TransportEvent::State {
            adapter_id,
            controller_id: None,
            state,
            detail,
            mock: false,
        },
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v28_skips_only_matching_links_and_limits_fast_recovery() {
        assert!(!needs_initial_update(true, 2500, 0));
        assert!(needs_initial_update(true, 7500, 0));
        assert!(needs_initial_update(true, 2500, 1));
        assert!(needs_initial_update(false, 2500, 0));
        let options = TransportOptions {
            trial: Some(std::sync::Arc::new(crate::trial::Probe {
                hz400: true,
                soak: Some(Default::default()),
                ..Default::default()
            })),
            ..Default::default()
        };
        let log = options.trial.as_ref().unwrap().soak.as_ref().unwrap();
        protocol::stage(log, "connected", serde_json::json!({}));
        assert_eq!(recovery_delay(&options, Purpose::Start).as_millis(), 50);
        assert_eq!(recovery_delay(&options, Purpose::Recover).as_millis(), 250);
        protocol::stage(log, "att_ready", serde_json::json!({}));
        assert_eq!(recovery_delay(&options, Purpose::Start).as_millis(), 250);
    }
    #[test]
    fn common_recovery_bounds_only_established_05_gaps() {
        let [gap, ack, grace] = stream_budget(true, 3000);
        assert_eq!(gap + ack + grace, Duration::from_millis(2200));
        assert_eq!(
            stream_budget(false, 3000),
            [3, 1, 6].map(Duration::from_secs)
        );
        assert_eq!(stream_budget(true, 500)[0], Duration::from_millis(500));
        let mut w = InputWatch::default();
        assert!(!w.may_rearm(false, false));
        assert!(w.may_rearm(true, false));
        assert!(!w.may_rearm(true, false));
        assert!(w.received());
        assert!(w.may_rearm(true, false));
    }
    #[test]
    fn a_stalled_stream_rearms_once_per_gap_and_only_on_the_affected_side() {
        let mut left = InputWatch::default();
        let mut right = InputWatch::default();
        assert!(!left.may_rearm(false, false));
        assert!(!left.may_rearm(true, true));
        assert!(left.may_rearm(true, false));
        assert!(!right.received());
        assert!(!left.may_rearm(true, false));
        assert!(left.received());
        assert!(!left.received());
        assert!(left.may_rearm(true, false));
    }

    #[test]
    fn negative_selector_waits_for_real_input_without_masking_other_failures() {
        for prefix in [0, 15] {
            let parse = |id, sub, status| {
                let mut bytes = vec![0; prefix];
                bytes.extend([id, status, 1, sub, 0x10, 0x78, 0, 0]);
                response_payload(&bytes, prefix, id, sub)
                    .unwrap()
                    .map(<[u8]>::to_vec)
            };
            assert!(startup_response(parse(3, 10, 2)).unwrap());
            assert!(!startup_response(parse(3, 10, 1)).unwrap());
            for (id, sub, status) in [(3, 10, 3), (3, 9, 2), (12, 2, 2), (17, 1, 2)] {
                assert!(startup_response(parse(id, sub, status)).is_err());
            }
            assert!(startup_response(Err(TransportError::Timeout("ack"))).is_err());
        }
        // Neither ACKs, common notifications, nor truncated data prove a stream.
        assert!(!is_packed_input(0x24, 0x0e, 8, false));
        assert!(!is_packed_input(0x0a, 0x0e, 63, false));
        assert!(!is_packed_input(0x0e, 0x0e, 62, false));
        assert!(!is_packed_input(0x0e, 0x0e, 64, false));
        assert!(!is_packed_input(0x0e, 0x0e, 63, true));
        assert!(is_packed_input(0x0e, 0x0e, 63, false));
    }

    #[test]
    fn advertisement_name_parser_checks_field_boundaries() {
        assert_eq!(
            advertisement_name(&[4, 9, b'J', b'C', b'2']),
            Some("JC2".into())
        );
        assert!(advertisement_name(&[9, 9, b'J']).is_none());
        assert!(advertisement_name(&[0]).is_none());
        assert_eq!(
            advertisement_name(&[2, 8, b'J', 3, 9, b'J', b'C']),
            Some("JC".into())
        );
    }

    #[test]
    fn gatt_uuid_uses_att_little_endian_bytes() {
        let uuid = gatt_uuid("00112233-4455-6677-8899-aabbccddeeff").unwrap();
        assert_eq!(
            uuid.as_raw(),
            &[
                0xff, 0xee, 0xdd, 0xcc, 0xbb, 0xaa, 0x99, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22,
                0x11, 0
            ]
        );
    }
    #[test]
    fn unnamed_advertisements_distinguish_side_and_host_target() {
        let mut ad = [0u8; 31];
        ad[..16].copy_from_slice(&[
            2, 1, 6, 27, 255, 0x53, 5, 1, 0, 3, 0x7e, 5, 0x67, 0x20, 0, 1,
        ]);
        ad[23] = 15;
        assert_eq!(joycon_advertisement(&ad), Some((Side::Left, true)));
        for len in 0..31 {
            assert!(joycon_advertisement(&ad[..len]).is_none());
        }
        ad[12] = 0x66;
        assert_eq!(joycon_advertisement(&ad[3..]), Some((Side::Right, true)));
        ad[17] = 1;
        assert_eq!(joycon_advertisement(&ad), Some((Side::Right, false)));
        ad[17] = 0;
        ad[16] = 0x81;
        assert_eq!(joycon_advertisement(&ad), Some((Side::Right, false)));
        ad[12] = 0x69;
        assert!(joycon_advertisement(&ad).is_none());
        ad[12] = 0x66;
        ad[5] = 0;
        assert!(joycon_advertisement(&ad).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn continuous_scan_waits_past_cli_limit_and_stops_on_request() {
        let (tx, mut rx) = watch::channel(false);
        assert!(
            tokio::time::timeout(Duration::from_secs(180), wait_for_scan_end(None, &mut rx))
                .await
                .is_err()
        );
        tokio::time::timeout(
            Duration::from_secs(9),
            wait_for_scan_end(Some(8000), &mut rx),
        )
        .await
        .unwrap();
        tx.send(true).unwrap();
        tokio::time::timeout(Duration::from_millis(10), wait_for_scan_end(None, &mut rx))
            .await
            .unwrap();
    }
    #[tokio::test(start_paused = true)]
    async fn recovery_waits_for_the_recorded_connectable_address_and_kind() {
        use bt_hci::{FromHciBytes, param::LeAdvReports};
        let recovery = RecoveryScan {
            diagnostic: None,
            registration: false,
            expected: Address::random([1, 0, 0, 0, 0, 2]),
            side: Side::Right,
            sync_phase: Default::default(),
            search_phase: Default::default(),
            seen: tokio::sync::Notify::new(),
        };
        let report = |event, kind, last| {
            let raw = [1, event, kind, last, 0, 0, 0, 0, 2, 0, 200];
            let reports = LeAdvReports::from_hci_bytes_complete(&raw).unwrap();
            recovery.on_adv_reports(reports.iter());
        };
        report(0, 0, 1); // Same bytes, wrong address type.
        report(0, 1, 2); // Another right controller.
        report(3, 1, 1); // Non-connectable.
        assert!(
            tokio::time::timeout(Duration::from_secs(120), recovery.seen.notified())
                .await
                .is_err()
        );
        report(0, 1, 1);
        tokio::time::timeout(Duration::from_millis(10), recovery.seen.notified())
            .await
            .unwrap();
    }
    #[test]
    fn wake_registration_uses_the_selected_public_address_and_strict_replies() {
        let peer = [1, 2, 3, 4, 5, 6];
        let cmds = wake_commands([6, 5, 4, 3, 2, 1], [[42; 16], [43; 16]]);
        assert_eq!(cmds.each_ref().map(|c| c.bytes[3]), [1, 4, 2, 3]);
        assert_eq!(
            cmds[0].bytes,
            [
                21, 145, 1, 1, 0, 14, 0, 0, 0, 2, 6, 5, 4, 3, 2, 1, 6, 5, 4, 3, 2, 1
            ]
        );
        assert_eq!(cmds[1].bytes[9..], [42; 16]);
        assert_eq!(cmds[2].bytes[9..], [43; 16]);
        assert_eq!(cmds[3].bytes, [21, 145, 1, 3, 0, 1, 0, 0, 0]);
        for side in [Side::Left, Side::Right] {
            let p = GattProfile::for_side(side);
            let frame = p.frame_command(&cmds[0]);
            assert_eq!(frame.len(), if side == Side::Left { 22 } else { 39 });
            assert!(p.startup_commands().iter().all(|c| c.id != 21));
        }
        assert!(valid_wake_reply(1, &[1, 0, 1, 1, 2, 3, 4, 5, 6], peer));
        assert!(!valid_wake_reply(1, &[1, 0, 1, 1, 2, 3, 4, 5, 7], peer));
        assert!(!valid_wake_reply(4, &[1; 16], peer));
        assert!(!valid_wake_reply(2, &[], peer));
        assert!(!valid_wake_reply(3, &[0], peer));
        assert!(valid_wake_reply(3, &[1], peer));
    }
    #[tokio::test(start_paused = true)]
    async fn registration_requires_a_saved_open_sync_advertisement() {
        use bt_hci::{FromHciBytes, param::LeAdvReports};
        let scan = RecoveryScan {
            diagnostic: None,
            expected: Address::random([1, 0, 0, 0, 0, 2]),
            side: Side::Left,
            registration: true,
            sync_phase: Default::default(),
            search_phase: Default::default(),
            seen: tokio::sync::Notify::new(),
        };
        let report = |pid, target| {
            let mut bytes = vec![
                1, 0, 1, 1, 0, 0, 0, 0, 2, 31, 2, 1, 6, 27, 255, 83, 5, 1, 0, 3, 126, 5, pid, 32,
                0, 1, 0, target,
            ];
            bytes.resize(42, 0);
            scan.on_adv_reports(
                LeAdvReports::from_hci_bytes_complete(&bytes)
                    .unwrap()
                    .iter(),
            );
        };
        report(103, 1);
        report(102, 0);
        assert!(
            tokio::time::timeout(Purpose::Register.discovery(), scan.seen.notified())
                .await
                .is_err()
        );
        report(103, 0);
        tokio::time::timeout(Duration::from_millis(1), scan.seen.notified())
            .await
            .unwrap();
        assert!(Purpose::Recover.discovery() <= Duration::from_millis(200));
    }

    #[tokio::test(start_paused = true)]
    async fn wake_trace_matches_saved_peer_and_redacts_target() {
        use bt_hci::{FromHciBytes, param::LeAdvReports};
        let host = [17, 22, 33, 44, 55, 66];
        let log = protocol::Log::default();
        let scan = RecoveryScan {
            diagnostic: Some((&log, host)),
            expected: Address::random([1, 0, 0, 0, 0, 2]),
            side: Side::Left,
            registration: false,
            sync_phase: Default::default(),
            search_phase: Default::default(),
            seen: tokio::sync::Notify::new(),
        };
        let mut bytes = vec![
            1, 0, 1, 1, 0, 0, 0, 0, 2, 31, 2, 1, 6, 27, 255, 83, 5, 1, 0, 3, 126, 5, 103, 32, 0, 1,
            1,
        ];
        bytes.extend(host);
        bytes.resize(42, 0);
        let send = |b: &[u8]| {
            scan.on_adv_reports(LeAdvReports::from_hci_bytes_complete(b).unwrap().iter())
        };
        bytes[3] = 2;
        send(&bytes);
        let candidate = log.lock().unwrap().pop().unwrap();
        assert_eq!(candidate["wake_stage"], "button_candidate");
        assert_eq!(candidate["same_address"], false);
        assert!(
            tokio::time::timeout(Duration::from_millis(1), scan.seen.notified())
                .await
                .is_err()
        );
        bytes[3] = 1;
        send(&bytes);
        send(&bytes);
        let rows = log.lock().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["target"], "this_adapter");
        assert!(!rows[0].to_string().contains("17,22"));
        assert_eq!(
            wake_target(&bytes[10..41], [66, 55, 44, 33, 22, 17]),
            "other_host"
        );
        bytes[26..33].fill(0);
        assert_eq!(wake_target(&bytes[10..41], host), "open_pairing");
        assert_eq!(wake_target(&[], host), "unknown");
        drop(rows);
        scan.sync_phase.store(true, SeqCst);
        send(&bytes);
        let rows = log.lock().unwrap();
        assert_eq!(rows[1]["wake_stage"], "sync_advertisement");
        assert_eq!(rows[1]["target"], "open_pairing");
    }
}
