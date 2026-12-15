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

pub(crate) fn wake_summary(rows: &[Value]) -> Value {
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
    let sync = at("sync_prompt").is_some();
    json!({"sync_prompt_us":at("sync_prompt"),"sync_target":find("sync_advertisement").and_then(|v|v["target"].as_str()),"sync_advertisement_us":at("sync_advertisement"),"button_candidate":find("button_candidate"),"sync_candidate":find("sync_candidate"),"storage":find("storage"),"search":find("search_finished"),"search_target":find("search_advertisement").and_then(|v|v["target"].as_str()),"button_link_observed":at("search_started").is_none()&&!sync && target=="this_adapter" && first.is_some(),"target":target,"stage":reached,"scan_started_us":at("scan_started"),"scan_finished_us":at("scan_finished"),"advertisement_us":at("advertisement"),"connect_requested_us":at("connect_requested"),"connected_us":at("connected"),"att_ready_us":at("att_ready"),"first_05_us":at("first_05"),"first_side_us":at("first_side"),"advertisement_to_request_us":delta(at("connect_requested"),"advertisement"),"request_to_link_us":delta(at("connected"),"connect_requested"),"link_to_input_us":delta(first,"connected")})
}

pub(crate) fn progress(rows: &[Value]) -> &'static str {
    for row in rows.iter().rev() {
        match row["wake_stage"].as_str() {
            Some("first_side" | "first_05") => return "receiving",
            Some("input_ready" | "att_ready" | "connected") => return "linked",
            Some("search_started" | "search_finished" | "search_advertisement") => {
                return "searching";
            }
            Some("sync_prompt") => return "hold SYNC now",
            Some("advertisement" | "sync_advertisement") if row["target"] == "other_host" => {
                continue;
            }
            Some(
                "scan_finished" | "connect_requested" | "advertisement" | "sync_advertisement",
            ) => return "connecting",
            Some("scan_started") => return "press a button now",
            _ => {}
        }
    }
    "preparing"
}

// The v30 owner's criterion is approximate throughput. Do not derive input Hz from BLE timing.
fn rate_control(rows: &[Value], name: &str, index: usize) -> Option<Value> {
    let window = rows.iter().find(|r| r["phase"] == name)?;
    let begin = window["start_us"].as_u64()? + 1_000_000;
    let end = window["finish_us"].as_u64()?;
    let links = rows
        .iter()
        .filter_map(|r| Some((r["at_us"].as_u64()?, r["link_interval_us"].as_u64()?)));
    let interval = links.clone().rfind(|(t, _)| *t <= begin).map(|(_, v)| v);
    let stable = interval == Some(2500)
        && links
            .filter(|(t, _)| *t > begin && *t <= end)
            .all(|(_, v)| v == 2500);
    let samples = (1..4)
        .map(|i| window["counts"][i][index].as_u64())
        .collect::<Option<Vec<_>>>()?;
    let changes = (1..4)
        .map(|i| window["counter_changes"][i][index].as_u64())
        .collect::<Option<Vec<_>>>()?;
    let live = |v: &u64| (340..=460).contains(v);
    let near = stable && samples.iter().all(live) && changes.iter().all(live);
    Some(
        json!({"interval_us":interval,"stable_2500us":stable,"reports_per_second":samples,"changes_per_second":changes,"mean_hz":samples.iter().sum::<u64>() as f64/3.,"near_400":near,"max_gap_us":window["max_gap_us"][index]}),
    )
}
pub fn run(
    path: &Path,
    dir: &Path,
    motion: bool,
    wake_only: bool,
    hz400: bool,
) -> Result<(), String> {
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
    let prefix = if hz400 {
        "protocol400"
    } else if wake_only {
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
            hz400,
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
        35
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
    report["target_interval_us"] = json!(if hz400 { 2500 } else { 5000 });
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
        let storage = wake["storage"]["status"].as_str().unwrap_or("not_checked");
        let control=hz400.then(||json!({"native":rate_control(&rows,"native_400",0),"common":rate_control(&rows,"common_only",1)}));
        let rates = control
            .as_ref()
            .map(|v| {
                let hz = |name: &str| {
                    v[name]["mean_hz"]
                        .as_f64()
                        .map(|n| format!("{n:.1}"))
                        .unwrap_or_else(|| "—".into())
                };
                format!(", native {} Hz, 05 {} Hz", hz("native"), hz("common"))
            })
            .unwrap_or_default();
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
            format_args!(
                "{side:?}: button={target}, stored={storage}{rates}, {outcome}, completed={ok}{quality}\n"
            ),
        );
        let mut radio = json!({"rate_control":control,"wake":wake,"side":side,"events":events,"steps":*rows,"outcome":outcome,"completed":ok,"timed_out":timed_out,"worker_error":result.err().map(|e|e.to_string()),"selector_restored":restored,"v26_restored":(!hz400).then_some(restored)});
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

#[test]
fn sync_input_cannot_pass_button_wake() {
    let mut rows = vec![
        json!({"wake_stage":"scan_started","at_us":1}),
        json!({"wake_stage":"sync_prompt","at_us":10}),
    ];
    assert_eq!(progress(&rows), "hold SYNC now");
    rows.extend([
        json!({"wake_stage":"sync_advertisement","target":"open_pairing","at_us":11}),
        json!({"wake_stage":"scan_finished","at_us":12}),
        json!({"wake_stage":"first_side","at_us":17}),
    ]);
    let v = wake_summary(&rows);
    assert_eq!(v["target"], "not_observed");
    assert_eq!(v["sync_target"], "open_pairing");
    assert_eq!(v["button_link_observed"], false);
}
#[test]
fn rate_requires_both_link_and_advancing_reports() {
    let mut rows = vec![
        json!({"link_interval_us":2500,"at_us":1}),
        json!({"phase":"native_400","start_us":2,"finish_us":4000002,"counts":[[0,0],[390,0],[391,0],[392,0]],"counter_changes":[[0,0],[390,0],[391,0],[392,0]]}),
    ];
    let check = |r: &[Value]| rate_control(r, "native_400", 0).unwrap()["near_400"] == true;
    assert!(check(&rows));
    rows[1]["counter_changes"][2][0] = json!(0);
    assert!(!check(&rows));
    rows[1]["counter_changes"][2][0] = json!(391);
    rows.push(json!({"link_interval_us":5000,"at_us":3000000}));
    assert!(!check(&rows));
}

#[test]
fn targeted_search_is_not_a_button_wake() {
    let mut rows = vec![
        json!({"wake_stage":"scan_started","at_us":10}),
        json!({"wake_stage":"search_started","at_us":20}),
    ];
    assert_eq!(progress(&rows), "searching");
    rows.extend([
        json!({"wake_stage":"search_advertisement","target":"this_adapter","at_us":30}),
        json!({"wake_stage":"scan_finished","at_us":35}),
        json!({"wake_stage":"first_05","at_us":40}),
    ]);
    let s = wake_summary(&rows);
    assert_eq!(s["button_link_observed"], false);
    assert_eq!(s["target"], "not_observed");
    assert_eq!(s["search_target"], "this_adapter");
    assert_eq!(s["stage"], "input_received");
}
