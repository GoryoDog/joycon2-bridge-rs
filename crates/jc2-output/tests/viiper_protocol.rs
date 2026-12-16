use jc2_core::{Button, GamepadState, OutputEvent};
use jc2_output::usbip::{Attachment, UsbIpAttacher};
use jc2_output::{OutputError, Result, Sink, ViiperConfig, ViiperSink};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Observed {
    Command(String),
    Keyboard(Vec<u8>),
    Gamepad([u8; 24]),
    Mouse(Vec<u8>),
    Attach(String),
    Detach(String),
}

struct MockAttacher {
    events: Arc<Mutex<Vec<Observed>>>,
    fail_device: Option<&'static str>,
}
impl UsbIpAttacher for MockAttacher {
    fn attach(&mut self, endpoint: SocketAddr, bus_id: &str) -> Result<Attachment> {
        assert!(endpoint.ip().is_loopback());
        if self.fail_device == Some(bus_id) {
            return Err(OutputError::Protocol(
                "synthetic device attach failure".into(),
            ));
        }
        self.events
            .lock()
            .unwrap()
            .push(Observed::Attach(bus_id.into()));
        Ok(Attachment {
            controller_instance_id: "SYNTHETIC-OWNED-CONTROLLER".into(),
            bus_id: bus_id.into(),
            port: bus_id.split_once('-').unwrap().1.parse().unwrap(),
            location_hash: 42,
        })
    }
    fn detach(&mut self, attachment: &Attachment) -> Result<()> {
        assert_eq!(
            attachment.controller_instance_id,
            "SYNTHETIC-OWNED-CONTROLLER"
        );
        self.events
            .lock()
            .unwrap()
            .push(Observed::Detach(attachment.bus_id.clone()));
        Ok(())
    }
}

struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    events: Arc<Mutex<Vec<Observed>>>,
}
impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = events.clone();
        let worker = std::thread::spawn(move || {
            let mut handlers = Vec::new();
            while !signal.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let captured = captured.clone();
                        handlers.push(std::thread::spawn(move || serve(stream, captured)));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(error) => panic!("mock server accept: {error}"),
                }
            }
            for handler in handlers {
                handler.join().unwrap();
            }
        });
        Self {
            addr,
            stop,
            worker: Some(worker),
            events,
        }
    }

    fn finish(mut self) -> Vec<Observed> {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
        self.events.lock().unwrap().clone()
    }
}

fn serve(mut stream: TcpStream, events: Arc<Mutex<Vec<Observed>>>) {
    // Winsock accept inherits listener properties. Our listener polls without
    // blocking, but each dedicated handler uses blocking I/O with deadlines.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut command = Vec::new();
    let mut byte = [0];
    loop {
        stream.read_exact(&mut byte).unwrap();
        if byte[0] == 0 {
            break;
        }
        command.push(byte[0]);
        assert!(command.len() < 4096);
    }
    let command = String::from_utf8(command).unwrap();
    events
        .lock()
        .unwrap()
        .push(Observed::Command(command.clone()));
    match command.as_str() {
        "ping" => stream
            .write_all(br#"{"server":"VIIPER","version":"0.10.0"}"#)
            .unwrap(),
        "bus/create" => stream.write_all(br#"{"busId":7}"#).unwrap(),
        "bus/remove 7" => stream.write_all(br#"{"busId":7}"#).unwrap(),
        "bus/7/1" => loop {
            let mut header = [0u8; 2];
            if stream.read_exact(&mut header).is_err() {
                break;
            }
            let mut report = header.to_vec();
            report.resize(2 + header[1] as usize, 0);
            stream.read_exact(&mut report[2..]).unwrap();
            events.lock().unwrap().push(Observed::Keyboard(report));
        },
        "bus/7/2" => loop {
            let mut report = [0u8; 9];
            if stream.read_exact(&mut report).is_err() {
                break;
            }
            events
                .lock()
                .unwrap()
                .push(Observed::Mouse(report.to_vec()));
        },
        "bus/7/3" => loop {
            let mut report = [0u8; 24];
            if stream.read_exact(&mut report).is_err() {
                break;
            }
            events.lock().unwrap().push(Observed::Gamepad(report));
        },
        request if request.starts_with("bus/7/add ") => {
            let data: serde_json::Value = serde_json::from_str(&request[10..]).unwrap();
            let kind = data["type"].as_str().unwrap();
            let (id, vid, pid) = match kind {
                "keyboard" => ("1", "0x2e8a", "0x0011"),
                "mouse" => ("2", "0x2e8a", "0x0012"),
                "ns2pro" => ("3", "0x057e", "0x2069"),
                _ => panic!("unexpected device type {kind}"),
            };
            // No physical-device identity spoofing is requested.
            assert!(data.get("idVendor").is_none());
            assert!(data.get("idProduct").is_none());
            let response = serde_json::json!({"busId":7,"devId":id,"vid":vid,"pid":pid,"type":kind,"deviceSpecific":{}});
            stream.write_all(response.to_string().as_bytes()).unwrap();
        }
        _ => panic!("unexpected VIIPER command: {command}"),
    }
}

#[test]
fn tcp_lifecycle_preserves_reports_and_detaches_only_owned_devices() {
    let server = Server::start();
    let attacher = MockAttacher {
        events: server.events.clone(),
        fail_device: None,
    };
    let config = ViiperConfig {
        api_addr: server.addr,
        usb_addr: "127.0.0.1:3241".parse().unwrap(),
        ..Default::default()
    };
    let mut sink = ViiperSink::connect_with_attacher(config, Box::new(attacher)).unwrap();
    sink.send(&OutputEvent::Keyboard {
        pressed: vec![4, 0xe0, 4],
    })
    .unwrap();
    sink.send(&OutputEvent::Mouse {
        buttons: 1,
        dx: 70_000,
        dy: -40_000,
        wheel: 2,
        horizontal_wheel: -3,
    })
    .unwrap();
    sink.close().unwrap();
    sink.close().unwrap();
    assert!(
        sink.send(&OutputEvent::Keyboard { pressed: vec![5] })
            .is_err()
    );
    let events = server.finish();
    assert!(events.contains(&Observed::Keyboard(vec![1, 1, 4])));
    assert!(events.contains(&Observed::Keyboard(vec![0, 0])));
    let mouse: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let Observed::Mouse(r) = e {
                Some(r)
            } else {
                None
            }
        })
        .collect();
    let sum = |offset| {
        mouse
            .iter()
            .map(|r| i16::from_le_bytes([r[offset], r[offset + 1]]) as i32)
            .sum::<i32>()
    };
    assert_eq!((sum(1), sum(3), sum(5), sum(7)), (70_000, -40_000, 2, -3));
    assert!(mouse.iter().any(|r| r.iter().all(|&b| b == 0)));
    let attachments: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, Observed::Attach(_) | Observed::Detach(_)))
        .cloned()
        .collect();
    assert_eq!(
        attachments,
        [
            Observed::Attach("7-1".into()),
            Observed::Attach("7-2".into()),
            Observed::Attach("7-3".into()),
            Observed::Attach("7-4".into()),
            Observed::Detach("7-4".into()),
            Observed::Detach("7-3".into()),
            Observed::Detach("7-2".into()),
            Observed::Detach("7-1".into())
        ]
    );
    assert!(events.contains(&Observed::Command("bus/remove 7".into())));
}

#[test]
fn partial_connect_failure_releases_first_attachment_and_owned_bus() {
    assert_attach_rollback("7-2", &["7-1"]);
}
#[test]
fn gamepad_attach_failure_releases_keyboard_and_mouse_in_reverse_order() {
    assert_attach_rollback("7-3", &["7-2", "7-1"]);
    assert_attach_rollback("7-4", &["7-3", "7-2", "7-1"]);
}
fn assert_attach_rollback(failed: &'static str, detached: &[&str]) {
    let server = Server::start();
    let attacher = MockAttacher {
        events: server.events.clone(),
        fail_device: Some(failed),
    };
    let config = ViiperConfig {
        api_addr: server.addr,
        usb_addr: "127.0.0.1:3241".parse().unwrap(),
        ..Default::default()
    };
    assert!(ViiperSink::connect_with_attacher(config, Box::new(attacher)).is_err());
    // Startup returns its error before cleanup completes; wait for the observable
    // owned-bus removal with a deadline, not an arbitrary sleeping assertion.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if server
            .events
            .lock()
            .unwrap()
            .contains(&Observed::Command("bus/remove 7".into()))
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let events = server.finish();
    let actual: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Observed::Detach(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(actual, detached);
}

#[test]
fn accepted_nonblocking_socket_waits_for_delayed_and_fragmented_hid_input() {
    // Reproduce Winsock's accepted-socket property inheritance on every OS.
    // The handler must establish its own blocking/read-deadline contract.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let observed = events.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        ready_tx.send(()).unwrap();
        serve(stream, observed);
        finished_tx.send(()).unwrap();
    });
    let mut client = TcpStream::connect(address).unwrap();
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        matches!(
            finished_rx.recv_timeout(Duration::from_millis(50)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "handler must remain connected while its command has not arrived"
    );
    client.write_all(b"bus/7/1\0").unwrap();
    // A keyboard header declares one key, but the payload arrives later.
    client.write_all(&[1, 1]).unwrap();
    assert!(
        matches!(
            finished_rx.recv_timeout(Duration::from_millis(50)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "handler must wait for the declared key byte rather than drop the stream"
    );
    client.write_all(&[4]).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    worker.join().unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        [
            Observed::Command("bus/7/1".into()),
            Observed::Keyboard(vec![1, 1, 4]),
        ]
    );
}

#[test]
fn unresponsive_control_socket_returns_a_bounded_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut ping = [0; 5];
        connection.read_exact(&mut ping).unwrap();
        assert_eq!(&ping, b"ping\0");
        std::thread::sleep(Duration::from_millis(400));
    });
    let config = ViiperConfig {
        api_addr: addr,
        usb_addr: "127.0.0.1:3241".parse().unwrap(),
        operation_timeout_ms: 100,
        ..Default::default()
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let started = std::time::Instant::now();
    let result = ViiperSink::connect_with_attacher(
        config,
        Box::new(MockAttacher {
            events: events.clone(),
            fail_device: None,
        }),
    );
    assert!(matches!(result, Err(OutputError::Timeout("VIIPER ping"))));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(events.lock().unwrap().is_empty());
    server.join().unwrap();
}

fn mixed_gamepad() -> OutputEvent {
    OutputEvent::Gamepad {
        state: GamepadState {
            buttons: [
                Button::A,
                Button::Zl,
                Button::DpadUp,
                Button::Home,
                Button::Chat,
            ]
            .into_iter()
            .collect(),
            left: [0, 4095],
            right: [0x123, 2048],
            accel: [-1, 4096, 0],
            gyro: [i16::MIN, 0x1234, i16::MAX],
            ..Default::default()
        },
    }
}

#[test]
fn switch2_pro_stream_preserves_controls_imu_and_neutral_on_close() {
    let server = Server::start();
    let attacher = MockAttacher {
        events: server.events.clone(),
        fail_device: None,
    };
    let config = ViiperConfig {
        legacy_pro: true,
        api_addr: server.addr,
        ..Default::default()
    };
    let mut sink = ViiperSink::connect_with_attacher(config, Box::new(attacher)).unwrap();
    sink.send(&mixed_gamepad()).unwrap();
    sink.close().unwrap();
    let records: Vec<_> = server
        .finish()
        .into_iter()
        .filter_map(|e| match e {
            Observed::Gamepad(bytes) => Some(bytes),
            _ => None,
        })
        .collect();
    let neutral = [
        0, 0, 0, 0, 0, 8, 0, 8, 0, 8, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let active = [
        0x02, 0x28, 0x11, 0, 0, 0, 0xff, 0x0f, 0x23, 1, 0, 8, 0xff, 0xff, 0, 16, 0, 0, 0, 0x80,
        0x34, 0x12, 0xff, 0x7f,
    ];
    assert_eq!(records, [neutral, active, neutral]);
}

// Requires the pinned VIIPER sidecar. The real server only listens on
// loopback. A mock replaces Windows attachment, so no device is installed.
#[test]
#[ignore = "set JC2_TEST_VIIPER to a trusted v0.10.0 native executable"]
fn native_viiper_three_stream_smoke() {
    let binary = std::env::var_os("JC2_TEST_VIIPER").expect("JC2_TEST_VIIPER");
    let api = TcpListener::bind("127.0.0.1:0").unwrap();
    let usb = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = ViiperConfig {
        legacy_pro: true,
        api_addr: api.local_addr().unwrap(),
        usb_addr: usb.local_addr().unwrap(),
        sidecar_executable: Some(binary.into()),
        ..Default::default()
    };
    let usb_endpoint = config.usb_addr;
    drop((api, usb));
    let events = Arc::new(Mutex::new(Vec::new()));
    let attacher = MockAttacher {
        events: events.clone(),
        fail_device: None,
    };
    let mut sink = ViiperSink::connect_with_attacher(config, Box::new(attacher)).unwrap();
    sink.send(&mixed_gamepad()).unwrap();
    sink.send(&OutputEvent::Keyboard {
        pressed: vec![0xe1, 4],
    })
    .unwrap();
    sink.send(&OutputEvent::Mouse {
        buttons: 1,
        dx: -7,
        dy: 8,
        wheel: 0,
        horizontal_wheel: 0,
    })
    .unwrap();
    let Observed::Attach(id) = events.lock().unwrap()[2].clone() else {
        panic!("missing gamepad attachment");
    };
    let mut pad = LoopbackPad::open(usb_endpoint, &id, 0x69);
    // A simulated host enables buttons, sticks and IMU on the vendor endpoint.
    pad.submit(2, None, &[0x0c, 0x91, 0, 4, 0, 4, 0, 0, 7, 0, 0, 0]);
    // Observe the actual HID bytes that the pinned server produces.
    let common = pad.wait_for(5, |report| report[5] == 8);
    assert_eq!(&common[5..9], &[8, 0x50, 0x82, 0]);
    assert_eq!(&common[11..17], &[0, 0xf0, 0xff, 0x23, 1, 0x80]);
    assert_eq!(
        &common[0x31..0x3d],
        &[0xff, 0xff, 0, 16, 0, 0, 0, 0x80, 0x34, 0x12, 0xff, 0x7f]
    );
    let pro = pad.wait_for(9, |report| report[3] == 2);
    assert_eq!(&pro[3..6], &[2, 0x28, 0x11]);
    assert_eq!(&pro[6..12], &common[11..17]);
    sink.neutralize().unwrap();
    let neutral = pad.wait_for(5, |report| report[5] == 0);
    assert_eq!(&neutral[5..9], &[0; 4]);
    assert_eq!(&neutral[11..17], &[0, 8, 0x80, 0, 8, 0x80]);
    assert_eq!(&neutral[0x31..0x3d], &[0; 12]);
    drop(pad);
    sink.close().unwrap();
    let observed = events.lock().unwrap();
    assert_eq!(observed.len(), 6);
    for index in 0..3 {
        let Observed::Attach(id) = &observed[index] else {
            panic!("missing attachment")
        };
        assert_eq!(observed[5 - index], Observed::Detach(id.clone()));
    }
    drop(observed);
    let api = TcpListener::bind("127.0.0.1:0").unwrap();
    let usb = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = ViiperConfig {
        api_addr: api.local_addr().unwrap(),
        usb_addr: usb.local_addr().unwrap(),
        sidecar_executable: Some(std::env::var_os("JC2_TEST_VIIPER").unwrap().into()),
        ..Default::default()
    };
    drop((api, usb));
    check_pair(config);
}

type Ports = Arc<Mutex<Vec<(SocketAddr, String)>>>;
struct CapturePorts(MockAttacher, Ports);
impl UsbIpAttacher for CapturePorts {
    fn attach(&mut self, endpoint: SocketAddr, bus_id: &str) -> Result<Attachment> {
        let record = self.0.attach(endpoint, bus_id)?;
        self.1.lock().unwrap().push((endpoint, bus_id.into()));
        Ok(record)
    }
    fn detach(&mut self, attachment: &Attachment) -> Result<()> {
        self.0.detach(attachment)
    }
}

#[test]
fn joycon_pair_imports_distinct_devices_and_routes_input_and_neutral() {
    let server = Server::start();
    check_pair(ViiperConfig {
        api_addr: server.addr,
        ..Default::default()
    });
    server.finish();
}

#[test]
fn soak_counts_completed_inputs_for_each_virtual_pad() {
    let server = Server::start();
    let counts: Arc<[jc2_output::HidMeter; 2]> = Arc::new(Default::default());
    check_pair(ViiperConfig {
        api_addr: server.addr,
        trial: true,
        soak_reports: Some(counts.clone()),
        ..Default::default()
    });
    server.finish();
    for n in counts.iter() {
        assert_eq!(n.completed.load(Ordering::Relaxed), 4);
        assert!(n.submitted.load(Ordering::Relaxed) >= 7);
        assert_eq!(n.imu_enabled_reports.load(Ordering::Relaxed), 4);
        assert_eq!(n.gyro.lock().unwrap().samples, 4);
    }
    let left = counts[0].gyro.lock().unwrap();
    assert_eq!(left.nonzero, 0);
    let right = counts[1].gyro.lock().unwrap();
    assert_eq!(right.nonzero, 4);
    assert_eq!(right.last, Some([4660, -32768, -32767]));
}

fn check_pair(config: ViiperConfig) {
    run_pair(config, 0);
}

#[test]
#[ignore = "real-time comparison run separately in CI"]
fn dual_interrupt_clock_comparison() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut old = tokio::time::interval(Duration::from_micros(2500));
        old.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let t = std::time::Instant::now();
        let mut n = 0;
        while t.elapsed() < Duration::from_secs(2) {
            old.tick().await;
            n += 1;
        }
        println!(
            "RC18 Tokio tick baseline {:.1} Hz",
            n as f64 / t.elapsed().as_secs_f64()
        );
    });
    let server = Server::start();
    let counts: Arc<[jc2_output::HidMeter; 2]> = Arc::new(Default::default());
    run_pair(
        ViiperConfig {
            api_addr: server.addr,
            trial: true,
            soak_reports: Some(counts.clone()),
            ..Default::default()
        },
        800,
    );
    server.finish();
    for m in counts.iter() {
        assert_eq!(m.completed.load(Ordering::Relaxed), 804);
        println!("HID telemetry {m:?}");
    }
}

fn run_pair(config: ViiperConfig, cycles: usize) {
    let soak = config.soak_reports.is_some();
    let motors = config.motors.clone();
    let ports = Ports::default();
    let events = Arc::new(Mutex::new(Vec::new()));
    let attacher = CapturePorts(
        MockAttacher {
            events: events.clone(),
            fail_device: None,
        },
        ports.clone(),
    );
    let mut sink = ViiperSink::connect_with_attacher(config, Box::new(attacher)).unwrap();
    let imports = ports.lock().unwrap().clone();
    assert_eq!(imports.len(), 4);
    let mut pads = [1u8, 2].map(|kind| {
        let (addr, bus) = &imports[kind as usize + 1];
        let mut pad = LoopbackPad::open(*addr, bus, 5 + kind);
        pad.submit(1, None, &[0x80, 1]);
        let status = pad.submit(1, Some(0x81), &[]);
        assert_eq!(&status[1..4], &[1, 0, kind]);
        let mut cmd = [0; 16];
        cmd[0] = 1;
        cmd[10] = 2;
        pad.submit(1, None, &cmd);
        let info = pad.submit(1, Some(0x21), &[]);
        assert_eq!(info[17], kind);
        assert!(info[19..25].iter().rev().eq(&status[4..10]));
        cmd[10..].copy_from_slice(&[0x10, 0x20, 0x60, 0, 0, 24]);
        pad.submit(1, None, &cmd);
        let spi = pad.submit(1, Some(0x21), &[]);
        assert_eq!(&spi[13..20], &[0x90, 0x10, 0x20, 0x60, 0, 0, 24]);
        assert_eq!(&spi[26..28], &16384i16.to_le_bytes());
        assert_eq!(&spi[38..40], &15335i16.to_le_bytes());
        cmd[10..12].copy_from_slice(&[0x40, 1]);
        pad.submit(1, None, &cmd);
        assert_eq!(pad.submit(1, Some(0x21), &[])[13], 0x80);
        pad
    });
    sink.send(&mixed_gamepad()).unwrap();
    if soak {
        pads[0].submit(1, None, &[0x10, 0, 0, 0x81, 0x40, 0x60, 0, 1, 0x40, 0x40]);
        assert_eq!(motors[0].counts()[1], 1);
        assert_eq!(motors[1].counts()[1], 0);
    }
    pads[0].wait_for(0x30, |r| r[5] == 0x82);
    let l = pads[0].submit(1, Some(0x30), &[]);
    let r = pads[1].submit(1, Some(0x30), &[]);
    assert_eq!(&l[3..12], &[0, 0, 0x82, 0, 240, 255, 0, 8, 128]);
    assert_eq!(&r[3..12], &[8, 16, 0, 0, 8, 128, 35, 1, 128]);
    assert_eq!(&l[13..49], &[0; 36]);
    for frame in r[13..49].as_chunks::<12>().0 {
        assert_eq!(
            frame.as_slice(),
            [4096i16, -1, 0, 4660, -32768, -32767]
                .map(i16::to_le_bytes)
                .concat()
        );
    }
    if soak {
        // Endpoint zero GET_REPORT and handshake responses must not enter the interrupt rate.
        for pad in &mut pads {
            for _ in 0..3 {
                pad.submit(1, Some(0x30), &[]);
            }
        }
    }
    if cycles > 0 {
        std::thread::scope(|scope| {
            for (i, pad) in pads.iter_mut().enumerate() {
                scope.spawn(move || {
                    let start = std::time::Instant::now();
                    for _ in 0..cycles {
                        pad.submit(1, Some(0x30), &[]);
                    }
                    let hz = cycles as f64 / start.elapsed().as_secs_f64();
                    println!("RC19 loopback pad {i}: {hz:.1} Hz");
                    assert!(
                        (200.0..=425.0).contains(&hz),
                        "gross interrupt pacing regression {hz}"
                    );
                });
            }
        });
    }
    sink.neutralize().unwrap();
    for pad in &mut pads {
        let n = pad.wait_for(0x30, |r| r[3..6] == [0; 3]);
        assert_eq!(&n[6..12], &[0, 8, 128, 0, 8, 128]);
        assert_eq!(&n[13..49], &[0; 36]);
    }
    sink.close().unwrap();
    let log = events.lock().unwrap();
    assert_eq!(log.len(), 8);
    for (i, (_, bus)) in imports.iter().enumerate() {
        assert_eq!(log[7 - i], Observed::Detach(bus.clone()));
    }
}

// Minimal userspace USB/IP host. This test opens only our synthetic server's
// loopback endpoint and never imports a device into an OS controller.
struct LoopbackPad {
    stream: TcpStream,
    sequence: u32,
    device: u32,
}

impl LoopbackPad {
    fn open(endpoint: SocketAddr, bus: &str, pid: u8) -> Self {
        assert!(endpoint.ip().is_loopback() && bus.len() < 32);
        let deadline = Duration::from_secs(2);
        let mut stream = TcpStream::connect_timeout(&endpoint, deadline).unwrap();
        stream.set_read_timeout(Some(deadline)).unwrap();
        stream.set_write_timeout(Some(deadline)).unwrap();
        let mut request = [0; 40];
        request[..4].copy_from_slice(&[1, 0x11, 0x80, 3]); // OP_REQ_IMPORT
        request[8..8 + bus.len()].copy_from_slice(bus.as_bytes());
        stream.write_all(&request).unwrap();
        let mut response = [0; 320];
        stream.read_exact(&mut response).unwrap();
        assert_eq!(&response[..8], &[1, 0x11, 0, 3, 0, 0, 0, 0]);
        assert_eq!(&response[308..312], &[5, 0x7e, 0x20, pid]); // USB identity
        let bus_num = u32::from_be_bytes(response[296..300].try_into().unwrap());
        let dev_num = u32::from_be_bytes(response[300..304].try_into().unwrap());
        Self {
            stream,
            sequence: 0,
            device: bus_num << 16 | dev_num,
        }
    }

    fn submit(&mut self, ep: u32, input: Option<u8>, payload: &[u8]) -> [u8; 64] {
        self.sequence += 1;
        let mut header = [0; 48];
        let length = if input.is_some() {
            64
        } else {
            payload.len() as u32
        };
        for (i, field) in [
            1,
            self.sequence,
            self.device,
            u32::from(input.is_some()),
            ep,
            0,
            length,
        ]
        .into_iter()
        .enumerate()
        {
            header[4 * i..4 * i + 4].copy_from_slice(&field.to_be_bytes());
        }
        if let Some(report) = input {
            header[40..].copy_from_slice(&[0xa1, 1, report, 1, 0, 0, 64, 0]); // HID GET_REPORT
        }
        self.stream.write_all(&header).unwrap();
        self.stream.write_all(payload).unwrap();
        let mut reply = [0; 48];
        self.stream.read_exact(&mut reply).unwrap();
        assert_eq!(&reply[..4], &3u32.to_be_bytes()); // RET_SUBMIT
        assert_eq!(&reply[4..8], &self.sequence.to_be_bytes());
        assert_eq!(&reply[20..24], &[0; 4]);
        assert_eq!(&reply[24..28], &length.to_be_bytes());
        let mut data = [0; 64];
        if let Some(report) = input {
            self.stream.read_exact(&mut data).unwrap();
            assert_eq!(data[0], report);
        }
        data
    }

    fn wait_for(&mut self, id: u8, ready: impl Fn(&[u8; 64]) -> bool) -> [u8; 64] {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let report = self.submit(0, Some(id), &[]);
            if ready(&report) {
                return report;
            }
            assert!(std::time::Instant::now() < deadline, "missing HID update");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
