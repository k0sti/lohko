//! The rule that grows a form, step by step, in the native window. The web page has its own.

use egui::{Color32, Context, FontId, RichText, Ui};
use lohko_demo::grow::{
    recipe::Recipe,
    rules::{Piece, Step, pieces},
};

const WIDTH: f32 = 330.0;
const DRAWN: Color32 = Color32::from_rgb(255, 196, 96);
const CHANGED: Color32 = Color32::from_rgb(140, 220, 255);

pub struct Rules {
    /// Shown while a number is dragged; the form follows on release.
    draft: Recipe,
    /// The form when last seen, as others change it too.
    seen: Recipe,
}

impl Rules {
    pub fn new(recipe: Recipe) -> Self {
        Self {
            draft: recipe,
            seen: recipe,
        }
    }

    /// Draw the window. Gives what the form should be, if a number was changed.
    pub fn draw(&mut self, context: &Context, open: &mut bool, now: &Recipe) -> Option<Recipe> {
        if self.seen != *now {
            (self.draft, self.seen) = (*now, *now);
        }
        let mut moving = false;
        egui::Window::new("Function of the form (F3)")
            .open(open)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
            .default_size([WIDTH, 620.0])
            .vscroll(true)
            .show(context, |ui| {
                ui.set_max_width(WIDTH);
                moving = self.steps(ui);
            });
        (!moving && self.draft != self.seen).then_some(self.draft)
    }

    /// True while a number is dragged.
    fn steps(&mut self, ui: &mut Ui) -> bool {
        let rule = self.draft.kind.rule();
        ui.label(RichText::new(format!("The {} rule", self.draft.kind.name())).strong())
            .on_hover_text(rule.file);
        ui.label(rule.says);
        ui.label(self.draft.says());
        ui.horizontal_wrapped(|ui| {
            ui.weak("Drag a number; a double click types it.");
            ui.colored_label(DRAWN, "as drawn");
            ui.colored_label(CHANGED, "changed");
        });
        let mut moving = false;
        for steps in rule.steps.chunk_by(|a, b| a.by == b.by) {
            ui.add_space(6.0);
            ui.label(RichText::new(steps[0].by).strong().color(CHANGED));
            for step in steps {
                ui.group(|ui| moving |= self.card(ui, step));
            }
        }
        moving
    }

    fn card(&mut self, ui: &mut Ui, step: &Step) -> bool {
        let mut moving = false;
        ui.vertical(|ui| {
            ui.set_width(WIDTH - 24.0);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
            ui.label(RichText::new(step.title).strong());
            for line in step.formula.lines() {
                ui.horizontal(|ui| {
                    for piece in pieces(line) {
                        match piece {
                            Piece::Text(text) => _ = ui.label(RichText::new(text).size(11.5)),
                            Piece::Number(key) => moving |= self.number(ui, key),
                        }
                    }
                });
            }
            ui.label(RichText::new(step.says).size(11.0).weak());
        });
        moving
    }

    fn number(&mut self, ui: &mut Ui, key: &str) -> bool {
        let info = self.draft.numbers().find(|i| i.key == key);
        let info = info.expect("steps have numbers of their rule");
        let mut value = self.draft.get(key).expect("its own number");
        let origin = self.draft.origin(key).expect("its own number");
        let from = match origin.limits {
            Some([min, max]) if min < max => format!("{min} to {max} for {}", self.draft.like),
            _ => format!("always {} for {}", origin.drawn, self.draft.like),
        };
        let hint = format!(
            "{} ({key}): {}\nDrawn as {}, {from}. It can be {} to {}.",
            info.label, info.hint, origin.drawn, info.min, info.max
        );
        let decimals = match info.step {
            s if s >= 1.0 => 0,
            s if s >= 0.01 => 2,
            _ => 3,
        };
        let color = if value == origin.drawn {
            DRAWN
        } else {
            CHANGED
        };
        let response = ui
            .scope(|ui| {
                ui.style_mut().override_font_id = Some(FontId::proportional(11.5));
                ui.visuals_mut().override_text_color = Some(color);
                ui.add(
                    egui::DragValue::new(&mut value)
                        .range(info.min..=info.max)
                        .speed((info.max - info.min) / 200.0)
                        .fixed_decimals(decimals)
                        .update_while_editing(false),
                )
            })
            .inner
            .on_hover_text(hint);
        if response.changed() {
            self.draft.set(key, value).expect("within its limits");
        }
        response.dragged()
    }
}
