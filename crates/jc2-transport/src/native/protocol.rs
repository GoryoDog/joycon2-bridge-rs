//! Isolated protocol experiment. Only this task consumes the notification listener.
use super::*;
use serde_json::{Value, json};
use std::sync::Mutex;
use tokio::time::{Instant, sleep_until, timeout};

pub(super) type Log = Mutex<Vec<Value>>;
pub(super) fn record(log: &Log, row: Value) {
    log.lock().unwrap().push(row);
}

// Keep monotonic times even if a later GATT operation fails. Never serialize an address.
pub(super) fn stage(log: &Log, name: &str, mut details: Value) {
    let mut rows = log.lock().unwrap();
    if rows.iter().any(|row| row["wake_stage"] == name) {
        return;
    }
    details["wake_stage"] = json!(name);
    details["at_us"] = json!(host_micros());
    rows.push(details);
}
pub(super) fn input(log: &Log, k: usize, len: usize) {
    match (k, len) {
        (0, 63) => stage(log, "first_side", json!({"bytes":len})),
        (1, 60 | 63) => stage(log, "first_05", json!({"bytes":len})),
        _ => {}
    }
}
pub(super) async fn wake_only<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    side: &Characteristic<[u8]>,
    log: &Log,
) -> Result<(), TransportError> {
    ccc(client, side, true, log).await?;
    timeout(Duration::from_secs(3), async {
        loop {
            let n = listener.next().await;
            if n.is_indication() {
                client.confirm_indication().await.map_err(ble)?;
            }
            if n.handle() == side.handle && n.as_ref().len() == 63 {
                input(log, 0, 63);
                record(log, json!({"completed":true}));
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| TransportError::Timeout("waiting for first native input"))?
}

#[derive(Default)]
struct Window {
    first: [Option<u64>; 2],
    last: [Option<u64>; 2],
    gap: [u64; 2],
    // First second is settling. Subsequent three seconds must each contain
    // advancing frames from both sources, not merely a handover.
    counts: [[usize; 2]; 4],
    changes: [[usize; 2]; 4],
    previous: [Option<u32>; 2],
    invalid: [usize; 2],
    native_missing: u64,
    native_repeated: u64,
    bins: [u32; 2],
    mag: usize,
    mag_changes: usize,
    prev_mag: Option<[u8; 6]>,
}

impl Window {
    fn push(&mut self, us: u64, kind: usize, bytes: &[u8]) {
        let sec = (us / 1_000_000) as usize;
        if sec >= 4 {
            return;
        }
        if bytes.len() != 63 && !(kind == 1 && bytes.len() == 60) {
            self.invalid[kind] += 1;
            return;
        }
        self.first[kind].get_or_insert(us);
        if let Some(t) = self.last[kind].replace(us) {
            self.gap[kind] = self.gap[kind].max(us - t);
        }
        self.counts[sec][kind] += 1;
        let counter = if kind == 0 {
            bytes[0] as u32
        } else {
            u32::from_le_bytes(bytes[..4].try_into().unwrap())
        };
        if kind == 0
            && sec > 0
            && let Some(last) = self.previous[0]
        {
            match bytes[0].wrapping_sub(last as u8) {
                0 => self.native_repeated += 1,
                n => self.native_missing += u64::from(n - 1),
            }
        }
        if self.previous[kind]
            .replace(counter)
            .is_some_and(|v| v != counter)
        {
            self.changes[sec][kind] += 1;
            if sec > 0 {
                self.bins[kind] |= 1 << ((us - 1_000_000) / 100_000);
            }
        }
        if kind == 1 && sec > 0 {
            let xyz: [u8; 6] = bytes[25..31].try_into().unwrap();
            if xyz != [0; 6]
                && xyz
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs() < 32767)
            {
                self.mag += 1;
                if self.prev_mag.replace(xyz).is_some_and(|v| v != xyz) {
                    self.mag_changes += 1;
                }
            }
        }
    }
    fn live(&self, k: usize) -> bool {
        self.changes[1..].iter().all(|s| s[k] >= 2)
    }
    fn overlap(&self) -> bool {
        let shared = self.bins[0] & self.bins[1];
        self.live(0)
            && self.live(1)
            && (0..3).all(|s| ((shared >> (s * 10)) & 1023).count_ones() >= 2)
    }
    fn row(&self, name: &str) -> Value {
        json!({"phase":name,"native_missing_estimate":self.native_missing,"native_repeated":self.native_repeated,"counts":self.counts,"counter_changes":self.changes,
            "invalid":self.invalid,"first_us":self.first,"last_us":self.last,"max_gap_us":self.gap,
            "shared_100ms":(self.bins[0]&self.bins[1]).count_ones(),"overlap":self.overlap(),
            "valid_mag":self.mag,"mag_changes":self.mag_changes})
    }
}

async fn observe<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    handles: [u16; 2],
    first: &tokio::sync::Notify,
    log: &Log,
    name: &str,
) -> Result<Window, TransportError> {
    let epoch = host_micros();
    let start = Instant::now();
    let mut w = Window::default();
    let end = start + Duration::from_secs(4);
    loop {
        tokio::select! {biased;
            _=sleep_until(end)=>break,
            n=listener.next()=>{
                if n.is_indication(){client.confirm_indication().await.map_err(ble)?;}
                if let Some(k)=handles.iter().position(|h|*h==n.handle()){
                    if w.first[k].is_none(){input(log,k,n.as_ref().len());}
                    if k==0 && n.as_ref().len()==63 && w.first[0].is_none(){first.notify_one();}
                    w.push(start.elapsed().as_micros() as u64,k,n.as_ref());
                }
            }
        }
    }
    let mut row = w.row(name);
    row["start_us"] = json!(epoch);
    row["finish_us"] = json!(host_micros());
    record(log, row);
    Ok(w)
}

pub(super) async fn ccc(
    client: &Client<'_>,
    ch: &Characteristic<[u8]>,
    on: bool,
    log: &Log,
) -> Result<(), TransportError> {
    let h = ch.cccd_handle.ok_or_else(|| ble("missing CCCD"))?;
    let result = client
        .write_handle(h, &[u8::from(on), 0])
        .await
        .map_err(ble);
    record(
        log,
        json!({"cccd":h,"enable":on,"error":result.as_ref().err().map(ToString::to_string)}),
    );
    result
}

async fn subscription(client: &Client<'_>, ch: &Characteristic<[u8]>) -> Option<u16> {
    let mut buf = [0; 8];
    let n = client.read_handle(ch.cccd_handle?, &mut buf).await.ok()?;
    (n == 2).then(|| u16::from_le_bytes([buf[0], buf[1]]))
}

async fn read_rate(client: &Client<'_>, d: &Descriptor<[u8]>) -> Result<u16, TransportError> {
    let mut b = [0; 8];
    match client.read_descriptor(d, &mut b).await.map_err(ble)? {
        2 => Ok(u16::from_le_bytes([b[0], b[1]])),
        _ => Err(ble("unexpected descriptor length")),
    }
}

async fn reads(client: &Client<'_>, common: &Characteristic<[u8]>, log: &Log) {
    let mut prev = None;
    let mut previous_xyz = None;
    for n in 1..=3 {
        tokio::time::sleep(Duration::from_millis(450)).await;
        let mut b = [0; 128];
        let start = Instant::now();
        let result = timeout(
            Duration::from_millis(400),
            client.read_characteristic(common, &mut b),
        )
        .await;
        let (len, error) = match result {
            Ok(Ok(len)) => (len, None),
            Ok(Err(e)) => (0, Some(format!("{e:?}"))),
            Err(_) => (0, Some("timeout".into())),
        };
        let counter =
            matches!(len, 60 | 63).then(|| u32::from_le_bytes(b[..4].try_into().unwrap()));
        let xyz_changed = counter.and_then(|_| {
            let xyz: [u8; 6] = b[25..31].try_into().unwrap();
            previous_xyz.replace(xyz).map(|p| p != xyz)
        });
        let changed = counter.and_then(|v| prev.replace(v).map(|p| p != v));
        record(
            log,
            json!({"read":n,"elapsed_us":start.elapsed().as_micros() as u64,"len":len,"counter_changed":changed,"xyz_changed":xyz_changed,"error":error}),
        );
        if error
            .as_ref()
            .is_some_and(|x| x.contains("ReadNotPermitted") || x.contains("READ_NOT_PERMITTED"))
        {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    side: &Characteristic<[u8]>,
    common: &Characteristic<[u8]>,
    command: &Characteristic<[u8]>,
    responses: &[(u16, usize)],
    profile: &GattProfile,
    rate: &Descriptor<[u8]>,
    first: &tokio::sync::Notify,
    log: &Log,
    defaulted: bool,
    hz400: bool,
) -> Result<(), TransportError> {
    let handles = [side.handle, common.handle];
    record(
        log,
        json!({"handles":handles,"mode":profile.input_mode,"defaulted":defaulted,"flags":profile.feature_flags}),
    );
    let other = client
        .descriptor_by_uuid::<[u8], [u8]>(common, &gatt_uuid(&profile.report_rate_descriptor_uuid)?)
        .await;
    let original = read_rate(client, rate).await;
    let baseline = match &other {
        Ok(d) => read_rate(client, d).await,
        Err(e) => Err(ble(e)),
    };
    record(
        log,
        json!({"initial_side":original.as_ref().ok(),"initial_common":baseline.as_ref().ok(),"descriptor_error":baseline.as_ref().err().map(ToString::to_string)}),
    );
    let mut changed = false;
    let mut selected = false;
    let mut side_changed = false;
    macro_rules! sample {
        ($name:expr) => {
            observe(client, listener, handles, first, log, $name).await?
        };
    }
    let experiment = async {
        if original.is_ok() {
            side_changed = true;
            client
                .write_descriptor(rate, &profile.report_rate_value.to_le_bytes())
                .await
                .map_err(ble)?;
        }
        if hz400 {
            // Match the v30 native control before touching the common descriptor.
            ccc(client, common, false, log).await?;
            ccc(client, side, true, log).await?;
            sample!("native_400");
        }
        let mut independent = false;
        if let (Ok(d), Ok(before)) = (&other, &baseline) {
            let after = read_rate(client, d).await.ok();
            let actual = read_rate(client, rate).await.ok();
            independent = after == Some(*before)
                && *before != profile.report_rate_value
                && original.is_ok()
                && actual == Some(profile.report_rate_value);
            record(log, json!({"after_side_write":after,"side_rate":actual}));
        }
        // Reconnection may preserve a subscription. Establish a known starting state.
        ccc(client, side, false, log).await?;
        ccc(client, common, true, log).await?;
        sample!("common_only");
        ccc(client, side, true, log).await?;
        let forward = sample!("common_then_side");
        record(
            log,
            json!({"after":"common_then_side","cccd_values":[
            subscription(client,side).await,subscription(client,common).await]}),
        );
        if forward.overlap() {
            return Ok(());
        }
        ccc(client, common, false, log).await?;
        sample!("side_only");
        ccc(client, common, true, log).await?;
        let reverse = sample!("side_then_common");
        record(
            log,
            json!({"after":"side_then_common","cccd_values":[
            subscription(client,side).await,subscription(client,common).await]}),
        );
        if reverse.overlap() {
            return Ok(());
        }
        // Re-enable native last for comparison with the forward order.
        ccc(client, side, false, log).await?;
        ccc(client, side, true, log).await?;
        if independent && let Ok(d) = &other {
            let write = client
                .write_descriptor(d, &profile.report_rate_value.to_le_bytes())
                .await;
            changed = write.is_ok();
            record(
                log,
                json!({"common_rate_write":format!("{write:?}"),
                "common_rate":read_rate(client,d).await.ok(),
                "side_rate":read_rate(client,rate).await.ok()}),
            );
            if changed && sample!("both_rates").overlap() {
                return Ok(());
            }
        }
        let (w, ()) = tokio::join!(
            observe(client, listener, handles, first, log, "read_fallback"),
            reads(client, common, log)
        );
        if w?.overlap() {
            return Ok(());
        }
        let ack = transact(
            client,
            listener,
            command,
            responses,
            profile,
            &profile.select_for_calibration(true),
            1500,
        )
        .await;
        selected = !matches!(ack, Err(TransportError::CommandRejected { .. }));
        record(
            log,
            json!({"select":5,"error":ack.as_ref().err().map(ToString::to_string)}),
        );
        if ack.is_ok() {
            sample!("select_common");
        }
        Ok::<(), TransportError>(())
    }
    .await;
    // Always attempt all cleanup steps, even if a previous one failed.
    let mut ok = true;
    let mut descriptor_ok = true;
    if selected {
        let ack = transact(
            client,
            listener,
            command,
            responses,
            profile,
            &profile.select_for_calibration(false),
            1500,
        )
        .await;
        record(
            log,
            json!({"select":profile.input_mode,"error":ack.as_ref().err().map(ToString::to_string)}),
        );
        ok &= ack.is_ok();
    }
    ok &= ccc(client, common, false, log).await.is_ok();
    if changed && let (Ok(d), Ok(v)) = (&other, &baseline) {
        descriptor_ok &= client.write_descriptor(d, &v.to_le_bytes()).await.is_ok();
    }
    if side_changed && let Ok(v) = original {
        descriptor_ok &= client
            .write_descriptor(rate, &v.to_le_bytes())
            .await
            .is_ok();
        descriptor_ok &= read_rate(client, rate).await.ok() == Some(v);
    }
    if changed && let (Ok(d), Ok(v)) = (&other, &baseline) {
        descriptor_ok &= read_rate(client, d).await.ok() == Some(*v);
    }
    record(
        log,
        json!({"descriptor_restore_ok":descriptor_ok,"side_written":side_changed,"common_written":changed}),
    );
    ok &= descriptor_ok;
    ok &= ccc(client, side, true, log).await.is_ok();
    let restored = sample!("restore_side");
    ok &= restored.live(0) && !restored.live(1);
    record(
        log,
        json!({"restored":ok,"completed":experiment.is_ok()&&ok}),
    );
    experiment?;
    if !ok {
        return Err(ble("protocol restoration unconfirmed"));
    }
    Ok(())
}

#[test]
fn startup_bursts_and_repeated_frames_do_not_prove_overlap() {
    let mut w = Window::default();
    for i in 0..40 {
        let mut frame = [0; 63];
        frame[0] = i;
        w.push(i as u64 * 100_000, 0, &frame);
        w.push(
            i as u64 * 100_000,
            1,
            if i < 10 { &frame } else { &[0; 63] },
        );
    }
    assert!(!w.overlap());
    assert_eq!(w.counts[0], [10, 10]);
    assert_eq!(w.mag, 0);
}

#[test]
fn interleaved_counters_survive_wrap_and_invalid_lengths() {
    let mut w = Window::default();
    for i in 0..40u64 {
        let mut b = [0; 63];
        b[..4].copy_from_slice(&(u32::MAX - 20).wrapping_add(i as u32).to_le_bytes());
        b[25] = 1;
        w.push(i * 100_000, 0, &b);
        w.push(i * 100_000 + 500, 1, &b[..60]);
        w.push(i * 100_000 + 600, 1, &b[..31]);
    }
    assert!(w.overlap());
    assert_eq!(w.invalid, [0, 40]);
    assert_eq!(w.mag, 30);
    assert_eq!(w.mag_changes, 0);
    assert_eq!(w.row("test")["shared_100ms"], 30);
    w.bins[1] &= 1023;
    assert!(!w.overlap());
}

#[test]
fn first_input_requires_expected_length_and_is_recorded_once() {
    let log = Log::default();
    input(&log, 0, 60);
    input(&log, 1, 59);
    assert!(log.lock().unwrap().is_empty());
    input(&log, 1, 60);
    input(&log, 1, 63);
    input(&log, 0, 63);
    let rows = log.lock().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["wake_stage"], "first_05");
    assert_eq!(rows[0]["bytes"], 60);
    assert_eq!(rows[1]["wake_stage"], "first_side");
    assert!(rows[0]["at_us"].as_u64().unwrap() <= rows[1]["at_us"].as_u64().unwrap());
}

#[test]
fn native_rate_tracks_wrap_missing_and_duplicates_after_settling() {
    let mut w = Window::default();
    for (i, n) in [255u8, 0, 2, 2].into_iter().enumerate() {
        w.push(1_000_000 + i as u64 * 2500, 0, &[n; 63]);
    }
    assert_eq!((w.native_missing, w.native_repeated), (1, 1));
}
