//! Exercise separate application processes rather than a mocked IPC client.
use serde_json::Value;
use std::{
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Engine(Child);
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn cli(config: &Path, state: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_joycon2-bridge"))
        .arg("--config")
        .arg(config)
        .arg("--state-dir")
        .arg(state)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn engine_outlives_clients_and_flushes_the_last_mode_before_stop() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let config = state.join("config.json");
    let created = cli(&config, &state, &["init-config"]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let child = Command::new(env!("CARGO_BIN_EXE_joycon2-bridge"))
        .arg("--config")
        .arg(&config)
        .arg("--state-dir")
        .arg(&state)
        .args(["engine", "--mock", "--run-for-ms", "5000"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut engine = Engine(child);
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let output = cli(&config, &state, &["status"]);
        if output.status.success() {
            let value: Value = serde_json::from_slice(&output.stdout).unwrap();
            if value["snapshot"]["controllers"]
                .as_object()
                .is_some_and(|controllers| {
                    controllers
                        .values()
                        .all(|c| c["reports"].as_u64().unwrap_or(0) > 0)
                })
            {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "mock engine did not publish reports"
        );
        assert!(
            engine.0.try_wait().unwrap().is_none(),
            "engine exited during startup"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // Each CLI invocation is a distinct short-lived process. Its exit must not
    // terminate acquisition or change source ownership in the engine.
    assert!(cli(&config, &state, &["status"]).status.success());
    assert!(engine.0.try_wait().unwrap().is_none());
    assert!(cli(&config, &state, &["mode", "left"]).status.success());
    assert!(cli(&config, &state, &["stop"]).status.success());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = engine.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "engine did not stop within the bounded deadline"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let saved: Value = serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    assert_eq!(saved["mode"], "left_controller_only");
    let last: Value =
        serde_json::from_slice(&std::fs::read(state.join("last-run.json")).unwrap()).unwrap();
    assert_eq!(last["phase"], "stopped");
    assert_eq!(last["running"], false);
    assert_eq!(last["neutralized"], true);
    assert_eq!(last["held_keys"], 0);
    assert_eq!(last["hardware_verified"], false);
    assert!(
        !state.join("engine.json").exists(),
        "owned endpoint must retire on exit"
    );
}
