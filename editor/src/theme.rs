//! How the editor looks: dark and quiet, so that the colours of the world count.

use egui::{Color32, Context, CornerRadius, FontId, Shadow, Stroke, TextStyle, Visuals, vec2};

pub const ACCENT: Color32 = Color32::from_rgb(76, 154, 255);
pub const PANEL: Color32 = Color32::from_rgb(38, 39, 43);
pub const BAR: Color32 = Color32::from_rgb(30, 31, 34);
pub const FIELD: Color32 = Color32::from_rgb(24, 25, 27);
pub const LINE: Color32 = Color32::from_rgb(58, 60, 66);
pub const TEXT: Color32 = Color32::from_rgb(214, 216, 221);
pub const WEAK: Color32 = Color32::from_rgb(146, 150, 160);
pub const WARN: Color32 = Color32::from_rgb(255, 176, 66);
pub const GONE: Color32 = Color32::from_rgb(255, 96, 88);
/// Of the axes x, y and z.
pub const AXES: [Color32; 3] = [
    Color32::from_rgb(240, 82, 82),
    Color32::from_rgb(112, 204, 82),
    Color32::from_rgb(76, 138, 255),
];

pub fn set(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, LINE);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(5);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.extreme_bg_color = FIELD;
    visuals.faint_bg_color = Color32::from_rgb(44, 45, 50);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.hyperlink_color = ACCENT;
    visuals.slider_trailing_fill = true;
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    for (own, fill, line, text) in [
        (
            &mut widgets.inactive,
            Color32::from_rgb(54, 56, 62),
            LINE,
            TEXT,
        ),
        (
            &mut widgets.hovered,
            Color32::from_rgb(68, 71, 79),
            Color32::from_rgb(92, 96, 106),
            Color32::WHITE,
        ),
        (
            &mut widgets.active,
            Color32::from_rgb(82, 86, 96),
            ACCENT,
            Color32::WHITE,
        ),
        (&mut widgets.open, Color32::from_rgb(54, 56, 62), LINE, TEXT),
    ] {
        own.bg_fill = fill;
        own.weak_bg_fill = fill;
        own.bg_stroke = Stroke::new(1.0_f32, line);
        own.fg_stroke = Stroke::new(1.0_f32, text);
        own.corner_radius = CornerRadius::same(4);
        own.expansion = 0.0;
    }
    style.visuals = visuals;
    style.spacing.item_spacing = vec2(6.0, 5.0);
    style.spacing.button_padding = vec2(7.0, 3.0);
    style.spacing.interact_size = vec2(28.0, 22.0);
    style.spacing.slider_width = 110.0;
    style.spacing.menu_width = 240.0;
    for (name, size) in [
        (TextStyle::Body, 12.5),
        (TextStyle::Button, 12.5),
        (TextStyle::Small, 10.5),
        (TextStyle::Heading, 15.0),
    ] {
        style.text_styles.insert(name, FontId::proportional(size));
    }
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(11.5));
    style.interaction.tooltip_delay = 0.35;
    // Text of buttons is no text to select.
    style.interaction.selectable_labels = false;
    ctx.set_style(style);
}
