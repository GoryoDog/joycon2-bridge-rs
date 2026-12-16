//! Native USB HCI acquisition. Each adapter has one independent owner and runtime.
//!
//! Native acquisition is implemented but requires Windows/UB500 acceptance on real
//! hardware. `mock` is an explicitly separate source and never substitutes for a
//! native connection that failed.

mod firmware;
mod hci;
pub mod mock;
mod native;
mod packet_pool;
pub mod profile;
pub mod trial;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;

use jc2_core::{AdapterId, ControllerId, RawReport, Side};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

pub use native::{enumerate_adapters, joycon_advertisement, register_wake_host};
pub use profile::{GattProfile, ProfileRegistry};

/// A durable USB instance/port identity, never an enumeration ordinal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub id: AdapterId,
    pub vendor_id: u16,
    pub product_id: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub location: String,
    pub driver: Option<String>,
    /// Present only when the Windows setup inventory has inspected this devnode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<WindowsAdapterStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowsAdapterStatus {
    pub problem_code: Option<u32>,
    pub started: bool,
    pub transport_visible: bool,
    pub driver_inf: Option<String>,
    pub setup_blocked: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BluetoothAddressKind {
    Public,
    Random,
}

/// Printed Bluetooth address in conventional most-significant-octet-first order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BluetoothAddress {
    pub address: String,
    pub kind: BluetoothAddressKind,
}

impl BluetoothAddress {
    pub fn hci_octets(&self) -> Result<[u8; 6], TransportError> {
        let parts: Vec<_> = self.address.split(':').collect();
        if parts.len() != 6 || parts.iter().any(|p| p.len() != 2) {
            return Err(TransportError::Configuration(
                "Bluetooth address must contain six hexadecimal octets".into(),
            ));
        }
        let mut value = [0; 6];
        for (index, part) in parts.iter().rev().enumerate() {
            value[index] = u8::from_str_radix(part, 16).map_err(|_| {
                TransportError::Configuration(
                    "Bluetooth address contains a non-hexadecimal octet".into(),
                )
            })?;
        }
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterBinding {
    /// Stable application identity, retained when the physical USB port is remapped.
    pub adapter_id: AdapterId,
    /// Exact physical USB selector returned by `enumerate_adapters`.
    pub device_id: String,
    pub controller_id: ControllerId,
    pub side: Side,
    pub peer: BluetoothAddress,
    pub profile_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransportOptions {
    /// User-supplied, unmodified vendor firmware files. No automatic downloads.
    pub firmware_directory: Option<PathBuf>,
    pub connection_interval_us: u64,
    pub connect_timeout_ms: u64,
    pub command_timeout_ms: u64,
    pub reconnect_delay_ms: u64,
    pub reconnect: bool,
    /// Stop/reconnect a stalled input stream, including a controller that remains
    /// connected but no longer sends its packed input characteristic.
    pub input_timeout_ms: u64,
    pub profiles: ProfileRegistry,
    /// Explicit opt-in per physical radio. Temporarily switch to common input
    /// only during a dedicated calibration. Never persist this live handle.
    #[serde(skip)]
    pub magnetic_request: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    #[serde(skip)]
    pub trial: Option<std::sync::Arc<trial::Probe>>,
    #[serde(skip)]
    pub motor: Option<std::sync::Arc<jc2_core::feedback::Motor>>,
}

impl Default for TransportOptions {
    fn default() -> Self {
        Self {
            firmware_directory: None,
            connection_interval_us: 7_500,
            connect_timeout_ms: 15_000,
            command_timeout_ms: 3_000,
            reconnect_delay_ms: 1_000,
            reconnect: true,
            input_timeout_ms: 3_000,
            profiles: ProfileRegistry::default(),
            magnetic_request: None,
            trial: None,
            motor: None,
        }
    }
}

impl TransportOptions {
    pub fn validate(&self) -> Result<(), TransportError> {
        if !(7_500..=1_000_000).contains(&self.connection_interval_us)
            || !self.connection_interval_us.is_multiple_of(1_250)
        {
            return Err(TransportError::Configuration(
                "connection interval must be a 1.25 ms multiple between 7.5 ms and 1 s".into(),
            ));
        }
        if [
            self.connect_timeout_ms,
            self.command_timeout_ms,
            self.reconnect_delay_ms,
            self.input_timeout_ms,
        ]
        .iter()
        .any(|value| *value == 0 || *value > 120_000)
        {
            return Err(TransportError::Configuration(
                "timeouts must be between 1 ms and 120 s".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterState {
    Opening,
    Initializing,
    Scanning,
    Connecting,
    Discovering,
    Streaming,
    Disconnected,
    Reconnecting,
    Stopped,
    Failed,
}

#[derive(Debug, Clone)]
pub enum TransportEvent {
    State {
        adapter_id: AdapterId,
        controller_id: Option<ControllerId>,
        state: AdapterState,
        detail: Option<String>,
        mock: bool,
    },
    Report(RawReport),
    Common {
        adapter_id: AdapterId,
        controller_id: ControllerId,
        received_micros: u64,
        bytes: Vec<u8>,
    },
    LinkParameters {
        adapter_id: AdapterId,
        controller_id: ControllerId,
        interval_us: u64,
        peripheral_latency: u16,
        supervision_timeout_ms: u64,
        att_mtu: u16,
    },
    MotionConfiguration {
        adapter_id: AdapterId,
        controller_id: ControllerId,
        bytes: Vec<u8>,
    },
    Advertisement {
        adapter_id: AdapterId,
        peer: BluetoothAddress,
        name: Option<String>,
        rssi: i8,
        data: Vec<u8>,
    },
    Diagnostic {
        adapter_id: AdapterId,
        message: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("invalid transport configuration: {0}")]
    Configuration(String),
    #[error("adapter is already owned by an active worker")]
    AdapterBusy,
    #[error(
        "the recorded USB adapter is not present; select its current physical port again if it moved"
    )]
    AdapterNotFound,
    #[error("the recorded USB adapter identity is ambiguous")]
    AmbiguousAdapter,
    #[error("USB access failed: {0}")]
    Usb(String),
    #[error("HCI operation failed: {0}")]
    Hci(String),
    #[error("Realtek firmware initialization failed: {0}")]
    Firmware(String),
    #[error("Bluetooth operation failed: {0}")]
    Bluetooth(String),
    #[error(
        "controller rejected command 0x{command:02x}/0x{subcommand:02x} (response 0x{status:02x})"
    )]
    CommandRejected {
        command: u8,
        subcommand: u8,
        status: u8,
    },
    #[error("operation timed out: {0}")]
    Timeout(&'static str),
    #[error("input consumer stopped or remained blocked; acquisition was stopped")]
    ConsumerUnavailable,
    #[error("worker failed: {0}")]
    Worker(String),
}

impl TransportError {
    fn retryable(&self) -> bool {
        matches!(
            self,
            Self::AdapterNotFound
                | Self::Usb(_)
                | Self::Hci(_)
                | Self::Bluetooth(_)
                | Self::CommandRejected { .. }
                | Self::Timeout(_)
        )
    }
}

/// Dropping a worker requests a stop. `join` is explicit so GUI callers can join
/// on a background thread instead of blocking the UI.
pub struct AdapterWorker {
    shutdown: watch::Sender<bool>,
    thread: Option<JoinHandle<()>>,
}

impl AdapterWorker {
    pub fn request_stop(&self) {
        let _ = self.shutdown.send(true);
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn join(mut self) -> Result<(), TransportError> {
        self.request_stop();
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| TransportError::Worker("worker thread panicked".into()))?;
        }
        Ok(())
    }
}

impl Drop for AdapterWorker {
    fn drop(&mut self) {
        self.request_stop();
    }
}

/// Start real acquisition from exactly the recorded adapter and controller.
pub fn spawn_adapter(
    binding: AdapterBinding,
    options: TransportOptions,
    events: mpsc::Sender<TransportEvent>,
) -> Result<AdapterWorker, TransportError> {
    options.validate()?;
    if binding.device_id.is_empty()
        || binding.adapter_id.0.is_empty()
        || binding.controller_id.0.is_empty()
    {
        return Err(TransportError::Configuration(
            "adapter, controller and physical USB identities are required".into(),
        ));
    }
    binding.peer.hci_octets()?;
    options
        .profiles
        .resolve(&binding.profile_id, binding.side)?;
    spawn_worker(
        AdapterId(binding.device_id.clone()),
        move |shutdown| async move {
            native::run_adapter(binding, options, events, shutdown).await;
        },
    )
}

/// Perform a real, bounded BLE advertisement scan on an otherwise idle adapter.
/// Discovering an address does not imply pairing, authentication, or ownership.
pub fn spawn_scan(
    adapter_id: AdapterId,
    options: TransportOptions,
    duration_ms: u64,
    events: mpsc::Sender<TransportEvent>,
) -> Result<AdapterWorker, TransportError> {
    options.validate()?;
    if !(100..=60_000).contains(&duration_ms) {
        return Err(TransportError::Configuration(
            "scan duration must be between 100 ms and 60 s".into(),
        ));
    }
    spawn_worker(adapter_id.clone(), move |shutdown| async move {
        native::run_scan(adapter_id, options, Some(duration_ms), events, shutdown).await;
    })
}

/// Observe connectable advertisements until request_stop, with one USB open
/// and one firmware bootstrap. The CLI's duration-limited scan remains separate.
pub fn spawn_discovery(
    adapter_id: AdapterId,
    options: TransportOptions,
    events: mpsc::Sender<TransportEvent>,
) -> Result<AdapterWorker, TransportError> {
    options.validate()?;
    spawn_worker(adapter_id.clone(), move |shutdown| async move {
        native::run_scan(adapter_id, options, None, events, shutdown).await;
    })
}

fn spawn_worker<F, Fut>(adapter_id: AdapterId, run: F) -> Result<AdapterWorker, TransportError>
where
    F: FnOnce(watch::Receiver<bool>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    let lease = AdapterLease::acquire(&adapter_id)?;
    let (shutdown, receiver) = watch::channel(false);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| TransportError::Worker(error.to_string()))?;
    // Establish a common process clock before any of the adapter threads starts.
    let _ = host_micros();
    let thread = std::thread::Builder::new()
        .name("jc2-usb-hci".into())
        .spawn(move || {
            let _lease = lease;
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, run(receiver));
        })
        .map_err(|error| TransportError::Worker(error.to_string()))?;
    Ok(AdapterWorker {
        shutdown,
        thread: Some(thread),
    })
}

struct AdapterLease(String);
static OWNERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

impl AdapterLease {
    fn acquire(id: &AdapterId) -> Result<Self, TransportError> {
        let mut owners = OWNERS
            .get_or_init(Mutex::default)
            .lock()
            .map_err(|_| TransportError::Worker("adapter ownership lock poisoned".into()))?;
        if !owners.insert(id.0.clone()) {
            return Err(TransportError::AdapterBusy);
        }
        Ok(Self(id.0.clone()))
    }
}

impl Drop for AdapterLease {
    fn drop(&mut self) {
        if let Ok(mut owners) = OWNERS.get_or_init(Mutex::default).lock() {
            owners.remove(&self.0);
        }
    }
}

pub fn host_micros() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH
        .get_or_init(Instant::now)
        .elapsed()
        .as_micros()
        .min(u128::from(u64::MAX)) as u64
}

async fn cancelled(shutdown: &mut watch::Receiver<bool>) {
    while !*shutdown.borrow_and_update() {
        if shutdown.changed().await.is_err() {
            break;
        }
    }
}

async fn emit(
    events: &mpsc::Sender<TransportEvent>,
    event: TransportEvent,
) -> Result<(), TransportError> {
    tokio::time::timeout(std::time::Duration::from_millis(100), events.send(event))
        .await
        .map_err(|_| TransportError::ConsumerUnavailable)?
        .map_err(|_| TransportError::ConsumerUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed_address_has_explicit_hci_byte_order() {
        let value = BluetoothAddress {
            address: "C2:11:22:33:44:55".into(),
            kind: BluetoothAddressKind::Random,
        };
        assert_eq!(
            value.hci_octets().unwrap(),
            [0x55, 0x44, 0x33, 0x22, 0x11, 0xc2]
        );
        assert!(
            BluetoothAddress {
                address: "C2:11:22:33:44:GG".into(),
                ..value
            }
            .hci_octets()
            .is_err()
        );
    }

    #[test]
    fn lease_prevents_duplicate_owners_but_allows_independent_adapters() {
        let a = AdapterId("test-lease-a".into());
        let lease = AdapterLease::acquire(&a).unwrap();
        assert!(matches!(
            AdapterLease::acquire(&a),
            Err(TransportError::AdapterBusy)
        ));
        let _other = AdapterLease::acquire(&AdapterId("test-lease-b".into())).unwrap();
        drop(lease);
        assert!(AdapterLease::acquire(&a).is_ok());
    }

    #[test]
    fn unsupported_interval_is_rejected_before_usb_access() {
        let options = TransportOptions {
            connection_interval_us: 5_000,
            ..Default::default()
        };
        assert!(options.validate().is_err());
        assert!(TransportOptions::default().validate().is_ok());
    }
}
