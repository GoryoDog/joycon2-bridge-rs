//! Each setup scan holds one USB lease. Only the final completion, after
//! joining the HCI worker, can hand that adapter to the engine.
use std::{path::PathBuf, time::Duration};

use eframe::egui;
use jc2_core::{AdapterId, ControllerId, Side};
use jc2_transport::{
    AdapterState, BluetoothAddress, BluetoothAddressKind, TransportEvent, TransportOptions,
};
use tokio::sync::{mpsc, oneshot, watch};

use super::{Completion, DiscoveredPeer, NativeApp, storage};

#[derive(Default)]
struct Candidates {
    peers: Vec<DiscoveredPeer>,
    open: bool,
}

impl Candidates {
    fn observe(&mut self, peer: BluetoothAddress, side: Side, open: bool, rssi: i8) -> bool {
        if let Some(item) = self.peers.iter_mut().find(|p| p.peer == peer) {
            item.rssi = rssi;
            if self.peers.len() == 1 && open && !self.open {
                self.open = true;
                return true;
            }
            return false;
        }
        // A busy location must not grow an unbounded scan history.
        if self.peers.len() >= 32 {
            return false;
        }
        self.open = open;
        self.peers.push(DiscoveredPeer {
            peer,
            name: Some(
                match side {
                    Side::Left => "Joy-Con 2 (L)",
                    Side::Right => "Joy-Con 2 (R)",
                }
                .into(),
            ),
            rssi,
        });
        true
    }

    fn unique(&self, saved: Option<&BluetoothAddress>) -> Option<&DiscoveredPeer> {
        match (saved, self.peers.as_slice()) {
            (Some(address), list) => list.iter().find(|p| &p.peer == address),
            (None, [peer]) if self.open => Some(peer),
            _ => None,
        }
    }
}

#[derive(Default, Clone)]
struct Progress {
    ready: bool,
    peers: Vec<DiscoveredPeer>,
}

pub(super) struct Scan {
    device: String,
    cancel: Option<oneshot::Sender<()>>,
    updates: watch::Receiver<Progress>,
    choice: Option<BluetoothAddress>,
}

impl Scan {
    pub fn stopping(&self) -> bool {
        self.cancel.is_none()
    }
    pub fn ready(&self) -> bool {
        self.updates.borrow().ready
    }

    pub fn preview(device: String) -> Self {
        let (cancel, _) = oneshot::channel();
        let (_, updates) = watch::channel(Progress {
            ready: true,
            peers: vec![],
        });
        Self {
            device,
            cancel: Some(cancel),
            updates,
            choice: None,
        }
    }
}

struct Request {
    device: String,
    side: Side,
    saved: Option<BluetoothAddress>,
    firmware: Option<PathBuf>,
    cancel: oneshot::Receiver<()>,
    updates: watch::Sender<Progress>,
}

impl Request {
    fn run(mut self) -> Result<Option<BluetoothAddress>, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let (sender, mut receiver) = mpsc::channel(256);
        let worker = jc2_transport::spawn_discovery(
            AdapterId(self.device.clone()),
            TransportOptions {
                firmware_directory: self
                    .firmware
                    .take()
                    .or_else(storage::bundled_firmware_directory),
                ..Default::default()
            },
            sender,
        )
        .map_err(|e| e.to_string())?;
        let mut result = runtime.block_on(self.collect(&mut receiver));
        worker.request_stop();
        // Continue draining while the scanner disables LE scanning. A failed
        // shutdown must not race another open by the input engine.
        runtime.block_on(async {
            while let Some(event) = receiver.recv().await {
                if let TransportEvent::State {
                    state: AdapterState::Failed,
                    detail,
                    ..
                } = event
                {
                    result = Err(detail.unwrap_or_else(|| "Could not stop discovery.".into()));
                }
            }
        });
        worker.join().map_err(|e| e.to_string())?;
        result
    }

    async fn collect(
        &mut self,
        receiver: &mut mpsc::Receiver<TransportEvent>,
    ) -> Result<Option<BluetoothAddress>, String> {
        let mut seen = Candidates::default();
        let mut settling = None;
        loop {
            tokio::select! {
                biased;
                _ = &mut self.cancel => return Ok(None),
                _ = async { if let Some(deadline) = settling { tokio::time::sleep_until(deadline).await; } }, if settling.is_some() => {
                    return Ok(seen.unique(self.saved.as_ref()).map(|p| p.peer.clone()));
                }
                event = receiver.recv() => match event {
                    Some(TransportEvent::Advertisement {adapter_id,peer,rssi,data,..}) if adapter_id.0 == self.device => {
                        let Some((side,open)) = jc2_transport::joycon_advertisement(&data) else {continue};
                        if side != self.side || !seen.observe(peer,side,open,rssi) { continue; }
                        self.updates.send_modify(|p| p.peers.clone_from(&seen.peers));
                        // Give a second same-side advertiser time to appear.
                        // Repeated advertisements do not move the deadline.
                        settling = seen.unique(self.saved.as_ref()).map(|_|tokio::time::Instant::now()+Duration::from_millis(650));
                    }
                    Some(TransportEvent::State {state:AdapterState::Scanning,..}) =>
                        self.updates.send_modify(|p|p.ready=true),
                    Some(TransportEvent::State {state:AdapterState::Failed,detail,..}) =>
                        return Err(detail.unwrap_or_else(||"Adapter scan failed.".into())),
                    None | Some(TransportEvent::State {state:AdapterState::Stopped,..}) =>
                        return Err("The adapter stopped scanning. Check the USB connection.".into()),
                    _ => {}
                }
            }
        }
    }
}

impl NativeApp {
    pub(super) fn scan_controller(
        &mut self,
        context: &egui::Context,
        index: usize,
        adapter: usize,
    ) {
        let c = &self.config.controllers[index];
        if self.preview()
            || self.running()
            || self.mock_mode
            || !self.loaded
            || !self.status_known
            || self.action_pending
            || !self.radio_ready(adapter)
            || self.scanning.contains_key(&c.id)
            || self.config.adapters[adapter].id != c.adapter_id
        {
            return;
        }
        let Some(device) = self.config.adapters[adapter].device_id.clone() else {
            return;
        };
        let id = c.id.clone();
        let (cancel, stop) = oneshot::channel();
        let (updates, progress) = watch::channel(Progress::default());
        let request = Request {
            device: device.clone(),
            side: c.side,
            saved: c.bluetooth_address.as_ref().map(|a| BluetoothAddress {
                address: a.to_ascii_uppercase(),
                kind: if c.address_is_random {
                    BluetoothAddressKind::Random
                } else {
                    BluetoothAddressKind::Public
                },
            }),
            firmware: self.config.adapters[adapter].firmware_directory.clone(),
            cancel: stop,
            updates,
        };
        let controller = id.clone();
        match self.background.spawn(context, move || Completion::Scan {
            controller,
            result: request.run(),
        }) {
            Ok(()) => {
                if self.scanning.is_empty() {
                    self.auto_start = true;
                    self.message = None;
                }
                self.peers.remove(&id);
                self.scanning.insert(
                    id,
                    Scan {
                        device,
                        cancel: Some(cancel),
                        updates: progress,
                        choice: None,
                    },
                );
            }
            Err(error) => {
                self.auto_start = false;
                self.message = Some((error, true));
            }
        }
    }

    pub(super) fn stop_scan(&mut self, id: &ControllerId, choice: Option<BluetoothAddress>) {
        if let Some(job) = self.scanning.get_mut(id)
            && let Some(stop) = job.cancel.take()
        {
            if choice.is_none() {
                self.auto_start = false;
            }
            job.choice = choice;
            let _ = stop.send(());
        }
    }

    pub(super) fn poll_scans(&mut self) {
        let running = self.running();
        for (id, job) in &mut self.scanning {
            if running {
                self.auto_start = false;
                job.choice = None;
                job.cancel.take();
            }
            if job.updates.has_changed().unwrap_or(false) {
                self.peers
                    .insert(id.clone(), job.updates.borrow_and_update().peers.clone());
            }
        }
    }

    pub(super) fn finish_scan(
        &mut self,
        id: ControllerId,
        result: Result<Option<BluetoothAddress>, String>,
    ) -> bool {
        let Some(job) = self.scanning.remove(&id) else {
            return false;
        };
        if self.running()
            || self.mock_mode
            || self.preview()
            || self.action_pending
            || !self.status_known
        {
            self.auto_start = false;
            return false;
        }
        let Some(index) = self.config.controllers.iter().position(|c| c.id == id) else {
            self.auto_start = false;
            return false;
        };
        let c = &self.config.controllers[index];
        if !self.config.adapters.iter().enumerate().any(|(n, a)| {
            a.id == c.adapter_id && a.device_id.as_ref() == Some(&job.device) && self.radio_ready(n)
        }) {
            self.auto_start = false;
            self.message = Some((
                "The USB adapter changed. Refresh adapters and scan again.".into(),
                true,
            ));
            return false;
        }
        let progress = job.updates.borrow();
        self.peers.insert(id, progress.peers.clone());
        let selected = match result {
            Err(error) => {
                self.auto_start = false;
                self.message = Some((format!("{:?} Joy-Con 2 · {error}", c.side), true));
                self.reveal_message = true;
                return false;
            }
            Ok(found) => {
                if job.stopping() {
                    job.choice
                } else {
                    found
                }
            }
        };
        let Some(peer) = selected else {
            self.auto_start = false;
            return false;
        };
        let random = peer.kind == BluetoothAddressKind::Random;
        if !progress.peers.iter().any(|item| item.peer == peer)
            || self
                .config
                .controllers
                .iter()
                .enumerate()
                .any(|(i, other)| {
                    i != index
                        && other
                            .bluetooth_address
                            .as_ref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(&peer.address))
                })
        {
            self.auto_start = false;
            self.message = Some(("Check the controller selection on each side.".into(), true));
            return false;
        }
        self.set_controller_peer(index, &peer.address, random);
        self.auto_start
            && self.scanning.is_empty()
            && self.radios_ready()
            && self.config.missing_setup().is_empty()
            && self.config.validate().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(n: u8) -> BluetoothAddress {
        BluetoothAddress {
            address: format!("C0:01:02:03:04:{n:02X}"),
            kind: BluetoothAddressKind::Random,
        }
    }

    #[test]
    fn ambiguous_or_targeted_advertisements_require_selection_or_a_saved_match() {
        let mut seen = Candidates::default();
        seen.observe(peer(1), Side::Left, false, -30);
        assert!(seen.unique(None).is_none());
        seen.observe(peer(1), Side::Left, true, -20);
        assert_eq!(seen.unique(None).unwrap().peer, peer(1));
        seen.observe(peer(2), Side::Left, true, -35);
        assert!(seen.unique(None).is_none());
        assert_eq!(seen.unique(Some(&peer(2))).unwrap().peer, peer(2));
        let mut public = peer(2);
        public.kind = BluetoothAddressKind::Public;
        assert!(seen.unique(Some(&public)).is_none());
        for n in 3..100 {
            seen.observe(peer(n), Side::Left, true, -10);
        }
        assert_eq!(seen.peers.len(), 32);
    }

    #[tokio::test]
    async fn discovery_ignores_unrelated_traffic_and_honors_cancellation() {
        let (stop, cancel) = oneshot::channel();
        let (updates, progress) = watch::channel(Progress::default());
        let mut request = Request {
            device: "usb-left".into(),
            side: Side::Left,
            saved: None,
            firmware: None,
            cancel,
            updates,
        };
        let (sender, mut receiver) = mpsc::channel(8);
        for (adapter, n, pid) in [
            ("usb-right", 1, 0x67),
            ("usb-left", 2, 0x66),
            ("usb-left", 3, 0x69),
            ("usb-left", 4, 0x67),
        ] {
            let mut data = vec![2, 1, 6, 27, 255, 0x53, 5, 1, 0, 3, 0x7e, 5, pid, 0x20, 0, 1];
            data.resize(31, 0);
            sender
                .try_send(TransportEvent::Advertisement {
                    adapter_id: AdapterId(adapter.into()),
                    peer: peer(n),
                    name: None,
                    rssi: -20,
                    data,
                })
                .unwrap();
        }
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), request.collect(&mut receiver))
                .await
                .unwrap()
                .unwrap(),
            Some(peer(4))
        );
        assert_eq!(progress.borrow().peers.len(), 1);
        stop.send(()).unwrap();
        assert_eq!(request.collect(&mut receiver).await.unwrap(), None);
    }

    fn scanning() -> NativeApp {
        let mut app = NativeApp::new("unused-config".into(), "unused-state".into());
        app.prepare_preview("scanning");
        app.config.output.managed_controller_instance = Some("synthetic".into());
        app.auto_start = true;
        for (i, c) in app.config.controllers.iter().enumerate() {
            let mut seen = Candidates::default();
            seen.observe(peer(i as u8), c.side, true, -25);
            let (_, rx) = watch::channel(Progress {
                ready: true,
                peers: seen.peers,
            });
            app.scanning.get_mut(&c.id).unwrap().updates = rx;
        }
        app
    }

    #[test]
    fn only_the_last_completed_scan_can_start_a_configured_bridge() {
        let mut app = scanning();
        let left = app.config.controllers[0].id.clone();
        let right = app.config.controllers[1].id.clone();
        assert!(!app.finish_scan(left.clone(), Ok(Some(peer(0)))));
        assert!(app.finish_scan(right.clone(), Ok(Some(peer(1)))));
        assert!(app.config.controllers.iter().all(|c| c.address_is_random));
        let mut app = scanning();
        app.config.output.managed_controller_instance = None;
        assert!(!app.finish_scan(right.clone(), Ok(Some(peer(1)))));
        assert!(!app.finish_scan(left.clone(), Ok(Some(peer(0)))));
        let mut app = scanning();
        app.stop_scan(&left, None);
        assert!(!app.finish_scan(left.clone(), Ok(Some(peer(0)))));
        assert!(app.config.controllers[0].bluetooth_address.is_none());
        assert!(!app.finish_scan(right.clone(), Ok(Some(peer(1)))));
        let mut app = scanning();
        app.config.adapters[0].device_id = None;
        assert!(!app.finish_scan(left, Ok(Some(peer(0)))));
        assert!(app.config.controllers[0].bluetooth_address.is_none());
        assert!(!app.finish_scan(right, Ok(Some(peer(1)))));
    }
}
