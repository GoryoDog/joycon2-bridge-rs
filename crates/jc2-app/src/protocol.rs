//! Independent of the normal engine and its HID/output paths.
use crate::{runtime, storage};
use jc2_transport::{TransportEvent, trial::Probe};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, atomic::Ordering::SeqCst},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn verdict(rows: &[Value]) -> &'static str {
    let phase = |name: &str| rows.iter().find(|v| v["phase"] == name);
    if rows.iter().any(|v| v["overlap"] == true) {
        return "overlap_observed";
    }
    let only = |name: &str, index: usize| {
        phase(name).is_some_and(|r| {
            (1..4).all(|i| {
                r["counter_changes"][i][index].as_u64().unwrap_or(0) >= 2
                    && r["counts"][i][1 - index] == 0
            })
        })
    };
    if only("common_only", 1)
        && only("side_only", 0)
        && only("common_then_side", 0)
        && only("side_then_common", 1)
    {
        "last_subscription_pattern"
    } else if only("common_only", 1)
        && only("side_only", 0)
        && phase("common_then_side").is_some()
        && phase("side_then_common").is_some()
    {
        "no_sustained_overlap"
    } else {
        "inconclusive"
    }
}

pub fn run(path: &Path, dir: &Path) -> Result<(), String> {
    let _lock = storage::lock_idle_engine(dir)?;
    let config = storage::load_config(path)?;
    if config.mode != jc2_core::OperatingMode::BothControllers
        || config.controllers.len() != 2
        || config.controllers[0].side == config.controllers[1].side
    {
        return Err("Select Both controllers and configure a left and right pair".into());
    }
    let radios = [
        runtime::binding(&config, 0, false)?,
        runtime::binding(&config, 1, false)?,
    ];
    if radios[0].0.device_id == radios[1].0.device_id {
        return Err("Use two distinct UB500s".into());
    }
    for (b, _) in &radios {
        b.peer.hci_octets().map_err(|e| e.to_string())?;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis();
    let file = dir.join(format!("protocol-{stamp}.json"));
    let mut report =
        json!({"schema":1,"version":env!("CARGO_PKG_VERSION"),"completed":false,"radios":[]});
    storage::write_json(&file, &report)?;
    let mut jobs = vec![];
    for (b, mut options) in radios {
        let (tx, rx) = tokio::sync::mpsc::channel(128);
        let probe = Arc::new(Probe {
            protocol: Some(Default::default()),
            ..Default::default()
        });
        options.reconnect = false;
        options.trial = Some(probe.clone());
        options.magnetic_request = Some(Default::default());
        let side = b.side;
        jobs.push((
            side,
            probe,
            rx,
            jc2_transport::spawn_adapter(b, options, tx),
        ));
    }
    let start = Instant::now();
    while jobs
        .iter()
        .any(|(_, _, _, j)| j.as_ref().is_ok_and(|w| !w.is_finished()))
        && start.elapsed() < Duration::from_secs(90)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut complete = true;
    for (side, p, mut rx, job) in jobs {
        let timed_out = job.as_ref().is_ok_and(|w| !w.is_finished());
        let result = job.and_then(|w| w.join());
        let mut events = vec![];
        while let Ok(e) = rx.try_recv() {
            match e {
                TransportEvent::State { state, detail, .. } => {
                    events.push(json!({"state":state,"detail":detail}))
                }
                TransportEvent::LinkParameters {
                    interval_us,
                    att_mtu,
                    ..
                } => events.push(json!({"interval_us":interval_us,"mtu":att_mtu})),
                _ => {}
            }
        }
        let rows = p
            .protocol
            .as_ref()
            .unwrap()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let restored = !p.active.load(SeqCst) && p.restored.load(SeqCst) > 0;
        let ok =
            !timed_out && result.is_ok() && restored && rows.iter().any(|r| r["completed"] == true);
        complete &= ok;
        let outcome = verdict(&rows);
        println!("{side:?}: {outcome}, completed={ok}");
        report["radios"].as_array_mut().unwrap().push(json!({"side":side,"events":events,"steps":*rows,"outcome":outcome,"completed":ok,"timed_out":timed_out,"worker_error":result.err().map(|e|e.to_string()),"v26_restored":restored}));
    }
    report["completed"] = json!(complete);
    storage::write_json(&file, &report)?;
    println!("{}", file.display());
    if complete {
        Ok(())
    } else {
        Err(format!(
            "Incomplete diagnostic. Check {} and reconnect any UB500 with unconfirmed restoration.",
            file.display()
        ))
    }
}

#[test]
fn order_inference_needs_both_controls_and_both_orders() {
    let mut rows = Vec::new();
    for (phase, counts) in [
        ("common_only", [0, 10]),
        ("side_only", [100, 0]),
        ("common_then_side", [100, 0]),
        ("side_then_common", [0, 10]),
    ] {
        rows.push(json!({"phase":phase,"counts":vec![counts;4],"counter_changes":vec![counts;4]}));
    }
    assert_eq!(verdict(&rows), "last_subscription_pattern");
    rows.pop();
    assert_eq!(verdict(&rows), "inconclusive");
    rows.remove(0);
    assert_eq!(verdict(&rows), "inconclusive");
    rows.push(json!({"overlap":true}));
    assert_eq!(verdict(&rows), "overlap_observed");
}
