//! Signs of tools and actions, drawn as lines, so that they are sharp in any size.

use egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

use crate::{editor::Tool, theme, view::Mode};

/// Lines on a square of 24 by 24: `m` goes to a place, `l` draws there, `z` closes, `o` is a circle
/// with a radius, `d` a dot, and `a` a part of a circle between two angles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Icon(&'static str);

macro_rules! icons {
    ($($name:ident = $lines:literal;)*) => {
        $(pub const $name: Icon = Icon($lines);)*
        #[cfg(test)]
        const ALL: &[Icon] = &[$($name),*];
    };
}

icons! {
    SELECT = "m 4 8 l 4 4 l 8 4 m 11 4 l 14 4 m 17 4 l 20 4 l 20 8 m 20 11 l 20 14 m 20 17 l 20 20 l 17 20 m 14 20 l 11 20 m 8 20 l 4 20 l 4 17 m 4 14 l 4 11";
    WAND = "m 4 20 l 14 10 m 16 3 l 16 7 m 14 5 l 18 5 m 20 10 l 20 13 m 18.5 11.5 l 21.5 11.5 m 9 4 l 9 7 m 7.5 5.5 l 10.5 5.5";
    MOVE = "m 12 3 l 12 21 m 3 12 l 21 12 m 9.5 5.5 l 12 3 l 14.5 5.5 m 9.5 18.5 l 12 21 l 14.5 18.5 m 5.5 9.5 l 3 12 l 5.5 14.5 m 18.5 9.5 l 21 12 l 18.5 14.5";
    DRAW = "m 4 20 l 5 15.5 l 16 4.5 l 19.5 8 l 8.5 19 z m 13.5 7 l 17 10.5";
    ERASE = "m 9 20 l 4 15 l 14 5 l 20 11 l 11 20 z m 9 10 l 15 16 m 11 20 l 20 20";
    PAINT = "m 20 4 l 11 12 l 13 14 z m 11 12 l 8 13.5 l 7 17 l 4 20 l 10 19.5 l 13 14";
    CUBE = "m 12 3 l 20 7.5 l 20 16.5 l 12 21 l 4 16.5 l 4 7.5 z m 4 7.5 l 12 12 l 20 7.5 m 12 12 l 12 21";
    FILL = "m 10 4 l 18 12 l 11 19 l 4 12 z m 4 12 l 18 12 m 10 4 l 8 2 m 20 15 l 21.5 18 l 20 19.5 l 18.5 18 z";
    SCULPT = "m 2 19 l 9 7 l 13 13 l 16 9 l 22 19 z m 12 3 l 12 6 m 10.5 4.2 l 12 2.7 l 13.5 4.2";
    PICK = "m 4 20 l 5 16 l 13 8 l 16 11 l 8 19 z m 11.5 6.5 l 17.5 12.5 m 14 7 l 17 4 l 20 7 l 17 10";
    THING = "m 12 21 l 6.5 13 m 12 21 l 17.5 13 a 12 9.5 6.5 148 392 o 12 9.5 2";
    COPY = "m 9 9 l 20 9 l 20 20 l 9 20 z m 6 15 l 4 15 l 4 4 l 15 4 l 15 6";
    CUT = "o 6 18 2.7 o 18 18 2.7 m 7.5 15.7 l 16 4 m 16.5 15.7 l 8 4";
    PASTE = "m 8 5 l 5 5 l 5 21 l 19 21 l 19 5 l 16 5 m 9 3 l 15 3 l 15 7 l 9 7 z m 9 12 l 15 12 m 9 16 l 15 16";
    DELETE = "m 4 7 l 20 7 m 9 7 l 9 4 l 15 4 l 15 7 m 6 7 l 7 21 l 17 21 l 18 7 m 10 11 l 10 17 m 14 11 l 14 17";
    REPLACE = "m 4 9 l 19 9 m 15.5 5.5 l 19 9 l 15.5 12.5 m 20 16 l 5 16 m 8.5 12.5 l 5 16 l 8.5 19.5";
    ROTATE = "a 12 12 8 -60 210 m 16.5 1.5 l 16 5.1 l 19.6 6";
    FLIP = "m 12 3 l 12 6 m 12 9 l 12 12 m 12 15 l 12 18 m 9 6 l 9 18 l 3 18 z m 15 6 l 15 18 l 21 18 z";
    UNDO = "m 8 5 l 4 9 l 8 13 m 4 9 l 14 9 a 14 14 5 -90 90 m 14 19 l 9 19";
    REDO = "m 16 5 l 20 9 l 16 13 m 20 9 l 10 9 a 10 14 5 90 270 m 10 19 l 15 19";
    FOCUS = "m 4 8 l 4 4 l 8 4 m 16 4 l 20 4 l 20 8 m 20 16 l 20 20 l 16 20 m 8 20 l 4 20 l 4 16 o 12 12 3.5";
    ASK = "m 10 4 l 12 10 l 18 12 l 12 14 l 10 20 l 8 14 l 2 12 l 8 10 z m 18.5 3 l 18.5 8 m 16 5.5 l 21 5.5";
    EYE = "m 2 12 l 6 8 l 12 6 l 18 8 l 22 12 l 18 16 l 12 18 l 6 16 z o 12 12 3";
    SHUT = "m 2 12 l 6 15.5 l 12 17 l 18 15.5 l 22 12 m 6 15.5 l 4.5 18 m 12 17 l 12 20 m 18 15.5 l 19.5 18";
    PLAY = "m 7 4 l 19 12 l 7 20 z";
    PAUSE = "m 8 5 l 8 19 m 16 5 l 16 19";
    FLY = "m 3 11 l 21 4 l 14 21 l 11 13 z m 11 13 l 21 4";
    WALK = "o 13 4.5 2 m 12 9 l 11 14 l 14 17 l 14 22 m 11 14 l 9 18 l 6 21 m 8 13 l 9 10 l 12 9 l 15 12 l 18 12.5";
    ORBIT = "o 12 12 3 a 12 12 9 20 160 a 12 12 9 200 340 m 21.8 11.5 l 20.4 15.1 l 17 13.6 m 2.2 12.5 l 3.6 8.9 l 7 10.4";
    LIGHT = "o 12 12 4 m 12 2.5 l 12 5 m 12 19 l 12 21.5 m 2.5 12 l 5 12 m 19 12 l 21.5 12 m 5.3 5.3 l 7 7 m 17 17 l 18.7 18.7 m 18.7 5.3 l 17 7 m 7 17 l 5.3 18.7";
    GRID = "m 4 4 l 20 4 l 20 20 l 4 20 z m 9.3 4 l 9.3 20 m 14.6 4 l 14.6 20 m 4 9.3 l 20 9.3 m 4 14.6 l 20 14.6";
    SAVE = "m 4 4 l 16 4 l 20 8 l 20 20 l 4 20 z m 8 4 l 8 9 l 15 9 l 15 4 m 8 20 l 8 14 l 16 14 l 16 20";
    CLOSE = "m 6 6 l 18 18 m 18 6 l 6 18";
    PLUS = "m 12 5 l 12 19 m 5 12 l 19 12";
    HOLLOW = "m 4 4 l 20 4 l 20 20 l 4 20 z m 9 9 l 15 9 l 15 15 l 9 15 z";
    BALL = "o 12 12 8.5 a 12 6 10.4 35 145";
    CYLINDER = "m 5 6.5 l 5 17.5 m 19 6.5 l 19 17.5 m 5 6.5 l 8 4.3 l 12 3.5 l 16 4.3 l 19 6.5 l 16 8.7 l 12 9.5 l 8 8.7 z m 5 17.5 l 8 19.7 l 12 20.5 l 16 19.7 l 19 17.5";
    CONE = "m 5 17.5 l 12 3 l 19 17.5 l 16 19.7 l 12 20.5 l 8 19.7 z";
    PYRAMID = "m 12 3 l 21 17 l 11 21 l 3 16 z m 12 3 l 11 21";
    LINE = "m 5 19 l 19 5 d 5 19 2.2 d 19 5 2.2";
    BOX = "m 5 5 l 19 5 l 19 19 l 5 19 z";
}

impl Icon {
    pub fn draw(self, painter: &Painter, rect: Rect, colour: Color32) {
        let scale = rect.width().min(rect.height()) / 24.0;
        let corner = rect.center() - Vec2::splat(12.0 * scale);
        let stroke = Stroke::new((1.7 * scale).max(1.2), colour);
        for shape in self.shapes(corner, scale, stroke) {
            painter.add(shape);
        }
    }

    fn shapes(self, corner: Pos2, scale: f32, stroke: Stroke) -> Vec<Shape> {
        let mut words = self.0.split(' ');
        let mut all = Vec::new();
        let mut line: Vec<Pos2> = Vec::new();
        let end = |line: &mut Vec<Pos2>, all: &mut Vec<Shape>| {
            if line.len() > 1 {
                all.push(Shape::line(std::mem::take(line), stroke));
            }
            line.clear();
        };
        while let Some(word) = words.next() {
            let mut next = || {
                words
                    .next()
                    .and_then(|w| w.parse::<f32>().ok())
                    .unwrap_or(f32::NAN)
            };
            let mut place = || corner + vec2(next(), next()) * scale;
            match word {
                "m" => {
                    end(&mut line, &mut all);
                    line.push(place());
                }
                "l" => line.push(place()),
                "z" => {
                    all.push(Shape::closed_line(std::mem::take(&mut line), stroke));
                }
                "o" => all.push(Shape::circle_stroke(place(), next() * scale, stroke)),
                "d" => all.push(Shape::circle_filled(place(), next() * scale, stroke.color)),
                "a" => {
                    end(&mut line, &mut all);
                    let (middle, far) = (place(), next() * scale);
                    let (from, to) = (next().to_radians(), next().to_radians());
                    let parts = 20;
                    let at = |i| {
                        let angle = from + (to - from) * i as f32 / parts as f32;
                        middle + vec2(angle.cos(), angle.sin()) * far
                    };
                    all.push(Shape::line((0..=parts).map(at).collect(), stroke));
                }
                _ => {}
            }
        }
        end(&mut line, &mut all);
        all
    }
}

pub fn of_tool(tool: Tool) -> Icon {
    match tool {
        Tool::Select => SELECT,
        Tool::Wand => WAND,
        Tool::Move => MOVE,
        Tool::Draw => DRAW,
        Tool::Erase => ERASE,
        Tool::Paint => PAINT,
        Tool::Shape => CUBE,
        Tool::Fill => FILL,
        Tool::Sculpt => SCULPT,
        Tool::Pick => PICK,
        Tool::Thing => THING,
    }
}

pub fn of_mode(mode: Mode) -> Icon {
    match mode {
        Mode::Fly => FLY,
        Mode::Walk => WALK,
        Mode::Orbit => ORBIT,
    }
}

/// A square with an icon to click.
pub fn button(ui: &mut Ui, icon: Icon, size: f32, on: bool, tip: &str) -> Response {
    let (rect, answer) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    answer.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, tip));
    let look = ui.style().interact(&answer);
    if on {
        ui.painter()
            .rect_filled(rect, 4.0, theme::ACCENT.gamma_multiply(0.42));
    } else if answer.hovered() && enabled {
        ui.painter().rect_filled(rect, 4.0, look.weak_bg_fill);
    }
    let colour = match (enabled, on || answer.hovered()) {
        (false, _) => theme::WEAK.gamma_multiply(0.5),
        (_, true) => Color32::WHITE,
        _ => theme::TEXT,
    };
    icon.draw(ui.painter(), rect.shrink(size * 0.18), colour);
    if tip.is_empty() {
        answer
    } else {
        answer.on_hover_text(tip)
    }
}

/// A small cube of a block. `spread` makes its sides uneven, as its colours are.
pub fn block(painter: &Painter, rect: Rect, swatch: &lohko_app::Swatch) {
    let far = rect.width().min(rect.height()) / 2.0;
    let middle = rect.center();
    let at = |x: f32, y: f32| pos2(middle.x + x * far, middle.y + y * far);
    let [r, g, b] = swatch.colour;
    let is_clear = swatch.clear > 0.05;
    let shade = |light: f32| {
        // What one sees through is lighter, as something is behind it.
        let more = if is_clear { 70.0 } else { 0.0 };
        let [r, g, b] = [r, g, b].map(|v| ((f32::from(v) + more) * light).min(255.0) as u8);
        Color32::from_rgb(r, g, b).gamma_multiply(if is_clear { 0.6 } else { 1.0 })
    };
    let own = if swatch.glows { 1.15 } else { 1.0 };
    let sides = [
        (
            [
                at(0.0, -0.96),
                at(0.86, -0.48),
                at(0.0, 0.0),
                at(-0.86, -0.48),
            ],
            1.08,
        ),
        (
            [
                at(-0.86, -0.48),
                at(0.0, 0.0),
                at(0.0, 0.96),
                at(-0.86, 0.48),
            ],
            0.82,
        ),
        (
            [at(0.0, 0.0), at(0.86, -0.48), at(0.86, 0.48), at(0.0, 0.96)],
            0.62,
        ),
    ];
    for (i, (side, light)) in sides.into_iter().enumerate() {
        let light = if swatch.glows { own } else { light };
        let edge = if is_clear {
            Stroke::new(1.0_f32, shade(1.3).gamma_multiply(1.6))
        } else {
            Stroke::NONE
        };
        painter.add(Shape::convex_polygon(side.to_vec(), shade(light), edge));
        if swatch.spread <= 0.0 {
            continue;
        }
        // A few smaller cells that are lighter and darker.
        let [a, b, _, d] = side;
        for cell in 0..9usize {
            let mix = (cell * 7 + i * 5 + swatch.id.len()) % 5;
            if mix == 2 {
                continue;
            }
            let by = (mix as f32 - 2.0) * swatch.spread.min(0.5) * 0.35;
            let (u, v) = ((cell % 3) as f32 / 3.0, (cell / 3) as f32 / 3.0);
            let place = |u: f32, v: f32| a + (b - a) * u + (d - a) * v;
            let part = 1.0 / 3.0;
            let corners = [
                place(u, v),
                place(u + part, v),
                place(u + part, v + part),
                place(u, v + part),
            ];
            let colour = shade(light * (1.0 + by));
            painter.add(Shape::convex_polygon(
                corners.to_vec(),
                colour,
                Stroke::NONE,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_drawn() {
        for icon in ALL {
            let shapes = icon.shapes(Pos2::ZERO, 1.0, Stroke::new(1.0_f32, Color32::WHITE));
            assert!(!shapes.is_empty(), "{icon:?}");
            for shape in shapes {
                let rect = shape.visual_bounding_rect();
                assert!(rect.is_finite(), "{icon:?}");
                assert!(
                    Rect::from_min_max(pos2(-1.0, -1.0), pos2(25.0, 25.0)).contains_rect(rect),
                    "{icon:?} {rect}"
                );
            }
        }
    }
}
