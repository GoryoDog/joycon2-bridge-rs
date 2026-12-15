//! Per-user, authenticated, loopback-only control. Input data never travels
//! through this UI channel; the runtime owns acquisition and output independently.
use crate::{runtime::EngineSnapshot, storage};
use jc2_core::{ControllerId, MappingSettings, OperatingMode};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const MAX_MESSAGE: u64 = 65_536;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum EngineCommand {
    Status,
    Stop,
    SetMode { mode: OperatingMode },
    UpdateMapping { settings: MappingSettings },
    CalibrateGyro { controller_id: ControllerId },
    CalibrateMagnetic { controller_id: ControllerId },
    ClearCalibration { controller_id: ControllerId },
    SetRecording { enabled: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    pub message: Option<String>,
    pub snapshot: Option<EngineSnapshot>,
}
impl Reply {
    pub fn accepted() -> Self {
        Self {
            ok: true,
            message: None,
            snapshot: None,
        }
    }
    pub fn error(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: Some(error.into()),
            snapshot: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    body: EngineCommand,
}

#[derive(Serialize, Deserialize)]
pub struct Endpoint {
    pub schema_version: u32,
    pub address: SocketAddr,
    pub token: String,
    pub process_id: u32,
}

pub struct Message {
    pub command: EngineCommand,
    pub reply: mpsc::Sender<Reply>,
}

pub struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathBuf,
    token: String,
}

impl Server {
    pub fn start(
        directory: &Path,
        snapshot: Arc<Mutex<EngineSnapshot>>,
        commands: mpsc::Sender<Message>,
    ) -> Result<Self, String> {
        storage::ensure_private_directory(directory).map_err(|e| e.to_string())?;
        let listener =
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let token = rand::rng()
            .random::<[u8; 32]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let path = directory.join("engine.json");
        storage::write_json(
            &path,
            &Endpoint {
                schema_version: 1,
                address: listener.local_addr().map_err(|e| e.to_string())?,
                token: token.clone(),
                process_id: std::process::id(),
            },
        )?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let secret = token.clone();
        let thread = thread::Builder::new()
            .name("jc2-local-control".into())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, peer)) if peer.ip().is_loopback() => {
                            let response = handle(&mut stream, &secret, &snapshot, &commands);
                            if let Ok(data) = serde_json::to_vec(&response) {
                                let _ = stream.write_all(&data);
                                let _ = stream.write_all(b"\n");
                            }
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            thread: Some(thread),
            path,
            token,
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if storage::read_json::<Endpoint>(&self.path).is_ok_and(|e| e.token == self.token) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn token_matches(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |v, (x, y)| v | (x ^ y)) == 0
}

fn handle(
    stream: &mut TcpStream,
    token: &str,
    snapshot: &Arc<Mutex<EngineSnapshot>>,
    commands: &mpsc::Sender<Message>,
) -> Reply {
    // Winsock accepts can inherit the nonblocking listener mode. This handler
    // performs bounded blocking IO, including requests split across TCP reads.
    if stream
        .set_nonblocking(false)
        .and_then(|_| stream.set_read_timeout(Some(Duration::from_millis(300))))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_millis(300))))
        .is_err()
    {
        return Reply::error("could not configure the local control connection");
    }
    let mut data = String::new();
    if BufReader::new(stream.take(MAX_MESSAGE + 1))
        .read_line(&mut data)
        .is_err()
        || data.len() as u64 > MAX_MESSAGE
    {
        return Reply::error("invalid or oversized request");
    }
    let request: Request = match serde_json::from_str(&data) {
        Ok(r) => r,
        Err(_) => return Reply::error("invalid request"),
    };
    if !token_matches(&request.token, token) {
        return Reply::error("authentication failed");
    }
    if matches!(request.body, EngineCommand::Status) {
        return match snapshot.lock() {
            Ok(s) => Reply {
                ok: true,
                message: None,
                snapshot: Some(s.clone()),
            },
            Err(_) => Reply::error("engine state unavailable"),
        };
    }
    let (send, receive) = mpsc::channel();
    if commands
        .send(Message {
            command: request.body,
            reply: send,
        })
        .is_err()
    {
        return Reply::error("engine stopped");
    }
    receive
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|_| Reply::error("engine response timed out"))
}

pub fn request(directory: &Path, body: EngineCommand) -> Result<Reply, String> {
    let endpoint: Endpoint = storage::read_json(&directory.join("engine.json"))?;
    if endpoint.schema_version != 1 || !endpoint.address.ip().is_loopback() {
        return Err("invalid local engine endpoint".into());
    }
    let mut stream = TcpStream::connect_timeout(&endpoint.address, Duration::from_millis(500))
        .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .map_err(|e| e.to_string())?;
    let request = Request {
        token: endpoint.token,
        body,
    };
    stream
        .write_all(&serde_json::to_vec(&request).map_err(|e| e.to_string())?)
        .and_then(|_| stream.write_all(b"\n"))
        .map_err(|e| e.to_string())?;
    let mut data = String::new();
    BufReader::new(stream.take(MAX_MESSAGE + 1))
        .read_line(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_MESSAGE {
        return Err("oversized engine response".into());
    }
    serde_json::from_str(&data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_control_request_survives_inherited_nonblocking_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (ready, accepted) = mpsc::channel();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // Model Winsock's inheritance on every test platform.
            stream.set_nonblocking(true).unwrap();
            let snapshot = Arc::new(Mutex::new(EngineSnapshot::new(true)));
            let (commands, _requests) = mpsc::channel();
            ready.send(()).unwrap();
            handle(&mut stream, "unit-test", &snapshot, &commands)
        });
        let mut client = TcpStream::connect(address).unwrap();
        accepted.recv_timeout(Duration::from_secs(1)).unwrap();
        client.write_all(b"{\"token\":\"unit-").unwrap();
        thread::sleep(Duration::from_millis(20));
        let _ = client.write_all(b"test\",\"body\":{\"command\":\"status\"}}\n");
        let reply = worker.join().unwrap();
        assert!(
            reply.ok,
            "fragmented status request failed: {:?}",
            reply.message
        );
        assert!(reply.snapshot.unwrap().mock);
    }
    #[test]
    fn authenticated_status_survives_client_disconnect_and_rejects_wrong_token() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, _rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(EngineSnapshot::new(true)));
        let server = Server::start(dir.path(), state, sender).unwrap();
        assert!(request(dir.path(), EngineCommand::Status).unwrap().ok);
        assert!(
            request(dir.path(), EngineCommand::Status)
                .unwrap()
                .snapshot
                .unwrap()
                .mock
        );
        let mut endpoint: Endpoint = storage::read_json(&dir.path().join("engine.json")).unwrap();
        endpoint.token = "wrong".into();
        storage::write_json(&dir.path().join("engine.json"), &endpoint).unwrap();
        assert!(!request(dir.path(), EngineCommand::Status).unwrap().ok);
        drop(server);
    }
}
