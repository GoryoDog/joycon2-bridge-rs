use crate::usbip::{Attachment, UsbIpAttacher};
use crate::{OutputError, Result, Sink};
use jc2_core::{Button, GamepadState, OutputEvent};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::{io::AsyncReadExt, sync::mpsc as requests};
use viiper_client::devices::{
    keyboard::{self, KeyboardInput},
    mouse::MouseInput,
    ns2pro,
};
use viiper_client::{AsyncDeviceStream, AsyncViiperClient, DeviceCreateRequest};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ViiperConfig {
    pub api_addr: SocketAddr,
    pub usb_addr: SocketAddr,
    pub sidecar_executable: Option<PathBuf>,
    pub ownership_ledger: PathBuf,
    pub operation_timeout_ms: u64,
    /// Explicit compatibility path for the previous VIIPER pad protocol.
    pub legacy_pro: bool,
    #[serde(skip)]
    pub trial: bool,
    #[serde(skip)]
    pub motors: jc2_core::feedback::Motors,
    #[serde(skip)]
    pub soak_reports: Option<Arc<[std::sync::atomic::AtomicU64; 2]>>,
}

impl Default for ViiperConfig {
    fn default() -> Self {
        Self {
            api_addr: "127.0.0.1:33422".parse().expect("constant socket"),
            usb_addr: "127.0.0.1:33421".parse().expect("constant socket"),
            sidecar_executable: None,
            ownership_ledger: PathBuf::from("driver-ownership.json"),
            operation_timeout_ms: 2_000,
            legacy_pro: false,
            trial: false,
            motors: Default::default(),
            soak_reports: None,
        }
    }
}

impl ViiperConfig {
    pub fn validate(&self) -> Result<()> {
        if !self.api_addr.ip().is_loopback()
            || !self.usb_addr.ip().is_loopback()
            || self.api_addr.port() == 0
            || self.usb_addr.port() == 0
            || self.api_addr == self.usb_addr
        {
            return Err(OutputError::InvalidConfig(
                "VIIPER requires distinct nonzero loopback addresses".into(),
            ));
        }
        if !(100..=30_000).contains(&self.operation_timeout_ms) {
            return Err(OutputError::InvalidConfig(
                "operation timeout must be between 100 and 30000 ms".into(),
            ));
        }
        Ok(())
    }

    /// Flags override VIIPER's broad listen and automatic-attachment defaults.
    pub fn sidecar_arguments(&self) -> Result<Vec<String>> {
        self.validate()?;
        Ok(vec![
            "server".into(),
            format!("--api.addr={}", self.api_addr),
            format!("--usb.addr={}", self.usb_addr),
            "--api.auto-attach-local-client=false".into(),
            "--no-tray".into(),
            "--update-notify=none".into(),
            "--api.device-handler-connect-timeout=5s".into(),
            format!("--connection-timeout={}ms", self.operation_timeout_ms),
        ])
    }
}

enum Action {
    Send(OutputEvent),
    Neutralize,
    Close,
}
struct Request {
    action: Action,
    reply: SyncSender<Result<()>>,
}

/// A bounded synchronous interface to the official async Rust client on its own
/// thread. GUI runtimes cannot accidentally nest Tokio runtimes or own input timing.
pub struct ViiperSink {
    // Only the worker owns attachment and teardown. Publish physical input
    // directly to the bounded HID sample queues without a blocking RPC.
    direct: Option<Weak<crate::joycon::Pair>>,
    sender: requests::Sender<Request>,
    worker: Option<JoinHandle<()>>,
    timeout: Duration,
    closed: bool,
}

impl ViiperSink {
    /// Production entry point requires the controlled native sidecar and a valid
    /// owned Windows controller. Provisioning is deliberately never called here.
    pub fn connect(config: ViiperConfig) -> Result<Self> {
        config.validate()?;
        if config.sidecar_executable.is_none() {
            return Err(OutputError::InvalidConfig(
                "select the pinned native VIIPER executable before starting real output".into(),
            ));
        }
        #[cfg(windows)]
        {
            let attacher = crate::windows::WindowsAttacher::open(&config.ownership_ledger)?;
            Self::connect_with_attacher(config, Box::new(attacher))
        }
        #[cfg(not(windows))]
        {
            Err(OutputError::Unsupported(
                "real output requires Windows and a scoped owned USBIP controller".into(),
            ))
        }
    }

    /// Explicit dependency injection for mock protocol tests or reviewed custom
    /// attachment adapters. Passing no sidecar means the caller owns the test server.
    pub fn connect_with_attacher(
        config: ViiperConfig,
        attacher: Box<dyn UsbIpAttacher>,
    ) -> Result<Self> {
        config.validate()?;
        let timeout = Duration::from_millis(config.operation_timeout_ms);
        let (sender, receiver) = requests::channel(1);
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("jc2-viiper-output".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready_sender.send(Err(OutputError::Io(error)));
                        return;
                    }
                };
                let mut state = Session::new(config, attacher);
                let connected = runtime
                    .block_on(state.connect())
                    .map(|()| state.pair.as_ref().map(Arc::downgrade));
                let failed = connected.is_err();
                if ready_sender.send(connected).is_err() || failed {
                    let _ = runtime.block_on(state.close());
                    return;
                }
                runtime.block_on(run_worker(receiver, &mut state));
            })?;
        match ready_receiver.recv_timeout(timeout * 11 + Duration::from_secs(6)) {
            Ok(Ok(direct)) => Ok(Self {
                direct,
                sender,
                worker: Some(worker),
                timeout,
                closed: false,
            }),
            Ok(Err(error)) => {
                drop(sender);
                if worker.is_finished() {
                    let _ = worker.join();
                }
                Err(error)
            }
            Err(_) => {
                drop(sender);
                Err(OutputError::Timeout("VIIPER startup"))
            }
        }
    }

    fn request(&mut self, action: Action) -> Result<()> {
        if self.closed {
            return Err(OutputError::Closed);
        }
        let (reply, receiver) = mpsc::sync_channel(1);
        self.sender
            .try_send(Request { action, reply })
            .map_err(|error| match error {
                requests::error::TrySendError::Full(_) => OutputError::Busy,
                requests::error::TrySendError::Closed(_) => OutputError::Closed,
            })?;
        receiver
            .recv_timeout(self.timeout * 4 + Duration::from_secs(1))
            .map_err(|_| OutputError::Timeout("output worker response"))?
    }
}

impl Sink for ViiperSink {
    fn send(&mut self, event: &OutputEvent) -> Result<()> {
        if let (Some(pair), OutputEvent::Gamepad { state }) = (&self.direct, event) {
            if self.closed || self.sender.is_closed() {
                return Err(OutputError::Closed);
            }
            return pair
                .upgrade()
                .ok_or(OutputError::Closed)?
                .publish(state, false);
        }
        self.request(Action::Send(event.clone()))
    }
    fn neutralize(&mut self) -> Result<()> {
        self.request(Action::Neutralize)
    }
    fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        let result = self.request(Action::Close);
        self.closed = true;
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.join();
        }
        result
    }
}

impl Drop for ViiperSink {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

// Keep the reactor available to drain host feedback even between input reports.
async fn run_worker(mut receiver: requests::Receiver<Request>, state: &mut Session) {
    while let Some(request) = receiver.recv().await {
        let closes = matches!(request.action, Action::Close);
        let result = match request.action {
            Action::Send(event) => state.send(&event).await,
            Action::Neutralize => state.neutralize().await,
            Action::Close => state.close().await,
        };
        let failed = result.is_err();
        let _ = request.reply.send(result);
        if closes {
            return;
        }
        if failed {
            break;
        }
    }
    let _ = state.close().await;
}

struct Sidecar {
    child: Child,
    #[cfg(windows)]
    _job: crate::windows::SidecarJob,
}

impl Sidecar {
    fn start(config: &ViiperConfig) -> Result<Option<Self>> {
        let Some(path) = &config.sidecar_executable else {
            return Ok(None);
        };
        // Refuse an existing listener rather than sharing another application's server.
        let api_probe = std::net::TcpListener::bind(config.api_addr)?;
        let usb_probe = std::net::TcpListener::bind(config.usb_addr)?;
        let executable = path.canonicalize()?;
        #[cfg(windows)]
        {
            use sha2::{Digest, Sha256};
            let actual = format!("{:x}", Sha256::digest(std::fs::read(&executable)?));
            if actual != "e9e534de9884f1db265970ad7ae9acbc972fb7974bac7d011ddd428da8ff75be" {
                return Err(OutputError::Blocked(
                    "VIIPER executable does not match the pinned Windows x64 0.10.0 release".into(),
                ));
            }
        }
        drop((api_probe, usb_probe));
        let mut command = Command::new(executable);
        command
            .args(config.sidecar_arguments()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn()?;
        #[cfg(windows)]
        {
            let job = match crate::windows::SidecarJob::assign(&child) {
                Ok(job) => job,
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            };
            Ok(Some(Self { child, _job: job }))
        }
        #[cfg(not(windows))]
        {
            let _ = &mut child;
            Ok(Some(Self { child }))
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Session {
    config: ViiperConfig,
    client: AsyncViiperClient,
    bus_id: Option<u32>,
    keyboard: Option<AsyncDeviceStream>,
    mouse: Option<AsyncDeviceStream>,
    gamepad: Option<AsyncDeviceStream>,
    pair: Option<Arc<crate::joycon::Pair>>,
    attachments: Vec<Attachment>,
    attacher: Box<dyn UsbIpAttacher>,
    sidecar: Option<Sidecar>,
}

impl Session {
    fn new(config: ViiperConfig, attacher: Box<dyn UsbIpAttacher>) -> Self {
        Self {
            client: AsyncViiperClient::new(config.api_addr),
            config,
            bus_id: None,
            keyboard: None,
            mouse: None,
            gamepad: None,
            pair: None,
            attachments: vec![],
            attacher,
            sidecar: None,
        }
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(self.config.operation_timeout_ms)
    }

    async fn connect(&mut self) -> Result<()> {
        self.sidecar = Sidecar::start(&self.config)?;
        let started = Instant::now();
        let ping = loop {
            let result = timed(self.timeout(), "VIIPER ping", self.client.ping()).await;
            if result.is_ok()
                || self.sidecar.is_none()
                || started.elapsed() >= Duration::from_secs(5)
            {
                break result?;
            }
            if self
                .sidecar
                .as_mut()
                .is_some_and(|s| s.child.try_wait().ok().flatten().is_some())
            {
                return Err(OutputError::Protocol(
                    "VIIPER sidecar exited during startup".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        };
        if ping.version.trim_start_matches('v') != "0.10.0" {
            return Err(OutputError::Protocol(format!(
                "expected VIIPER 0.10.0, found {}",
                ping.version
            )));
        }
        let bus = timed(
            self.timeout(),
            "create owned VIIPER bus",
            self.client.bus_create(None),
        )
        .await?
        .bus_id;
        self.bus_id = Some(bus);
        let legacy = self.config.legacy_pro.then_some("ns2pro");
        for kind in ["keyboard", "mouse"].into_iter().chain(legacy) {
            let request = DeviceCreateRequest {
                r#type: Some(kind.into()),
                id_vendor: None,
                id_product: None,
                device_specific: None,
            };
            let device = timed(
                self.timeout(),
                "create virtual HID",
                self.client.bus_device_add(bus, &request),
            )
            .await?;
            if device.bus_id != bus
                || device.r#type != kind
                || !device.dev_id.bytes().all(|b| b.is_ascii_digit())
                || device.dev_id.is_empty()
            {
                return Err(OutputError::Protocol(
                    "VIIPER returned inconsistent device identity".into(),
                ));
            }
            if kind == "ns2pro"
                && (!device.vid.eq_ignore_ascii_case("0x057e")
                    || !device.pid.eq_ignore_ascii_case("0x2069"))
            {
                return Err(OutputError::Protocol(
                    "Unexpected Switch 2 Pro identity".into(),
                ));
            }
            let bus_device = format!("{bus}-{}", device.dev_id);
            if self.attachments.iter().any(|a| a.bus_id == bus_device) {
                return Err(OutputError::Protocol("VIIPER reused a device ID".into()));
            }
            let mut stream = timed(
                self.timeout(),
                "connect HID stream",
                self.client.connect_device(bus, &device.dev_id),
            )
            .await?;
            match kind {
                "keyboard" => {
                    drain_feedback::<{ keyboard::OUTPUT_SIZE }>(&mut stream)?;
                    self.keyboard = Some(stream);
                }
                "mouse" => self.mouse = Some(stream),
                "ns2pro" => {
                    drain_feedback::<{ ns2pro::OUTPUT_SIZE }>(&mut stream)?;
                    self.gamepad = Some(stream);
                }
                _ => unreachable!(),
            }
            let attachment = self.attacher.attach(self.config.usb_addr, &bus_device)?;
            self.attachments.push(attachment);
        }
        if !self.config.legacy_pro {
            let pair = self.pair.insert(Arc::new(crate::joycon::Pair::start(
                bus,
                self.config.trial,
                self.config.soak_reports.clone(),
                self.config.motors.clone(),
            )?));
            for (endpoint, id) in &pair.endpoints {
                if self.attachments.iter().any(|a| a.bus_id == *id) {
                    return Err(OutputError::Protocol("duplicate virtual device ID".into()));
                }
                let attached = self.attacher.attach(*endpoint, id)?;
                self.attachments.push(attached);
            }
        }
        self.neutralize().await
    }

    async fn send(&self, event: &OutputEvent) -> Result<()> {
        match event {
            OutputEvent::Gamepad { state } => {
                if let Some(pair) = &self.pair {
                    return pair.publish(state, false);
                }
                let input = gamepad_input(state)?;
                let stream = self.gamepad.as_ref().ok_or(OutputError::Closed)?;
                timed(self.timeout(), "Switch 2 Pro report", stream.send(&input)).await
            }
            OutputEvent::Keyboard { pressed } => {
                let input = keyboard_input(pressed)?;
                let stream = self.keyboard.as_ref().ok_or(OutputError::Closed)?;
                timed(self.timeout(), "keyboard report", stream.send(&input)).await
            }
            OutputEvent::Mouse {
                buttons,
                dx,
                dy,
                wheel,
                horizontal_wheel,
            } => {
                let reports = mouse_inputs(*buttons, *dx, *dy, *wheel, *horizontal_wheel)?;
                let stream = self.mouse.as_ref().ok_or(OutputError::Closed)?;
                tokio::time::timeout(self.timeout(), async {
                    for report in reports {
                        stream.send(&report).await?;
                    }
                    Ok::<_, viiper_client::ViiperError>(())
                })
                .await
                .map_err(|_| OutputError::Timeout("mouse reports"))??;
                Ok(())
            }
        }
    }

    async fn neutralize(&self) -> Result<()> {
        let mut failure = None;
        if let Some(stream) = &self.keyboard
            && let Err(error) = timed(
                self.timeout(),
                "keyboard neutralization",
                stream.send(&KeyboardInput::default()),
            )
            .await
        {
            failure = Some(error);
        }
        if let Some(stream) = &self.mouse
            && let Err(error) = timed(
                self.timeout(),
                "mouse neutralization",
                stream.send(&MouseInput::default()),
            )
            .await
        {
            failure.get_or_insert(error);
        }
        if let Some(stream) = &self.gamepad
            && let Err(error) = timed(
                self.timeout(),
                "Switch 2 Pro neutralization",
                stream.send(&gamepad_input(&GamepadState::default())?),
            )
            .await
        {
            failure.get_or_insert(error);
        }
        if let Some(pair) = &self.pair
            && let Err(e) = pair.publish(&GamepadState::default(), true)
        {
            failure.get_or_insert(e);
        }
        failure.map_or(Ok(()), Err)
    }

    async fn close(&mut self) -> Result<()> {
        let mut failure = self.neutralize().await.err();
        self.keyboard.take();
        self.mouse.take();
        self.gamepad.take();
        tokio::task::yield_now().await;
        for attachment in self.attachments.drain(..).rev() {
            if let Err(error) = self.attacher.detach(&attachment) {
                failure.get_or_insert(error);
            }
        }
        self.pair.take();
        if let Some(bus) = self.bus_id.take()
            && let Err(error) = timed(
                self.timeout(),
                "remove owned VIIPER bus",
                self.client.bus_remove(Some(bus)),
            )
            .await
        {
            failure.get_or_insert(error);
        }
        self.sidecar.take();
        failure.map_or(Ok(()), Err)
    }
}

async fn timed<T>(
    timeout: Duration,
    name: &'static str,
    future: impl Future<Output = std::result::Result<T, viiper_client::ViiperError>>,
) -> Result<T> {
    tokio::time::timeout(timeout, future)
        .await
        .map_err(|_| OutputError::Timeout(name))?
        .map_err(Into::into)
}

// VIIPER sends keyboard LEDs and gamepad rumble/LED feedback synchronously.
// Consume complete packets to keep the TCP window open. No device commands
// are forwarded to physical controllers.
fn drain_feedback<const N: usize>(stream: &mut AsyncDeviceStream) -> Result<()> {
    stream.on_output(|reader| async move {
        let mut packet = [0; N];
        reader
            .lock()
            .await
            .read_exact(&mut packet)
            .await
            .map(|_| ())
    })?;
    Ok(())
}

// Pinned VIIPER 0.10.0 uses 24 bytes. Battery information belongs to creation
// metadata. A zero-filled Ns2proInput would move both sticks to a corner.
fn gamepad_input(state: &GamepadState) -> Result<ns2pro::Ns2proInput> {
    use ns2pro::*;
    if state
        .left
        .iter()
        .chain(&state.right)
        .any(|&value| value > STICK_MAX)
    {
        return Err(OutputError::InvalidConfig(
            "Switch 2 Pro sticks must be 12-bit values".into(),
        ));
    }
    let buttons = state.buttons.iter().fold(0, |mask, button| {
        mask | match button {
            Button::A => BUTTON_A,
            Button::B => BUTTON_B,
            Button::X => BUTTON_X,
            Button::Y => BUTTON_Y,
            Button::L => BUTTON_L,
            Button::R => BUTTON_R,
            Button::Zl => BUTTON_ZL,
            Button::Zr => BUTTON_ZR,
            Button::Minus => BUTTON_MINUS,
            Button::Plus => BUTTON_PLUS,
            Button::Home => BUTTON_HOME,
            Button::Capture => BUTTON_CAPTURE,
            Button::Chat => BUTTON_C,
            Button::StickLeft => BUTTON_LEFT_STICK,
            Button::StickRight => BUTTON_RIGHT_STICK,
            Button::DpadUp => BUTTON_UP,
            Button::DpadDown => BUTTON_DOWN,
            Button::DpadLeft => BUTTON_LEFT,
            Button::DpadRight => BUTTON_RIGHT,
            Button::Sl => BUTTON_GL,
            Button::Sr => BUTTON_GR,
            Button::StickUp | Button::StickDown | Button::StickWest | Button::StickEast => 0,
        }
    });
    let [lx, ly] = state.left;
    let [rx, ry] = state.right;
    let [accel_x, accel_y, accel_z] = state.accel;
    let [gyro_x, gyro_y, gyro_z] = state.gyro;
    Ok(Ns2proInput {
        buttons,
        lx,
        ly,
        rx,
        ry,
        accel_x,
        accel_y,
        accel_z,
        gyro_x,
        gyro_y,
        gyro_z,
    })
}

fn keyboard_input(pressed: &[u8]) -> Result<KeyboardInput> {
    let mut input = KeyboardInput::default();
    let mut seen = [false; 256];
    for &usage in pressed {
        if usage < 4 {
            return Err(OutputError::InvalidConfig(
                "reserved keyboard error usage cannot be pressed".into(),
            ));
        }
        if (0xe0..=0xe7).contains(&usage) {
            input.modifiers |= 1 << (usage - 0xe0);
        } else if !seen[usage as usize] {
            input.keys.push(usage);
            seen[usage as usize] = true;
        }
    }
    input.count = input.keys.len() as u8;
    Ok(input)
}

fn mouse_inputs(
    buttons: u8,
    mut dx: i32,
    mut dy: i32,
    wheel: i16,
    pan: i16,
) -> Result<Vec<MouseInput>> {
    if buttons & !0x1f != 0 {
        return Err(OutputError::InvalidConfig(
            "VIIPER mouse supports five buttons".into(),
        ));
    }
    let mut result = Vec::new();
    loop {
        let x = dx.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let y = dy.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        result.push(MouseInput {
            buttons,
            dx: x,
            dy: y,
            wheel: if result.is_empty() { wheel } else { 0 },
            pan: if result.is_empty() { pan } else { 0 },
        });
        dx -= x as i32;
        dy -= y as i32;
        if dx == 0 && dy == 0 {
            return Ok(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch2_pro_button_positions_and_stick_range_match_server() {
        let ordered = [
            Button::B,
            Button::A,
            Button::Y,
            Button::X,
            Button::R,
            Button::Zr,
            Button::Plus,
            Button::StickRight,
            Button::DpadDown,
            Button::DpadRight,
            Button::DpadLeft,
            Button::DpadUp,
            Button::L,
            Button::Zl,
            Button::Minus,
            Button::StickLeft,
            Button::Home,
            Button::Capture,
            Button::Sr,
            Button::Sl,
            Button::Chat,
        ];
        for (index, button) in ordered.into_iter().enumerate() {
            let input = GamepadState {
                buttons: [button].into_iter().collect(),
                ..Default::default()
            };
            assert_eq!(gamepad_input(&input).unwrap().buttons, 1 << index);
        }
        let invalid = GamepadState {
            right: [2048, 4096],
            ..Default::default()
        };
        assert!(gamepad_input(&invalid).is_err());
    }

    #[test]
    fn modifier_usages_and_keys_use_separate_fields() {
        let input = keyboard_input(&[4, 0xe1, 4, 0xe7, 5]).unwrap();
        assert_eq!(input.modifiers, 0x82);
        assert_eq!(input.keys, [4, 5]);
        assert_eq!(input.count, 2);
        assert!(keyboard_input(&[0]).is_err());
    }

    #[test]
    fn large_mouse_deltas_are_additive_without_repeating_wheels() {
        let frames = mouse_inputs(3, 80_000, -70_000, -2, 4).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames.iter().map(|r| r.dx as i32).sum::<i32>(), 80_000);
        assert_eq!(frames.iter().map(|r| r.dy as i32).sum::<i32>(), -70_000);
        assert_eq!(frames.iter().map(|r| r.wheel as i32).sum::<i32>(), -2);
        assert_eq!(frames.iter().map(|r| r.pan as i32).sum::<i32>(), 4);
        assert!(frames.iter().all(|r| r.buttons == 3));
    }

    #[test]
    fn managed_sidecar_disables_automatic_attach_and_broad_listeners() {
        let config = ViiperConfig::default();
        let arguments = config.sidecar_arguments().unwrap();
        assert!(arguments.contains(&"--api.auto-attach-local-client=false".to_string()));
        assert!(arguments.contains(&"--api.addr=127.0.0.1:33422".to_string()));
        assert!(arguments.contains(&"--api.device-handler-connect-timeout=5s".to_string()));
        assert!(arguments.contains(&"--update-notify=none".to_string()));
        let invalid = ViiperConfig {
            api_addr: "0.0.0.0:3242".parse().unwrap(),
            ..config
        };
        assert!(invalid.validate().is_err());
    }
    #[test]
    fn high_rate_joycon_output_does_not_wait_for_control_rpc() {
        let pair = Arc::new(crate::joycon::Pair::start(7, true, None, Default::default()).unwrap());
        let (sender, mut receiver) = requests::channel(1);
        // No control worker is servicing this channel.
        let mut sink = ViiperSink {
            sender,
            worker: None,
            timeout: Duration::ZERO,
            closed: false,
            direct: Some(Arc::downgrade(&pair)),
        };
        for n in 0..4000 {
            let mut state = GamepadState {
                left: [n, 4095 - n],
                right: [4095 - n, n],
                ..Default::default()
            };
            if n % 2 == 1 {
                state
                    .buttons
                    .extend([Button::L, Button::Zl, Button::A, Button::R]);
            }
            sink.send(&OutputEvent::Gamepad { state }).unwrap();
            if n % 32 == 31 {
                pair.publish(&GamepadState::default(), true).unwrap();
            }
        }
        assert!(receiver.try_recv().is_err());
        drop(pair);
        assert!(matches!(
            sink.send(&OutputEvent::Gamepad {
                state: Default::default()
            }),
            Err(OutputError::Closed)
        ));
        drop(receiver);
    }
}
