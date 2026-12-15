//! Capture all input notifications, including unexpected traffic during switches.
use super::protocol::{Log, ccc, record};
use super::*;
use crate::trial::{Study, StudyFrame};
use serde_json::json;

fn transition(stage: usize, seconds: u64) -> Option<Option<bool>> {
    // Some(true) selects common, Some(false) selects native, None ends capture.
    let (at, target) = [
        (70, Some(false)),
        (80, Some(true)),
        (85, Some(false)),
        (90, None),
    ][stage];
    (seconds >= at).then_some(target)
}

async fn route(
    client: &Client<'_>,
    channels: [&Characteristic<[u8]>; 2],
    common: bool,
    log: &Log,
) -> Result<(), TransportError> {
    let begin = host_micros();
    // Try the target even if the unsubscribe failed, particularly on restoration.
    let off = ccc(client, channels[usize::from(!common)], false, log).await;
    let on = ccc(client, channels[usize::from(common)], true, log).await;
    record(
        log,
        json!({"common_requested":common,"begin_us":begin,"end_us":host_micros(),"ack":off.is_ok()&&on.is_ok()}),
    );
    off.and(on)
}

pub(super) async fn run<const MTU: usize>(
    client: &Client<'_>,
    listener: &mut NotificationListener<'_, MTU>,
    channels: [&Characteristic<[u8]>; 2],
    first: &tokio::sync::Notify,
    study: &Study,
    log: &Log,
    defaulted: bool,
) -> Result<(), TransportError> {
    let handles = channels.map(|c| c.handle);
    record(
        log,
        json!({"handles":handles,"defaulted":defaulted,"flags":0xb7}),
    );
    let mut stage = 0;
    let mut restored = false;
    let result = async {
        route(client, channels, true, log).await?;
        let mut requested = false;
        let mut observed = [false; 2];
        let mut last_side = None;
        loop {
            let epoch = study.start_us.load(SeqCst);
            let now = host_micros();
            if epoch == u64::MAX {
                return Err(ble("paired start cancelled"));
            }
            let sec = now.saturating_sub(epoch) / 1_000_000;
            if epoch != 0
                && let Some(next) = transition(stage, sec)
            {
                let Some(target) = next else {
                    restored = last_side.is_some_and(|t| now.saturating_sub(t) < 250_000);
                    break;
                };
                route(client, channels, target, log).await?;
                last_side = None;
                stage += 1;
                continue;
            }
            let Ok(n) = tokio::time::timeout(Duration::from_millis(25), listener.next()).await
            else {
                continue;
            };
            let us = host_micros();
            if n.is_indication() {
                client.confirm_indication().await.map_err(ble)?;
            }
            let Some(k) = handles.iter().position(|h| *h == n.handle()) else {
                continue;
            };
            let b = n.as_ref();
            if !observed[k] && (b.len() == 63 || (k == 1 && b.len() == 60)) {
                protocol::input(log, k, b.len());
                observed[k] = true;
            }
            if k == 1 && matches!(b.len(), 60 | 63) {
                study.last_common_us.store(us, SeqCst);
            } else if k == 0 && b.len() == 63 {
                last_side = Some(us);
            }
            if !requested && (last_side.is_some() || study.last_common_us.load(SeqCst) > 0) {
                first.notify_one();
                requested = true;
            }
            let mut frames = study.frames.lock().unwrap();
            if frames.len() >= 50_000 {
                return Err(ble("capture limit reached"));
            }
            frames.push(StudyFrame {
                us,
                common: k == 1,
                bytes: b.to_vec(),
            });
        }
        Ok::<(), TransportError>(())
    }
    .await;
    if result.is_err() || !restored {
        let _ = route(client, channels, false, log).await;
    }
    record(
        log,
        json!({"restored":restored,"completed":result.is_ok()&&restored}),
    );
    result?;
    if !restored {
        return Err(ble("no final native traffic"));
    }
    Ok(())
}

#[test]
fn study_switches_only_at_three_boundaries_then_stops() {
    let mut changes = Vec::new();
    for t in 0..=90 {
        if let Some(target) = transition(changes.len(), t) {
            changes.push((t, target));
        }
    }
    assert_eq!(
        changes,
        [
            (70, Some(false)),
            (80, Some(true)),
            (85, Some(false)),
            (90, None)
        ]
    );
}
