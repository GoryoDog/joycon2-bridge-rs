use directories::ProjectDirs;
use jc2_core::BridgeConfig;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn state_directory() -> PathBuf {
    ProjectDirs::from("org", "GoryoDog", "JoyCon2Bridge")
        .map(|p| p.data_local_dir().to_owned())
        .unwrap_or_else(|| PathBuf::from(".joycon2-bridge"))
}

pub fn default_config() -> PathBuf {
    state_directory().join("config.json")
}

pub fn ensure_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        crate::windows_privacy::ensure_private_directory(path)?;
    }
    #[cfg(not(windows))]
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temporary = path.with_extension(format!(
        "{}-{:016x}.tmp",
        std::process::id(),
        rand::random::<u64>()
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary).map_err(|e| e.to_string())?;
    let written = file
        .write_all(&data)
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.sync_all());
    drop(file);
    let result = written
        .and_then(|_| fs::rename(&temporary, path))
        .map_err(|e| format!("saving {}: {e}", path.display()));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn load_config(path: &Path) -> Result<BridgeConfig, String> {
    let config: BridgeConfig = read_json(path)?;
    config.validate().map_err(|e| e.to_string())?;
    Ok(config)
}

pub fn save_config(path: &Path, config: &BridgeConfig) -> Result<(), String> {
    config.validate().map_err(|e| e.to_string())?;
    write_json(path, config)
}

pub fn bundled_firmware_directory() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("firmware");
    path.join("rtl8761bu_fw.bin").is_file().then_some(path)
}

pub fn lock_idle_engine(state_dir: &Path) -> Result<fs::File, String> {
    use fs2::FileExt;
    ensure_private_directory(state_dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(state_dir.join("engine.lock"))
        .map_err(|e| e.to_string())?;
    file.try_lock_exclusive()
        .map_err(|_| "Stop the engine and wait for any setup to finish".to_owned())?;
    Ok(file)
}

pub fn bundled_driver_directory() -> Result<PathBuf, String> {
    Ok(std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("missing executable directory")?
        .join("drivers")
        .join("usbip-win2"))
}

#[cfg(feature = "gui")]
pub fn launch_engine(
    config: &Path,
    state_dir: &Path,
    mock: bool,
    trial: bool,
    soak05: bool,
    record_input: bool,
) -> Result<std::process::Child, String> {
    ensure_private_directory(state_dir).map_err(|e| e.to_string())?;
    let output =
        fs::File::create(state_dir.join("engine-startup.log")).map_err(|e| e.to_string())?;
    let mut command =
        std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    command
        .arg("--config")
        .arg(config)
        .arg("--state-dir")
        .arg(state_dir)
        .arg("engine");
    if record_input {
        command.arg("--record-input");
    }
    if soak05 {
        command.arg("--soak05");
    } else if trial {
        command.arg("--trial");
    }
    if mock {
        command.arg("--mock");
    }
    command
        .stdin(std::process::Stdio::null())
        .stderr(output.try_clone().map_err(|e| e.to_string())?)
        .stdout(output);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map_err(|e| e.to_string())
}

#[cfg(all(windows, feature = "gui"))]
fn quoted_windows_argument(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in value.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        if ch == '"' {
            result.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
            result.push('"');
        } else {
            result.extend(std::iter::repeat_n('\\', slashes));
            result.push(ch);
        }
        slashes = 0;
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum SetupReceipt {
    Driver(jc2_output::installer::ApplyReport),
    Adapter {
        adapter_id: String,
        restore: bool,
        notice: String,
        restart_required: bool,
    },
    Error(String),
}

#[cfg(feature = "gui")]
pub fn launch_winusb_setup(
    state_dir: &Path,
    adapter_id: &str,
    restore: bool,
    expected_inf: Option<String>,
) -> Result<(String, bool), String> {
    let mut args = vec![
        "winusb".into(),
        if restore { "restore" } else { "bind" }.into(),
        "--adapter".into(),
        adapter_id.into(),
    ];
    if let Some(inf) = expected_inf {
        args.extend(["--expected-inf".into(), inf]);
    }
    match elevated(state_dir, args)? {
        SetupReceipt::Adapter {
            adapter_id: id,
            restore: direction,
            notice,
            restart_required,
        } if id == adapter_id && direction == restore => Ok((notice, restart_required)),
        _ => Err("Unexpected adapter setup receipt".into()),
    }
}

#[cfg(feature = "gui")]
pub fn launch_driver_setup(
    config: &Path,
    state_dir: &Path,
    bundle: &Path,
) -> Result<jc2_output::installer::ApplyReport, String> {
    let args = vec![
        "--config".into(),
        config.to_string_lossy().into_owned(),
        "driver".into(),
        "setup".into(),
        "--bundle".into(),
        bundle.to_string_lossy().into_owned(),
    ];
    match elevated(state_dir, args)? {
        SetupReceipt::Driver(report) => Ok(report),
        _ => Err("Unexpected driver setup receipt".into()),
    }
}

#[cfg(feature = "gui")]
fn elevated(state_dir: &Path, command: Vec<String>) -> Result<SetupReceipt, String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0},
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        };
        ensure_private_directory(state_dir).map_err(|e| e.to_string())?;
        let request = format!("{:032x}", rand::random::<u128>());
        let receipt_path = state_dir.join(format!("setup-{request}.json"));
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        let args = [
            "--state-dir".to_owned(),
            state_dir.to_string_lossy().into_owned(),
            "--setup-request".into(),
            request,
        ]
        .iter()
        .chain(command.iter())
        .map(|s| quoted_windows_argument(s))
        .collect::<Vec<_>>()
        .join(" ");
        let args: Vec<u16> = args.encode_utf16().chain(Some(0)).collect();
        let operation: Vec<u16> = "runas".encode_utf16().chain(Some(0)).collect();
        // SAFETY: all buffers are NUL-terminated and remain alive for this call;
        // no privileged command text is passed through a shell interpreter.
        let mut launch = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: operation.as_ptr(),
            lpFile: exe.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut launch) } == 0 {
            return Err(format!(
                "Windows did not start setup: {}",
                std::io::Error::last_os_error()
            ));
        }
        if launch.hProcess.is_null() {
            return Err("Windows did not return the setup process handle".into());
        }
        // Called only by a GUI background job. Await the actual helper result,
        // never report successful setup merely because elevation was launched.
        let waited = unsafe { WaitForSingleObject(launch.hProcess, INFINITE) };
        let mut code = 1;
        let exit_read = unsafe { GetExitCodeProcess(launch.hProcess, &mut code) };
        unsafe { CloseHandle(launch.hProcess) };
        if waited != WAIT_OBJECT_0 || exit_read == 0 {
            return Err("Could not observe Windows setup completion".into());
        }
        let receipt = read_json::<SetupReceipt>(&receipt_path);
        let _ = fs::remove_file(&receipt_path);
        let receipt = receipt
            .map_err(|_| format!("Setup exited with code {code} without a completion receipt"))?;
        if let SetupReceipt::Error(error) = receipt {
            return Err(error);
        }
        if code != 0 {
            return Err(format!("Setup exited with code {code}"));
        }
        Ok(receipt)
    }
    #[cfg(not(windows))]
    {
        let _ = (state_dir, command);
        Err("Device setup requires Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hardware_changes_require_an_idle_engine() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let held = lock_idle_engine(&state).unwrap();
        assert!(lock_idle_engine(&state).is_err());
        drop(held);
        assert!(lock_idle_engine(&state).is_ok());
    }

    #[test]
    fn config_replacement_is_complete_and_rejects_unknown_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut c = BridgeConfig::default();
        save_config(&path, &c).unwrap();
        c.input_timeout_ms = 750;
        save_config(&path, &c).unwrap();
        assert_eq!(load_config(&path).unwrap().input_timeout_ms, 750);
        c.schema_version = 999;
        assert!(save_config(&path, &c).is_err());
        assert_eq!(load_config(&path).unwrap().schema_version, 1);
    }
}
