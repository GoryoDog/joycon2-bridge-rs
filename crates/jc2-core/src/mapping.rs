use crate::{
    ControlInput, ControllerId, GamepadState, MappingSettings, OperatingMode, OutputEvent,
    OutputProfile, Side,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
struct Source {
    input: ControlInput,
    imu: ([i16; 3], [i16; 3]),
    fraction_x: f64,
    fraction_y: f64,
}

/// Stateful, source-aware mapping with no IO or wall-clock access. All time is
/// supplied by the caller, allowing exact replay and deterministic expiry tests.
pub struct MappingEngine {
    settings: MappingSettings,
    mode: OperatingMode,
    sources: BTreeMap<ControllerId, Source>,
    watermarks: BTreeMap<ControllerId, u64>,
    last_pad: GamepadState,
    last_keys: BTreeSet<u8>,
    last_buttons: u8,
}

impl MappingEngine {
    pub fn new(settings: MappingSettings, mode: OperatingMode) -> Self {
        Self {
            settings,
            mode,
            sources: BTreeMap::new(),
            watermarks: BTreeMap::new(),
            last_pad: GamepadState::default(),
            last_keys: BTreeSet::new(),
            last_buttons: 0,
        }
    }

    pub fn active_controller_count(&self) -> usize {
        self.sources.len()
    }
    pub fn held_key_count(&self) -> usize {
        self.last_keys.len()
    }
    pub fn mode(&self) -> OperatingMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: OperatingMode) -> Vec<OutputEvent> {
        self.mode = mode;
        for source in self.sources.values_mut() {
            source.imu = ([0; 3], [0; 3]);
            source.fraction_x = 0.0;
            source.fraction_y = 0.0;
        }
        self.emit(0, 0)
    }

    pub fn set_settings(&mut self, settings: MappingSettings) -> Vec<OutputEvent> {
        let changed = self.settings.profile != settings.profile;
        self.settings = settings;
        for source in self.sources.values_mut() {
            source.imu = ([0; 3], [0; 3]);
            source.fraction_x = 0.0;
            source.fraction_y = 0.0;
        }
        if changed {
            // Never activate a key or button merely because a preset changed.
            // Keep timestamps so queued observations cannot replay old edges.
            self.sources.clear();
        }
        self.emit(0, 0)
    }

    pub fn apply(&mut self, input: ControlInput) -> Vec<OutputEvent> {
        self.apply_sample(input, [0; 3], [0; 3])
    }

    pub fn apply_sample(
        &mut self,
        input: ControlInput,
        gyro: [i16; 3],
        accel: [i16; 3],
    ) -> Vec<OutputEvent> {
        if self
            .watermarks
            .get(&input.controller_id)
            .is_some_and(|time| input.received_micros <= *time)
        {
            return Vec::new();
        }
        self.watermarks
            .insert(input.controller_id.clone(), input.received_micros);
        let old = self.sources.get(&input.controller_id);
        let elapsed = old.map_or(0, |s| {
            input
                .received_micros
                .saturating_sub(s.input.received_micros)
        });
        let source = self
            .sources
            .entry(input.controller_id.clone())
            .or_insert_with(|| Source {
                input: input.clone(),
                imu: ([0; 3], [0; 3]),
                fraction_x: 0.0,
                fraction_y: 0.0,
            });
        source.input = input;
        source.imu = (gyro, accel);
        let mut dx = 0.0;
        let mut dy = 0.0;
        if self.mode.includes(source.input.side) && source.input.side == Side::Right {
            if self.settings.profile == OutputProfile::KeyboardMouse
                && self.settings.right_stick_mouse
            {
                // Do not turn a stalled transport into a large catch-up movement.
                let dt = elapsed.min(50_000) as f64 / 1_000_000.0;
                dx += axis(source.input.stick_raw[0], self.settings.stick_deadzone)
                    * self.settings.stick_mouse_counts_per_second
                    * dt;
                dy -= axis(source.input.stick_raw[1], self.settings.stick_deadzone)
                    * self.settings.stick_mouse_counts_per_second
                    * dt;
            }
            if (self.settings.profile == OutputProfile::OpticalMouse
                || (self.settings.profile == OutputProfile::KeyboardMouse
                    && self.settings.optical_mouse))
                && let Some(optical) = source.input.optical
            {
                dx += f64::from(optical.dx) * self.settings.optical_gain;
                dy += f64::from(optical.dy) * self.settings.optical_gain;
            }
        }
        let (dx, dy) = consume_delta(source, dx, dy);
        self.emit(dx, dy)
    }

    /// Apply an already time-integrated calibrated motion observation. The
    /// application must not feed both this delta and its corresponding gyro rate.
    pub fn apply_gyro_delta(
        &mut self,
        controller: &ControllerId,
        yaw: f64,
        pitch: f64,
    ) -> Vec<OutputEvent> {
        if self.settings.profile != OutputProfile::KeyboardMouse
            || !self.settings.gyro_mouse
            || !yaw.is_finite()
            || !pitch.is_finite()
        {
            return Vec::new();
        }
        let Some(source) = self.sources.get_mut(controller) else {
            return Vec::new();
        };
        if source.input.side != Side::Right || !self.mode.includes(source.input.side) {
            return Vec::new();
        }
        let gain = self.settings.gyro_counts_per_radian;
        let (dx, dy) = consume_delta(source, -yaw * gain, -pitch * gain);
        self.emit(dx, dy)
    }

    pub fn release_controller(&mut self, controller: &ControllerId) -> Vec<OutputEvent> {
        self.sources.remove(controller);
        self.emit(0, 0)
    }

    pub fn release_all(&mut self) -> Vec<OutputEvent> {
        self.sources.clear();
        self.emit(0, 0)
    }

    pub fn expire(&mut self, now_micros: u64, timeout_micros: u64) -> Vec<OutputEvent> {
        self.sources.retain(|id, s| {
            let fresh = now_micros.saturating_sub(s.input.received_micros) <= timeout_micros;
            if !fresh {
                self.watermarks
                    .entry(id.clone())
                    .and_modify(|time| *time = (*time).max(now_micros))
                    .or_insert(now_micros);
            }
            fresh
        });
        self.emit(0, 0)
    }

    fn aggregate(&self) -> (BTreeSet<u8>, u8, GamepadState) {
        let mut pad = GamepadState::default();
        let mut keys = BTreeSet::new();
        let mut mouse = 0u8;
        let mut motion = [None; 2];
        for source in self.sources.values() {
            let input = &source.input;
            if !self.mode.includes(input.side) {
                continue;
            }
            let profile = self.settings.profile;
            if profile == OutputProfile::JoyConPair
                || (profile == OutputProfile::OpticalMouse && input.side == Side::Left)
            {
                pad.buttons.extend(input.buttons.iter().copied());
                let side = usize::from(input.side == Side::Right);
                pad.rails[side] |= (u8::from(input.buttons.contains(&crate::Button::Sr)) << 4)
                    | (u8::from(input.buttons.contains(&crate::Button::Sl)) << 5);
                motion[side] = Some(source.imu);
                match input.side {
                    Side::Left => pad.left = input.stick_raw,
                    Side::Right => pad.right = input.stick_raw,
                }
                continue;
            }
            if profile == OutputProfile::KeyboardMouse {
                for binding in &self.settings.keys {
                    if binding.side == input.side && input.buttons.contains(&binding.button) {
                        keys.insert(binding.usage);
                    }
                }
            }
            for binding in &self.settings.mouse_buttons {
                if binding.side == input.side && input.buttons.contains(&binding.button) {
                    mouse |= binding.mask;
                }
            }
            if self.settings.left_stick_wasd && input.side == Side::Left {
                let x = axis(input.stick_raw[0], self.settings.stick_deadzone);
                let y = axis(input.stick_raw[1], self.settings.stick_deadzone);
                if x < 0.0 {
                    keys.insert(0x04);
                }
                if x > 0.0 {
                    keys.insert(0x07);
                }
                if y > 0.0 {
                    keys.insert(0x1a);
                }
                if y < 0.0 {
                    keys.insert(0x16);
                }
            }
        }
        use crate::GyroSource;
        let [left, right] = motion;
        // Keep physical controls independent. Only the motion pair may be
        // mirrored, and only in paired operation. A zero rate is valid rest.
        let shared = if self.mode == OperatingMode::BothControllers
            && self.settings.profile == OutputProfile::JoyConPair
        {
            match self.settings.gyro_source {
                GyroSource::Left => left.or(right),
                GyroSource::Right => right.or(left),
                GyroSource::Independent => None,
            }
        } else {
            None
        };
        (pad.left_gyro, pad.left_accel) = shared.or(left).unwrap_or_default();
        (pad.gyro, pad.accel) = shared.or(right).unwrap_or_default();
        (keys, mouse, pad)
    }

    fn emit(&mut self, dx: i32, dy: i32) -> Vec<OutputEvent> {
        let (keys, buttons, pad) = self.aggregate();
        let mut events = Vec::with_capacity(2);
        if keys != self.last_keys {
            events.push(OutputEvent::Keyboard {
                pressed: keys.iter().copied().collect(),
            });
            self.last_keys = keys;
        }
        if buttons != self.last_buttons || dx != 0 || dy != 0 {
            events.push(OutputEvent::Mouse {
                buttons,
                dx,
                dy,
                wheel: 0,
                horizontal_wheel: 0,
            });
            self.last_buttons = buttons;
        }
        if self.last_pad != pad {
            self.last_pad = pad.clone();
            events.push(OutputEvent::Gamepad { state: pad });
        }
        events
    }
}

fn axis(raw: u16, deadzone: f64) -> f64 {
    let v = (f64::from(raw.min(4095)) - 2048.0) / 2047.0;
    if v.abs() <= deadzone {
        0.0
    } else {
        v.signum() * ((v.abs() - deadzone) / (1.0 - deadzone)).min(1.0)
    }
}

fn consume_delta(source: &mut Source, dx: f64, dy: f64) -> (i32, i32) {
    source.fraction_x += dx;
    source.fraction_y += dy;
    let x = source
        .fraction_x
        .trunc()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let y = source
        .fraction_y
        .trunc()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    source.fraction_x -= f64::from(x);
    source.fraction_y -= f64::from(y);
    // Avoid carrying unbounded overflow after a corrupted/extreme observation.
    source.fraction_x = source.fraction_x.clamp(-1.0, 1.0);
    source.fraction_y = source.fraction_y.clamp(-1.0, 1.0);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, KeyBinding, OpticalInput};
    fn input(id: &str, side: Side, time: u64, buttons: &[Button]) -> ControlInput {
        ControlInput {
            controller_id: id.into(),
            side,
            received_micros: time,
            buttons: buttons.iter().copied().collect(),
            stick_raw: [2048, 2048],
            optical: None,
        }
    }
    fn desktop() -> MappingSettings {
        MappingSettings {
            profile: OutputProfile::KeyboardMouse,
            ..Default::default()
        }
    }
    fn engine() -> MappingEngine {
        MappingEngine::new(desktop(), OperatingMode::BothControllers)
    }
    #[test]
    fn last_source_owns_release_of_shared_key() {
        let mut settings = desktop();
        settings.keys.push(KeyBinding {
            side: Side::Right,
            button: Button::A,
            usage: 0xe1,
        });
        let mut e = MappingEngine::new(settings, OperatingMode::BothControllers);
        assert_eq!(
            e.apply(input("left", Side::Left, 1, &[Button::L])),
            vec![OutputEvent::Keyboard {
                pressed: vec![0xe1]
            }]
        );
        assert!(
            e.apply(input("right", Side::Right, 2, &[Button::A]))
                .is_empty()
        );
        assert!(e.release_controller(&"left".into()).is_empty());
        assert_eq!(
            e.release_controller(&"right".into()),
            vec![OutputEvent::Keyboard { pressed: vec![] }]
        );
    }
    #[test]
    fn short_tap_keeps_both_edges_without_a_gui_tick() {
        let mut e = engine();
        let a = e.apply(input("left", Side::Left, 10, &[Button::Zl]));
        let b = e.apply(input("left", Side::Left, 11, &[]));
        assert_eq!(
            a,
            vec![OutputEvent::Keyboard {
                pressed: vec![0x2c]
            }]
        );
        assert_eq!(b, vec![OutputEvent::Keyboard { pressed: vec![] }]);
    }
    #[test]
    fn relative_deltas_are_additive_and_not_replayed_by_status_updates() {
        let settings = MappingSettings {
            optical_mouse: true,
            right_stick_mouse: false,
            ..desktop()
        };
        let mut e = MappingEngine::new(settings, OperatingMode::BothControllers);
        let mut total = (0, 0);
        for n in 1..=3 {
            let mut i = input("r", Side::Right, n, &[]);
            i.optical = Some(OpticalInput {
                dx: 3,
                dy: -2,
                surface: 0,
            });
            for event in e.apply(i) {
                if let OutputEvent::Mouse { dx, dy, .. } = event {
                    total.0 += dx;
                    total.1 += dy;
                }
            }
        }
        assert_eq!(total, (9, -6));
        assert!(e.expire(4, 100).is_empty());
    }
    #[test]
    fn timeout_and_pause_release_buttons_and_keys() {
        let mut e = engine();
        e.apply(input("l", Side::Left, 1, &[Button::L]));
        e.apply(input("r", Side::Right, 1, &[Button::R]));
        let events = e.expire(1_000_000, 500_000);
        assert!(events.contains(&OutputEvent::Keyboard { pressed: vec![] }));
        assert!(events.contains(&OutputEvent::Mouse {
            buttons: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            horizontal_wheel: 0
        }));
        assert_eq!(e.active_controller_count(), 0);
        e.apply(input("l", Side::Left, 1_000_001, &[Button::Zl]));
        assert_eq!(
            e.set_mode(OperatingMode::Paused),
            vec![OutputEvent::Keyboard { pressed: vec![] }]
        );
    }
    #[test]
    fn mixed_mode_keeps_left_input_and_retires_right_input() {
        let mut e = engine();
        e.apply(input("l", Side::Left, 10, &[Button::L]));
        e.apply(input("r", Side::Right, 10, &[Button::R]));
        assert_eq!(
            e.set_mode(OperatingMode::LeftControllerOnly),
            vec![OutputEvent::Mouse {
                buttons: 0,
                dx: 0,
                dy: 0,
                wheel: 0,
                horizontal_wheel: 0
            }]
        );
        assert_eq!(e.held_key_count(), 1);
        assert!(
            e.apply(input("r", Side::Right, 20, &[Button::R]))
                .is_empty()
        );
    }
    #[test]
    fn backward_input_does_not_resurrect_a_released_key() {
        let mut e = engine();
        e.apply(input("l", Side::Left, 20, &[]));
        assert!(e.apply(input("l", Side::Left, 10, &[Button::L])).is_empty());
        assert_eq!(e.held_key_count(), 0);
    }
    #[test]
    fn retired_sources_reject_old_and_duplicate_observations() {
        let mut e = engine();
        e.apply(input("l", Side::Left, 20, &[Button::L]));
        e.release_controller(&"l".into());
        assert!(e.apply(input("l", Side::Left, 20, &[Button::L])).is_empty());
        assert_eq!(e.held_key_count(), 0);
        e.apply(input("l", Side::Left, 30, &[Button::L]));
        e.expire(100, 50);
        assert!(e.apply(input("l", Side::Left, 70, &[Button::L])).is_empty());
        assert_eq!(e.held_key_count(), 0);
        assert!(
            !e.apply(input("l", Side::Left, 101, &[Button::L]))
                .is_empty()
        );
    }
    #[test]
    fn duplicate_optical_observation_is_consumed_once() {
        let settings = MappingSettings {
            optical_mouse: true,
            right_stick_mouse: false,
            ..desktop()
        };
        let mut e = MappingEngine::new(settings, OperatingMode::BothControllers);
        let mut observation = input("r", Side::Right, 10, &[]);
        observation.optical = Some(OpticalInput {
            dx: 7,
            dy: -3,
            surface: 0,
        });
        assert_eq!(
            e.apply(observation.clone()),
            vec![OutputEvent::Mouse {
                buttons: 0,
                dx: 7,
                dy: -3,
                wheel: 0,
                horizontal_wheel: 0
            }]
        );
        assert!(e.apply(observation).is_empty());
    }
    #[test]
    fn fractional_gyro_movement_accumulates_without_rounding_bias() {
        let settings = MappingSettings {
            gyro_mouse: true,
            gyro_counts_per_radian: 1.0,
            ..desktop()
        };
        let mut e = MappingEngine::new(settings, OperatingMode::BothControllers);
        e.apply(input("r", Side::Right, 1, &[]));
        let mut total = 0;
        for _ in 0..8 {
            for event in e.apply_gyro_delta(&"r".into(), -0.25, 0.0) {
                if let OutputEvent::Mouse { dx, .. } = event {
                    total += dx;
                }
            }
        }
        assert_eq!(total, 2);
    }
}

#[cfg(test)]
mod routing {
    use super::*;
    use crate::{Button, OpticalInput};
    fn held(side: Side, n: u64) -> ControlInput {
        let (id, button) = if side == Side::Left {
            ("l", Button::L)
        } else {
            ("r", Button::R)
        };
        ControlInput {
            controller_id: id.into(),
            side,
            received_micros: n,
            buttons: [button].into_iter().collect(),
            stick_raw: [1500, 4000],
            optical: Some(OpticalInput {
                dx: 15,
                dy: -8,
                surface: 255,
            }),
        }
    }
    #[test]
    fn default_pad_merges_both_sides_and_retires_only_the_missing_source() {
        let mut e = MappingEngine::new(MappingSettings::default(), OperatingMode::BothControllers);
        e.apply(held(Side::Left, 1));
        let events = e.apply_sample(held(Side::Right, 2), [1, 2, 3], [4, 5, 6]);
        let [OutputEvent::Gamepad { state }] = events.as_slice() else {
            panic!()
        };
        assert_eq!(state.buttons, [Button::L, Button::R].into_iter().collect());
        assert_eq!(state.left, [1500, 4000]);
        assert_eq!(state.right, state.left);
        assert_eq!(state.gyro, [1, 2, 3]);
        assert_eq!(state.accel, [4, 5, 6]);
        let events = e.release_controller(&"r".into());
        let [OutputEvent::Gamepad { state }] = events.as_slice() else {
            panic!()
        };
        assert_eq!(state.right, [2048; 2]);
        assert_eq!(state.gyro, [0; 3]);
        assert_eq!(state.buttons, [Button::L].into_iter().collect());
        assert_eq!(
            e.set_mode(OperatingMode::Paused),
            [OutputEvent::Gamepad {
                state: GamepadState::default()
            }]
        );
    }
    #[test]
    fn switching_profiles_neutralizes_before_optical_and_does_not_replay_motion() {
        let mut e = MappingEngine::new(MappingSettings::default(), OperatingMode::BothControllers);
        e.apply(held(Side::Right, 1));
        assert_eq!(
            e.set_settings(MappingSettings {
                profile: OutputProfile::OpticalMouse,
                ..Default::default()
            }),
            [OutputEvent::Gamepad {
                state: GamepadState::default()
            }]
        );
        assert!(e.apply(held(Side::Right, 1)).is_empty());
        assert!(matches!(
            e.apply(held(Side::Right, 2)).as_slice(),
            [OutputEvent::Mouse {
                buttons: 1,
                dx: 15,
                dy: -8,
                ..
            }]
        ));
        assert!(matches!(
            e.apply(held(Side::Left, 3)).as_slice(),
            [OutputEvent::Gamepad { .. }]
        ));
        assert!(matches!(
            e.set_settings(MappingSettings::default()).as_slice(),
            [
                OutputEvent::Mouse {
                    buttons: 0,
                    dx: 0,
                    dy: 0,
                    ..
                },
                OutputEvent::Gamepad { .. }
            ]
        ));
        assert!(e.release_all().is_empty());
    }
    #[test]
    fn legacy_mapping_retains_keyboard_mouse() {
        let old: MappingSettings = serde_json::from_str(r#"{"left_stick_wasd":true}"#).unwrap();
        assert_eq!(old.profile, OutputProfile::KeyboardMouse);
        assert_eq!(
            MappingSettings::default().profile,
            OutputProfile::JoyConPair
        );
    }
}

#[cfg(test)]
mod paired {
    use super::*;
    use crate::{Button, GyroSource};
    #[test]
    fn saved_pro_migrates_and_motion_priority_never_swaps_controls() {
        let old: MappingSettings = serde_json::from_str(r#"{"profile":"pro_controller"}"#).unwrap();
        assert_eq!(old.profile, OutputProfile::JoyConPair);
        assert_eq!(old.gyro_source, GyroSource::Right);
        for priority in [GyroSource::Left, GyroSource::Right, GyroSource::Independent] {
            let settings = MappingSettings {
                gyro_source: priority,
                ..old.clone()
            };
            let saved = serde_json::to_string(&settings).unwrap();
            assert_eq!(
                serde_json::from_str::<MappingSettings>(&saved).unwrap(),
                settings
            );
            let mut e = MappingEngine::new(settings, OperatingMode::BothControllers);
            let sample = |side, name: &str, b, n| ControlInput {
                side,
                controller_id: name.into(),
                buttons: [b].into_iter().collect(),
                stick_raw: [n; 2],
                received_micros: 100,
                optical: None,
            };
            e.apply_sample(sample(Side::Left, "l", Button::Sl, 123), [1; 3], [10; 3]);
            e.apply_sample(sample(Side::Right, "r", Button::Sr, 345), [2; 3], [20; 3]);
            let p = &e.last_pad;
            assert_eq!((p.left, p.right, p.rails), ([123; 2], [345; 2], [32, 16]));
            let (l, r) = match priority {
                GyroSource::Left => (1, 1),
                GyroSource::Right => (2, 2),
                GyroSource::Independent => (1, 2),
            };
            assert_eq!(
                (p.left_gyro, p.gyro, p.left_accel, p.accel),
                ([l; 3], [r; 3], [l * 10; 3], [r * 10; 3])
            );
            e.release_controller(&"l".into());
            assert_eq!(e.last_pad.gyro, [2; 3]);
            assert_eq!(e.last_pad.left, [2048; 2]);
            assert_eq!(e.last_pad.rails, [0, 16]);
            e.expire(600_000, 500_000);
            assert_eq!(e.last_pad, GamepadState::default());
        }
    }
}
