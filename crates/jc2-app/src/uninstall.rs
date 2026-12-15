//! Installed Apps invokes this entry point before removing any application files.
//! Exit codes are also consumed by release/bridge.iss. Never infer device
//! ownership from mappings, a service name alone, or an adapter's list position.
use jc2_output::installer::{self, DriverInventory, InstallIntent, InstallPlan, OwnershipLedger};
use std::path::Path;

#[cfg(windows)]
pub(crate) fn signal_running() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    // Existence, not exclusive ownership, is the Inno AppMutex contract. Keep
    // the handle until process exit, including while only the engine is running.
    let name = windows_sys::core::w!(r"Global\GoryoDog.JoyCon2Bridge.Active");
    unsafe { CreateMutexW(std::ptr::null(), 0, name) };
}

#[derive(Debug, PartialEq)]
enum Failure {
    State(String),
    Virtual(String),
    Adapter(String),
    Restart,
    Purge(String),
}

fn removal_plan(state: &Path, inventory: DriverInventory) -> Result<Option<InstallPlan>, String> {
    let path = state.join("driver-ledger.json");
    if path
        .with_extension("creation.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("Incomplete driver setup. Inspect the creation journal.".into());
    }
    if !path.try_exists().map_err(|e| e.to_string())? {
        if inventory.controllers.iter().any(|c| c.owner_id.is_some()) {
            return Err(
                "Missing ownership ledger. Use the original setup account and state directory."
                    .into(),
            );
        }
        return Ok(None);
    }
    let ledger = OwnershipLedger::load(&path).map_err(|e| e.to_string())?;
    installer::plan(&inventory, Some(&ledger), InstallIntent::Remove)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn cleanup(
    state: &Path,
    purge: bool,
    inspect: impl FnOnce() -> Result<DriverInventory, String>,
    restore_adapters: impl FnOnce() -> Result<bool, String>,
    remove_virtual: impl FnOnce(&InstallPlan) -> Result<bool, String>,
) -> Result<(), Failure> {
    let _lock = crate::storage::lock_idle_engine(state).map_err(Failure::State)?;
    // Reject an unsafe plan before touching the first radio. The executor
    // repeats the inventory and ownership checks after adapter restoration.
    let plan =
        removal_plan(state, inspect().map_err(Failure::Virtual)?).map_err(Failure::Virtual)?;
    if restore_adapters().map_err(Failure::Adapter)? {
        return Err(Failure::Restart);
    }
    if let Some(plan) = plan
        && remove_virtual(&plan).map_err(Failure::Virtual)?
    {
        return Err(Failure::Restart);
    }
    if purge {
        crate::purge::remove_personal_data(state).map_err(Failure::Purge)?;
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn run(purge: bool) -> std::process::ExitCode {
    let state = crate::storage::state_directory();
    let result = (|| {
        let _guard = crate::windows_privacy::pin_private_directory(&state)
            .map_err(|e| Failure::State(e.to_string()))?;
        cleanup(
            &state,
            purge,
            || installer::inspect().map_err(|e| e.to_string()),
            crate::winusb::restore_managed,
            |plan| {
                let bundle = crate::storage::bundled_driver_directory()?;
                installer::apply(plan, &bundle, &state.join("driver-ledger.json"))
                    .map(|r| r.restart_required)
                    .map_err(|e| e.to_string())
            },
        )
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("Uninstall cleanup stopped: {reason:?}");
            std::process::ExitCode::from(match reason {
                Failure::State(_) => 10,
                Failure::Virtual(_) => 11,
                Failure::Adapter(_) => 12,
                Failure::Restart => 13,
                Failure::Purge(_) => 14,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage;
    use std::fs;

    fn empty() -> Result<DriverInventory, String> {
        Ok(DriverInventory::default())
    }
    fn no_plan(_: &InstallPlan) -> Result<bool, String> {
        panic!("no ledger means no mutation")
    }

    #[test]
    fn uninstall_preserves_data_until_explicit_purge_and_completed_recovery() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let lock = storage::lock_idle_engine(&state).unwrap();
        let config = state.join("config.json");
        storage::save_config(&config, &jc2_core::BridgeConfig::default()).unwrap();
        let saved = fs::read(&config).unwrap();
        assert!(matches!(
            cleanup(&state, true, || panic!(), || panic!(), no_plan),
            Err(Failure::State(_))
        ));
        drop(lock);
        assert_eq!(
            cleanup(&state, true, empty, || Ok(true), no_plan),
            Err(Failure::Restart)
        );
        assert_eq!(
            cleanup(&state, true, empty, || Err("unplugged".into()), no_plan),
            Err(Failure::Adapter("unplugged".into()))
        );
        cleanup(&state, false, empty, || Ok(false), no_plan).unwrap();
        assert_eq!(fs::read(&config).unwrap(), saved);
        cleanup(&state, true, empty, || Ok(false), no_plan).unwrap();
        assert!(!config.exists());
        cleanup(&state, true, empty, || Ok(false), no_plan).unwrap();
    }

    #[test]
    fn failed_output_cleanup_keeps_ledger_settings_and_recovery_tools() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        storage::ensure_private_directory(&state).unwrap();
        let path = state.join("driver-ledger.json");
        let config = state.join("config.json");
        storage::save_config(&config, &jc2_core::BridgeConfig::default()).unwrap();
        fs::write(&path, b"corrupt").unwrap();
        assert!(matches!(
            cleanup(&state, true, empty, || panic!(), no_plan),
            Err(Failure::Virtual(_))
        ));
        let ledger = OwnershipLedger {
            application_id: installer::APP_ID.into(),
            schema_version: installer::LEDGER_VERSION,
            installation_id: "0a1b2c3d4e5f67890a1b2c3d4e5f6789".into(),
            controller_instance_id: r"ROOT\USB\0004".into(),
            hub_instance_id: r"USB\ROOT_HUB30\OWNED".into(),
            filter_service: "JoyCon2BridgeUsbipFilter".into(),
            filter_sha256: installer::FILTER_SHA256.into(),
            driver_version: installer::bundle_manifest().version,
        };
        storage::write_json(&path, &ledger).unwrap();
        for result in [Err("in use".to_owned()), Ok(true)] {
            let expected = if result.is_err() {
                Failure::Virtual("in use".into())
            } else {
                Failure::Restart
            };
            assert_eq!(
                cleanup(
                    &state,
                    true,
                    empty,
                    || Ok(false),
                    |p| {
                        assert_eq!(p.intent, InstallIntent::Remove);
                        assert_eq!(p.ownership.as_ref(), Some(&ledger));
                        result
                    }
                ),
                Err(expected)
            );
            assert!(config.exists() && path.exists());
        }
    }
}
