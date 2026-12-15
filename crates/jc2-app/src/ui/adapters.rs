//! Physical radio setup. The inventory is read-only until the operator confirms
//! one exact identity. The elevated helper re-checks Windows ownership and INF.
use eframe::egui::{self, Align, Frame, Layout, RichText, Ui};
use jc2_core::{AdapterId, Side};
use jc2_transport::AdapterInfo;

use super::{
    Completion, NativeApp, storage,
    widgets::{self, ButtonSpec, caption, heading},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    logical: AdapterId,
    device: String,
    location: String,
    restore: bool,
}

fn winusb(adapter: &AdapterInfo) -> bool {
    adapter
        .driver
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("winusb"))
}

fn label(adapter: &AdapterInfo) -> String {
    let port = adapter
        .location
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .replace(", ", ".");
    let service = adapter.driver.as_deref().unwrap_or("Unknown driver");
    format!("UB500 · port {port} · {service}")
}

impl NativeApp {
    fn selected(&self, index: usize) -> Option<&AdapterInfo> {
        let id = self.config.adapters.get(index)?.device_id.as_deref()?;
        if self.assigned_elsewhere(index, id) {
            return None;
        }
        let mut matches = self.adapters.iter().filter(|adapter| adapter.id.0 == id);
        let adapter = matches.next()?;
        (matches.next().is_none() && adapter.vendor_id == 0x2357 && adapter.product_id == 0x0604)
            .then_some(adapter)
    }

    fn assigned_elsewhere(&self, index: usize, id: &str) -> bool {
        self.config
            .adapters
            .iter()
            .enumerate()
            .any(|(i, settings)| i != index && settings.device_id.as_deref() == Some(id))
    }

    pub(super) fn radio_ready(&self, index: usize) -> bool {
        !self.restart_required
            && !self.adapters_pending
            && self
                .selected(index)
                .is_some_and(|adapter| !(cfg!(windows) || self.preview()) || winusb(adapter))
    }

    pub(super) fn radios_ready(&self) -> bool {
        (0..self.config.adapters.len()).all(|index| self.radio_ready(index))
    }

    pub(super) fn accept_inventory(&mut self, result: Result<Vec<AdapterInfo>, String>) {
        self.review = None;
        self.peers.clear();
        match result {
            Ok(adapters) => {
                self.adapters = adapters;
                if !self.running() && !self.radios_ready() {
                    self.setup_open = true;
                }
            }
            Err(error) => {
                self.adapters.clear();
                self.setup_open = true;
                self.message = Some((error, true));
                self.reveal_message = true;
            }
        }
    }

    fn change(&self, index: usize) -> Option<Change> {
        if !self.loaded
            || !self.status_known
            || self.running()
            || self.action_pending
            || self.adapters_pending
            || !self.scanning.is_empty()
            || self.mock_mode
            || self.restart_required
            || !(cfg!(windows) || self.preview())
        {
            return None;
        }
        let adapter = self.selected(index)?;
        let restore = winusb(adapter);
        if !restore && !adapter.driver.as_deref()?.eq_ignore_ascii_case("bthusb") {
            return None;
        }
        Some(Change {
            logical: self.config.adapters[index].id.clone(),
            device: adapter.id.0.clone(),
            location: adapter.location.clone(),
            restore,
        })
    }

    pub(super) fn adapter_picker(&mut self, ui: &mut Ui, index: usize) {
        caption(ui, "USB adapter");
        let mut selected = self.config.adapters[index].device_id.clone();
        let selected_label = self.selected(index).map(label).unwrap_or_else(|| {
            if self.adapters_pending {
                "Checking adapters…"
            } else if selected.is_some() {
                "Saved adapter unavailable"
            } else {
                "Select an adapter"
            }
            .into()
        });
        let response = egui::ComboBox::from_id_salt("usb-adapter")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, None, "No adapter");
                for adapter in &self.adapters {
                    let used = self.assigned_elsewhere(index, &adapter.id.0);
                    ui.add_enabled_ui(!used, |ui| {
                        let name = label(adapter);
                        ui.selectable_value(
                            &mut selected,
                            Some(adapter.id.0.clone()),
                            if used {
                                format!("{name} · assigned")
                            } else {
                                name
                            },
                        )
                        .on_hover_text(format!("{}\n{}", adapter.location, adapter.id.0));
                    });
                }
                if self.adapters.is_empty() {
                    ui.label("No UB500 adapters found.");
                }
            });
        self.layout.controls.push(response.response.rect);
        if selected != self.config.adapters[index].device_id {
            self.config.adapters[index].device_id = selected;
            self.setup_dirty = true;
            self.review = None;
            self.peers.clear();
        }

        if let Some(change) = self.change(index) {
            let action = if change.restore {
                "Restore Bluetooth"
            } else {
                "Set up WinUSB"
            };
            ui.horizontal_wrapped(|ui| {
                let (button, clicked) = widgets::button(
                    ui,
                    "usb-change",
                    ButtonSpec::secondary(action, 164.0).compact(),
                    self.effects(),
                );
                self.layout.controls.push(button.rect);
                if clicked {
                    self.review = Some(change.clone());
                }
                caption(
                    ui,
                    if change.restore {
                        "Ready to scan"
                    } else {
                        "Switch to scan"
                    },
                );
            });
        } else if !self.mock_mode
            && !self.running()
            && !self.action_pending
            && !self.adapters_pending
            && !self.restart_required
            && self.scanning.is_empty()
            && self.config.adapters[index].device_id.is_some()
        {
            caption(
                ui,
                if self.selected(index).is_none() {
                    "Reconnect this adapter and refresh the list."
                } else {
                    "Automatic setup supports Windows inbox Bluetooth and WinUSB only."
                },
            );
        }
    }

    pub(super) fn review_adapter(&mut self, context: &egui::Context) {
        let Some(change) = self.review.clone() else {
            return;
        };
        let Some(index) = self
            .config
            .adapters
            .iter()
            .position(|settings| settings.id == change.logical)
            .filter(|&index| self.change(index).as_ref() == Some(&change))
        else {
            self.review = None;
            return;
        };
        let side = self
            .config
            .controllers
            .iter()
            .find(|c| c.adapter_id == self.config.adapters[index].id)
            .map(|c| match c.side {
                Side::Left => "Left Joy-Con 2",
                Side::Right => "Right Joy-Con 2",
            })
            .unwrap_or("UB500");
        let mut confirm = false;
        let response = egui::Modal::new(egui::Id::new("review-adapter"))
            .frame(Frame::window(&context.style()).inner_margin(24).corner_radius(20))
            .backdrop_color(egui::Color32::from_black_alpha(62))
            .show(context, |ui| {
                ui.set_width((context.content_rect().width() - 88.0).clamp(290.0, 460.0));
                heading(ui, if change.restore { "Restore Windows Bluetooth?" } else { "Dedicate this UB500 to the bridge?" });
                ui.add_space(8.0);
                ui.label(RichText::new(side).strong());
                caption(ui, &change.location);
                caption(ui, &change.device);
                ui.add_space(8.0);
                ui.label(if change.restore {
                    "Switch only this adapter to the Windows Bluetooth driver. Any other apps using it through WinUSB will lose access. This side will need WinUSB again to use the bridge."
                } else {
                    "Windows Bluetooth devices using this adapter will disconnect. Make sure you have another way to use your mouse and keyboard."
                });
                caption(ui, if change.restore {
                    "Windows will ask for administrator permission."
                } else {
                    "This saves your settings and asks Windows for administrator permission to switch only this adapter to WinUSB."
                });
                if self.preview() {
                    caption(ui, "Preview · simulated adapter · no device access");
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    confirm = widgets::button(ui, "accept-usb",
                        ButtonSpec::primary(if change.restore { "Restore driver" } else { "Use WinUSB" }), self.effects()).1;
                    if widgets::button(ui, "cancel-usb", ButtonSpec::secondary("Cancel", 100.0).quiet(), self.effects()).1 {
                        ui.close();
                    }
                });
            });
        if response.should_close() {
            self.review = None;
        } else if confirm {
            self.confirm_change(context);
        }
    }

    pub(super) fn confirm_change(&mut self, context: &egui::Context) {
        let Some(change) = self.review.take() else {
            return;
        };
        if self.preview()
            || !(0..self.config.adapters.len())
                .any(|index| self.change(index).as_ref() == Some(&change))
        {
            return;
        }
        self.action_pending = true;
        self.message = None;
        let config = self.config.clone();
        let path = self.config_path.clone();
        let state = self.state_dir.clone();
        self.spawn(context, move || {
            Completion::UsbChanged((|| {
                if !change.restore {
                    let _lock = storage::lock_idle_engine(&state)?;
                    storage::save_config(&path, &config)?;
                }
                storage::launch_winusb_setup(&state, &change.device, change.restore)
            })())
        });
    }

    pub(super) fn finish_change(&mut self, result: Result<(String, bool), String>) {
        self.action_pending = false;
        self.review = None;
        self.adapters.clear();
        self.peers.clear();
        self.reveal_message = true;
        self.message = Some(match result {
            Ok((notice, restart)) => {
                self.restart_required |= restart;
                (notice, false)
            }
            Err(error) => (error, true),
        });
    }

    pub(super) fn prepare_adapter_preview(&mut self, review: bool) {
        // Synthetic IDs can only exist in the hardware-free screenshot path.
        self.mock_mode = false;
        for (index, service) in ["BTHUSB", "WinUSB"].into_iter().enumerate() {
            let port = index + 2;
            let id = format!(r"usb:2357:0604:usb\vid_2357&pid_0604\preview-{port}");
            self.config.adapters[index].device_id = Some(id.clone());
            self.adapters.push(AdapterInfo {
                id: AdapterId(id),
                vendor_id: 0x2357,
                product_id: 0x0604,
                manufacturer: None,
                product: None,
                serial_number: None,
                location: format!("PCIROOT(0)#PCI(0201)#USBROOT(0):[{port}]"),
                driver: Some(service.into()),
            });
        }
        if review {
            // The capture flag is installed by the caller after this method.
            self.review = Some(Change {
                logical: self.config.adapters[0].id.clone(),
                device: self.adapters[0].id.0.clone(),
                location: self.adapters[0].location.clone(),
                restore: false,
            });
        }
    }
}
