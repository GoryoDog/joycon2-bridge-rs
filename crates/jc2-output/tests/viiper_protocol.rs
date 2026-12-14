use jc2_core::OutputEvent;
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
    Mouse(Vec<u8>),
    Attach(String),
    Detach(String),
}

struct MockAttacher {
    events: Arc<Mutex<Vec<Observed>>>,
    fail_mouse: bool,
}
impl UsbIpAttacher for MockAttacher {
    fn attach(&mut self, endpoint: SocketAddr, bus_id: &str) -> Result<Attachment> {
        assert!(endpoint.ip().is_loopback());
        if self.fail_mouse && bus_id == "7-2" {
            return Err(OutputError::Protocol(
                "synthetic second-device attach failure".into(),
            ));
        }
        self.events
            .lock()
            .unwrap()
            .push(Observed::Attach(bus_id.into()));
        Ok(Attachment {
            controller_instance_id: "SYNTHETIC-OWNED-CONTROLLER".into(),
            bus_id: bus_id.into(),
            port: if bus_id == "7-1" { 1 } else { 2 },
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
        request if request.starts_with("bus/7/add ") => {
            let data: serde_json::Value = serde_json::from_str(&request[10..]).unwrap();
            let kind = data["type"].as_str().unwrap();
            assert!(kind == "keyboard" || kind == "mouse");
            // No physical-device identity spoofing is requested.
            assert!(data.get("idVendor").is_none());
            assert!(data.get("idProduct").is_none());
            let response = serde_json::json!({"busId":7,"devId":if kind == "keyboard" {"1"} else {"2"},"vid":"2e8a","pid":"0011","type":kind,"deviceSpecific":{}});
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
        fail_mouse: false,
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
            Observed::Detach("7-2".into()),
            Observed::Detach("7-1".into())
        ]
    );
    assert!(events.contains(&Observed::Command("bus/remove 7".into())));
}

#[test]
fn partial_connect_failure_releases_first_attachment_and_owned_bus() {
    let server = Server::start();
    let attacher = MockAttacher {
        events: server.events.clone(),
        fail_mouse: true,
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
    assert!(events.contains(&Observed::Detach("7-1".into())));
    assert!(!events.contains(&Observed::Detach("7-2".into())));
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
            fail_mouse: false,
        }),
    );
    assert!(matches!(result, Err(OutputError::Timeout("VIIPER ping"))));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(events.lock().unwrap().is_empty());
    server.join().unwrap();
}
