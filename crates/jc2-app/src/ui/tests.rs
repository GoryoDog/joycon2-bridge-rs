//! Render the actual workspace and drive the same pointer events as native captures.

use eframe::egui::{Pos2, vec2};

use super::*;

fn preview(state: &str, width: f32, height: f32, scale: f32) -> (NativeApp, egui::Context) {
    let context = egui::Context::default();
    widgets::configure(&context);
    context.set_pixels_per_point(scale);
    let mut app = NativeApp::new(
        PathBuf::from("unused-config"),
        PathBuf::from("unused-state"),
    );
    app.prepare_preview(state);
    app.capture = Some(CaptureState {
        options: CaptureOptions {
            output: PathBuf::from("unused-capture.png"),
            state: state.into(),
            width,
            height,
            scale,
        },
        frames: 0,
        requested: false,
        saving: false,
        result: Arc::new(Mutex::new(None)),
    });
    (app, context)
}

fn frame(app: &mut NativeApp, context: &egui::Context, number: usize) -> egui::FullOutput {
    let capture = app.capture.as_mut().expect("explicit test preview");
    capture.frames = number;
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            vec2(capture.options.width, capture.options.height),
        )),
        ..Default::default()
    };
    if number == 0 {
        input
            .events
            .push(egui::Event::PointerMoved(pos2(1280.0, 800.0)));
    }
    eframe::App::raw_input_hook(app, context, &mut input);
    context.run(input, |context| app.render(context))
}

#[test]
fn workspace_layout_preserves_primary_mode_and_controller_controls_at_required_sizes() {
    for (width, height, scale) in [
        (1120.0, 780.0, 1.0),
        (900.0, 660.0, 1.0),
        (1120.0, 780.0, 1.5),
    ] {
        for state in ["setup", "connected"] {
            let (mut app, context) = preview(state, width, height, scale);
            for index in 0..3 {
                let _ = frame(&mut app, &context, index);
            }
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let primary = app.layout.primary.expect("one primary action");
            let modes = app.layout.modes.expect("mode selector in opening viewport");
            assert!(
                viewport.contains_rect(primary),
                "{state} primary at {width}x{height}: {primary:?}"
            );
            assert!(
                modes.iter().all(|rect| viewport.contains_rect(*rect)),
                "{state} mode at {width}x{height}"
            );
            assert!(
                primary.bottom() + 8.0 <= modes[0].top(),
                "primary action must not overlap modes"
            );
            for control in &app.layout.controls {
                assert!(
                    control.left() >= 31.0 && control.right() <= width - 30.0,
                    "horizontal clipping at {width}x{height}: {control:?}"
                );
            }
            assert_eq!(
                app.background.receiver.try_iter().count(),
                0,
                "rendering must not post device work"
            );
        }
    }
}

#[test]
fn native_capture_events_drive_mode_press_and_slider_without_engine_work() {
    let (mut mode_app, mode_context) = preview("mode", 1120.0, 780.0, 1.0);
    for index in 0..20 {
        let _ = frame(&mut mode_app, &mode_context, index);
    }
    assert_eq!(mode_app.config.mode, OperatingMode::LeftControllerOnly);
    assert_eq!(
        mode_app.snapshot.as_ref().unwrap().mode,
        OperatingMode::LeftControllerOnly
    );
    assert!(
        mode_app
            .layout
            .modes
            .unwrap()
            .iter()
            .all(|rect| rect.top() >= 180.0),
        "changing a mode must keep its selector visible: {:?}",
        mode_app.layout.modes
    );

    let (mut slider_app, slider_context) = preview("slider", 1120.0, 780.0, 1.0);
    let original_speed = slider_app.config.mapping.stick_mouse_counts_per_second;
    for index in 0..20 {
        let _ = frame(&mut slider_app, &slider_context, index);
    }
    assert!(slider_app.config.mapping.stick_mouse_counts_per_second > original_speed);
    assert!(slider_app.mapping_dirty);

    let (mut press_app, press_context) = preview("pressed", 1120.0, 780.0, 1.0);
    let mut output = frame(&mut press_app, &press_context, 0);
    for index in 1..20 {
        output = frame(&mut press_app, &press_context, index);
    }
    let primary = press_app.layout.primary.unwrap();
    let pressed_shape = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if rect.fill == widgets::ACTION
                    && rect.rect.center().distance(primary.center()) < 3.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("the actual primary control is rendered");
    assert!(
        pressed_shape.width() < primary.width() * 0.98,
        "press must visibly compress its own control"
    );
    assert!(
        press_app.running(),
        "a held preview control must not stop an engine"
    );
    for app in [&mode_app, &slider_app, &press_app] {
        assert!(!app.status_pending && !app.action_pending && app.scanning.is_empty());
        assert_eq!(app.background.receiver.try_iter().count(), 0);
    }
}

#[test]
fn opening_native_gui_does_not_claim_connected_hardware() {
    let app = NativeApp::new(
        PathBuf::from("unused-config"),
        PathBuf::from("unused-state"),
    );
    assert!(!app.loaded && !app.status_known && !app.running());
    assert!(app.snapshot.is_none());
    assert!(!app.config.missing_setup().is_empty());
    assert!(app.adapters.is_empty() && app.peers.is_empty());
}

#[test]
fn winusb_review_tracks_exact_identity_and_never_elevates_a_preview() {
    let (mut app, context) = preview("setup", 1120.0, 780.0, 1.0);
    app.adapters.reverse();
    assert!(!app.radio_ready(0));
    assert!(app.radio_ready(1));
    let text = |output: &egui::FullOutput, label: &str| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect().center())
            }
            _ => None,
        })
    };
    let render = |app: &mut NativeApp, events| {
        context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1120.0, 780.0))),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    };
    let click = |app: &mut NativeApp, position: Pos2| {
        render(app, vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            render(
                app,
                vec![egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                }],
            );
        }
    };
    for (button, index, confirm) in [
        ("Set up WinUSB", 0, "Use WinUSB"),
        ("Restore Bluetooth", 1, "Restore driver"),
    ] {
        for _ in 0..3 {
            render(&mut app, vec![]);
        }
        let output = render(&mut app, vec![]);
        click(&mut app, text(&output, button).expect("operator action"));
        assert!(app.review.is_some());
        assert!(!app.action_pending);
        for _ in 0..3 {
            render(&mut app, vec![]);
        }
        let modal = render(&mut app, vec![]);
        let id = app.config.adapters[index].device_id.as_deref().unwrap();
        assert!(
            text(&modal, id).is_some(),
            "review must show this exact adapter"
        );
        click(
            &mut app,
            text(&modal, confirm).expect("separate confirmation"),
        );
        assert!(app.review.is_none());
        assert!(!app.action_pending && !app.adapters_pending);
        assert_eq!(app.background.receiver.try_iter().count(), 0);
    }
}

#[test]
fn warning_radio_is_selectable_but_only_verified_setup_can_open_review() {
    let (mut app, context) = preview("warning", 900.0, 660.0, 1.0);
    let parked = app.config.adapters[0].device_id.take().unwrap();
    app.config.adapters[1].device_id = Some(app.adapters[1].id.0.clone());
    app.adapters.reverse();
    let render = |app: &mut NativeApp, events| {
        context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 660.0))),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    };
    let find = |app: &mut NativeApp, label: &str| {
        for _ in 0..3 {
            render(app, vec![]);
        }
        render(app, vec![])
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text().contains(label) => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let click = |app: &mut NativeApp, label: &str| {
        let pos = find(app, label);
        render(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    };
    click(&mut app, "Set up WinUSB");
    assert!(app.review.is_none());
    click(&mut app, "Select an adapter");
    click(&mut app, "Code 10");
    assert_eq!(app.config.adapters[0].device_id.as_ref(), Some(&parked));
    assert!(!app.radio_ready(0));
    click(&mut app, "Set up WinUSB");
    assert!(app.review.is_some());
    find(&mut app, &parked);
    find(&mut app, "Device Manager warning");
    app.adapters[1].windows.as_mut().unwrap().setup_blocked = Some("Disabled".into());
    click(&mut app, "Set up WinUSB");
    assert!(app.review.is_none());
    app.adapters[1].driver = Some("WinUSB".into());
    assert!(!app.radio_ready(0));
    assert!(!app.action_pending && app.background.receiver.try_iter().next().is_none());
}

#[test]
fn adapter_review_expires_on_ambiguous_inventory_or_changed_service() {
    let (mut app, context) = preview("winusb", 900.0, 660.0, 1.0);
    assert!(app.review.is_some());
    app.adapters[0].driver = Some("WinUSB".into());
    let _ = frame(&mut app, &context, 0);
    assert!(app.review.is_none());
    assert!(app.radios_ready());
    app.adapters.push(app.adapters[0].clone());
    assert!(!app.radios_ready());
    app.adapters.pop();
    app.config.adapters[0].device_id = app.config.adapters[1].device_id.clone();
    assert!(!app.radio_ready(0) && !app.radio_ready(1));
    app.accept_inventory(Err("USB unavailable".into()));
    assert!(app.adapters.is_empty());
    assert_eq!(app.message, Some(("USB unavailable".into(), true)));
}

#[test]
fn adapter_change_blocks_start_before_refresh_and_during_pending_restart() {
    let (mut app, _) = preview("setup", 900.0, 660.0, 1.0);
    let mut inventory = app.adapters.clone();
    inventory[0].driver = Some("WinUSB".into());
    app.finish_change(Err("Elevation cancelled".into()));
    assert_eq!(app.message, Some(("Elevation cancelled".into(), true)));
    assert!(app.adapters.is_empty() && !app.radios_ready());
    app.finish_change(Ok(("Driver switched".into(), false)));
    assert!(!app.radios_ready());
    app.accept_inventory(Ok(inventory.clone()));
    assert!(app.radios_ready());
    app.finish_change(Ok(("Restart Windows".into(), true)));
    app.accept_inventory(Ok(inventory));
    assert!(!app.radios_ready() && app.restart_required);
}

#[test]
fn gyro_calibration_follows_only_the_same_normalized_bluetooth_peer() {
    let (mut app, _) = preview("setup", 900.0, 660.0, 1.0);
    for (controller, address) in app
        .config
        .controllers
        .iter_mut()
        .zip(["aa:bb:cc:dd:ee:01", "aa:bb:cc:dd:ee:02"])
    {
        controller.bluetooth_address = Some(address.into());
        controller.gyro_bias_radians_per_second = [0.01, -0.02, 0.03];
        controller.gyro_bias_calibrated = true;
    }
    let before = app.config.clone();
    app.set_controller_peer(0, "  Aa:Bb:Cc:Dd:Ee:01 ", false);
    let left = &app.config.controllers[0];
    assert_eq!(left.bluetooth_address.as_deref(), Some("AA:BB:CC:DD:EE:01"));
    assert!(left.gyro_bias_calibrated);
    assert_eq!(left.gyro_bias_radians_per_second, [0.01, -0.02, 0.03]);
    assert_eq!(app.config.controllers[1], before.controllers[1]);

    for (side, address, random, expected) in [
        (0, "aa:bb:cc:dd:ee:03", false, Some("AA:BB:CC:DD:EE:03")),
        (1, "aa:bb:cc:dd:ee:02", true, Some("AA:BB:CC:DD:EE:02")),
        (0, "  ", false, None),
    ] {
        app.config = before.clone();
        app.setup_dirty = false;
        app.set_controller_peer(side, address, random);
        let changed = &app.config.controllers[side];
        assert_eq!(changed.bluetooth_address.as_deref(), expected);
        assert_eq!(changed.address_is_random, random);
        assert!(!changed.gyro_bias_calibrated);
        assert_eq!(changed.gyro_bias_radians_per_second, [0.0; 3]);
        assert_eq!(
            app.config.controllers[1 - side],
            before.controllers[1 - side]
        );
        assert!(app.setup_dirty);
        app.config.validate().unwrap();
    }
}

#[test]
fn output_selector_changes_only_the_draft_and_never_posts_preview_work() {
    use jc2_core::OutputProfile;
    for (width, height, scale) in [(1120., 780., 1.), (900., 660., 1.), (1120., 780., 1.5)] {
        for (state, profile) in [
            ("output", OutputProfile::JoyConPair),
            ("optical", OutputProfile::OpticalMouse),
            ("presets", OutputProfile::KeyboardMouse),
        ] {
            let (mut app, context) = preview(state, width, height, scale);
            let mode = app.config.mode;
            for n in 0..20 {
                let _ = frame(&mut app, &context, n);
            }
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let profiles = app.layout.profiles.unwrap();
            assert!(profiles.iter().all(|r| viewport.contains_rect(*r)));
            assert!(
                app.layout
                    .controls
                    .iter()
                    .all(|r| r.left() >= 31.0 && r.right() <= width - 30.0)
            );
            assert_eq!(
                app.config.mapping.profile, profile,
                "{state} {width} {scale}"
            );
            assert_eq!(app.mapping_dirty, state == "optical");
            assert_eq!(app.config.mode, mode);
            assert_eq!(app.background.receiver.try_iter().count(), 0);
        }
    }
}

#[test]
fn changing_peer_invalidates_only_its_magnetic_fit() {
    let (mut app, _) = preview("connected", 900., 660., 1.);
    for c in &mut app.config.controllers {
        c.magnetic_calibration = Some(jc2_core::MagneticCalibration {
            center: [1.0; 3],
            radius: [300.; 3],
            rms: 0.01,
        });
    }
    let previous = app.config.controllers.clone();
    app.set_controller_peer(0, "02:00:00:00:00:01", false);
    assert_eq!(app.config.controllers, previous);
    app.set_controller_peer(0, "02:00:00:00:00:01", true);
    assert!(app.config.controllers[0].magnetic_calibration.is_none());
    assert_eq!(app.config.controllers[1], previous[1]);
}

#[test]
fn viewing_an_imported_preset_preserves_valid_values_beyond_the_slider_range() {
    let (mut app, context) = preview("presets", 900., 660., 1.);
    app.config.mapping.optical_mouse = true;
    app.config.mapping.stick_mouse_counts_per_second = 50.;
    app.config.mapping.stick_deadzone = 0.55;
    app.config.mapping.optical_gain = 4.0;
    app.config.validate().unwrap();
    let before = app.config.mapping.clone();
    for n in 0..20 {
        let _ = frame(&mut app, &context, n);
    }
    assert_eq!(before, app.config.mapping);
    assert!(!app.mapping_dirty);
}

#[test]
fn calibration_preview_scrolls_without_starting_jobs_or_mutating_sensor_policy() {
    for (width, height, scale) in [(1120., 780., 1.), (900., 660., 1.), (1120., 780., 1.5)] {
        let (mut app, context) = preview("sensors", width, height, scale);
        let before = app.config.clone();
        for n in 0..20 {
            let _ = frame(&mut app, &context, n);
        }
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
        assert!(viewport.contains_rect(app.layout.primary.unwrap()));
        assert!(app.layout.modes.unwrap()[0].top() < 180.);
        assert!(
            app.layout
                .controls
                .iter()
                .all(|r| r.left() >= 31. && r.right() <= width - 30.)
        );
        assert_eq!(before.mapping, app.config.mapping);
        assert_eq!(before.controllers, app.config.controllers);
        assert!(!app.action_pending && !app.mapping_dirty);
        assert_eq!(app.background.receiver.try_iter().count(), 0);
    }
}

#[test]
fn controller_dropdown_opens_before_scan_and_selects_only_its_own_peer() {
    use jc2_transport::{BluetoothAddress, BluetoothAddressKind};
    let (mut app, context) = preview("oem", 1120.0, 780.0, 1.0);
    let render = |app: &mut NativeApp, events| {
        context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1120.0, 780.0))),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    };
    let find = |app: &mut NativeApp, label: &str, right: bool| {
        for _ in 0..3 {
            render(app, vec![]);
        }
        render(app, vec![])
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(t) = &shape.shape
                    && t.galley.text().contains(label)
                    && (!right || t.visual_bounding_rect().center().x > 560.0)
                {
                    Some(t.visual_bounding_rect().center())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let click = |app: &mut NativeApp, label: &str, right| {
        let pos = find(app, label, right);
        render(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }],
            );
        }
    };
    click(&mut app, "Set up WinUSB", true);
    assert!(app.review.is_none());
    click(&mut app, "Set up WinUSB", false);
    assert!(app.review.is_some());
    find(&mut app, "oem46.inf", false);
    app.adapters[0].windows.as_mut().unwrap().driver_inf = Some("oem99.inf".into());
    find(&mut app, "Code 31", false);
    assert!(app.review.is_none());
    click(&mut app, "Select a controller", false);
    find(&mut app, "Set up WinUSB to scan", false);
    click(&mut app, "Select a controller", false);
    app.adapters[1].windows = None;
    app.adapters[1].driver = Some("WinUSB".into());
    app.peers.insert(
        app.config.controllers[1].id.clone(),
        vec![DiscoveredPeer {
            peer: BluetoothAddress {
                address: "02:00:00:00:00:12".into(),
                kind: BluetoothAddressKind::Random,
            },
            name: Some("Synthetic right".into()),
            rssi: -41,
        }],
    );
    click(&mut app, "Select a controller", true);
    click(&mut app, "Synthetic right", true);
    assert_eq!(
        app.config.controllers[1].bluetooth_address.as_deref(),
        Some("02:00:00:00:00:12")
    );
    assert!(app.config.controllers[1].address_is_random);
    assert!(app.config.controllers[0].bluetooth_address.is_none());
    assert!(app.setup_dirty && app.scanning.is_empty() && !app.action_pending);
    click(&mut app, "Synthetic right", true);
    click(&mut app, "No controller", true);
    assert!(app.config.controllers[1].bluetooth_address.is_none());
}

#[test]
fn paired_gyro_selector_stages_each_choice_without_changing_profile() {
    use jc2_core::{GyroSource, OutputProfile};
    let (mut app, context) = preview("output", 1120., 780., 1.);
    for i in 0..5 {
        let _ = frame(&mut app, &context, i);
    }
    for (index, expected) in [
        (0, GyroSource::Left),
        (2, GyroSource::Independent),
        (1, GyroSource::Right),
    ] {
        let pos = app.layout.gyro.unwrap()[index].center();
        for pressed in [true, false] {
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1120., 780.))),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| app.render(ctx),
            );
        }
        assert_eq!(app.config.mapping.gyro_source, expected);
        assert_eq!(app.config.mapping.profile, OutputProfile::JoyConPair);
        assert!(app.mapping_dirty && !app.action_pending);
    }
}

#[test]
fn diagnostics_distinguishes_actual_input_rate_from_connection_interval() {
    for (width, height, scale) in [(1120., 780., 1.), (900., 660., 1.), (1120., 780., 1.5)] {
        let (mut app, context) = preview("diagnostics", width, height, scale);
        for i in 0..4 {
            let _ = frame(&mut app, &context, i);
        }
        let output = frame(&mut app, &context, 4);
        for label in [
            "Input rate",
            "BLE interval",
            "120.0 Hz",
            "132.5 Hz",
            "7.50 ms",
        ] {
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()==label && shape.clip_rect.contains_rect(t.visual_bounding_rect()))),"{label} at {width} / {scale}");
        }
    }
}

#[test]
fn wake_review_expires_when_peer_changes_without_launching_a_job() {
    let (mut app, ctx) = preview("wake", 900., 660., 1.);
    frame(&mut app, &ctx, 0);
    assert!(app.wake_review.is_some());
    app.config.controllers[0].bluetooth_address = Some("02:00:00:00:00:03".into());
    frame(&mut app, &ctx, 1);
    assert!(app.wake_review.is_none());
    assert!(!app.action_pending);
}

#[test]
fn stopped_recording_switch_arms_without_starting_engine() {
    let (mut app, context) = preview("trial", 900., 660., 1.);
    let render = |app: &mut NativeApp, events| {
        context.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 660.))),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    };
    let find = |app: &mut NativeApp, label: &str, right: bool| {
        for _ in 0..3 {
            render(app, vec![]);
        }
        render(app, vec![])
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(t) = &shape.shape
                    && t.galley.text().contains(label)
                    && (!right || t.visual_bounding_rect().center().x > 560.0)
                {
                    Some(t.visual_bounding_rect().center())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("missing {label}"))
    };
    let click = |app: &mut NativeApp, label: &str, right| {
        let pos = find(app, label, right);
        render(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }],
            );
        }
    };

    for expected in [true, false] {
        click(&mut app, "Record controller input locally", false);
        assert_eq!(app.record_next_start, expected);
        assert!(!app.running() && !app.action_pending);
    }
}

#[test]
fn wake_prompt_remains_visible_in_compact_diagnostics() {
    let (mut app, ctx) = preview("trial", 900., 660., 1.);
    let prompt = "Left: press a button now · Right: connecting";
    app.study_progress = Some(Arc::new(Mutex::new(prompt.into())));
    app.action_pending = true;
    for i in 0..3 {
        let _ = frame(&mut app, &ctx, i);
    }
    let out = frame(&mut app, &ctx, 3);
    assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==prompt && s.clip_rect.contains_rect(t.visual_bounding_rect()))));
}

#[test]
fn compact_diagnostics_shows_05_soak() {
    let (mut app, ctx) = preview("trial", 900., 660., 1.);
    for i in 0..3 {
        let _ = frame(&mut app, &ctx, i);
    }
    let out = frame(&mut app, &ctx, 3);
    assert!(out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Start 400 Hz · 05" && s.clip_rect.contains_rect(t.visual_bounding_rect()))));
}
