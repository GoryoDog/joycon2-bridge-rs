use std::{hash::Hash, ops::RangeInclusive};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use jc2_core::OperatingMode;

use super::motion::{ButtonMotion, Spring};

pub(super) const BACKGROUND: Color32 = Color32::WHITE;
pub(super) const SURFACE: Color32 = Color32::from_rgb(239, 239, 244);
pub(super) const TEXT: Color32 = Color32::from_rgb(29, 29, 31);
pub(super) const MUTED: Color32 = Color32::from_rgb(92, 92, 99);
pub(super) const ACCENT: Color32 = Color32::from_rgb(50, 145, 255);
pub(super) const ACTION: Color32 = Color32::from_rgb(0, 102, 204);
pub(super) const ERROR: Color32 = Color32::from_rgb(158, 43, 34);

#[derive(Clone, Copy, Default)]
pub(super) struct Effects {
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
}

pub(super) fn configure(context: &egui::Context) {
    context.set_theme(egui::Theme::Light);
    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(16.0, 8.0);
    style.spacing.interact_size = vec2(40.0, 40.0);
    style.spacing.slider_width = 240.0;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.panel_fill = BACKGROUND;
    style.visuals.window_fill = BACKGROUND;
    style.visuals.extreme_bg_color = BACKGROUND;
    style.visuals.faint_bg_color = SURFACE;
    style.visuals.selection.bg_fill = Color32::from_rgb(214, 234, 255);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, ACTION);
    style.visuals.window_corner_radius = CornerRadius::same(20);
    style.visuals.widgets.inactive.bg_fill = Color32::WHITE;
    style.visuals.widgets.inactive.weak_bg_fill = Color32::WHITE;
    style.visuals.widgets.inactive.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(215, 215, 221));
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(248, 248, 251);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(248, 248, 251);
    style.visuals.widgets.hovered.bg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(185, 199, 215));
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(232, 241, 253);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(232, 241, 253);
    style.visuals.widgets.active.bg_stroke = Stroke::new(2.0_f32, ACCENT);
    for visual in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        visual.corner_radius = CornerRadius::same(12);
        visual.fg_stroke = Stroke::new(1.0_f32, TEXT);
    }
    for (text_style, size) in [
        (egui::TextStyle::Small, 13.0),
        (egui::TextStyle::Body, 15.0),
        (egui::TextStyle::Button, 15.0),
        (egui::TextStyle::Monospace, 15.0),
        (egui::TextStyle::Heading, 19.0),
    ] {
        style
            .text_styles
            .insert(text_style, FontId::proportional(size));
    }
    context.set_style(style);
}

fn keyboard_activated(ui: &Ui, response: &Response) -> bool {
    ui.is_enabled()
        && response.has_focus()
        && ui.input(|input| input.key_pressed(Key::Space) || input.key_pressed(Key::Enter))
}

fn focus_ring(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(radius.saturating_add(2)),
            Stroke::new(2.0_f32, ACCENT),
            StrokeKind::Outside,
        );
    }
}

pub(super) fn glass(ui: &Ui, rect: Rect, radius: u8, effects: Effects) {
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(18),
    };
    ui.painter()
        .add(shadow.as_shape(rect, CornerRadius::same(radius)));
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(radius),
        if effects.reduced_transparency {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(219)
        },
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, Color32::from_white_alpha(235)),
        StrokeKind::Inside,
    );
}

#[derive(Clone, Copy)]
pub(super) enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
    Current,
}

pub(super) struct ButtonSpec<'a> {
    pub label: &'a str,
    pub size: Vec2,
    pub kind: ButtonKind,
    pub enabled: bool,
}

impl<'a> ButtonSpec<'a> {
    pub fn secondary(label: &'a str, width: f32) -> Self {
        Self {
            label,
            size: vec2(width, 40.0),
            kind: ButtonKind::Secondary,
            enabled: true,
        }
    }
    pub fn primary(label: &'a str) -> Self {
        Self {
            label,
            size: vec2(152.0, 48.0),
            kind: ButtonKind::Primary,
            enabled: true,
        }
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn compact(mut self) -> Self {
        self.size.y = 32.0;
        self
    }
    pub fn current(mut self, active: bool) -> Self {
        self.kind = if active {
            ButtonKind::Current
        } else {
            ButtonKind::Quiet
        };
        self
    }
    pub fn quiet(mut self) -> Self {
        self.kind = ButtonKind::Quiet;
        self
    }
}

pub(super) fn button(
    ui: &mut Ui,
    salt: impl Hash,
    spec: ButtonSpec<'_>,
    effects: Effects,
) -> (Response, bool) {
    let id = ui.make_persistent_id(("liquid-button", salt));
    let (rect, _) = ui.allocate_exact_size(spec.size, Sense::hover());
    let response = ui.interact(
        rect,
        id,
        if spec.enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, spec.enabled, spec.label));
    let mut motion = ui
        .ctx()
        .data_mut(|data| data.get_temp::<ButtonMotion>(id).unwrap_or_default());
    let dt = ui.input(|input| input.stable_dt).min(0.1);
    let pressed = spec.enabled && response.is_pointer_button_down_on();
    let hover = if spec.enabled && response.hovered() && !effects.reduced_motion {
        response
            .hover_pos()
            .map(|position| (position - rect.center()) / rect.size() * 3.0)
            .unwrap_or(Vec2::ZERO)
    } else {
        Vec2::ZERO
    };
    let active = motion.scale.step(
        if pressed { 0.97 } else { 1.0 },
        dt,
        16.0,
        0.6,
        effects.reduced_motion,
    ) | motion.x.step(
        hover.x.clamp(-1.5, 1.5),
        dt,
        17.0,
        0.42,
        effects.reduced_motion,
    ) | motion.y.step(
        hover.y.clamp(-1.5, 1.5),
        dt,
        12.0,
        0.34,
        effects.reduced_motion,
    );
    let painted = Rect::from_center_size(
        rect.center() + vec2(motion.x.value, motion.y.value),
        rect.size() * motion.scale.value,
    );
    match spec.kind {
        ButtonKind::Primary => {
            let shadow = egui::epaint::Shadow {
                offset: [0, 2],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(18),
            };
            ui.painter()
                .add(shadow.as_shape(painted, CornerRadius::same(12)));
            ui.painter().rect_filled(
                painted,
                CornerRadius::same(12),
                if spec.enabled {
                    ACTION
                } else {
                    Color32::from_rgb(222, 225, 231)
                },
            );
        }
        ButtonKind::Secondary => glass(ui, painted, 12, effects),
        ButtonKind::Quiet | ButtonKind::Current => {
            if response.hovered() || matches!(spec.kind, ButtonKind::Current) {
                ui.painter()
                    .rect_filled(painted, CornerRadius::same(12), SURFACE);
            }
        }
    }
    let color = if !spec.enabled {
        MUTED
    } else if matches!(spec.kind, ButtonKind::Current) {
        ACTION
    } else if matches!(spec.kind, ButtonKind::Primary) {
        Color32::WHITE
    } else {
        TEXT
    };
    ui.painter().text(
        painted.center(),
        Align2::CENTER_CENTER,
        spec.label,
        FontId::proportional(15.0),
        color,
    );
    focus_ring(ui, &response, 12);
    ui.ctx().data_mut(|data| data.insert_temp(id, motion));
    if active {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    let activated = spec.enabled && (response.clicked() || keyboard_activated(ui, &response));
    (response, activated)
}

pub(super) struct ModeResponse {
    pub changed: bool,
    pub rects: [Rect; 3],
}

pub(super) fn mode_selector(
    ui: &mut Ui,
    mode: &mut OperatingMode,
    effects: Effects,
    enabled: bool,
) -> ModeResponse {
    segmented(
        ui,
        "operation-mode",
        mode,
        [
            (OperatingMode::BothControllers, "Both controllers"),
            (OperatingMode::LeftControllerOnly, "Left only"),
            (OperatingMode::Paused, "Paused"),
        ],
        effects,
        enabled,
    )
}

pub(super) fn segmented<T: Copy + Eq>(
    ui: &mut Ui,
    salt: &'static str,
    mode: &mut T,
    options: [(T, &'static str); 3],
    effects: Effects,
    enabled: bool,
) -> ModeResponse {
    let modes = options.map(|(value, _)| value);
    let labels = options.map(|(_, label)| label);
    let mode_index = |value| modes.iter().position(|item| *item == value).unwrap_or(0);
    let width = ui.available_width().min(672.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 48.0), Sense::hover());
    let id = ui.make_persistent_id(salt);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(24), SURFACE);
    let inner = rect.shrink(4.0);
    let segment_width = inner.width() / 3.0;
    let rects = std::array::from_fn(|index| {
        Rect::from_min_size(
            pos2(inner.left() + index as f32 * segment_width, inner.top()),
            vec2(segment_width, inner.height()),
        )
    });
    let previous = *mode;
    let focused_before_interaction = ui.memory(|memory| memory.focused());
    let mut responses = Vec::new();
    for index in 0..3 {
        let response = ui.interact(
            rects[index],
            id.with(index),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::RadioButton,
                enabled,
                *mode == modes[index],
                labels[index],
            )
        });
        if enabled && (response.clicked() || keyboard_activated(ui, &response)) {
            *mode = modes[index];
        }
        if enabled && ui.is_enabled() && focused_before_interaction == Some(response.id) {
            let direction = ui.input(|input| {
                i32::from(input.key_pressed(Key::ArrowRight))
                    - i32::from(input.key_pressed(Key::ArrowLeft))
            });
            if direction != 0 {
                let next = (index as i32 + direction).clamp(0, 2) as usize;
                *mode = modes[next];
                ui.memory_mut(|memory| memory.request_focus(id.with(next)));
            }
        }
        responses.push(response);
    }
    let mut lens = ui.ctx().data_mut(|data| {
        data.get_temp::<Spring>(id)
            .unwrap_or_else(|| Spring::at(mode_index(previous) as f32))
    });
    let active = lens.step(
        mode_index(*mode) as f32,
        ui.input(|input| input.stable_dt),
        16.0,
        0.6,
        effects.reduced_motion,
    );
    let lens_rect = Rect::from_min_size(
        pos2(inner.left() + lens.value * segment_width, inner.top()),
        vec2(segment_width, inner.height()),
    );
    glass(ui, lens_rect, 20, effects);
    for index in 0..3 {
        ui.painter().text(
            rects[index].center(),
            Align2::CENTER_CENTER,
            labels[index],
            FontId::proportional(15.0),
            if *mode == modes[index] { TEXT } else { MUTED },
        );
        focus_ring(ui, &responses[index], 20);
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, lens));
    if active {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    ModeResponse {
        changed: *mode != previous,
        rects,
    }
}

pub(super) fn switch_row(
    ui: &mut Ui,
    salt: impl Hash,
    label: &str,
    value: &mut bool,
    effects: Effects,
) -> Response {
    let id = ui.make_persistent_id(("liquid-switch", salt));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let mut response = ui.interact(rect, id, Sense::click());
    if response.clicked() || keyboard_activated(ui, &response) {
        *value = !*value;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label));
    ui.painter().text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(15.0),
        TEXT,
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 26.0, rect.center().y), vec2(52.0, 28.0));
    ui.painter().rect_filled(
        track,
        CornerRadius::same(14),
        if *value {
            ACTION
        } else {
            Color32::from_rgb(207, 209, 216)
        },
    );
    let mut spring = ui.ctx().data_mut(|data| {
        data.get_temp::<Spring>(id)
            .unwrap_or_else(|| Spring::at(if *value { 1.0 } else { 0.0 }))
    });
    let active = spring.step(
        if *value { 1.0 } else { 0.0 },
        ui.input(|input| input.stable_dt),
        16.0,
        0.6,
        effects.reduced_motion,
    );
    let thumb = Rect::from_center_size(
        pos2(track.left() + 14.0 + spring.value * 24.0, track.center().y),
        vec2(24.0, 24.0),
    );
    glass(ui, thumb, 12, effects);
    focus_ring(ui, &response, 12);
    ui.ctx().data_mut(|data| data.insert_temp(id, spring));
    if active {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    response
}

pub(super) struct SliderSpec<'a> {
    pub label: &'a str,
    pub range: RangeInclusive<f64>,
    pub suffix: &'a str,
}
pub(super) struct SliderResponse {
    pub changed: bool,
    pub track: Rect,
}

pub(super) fn slider(
    ui: &mut Ui,
    salt: impl Hash,
    value: &mut f64,
    spec: SliderSpec<'_>,
    effects: Effects,
) -> SliderResponse {
    ui.horizontal(|ui| {
        ui.label(spec.label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Keep the readout clear of the floating scroll bar.
            ui.add_space(16.0);
            ui.label(egui::RichText::new(format!("{:.2}{}", *value, spec.suffix)).color(MUTED));
        });
    });
    let id = ui.make_persistent_id(("liquid-slider", salt));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let mut response = ui.interact(rect, id, Sense::click_and_drag());
    let minimum = *spec.range.start();
    let maximum = *spec.range.end();
    let previous = *value;
    let track = Rect::from_center_size(rect.center(), vec2((rect.width() - 28.0).max(1.0), 4.0));
    if response.is_pointer_button_down_on()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let proportion = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
        *value = minimum + f64::from(proportion) * (maximum - minimum);
    }
    if ui.is_enabled() && response.has_focus() {
        ui.input(|input| {
            let step = (maximum - minimum) / 100.0;
            if input.key_pressed(Key::ArrowLeft) {
                *value -= step;
            }
            if input.key_pressed(Key::ArrowRight) {
                *value += step;
            }
            if input.key_pressed(Key::Home) {
                *value = minimum;
            }
            if input.key_pressed(Key::End) {
                *value = maximum;
            }
        });
    }
    // A valid imported gain can exceed the slider's editing range. Merely
    // rendering a preset must preserve such values until the user edits them.
    if *value != previous {
        *value = value.clamp(minimum, maximum);
    }
    if *value != previous {
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), *value, spec.label));
    let proportion = ((*value - minimum) / (maximum - minimum)).clamp(0., 1.) as f32;
    let center = pos2(track.left() + track.width() * proportion, track.center().y);
    ui.painter().rect_filled(
        track,
        CornerRadius::same(2),
        Color32::from_rgb(213, 215, 223),
    );
    ui.painter().rect_filled(
        Rect::from_min_max(track.min, pos2(center.x, track.bottom())),
        CornerRadius::same(2),
        ACCENT,
    );
    let mut lens = ui.ctx().data_mut(|data| {
        data.get_temp::<Spring>(id)
            .unwrap_or_else(|| Spring::at(1.0))
    });
    let active = lens.step(
        if response.is_pointer_button_down_on() {
            1.18
        } else {
            1.0
        },
        ui.input(|input| input.stable_dt),
        16.0,
        0.6,
        effects.reduced_motion,
    );
    let diameter = 26.0 * lens.value;
    glass(
        ui,
        Rect::from_center_size(center, Vec2::splat(diameter)),
        (diameter / 2.0).round() as u8,
        effects,
    );
    ui.painter().circle_stroke(
        center,
        diameter / 2.0,
        Stroke::new(1.0_f32, Color32::from_rgb(199, 210, 224)),
    );
    focus_ring(ui, &response, 12);
    ui.ctx().data_mut(|data| data.insert_temp(id, lens));
    if active {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    SliderResponse {
        changed: response.changed(),
        track: rect,
    }
}

pub(super) fn heading(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(19.0).strong());
}
pub(super) fn caption(ui: &mut Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text).size(13.0).color(MUTED));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        channel(color.r()) * 0.2126 + channel(color.g()) * 0.7152 + channel(color.b()) * 0.0722
    }

    #[test]
    fn foreground_and_primary_action_meet_normal_text_contrast() {
        assert!((luminance(BACKGROUND) + 0.05) / (luminance(TEXT) + 0.05) >= 4.5);
        assert!((luminance(SURFACE) + 0.05) / (luminance(MUTED) + 0.05) >= 4.5);
        assert!((luminance(BACKGROUND) + 0.05) / (luminance(ACTION) + 0.05) >= 4.5);
    }

    #[test]
    fn pointer_selection_changes_mode_and_stays_inside_compact_viewport() {
        let context = egui::Context::default();
        configure(&context);
        let mut mode = OperatingMode::BothControllers;
        let mut rects = [Rect::NOTHING; 3];
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 660.0))),
            ..Default::default()
        };
        let _ = context.run(input.clone(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                rects = mode_selector(ui, &mut mode, Effects::default(), true).rects;
            });
        });
        let position = rects[1].center();
        for pressed in [true, false] {
            let mut frame = input.clone();
            frame.events = vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = context.run(frame, |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    rects = mode_selector(ui, &mut mode, Effects::default(), true).rects;
                });
            });
        }
        assert_eq!(mode, OperatingMode::LeftControllerOnly);
        assert!(
            rects
                .iter()
                .all(|rect| rect.right() <= 900.0 && rect.bottom() <= 660.0)
        );
        assert!((rects[0].right() - rects[1].left()).abs() < 0.01);
    }

    fn key_event(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }
    }

    #[test]
    fn keyboard_mode_moves_one_segment_per_key_and_switch_and_slider_are_operable() {
        let context = egui::Context::default();
        configure(&context);
        let mut mode = OperatingMode::BothControllers;
        let mut enabled = false;
        let mut value = 0.5;
        let mut ids = [egui::Id::NULL; 3];
        let render = |ui: &mut Ui,
                      mode: &mut OperatingMode,
                      enabled: &mut bool,
                      value: &mut f64,
                      ids: &mut [egui::Id; 3]| {
            ids[0] = ui.make_persistent_id("operation-mode").with(0_usize);
            let _ = mode_selector(ui, mode, Effects::default(), true);
            ids[1] = ui.make_persistent_id(("liquid-switch", "test-switch"));
            switch_row(
                ui,
                "test-switch",
                "Enable pointer",
                enabled,
                Effects::default(),
            );
            ids[2] = ui.make_persistent_id(("liquid-slider", "test-slider"));
            slider(
                ui,
                "test-slider",
                value,
                SliderSpec {
                    label: "Sensitivity",
                    range: 0.0..=1.0,
                    suffix: "",
                },
                Effects::default(),
            );
        };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 660.0))),
            focused: true,
            ..Default::default()
        };
        let _ = context.run(input.clone(), |context| {
            egui::CentralPanel::default().show(context, |ui| {
                render(ui, &mut mode, &mut enabled, &mut value, &mut ids)
            });
        });
        for (focus, key) in [
            (ids[0], Key::ArrowRight),
            (ids[1], Key::Space),
            (ids[2], Key::End),
        ] {
            context.memory_mut(|memory| memory.request_focus(focus));
            let mut input = input.clone();
            input.events = vec![key_event(key)];
            let _ = context.run(input, |context| {
                egui::CentralPanel::default().show(context, |ui| {
                    render(ui, &mut mode, &mut enabled, &mut value, &mut ids)
                });
            });
        }
        assert_eq!(
            mode,
            OperatingMode::LeftControllerOnly,
            "one arrow must not skip to Paused"
        );
        assert!(enabled, "Space must activate the focused switch");
        assert_eq!(value, 1.0, "End must reach the slider maximum");
    }
}
