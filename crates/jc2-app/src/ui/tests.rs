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
