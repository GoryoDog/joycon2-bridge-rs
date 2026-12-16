use std::path::PathBuf;

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use jc2_core::{
    Button, KeyBinding, MouseBinding, OperatingMode, OutputProfile, SCROLL_DOWN, SCROLL_UP, Side,
};
use jc2_transport::BluetoothAddressKind;

use super::{
    NativeApp, Page,
    widgets::{self, ButtonSpec, SliderSpec, caption, heading},
};
use crate::ipc::EngineCommand;

impl NativeApp {
    pub(super) fn render(&mut self, context: &egui::Context) {
        self.layout.controls.clear();
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(widgets::BACKGROUND)
                    .inner_margin(Margin::same(32)),
            )
            .show(context, |ui| {
                self.header(ui);
                if let Some(progress) = &self.study_progress {
                    ui.add_space(8.);
                    ui.heading(progress.lock().unwrap().as_str());
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(200));
                }
                ui.add_space(24.0);
                self.toolbar(ui);
                ui.add_space(24.0);
                egui::ScrollArea::vertical()
                    .id_salt(("controller-workspace", self.page as u8))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some((message, error)) = &self.message {
                            let abbreviated: String = message.chars().take(220).collect();
                            let notice = Frame::new()
                                .fill(if *error {
                                    Color32::from_rgb(255, 244, 241)
                                } else {
                                    Color32::from_rgb(242, 246, 252)
                                })
                                .corner_radius(12)
                                .inner_margin(Margin::same(16))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(abbreviated).color(if *error {
                                        widgets::ERROR
                                    } else {
                                        widgets::TEXT
                                    }));
                                    if message.chars().count() > 220 {
                                        egui::CollapsingHeader::new("Details")
                                            .id_salt("message-details")
                                            .show(ui, |ui| {
                                                ui.label(message);
                                            });
                                    }
                                });
                            if self.reveal_message {
                                self.reveal_message = false;
                                notice.response.scroll_to_me(Some(Align::Min));
                            }
                            ui.add_space(16.0);
                        }
                        match self.page {
                            Page::Workspace => self.workspace(ui),
                            Page::Output => self.output_page(ui),
                            Page::Diagnostics => self.diagnostics(ui),
                        }
                    });
            });
        self.appearance(context);
        self.review_adapter(context);
        self.review_wake(context);
        self.review_removal(context);
    }

    fn header(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Joy-Con 2 Bridge").size(30.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button(
                    ui,
                    "appearance",
                    ButtonSpec::secondary("Appearance", 112.0).quiet(),
                    effects,
                )
                .1
                {
                    self.appearance_open = true;
                }
                for (page, title, width) in [
                    (Page::Diagnostics, "Diagnostics", 112.0),
                    (Page::Output, "Output", 88.0),
                    (Page::Workspace, "Controllers", 112.0),
                ] {
                    if widgets::button(
                        ui,
                        title,
                        ButtonSpec::secondary(title, width).current(page == self.page),
                        effects,
                    )
                    .1
                    {
                        self.page = page;
                    }
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let running = self.running();
        let complete = self.config.missing_setup().is_empty() && self.radios_ready();
        let effects = self.effects();
        let label = if self.action_pending {
            "Working…"
        } else if running {
            "Stop"
        } else if self.mock_mode && !self.preview() {
            "Start preview"
        } else {
            "Start"
        };
        let enabled = self.loaded
            && self.status_known
            && !self.action_pending
            && (running || self.mock_mode || complete)
            && self.scanning.is_empty();
        ui.horizontal(|ui| {
            let available = (ui.available_width() - 176.0).max(200.0);
            ui.allocate_ui_with_layout(
                vec2(available, 48.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    heading(
                        ui,
                        if running {
                            "Bridge is running"
                        } else if !self.scanning.is_empty() {
                            "Looking for Joy-Con 2"
                        } else if self.restart_required {
                            "Restart Windows to finish setup"
                        } else if complete {
                            "Ready to connect"
                        } else {
                            "Set up your controllers"
                        },
                    );
                    if self.preview() {
                        caption(ui, "Preview · simulated controllers · no device access");
                    } else if !self.scanning.is_empty() {
                        caption(
                            ui,
                            "Hold SYNC until the lights move. Switch off to stop scanning.",
                        );
                    } else if self.snapshot.as_ref().is_some_and(|snapshot| snapshot.mock) {
                        caption(ui, "Simulation is active. No desktop input is sent.");
                    } else if self.restart_required && !running {
                        caption(
                            ui,
                            "Reopen the bridge after restarting, then check both adapters.",
                        );
                    } else if running {
                        caption(ui, "You can close this window. Your controls keep working.");
                    } else {
                        caption(
                            ui,
                            "Choose an adapter and controller for each side, then start.",
                        );
                    }
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (response, activated) = widgets::button(
                    ui,
                    "engine-action",
                    ButtonSpec::primary(label).enabled(enabled),
                    effects,
                );
                self.layout.primary = Some(response.rect);
                self.layout.controls.push(response.rect);
                if activated {
                    self.start_or_stop(ui.ctx());
                }
            });
        });
    }

    fn workspace(&mut self, ui: &mut Ui) {
        heading(ui, "Operation mode");
        ui.add_space(8.0);
        let effects = self.effects();
        let mut mode = self.config.mode;
        let response =
            widgets::mode_selector(ui, &mut mode, effects, self.loaded && !self.action_pending);
        self.layout.modes = Some(response.rects);
        self.layout.controls.extend(response.rects);
        if response.changed {
            self.change_mode(ui.ctx(), mode);
        }
        ui.add_space(8.0);
        caption(
            ui,
            match mode {
                OperatingMode::BothControllers => match self.config.mapping.profile {
                    _ if self.mapping_dirty => {
                        "Output changes are pending. Apply them to update your controls."
                    }
                    OutputProfile::JoyConPair => {
                        "Send left and right Joy-Con controls to Steam Input."
                    }
                    OutputProfile::OpticalMouse => {
                        "Use the left controller as a gamepad and the right as an optical mouse."
                    }
                    OutputProfile::KeyboardMouse => "Use both controllers for keyboard and mouse.",
                },
                OperatingMode::LeftControllerOnly => {
                    "Use the left controller. The right stays connected."
                }
                OperatingMode::Paused => "All output is paused. Connections stay open.",
            },
        );
        ui.add_space(24.0);
        self.controller_group(ui);
        ui.add_space(24.0);
        self.sensor_options(ui);
        ui.add_space(24.0);
        if self
            .capture
            .as_ref()
            .is_some_and(|c| c.options.state == "sensors")
        {
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
    }

    fn controller_group(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        Frame::new()
            .fill(widgets::SURFACE)
            .corner_radius(20)
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    heading(ui, "Controllers");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::button(
                            ui,
                            "connection-settings",
                            ButtonSpec::secondary(
                                if self.setup_open {
                                    "Hide setup"
                                } else {
                                    "Connection setup · WinUSB"
                                },
                                if self.setup_open { 156.0 } else { 224.0 },
                            )
                            .compact()
                            .enabled(self.scanning.is_empty())
                            .quiet(),
                            effects,
                        )
                        .1
                        {
                            self.setup_open = !self.setup_open;
                        }
                        if self.setup_open
                            && widgets::button(
                                ui,
                                "refresh-adapters",
                                ButtonSpec::secondary(
                                    if self.adapters_pending {
                                        "Refreshing…"
                                    } else {
                                        "Refresh adapters"
                                    },
                                    160.0,
                                )
                                .compact()
                                .quiet()
                                .enabled(
                                    !self.running()
                                        && !self.action_pending
                                        && self.scanning.is_empty()
                                        && !self.adapters_pending,
                                ),
                                effects,
                            )
                            .1
                        {
                            self.refresh_adapters(ui.ctx());
                        }
                    });
                });
                ui.add_space(16.0);
                let count = self.config.controllers.len();
                for start in (0..count).step_by(2) {
                    ui.columns(2, |columns| {
                        for (column, index) in (start..(start + 2).min(count)).enumerate() {
                            columns[column].push_id(index, |ui| self.controller_tile(ui, index));
                        }
                    });
                    if start + 2 < count {
                        ui.add_space(24.0);
                    }
                }
                if self.setup_open {
                    ui.add_space(24.0);
                    if self.capture.as_ref().is_some_and(|c| c.options.state == "scanning") {
                        ui.scroll_to_cursor(Some(Align::BOTTOM));
                    }
                    self.output_setup(ui);
                } else if self.config.mapping.magnetic_input {
                    ui.add_space(8.0);
                    caption(ui, "Rotate on all axes. Only manual magnetic calibration pauses that side for up to 60 seconds.");
                }
            });
    }

    pub(super) fn set_controller_peer(&mut self, index: usize, address: &str, random: bool) {
        let controller = &mut self.config.controllers[index];
        let address = address.trim();
        let previous = controller.bluetooth_address.as_deref().unwrap_or_default();
        // Fixed bias belongs to the physical peer, including its BLE address type.
        if !previous.trim().eq_ignore_ascii_case(address) || controller.address_is_random != random
        {
            controller.gyro_bias_radians_per_second = [0.0; 3];
            controller.gyro_bias_calibrated = false;
            controller.magnetic_calibration = None;
        }
        controller.bluetooth_address = (!address.is_empty()).then(|| address.to_ascii_uppercase());
        controller.address_is_random = random;
        self.setup_dirty = true;
    }

    fn wake_target(&self, index: usize) -> Option<jc2_transport::AdapterBinding> {
        let c = self.config.controllers.get(index)?;
        let adapter = self
            .config
            .adapters
            .iter()
            .position(|a| a.id == c.adapter_id)?;
        if self.running()
            || self.action_pending
            || !self.loaded
            || !self.status_known
            || self.mock_mode
            || self.adapters_pending
            || !self.scanning.is_empty()
            || !self.radio_ready(adapter)
        {
            return None;
        }
        let (binding, _) = crate::runtime::binding(&self.config, index, false).ok()?;
        binding.peer.hci_octets().ok()?;
        Some(binding)
    }

    fn review_wake(&mut self, ctx: &egui::Context) {
        let Some((index, expected)) = self.wake_review.clone() else {
            return;
        };
        if self.wake_target(index).as_ref() != Some(&expected) {
            self.wake_review = None;
            return;
        }
        let mut accepted = false;
        let modal=egui::Modal::new(egui::Id::new("wake-review"))
            .frame(Frame::window(&ctx.style()).inner_margin(24).corner_radius(20))
            .backdrop_color(Color32::from_black_alpha(62)).show(ctx,|ui|{
                ui.set_width((ctx.content_rect().width()-88.).clamp(290.,460.));
                heading(ui,"Reconnect with a button press?");
                ui.add_space(8.);
                ui.label(RichText::new(format!("{:?} Joy-Con 2 · {}",expected.side,expected.peer.address)).strong());
                caption(ui,format!("UB500 · {}",expected.device_id));
                ui.add_space(16.);
                ui.label("This saves the adapter in this Joy-Con 2 and can replace its Switch 2 pairing. Reattach it to the console to pair it there again.");
                ui.add_space(8.);
                ui.label("Register pairs once and checks storage and first input. Hold SYNC within 30 seconds after choosing Register.");
                ui.add_space(16.);
                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                    accepted=widgets::button(ui,"wake-accept",ButtonSpec::primary("Register"),self.effects()).1;
                    if widgets::button(ui,"wake-cancel",ButtonSpec::secondary("Cancel",100.).quiet(),self.effects()).1{ui.close();}
                });
            });
        if modal.should_close() {
            self.wake_review = None;
        } else if accepted {
            self.wake_review = None;
            if self.preview() {
                return;
            }
            let Ok((binding, options)) = crate::runtime::binding(&self.config, index, false) else {
                return;
            };
            if binding != expected {
                return;
            }
            self.action_pending = true;
            self.message = Some((
                format!(
                    "Hold SYNC on the {:?} Joy-Con 2 now. Waiting for registration…",
                    binding.side
                ),
                false,
            ));
            self.reveal_message = true;
            let dir = self.state_dir.clone();
            let path = self.config_path.clone();
            let config = self.config.clone();
            self.spawn(ctx, move || {
                super::Completion::Wake((|| {
                    let _lock = crate::storage::lock_idle_engine(&dir)?;
                    crate::storage::save_config(&path, &config)?;
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())?;
                    tokio::task::LocalSet::new().block_on(&rt, async {
                        tokio::time::timeout(
                            std::time::Duration::from_secs(90),
                            jc2_transport::register_wake_host(&binding, &options),
                        )
                        .await
                        .map_err(
                            |_| "Registration timed out. Check the selected controller and retry.",
                        )?
                        .map_err(|e| e.to_string())
                    })?;
                    Ok(binding.side)
                })())
            });
        }
    }

    fn controller_tile(&mut self, ui: &mut Ui, index: usize) {
        let controller = self.config.controllers[index].clone();
        let adapter_index = self
            .config
            .adapters
            .iter()
            .position(|adapter| adapter.id == controller.adapter_id);
        let view = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.controllers.get(&controller.id))
            .cloned();
        let state = view
            .as_ref()
            .map_or("Not connected", |view| match view.state.as_str() {
                "streaming" => "Connected",
                "calibrating" => "Calibrating…",
                "connecting" => "Waiting · press a button to wake",
                "initializing" | "discovering" | "opening" => "Connecting…",
                "reconnecting" => "Reconnecting…",
                "scanning" => "Scanning to reconnect…",
                "failed" => "Needs attention",
                "stale" | "waiting" => "Waiting for input",
                _ => "Not connected",
            });
        let state = if let Some(job) = self.scanning.get(&controller.id) {
            if job.stopping() {
                "Stopping scan…"
            } else if !job.ready() {
                "Initializing UB500…"
            } else {
                "Scanning…"
            }
        } else if !self.running() && controller.bluetooth_address.is_some() {
            "Selected"
        } else {
            state
        };
        let effects = self.effects();
        ui.horizontal(|ui| {
            controller_icon(ui, controller.side);
            ui.vertical(|ui| {
                heading(
                    ui,
                    match controller.side {
                        Side::Left => "Left Joy-Con 2",
                        Side::Right => "Right Joy-Con 2",
                    },
                );
                caption(ui, state);
                if self.config.mode == OperatingMode::LeftControllerOnly
                    && controller.side == Side::Right
                {
                    caption(ui, "Not used in this mode");
                } else if let Some(view) = &view
                    && !view.buttons.is_empty()
                {
                    caption(
                        ui,
                        view.buttons
                            .iter()
                            .map(|button| button_label(*button))
                            .collect::<Vec<_>>()
                            .join(" · "),
                    );
                }
            });
        });
        ui.add_space(8.0);
        if !self.setup_open {
            self.sensor_actions(ui, &controller, view.as_ref());
            return;
        }
        let Some(adapter_index) = adapter_index else {
            ui.label(RichText::new("Adapter configuration is missing.").color(widgets::ERROR));
            return;
        };
        let idle = !self.adapters_pending
            && self.loaded
            && self.status_known
            && !self.running()
            && !self.action_pending;
        let editable = idle && self.scanning.is_empty();
        ui.add_enabled_ui(editable, |ui| {
            self.adapter_picker(ui, adapter_index);
        });
        self.adapter_action(ui, adapter_index);
        let searching = self.scanning.contains_key(&controller.id);
        let stopping = self
            .scanning
            .get(&controller.id)
            .is_some_and(|job| job.stopping());
        let enabled = idle && !self.mock_mode && self.radio_ready(adapter_index);
        ui.add_enabled_ui(editable || (searching && !stopping), |ui| {
            ui.add_space(8.0);
            caption(ui, "Bluetooth controller");
            let peers = self
                .peers
                .get(&controller.id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let address = controller.bluetooth_address.as_deref();
            let is_selected = |p: &super::DiscoveredPeer| {
                address.is_some_and(|a| a.eq_ignore_ascii_case(&p.peer.address))
                    && controller.address_is_random == (p.peer.kind == BluetoothAddressKind::Random)
            };
            let label = |p: &super::DiscoveredPeer| {
                format!(
                    "{} · {} · {} dBm",
                    p.name.as_deref().unwrap_or("Unnamed device"),
                    p.peer.address,
                    p.rssi
                )
            };
            let selected = peers
                .iter()
                .find(|p| is_selected(p))
                .map(label)
                .or_else(|| address.map(str::to_owned))
                .unwrap_or_else(|| {
                    if searching {
                        "Searching…"
                    } else {
                        "Select a controller"
                    }
                    .into()
                });
            let mut chosen = None;
            let mut clear = false;
            let picker = egui::ComboBox::from_id_salt("nearby-controller")
                .width(ui.available_width())
                .truncate()
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    if peers.is_empty() {
                        caption(
                            ui,
                            if self.mock_mode {
                                "Turn off simulation to scan."
                            } else if !enabled {
                                "Set up WinUSB to scan this side."
                            } else if searching {
                                "Scanning… Hold SYNC on this Joy-Con 2."
                            } else if self.peers.contains_key(&controller.id) {
                                "No controllers found. Wake the controller and retry."
                            } else {
                                "Put the Joy-Con 2 in pairing mode."
                            },
                        );
                    }
                    if !searching
                        && ui
                            .selectable_label(address.is_none(), "No controller")
                            .clicked()
                    {
                        clear = true;
                    }
                    for peer in peers {
                        if ui
                            .selectable_label(is_selected(peer), label(peer))
                            .clicked()
                        {
                            chosen = Some(peer.peer.clone());
                        }
                    }
                    caption(ui, "Manual address in Connection details");
                });
            self.layout.controls.push(picker.response.rect);
            if searching && chosen.is_some() {
                self.stop_scan(&controller.id, chosen);
            } else if let Some(peer) = chosen {
                self.set_controller_peer(
                    index,
                    &peer.address,
                    peer.kind == BluetoothAddressKind::Random,
                );
            } else if clear {
                self.set_controller_peer(index, "", false);
            }
        });
        ui.add_space(8.0);
        let recovering = view.as_ref().is_some_and(|v| v.state == "scanning") && self.running();
        let mut on = (searching && !stopping) || recovering;
        let changed = ui
            .add_enabled_ui(!stopping && (searching || enabled), |ui| {
                widgets::switch_row(
                    ui,
                    ("scan", &controller.id.0),
                    if recovering {
                        "Scanning to reconnect"
                    } else {
                        "Scan & auto-connect"
                    },
                    &mut on,
                    effects,
                )
                .changed()
            })
            .inner;
        if changed && !self.preview() {
            if searching {
                self.stop_scan(&controller.id, None);
            } else if enabled {
                self.scan_controller(ui.ctx(), index, adapter_index);
            }
        }
        if recovering {
            caption(
                ui,
                "Press a button to wake the registered controller. Stop ends recovery.",
            );
        } else if !self.running() && enabled {
            let count = self.peers.get(&controller.id).map_or(0, Vec::len);
            caption(
                ui,
                if searching && count > 1 {
                    "Choose a controller from the list above."
                } else if searching && controller.bluetooth_address.is_some() {
                    "Waiting for the saved controller."
                } else if searching && count > 0 {
                    "Checking the controller. Select it above if needed."
                } else if searching {
                    "Hold SYNC until the lights move."
                } else {
                    "Starts the bridge when both sides are set."
                },
            );
        }
        if let Some(binding) = self.wake_target(index) {
            ui.add_space(8.);
            if widgets::button(
                ui,
                ("wake", index),
                ButtonSpec::secondary("Set up button wake", 200.),
                effects,
            )
            .1
            {
                self.wake_review = Some((index, binding));
            }
        }
        egui::CollapsingHeader::new("Connection details")
            .id_salt("details")
            .show(ui, |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    caption(ui, "Bluetooth address");
                    let mut address = self.config.controllers[index]
                        .bluetooth_address
                        .clone()
                        .unwrap_or_default();
                    let mut random = self.config.controllers[index].address_is_random;
                    let manual = ui.add_sized(
                        [ui.available_width(), 40.0],
                        egui::TextEdit::singleline(&mut address)
                            .vertical_align(Align::Center)
                            .margin(Margin::symmetric(16, 8))
                            .hint_text("AA:BB:CC:DD:EE:FF"),
                    );
                    if manual.changed() {
                        self.set_controller_peer(index, &address, random);
                    }
                    if ui
                        .checkbox(&mut random, "Random Bluetooth address")
                        .changed()
                    {
                        let address = self.config.controllers[index]
                            .bluetooth_address
                            .clone()
                            .unwrap_or_default();
                        self.set_controller_peer(index, &address, random);
                    }
                    caption(ui, "Firmware folder");
                    let mut path = self.config.adapters[adapter_index]
                        .firmware_directory
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let response = ui.add_sized(
                        [ui.available_width(), 40.0],
                        egui::TextEdit::singleline(&mut path).hint_text("Use bundled firmware"),
                    );
                    if response.changed() {
                        self.config.adapters[adapter_index].firmware_directory =
                            (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()));
                        self.setup_dirty = true;
                    }
                    caption(ui, "Leave blank to use the bundled Realtek firmware.");
                });
                if let Some(view) = &view
                    && let Some(error) = &view.last_error
                {
                    ui.label(RichText::new(error).size(13.0).color(widgets::ERROR));
                }
            });
    }

    fn output_setup(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        let idle = self.loaded
            && self.status_known
            && !self.running()
            && !self.action_pending
            && self.scanning.is_empty();
        ui.separator();
        ui.add_space(16.0);
        heading(ui, "Virtual gamepad, keyboard & mouse");
        caption(
            ui,
            if self.config.output.managed_controller_instance.is_some() {
                "An owned virtual controller is recorded."
            } else {
                "Set up the signed USB/IP drivers for VIIPER before your first connection."
            },
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::button(
                ui,
                "driver-setup",
                ButtonSpec::secondary("Set up output devices", 196.0)
                    .enabled(idle && !self.mock_mode && !self.restart_required),
                effects,
            )
            .1
            {
                self.setup_driver(ui.ctx());
            }
            if widgets::button(
                ui,
                "reload-setup",
                ButtonSpec::secondary("Reload setup", 140.0).enabled(idle),
                effects,
            )
            .1
            {
                self.reload_config(ui.ctx());
            }
            if widgets::button(
                ui,
                "save-setup",
                ButtonSpec::secondary("Save setup", 128.0).enabled(idle && self.setup_dirty),
                effects,
            )
            .1
            {
                self.save_setup(ui.ctx());
            }
        });
        caption(
            ui,
            if self.mock_mode {
                "Turn off simulated controllers in Setup options to set up hardware."
            } else {
                "Output setup uses a Windows administrator prompt and targets only the bridge’s virtual hub."
            },
        );
        egui::CollapsingHeader::new("Setup options")
            .id_salt("output-options")
            .show(ui, |ui| {
                ui.add_enabled_ui(idle, |ui| {
                    if widgets::switch_row(
                        ui,
                        "simulated-controllers",
                        "Use simulated controllers",
                        &mut self.mock_mode,
                        effects,
                    )
                    .changed()
                    {
                        self.message = Some((
                            if self.mock_mode {
                                "Simulation uses generated input and sends no desktop actions."
                            } else {
                                "Native controllers selected."
                            }
                            .into(),
                            false,
                        ));
                    }
                    caption(ui, "Driver bundle folder");
                    let mut bundle = self
                        .config
                        .output
                        .driver_bundle_directory
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if ui
                        .add_sized(
                            [ui.available_width(), 40.0],
                            egui::TextEdit::singleline(&mut bundle)
                                .hint_text("Use the bundled signed driver package"),
                        )
                        .changed()
                    {
                        self.config.output.driver_bundle_directory =
                            (!bundle.trim().is_empty()).then(|| PathBuf::from(bundle.trim()));
                        self.setup_dirty = true;
                    }
                    caption(ui, "VIIPER executable");
                    let mut executable = self
                        .config
                        .output
                        .viiper_executable
                        .to_string_lossy()
                        .into_owned();
                    if ui
                        .add_sized(
                            [ui.available_width(), 40.0],
                            egui::TextEdit::singleline(&mut executable),
                        )
                        .changed()
                    {
                        self.config.output.viiper_executable = PathBuf::from(executable);
                        self.setup_dirty = true;
                    }
                });
            });
    }

    pub(super) fn tuning(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        heading(ui, "Movement");
        ui.add_space(16.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 32.0;
            ui.columns(2, |columns| {
                for (salt, label, value) in [
                    (
                        "left-keys",
                        "Left stick keyboard",
                        &mut self.config.mapping.left_stick_wasd,
                    ),
                    (
                        "stick-pointer",
                        "Right stick pointer",
                        &mut self.config.mapping.right_stick_mouse,
                    ),
                    (
                        "gyro-pointer",
                        "Gyro pointer",
                        &mut self.config.mapping.gyro_mouse,
                    ),
                    (
                        "optical-pointer",
                        "Optical mouse",
                        &mut self.config.mapping.optical_mouse,
                    ),
                ] {
                    let response =
                        widgets::switch_row(&mut columns[0], salt, label, value, effects);
                    self.layout.controls.push(response.rect);
                    if response.changed() {
                        self.mapping_dirty = true;
                    }
                }
                let mut speed = self.config.mapping.stick_mouse_counts_per_second / 900.0;
                let response = widgets::slider(
                    &mut columns[1],
                    "pointer-speed",
                    &mut speed,
                    SliderSpec {
                        label: "Pointer speed",
                        range: 0.25..=2.5,
                        suffix: "×",
                    },
                    effects,
                );
                self.layout.slider = Some(response.track);
                self.layout.controls.push(response.track);
                if response.changed {
                    self.config.mapping.stick_mouse_counts_per_second = speed * 900.0;
                    self.mapping_dirty = true;
                }
                columns[1].add_space(8.0);
                let mut deadzone = self.config.mapping.stick_deadzone * 100.0;
                let response = widgets::slider(
                    &mut columns[1],
                    "deadzone",
                    &mut deadzone,
                    SliderSpec {
                        label: "Stick dead zone",
                        range: 0.0..=40.0,
                        suffix: "%",
                    },
                    effects,
                );
                self.layout.controls.push(response.track);
                if response.changed {
                    self.config.mapping.stick_deadzone = deadzone / 100.0;
                    self.mapping_dirty = true;
                }
                if self.config.mapping.gyro_mouse {
                    columns[1].add_space(8.0);
                    let mut sensitivity = self.config.mapping.gyro_counts_per_radian / 900.0;
                    if widgets::slider(
                        &mut columns[1],
                        "gyro-sensitivity",
                        &mut sensitivity,
                        SliderSpec {
                            label: "Gyro sensitivity",
                            range: 0.1..=3.0,
                            suffix: "×",
                        },
                        effects,
                    )
                    .changed
                    {
                        self.config.mapping.gyro_counts_per_radian = sensitivity * 900.0;
                        self.mapping_dirty = true;
                    }
                    caption(
                        &mut columns[1],
                        "Calibrate the controller at rest before using gyro input.",
                    );
                }
                if self.config.mapping.optical_mouse {
                    columns[1].add_space(8.0);
                    if widgets::slider(
                        &mut columns[1],
                        "optical-gain",
                        &mut self.config.mapping.optical_gain,
                        SliderSpec {
                            label: "Optical sensitivity",
                            range: 0.1..=3.0,
                            suffix: "×",
                        },
                        effects,
                    )
                    .changed
                    {
                        self.mapping_dirty = true;
                    }
                }
            });
        });
    }

    pub(super) fn mapping_editor(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        let bindings =
            egui::CollapsingHeader::new(RichText::new("Button mappings").size(19.0).strong())
                .id_salt("mapping-editor")
                .show(ui, |ui| {
                    caption(
                        ui,
                        "Choose a controller button and the key or mouse click it sends.",
                    );
                    ui.add_space(16.0);
                    heading(ui, "Keyboard");
                    let mut remove = None;
                    for (index, binding) in self.config.mapping.keys.iter_mut().enumerate() {
                        ui.push_id(("key", index), |ui| {
                            ui.horizontal(|ui| {
                                if side_picker(ui, &mut binding.side) {
                                    self.mapping_dirty = true;
                                }
                                if controller_button_picker(
                                    ui,
                                    binding.side,
                                    &mut binding.button,
                                    false,
                                ) {
                                    self.mapping_dirty = true;
                                }
                                let before = binding.usage;
                                egui::ComboBox::from_id_salt("key-usage")
                                    .width(160.0)
                                    .selected_text(key_label(binding.usage))
                                    .show_ui(ui, |ui| {
                                        for (usage, label) in key_choices() {
                                            ui.selectable_value(&mut binding.usage, usage, label);
                                        }
                                    });
                                if before != binding.usage {
                                    self.mapping_dirty = true;
                                }
                                if widgets::button(
                                    ui,
                                    "remove",
                                    ButtonSpec::secondary("Remove", 96.0).compact().quiet(),
                                    effects,
                                )
                                .1
                                {
                                    remove = Some(index);
                                }
                            });
                        });
                    }
                    if let Some(index) = remove {
                        self.config.mapping.keys.remove(index);
                        self.mapping_dirty = true;
                    }
                    ui.add_space(8.0);
                    if widgets::button(
                        ui,
                        "add-key",
                        ButtonSpec::secondary("Add key binding", 160.0).compact(),
                        effects,
                    )
                    .1
                    {
                        self.config.mapping.keys.push(KeyBinding {
                            side: Side::Left,
                            button: Button::Capture,
                            usage: 0x29,
                        });
                        self.mapping_dirty = true;
                    }
                    ui.add_space(24.0);
                    caption(
                        ui,
                        "Direction bindings replace WASD or pointer movement on that stick.",
                    );
                    self.mouse_bindings(ui, false);
                });
        self.layout.bindings = Some(bindings.header_response.rect);
    }

    pub(super) fn mouse_bindings(&mut self, ui: &mut Ui, optical_mode: bool) {
        let effects = self.effects();
        heading(ui, "Mouse actions");
        let mapping = &mut self.config.mapping;
        let mut optical;
        let mut changed = false;
        let rows = if optical_mode {
            optical = mapping
                .optical_bindings
                .clone()
                .unwrap_or_else(|| mapping.optical_defaults());
            &mut optical
        } else {
            &mut mapping.mouse_buttons
        };
        let mut remove = None;
        for (index, binding) in rows.iter_mut().enumerate() {
            ui.push_id(("mouse", index), |ui| {
                ui.horizontal(|ui| {
                    if side_picker(ui, &mut binding.side) {
                        changed = true;
                    }
                    if controller_button_picker(
                        ui,
                        binding.side,
                        &mut binding.button,
                        optical_mode && binding.side == Side::Left,
                    ) {
                        changed = true;
                    }
                    let before = binding.mask;
                    egui::ComboBox::from_id_salt("mouse-button")
                        .width(160.0)
                        .selected_text(mouse_label(binding.mask))
                        .show_ui(ui, |ui| {
                            for (mask, label) in [
                                (1, "Left click"),
                                (2, "Right click"),
                                (4, "Middle click"),
                                (8, "Back"),
                                (16, "Forward"),
                                (SCROLL_UP, "Scroll up"),
                                (SCROLL_DOWN, "Scroll down"),
                            ] {
                                ui.selectable_value(&mut binding.mask, mask, label);
                            }
                        });
                    if before != binding.mask {
                        changed = true;
                    }
                    if widgets::button(
                        ui,
                        "remove",
                        ButtonSpec::secondary("Remove", 96.0).compact().quiet(),
                        effects,
                    )
                    .1
                    {
                        remove = Some(index);
                    }
                });
            });
        }
        if let Some(index) = remove {
            rows.remove(index);
            changed = true;
        }
        ui.add_space(8.0);
        if widgets::button(
            ui,
            "add-mouse",
            ButtonSpec::secondary("Add mouse binding", 184.0).compact(),
            effects,
        )
        .1
        {
            rows.push(MouseBinding {
                side: Side::Right,
                button: Button::A,
                mask: 1,
            });
            changed = true;
        }
        self.mapping_dirty |= changed;
        if optical_mode && changed {
            self.config.mapping.optical_bindings = Some(std::mem::take(rows));
        }
    }

    fn diagnostics(&mut self, ui: &mut Ui) {
        let effects = self.effects();
        heading(ui, "Diagnostics");
        let running = self.running();
        let mut recording = if running {
            self.snapshot.as_ref().is_some_and(|s| s.recording)
        } else {
            self.record_next_start
        };
        let mut recording_row = |app: &mut Self, ui: &mut Ui| {
            ui.add_enabled_ui(
                app.loaded && app.status_known && !app.action_pending,
                |ui| {
                    if widgets::switch_row(
                        ui,
                        "record-input",
                        "Record controller input locally",
                        &mut recording,
                        effects,
                    )
                    .changed()
                    {
                        if running {
                            app.command(
                                ui.ctx(),
                                EngineCommand::SetRecording { enabled: recording },
                            );
                        } else {
                            app.record_next_start = recording;
                        }
                    }
                },
            );
            if !running && recording {
                caption(
                    ui,
                    "Armed for the next start or trial. Stop ends recording.",
                );
            }
            caption(
                ui,
                format!("Captures: {}", app.state_dir.join("captures").display()),
            );
        };
        if !running {
            recording_row(self, ui);
            ui.add_space(16.);
        }

        if !self.running() {
            caption(
                ui,
                "60-minute P0–P2 test. Temporarily loads v26 into both UB500s’ RAM. Follow the motion prompts at 15 minutes. Results stay local.",
            );
            ui.add_space(8.0);
            let ready = self.loaded
                && self.status_known
                && !self.action_pending
                && !self.mock_mode
                && self.scanning.is_empty()
                && self.config.missing_setup().is_empty()
                && self.radios_ready()
                && self.config.mode == jc2_core::OperatingMode::BothControllers;
            if widgets::button(
                ui,
                "trial",
                ButtonSpec::primary("Start 200 Hz trial").enabled(ready),
                effects,
            )
            .1
            {
                self.launch(ui.ctx(), true, false);
            }
            ui.add_space(8.);
            caption(
                ui,
                "60 min · 05 only · Joy-Con pair output · temporary v28. Start with lights off. If needed, each UB500 broadcasts its selected controller address for up to 3 s before SYNC.",
            );
            if widgets::button(
                ui,
                "soak05",
                ButtonSpec::primary("Start 400 Hz · 05").enabled(
                    ready && self.config.mapping.profile == jc2_core::OutputProfile::JoyConPair,
                ),
                effects,
            )
            .1
            {
                self.launch(ui.ctx(), true, true);
            }
            ui.add_space(10.);
            caption(
                ui,
                "Start with lights off. Press a regular button when prompted. Hold SYNC only if requested. Tests check stored addresses without changing pairing.",
            );
            ui.add_space(10.);
            let (wake_only, short, motion) = ui
                .horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.;
                    let mut run = |id, label| {
                        widgets::button(
                            ui,
                            id,
                            ButtonSpec::secondary(label, 210.)
                                .enabled(ready && !self.action_pending),
                            effects,
                        )
                        .1
                    };
                    (
                        run("wake-only", "Test button wake"),
                        run("protocol-trial", "Run short 05 test"),
                        run("motion-study", "Record 90 s motion test"),
                    )
                })
                .inner;
            ui.add_space(8.);
            caption(
                ui,
                "All tests include wake. The 90 s test saves raw input locally. Start flat and rotate when prompted.",
            );
            ui.add_space(10.);
            caption(
                ui,
                "Experimental · Temporary v28 on both UB500s. Measures native input first, then runs the short 05 test. No game output.",
            );
            let hz400 = widgets::button(
                ui,
                "hz400",
                ButtonSpec::secondary("Test 400 Hz + 05", 210.)
                    .enabled(ready && !self.action_pending),
                effects,
            )
            .1;
            if (short || motion || wake_only || hz400) && !self.preview() {
                let progress = std::sync::Arc::new(std::sync::Mutex::new(
                    "Waiting for both radios…".to_string(),
                ));
                self.study_progress = Some(progress.clone());
                let path = self.config_path.clone();
                let state = self.state_dir.clone();
                let config = self.config.clone();
                self.action_pending = true;
                self.message = None;
                self.spawn(ui.ctx(), move || {
                    super::Completion::Protocol((|| {
                        crate::storage::save_config(&path, &config)?;
                        let mut cmd = std::process::Command::new(
                            std::env::current_exe().map_err(|e| e.to_string())?,
                        );
                        cmd.arg("--config")
                            .arg(path)
                            .arg("--state-dir")
                            .arg(&state)
                            .arg("protocol-trial");
                        #[cfg(windows)]
                        {
                            use std::os::windows::process::CommandExt;
                            cmd.creation_flags(0x0800_0000);
                        }
                        let name = if hz400 {
                            cmd.arg("--hz400");
                            "400 Hz + 05 test"
                        } else if wake_only {
                            cmd.arg("--wake-only");
                            "Wake test"
                        } else if motion {
                            cmd.arg("--motion");
                            "Motion test"
                        } else {
                            "05 test"
                        };
                        use std::io::{BufRead, BufReader};
                        use std::process::Stdio;
                        let mut child = cmd
                            .stdout(Stdio::piped())
                            .stderr(Stdio::piped())
                            .spawn()
                            .map_err(|e| e.to_string())?;
                        let mut result = String::new();
                        for line in BufReader::new(child.stdout.take().unwrap())
                            .lines()
                            .map_while(Result::ok)
                        {
                            if line.contains("completed=") || line.ends_with(".json") {
                                result.push_str(&line);
                                result.push(' ');
                            } else {
                                *progress.lock().unwrap() = line;
                            }
                        }
                        let out = child.wait_with_output().map_err(|e| e.to_string())?;
                        if out.status.success() {
                            Ok(format!("{name} saved. {result}"))
                        } else {
                            Err(format!(
                                "{name} incomplete. {} {result}",
                                String::from_utf8_lossy(&out.stderr)
                            ))
                        }
                    })())
                });
            }
            if self.config.mapping.profile != jc2_core::OutputProfile::JoyConPair {
                caption(ui, "Choose Joy-Con pair output to enable the 400 Hz soak.");
            }
            if !ready {
                caption(
                    ui,
                    "Select Both controllers, complete setup and stop scanning to start.",
                );
            }
            caption(ui, format!("Results: {}", self.state_dir.display()));
        } else {
            caption(
                ui,
                "Connection details and local recording for troubleshooting.",
            );
        }
        ui.add_space(24.0);
        if let Some(snapshot) = self.snapshot.clone() {
            ui.label(format!("Engine: {}", snapshot.phase));
            ui.label(format!("Version: {}", snapshot.version));
            ui.label(format!("Decoder: {}", snapshot.decoder_revision));
            caption(
                ui,
                if snapshot.mock {
                    "Simulation data is shown. No physical hardware result is implied."
                } else if snapshot.hardware_verified {
                    "Hardware acceptance recorded."
                } else {
                    "Physical hardware acceptance is still pending for this build."
                },
            );
            ui.add_space(16.0);
            egui::Grid::new("controller-diagnostics")
                .num_columns(6)
                .spacing(vec2(24.0, 12.0))
                .show(ui, |ui| {
                    for label in [
                        "Controller",
                        "State",
                        "Reports",
                        "Input rate",
                        "BLE interval",
                        "MTU",
                    ] {
                        ui.label(RichText::new(label).strong());
                    }
                    ui.end_row();
                    for (id, view) in &snapshot.controllers {
                        ui.label(&id.0);
                        ui.label(&view.state);
                        ui.label(view.reports.to_string());
                        ui.label(
                            view.report_rate_hz
                                .map_or_else(|| "—".into(), |hz| format!("{hz:.1} Hz")),
                        );
                        ui.label(view.connection_interval_us.map_or_else(
                            || "—".into(),
                            |value| format!("{:.2} ms", value as f64 / 1000.0),
                        ));
                        ui.label(
                            view.att_mtu
                                .map_or_else(|| "—".into(), |value| value.to_string()),
                        );
                        ui.end_row();
                    }
                });
            ui.add_space(24.0);
            for (id, view) in &snapshot.controllers {
                if let Some(reason) = &view.last_disconnect {
                    caption(
                        ui,
                        format!("{id} · {} disconnects · last at {reason}", view.disconnects),
                    );
                }
                if let Some([x, y, z]) = view.magnetic_raw {
                    ui.label(format!(
                        "{id} · magnetic candidate (counts)    {x}    {y}    {z}"
                    ));
                    if let Some([x, y, z]) = view.magnetic_corrected {
                        caption(
                            ui,
                            format!("Calibrated vector (unitless)    {x:.3}    {y:.3}    {z:.3}"),
                        );
                    }
                }
            }
            ui.add_space(24.0);
            if running {
                recording_row(self, ui);
                ui.add_space(16.);
            }
            heading(ui, "Messages");
            for message in snapshot.messages.iter().rev().take(12) {
                ui.label(message);
            }
        } else {
            ui.label("The background engine is not connected.");
            caption(ui, "Start from Controllers after completing setup.");
        }
        if let Some((message, error)) = &self.message {
            ui.add_space(16.0);
            ui.label(RichText::new(message).color(if *error {
                widgets::ERROR
            } else {
                widgets::TEXT
            }));
        }
        ui.add_space(24.0);
        caption(ui, format!("Configuration: {}", self.config_path.display()));
        caption(ui, format!("Local data: {}", self.state_dir.display()));
        caption(
            ui,
            "The engine continues when this window closes. Use Stop to finish.",
        );
    }

    fn appearance(&mut self, context: &egui::Context) {
        if !self.appearance_open {
            return;
        }
        let effects = self.effects();
        let mut open = true;
        let mut changed = false;
        egui::Window::new("Appearance")
            .open(&mut open)
            .resizable(false)
            .default_width(420.0)
            .collapsible(false)
            .show(context, |ui| {
                caption(ui, "These preferences do not change controller behavior.");
                ui.add_space(16.0);
                let mut motion = self.preferences.reduced_motion(self.system_preferences);
                if widgets::switch_row(ui, "reduce-motion", "Reduce motion", &mut motion, effects)
                    .changed()
                {
                    self.preferences.motion_override = Some(motion);
                    changed = true;
                }
                let mut transparency = self
                    .preferences
                    .reduced_transparency(self.system_preferences);
                if widgets::switch_row(
                    ui,
                    "reduce-transparency",
                    "Reduce transparency",
                    &mut transparency,
                    effects,
                )
                .changed()
                {
                    self.preferences.transparency_override = Some(transparency);
                    changed = true;
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label("Interface size");
                    let before = self.preferences.scale;
                    egui::ComboBox::from_id_salt("interface-scale")
                        .width(120.0)
                        .selected_text(format!("{:.0}%", self.preferences.scale * 100.0))
                        .show_ui(ui, |ui| {
                            for value in [1.0, 1.25, 1.5, 1.75, 2.0] {
                                ui.selectable_value(
                                    &mut self.preferences.scale,
                                    value,
                                    format!("{:.0}%", value * 100.0),
                                );
                            }
                        });
                    if before != self.preferences.scale {
                        changed = true;
                        context.set_zoom_factor(self.preferences.scale);
                    }
                });
                ui.add_space(24.0);
                if widgets::button(
                    ui,
                    "system-defaults",
                    ButtonSpec::secondary("Use system defaults", 192.0),
                    effects,
                )
                .1
                {
                    self.preferences.motion_override = None;
                    self.preferences.transparency_override = None;
                    changed = true;
                }
                caption(
                    ui,
                    "Unset appearance overrides follow available Windows preferences.",
                );
            });
        self.appearance_open = open;
        if changed {
            self.save_preferences(context);
        }
    }
}

fn controller_icon(ui: &mut Ui, side: Side) {
    let (rect, _) = ui.allocate_exact_size(vec2(48.0, 64.0), Sense::hover());
    let body = Rect::from_center_size(rect.center(), vec2(32.0, 60.0));
    ui.painter().rect_filled(
        body,
        CornerRadius::same(12),
        Color32::from_rgb(249, 249, 252),
    );
    ui.painter().rect_stroke(
        body,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, Color32::from_rgb(192, 196, 205)),
        StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        pos2(
            body.center().x,
            body.top() + if side == Side::Left { 18.0 } else { 42.0 },
        ),
        6.0,
        Color32::from_rgb(118, 124, 136),
    );
    let cross = pos2(
        body.center().x,
        body.top() + if side == Side::Left { 43.0 } else { 17.0 },
    );
    for offset in [
        vec2(-5.0, 0.0),
        vec2(5.0, 0.0),
        vec2(0.0, -5.0),
        vec2(0.0, 5.0),
    ] {
        ui.painter()
            .circle_filled(cross + offset, 2.0, Color32::from_rgb(118, 124, 136));
    }
}

fn side_picker(ui: &mut Ui, side: &mut Side) -> bool {
    let previous = *side;
    egui::ComboBox::from_id_salt("binding-side")
        .width(104.0)
        .selected_text(if *side == Side::Left { "Left" } else { "Right" })
        .show_ui(ui, |ui| {
            ui.selectable_value(side, Side::Left, "Left");
            ui.selectable_value(side, Side::Right, "Right");
        });
    previous != *side
}

fn side_buttons(side: Side) -> &'static [Button] {
    if side == Side::Left {
        &[
            Button::L,
            Button::Zl,
            Button::Minus,
            Button::Capture,
            Button::Sl,
            Button::Sr,
            Button::StickUp,
            Button::StickDown,
            Button::StickWest,
            Button::StickEast,
            Button::StickLeft,
            Button::DpadUp,
            Button::DpadDown,
            Button::DpadLeft,
            Button::DpadRight,
        ]
    } else {
        &[
            Button::A,
            Button::B,
            Button::X,
            Button::Y,
            Button::R,
            Button::Zr,
            Button::Plus,
            Button::Home,
            Button::Chat,
            Button::Sl,
            Button::Sr,
            Button::StickUp,
            Button::StickDown,
            Button::StickWest,
            Button::StickEast,
            Button::StickRight,
        ]
    }
}

fn controller_button_picker(
    ui: &mut Ui,
    side: Side,
    button: &mut Button,
    directions_only: bool,
) -> bool {
    let previous = *button;
    if directions_only && !button.is_direction() {
        *button = Button::StickUp;
    } else if !side_buttons(side).contains(button) {
        *button = side_buttons(side)[0];
    }
    egui::ComboBox::from_id_salt("binding-button")
        .width(152.0)
        .selected_text(button_label(*button))
        .show_ui(ui, |ui| {
            for value in side_buttons(side) {
                if directions_only && !value.is_direction() {
                    continue;
                }
                ui.selectable_value(button, *value, button_label(*value));
            }
        });
    previous != *button
}

fn button_label(button: Button) -> &'static str {
    match button {
        Button::A => "A",
        Button::B => "B",
        Button::X => "X",
        Button::Y => "Y",
        Button::L => "L",
        Button::R => "R",
        Button::Zl => "ZL",
        Button::Zr => "ZR",
        Button::Plus => "+",
        Button::Minus => "−",
        Button::Home => "Home",
        Button::Capture => "Capture",
        Button::Chat => "Chat",
        Button::Sl => "SL",
        Button::Sr => "SR",
        Button::StickLeft | Button::StickRight => "Stick click",
        Button::StickUp => "Stick up",
        Button::StickDown => "Stick down",
        Button::StickWest => "Stick left",
        Button::StickEast => "Stick right",
        Button::DpadUp => "D-pad up",
        Button::DpadDown => "D-pad down",
        Button::DpadLeft => "D-pad left",
        Button::DpadRight => "D-pad right",
    }
}

fn key_choices() -> Vec<(u8, String)> {
    let mut choices: Vec<_> = (0..26)
        .map(|index| (4 + index, ((b'A' + index) as char).to_string()))
        .collect();
    choices.extend((0..10).map(|index| {
        (
            30 + index,
            if index == 9 {
                "0".into()
            } else {
                (index + 1).to_string()
            },
        )
    }));
    choices.extend(
        [
            (0x28, "Enter"),
            (0x29, "Escape"),
            (0x2a, "Backspace"),
            (0x2b, "Tab"),
            (0x2c, "Space"),
            (0x4f, "Right arrow"),
            (0x50, "Left arrow"),
            (0x51, "Down arrow"),
            (0x52, "Up arrow"),
            (0xe0, "Left Control"),
            (0xe1, "Left Shift"),
            (0xe2, "Left Alt"),
            (0xe3, "Left Windows"),
            (0xe4, "Right Control"),
            (0xe5, "Right Shift"),
            (0xe6, "Right Alt"),
        ]
        .map(|(usage, label)| (usage, label.into())),
    );
    choices
}

fn key_label(usage: u8) -> String {
    key_choices()
        .into_iter()
        .find(|(candidate, _)| *candidate == usage)
        .map_or_else(|| format!("HID usage {usage:02X}"), |(_, label)| label)
}
fn mouse_label(mask: u8) -> &'static str {
    match mask {
        1 => "Left click",
        2 => "Right click",
        4 => "Middle click",
        8 => "Back",
        16 => "Forward",
        SCROLL_UP => "Scroll up",
        SCROLL_DOWN => "Scroll down",
        _ => "Combined buttons",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editable_key_choices_have_independent_hid_usage_values() {
        assert_eq!(key_label(4), "A");
        assert_eq!(key_label(0x2c), "Space");
        assert_eq!(key_label(0xe1), "Left Shift");
        assert!(side_buttons(Side::Left).contains(&Button::Zl));
        assert!(!side_buttons(Side::Left).contains(&Button::A));
        assert_eq!(mouse_label(2), "Right click");
    }
}

#[test]
fn both_pickers_distinguish_stick_directions_from_click_and_dpad() {
    for side in [Side::Left, Side::Right] {
        let labels: Vec<_> = side_buttons(side)
            .iter()
            .filter(|b| b.is_direction())
            .copied()
            .map(button_label)
            .collect();
        assert_eq!(
            labels,
            ["Stick up", "Stick down", "Stick left", "Stick right"]
        );
    }
    assert_eq!(mouse_label(SCROLL_UP), "Scroll up");
    assert_eq!(mouse_label(SCROLL_DOWN), "Scroll down");
}
