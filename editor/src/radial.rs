//! The circle that a click with the right button opens: what one most likely wants to do there, and
//! around it the blocks that were used last.

use egui::{Align2, Color32, Id, LayerId, Order, Pos2, Response, Shape, Stroke, Ui, vec2};
use lohko_app::{App, Met};

use crate::{
    clip::Turn,
    editor::{Chosen, Editor, Tool},
    icons::{self, Icon},
    select::Join,
    shapes::{Style, Voxel},
    theme,
};

pub struct Radial {
    middle: Pos2,
    met: Option<Met>,
    cell: Option<(Voxel, Voxel, [i32; 3])>,
    since: Option<f64>,
}

impl Radial {
    pub fn new(middle: Pos2, met: Option<Met>, cell: Option<(Voxel, Voxel, [i32; 3])>) -> Self {
        Self {
            middle,
            met,
            cell,
            since: None,
        }
    }
}

type Does = fn(&mut Editor, &mut App);

const HOLE: f32 = 30.0;
const INNER: f32 = 100.0;
const OUTER: f32 = 146.0;

/// With something selected or hanging, what can be done with it. Else, what can be done here.
fn actions(editor: &Editor) -> [(&'static str, Icon, Does); 8] {
    if editor.float.is_some() {
        return [
            ("Place", icons::PASTE, |e, app| e.place(app)),
            ("Rotate", icons::ROTATE, |e, app| {
                e.turn(app, Turn::Around(1))
            }),
            ("Larger", icons::PLUS, |e, app| e.scale_by(app, 2.0)),
            ("Flip", icons::FLIP, |e, app| e.turn(app, Turn::Flip(0))),
            ("Cancel", icons::CLOSE, |e, app| e.cancel(app)),
            ("Tip over", icons::REDO, |e, app| {
                e.turn(app, Turn::Around(0))
            }),
            ("Smaller", icons::BOX, |e, app| e.scale_by(app, 0.5)),
            ("Stamp", icons::COPY, |e, app| e.stamp(app)),
        ];
    }
    if editor.selection.is_some() {
        return [
            ("Copy", icons::COPY, |e, app| _ = e.copy(app)),
            ("Paste", icons::PASTE, |e, app| e.paste(app)),
            ("Fill", icons::FILL, |e, app| e.fill(app, Style::Filled)),
            ("Replace", icons::REPLACE, |e, app| e.replace(app, None)),
            ("Delete", icons::DELETE, |e, app| e.delete(app, "Delete")),
            ("Rotate", icons::ROTATE, |e, app| {
                e.turn(app, Turn::Around(1))
            }),
            ("Transform", icons::MOVE, |e, app| {
                e.set_tool(app, Tool::Move)
            }),
            ("Cut", icons::CUT, |e, app| e.cut(app)),
        ];
    }
    [
        ("Pick", icons::PICK, |e, app| e.pick(app)),
        ("Paste", icons::PASTE, |e, app| e.paste(app)),
        ("Paint", icons::PAINT, |e, app| e.set_tool(app, Tool::Paint)),
        ("Erase", icons::ERASE, |e, app| e.set_tool(app, Tool::Erase)),
        ("Ask AI", icons::ASK, |e, _| e.talk.open = true),
        ("Focus", icons::FOCUS, |e, app| e.focus(app)),
        ("Select", icons::WAND, |e, app| e.wand(app, Join::New)),
        ("Draw", icons::DRAW, |e, app| e.set_tool(app, Tool::Draw)),
    ]
}

impl Editor {
    /// Draws the circle if it is open, and does what is clicked.
    pub(crate) fn turn_radial(&mut self, ui: &Ui, app: &mut App, seen: &Response) {
        let Some(radial) = &mut self.radial else {
            return;
        };
        let first = radial.since.is_none();
        let since = *radial.since.get_or_insert(self.now);
        // All of it has to be on the screen.
        let area = seen.rect.shrink(OUTER + 8.0);
        let middle = if area.is_positive() {
            area.clamp(radial.middle)
        } else {
            seen.rect.center()
        };
        let (met, cell) = (radial.met, radial.cell);
        let grown = (((self.now - since) / 0.12) as f32).clamp(0.0, 1.0);
        let grown = 0.7 + 0.3 * (1.0 - (1.0 - grown).powi(3));
        if grown < 1.0 {
            ui.ctx().request_repaint();
        }
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Foreground, Id::new("radial")));

        let all = actions(self);
        // What was used, and then what comes first in the palette.
        let mut recent: Vec<Chosen> = self.recent.iter().take(12).cloned().collect();
        for swatch in &self.swatches {
            if recent.len() < 12 && recent.iter().all(|c| c.id != swatch.id) {
                recent.push(Chosen {
                    id: swatch.id.clone(),
                    ..Chosen::default()
                });
            }
        }
        let pointer = ui.input(|i| i.pointer.latest_pos()).unwrap_or(middle);
        let by = pointer - middle;
        let far = by.length();
        // From the top and with the clock.
        let angle = by.x.atan2(-by.y).rem_euclid(std::f32::consts::TAU);
        let nth = |count: usize| {
            let share = std::f32::consts::TAU / count as f32;
            ((angle + share / 2.0) / share) as usize % count
        };
        let inner = (HOLE..INNER).contains(&far).then(|| nth(all.len()));
        let outer = ((INNER..OUTER + 20.0).contains(&far) && !recent.is_empty())
            .then(|| nth(recent.len().max(12)))
            .filter(|i| *i < recent.len());

        painter.circle_filled(middle, (OUTER + 3.0) * grown, Color32::from_black_alpha(70));
        for (i, (name, icon, _)) in all.iter().enumerate() {
            let lit = inner == Some(i);
            let fill = if lit {
                theme::ACCENT
            } else {
                theme::PANEL.gamma_multiply(0.96)
            };
            let ends = [HOLE * grown, (INNER - 2.0) * grown];
            let at = slice(&painter, middle, i, all.len(), ends, fill);
            let rect = egui::Rect::from_center_size(at - vec2(0.0, 7.0), vec2(22.0, 22.0));
            icon.draw(&painter, rect, Color32::WHITE);
            painter.text(
                at + vec2(0.0, 11.0),
                Align2::CENTER_CENTER,
                name,
                egui::FontId::proportional(10.5),
                if lit { Color32::WHITE } else { theme::TEXT },
            );
        }
        for i in 0..recent.len().max(12) {
            let lit = outer == Some(i);
            let fill = if lit {
                theme::ACCENT
            } else {
                theme::BAR.gamma_multiply(0.94)
            };
            let ends = [(INNER + 1.0) * grown, OUTER * grown];
            let at = slice(&painter, middle, i, recent.len().max(12), ends, fill);
            if let Some(swatch) = recent.get(i).and_then(|c| self.swatch(&c.id)) {
                icons::block(
                    &painter,
                    egui::Rect::from_center_size(at, vec2(30.0, 30.0)),
                    swatch,
                );
            }
        }
        let said = match (inner, outer) {
            (_, Some(i)) => self.swatch(&recent[i].id).map(|s| s.name.clone()),
            _ => None,
        };
        if let Some(said) = said {
            crate::tools::label(&painter, middle + vec2(0.0, OUTER + 18.0), &said);
        }
        painter.circle(
            middle,
            (HOLE - 3.0) * grown,
            theme::BAR,
            Stroke::new(1.0_f32, theme::LINE),
        );
        let close = egui::Rect::from_center_size(middle, vec2(16.0, 16.0));
        icons::CLOSE.draw(&painter, close, theme::WEAK);

        // The click that opened it is still there in the first picture.
        let clicked = ui.input(|i| i.pointer.any_click() || i.pointer.any_pressed());
        if first || !clicked {
            return;
        }
        self.radial = None;
        // It does its thing where it was opened.
        (self.met, self.cell) = (met, cell);
        if let Some(i) = inner {
            (all[i].2)(self, app);
        } else if let Some(i) = outer {
            self.choose(recent[i].clone());
        }
    }
}

/// A part of a ring. Gives its middle.
fn slice(
    painter: &egui::Painter,
    middle: Pos2,
    i: usize,
    count: usize,
    [near, far]: [f32; 2],
    fill: Color32,
) -> Pos2 {
    let share = std::f32::consts::TAU / count as f32;
    let at = |angle: f32, far: f32| middle + vec2(angle.sin(), -angle.cos()) * far;
    let own = share * i as f32;
    const PARTS: usize = 6;
    // In small pieces, each of which bulges outwards only.
    let edge = |k: usize, far: f32| {
        // The same gap all the way out.
        let half = share / 2.0 - 1.2 / far;
        at(own - half + 2.0 * half * k as f32 / PARTS as f32, far)
    };
    let mut mesh = egui::Mesh::default();
    for k in 0..=PARTS {
        mesh.colored_vertex(edge(k, near), fill);
        mesh.colored_vertex(edge(k, far), fill);
        if k > 0 {
            let n = 2 * k as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    // Smooth edges.
    let round: Vec<Pos2> = (0..=PARTS)
        .map(|k| edge(k, far))
        .chain((0..=PARTS).rev().map(|k| edge(k, near)))
        .collect();
    painter.add(Shape::closed_line(round, Stroke::new(1.0_f32, fill)));
    at(own, (near + far) / 2.0)
}
