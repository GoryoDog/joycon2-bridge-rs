//! Inspect, plan, and explicitly apply a narrowly scoped signed-driver setup.
//!
//! The package hashes below identify the x64 0.9.8.1 signed release. They are
//! cross-published in HIDMaestro's UsbipPackage.json; Windows trust verification
//! is also required by the executor. No filter INF or vendor installer is used.
use crate::usbip::{DRIVER_VERSION, FILTER_SERVICE, HARDWARE_ID, UDE_SERVICE};
use crate::{OutputError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

// DEVPKEY_Device_DriverVersion comes from the pinned UDE INF's DriverVer.
// The bundle and the v1 ledger continue to identify the upstream release.
pub(crate) const PNP_DRIVER_VERSION: &str = "12.1.30.403";
pub const APP_ID: &str = "org.goryodog.joycon2-bridge-rs";
pub const LEDGER_VERSION: u32 = 1;
pub const FILTER_SHA256: &str = "b93a5fc3c23d56f9b49634742374e32f269e53f764caa2d5fcb43e3259f7eced";
pub const DRIVER_FILES: [(&str, &str); 4] = [
    (
        "usbip2_ude.inf",
        "1ae9e8dc497929de1a6be1291ae1dca6a19e7fd6c0351e8c266f65dd91f15073",
    ),
    (
        "usbip2_ude.sys",
        "abd4fc43dce40e027e4acc884cbfe92433e026206f6565c5ee5284a39441169a",
    ),
    (
        "usbip2_ude.cat",
        "84dd6cc5985857adf1514a9ee202210ff3ee1384c9be40fd49d6810e23e25f3a",
    ),
    ("usbip2_filter.sys", FILTER_SHA256),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriverBundleManifest {
    pub schema_version: u32,
    pub version: String,
    pub architecture: String,
    pub files: std::collections::BTreeMap<String, String>,
}

pub fn bundle_manifest() -> DriverBundleManifest {
    DriverBundleManifest {
        schema_version: 1,
        version: DRIVER_VERSION.into(),
        architecture: "x64".into(),
        files: DRIVER_FILES
            .into_iter()
            .map(|(name, hash)| (name.into(), hash.into()))
            .collect(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverInventory {
    pub controllers: Vec<ControllerNode>,
    /// True also when a broad vendor filter is detected on a physical hub.
    pub global_filter_present: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControllerNode {
    pub instance_id: String,
    pub hardware_ids: Vec<String>,
    pub service: String,
    pub owner_id: Option<String>,
    pub driver_version: String,
    #[serde(default)]
    pub driver_inf_sha256: Option<String>,
    pub hubs: Vec<HubNode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubNode {
    pub instance_id: String,
    pub parent_instance_id: String,
    pub upper_filters: Vec<String>,
    pub children: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnershipLedger {
    pub schema_version: u32,
    pub application_id: String,
    pub installation_id: String,
    pub controller_instance_id: String,
    pub hub_instance_id: String,
    pub filter_service: String,
    pub filter_sha256: String,
    pub driver_version: String,
}

impl OwnershipLedger {
    pub fn load(path: &Path) -> Result<Self> {
        let data = std::fs::read(path)?;
        let ledger: Self = serde_json::from_slice(&data)?;
        ledger.validate()?;
        Ok(ledger)
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema_version != LEDGER_VERSION || self.application_id != APP_ID {
            return Err(OutputError::Blocked(
                "ownership ledger has an unknown schema or application".into(),
            ));
        }
        // This file is writable by the user. Reject malformed identities even
        // for bookkeeping, before converting any of them to Windows strings.
        let instance = |id: &str, prefix: &str| {
            id.len() < 200
                && id.to_ascii_uppercase().starts_with(prefix)
                && id.matches('\\').count() == 2
                && !id.ends_with('\\')
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"\\&._-".contains(&b))
        };
        if self.installation_id.len() != 32
            || !self.installation_id.bytes().all(|b| b.is_ascii_hexdigit())
            || !instance(&self.controller_instance_id, r"ROOT\USB\")
            || !instance(&self.hub_instance_id, r"USB\ROOT_HUB")
            || !self.filter_service.eq_ignore_ascii_case(FILTER_SERVICE)
            || self.filter_sha256 != FILTER_SHA256
            || self.driver_version != DRIVER_VERSION
        {
            return Err(OutputError::Blocked(
                "ownership ledger does not match the pinned installation contract".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallIntent {
    Provision,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InstallAction {
    StageSignedUdePackage,
    CreateOwnedController,
    RegisterScopedFilter {
        controller_instance_id: Option<String>,
        hub_instance_id: Option<String>,
    },
    RemoveOwnedController {
        controller_instance_id: String,
        hub_instance_id: String,
    },
    /// Completes local bookkeeping only after a second exact Windows lookup
    /// proves the recorded instance no longer exists, including phantom nodes.
    FinalizeAbsentOwnership {
        controller_instance_id: String,
        hub_instance_id: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallPlan {
    pub intent: InstallIntent,
    pub inventory: DriverInventory,
    pub ownership: Option<OwnershipLedger>,
    pub actions: Vec<InstallAction>,
    pub retained_resources: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyReport {
    pub ownership: Option<OwnershipLedger>,
    pub restart_required: bool,
    pub retained_resources: Vec<String>,
}

pub fn owned_nodes<'a>(
    inventory: &'a DriverInventory,
    ledger: &OwnershipLedger,
) -> Result<(&'a ControllerNode, &'a HubNode)> {
    ledger.validate()?;
    let matches: Vec<_> = inventory
        .controllers
        .iter()
        .filter(|c| {
            c.instance_id
                .eq_ignore_ascii_case(&ledger.controller_instance_id)
        })
        .collect();
    if matches.len() != 1 {
        return Err(OutputError::Blocked(
            "owned controller is missing or ambiguous; no automatic adoption".into(),
        ));
    }
    let controller = matches[0];
    if controller.owner_id.as_deref() != Some(&ledger.installation_id)
        || !controller.service.eq_ignore_ascii_case(UDE_SERVICE)
        || !controller
            .hardware_ids
            .iter()
            .any(|h| h.eq_ignore_ascii_case(HARDWARE_ID))
        || controller.driver_version != PNP_DRIVER_VERSION
        || controller.driver_inf_sha256.as_deref() != Some(DRIVER_FILES[0].1)
    {
        return Err(OutputError::Blocked(
            "controller ownership, hardware identity, service, or driver version changed".into(),
        ));
    }
    let hubs: Vec<_> = controller
        .hubs
        .iter()
        .filter(|h| {
            h.instance_id.eq_ignore_ascii_case(&ledger.hub_instance_id)
                && h.parent_instance_id
                    .eq_ignore_ascii_case(&controller.instance_id)
        })
        .collect();
    if hubs.len() != 1 || controller.hubs.len() != 1 {
        return Err(OutputError::Blocked(
            "expected exactly the recorded virtual hub under the recorded parent".into(),
        ));
    }
    Ok((controller, hubs[0]))
}

/// Pure policy: no elevation, device changes, downloads, or certificate changes.
pub fn plan(
    inventory: &DriverInventory,
    ownership: Option<&OwnershipLedger>,
    intent: InstallIntent,
) -> Result<InstallPlan> {
    if inventory.global_filter_present {
        return Err(OutputError::Blocked("a broad upstream USBIP filter exists; migration is explicit and this installer will not remove or duplicate it".into()));
    }
    if inventory.controllers.iter().any(|controller| {
        controller.driver_version != PNP_DRIVER_VERSION
            || controller.driver_inf_sha256.as_deref() != Some(DRIVER_FILES[0].1)
    }) {
        return Err(OutputError::Blocked("another controller uses a different or unknown shared USBIP package; coordinated migration is required".into()));
    }
    let mut actions = Vec::new();
    if let Some(ledger) = ownership {
        ledger.validate()?;
        if inventory.controllers.iter().any(|controller| {
            !controller
                .instance_id
                .eq_ignore_ascii_case(&ledger.controller_instance_id)
                && (controller.owner_id.is_some()
                    || controller.hubs.iter().any(|hub| {
                        hub.instance_id
                            .eq_ignore_ascii_case(&ledger.hub_instance_id)
                    }))
        }) {
            return Err(OutputError::Blocked(
                "another controller has a Bridge ownership marker or the recorded hub; preserve the ledger for recovery".into(),
            ));
        }
        if intent == InstallIntent::Remove
            && !inventory.controllers.iter().any(|controller| {
                controller
                    .instance_id
                    .eq_ignore_ascii_case(&ledger.controller_instance_id)
            })
        {
            return Ok(InstallPlan {
                intent,
                inventory: inventory.clone(),
                ownership: Some(ledger.clone()),
                actions: vec![InstallAction::FinalizeAbsentOwnership {
                    controller_instance_id: ledger.controller_instance_id.clone(),
                    hub_instance_id: ledger.hub_instance_id.clone(),
                }],
                retained_resources: vec![
                    "Shared driver-store packages and scoped filter service/binary remain installed".into(),
                ],
            });
        }
        let (_, hub) = owned_nodes(inventory, ledger)?;
        if !hub.children.is_empty() {
            return Err(OutputError::Blocked("owned hub still carries devices; stop the bridge and other users before provisioning or removal".into()));
        }
        if hub
            .upper_filters
            .iter()
            .any(|f| f.eq_ignore_ascii_case("usbip2_filter"))
        {
            return Err(OutputError::Blocked(
                "vendor filter is already registered on the owned hub".into(),
            ));
        }
        match intent {
            InstallIntent::Provision => {
                if !hub
                    .upper_filters
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(FILTER_SERVICE))
                {
                    actions.push(InstallAction::RegisterScopedFilter {
                        controller_instance_id: Some(ledger.controller_instance_id.clone()),
                        hub_instance_id: Some(ledger.hub_instance_id.clone()),
                    });
                }
            }
            InstallIntent::Remove => actions.push(InstallAction::RemoveOwnedController {
                controller_instance_id: ledger.controller_instance_id.clone(),
                hub_instance_id: ledger.hub_instance_id.clone(),
            }),
        }
    } else if intent == InstallIntent::Remove {
        return Err(OutputError::Blocked(
            "removal requires this application's ownership ledger".into(),
        ));
    } else {
        if inventory.controllers.iter().any(|c| c.owner_id.is_some()) {
            return Err(OutputError::Blocked("an application ownership marker exists but its ledger is absent; recover the ledger before creating another controller".into()));
        }
        actions.extend([
            InstallAction::StageSignedUdePackage,
            InstallAction::CreateOwnedController,
            InstallAction::RegisterScopedFilter {
                controller_instance_id: None,
                hub_instance_id: None,
            },
        ]);
    }
    Ok(InstallPlan {
        intent,
        inventory: inventory.clone(),
        ownership: ownership.cloned(),
        actions,
        retained_resources: vec!["Shared usbip-win2 driver-store packages are never removed.".into(), "Scoped filter service and immutable binary are retained if removal cannot establish exclusive use.".into()],
    })
}

fn matches_pnp_version(inf: &[u8]) -> bool {
    String::from_utf8_lossy(inf).lines().any(|line| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case("DriverVer")
                && value
                    .split_once(',')
                    .is_some_and(|(_, v)| v.trim() == PNP_DRIVER_VERSION)
        })
    })
}

/// Verify immutable package bytes before the Windows executor checks their trust.
pub fn verify_bundle(directory: &Path) -> Result<Vec<PathBuf>> {
    let root = directory.canonicalize()?;
    let mut paths = Vec::new();
    for (name, expected) in DRIVER_FILES {
        let path = root.join(name);
        if std::fs::symlink_metadata(&path)?.file_type().is_symlink()
            || path.canonicalize()?.parent() != Some(root.as_path())
        {
            return Err(OutputError::Blocked(format!(
                "driver asset leaves its package directory: {name}"
            )));
        }
        let data = std::fs::read(&path)?;
        let digest = format!("{:x}", Sha256::digest(&data));
        if digest != expected {
            return Err(OutputError::Blocked(format!(
                "pinned SHA-256 mismatch for {name}"
            )));
        }
        if name == "usbip2_ude.inf" && !matches_pnp_version(&data) {
            return Err(OutputError::Blocked(
                "UDE DriverVer differs from the expected Windows driver version".into(),
            ));
        }
        paths.push(path);
    }
    Ok(paths)
}

pub fn inspect() -> Result<DriverInventory> {
    #[cfg(windows)]
    {
        crate::windows::inspect()
    }
    #[cfg(not(windows))]
    {
        Err(OutputError::Unsupported(
            "driver inspection requires Windows".into(),
        ))
    }
}

/// Elevated helper entry point. Re-inspects and rejects a stale plan before mutation.
pub fn apply(
    plan: &InstallPlan,
    bundle_directory: &Path,
    ledger_path: &Path,
) -> Result<ApplyReport> {
    #[cfg(windows)]
    {
        crate::windows::apply(plan, bundle_directory, ledger_path)
    }
    #[cfg(not(windows))]
    {
        let _ = (plan, bundle_directory, ledger_path);
        Err(OutputError::Unsupported(
            "driver provisioning requires Windows".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the extracted signed driver bundle"]
    fn released_bundle_matches_runtime_and_windows_driver_version() {
        let path = std::env::var_os("JC2_TEST_DRIVER_BUNDLE").expect("JC2_TEST_DRIVER_BUNDLE");
        let paths = verify_bundle(Path::new(&path)).unwrap();
        assert_eq!(paths.len(), 4);
        let inf = std::fs::read_to_string(&paths[0]).unwrap();
        assert!(inf.contains("12.1.30.403"));
        assert!(inf.contains(HARDWARE_ID));
        assert!(inf.contains(UDE_SERVICE));
    }

    #[test]
    fn windows_driver_version_is_distinct_from_release_version() {
        let (mut inventory, ledger) = fixture();
        assert_eq!(bundle_manifest().version, "0.9.8.1");
        assert!(matches_pnp_version(
            b"[Version]\r\nDriverVer = 09/22/2026,12.1.30.403\r\n"
        ));
        assert!(!matches_pnp_version(b"DriverVer = 09/22/2026,0.9.8.1"));
        inventory.controllers[0].driver_version = "12.1.30.403".into();
        plan(&inventory, Some(&ledger), InstallIntent::Provision).unwrap();
        inventory.controllers[0].driver_version = "0.9.8.1".into();
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Provision).is_err());
    }

    fn fixture() -> (DriverInventory, OwnershipLedger) {
        let ledger = OwnershipLedger {
            schema_version: 1,
            application_id: APP_ID.into(),
            installation_id: "0a1b2c3d4e5f67890a1b2c3d4e5f6789".into(),
            controller_instance_id: r"ROOT\USB\0004".into(),
            hub_instance_id: r"USB\ROOT_HUB30\OWNED".into(),
            filter_service: FILTER_SERVICE.into(),
            filter_sha256: FILTER_SHA256.into(),
            driver_version: DRIVER_VERSION.into(),
        };
        let inventory = DriverInventory {
            global_filter_present: false,
            controllers: vec![ControllerNode {
                instance_id: ledger.controller_instance_id.clone(),
                hardware_ids: vec![HARDWARE_ID.into()],
                service: UDE_SERVICE.into(),
                owner_id: Some(ledger.installation_id.clone()),
                driver_version: PNP_DRIVER_VERSION.into(),
                driver_inf_sha256: Some(DRIVER_FILES[0].1.into()),
                hubs: vec![HubNode {
                    instance_id: ledger.hub_instance_id.clone(),
                    parent_instance_id: ledger.controller_instance_id.clone(),
                    upper_filters: vec!["UnrelatedFilter".into()],
                    children: vec![],
                }],
            }],
        };
        (inventory, ledger)
    }

    #[test]
    fn scoped_plan_keeps_exact_instances_and_unrelated_filters() {
        let (inventory, ledger) = fixture();
        let result = plan(&inventory, Some(&ledger), InstallIntent::Provision).unwrap();
        assert_eq!(
            result.actions,
            vec![InstallAction::RegisterScopedFilter {
                controller_instance_id: Some(r"ROOT\USB\0004".into()),
                hub_instance_id: Some(r"USB\ROOT_HUB30\OWNED".into()),
            }]
        );
        assert_eq!(
            inventory.controllers[0].hubs[0].upper_filters,
            ["UnrelatedFilter"]
        );
    }

    #[test]
    fn physical_or_foreign_matching_devices_are_not_adopted() {
        let (mut inventory, ledger) = fixture();
        inventory.controllers[0].owner_id = None;
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Provision).is_err());
        inventory.controllers[0].owner_id = Some(ledger.installation_id.clone());
        inventory.controllers[0].hubs[0].parent_instance_id = "PHYSICAL-CONTROLLER".into();
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Remove).is_err());
    }

    #[test]
    fn busy_or_global_installations_fail_without_broader_fallback() {
        let (mut inventory, ledger) = fixture();
        inventory.controllers[0].hubs[0]
            .children
            .push("FOREIGN-DEVICE".into());
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Remove).is_err());
        inventory.controllers[0].hubs[0].children.clear();
        inventory.global_filter_present = true;
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Provision).is_err());
    }

    #[test]
    fn removal_never_targets_an_unowned_controller_or_shared_package() {
        let (inventory, ledger) = fixture();
        assert!(plan(&inventory, None, InstallIntent::Remove).is_err());
        let result = plan(&inventory, Some(&ledger), InstallIntent::Remove).unwrap();
        assert_eq!(result.actions.len(), 1);
        assert!(
            matches!(&result.actions[0], InstallAction::RemoveOwnedController { controller_instance_id, .. } if controller_instance_id == &ledger.controller_instance_id)
        );
        assert!(!result.retained_resources.is_empty());
    }

    #[test]
    fn removal_rejects_changed_or_ambiguous_subtrees_and_moved_markers() {
        let (mut inventory, ledger) = fixture();
        let blocked = |devices: &DriverInventory, record: &OwnershipLedger| {
            assert!(plan(devices, Some(record), InstallIntent::Remove).is_err());
        };
        let mut malformed = ledger.clone();
        malformed.controller_instance_id.push_str("\0ignored");
        blocked(&DriverInventory::default(), &malformed);
        let mut sibling = inventory.controllers[0].hubs[0].clone();
        sibling.instance_id.push('2');
        sibling.children.push("foreign child".into());
        inventory.controllers[0].hubs.push(sibling);
        blocked(&inventory, &ledger);
        inventory.controllers[0].hubs.clear();
        blocked(&inventory, &ledger);
        inventory.controllers[0].instance_id = r"ROOT\USB\0006".into();
        // A relocated marker must not be mistaken for completed removal.
        blocked(&inventory, &ledger);
        inventory.controllers[0].owner_id = None;
        // A foreign, unmarked controller does not preclude bookkeeping only.
        assert!(matches!(
            plan(&inventory, Some(&ledger), InstallIntent::Remove)
                .unwrap()
                .actions
                .as_slice(),
            [InstallAction::FinalizeAbsentOwnership { .. }]
        ));
    }

    #[test]
    fn absent_owned_device_allows_only_ledger_finalization_and_never_adoption() {
        let (mut inventory, ledger) = fixture();
        inventory.controllers.clear();
        let result = plan(&inventory, Some(&ledger), InstallIntent::Remove).unwrap();
        assert_eq!(
            result.actions,
            vec![InstallAction::FinalizeAbsentOwnership {
                controller_instance_id: r"ROOT\USB\0004".into(),
                hub_instance_id: r"USB\ROOT_HUB30\OWNED".into(),
            }]
        );
        assert!(plan(&inventory, Some(&ledger), InstallIntent::Provision).is_err());
        assert!(plan(&inventory, None, InstallIntent::Remove).is_err());
        let mut invalid = ledger.clone();
        invalid.application_id = "another-application".into();
        assert!(plan(&inventory, Some(&invalid), InstallIntent::Remove).is_err());
    }

    #[test]
    fn creating_a_scoped_controller_cannot_upgrade_a_foreign_shared_driver() {
        let (mut inventory, _) = fixture();
        inventory.controllers[0].owner_id = None;
        inventory.controllers[0].driver_version = "0.9.7.5".into();
        assert!(plan(&inventory, None, InstallIntent::Provision).is_err());
        inventory.controllers[0].driver_version = PNP_DRIVER_VERSION.into();
        inventory.controllers[0].driver_inf_sha256 = None;
        assert!(plan(&inventory, None, InstallIntent::Provision).is_err());
        inventory.controllers[0].driver_inf_sha256 = Some(DRIVER_FILES[0].1.into());
        let candidate = plan(&inventory, None, InstallIntent::Provision).unwrap();
        assert!(
            candidate
                .actions
                .contains(&InstallAction::CreateOwnedController)
        );
    }
}
