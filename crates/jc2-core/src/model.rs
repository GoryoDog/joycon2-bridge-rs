use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};

macro_rules! identity {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub String);
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    };
}
identity!(AdapterId);
identity!(ControllerId);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    RawGatt,
    ReportIdPrefixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawReport {
    pub adapter_id: AdapterId,
    pub controller_id: ControllerId,
    pub side: Side,
    pub format: ReportFormat,
    /// Monotonic microseconds on the acquisition process clock, never wall time.
    pub received_micros: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L,
    R,
    Zl,
    Zr,
    Plus,
    Minus,
    Home,
    Capture,
    Chat,
    Sl,
    Sr,
    StickLeft,
    StickRight,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    // Mapping-only inputs. The binding side selects the physical stick.
    StickUp,
    StickDown,
    StickWest,
    StickEast,
}

impl Button {
    pub fn is_direction(self) -> bool {
        matches!(
            self,
            Self::StickUp | Self::StickDown | Self::StickWest | Self::StickEast
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpticalInput {
    pub dx: i16,
    pub dy: i16,
    /// Uninterpreted observed surface byte; no universal threshold is assumed.
    pub surface: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlInput {
    pub controller_id: ControllerId,
    pub side: Side,
    pub received_micros: u64,
    pub buttons: BTreeSet<Button>,
    pub stick_raw: [u16; 2],
    pub optical: Option<OpticalInput>,
}

/// Device axes and 12-bit sticks. Primary motion is carried by virtual R.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamepadState {
    pub buttons: BTreeSet<Button>,
    pub left: [u16; 2],
    pub right: [u16; 2],
    #[serde(default)]
    pub left_gyro: [i16; 3],
    #[serde(default)]
    pub left_accel: [i16; 3],
    /// Per-side SR (bit 4) and SL (bit 5) in Joy-Con order.
    #[serde(default)]
    pub rails: [u8; 2],
    pub gyro: [i16; 3],
    pub accel: [i16; 3],
}
impl Default for GamepadState {
    fn default() -> Self {
        Self {
            buttons: BTreeSet::new(),
            left: [2048; 2],
            right: [2048; 2],
            left_gyro: [0; 3],
            left_accel: [0; 3],
            rails: [0; 2],
            gyro: [0; 3],
            accel: [0; 3],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputProfile {
    #[default]
    #[serde(alias = "pro_controller")]
    JoyConPair,
    OpticalMouse,
    KeyboardMouse,
}

/// USB keyboard usages include modifiers 0xe0..=0xe7. Mouse deltas are consumable,
/// not persistent state; an output must apply each event exactly once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputEvent {
    Gamepad {
        state: GamepadState,
    },
    Keyboard {
        pressed: Vec<u8>,
    },
    Mouse {
        buttons: u8,
        dx: i32,
        dy: i32,
        wheel: i16,
        horizontal_wheel: i16,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatingMode {
    #[default]
    BothControllers,
    LeftControllerOnly,
    Paused,
}

impl OperatingMode {
    pub fn includes(self, side: Side) -> bool {
        match self {
            Self::BothControllers => true,
            Self::LeftControllerOnly => side == Side::Left,
            Self::Paused => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GyroSource {
    #[default]
    Right,
    Left,
    Independent,
}
