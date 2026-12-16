use crate::{AdapterId, Button, ControllerId, OperatingMode, OutputProfile, Side};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, net::SocketAddr, path::PathBuf};
use thiserror::Error;

pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BridgeConfig {
    pub schema_version: u32,
    pub adapters: Vec<AdapterSettings>,
    pub controllers: Vec<ControllerSettings>,
    pub mapping: MappingSettings,
    pub output: OutputSettings,
    pub mode: OperatingMode,
    pub input_timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterSettings {
    pub id: AdapterId,
    /// Exact transport discovery identity; None requires setup, never first-match.
    pub device_id: Option<String>,
    pub firmware_directory: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerSettings {
    pub id: ControllerId,
    pub adapter_id: AdapterId,
    pub side: Side,
    pub bluetooth_address: Option<String>,
    #[serde(default)]
    pub address_is_random: bool,
    #[serde(default)]
    pub gyro_bias_radians_per_second: [f64; 3],
    #[serde(default)]
    pub gyro_bias_calibrated: bool,
    #[serde(default)]
    pub magnetic_calibration: Option<MagneticCalibration>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MagneticCalibration {
    pub center: [f64; 3],
    pub radius: [f64; 3],
    pub rms: f64,
}
impl MagneticCalibration {
    pub fn valid(&self) -> bool {
        self.center
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 32767.0)
            && self.radius.iter().all(|v| (16.0..=32767.0).contains(v))
            && (0.0..=0.08).contains(&self.rms)
    }
    pub fn correct(&self, xyz: [i16; 3]) -> [f64; 3] {
        std::array::from_fn(|i| (xyz[i] as f64 - self.center[i]) / self.radius[i])
    }
}

// Existing saved RC4 mappings were explicitly keyboard and mouse configurations.
fn legacy_profile() -> OutputProfile {
    OutputProfile::KeyboardMouse
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MappingSettings {
    #[serde(default = "legacy_profile")]
    pub profile: OutputProfile,
    pub gyro_source: crate::GyroSource,
    pub auto_gyro: bool,
    pub magnetic_input: bool,
    pub auto_magnetic: bool,
    pub keys: Vec<KeyBinding>,
    pub mouse_buttons: Vec<MouseBinding>,
    pub optical_bindings: Option<Vec<MouseBinding>>,
    pub left_stick_wasd: bool,
    pub right_stick_mouse: bool,
    pub optical_mouse: bool,
    pub gyro_mouse: bool,
    pub stick_deadzone: f64,
    pub stick_mouse_counts_per_second: f64,
    pub gyro_counts_per_radian: f64,
    pub optical_gain: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyBinding {
    pub side: Side,
    pub button: Button,
    pub usage: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MouseBinding {
    pub side: Side,
    pub button: Button,
    pub mask: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputSettings {
    pub viiper_executable: PathBuf,
    pub api_address: SocketAddr,
    pub usbip_address: SocketAddr,
    pub managed_controller_instance: Option<String>,
    pub driver_bundle_directory: Option<PathBuf>,
    pub launch_viiper: bool,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            viiper_executable: PathBuf::from("viiper.exe"),
            api_address: "127.0.0.1:32422".parse().expect("constant address"),
            usbip_address: "127.0.0.1:32421".parse().expect("constant address"),
            managed_controller_instance: None,
            driver_bundle_directory: None,
            launch_viiper: true,
        }
    }
}

// These action codes are mutually exclusive with HID button masks.
pub const SCROLL_UP: u8 = 32;
pub const SCROLL_DOWN: u8 = 64;

impl MappingSettings {
    pub fn optical_defaults(&self) -> Vec<MouseBinding> {
        let mut rows: Vec<_> = self
            .mouse_buttons
            .iter()
            .filter(|b| b.side == Side::Right && !b.button.is_direction())
            .cloned()
            .collect();
        for (button, mask) in [
            (Button::StickUp, SCROLL_UP),
            (Button::StickDown, SCROLL_DOWN),
            (Button::StickWest, 8),
            (Button::StickEast, 16),
            (Button::StickRight, 4),
        ] {
            if !rows.iter().any(|b| b.button == button) {
                rows.push(MouseBinding {
                    side: Side::Right,
                    button,
                    mask,
                });
            }
        }
        rows
    }
}

impl Default for MappingSettings {
    fn default() -> Self {
        Self {
            profile: OutputProfile::JoyConPair,
            gyro_source: crate::GyroSource::default(),
            auto_gyro: false,
            magnetic_input: false,
            auto_magnetic: false,
            keys: vec![
                KeyBinding {
                    side: Side::Left,
                    button: Button::L,
                    usage: 0xe1,
                },
                KeyBinding {
                    side: Side::Left,
                    button: Button::Zl,
                    usage: 0x2c,
                },
                KeyBinding {
                    side: Side::Left,
                    button: Button::Minus,
                    usage: 0x29,
                },
                KeyBinding {
                    side: Side::Right,
                    button: Button::Plus,
                    usage: 0x28,
                },
            ],
            optical_bindings: None,
            mouse_buttons: vec![
                MouseBinding {
                    side: Side::Right,
                    button: Button::R,
                    mask: 1,
                },
                MouseBinding {
                    side: Side::Right,
                    button: Button::Zr,
                    mask: 2,
                },
            ],
            left_stick_wasd: true,
            right_stick_mouse: true,
            optical_mouse: false,
            gyro_mouse: false,
            stick_deadzone: 0.18,
            stick_mouse_counts_per_second: 900.0,
            gyro_counts_per_radian: 900.0,
            optical_gain: 1.0,
        }
    }
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_VERSION,
            adapters: vec![
                AdapterSettings {
                    id: "adapter-left".into(),
                    device_id: None,
                    firmware_directory: None,
                },
                AdapterSettings {
                    id: "adapter-right".into(),
                    device_id: None,
                    firmware_directory: None,
                },
            ],
            controllers: vec![
                ControllerSettings {
                    id: "joycon-left".into(),
                    adapter_id: "adapter-left".into(),
                    side: Side::Left,
                    bluetooth_address: None,
                    address_is_random: false,
                    gyro_bias_radians_per_second: [0.0; 3],
                    gyro_bias_calibrated: false,
                    magnetic_calibration: None,
                },
                ControllerSettings {
                    id: "joycon-right".into(),
                    adapter_id: "adapter-right".into(),
                    side: Side::Right,
                    bluetooth_address: None,
                    address_is_random: false,
                    gyro_bias_radians_per_second: [0.0; 3],
                    gyro_bias_calibrated: false,
                    magnetic_calibration: None,
                },
            ],
            mapping: MappingSettings::default(),
            output: OutputSettings::default(),
            mode: OperatingMode::default(),
            input_timeout_ms: 500,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("configuration: {0}")]
pub struct ConfigError(pub String);

impl BridgeConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        let fail = |s: &str| Err(ConfigError(s.into()));
        if self.schema_version != CONFIG_VERSION {
            return fail("unsupported schema_version");
        }
        if self.adapters.is_empty() || self.controllers.is_empty() {
            return fail("configure at least one adapter and controller");
        }
        let mut ids = BTreeSet::new();
        let mut devices = BTreeSet::new();
        for adapter in &self.adapters {
            if adapter.id.0.trim().is_empty() || !ids.insert(&adapter.id) {
                return fail("adapter IDs must be nonempty and unique");
            }
            if let Some(device) = &adapter.device_id
                && (device.trim().is_empty() || !devices.insert(device))
            {
                return fail("USB discovery identities must be nonempty and unique");
            }
        }
        let mut controllers = BTreeSet::new();
        let mut assigned = BTreeSet::new();
        for controller in &self.controllers {
            if controller.id.0.trim().is_empty() || !controllers.insert(&controller.id) {
                return fail("controller IDs must be nonempty and unique");
            }
            if !ids.contains(&controller.adapter_id) {
                return fail("controller references an unknown adapter");
            }
            // Initial radio implementation has one peer per adapter. This is a
            // validation policy, not a two-adapter limit in the data model.
            if !assigned.insert(&controller.adapter_id) {
                return fail("initial transport supports one controller per adapter");
            }
            if controller
                .gyro_bias_radians_per_second
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 1.0)
            {
                return fail("gyro calibration must be finite and within 1 rad/s");
            }
            if !controller.gyro_bias_calibrated
                && controller.gyro_bias_radians_per_second != [0.0; 3]
            {
                return fail("nonzero gyro bias requires explicit calibration provenance");
            }
            if controller
                .magnetic_calibration
                .as_ref()
                .is_some_and(|m| !m.valid())
            {
                return fail("invalid magnetic fit");
            }
            if let Some(addr) = &controller.bluetooth_address {
                let parts: Vec<_> = addr.split(':').collect();
                if parts.len() != 6
                    || parts
                        .iter()
                        .any(|p| p.len() != 2 || u8::from_str_radix(p, 16).is_err())
                {
                    return fail("Bluetooth address must have six hexadecimal octets");
                }
            }
        }
        if !self.output.api_address.ip().is_loopback()
            || !self.output.usbip_address.ip().is_loopback()
        {
            return fail("VIIPER and USB/IP addresses must be loopback");
        }
        if self.output.api_address.port() == 0
            || self.output.usbip_address.port() == 0
            || self.output.api_address == self.output.usbip_address
        {
            return fail("VIIPER and USB/IP require distinct nonzero endpoints");
        }
        if !(50..=10_000).contains(&self.input_timeout_ms) {
            return fail("input_timeout_ms must be between 50 and 10000");
        }
        let m = &self.mapping;
        if m.auto_magnetic && !m.magnetic_input {
            return fail("magnetic collection must be enabled");
        }
        if !m.stick_deadzone.is_finite() || !(0.0..0.95).contains(&m.stick_deadzone) {
            return fail("stick_deadzone must be finite and in [0,0.95)");
        }
        for gain in [
            m.stick_mouse_counts_per_second,
            m.gyro_counts_per_radian,
            m.optical_gain,
        ] {
            if !gain.is_finite() || !(0.0..=100_000.0).contains(&gain) {
                return fail("mouse gains must be finite and within 0..100000");
            }
        }
        if m.keys.iter().any(|b| !(4..=0xe7).contains(&b.usage)) {
            return fail("keyboard usages must be in 4..0xe7");
        }
        if m.mouse_buttons
            .iter()
            .chain(m.optical_bindings.iter().flatten())
            .any(|b| !matches!(b.mask, 1..=31 | SCROLL_UP | SCROLL_DOWN))
        {
            return fail("expected a mouse button mask or scroll action");
        }
        Ok(())
    }

    pub fn missing_setup(&self) -> Vec<String> {
        let mut missing = self
            .adapters
            .iter()
            .filter(|a| a.device_id.is_none())
            .map(|a| format!("Select USB device for {}", a.id))
            .collect::<Vec<_>>();
        if self.output.managed_controller_instance.is_none() {
            missing.push("Provision or select the owned virtual USB controller".into());
        }
        missing.extend(
            self.controllers
                .iter()
                .filter(|c| c.bluetooth_address.is_none())
                .map(|c| format!("Select Bluetooth peer for {}", c.id)),
        );
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_require_explicit_setup_but_are_valid() {
        let c = BridgeConfig::default();
        c.validate().unwrap();
        assert_eq!(c.missing_setup().len(), 5);
        let text = serde_json::to_string_pretty(&c).unwrap();
        assert_eq!(serde_json::from_str::<BridgeConfig>(&text).unwrap(), c);
    }
    #[test]
    fn arbitrary_adapter_count_is_supported_without_fixed_arrays() {
        let mut c = BridgeConfig::default();
        for n in 2..12 {
            c.adapters.push(AdapterSettings {
                id: AdapterId(format!("a{n}")),
                device_id: Some(format!("usb{n}")),
                firmware_directory: None,
            });
            c.controllers.push(ControllerSettings {
                id: ControllerId(format!("c{n}")),
                adapter_id: AdapterId(format!("a{n}")),
                side: Side::Left,
                bluetooth_address: None,
                address_is_random: false,
                gyro_bias_radians_per_second: [0.0; 3],
                gyro_bias_calibrated: false,
                magnetic_calibration: None,
            });
        }
        c.validate().unwrap();
        assert_eq!(c.controllers.len(), 12);
    }
    #[test]
    fn rejects_identity_aliases_nonlocal_output_and_bad_reference() {
        let mut c = BridgeConfig::default();
        c.adapters[1].id = c.adapters[0].id.clone();
        assert!(c.validate().is_err());
        let mut c = BridgeConfig::default();
        c.output.api_address = "0.0.0.0:3242".parse().unwrap();
        assert!(c.validate().is_err());
        let mut c = BridgeConfig::default();
        c.controllers[0].adapter_id = "missing".into();
        assert!(c.validate().is_err());
    }
}
