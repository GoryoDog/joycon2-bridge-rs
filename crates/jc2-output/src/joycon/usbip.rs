//! Minimal USB/IP 1.1.1 import endpoints, each dedicated to one owned device.
//! No device list, remote listeners, physical forwarding, or persistent writes.
use super::clock::{self, Clock};
use super::{Hid, Sample, Samples};
use crate::{OutputError, Result};
use jc2_core::{GamepadState, Side};
use std::sync::atomic::Ordering::Relaxed;
use std::{
    collections::VecDeque,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};

const SIDES: [Side; 2] = [Side::Left, Side::Right];
type Shared = Arc<Mutex<Samples>>;
pub(crate) struct Pair {
    pub endpoints: [(SocketAddr, String); 2],
    samples: [Shared; 2],
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

type Counts = Arc<[crate::HidMeter; 2]>;
fn period(trial: bool, soak: bool) -> Duration {
    Duration::from_micros(if soak {
        2500
    } else if trial {
        5000
    } else {
        8000
    })
}
#[test]
fn common_soak_clock_is_opt_in() {
    assert_eq!(
        [
            period(false, false),
            period(true, false),
            period(true, true)
        ]
        .map(|v| v.as_micros()),
        [8000, 5000, 2500]
    );
}
impl Pair {
    pub fn start(
        bus: u32,
        trial: bool,
        counts: Option<Counts>,
        motors: jc2_core::feedback::Motors,
    ) -> Result<Self> {
        if bus == 0 || bus > 65535 {
            return Err(OutputError::Protocol("invalid virtual bus".into()));
        }
        let bind = || -> io::Result<_> {
            let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
            socket.set_nonblocking(true)?;
            Ok(socket)
        };
        let listeners = [bind()?, bind()?];
        let endpoints = [
            (listeners[0].local_addr()?, format!("{bus}-3")),
            (listeners[1].local_addr()?, format!("{bus}-4")),
        ];
        let samples = SIDES.map(|s| Arc::new(Mutex::new(Samples::new(s))));
        let [left, right] = samples.clone();
        let [l, r] = listeners;
        let [lm, rm] = motors;
        let pulse = counts
            .as_ref()
            .map(|_| clock::start(period(true, true)))
            .transpose()?;
        let (stop, rx) = oneshot::channel();
        let (ready, started) = std::sync::mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("jc2-hid-pair".into())
            .spawn(move || {
                // Create and drop the runtime on its own thread, including
                // bind/registration failures during asynchronous setup.
                let prepare = || -> io::Result<_> {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let (l, r) = {
                        let _enter = rt.enter();
                        (TcpListener::from_std(l)?, TcpListener::from_std(r)?)
                    };
                    Ok((rt, l, r))
                };
                match prepare() {
                    Err(e) => {
                        let _ = ready.send(Err(e));
                    }
                    Ok((rt, l, r)) => rt.block_on(async {
                        let _ = ready.send(Ok(()));
                        // Each host closes independently during reverse detach.
                        let pair = async {
                            tokio::join!(
                                serve(
                                    l,
                                    Side::Left,
                                    bus,
                                    3,
                                    left,
                                    (trial, counts.as_ref(), pulse.clone()),
                                    lm
                                ),
                                serve(
                                    r,
                                    Side::Right,
                                    bus,
                                    4,
                                    right,
                                    (trial, counts.as_ref(), pulse),
                                    rm
                                )
                            );
                        };
                        tokio::select! { _=rx=>{}, _=pair=>{} }
                    }),
                }
            })?;
        started.recv().map_err(|_| OutputError::Closed)??;
        Ok(Self {
            endpoints,
            samples,
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    pub fn publish(&self, pad: &GamepadState, reset: bool) -> Result<()> {
        if self.worker.as_ref().is_none_or(|w| w.is_finished()) {
            return Err(OutputError::Closed);
        }
        if pad.left.iter().chain(&pad.right).any(|&v| v > 4095) {
            return Err(OutputError::InvalidConfig("invalid Joy-Con stick".into()));
        }
        for (side, queue) in SIDES.into_iter().zip(&self.samples) {
            let mut q = queue.lock().map_err(|_| OutputError::Closed)?;
            if q.closed {
                return Err(OutputError::Closed);
            }
            if !q.update(Sample::encode(side, pad), reset) {
                return Err(OutputError::Busy);
            }
        }
        Ok(())
    }
}
impl Drop for Pair {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

async fn serve(
    listener: TcpListener,
    side: Side,
    bus: u32,
    dev: u32,
    samples: Shared,
    timing: (bool, Option<&Counts>, Option<clock::Pulse>),
    motor: Arc<jc2_core::feedback::Motor>,
) {
    let (trial, counts, pulse) = timing;
    while let Ok((mut s, peer)) = listener.accept().await {
        if !peer.ip().is_loopback() {
            continue;
        }
        let _ = s.set_nodelay(true);
        let mut h = Hid::new(side);
        h.motor = Some(motor.clone());
        if matches!(
            tokio::time::timeout(Duration::from_secs(3), import(&mut s, &h, bus, dev)).await,
            Ok(Ok(()))
        ) {
            let _ = exchange(s, &mut h, &samples, (bus << 16) | dev, trial, counts, pulse).await;
            break;
        }
    }
    motor.reset();
    if let Ok(mut state) = samples.lock() {
        state.closed = true;
    }
}

async fn import(s: &mut TcpStream, h: &Hid, bus: u32, dev: u32) -> io::Result<()> {
    let mut req = [0; 40];
    s.read_exact(&mut req).await?;
    let id = format!("{bus}-{dev}");
    let mut expected = [0; 40];
    expected[..4].copy_from_slice(&[1, 17, 128, 3]);
    expected[8..8 + id.len()].copy_from_slice(id.as_bytes());
    if req != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut resp = [0; 320];
    resp[..4].copy_from_slice(&[1, 17, 0, 3]);
    let path = format!("/sys/devices/virtual/usb/{id}");
    resp[8..8 + path.len()].copy_from_slice(path.as_bytes());
    resp[264..296].copy_from_slice(&req[8..]);
    resp[296..300].copy_from_slice(&bus.to_be_bytes());
    resp[300..304].copy_from_slice(&dev.to_be_bytes());
    resp[307] = 2; // USB full-speed
    resp[308..].copy_from_slice(&[5, 0x7e, 0x20, 5 + h.kind(), 2, 0, 0, 0, 0, 1, 1, 1]);
    s.write_all(&resp).await
}

fn report_descriptor() -> Vec<u8> {
    // Game Pad application collection with vendor data reports.
    let mut b = vec![
        5, 1, 9, 5, 0xa1, 1, 0x06, 0, 0xff, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x95, 63,
    ];
    for id in [0x30, 0x21, 0x81] {
        b.extend([0x85, id, 9, id, 0x81, 2]);
    }
    for id in [0x01, 0x10, 0x80] {
        b.extend([0x85, id, 9, id, 0x91, 2]);
    }
    b.push(0xc0);
    b
}
fn string(value: &str) -> Vec<u8> {
    let mut b = vec![0, 3];
    b.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
    b[0] = b.len() as u8;
    b
}

fn descriptor(h: &Hid, kind: u8, index: u8, soak: bool) -> Option<Vec<u8>> {
    let hid = [
        9,
        0x21,
        0x11,
        1,
        0,
        1,
        0x22,
        report_descriptor().len() as u8,
        0,
    ];
    Some(match (kind, index) {
        (1, 0) => vec![
            18,
            1,
            0,
            2,
            0,
            0,
            0,
            64,
            0x7e,
            5,
            5 + h.kind(),
            0x20,
            0,
            2,
            1,
            2,
            3,
            1,
        ],
        (2, 0) => {
            let mut d = vec![9, 2, 41, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 3, 0, 0, 0];
            d.extend(hid);
            d.extend([
                7,
                5,
                0x81,
                3,
                64,
                0,
                if soak { 2 } else { 4 },
                7,
                5,
                1,
                3,
                64,
                0,
                4,
            ]);
            d
        }
        (3, 0) => vec![4, 3, 9, 4],
        (3, 1) => string("Joy-Con 2 Bridge"),
        (3, 2) => string(if h.side == Side::Left {
            "Joy-Con (L)"
        } else {
            "Joy-Con (R)"
        }),
        (3, 3) => string(&format!("024A4332100{}", h.kind())),
        (0x21, 0) => hid.to_vec(),
        (0x22, 0) => report_descriptor(),
        _ => return None,
    })
}

fn control(
    h: &mut Hid,
    setup: &[u8],
    out: &[u8],
    sample: Sample,
    timer: u8,
    soak: bool,
) -> Option<Vec<u8>> {
    let mut data = match (setup[0], setup[1]) {
        (0x80 | 0x81, 6) => descriptor(h, setup[3], setup[2], soak)?,
        (0x80..=0x82, 0) => vec![0; 2],
        (0x80, 8) | (0xa1, 3) => vec![1],
        (0x81, 10) | (0xa1, 2) => vec![0],
        (0x00..=0x02, 1 | 3 | 5 | 9 | 11) | (0x21, 10 | 11) => vec![],
        (0xa1, 1) if matches!(setup[2], 0x30 | 0) => h.input(sample, timer).to_vec(),
        (0x21, 9) => {
            h.output(out, sample, timer);
            vec![]
        }
        _ => return None,
    };
    data.truncate(u16::from_le_bytes([setup[6], setup[7]]) as usize);
    Some(data)
}

fn word(header: &[u8; 48], pos: usize) -> u32 {
    u32::from_be_bytes(header[pos..pos + 4].try_into().unwrap())
}
async fn reply(
    w: &mut tokio::net::tcp::OwnedWriteHalf,
    op: u32,
    seq: u32,
    status: i32,
    len: usize,
    data: &[u8],
) -> io::Result<()> {
    let mut response = vec![0; 48];
    response[..4].copy_from_slice(&op.to_be_bytes());
    response[4..8].copy_from_slice(&seq.to_be_bytes());
    response[20..24].copy_from_slice(&status.to_be_bytes());
    response[24..28].copy_from_slice(&(len as u32).to_be_bytes());
    response.extend(data);
    w.write_all(&response).await
}

async fn exchange(
    s: TcpStream,
    h: &mut Hid,
    samples: &Shared,
    devid: u32,
    trial: bool,
    counts: Option<&Counts>,
    pulse: Option<clock::Pulse>,
) -> io::Result<()> {
    let (mut r, mut w) = s.into_split();
    let start = Instant::now();
    let timer = || (start.elapsed().as_millis() / 5) as u8;
    let mut queue: VecDeque<(u32, usize)> = VecDeque::new();
    let meter = counts.map(|v| &v[usize::from(devid & 0xffff == 4)]);
    let mut clock = Clock::new(pulse, period(trial, meter.is_some()));
    let mut last = None;
    loop {
        let mut header = [0; 48];
        {
            // Retain the in-progress read across ticks and fragmented headers.
            let read = r.read_exact(&mut header);
            tokio::pin!(read);
            loop {
                tokio::select! {
                    result=&mut read=>{result?;break}
                    step=clock.tick(), if meter.is_some() || !queue.is_empty()=>{
                        let missed=step?;
                        if let Some(m)=meter {
                            m.missed.fetch_add(missed,Relaxed);
                            m.ticks.fetch_add(1,Relaxed);
                            if queue.is_empty(){
                                m.idle.fetch_add(1,Relaxed);
                                continue;
                            }
                        }
                        let (seq,len)=queue.pop_front().unwrap();
                        let input=h.replies.is_empty();let data=h.replies.pop_front().unwrap_or_else(||h.input(samples.lock().unwrap().next(),timer()));
                        let n=len.min(data.len());
                        reply(&mut w,3,seq,0,n,&data[..n]).await?;
                        if input && n==data.len() && let Some(m)=meter{
                           // All three IMU frames have the same sample. Read the serialized
                           // gyro after a full successful interrupt reply, including IMU-off zeros.
                           m.gyro.lock().unwrap().record(std::array::from_fn(|axis|{
                               let i=19+axis*2;
                               i16::from_le_bytes([data[i],data[i+1]])
                           }));
                           if h.imu { m.imu_enabled_reports.fetch_add(1,Relaxed); }
                           m.completed.fetch_add(1,Relaxed);
                           let now=Instant::now();
                           if let Some(prev)=last.replace(now){
                               m.max_gap_us.fetch_max(now.duration_since(prev).as_micros() as u64,Relaxed);
                           }
                        }
                    }
                }
            }
        }
        let seq = word(&header, 4);
        if word(&header, 0) == 2 {
            let target = word(&header, 20);
            let old = queue.len();
            queue.retain(|(n, _)| *n != target);
            reply(
                &mut w,
                4,
                seq,
                if queue.len() == old { 0 } else { -104 },
                0,
                &[],
            )
            .await?;
            continue;
        }
        let dir = word(&header, 12);
        let ep = word(&header, 16);
        let len = word(&header, 24) as usize;
        if word(&header, 0) != 1
            || word(&header, 8) != devid
            || dir > 1
            || len > 65536
            || !matches!(word(&header, 32), 0 | u32::MAX)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if ep == 1 && dir == 1 {
            if queue.len() >= 64 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if let Some(m) = meter {
                m.submitted.fetch_add(1, Relaxed);
            }
            queue.push_back((seq, len));
            continue;
        }
        let mut out = vec![0; if dir == 0 { len } else { 0 }];
        if !out.is_empty() {
            r.read_exact(&mut out).await?;
        }
        let sample = samples.lock().unwrap().latest;
        let data = match ep {
            0 => control(h, &header[40..], &out, sample, timer(), counts.is_some()),
            1 => {
                h.output(&out, sample, timer());
                Some(vec![])
            }
            _ => None,
        };
        if let Some(mut data) = data {
            data.truncate(if dir == 1 { len } else { 0 });
            reply(
                &mut w,
                3,
                seq,
                0,
                if dir == 1 { data.len() } else { len },
                &data,
            )
            .await?;
        } else {
            reply(&mut w, 3, seq, -32, 0, &[]).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_hid_descriptors_expose_the_same_sized_reports_and_unique_serials() {
        let [left, right] = SIDES.map(Hid::new);
        assert_ne!(
            descriptor(&left, 3, 3, false),
            descriptor(&right, 3, 3, false)
        );
        for h in [left, right] {
            let device = descriptor(&h, 1, 0, false).unwrap();
            assert_eq!(&device[8..12], &[0x7e, 5, 5 + h.kind(), 0x20]);
            let cfg = descriptor(&h, 2, 0, false).unwrap();
            assert_eq!(cfg[2] as usize, cfg.len());
            assert_eq!(cfg[33], 4);
            let mut fast = descriptor(&h, 2, 0, true).unwrap();
            assert_eq!(fast[33], 2);
            fast[33] = 4;
            assert_eq!(fast, cfg);
            assert_eq!(cfg[25] as usize, report_descriptor().len());
            for id in [0x30, 0x21, 0x81, 0x01, 0x10, 0x80] {
                assert!(report_descriptor().windows(2).any(|p| p == [0x85, id]));
            }
            assert_eq!((cfg[29], cfg[36]), (0x81, 1));
        }
    }
}
