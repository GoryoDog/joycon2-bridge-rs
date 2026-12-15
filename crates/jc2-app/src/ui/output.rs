//! Native output and calibration controls. Changes are staged in the working
//! mapping until Apply. A preset never owns a controller or sensor permission.
use eframe::egui::{self, Align, Frame, Layout, Ui};
use jc2_core::{ControllerSettings, MappingSettings, OutputProfile, Side};

use super::{
    ControllerView, EngineCommand, NativeApp,
    widgets::{self, ButtonSpec, SliderSpec, caption, heading},
};

fn preset_copy(mapping: &MappingSettings) -> MappingSettings {
    MappingSettings {
        profile: OutputProfile::KeyboardMouse,
        magnetic_input: false,
        auto_magnetic: false,
        auto_gyro: false,
        ..mapping.clone()
    }
}

impl NativeApp {
    fn apply_control(&mut self, ui: &mut Ui) {
        let enabled =
            self.loaded && self.status_known && !self.action_pending && self.mapping_dirty;
        let (response, activate) = widgets::button(
            ui,
            "apply-changes",
            ButtonSpec::secondary("Apply changes", 152.0).enabled(enabled),
            self.effects(),
        );
        self.layout.controls.push(response.rect);
        if activate {
            self.apply_mapping(ui.ctx());
        }
    }

    pub(super) fn output_page(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        ui.add_enabled_ui(self.loaded && self.status_known && !self.action_pending, |ui| {
            heading(ui, "Output");
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                // Keep the selector and Apply reachable together on smaller windows.
                ui.allocate_ui_with_layout(
                    egui::vec2((ui.available_width() - 180.0).clamp(410.0, 672.0),48.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        let selection = widgets::segmented(
                            ui, "output-profile", &mut self.config.mapping.profile, [
                                (OutputProfile::JoyConPair, "Joy-Con pair"),
                                (OutputProfile::OpticalMouse, "Optical mouse"),
                                (OutputProfile::KeyboardMouse, "Keys & mouse"),
                            ], effects, ui.is_enabled(),
                        );
                        self.layout.profiles = Some(selection.rects);
                        self.layout.controls.extend(selection.rects);
                        self.mapping_dirty |= selection.changed;
                    },
                );
                self.apply_control(ui);
            });
            ui.add_space(8.0);
            match self.config.mapping.profile {
                OutputProfile::JoyConPair => {
                    caption(ui, "Pair the two virtual Joy-Con devices in Steam controller settings.");
                    ui.add_space(24.0);
                    Frame::new().fill(widgets::SURFACE).corner_radius(20).inner_margin(24).show(ui, |ui| {
                        ui.columns(2, |cols| {
                            heading(&mut cols[0], "Left Joy-Con 2");
                            caption(&mut cols[0], "Left stick, D-pad, L, ZL, Minus and Capture");
                            heading(&mut cols[1], "Right Joy-Con 2");
                            caption(&mut cols[1], "Right stick, A, B, X, Y, R, ZR, Plus and Home");
                        });
                    });
                    ui.add_space(16.0);
                    use jc2_core::GyroSource;
                    heading(ui, "Paired gyro");
                    ui.add_space(8.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width().min(672.0),48.0), Layout::top_down(Align::LEFT), |ui| {
                            let pick = widgets::segmented(ui, "paired-gyro", &mut self.config.mapping.gyro_source, [
                                (GyroSource::Left, "Prefer left"), (GyroSource::Right, "Prefer right"),
                                (GyroSource::Independent, "Independent"),
                            ], effects, ui.is_enabled());
                            self.layout.gyro = Some(pick.rects);
                            self.layout.controls.extend(pick.rects);
                            self.mapping_dirty |= pick.changed;
                        });
                    ui.add_space(8.0);
                    caption(ui, if self.config.mapping.gyro_source == GyroSource::Independent {
                        "Each Joy-Con sends its own motion. Steam chooses the primary gyro."
                    } else {
                        "Both halves share the selected motion. If that side disconnects, the other takes over."
                    });
                }
                OutputProfile::OpticalMouse => {
                    caption(ui, "The left side stays on the gamepad. Slide the right controller on a surface to move the pointer.");
                    ui.add_space(8.0);
                    let gain = widgets::slider(
                        ui, "optical-track", &mut self.config.mapping.optical_gain,
                        SliderSpec { label: "Optical sensitivity", range: 0.1..=3.0, suffix: "×" }, effects,
                    );
                    self.mapping_dirty |= gain.changed;
                    self.layout.controls.push(gain.track);
                    ui.add_space(8.0);
                    caption(ui, "Default right stick: scroll up/down, back/forward, click for middle.");
                    self.mouse_bindings(ui, true);
                }
                OutputProfile::KeyboardMouse => {
                    caption(ui, "Map controllers to desktop actions. Save a copy by name, then apply your changes.");
                    ui.add_space(16.0);
                    self.presets(ui);
                    ui.add_space(24.0);
                    self.mapping_editor(ui);
                    ui.add_space(16.0);
                    self.tuning(ui);
                }
            }
        });
        ui.add_space(24.0);
    }

    fn load_preset(&mut self, name: &str) {
        let Some(saved) = self.preferences.presets.get(name) else {
            return;
        };
        let active = &self.config.mapping;
        let mapping = MappingSettings {
            optical_bindings: active.optical_bindings.clone(),
            gyro_source: active.gyro_source,
            auto_gyro: active.auto_gyro,
            magnetic_input: active.magnetic_input,
            auto_magnetic: active.auto_magnetic,
            ..preset_copy(saved)
        };
        if let Err(error) = (jc2_core::BridgeConfig {
            mapping: mapping.clone(),
            ..self.config.clone()
        })
        .validate()
        {
            self.message = Some((error.to_string(), true));
            return;
        }
        self.mapping_dirty |= self.config.mapping != mapping;
        self.config.mapping = mapping;
        self.preset_name = name.to_owned();
    }

    fn save_preset(&mut self, context: &egui::Context) {
        let key = self.preset_name.trim();
        if key.is_empty() || key.chars().count() > 32 || key.chars().any(char::is_control) {
            self.message = Some((
                "Choose a preset name with 1–32 visible characters.".into(),
                true,
            ));
            return;
        }
        if let Err(error) = self.config.validate() {
            self.message = Some((error.to_string(), true));
            return;
        }
        self.preferences
            .presets
            .insert(key.to_owned(), preset_copy(&self.config.mapping));
        self.preset_name = key.to_owned();
        self.save_preferences(context);
    }

    fn presets(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        Frame::new()
            .fill(widgets::SURFACE)
            .corner_radius(20)
            .inner_margin(20)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let mut selected = None;
                    let has_saved = !self.preferences.presets.is_empty();
                    ui.add_enabled_ui(has_saved, |ui| {
                        egui::ComboBox::from_id_salt("saved-presets")
                            .width(156.0)
                            .selected_text("Load preset")
                            .show_ui(ui, |ui| {
                                for name in self.preferences.presets.keys() {
                                    if ui
                                        .selectable_label(self.preset_name.trim() == name, name)
                                        .clicked()
                                    {
                                        selected = Some(name.to_owned());
                                    }
                                }
                            });
                    });
                    if let Some(name) = selected {
                        self.load_preset(&name);
                    }
                    ui.add_sized(
                        [220.0, 40.0],
                        egui::TextEdit::singleline(&mut self.preset_name)
                            .vertical_align(Align::Center)
                            .margin(egui::Margin::symmetric(16, 8))
                            .char_limit(32)
                            .hint_text("Preset name"),
                    );
                    let known = self
                        .preferences
                        .presets
                        .contains_key(self.preset_name.trim());
                    if widgets::button(
                        ui,
                        "save-preset",
                        ButtonSpec::secondary(
                            if known {
                                "Update preset"
                            } else {
                                "Save preset"
                            },
                            136.0,
                        )
                        .enabled(!self.preset_name.trim().is_empty() && !self.preferences_pending),
                        effects,
                    )
                    .1
                    {
                        self.save_preset(ui.ctx());
                    }
                    if widgets::button(
                        ui,
                        "delete-preset",
                        ButtonSpec::secondary("Delete", 84.0)
                            .quiet()
                            .enabled(known && !self.preferences_pending),
                        effects,
                    )
                    .1
                    {
                        self.pending_delete = Some(self.preset_name.trim().to_owned());
                    }
                });
            });
    }

    pub(super) fn sensor_actions(
        &mut self,
        ui: &mut Ui,
        controller: &ControllerSettings,
        view: Option<&ControllerView>,
    ) {
        let effects = self.effects();
        let real = self.running() && !self.mock_mode && !self.action_pending;
        let streaming = real && view.is_some_and(|v| v.state == "streaming");
        let saved = controller.gyro_bias_calibrated || controller.magnetic_calibration.is_some();
        let can_clear = real
            || (!self.running()
                && self.status_known
                && !self.action_pending
                && !self.mock_mode
                && saved);
        let id = &controller.id;
        ui.horizontal_wrapped(|ui| {
            if widgets::button(
                ui,
                ("gyro", id),
                ButtonSpec::secondary("Calibrate gyro", 132.0)
                    .compact()
                    .enabled(streaming),
                effects,
            )
            .1
            {
                self.command(
                    ui.ctx(),
                    EngineCommand::CalibrateGyro {
                        controller_id: id.clone(),
                    },
                );
            }
            if self.config.mapping.magnetic_input
                && widgets::button(
                    ui,
                    ("magnetic", id),
                    ButtonSpec::secondary("Magnetometer", 132.0)
                        .compact()
                        .enabled(streaming),
                    effects,
                )
                .1
            {
                self.command(
                    ui.ctx(),
                    EngineCommand::CalibrateMagnetic {
                        controller_id: id.clone(),
                    },
                );
            }
            if widgets::button(
                ui,
                ("reset", id),
                ButtonSpec::secondary("Clear", 64.0)
                    .compact()
                    .quiet()
                    .enabled(can_clear),
                effects,
            )
            .1
            {
                self.pending_clear = Some(id.clone());
            }
        });
        if let Some(v) = view {
            if v.calibration != "Preview only" {
                caption(ui, format!("Gyro · {}", v.calibration));
            }
            if self.config.mapping.magnetic_input && v.magnetic_status != "Preview only" {
                caption(ui, format!("Magnetic · {}", v.magnetic_status));
            }
        } else {
            if controller.gyro_bias_calibrated {
                caption(ui, "Gyro calibration saved");
            }
            if controller.magnetic_calibration.is_some() {
                caption(ui, "Magnetic calibration saved");
            }
        }
    }

    pub(super) fn sensor_options(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        let idle = !self.running();
        ui.add_enabled_ui(self.loaded && self.status_known && !self.action_pending, |ui| {
            ui.horizontal_wrapped(|ui| {
                heading(ui, "Motion calibration");
                self.apply_control(ui);
            });
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 32.0;
            ui.columns(2, |cols| {
                let mapping = &mut self.config.mapping;
                self.mapping_dirty |= widgets::switch_row(
                    &mut cols[0], "auto-gyro", "Auto gyro at connection", &mut mapping.auto_gyro, effects,
                ).changed();
                caption(&mut cols[0], "Keep still for 3 seconds. Auto uses the saved reference once per connection.");
                self.mapping_dirty |= cols[1].add_enabled_ui(idle, |ui| {
                    widgets::switch_row(ui, "magnetic-input", "Magnetic input · experimental", &mut mapping.magnetic_input, effects).changed()
                }).inner;
                if !mapping.magnetic_input { mapping.auto_magnetic = false; }
                caption(&mut cols[1], "Stop to change magnetic options. Support varies. Heading stays unchanged.");
                if mapping.magnetic_input {
                    self.mapping_dirty |= cols[1].add_enabled_ui(idle, |ui| {
                        widgets::switch_row(ui, "auto-magnetic", "Auto magnetic calibration", &mut mapping.auto_magnetic, effects).changed()
                    }).inner;
                    caption(&mut cols[1], "Auto uses available magnetic samples without pausing input.");
                }
            });
            if self.config.mapping.magnetic_input && self.setup_open {
                caption(ui, "Rotate on all axes. Only manual magnetic calibration pauses that side for up to 60 seconds.");
            }
            if self.setup_open {
                caption(ui, "Hide setup to see sensor controls. Start with real controllers to calibrate.");
            }
        });
    }

    pub(super) fn review_removal(&mut self, context: &egui::Context) {
        let (title, detail, action) = if let Some(name) = &self.pending_delete {
            (
                "Delete preset?",
                format!(
                    "Remove “{name}” from saved presets? Your current bindings will stay in place."
                ),
                "Delete preset",
            )
        } else if let Some(id) = &self.pending_clear {
            let Some(controller) = self.config.controllers.iter().find(|c| &c.id == id) else {
                self.pending_clear = None;
                return;
            };
            let side = match controller.side {
                Side::Left => "left",
                Side::Right => "right",
            };
            (
                "Clear calibration?",
                format!(
                    "Cancel calibration and clear both gyro and magnetic settings for the {side} controller."
                ),
                "Clear both",
            )
        } else {
            return;
        };
        let mut confirm = false;
        let response = egui::Modal::new(egui::Id::new("review-removal"))
            .frame(
                Frame::window(&context.style())
                    .inner_margin(24)
                    .corner_radius(20),
            )
            .backdrop_color(egui::Color32::from_black_alpha(62))
            .show(context, |ui| {
                ui.set_width((context.content_rect().width() - 88.0).clamp(290.0, 460.0));
                heading(ui, title);
                ui.label(detail);
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    confirm = widgets::button(
                        ui,
                        "confirm-removal",
                        ButtonSpec::primary(action).enabled(!self.action_pending),
                        self.effects(),
                    )
                    .1;
                    if widgets::button(
                        ui,
                        "cancel-removal",
                        ButtonSpec::secondary("Cancel", 100.0).quiet(),
                        self.effects(),
                    )
                    .1
                    {
                        ui.close();
                    }
                });
            });
        if response.should_close() {
            self.pending_clear = None;
            self.pending_delete = None;
        } else if confirm {
            self.confirm_removal(context);
        }
    }

    fn confirm_removal(&mut self, context: &egui::Context) {
        if let Some(name) = self.pending_delete.take() {
            self.preferences.presets.remove(&name);
            self.preset_name.clear();
            self.save_preferences(context);
        } else if let Some(controller_id) = self.pending_clear.take() {
            if self.mock_mode || !self.status_known {
                return;
            }
            if self.running() {
                self.command(context, EngineCommand::ClearCalibration { controller_id });
            } else if let Some(c) = self
                .config
                .controllers
                .iter_mut()
                .find(|c| c.id == controller_id)
            {
                c.gyro_bias_calibrated = false;
                c.gyro_bias_radians_per_second = [0.0; 3];
                c.magnetic_calibration = None;
                self.save_setup(context);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Preferences;
    use std::path::PathBuf;

    #[test]
    fn confirmed_clear_is_inert_in_simulation_and_resets_only_one_real_peer_offline() {
        let mut app = NativeApp::new(PathBuf::new(), PathBuf::new());
        let context = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        app.config_path = folder.path().join("bridge.json");
        app.status_known = true;
        app.mock_mode = true;
        for side in &mut app.config.controllers {
            side.gyro_bias_calibrated = true;
            side.gyro_bias_radians_per_second = [0.01; 3];
            side.magnetic_calibration = Some(jc2_core::MagneticCalibration {
                center: [1.0; 3],
                radius: [300.0; 3],
                rms: 0.01,
            });
        }
        let before = app.config.controllers.clone();
        app.pending_clear = Some(before[0].id.clone());
        app.confirm_removal(&context);
        assert_eq!(app.config.controllers, before);
        assert!(!app.action_pending && !app.config_path.exists());
        app.mock_mode = false;
        app.pending_clear = Some(before[0].id.clone());
        app.confirm_removal(&context);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.action_pending {
            assert!(std::time::Instant::now() < end);
            app.drain_jobs(&context);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let stored: jc2_core::BridgeConfig = crate::storage::read_json(&app.config_path).unwrap();
        assert_eq!(stored.controllers[1], before[1]);
        assert_eq!(stored.controllers[0].gyro_bias_radians_per_second, [0.0; 3]);
        assert!(!stored.controllers[0].gyro_bias_calibrated);
        assert!(stored.controllers[0].magnetic_calibration.is_none());
    }

    #[test]
    fn named_preset_round_trip_preserves_sensor_policy_and_bound_controls() {
        let mut app = NativeApp::new(PathBuf::new(), PathBuf::new());
        let context = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        app.state_dir = folder.path().to_owned();
        let path = folder.path().join("ui-preferences.json");
        let before = app.config.controllers.clone();
        app.preset_name = "  Flight  ".into();
        app.config.mapping.profile = OutputProfile::KeyboardMouse;
        app.config.mapping.keys[0].usage = 0x55;
        app.config.mapping.mouse_buttons[0].mask = 8;
        app.config.mapping.optical_gain = 1.5;
        app.config.mapping.magnetic_input = true;
        app.config.mapping.auto_magnetic = true;
        app.save_preset(&context);
        let wait = |app: &mut NativeApp| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while app.preferences_pending {
                assert!(std::time::Instant::now() < end);
                app.drain_jobs(&context);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        app.preferences.scale = 1.25;
        app.save_preferences(&context);
        wait(&mut app);
        let mut preferences: Preferences = crate::storage::read_json(&path).unwrap();
        assert_eq!(preferences.scale, 1.25);
        let saved = preferences.presets.get_mut("Flight").unwrap();
        assert!(!saved.auto_magnetic && !saved.magnetic_input);
        saved.auto_magnetic = true;
        saved.magnetic_input = true;
        app.config.mapping = MappingSettings {
            auto_gyro: true,
            ..Default::default()
        };
        app.preferences = preferences;
        app.load_preset("Flight");
        let current = app.config.mapping.clone();
        assert_eq!(current.profile, OutputProfile::KeyboardMouse);
        assert_eq!(current.keys[0].usage, 0x55);
        assert_eq!(current.mouse_buttons[0].mask, 8);
        assert_eq!(current.optical_gain, 1.5);
        assert!(current.auto_gyro && !current.auto_magnetic && !current.magnetic_input);
        assert_eq!(app.config.controllers, before);
        assert!(app.mapping_dirty);
        app.pending_delete = Some("Flight".into());
        app.confirm_removal(&context);
        wait(&mut app);
        let after: Preferences = crate::storage::read_json(&path).unwrap();
        assert!(after.presets.is_empty());
        assert_eq!(current, app.config.mapping);
        let old: Preferences = serde_json::from_str(r#"{"scale":1.25}"#).unwrap();
        assert!(old.presets.is_empty());
    }
}
