use std::time::Duration;

use bt_hci::controller::ExternalController;
use jc2_core::{AdapterId, RawReport, ReportFormat};
use tokio::sync::{mpsc, watch};
use trouble_host::prelude::*;

use crate::packet_pool::PacketPool521;
use crate::profile::{ControllerCommand, GattProfile, response_payload};
use crate::{
    AdapterBinding, AdapterInfo, AdapterState, BluetoothAddress, BluetoothAddressKind,
    TransportError, TransportEvent, TransportOptions, cancelled, emit, hci, host_micros,
};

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

pub(crate) async fn run_adapter(
    binding: AdapterBinding,
    options: TransportOptions,
    events: mpsc::Sender<TransportEvent>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut failed = false;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let result = run_session(&binding, &options, &events, &mut shutdown).await;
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
                if state(&events, &binding, AdapterState::Reconnecting, None)
                    .await
                    .is_err()
                {
                    break;
                }
                tokio::select! {
                    biased;
                    _ = cancelled(&mut shutdown) => break,
                    _ = tokio::time::sleep(Duration::from_millis(options.reconnect_delay_ms)) => {}
                }
            }
        }
    }
    if !failed {
        let _ = state(&events, &binding, AdapterState::Stopped, None).await;
    }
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
) -> Result<(), TransportError> {
    let params = connection.params();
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

async fn run_session(
    binding: &AdapterBinding,
    options: &TransportOptions,
    events: &mpsc::Sender<TransportEvent>,
    shutdown: &mut watch::Receiver<bool>,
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
    let transport = tokio::select! {
        biased;
        _ = cancelled(shutdown) => return Ok(()),
        result = bootstrap => result?,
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
            filter_accept_list: &peers,
            ..Default::default()
        },
    };
    let operation = async {
        state(events, binding, AdapterState::Connecting, None).await?;
        let connection = tokio::time::timeout(
            Duration::from_millis(options.connect_timeout_ms),
            central.connect(&connect),
        )
        .await
        .map_err(|_| TransportError::Timeout("connecting to controller"))?
        .map_err(ble)?;
        link_parameters(events, binding, &connection).await?;
        let connection_events = async {
            loop {
                match connection.next().await {
                    ConnectionEvent::Disconnected { reason } => {
                        return Err(TransportError::Bluetooth(format!(
                            "controller disconnected: {reason:?}"
                        )));
                    }
                    ConnectionEvent::ConnectionParamsUpdated { .. } => {
                        link_parameters(events, binding, &connection).await?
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
            // Request the normal supported interval, then exchange MTU BEFORE
            // discovery and controller startup, as required by the v12 baseline.
            connection
                .update_connection_params(&stack, &requested_params(options))
                .await
                .map_err(ble)?;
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
            link_parameters(events, binding, &connection).await?;
            state(events, binding, AdapterState::Discovering, None).await?;
            tokio::select! {
                result = client.task() => Err(ble(result.err().map_or_else(|| "GATT task ended".into(), |error| format!("{error:?}")))),
                result = initialize_and_stream(&client, binding, options, events) => result,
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
        result = runner.run() => Err(ble(result.err().map_or_else(|| "HCI runner ended".into(), |error| format!("{error:?}")))),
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
    .map_err(|_| TransportError::Timeout("Joy-Con command acknowledgement"))?
}

async fn initialize_and_stream(
    client: &Client<'_>,
    binding: &AdapterBinding,
    options: &TransportOptions,
    events: &mpsc::Sender<TransportEvent>,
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
    for startup in profile.startup_commands() {
        transact(
            client,
            &mut listener,
            &command,
            &responses,
            profile,
            &startup,
            options.command_timeout_ms,
        )
        .await?;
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
    let rate: Descriptor<[u8]> = client
        .descriptor_by_uuid(&input, &gatt_uuid(&profile.report_rate_descriptor_uuid)?)
        .await
        .map_err(ble)?;
    client
        .write_descriptor(&rate, &profile.report_rate_value.to_le_bytes())
        .await
        .map_err(ble)?;
    let common_handle = if let Some(uuid) = &profile.common_input_uuid {
        let common = find_characteristic(client, &services, uuid).await?;
        enable_notifications(client, &common).await?;
        Some(common.handle)
    } else {
        None
    };
    let mut collecting = false;
    enable_notifications(client, &input).await?;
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
        let notification = tokio::time::timeout_at(deadline, listener.next())
            .await
            .map_err(|_| TransportError::Timeout("packed controller input"))?;
        let received_micros = host_micros();
        if notification.is_indication() {
            client.confirm_indication().await.map_err(ble)?;
        }
        if options.magnetic_request.is_some() && Some(notification.handle()) == common_handle {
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
        if collecting || notification.handle() != input.handle {
            continue;
        }
        if !streaming {
            state(events, binding, AdapterState::Streaming, None).await?;
            streaming = true;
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

struct ScanEvents<'a> {
    adapter_id: &'a AdapterId,
    events: &'a mpsc::Sender<TransportEvent>,
}

impl EventHandler for ScanEvents<'_> {
    fn on_adv_reports(&self, reports: LeAdvReportsIter<'_>) {
        for report in reports.flatten() {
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

pub(crate) async fn run_scan(
    adapter_id: AdapterId,
    options: TransportOptions,
    duration_ms: u64,
    events: mpsc::Sender<TransportEvent>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut cancellation = shutdown.clone();
    let operation = async {
        let transport = open_adapter(&adapter_id.0).await?;
        let detail = hci::initialize_realtek(&transport, &options).await?;
        emit(
            &events,
            TransportEvent::Diagnostic {
                adapter_id: adapter_id.clone(),
                message: detail,
            },
        )
        .await?;
        let controller = ExternalController::<_, 8>::new(transport);
        let mut resources: HostResources<PacketPool521, 1, 3> = HostResources::new();
        let stack = trouble_host::new(controller, &mut resources).build();
        let mut runner = stack.runner();
        let mut central = stack.central();
        let mut scanner = Scanner::new(&mut central);
        let handler = ScanEvents {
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
            let session = scanner.scan(&config).await.map_err(ble)?;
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
            tokio::select! {
                _ = cancelled(&mut shutdown) => {},
                _ = tokio::time::sleep(Duration::from_millis(duration_ms)) => {},
            }
            session.stop().await;
            Ok::<_, TransportError>(())
        };
        tokio::select! {
            result = runner.run_with_handler(&handler) => Err(ble(result.err().map_or_else(|| "HCI scan runner ended".into(), |error| format!("{error:?}")))),
            result = scan => result,
        }
    };
    // A bounded bootstrap+scan deadline also covers a device that disappears
    // before the scanner has had an opportunity to observe shutdown.
    let result = tokio::select! {
        biased;
        _ = cancelled(&mut cancellation) => Ok(Ok(())),
        result = tokio::time::timeout(Duration::from_millis(duration_ms + 120_000), operation) => result,
    };
    let detail = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("adapter scan timed out".into()),
    };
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
}
