//! The generator as a flow of cards in the native window. The web page has its own.

use egui::{
    Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, UiBuilder, Vec2, pos2, vec2,
};
use lohko_demo::{
    app::App,
    flow::{self, BIOME_COLORS, CARDS, COLUMNS, Flow, Line, Piece, Plot, SAMPLES, Shows},
    params::{BAR_TOP, Params, length},
};

const CARD: Vec2 = vec2(238.0, 146.0);
const GAP: Vec2 = vec2(16.0, 14.0);
const STRIP: f32 = 5.0;
const LINE: Color32 = Color32::from_rgb(140, 190, 250);
const FAINT: Color32 = Color32::from_gray(120);
const ROCK: Color32 = Color32::from_rgb(120, 100, 80);
const RAISED: Color32 = Color32::from_rgb(70, 110, 70);
const LOWERED: Color32 = Color32::from_rgb(120, 65, 60);

pub struct Cards {
    pub open: bool,
    /// Length of the line is two to this many metres.
    octaves: f64,
    /// What is drawn, and what it was made from.
    flow: Option<(Params, Line, Flow)>,
    /// Where the pointer is on the line, 0 to 1.
    pointed: Option<f32>,
}

impl Default for Cards {
    fn default() -> Self {
        Self {
            open: false,
            octaves: 14.0,
            flow: None,
            pointed: None,
        }
    }
}

impl Cards {
    /// Draw the window. Changes `draft`, and tells when the world should follow.
    pub fn draw(&mut self, context: &egui::Context, app: &App, draft: &mut Params) -> bool {
        let line = app.line(self.octaves.exp2());
        if !matches!(&self.flow, Some((p, l, _)) if (p, l) == (draft, &line)) {
            self.flow = Some((*draft, line, Flow::new(draft, &line)));
        }
        let Some((_, _, flow)) = &self.flow else {
            return false;
        };
        let (mut open, mut done) = (self.open, false);
        let (octaves, pointed) = (&mut self.octaves, self.pointed);
        let mut points = None;
        egui::Window::new("Function (F3)")
            .open(&mut open)
            .default_pos([260.0, 30.0])
            .default_size([1010.0, 680.0])
            .scroll([true, true])
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    let slider = egui::Slider::new(octaves, 8.0..=21.0)
                        .step_by(0.5)
                        .custom_formatter(|v, _| length(v.exp2()))
                        .text("of ground, ahead of you to the right");
                    ui.add(slider);
                    ui.weak("Drag a number. A double click types it.");
                });
                let rows = CARDS.iter().map(|c| c.at[1] + 1).max().unwrap_or(1);
                let all = (CARD + GAP) * vec2(COLUMNS as f32, rows as f32) - GAP;
                let (space, _) = ui.allocate_exact_size(all, Sense::hover());
                let rect_of = |[column, row, wide]: [u8; 3]| {
                    let from = space.min + (CARD + GAP) * vec2(column as f32, row as f32);
                    let width = (CARD.x + GAP.x) * wide as f32 - GAP.x;
                    Rect::from_min_size(from, vec2(width, CARD.y))
                };
                arrows(ui.painter(), rect_of);
                for (card, plot) in CARDS.iter().zip(&flow.plots) {
                    let rect = rect_of(card.at);
                    ui.painter()
                        .rect_filled(rect, 5.0, ui.visuals().faint_bg_color);
                    ui.painter().rect_stroke(
                        rect,
                        5.0,
                        Stroke::new(1.0_f32, Color32::from_gray(70)),
                        egui::StrokeKind::Inside,
                    );
                    let inner = UiBuilder::new().max_rect(rect.shrink(7.0));
                    ui.scope_builder(inner, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        ui.label(RichText::new(card.title).strong())
                            .on_hover_text(card.says);
                        for row in card.formula.lines() {
                            ui.horizontal(|ui| done |= formula(ui, row, flow, draft));
                        }
                    });
                    let area = Rect::from_min_max(
                        pos2(rect.left() + 7.0, rect.top() + 68.0),
                        rect.max - vec2(7.0, 7.0),
                    );
                    let hover = ui.interact(area, ui.id().with(card.title), Sense::hover());
                    if let Some(p) = hover.hover_pos().filter(|_| card.shows != Shows::Waves) {
                        points = Some(((p.x - area.left()) / area.width()).clamp(0.0, 1.0));
                    }
                    draw(&ui.painter_at(area), area, card.shows, plot, pointed);
                }
            });
        self.open = open;
        self.pointed = points;
        done
    }
}

/// A line of a formula, with its settings to drag. True when one is let go.
fn formula(ui: &mut egui::Ui, row: &str, flow: &Flow, draft: &mut Params) -> bool {
    let mut done = false;
    for piece in flow::pieces(row, flow.biome) {
        match piece {
            Piece::Text(text) => {
                ui.label(RichText::new(text).size(11.5));
            }
            Piece::Setting(key) => {
                let ([min, max, step, _], Some(mut value)) = (
                    Params::limits(&key).expect("formulas have known settings"),
                    draft.by_key(&key),
                ) else {
                    continue;
                };
                let shown = *draft;
                let number = egui::DragValue::new(&mut value)
                    .range(min..=max)
                    .speed((max - min) / 200.0)
                    .custom_formatter(|v, _| {
                        let value = shown.describe_by_key(&key, v);
                        match key.split_once('.') {
                            Some(_) => format!("{} {value}", flow.biome.name()),
                            None => value,
                        }
                    })
                    .custom_parser(|s| s.split(' ').next_back()?.parse().ok());
                ui.style_mut().override_font_id = Some(FontId::proportional(11.5));
                ui.visuals_mut().override_text_color = Some(Color32::from_rgb(255, 196, 96));
                let response = ui
                    .add(number)
                    .on_hover_text(format!("{key}: {min} to {max}, in steps of {step}"));
                ui.visuals_mut().override_text_color = None;
                if response.changed() {
                    // Within its limits.
                    let _ = draft.set_by_key(&key, value);
                }
                done |= response.drag_stopped() || (response.changed() && !response.dragged());
            }
        }
    }
    done
}

/// From each card to the next, and from the first row to the ones it feeds.
fn arrows(painter: &egui::Painter, rect_of: impl Fn([u8; 3]) -> Rect) {
    let stroke = Stroke::new(2.0_f32, LINE.gamma_multiply(0.7));
    for pair in CARDS.windows(2) {
        let [a, b] = [rect_of(pair[0].at), rect_of(pair[1].at)];
        let tip = if pair[0].at[1] == pair[1].at[1] {
            let y = a.center().y;
            painter.line_segment([pos2(a.right(), y), pos2(b.left(), y)], stroke);
            [
                pos2(b.left(), y),
                pos2(b.left() - 6.0, y - 4.0),
                pos2(b.left() - 6.0, y + 4.0),
            ]
        } else {
            // Down, back to the left and down again.
            let (y, x) = ((a.bottom() + b.top()) / 2.0, b.center().x);
            let from = a.center().x;
            painter.line_segment([pos2(from, a.bottom()), pos2(from, y)], stroke);
            painter.line_segment([pos2(from, y), pos2(x, y)], stroke);
            painter.line_segment([pos2(x, y), pos2(x, b.top())], stroke);
            [
                pos2(x, b.top()),
                pos2(x - 4.0, b.top() - 6.0),
                pos2(x + 4.0, b.top() - 6.0),
            ]
        };
        painter.add(Shape::convex_polygon(
            tip.into(),
            stroke.color,
            Stroke::NONE,
        ));
    }
}

fn draw(painter: &egui::Painter, area: Rect, shows: Shows, plot: &Plot, pointed: Option<f32>) {
    painter.rect_filled(area, 2.0, Color32::from_rgb(13, 16, 21));
    let bottom = area.bottom()
        - if plot.strip.is_empty() {
            0.0
        } else {
            STRIP + 1.0
        };
    let [lo, hi] = plot.range;
    let count = plot.after.len() as f32;
    let x = |i: usize| area.left() + (i as f32 + 0.5) / count * area.width();
    let y = |v: f32| bottom - (v - lo) / (hi - lo) * (bottom - area.top());
    let half = area.width() / count / 2.0 + 0.3;
    let column = |i: usize, a: f32, b: f32, color| {
        let rect = Rect::from_two_pos(pos2(x(i) - half, a), pos2(x(i) + half, b));
        painter.rect_filled(rect, 0.0, color);
    };
    let curve = |values: &[f32], width: f32, color| {
        let points: Vec<Pos2> = values
            .iter()
            .enumerate()
            .map(|(i, v)| pos2(x(i), y(*v)))
            .collect();
        painter.add(Shape::line(points, Stroke::new(width, color)));
    };
    let text = |at, align, text: String| {
        painter.text(
            at,
            align,
            text,
            FontId::proportional(9.0),
            Color32::from_gray(170),
        );
    };
    if shows == Shows::Waves {
        for (i, v) in plot.after.iter().enumerate() {
            let top = y(v.min(BAR_TOP as f32)) - 1.0;
            let bar = Rect::from_two_pos(
                pos2(x(i) - half + 1.3, bottom),
                pos2(x(i) + half - 1.3, top),
            );
            painter.rect_filled(bar, 0.0, LINE.gamma_multiply(0.8));
        }
        return;
    }
    let heights = matches!(shows, Shows::Height(_) | Shows::Ground);
    if heights && lo < 0.0 && hi > 0.0 {
        painter.hline(
            area.x_range(),
            y(0.0),
            Stroke::new(1.0_f32, Color32::from_rgb(40, 90, 170)),
        );
    }
    for &[i, from, to] in &plot.solid {
        column(i as usize, y(from), y(to), ROCK);
    }
    if shows == Shows::Climate {
        curve(&plot.before, 1.5, Color32::from_rgb(240, 120, 90));
    } else {
        for (i, (a, b)) in plot.before.iter().zip(&plot.after).enumerate() {
            if (a - b).abs() > (hi - lo) * 0.004 {
                column(i, y(*a), y(*b), if b > a { RAISED } else { LOWERED });
            }
        }
        curve(&plot.before, 1.0, FAINT);
    }
    curve(&plot.after, 1.5, LINE);
    for (i, share) in plot.strip.iter().enumerate() {
        let color = if shows == Shows::Climate {
            let [r, g, b] = BIOME_COLORS[*share as usize];
            Color32::from_rgb(r, g, b)
        } else {
            Color32::from_rgb(13, 16, 21).lerp_to_gamma(Color32::from_rgb(255, 196, 96), *share)
        };
        column(i, area.bottom() - STRIP, area.bottom(), color);
    }
    // You are in the middle.
    painter.vline(
        area.center().x,
        area.y_range(),
        Stroke::new(1.0_f32, Color32::from_white_alpha(50)),
    );
    let corner = area.min + vec2(3.0, 1.0);
    match shows {
        Shows::Climate => text(
            corner,
            egui::Align2::LEFT_TOP,
            "red: temperature, blue: moisture, 0 to 1".into(),
        ),
        _ => text(corner, egui::Align2::LEFT_TOP, format!("{hi:.0} m")),
    }
    if let Some(t) = pointed {
        let i = ((t * SAMPLES as f32) as usize).min(SAMPLES - 1);
        painter.vline(
            x(i),
            area.y_range(),
            Stroke::new(1.0_f32, Color32::from_white_alpha(140)),
        );
        let value = plot.after[i];
        let said = if shows == Shows::Climate {
            format!("{:.2}, {value:.2}", plot.before[i])
        } else {
            format!("{value:.0} m")
        };
        text(
            area.right_top() + vec2(-3.0, 1.0),
            egui::Align2::RIGHT_TOP,
            said,
        );
    }
}
