use crate::{
    Button, ControlInput, ControllerId, GamepadState, MappingSettings, OperatingMode, OutputEvent,
    OutputProfile, SCROLL_DOWN, SCROLL_UP, Side,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
struct Source {
    stick: StickState,
    input: ControlInput,
    imu: ([i16; 3], [i16; 3]),
    fraction_x: f64,
    fraction_y: f64,
}

#[derive(Debug, Clone, Default)]
struct StickState {
    blocked: bool,
    active: Option<Button>,
    pending: Option<(Button, u64)>,
    wheel: i16,
    repeat_at: u64,
}

impl StickState {
    fn update(&mut self, input: &ControlInput, deadzone: f64) {
        let click = if input.side == Side::Left {
            Button::StickLeft
        } else {
            Button::StickRight
        };
        let [x, y] = input.stick_raw.map(|v| axis(v, 0.0));
        let magnitude = x.abs().max(y.abs());
        let threshold = deadzone.max(0.45);
        if input.buttons.contains(&click) {
            self.blocked = true;
            self.active = None;
            self.pending = None;
        } else if magnitude <= 0.25 {
            self.active = None;
            self.pending = None;
            self.blocked = false;
        } else if !self.blocked {
            let dir = if x.abs() > y.abs() {
                if x > 0.0 {
                    Button::StickEast
                } else {
                    Button::StickWest
                }
            } else if y > 0.0 {
                Button::StickUp
            } else {
                Button::StickDown
            };
            if self.active == Some(dir) && magnitude > threshold * 0.65 {
                return;
            }
            self.active = None;
            // Require a dominant axis and a stable tilt before committing a click or scroll.
            if magnitude < threshold || x.abs().min(y.abs()) > magnitude * 0.85 {
                self.pending = None;
            } else if let Some((last, start)) = self.pending
                && last == dir
            {
                if input.received_micros.saturating_sub(start) >= 24_000 {
                    self.active = Some(dir);
                    self.pending = None;
                }
            } else {
                self.pending = Some((dir, input.received_micros));
            }
        }
    }

    fn scroll(&mut self, wheel: i16, now: u64) -> i16 {
        if wheel != self.wheel {
            self.wheel = wheel;
            self.repeat_at = now.saturating_add(300_000);
            wheel
        } else if wheel != 0 && now >= self.repeat_at {
            self.repeat_at = now.saturating_add(90_000);
            wheel
        } else {
            0
        }
    }
}

impl Source {
    fn pressed(&self, b: Button) -> bool {
        if b.is_direction() {
            self.stick.active == Some(b)
        } else {
            self.input.buttons.contains(&b)
        }
    }
}

impl MappingSettings {
    fn routed(mut self) -> Self {
        if self.profile == OutputProfile::OpticalMouse {
            self.mouse_buttons = self
                .optical_bindings
                .take()
                .unwrap_or_else(|| self.optical_defaults());
        }
        self
    }
    fn uses_directions(&self, side: Side) -> bool {
        self.mouse_buttons
            .iter()
            .any(|b| b.side == side && b.button.is_direction())
            || (self.profile == OutputProfile::KeyboardMouse
                && self
                    .keys
                    .iter()
                    .any(|b| b.side == side && b.button.is_direction()))
    }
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
            settings: settings.routed(),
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
            source.stick = StickState::default();
            source.imu = ([0; 3], [0; 3]);
            source.fraction_x = 0.0;
            source.fraction_y = 0.0;
        }
        self.emit(0, 0)
    }

    pub fn set_settings(&mut self, settings: MappingSettings) -> Vec<OutputEvent> {
        let changed = self.settings.profile != settings.profile;
        self.settings = settings.routed();
        for source in self.sources.values_mut() {
            source.stick = StickState::default();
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
                stick: StickState::default(),
                input: input.clone(),
                imu: ([0; 3], [0; 3]),
                fraction_x: 0.0,
                fraction_y: 0.0,
            });
        source.input = input;
        source.imu = (gyro, accel);
        let side = source.input.side;
        let mut wheel = 0;
        if self.mode.includes(side) && self.settings.profile != OutputProfile::JoyConPair {
            source
                .stick
                .update(&source.input, self.settings.stick_deadzone);
            let mut step = 0;
            for b in &self.settings.mouse_buttons {
                if b.side == side && source.pressed(b.button) {
                    step |= match b.mask {
                        SCROLL_UP => 1,
                        SCROLL_DOWN => 2,
                        _ => 0,
                    };
                }
            }
            wheel = source.stick.scroll(
                match step {
                    1 => 1,
                    2 => -1,
                    _ => 0,
                },
                source.input.received_micros,
            );
        }
        let mut dx = 0.0;
        let mut dy = 0.0;
        if self.mode.includes(source.input.side) && source.input.side == Side::Right {
            if self.settings.profile == OutputProfile::KeyboardMouse
                && self.settings.right_stick_mouse
                && !self.settings.uses_directions(Side::Right)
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
        self.emit_motion(dx, dy, wheel)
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
            let age = now_micros.saturating_sub(s.input.received_micros);
            // A missing report must not drive a continuous turn until the button timeout.
            if age >= 50_000 {
                s.imu.0 = [0; 3];
            }
            let fresh = age <= timeout_micros;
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
            if profile != OutputProfile::JoyConPair {
                for b in &self.settings.mouse_buttons {
                    if b.side == input.side && b.mask <= 31 && source.pressed(b.button) {
                        mouse |= b.mask;
                    }
                }
            }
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
                    if binding.side == input.side && source.pressed(binding.button) {
                        keys.insert(binding.usage);
                    }
                }
            }
            if self.settings.left_stick_wasd
                && !self.settings.uses_directions(Side::Left)
                && input.side == Side::Left
            {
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
        (pad.left_gyro, pad.left_accel) = left.unwrap_or_default();
        (pad.gyro, pad.accel) = right.unwrap_or_default();
        // Suppress only angular velocity. Never mirror or fail over to the other hand.
        if self.mode == OperatingMode::BothControllers
            && self.settings.profile == OutputProfile::JoyConPair
        {
            match self.settings.gyro_source {
                GyroSource::Left => pad.gyro = [0; 3],
                GyroSource::Right => pad.left_gyro = [0; 3],
                GyroSource::Independent => {}
            }
        }
        (keys, mouse, pad)
    }

    fn emit(&mut self, dx: i32, dy: i32) -> Vec<OutputEvent> {
        self.emit_motion(dx, dy, 0)
    }
    fn emit_motion(&mut self, dx: i32, dy: i32, wheel: i16) -> Vec<OutputEvent> {
        let (keys, buttons, pad) = self.aggregate();
        let mut events = Vec::with_capacity(2);
        if keys != self.last_keys {
            events.push(OutputEvent::Keyboard {
                pressed: keys.iter().copied().collect(),
            });
            self.last_keys = keys;
        }
        if buttons != self.last_buttons || dx != 0 || dy != 0 || wheel != 0 {
            events.push(OutputEvent::Mouse {
                buttons,
                dx,
                dy,
                wheel,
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
    fn tilt(time: u64, xy: [u16; 2], click: bool) -> ControlInput {
        let mut sample = input("r", Side::Right, time, &[]);
        sample.stick_raw = xy;
        if click {
            sample.buttons.insert(Button::StickRight);
        }
        sample
    }
    fn mouse(buttons: u8, wheel: i16) -> Vec<OutputEvent> {
        vec![OutputEvent::Mouse {
            buttons,
            dx: 0,
            dy: 0,
            wheel,
            horizontal_wheel: 0,
        }]
    }
    fn optical_engine() -> MappingEngine {
        let settings: MappingSettings =
            serde_json::from_str(r#"{"profile":"optical_mouse"}"#).unwrap();
        MappingEngine::new(settings, OperatingMode::BothControllers)
    }
    #[test]
    fn optical_stick_scrolls_by_time_and_navigates_once() {
        for (xy, step) in [([2048, 3200], 1), ([2048, 900], -1)] {
            let mut e = optical_engine();
            assert!(e.apply(tilt(1, xy, false)).is_empty());
            assert!(e.apply(tilt(24000, xy, false)).is_empty());
            assert_eq!(e.apply(tilt(24001, xy, false)), mouse(0, step));
            assert!(e.apply(tilt(324000, xy, false)).is_empty());
            assert_eq!(e.apply(tilt(324001, xy, false)), mouse(0, step));
            assert!(e.apply(tilt(414000, xy, false)).is_empty());
            assert_eq!(e.apply(tilt(414001, xy, false)), mouse(0, step));
            assert!(e.apply(tilt(414002, [2048; 2], false)).is_empty());
        }
        for (x, mask) in [(800, 8), (3300, 16)] {
            let mut e = optical_engine();
            assert!(e.apply(tilt(1, [x, 2048], false)).is_empty());
            assert_eq!(e.apply(tilt(25001, [x, 2048], false)), mouse(mask, 0));
            assert!(e.apply(tilt(600000, [x, 2048], false)).is_empty());
            assert_eq!(e.release_controller(&"r".into()), mouse(0, 0));
        }
    }
    #[test]
    fn stick_click_blocks_wobble_until_neutral() {
        let mut e = optical_engine();
        for (time, xy) in [
            (1, [2900, 2048]),
            (30000, [2900, 2048]),
            (60000, [3300; 2]),
            (90000, [3300; 2]),
            (100000, [3400, 2048]),
        ] {
            assert!(e.apply(tilt(time, xy, false)).is_empty());
        }
        assert_eq!(e.apply(tilt(119000, [3400, 2048], true)), mouse(4, 0));
        assert!(e.apply(tilt(180000, [2048, 3900], true)).is_empty());
        assert_eq!(e.apply(tilt(200000, [2048, 3900], false)), mouse(0, 0));
        assert!(e.apply(tilt(270000, [2048, 3900], false)).is_empty());
        assert!(e.apply(tilt(280000, [2048; 2], false)).is_empty());
        assert!(e.apply(tilt(290000, [2048, 3900], false)).is_empty());
        assert_eq!(e.apply(tilt(320000, [2048, 3900], false)), mouse(0, 1));
    }
    #[test]
    fn custom_directions_replace_analog_fallbacks() {
        let mut m = desktop();
        m.keys.push(KeyBinding {
            side: Side::Left,
            button: Button::StickWest,
            usage: 0x28,
        });
        m.mouse_buttons.push(crate::MouseBinding {
            side: Side::Right,
            button: Button::StickEast,
            mask: 2,
        });
        let mut e = MappingEngine::new(m, OperatingMode::BothControllers);
        let mut l = input("l", Side::Left, 1, &[]);
        l.stick_raw = [700, 2048];
        assert!(e.apply(l.clone()).is_empty());
        l.received_micros = 25000;
        assert_eq!(
            e.apply(l),
            [OutputEvent::Keyboard {
                pressed: vec![0x28]
            }]
        );
        assert!(e.apply(tilt(1, [3600, 2048], false)).is_empty());
        assert_eq!(e.apply(tilt(25000, [3600, 2048], false)), mouse(2, 0));
        assert_eq!(e.set_mode(OperatingMode::Paused).len(), 2);
    }
    #[test]
    fn optical_left_binding_survives_save_and_does_not_replay_wheel() {
        let mut config = crate::BridgeConfig::default();
        config.mapping.profile = OutputProfile::OpticalMouse;
        config.mapping.optical_bindings = Some(vec![crate::MouseBinding {
            side: Side::Left,
            button: Button::StickDown,
            mask: SCROLL_DOWN,
        }]);
        let saved = serde_json::to_string(&config).unwrap();
        let loaded: crate::BridgeConfig = serde_json::from_str(&saved).unwrap();
        loaded.validate().unwrap();
        let mut e = MappingEngine::new(loaded.mapping, OperatingMode::BothControllers);
        let mut l = input("l", Side::Left, 1, &[]);
        l.stick_raw = [2048, 700];
        e.apply(l.clone());
        l.received_micros = 25000;
        assert_eq!(e.apply(l), mouse(0, -1));
        assert!(e.apply(tilt(500000, [2048, 3500], false)).is_empty());
        assert!(e.apply(tilt(550000, [2048, 3500], false)).is_empty());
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
    fn gyro_loss_never_selects_the_other_hand_or_releases_fresh_buttons() {
        let mut e = MappingEngine::new(MappingSettings::default(), OperatingMode::BothControllers);
        e.apply_sample(held(Side::Right, 1), [12; 3], [3; 3]);
        e.apply_sample(held(Side::Left, 49_000), [33; 3], [4; 3]);
        assert_eq!(e.last_pad.left_gyro, [0; 3]);
        assert_eq!(e.last_pad.gyro, [12; 3]);
        e.expire(50_001, 500_000);
        assert_eq!(e.last_pad.gyro, [0; 3]);
        assert_eq!(e.last_pad.buttons.len(), 2);
        e.release_controller(&"r".into());
        assert_eq!(e.last_pad.left_gyro, [0; 3]);
        e.apply_sample(held(Side::Right, 60_000), [23; 3], [3; 3]);
        assert_eq!(e.last_pad.gyro, [23; 3]);
        assert_eq!(e.last_pad.left_accel, [4; 3]);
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
                GyroSource::Left => (1, 0),
                GyroSource::Right => (0, 2),
                GyroSource::Independent => (1, 2),
            };
            assert_eq!(
                (p.left_gyro, p.gyro, p.left_accel, p.accel),
                ([l; 3], [r; 3], [10; 3], [20; 3])
            );
            e.release_controller(&"l".into());
            assert_eq!(e.last_pad.gyro, [r; 3]);
            assert_eq!(e.last_pad.left_gyro, [0; 3]);
            assert_eq!(e.last_pad.left, [2048; 2]);
            assert_eq!(e.last_pad.rails, [0, 16]);
            e.expire(600_000, 500_000);
            assert_eq!(e.last_pad, GamepadState::default());
        }
    }
}
