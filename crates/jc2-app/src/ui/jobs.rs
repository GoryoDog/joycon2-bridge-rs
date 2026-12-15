//! Background operations. The UI thread only posts work and drains completions.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc,
};

use eframe::egui;
use jc2_core::{BridgeConfig, ControllerId, MappingSettings};
use jc2_transport::{
    AdapterInfo, AdapterState, BluetoothAddress, TransportEvent, TransportOptions,
};
use serde::{Deserialize, Serialize};

use crate::{ipc::Reply, storage};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub motion_override: Option<bool>,
    pub transparency_override: Option<bool>,
    pub scale: f32,
    pub presets: BTreeMap<String, MappingSettings>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            motion_override: None,
            transparency_override: None,
            scale: 1.0,
            presets: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SystemPreferences {
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
}

impl Preferences {
    pub fn reduced_motion(&self, system: SystemPreferences) -> bool {
        self.motion_override.unwrap_or(system.reduced_motion)
    }
    pub fn reduced_transparency(&self, system: SystemPreferences) -> bool {
        self.transparency_override
            .unwrap_or(system.reduced_transparency)
    }
}

pub(super) fn system_preferences() -> SystemPreferences {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
        };
        let mut animations: i32 = 1;
        // SAFETY: the documented BOOL output has the correct size and remains
        // writable for the duration of this read-only settings query.
        let available = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut animations as *mut i32).cast(),
                0,
            )
        } != 0;
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let name: Vec<u16> = "EnableTransparency".encode_utf16().chain(Some(0)).collect();
        let mut transparency: u32 = 1;
        let mut length = std::mem::size_of::<u32>() as u32;
        // SAFETY: NUL-terminated strings, a DWORD output and its byte count are
        // valid for this read-only call. No registry values are changed.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut transparency as *mut u32).cast(),
                &mut length,
            )
        };
        SystemPreferences {
            reduced_motion: available && animations == 0,
            reduced_transparency: status == 0 && transparency == 0,
        }
    }
    #[cfg(not(windows))]
    {
        SystemPreferences::default()
    }
}

#[derive(Debug, Clone)]
pub(super) struct DiscoveredPeer {
    pub peer: BluetoothAddress,
    pub name: Option<String>,
    pub rssi: i8,
}

pub(super) enum Completion {
    Loaded {
        config: Result<BridgeConfig, String>,
        preferences: Preferences,
        system: SystemPreferences,
    },
    ConfigReloaded {
        config: Result<BridgeConfig, String>,
        notice: String,
    },
    Status(Result<Reply, String>),
    Command {
        reply: Result<Reply, String>,
        applied_mapping: bool,
    },
    Saved(Result<(), String>),
    Started(Result<(), String>),
    Adapters(Result<Vec<AdapterInfo>, String>),
    UsbChanged(Result<(String, bool), String>),
    Scan {
        controller: ControllerId,
        result: Result<Vec<DiscoveredPeer>, String>,
    },
    PreferencesSaved(Result<(), String>),
    SetupOpened(Result<jc2_output::installer::ApplyReport, String>),
    CaptureSaved(Result<(), String>),
}

pub(super) struct Background {
    sender: mpsc::Sender<Completion>,
    pub receiver: mpsc::Receiver<Completion>,
}

impl Default for Background {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { sender, receiver }
    }
}

impl Background {
    pub fn spawn(
        &self,
        context: &egui::Context,
        work: impl FnOnce() -> Completion + Send + 'static,
    ) -> Result<(), String> {
        let sender = self.sender.clone();
        let context = context.clone();
        std::thread::Builder::new()
            .name("jc2-ui-job".into())
            .spawn(move || {
                let completion = work();
                let _ = sender.send(completion);
                context.request_repaint();
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

// Retaining settings across uninstall does not retain the virtual controller.
// Resolve this hint on the background thread, never during a redraw.
pub(super) fn load_profile(path: &Path, state: &Path) -> Result<BridgeConfig, String> {
    let mut config = storage::load_config(path)?;
    if !state
        .join("driver-ledger.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        config.output.managed_controller_instance = None;
    }
    Ok(config)
}

pub(super) fn load(config_path: &Path, state_dir: &Path) -> Completion {
    let config = if config_path.exists() {
        load_profile(config_path, state_dir)
    } else {
        Ok(BridgeConfig::default())
    };
    let mut preferences = storage::read_json::<Preferences>(&state_dir.join("ui-preferences.json"))
        .unwrap_or_default();
    if !preferences.scale.is_finite() {
        preferences.scale = 1.0;
    }
    preferences.scale = preferences.scale.clamp(0.8, 2.0);
    Completion::Loaded {
        config,
        preferences,
        system: system_preferences(),
    }
}

pub(super) fn enumerate() -> Result<Vec<AdapterInfo>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime
        .block_on(jc2_transport::enumerate_adapters())
        .map_err(|error| error.to_string())
}

pub(super) fn scan(
    device_id: String,
    firmware_directory: Option<PathBuf>,
) -> Result<Vec<DiscoveredPeer>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(256);
        let worker = jc2_transport::spawn_scan(
            jc2_core::AdapterId(device_id),
            TransportOptions {
                firmware_directory: firmware_directory.or_else(storage::bundled_firmware_directory),
                ..Default::default()
            },
            8_000,
            sender,
        )
        .map_err(|error| error.to_string())?;
        let mut peers = BTreeMap::new();
        let mut failure = None;
        while let Some(event) = receiver.recv().await {
            match event {
                TransportEvent::Advertisement {
                    peer, name, rssi, ..
                } => {
                    let key = format!("{}:{:?}", peer.address, peer.kind);
                    let old_name = peers
                        .get(&key)
                        .and_then(|old: &DiscoveredPeer| old.name.clone());
                    peers.insert(
                        key,
                        DiscoveredPeer {
                            peer,
                            name: name.or(old_name),
                            rssi,
                        },
                    );
                }
                TransportEvent::State {
                    state: AdapterState::Failed,
                    detail,
                    ..
                } => {
                    failure = detail;
                    break;
                }
                TransportEvent::State {
                    state: AdapterState::Stopped,
                    ..
                } => break,
                _ => {}
            }
        }
        worker.join().map_err(|error| error.to_string())?;
        if let Some(error) = failure {
            return Err(error);
        }
        let mut peers: Vec<_> = peers.into_values().collect();
        peers.sort_by(|a, b| {
            b.name
                .is_some()
                .cmp(&a.name.is_some())
                .then_with(|| b.rssi.cmp(&a.rssi))
        });
        Ok(peers)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_profile_cannot_claim_a_removed_controller() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut settings = BridgeConfig::default();
        settings.output.managed_controller_instance = Some("old".into());
        storage::save_config(&path, &settings).unwrap();
        let loaded = load_profile(&path, dir.path()).unwrap();
        assert!(loaded.output.managed_controller_instance.is_none());
        assert_eq!(
            storage::load_config(&path)
                .unwrap()
                .output
                .managed_controller_instance
                .as_deref(),
            Some("old")
        );
    }

    #[test]
    fn explicit_preferences_override_system_without_changing_device_config() {
        let system = SystemPreferences {
            reduced_motion: true,
            reduced_transparency: true,
        };
        let mut preferences = Preferences::default();
        assert!(preferences.reduced_motion(system));
        assert!(preferences.reduced_transparency(system));
        preferences.motion_override = Some(false);
        assert!(!preferences.reduced_motion(system));
        assert!(preferences.reduced_transparency(system));
        assert!(
            serde_json::to_value(&preferences)
                .unwrap()
                .get("adapters")
                .is_none()
        );
    }
}
