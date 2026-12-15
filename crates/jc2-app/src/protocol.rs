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

fn wake_summary(rows: &[Value]) -> Value {
    let find = |name: &str| rows.iter().find(|r| r["wake_stage"] == name);
    let at = |name: &str| find(name).and_then(|r| r["at_us"].as_u64());
    let adv = find("advertisement");
    let target =
        adv.and_then(|v| v["target"].as_str())
            .unwrap_or(if at("scan_finished").is_some() {
                "not_observed"
            } else {
                "scan_incomplete"
            });
    let first = [at("first_side"), at("first_05")]
        .into_iter()
        .flatten()
        .min();
    let reached = if first.is_some() {
        "input_received"
    } else if at("att_ready").is_some() {
        "no_input"
    } else if at("connected").is_some() {
        "no_att"
    } else if at("connect_requested").is_some() {
        "no_link"
    } else {
        "not_requested"
    };
    let delta = |end: Option<u64>, start: &str| end.and_then(|t| t.checked_sub(at(start)?));
    json!({"target":target,"stage":reached,"scan_started_us":at("scan_started"),"scan_finished_us":at("scan_finished"),"advertisement_us":at("advertisement"),"connect_requested_us":at("connect_requested"),"connected_us":at("connected"),"att_ready_us":at("att_ready"),"first_05_us":at("first_05"),"first_side_us":at("first_side"),"advertisement_to_request_us":delta(at("connect_requested"),"advertisement"),"request_to_link_us":delta(at("connected"),"connect_requested"),"link_to_input_us":delta(first,"connected")})
}

fn progress(rows: &[Value]) -> &'static str {
    for row in rows.iter().rev() {
        match row["wake_stage"].as_str() {
            Some("first_side" | "first_05") => return "receiving",
            Some("input_ready" | "att_ready" | "connected") => return "linked",
            Some("scan_finished" | "connect_requested" | "advertisement") => return "connecting",
            Some("scan_started") => return "press a button now",
            _ => {}
        }
    }
    "preparing"
}
pub fn run(path: &Path, dir: &Path, motion: bool, wake_only: bool) -> Result<(), String> {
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
    let prefix = if wake_only {
        "wake"
    } else if motion {
        "motion05"
    } else {
        "protocol"
    };
    let file = dir.join(format!("{prefix}-{stamp}.json"));
    let mut report =
        json!({"schema":1,"version":env!("CARGO_PKG_VERSION"),"completed":false,"radios":[]});
    storage::write_json(&file, &report)?;
    let mut jobs = vec![];
    for (b, mut options) in radios {
        let (tx, rx) = tokio::sync::mpsc::channel(128);
        let probe = Arc::new(Probe {
            wake_only,
            protocol: Some(Default::default()),
            study: motion.then(Default::default),
            ..Default::default()
        });
        options.reconnect = false;
        options.connect_timeout_ms = 8000;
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
    let mut epoch = 0;
    let mut previous = String::new();
    let limit = Duration::from_secs(if wake_only {
        30
    } else if motion {
        145
    } else {
        90
    });
    while jobs
        .iter()
        .any(|(_, _, _, j)| j.as_ref().is_ok_and(|w| !w.is_finished()))
        && start.elapsed() < limit
    {
        if epoch == 0 {
            let prompt = jobs
                .iter()
                .map(|(side, p, _, job)| {
                    let rows = p
                        .protocol
                        .as_ref()
                        .unwrap()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let label = if job.as_ref().is_ok_and(|w| !w.is_finished()) {
                        progress(&rows)
                    } else {
                        "finished"
                    };
                    format!("{side:?}: {label}")
                })
                .collect::<Vec<_>>()
                .join(" · ");
            if prompt != previous {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{prompt}");
                previous = prompt;
            }
        }
        if motion {
            let now = jc2_transport::host_micros();
            let ready = jobs.iter().all(|(_, p, _, _)| {
                let t = p.study.as_ref().unwrap().last_common_us.load(SeqCst);
                t > 0 && now.saturating_sub(t) < 250_000
            });
            if epoch == 0
                && (ready
                    || start.elapsed() > Duration::from_secs(40)
                    || jobs
                        .iter()
                        .any(|(_, _, _, j)| !j.as_ref().is_ok_and(|w| !w.is_finished())))
            {
                epoch = if ready { now + 500_000 } else { u64::MAX };
                for (_, p, _, _) in &jobs {
                    p.study.as_ref().unwrap().start_us.store(epoch, SeqCst);
                }
            }
            let prompt = match epoch {
                0 => previous.clone(),
                u64::MAX => "Both inputs required. Restoring radios…".into(),
                _ => runtime::study::prompt(now.saturating_sub(epoch) / 1_000_000),
            };
            if previous != prompt {
                use std::io::Write;
                let _ = writeln!(std::io::stdout(), "{prompt}");
                previous = prompt;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if motion {
        report["schema"] = json!(2);
        report["start_us"] = json!((epoch > 0 && epoch != u64::MAX).then_some(epoch));
        report["study"] = json!("motion05");
    }
    report["wake_only"] = json!(wake_only);
    for (_, _, _, job) in &jobs {
        if let Ok(worker) = job
            && !worker.is_finished()
        {
            worker.request_stop();
        }
    }
    let mut complete = true;
    for (side, p, mut rx, job) in jobs {
        let timed_out = job.as_ref().is_ok_and(|w| !w.is_finished());
        let result = job.and_then(|w| w.join());
        let mut events = vec![];
        let mut config = jc2_codec::MotionConfig::default();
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
                TransportEvent::MotionConfiguration { bytes, .. } => {
                    if let Ok(c) = jc2_codec::MotionConfig::parse_response(&bytes) {
                        config = c;
                    }
                    events.push(json!({"motion_response":bytes}));
                }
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
        let analysis = p.study.as_ref().map(|capture| {
            runtime::study::analyze(
                &capture.frames.lock().unwrap_or_else(|e| e.into_inner()),
                epoch,
                side,
                config,
            )
        });
        let observed = analysis
            .as_ref()
            .is_none_or(|a| a["streams_observed"] == true);
        let ok = observed
            && !timed_out
            && result.is_ok()
            && restored
            && rows.iter().any(|r| r["completed"] == true);
        complete &= ok;
        let wake = wake_summary(&rows);
        let target = wake["target"].as_str().unwrap();
        let reached = wake["stage"].as_str().unwrap();
        let outcome = if wake_only {
            reached
        } else if motion {
            if observed {
                "streams_observed"
            } else {
                "missing_stream"
            }
        } else {
            verdict(&rows)
        };
        let quality = analysis
            .as_ref()
            .map(|a| {
                let mag = if a["magnetic_candidate"].is_null() {
                    "unavailable"
                } else {
                    "fit"
                };
                let gyro = if ["before_05_dps", "after_05_dps", "native_dps"]
                    .iter()
                    .all(|k| !a[*k].is_null())
                {
                    "ready"
                } else {
                    "partial"
                };
                format!(", mag={mag}, gyro={gyro}")
            })
            .unwrap_or_default();
        let _ = std::io::Write::write_fmt(
            &mut std::io::stdout(),
            format_args!("{side:?}: {target}, {outcome}, completed={ok}{quality}\n"),
        );
        let mut radio = json!({"wake":wake,"side":side,"events":events,"steps":*rows,"outcome":outcome,"completed":ok,"timed_out":timed_out,"worker_error":result.err().map(|e|e.to_string()),"v26_restored":restored});
        if let Some(a) = analysis {
            radio["analysis"] = a;
        }
        report["radios"].as_array_mut().unwrap().push(radio);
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

#[test]
fn wake_evidence_keeps_missing_advertisements_separate_from_link_failure() {
    let mut rows = vec![json!({"wake_stage":"scan_started","at_us":3})];
    assert_eq!(progress(&rows), "press a button now");
    assert_eq!(wake_summary(&rows)["target"], "scan_incomplete");
    rows.push(json!({"wake_stage":"scan_finished","at_us":100}));
    rows.push(json!({"wake_stage":"connect_requested","at_us":120}));
    assert_eq!(wake_summary(&rows)["stage"], "no_link");
    rows.push(json!({"wake_stage":"connected","at_us":150}));
    assert_eq!(wake_summary(&rows)["stage"], "no_att");
    rows.push(json!({"wake_stage":"att_ready","at_us":170}));
    assert_eq!(wake_summary(&rows)["stage"], "no_input");
    rows.push(json!({"wake_stage":"first_05","at_us":200}));
    rows.push(json!({"wake_stage":"first_side","at_us":500}));
    let result = wake_summary(&rows);
    assert_eq!(result["target"], "not_observed");
    assert_eq!(result["stage"], "input_received");
    assert_eq!(result["link_to_input_us"], 50);
    assert_eq!(result["request_to_link_us"], 30);
    assert!(result["advertisement_to_request_us"].is_null());
    rows.insert(
        1,
        json!({"wake_stage":"advertisement","at_us":70,"target":"other_host"}),
    );
    assert_eq!(wake_summary(&rows)["advertisement_to_request_us"], 50);
    assert_eq!(wake_summary(&rows)["target"], "other_host");
}
