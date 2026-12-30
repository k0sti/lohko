//! The edges of boxes in the world, such as the cursor of someone who builds. They are lines of the
//! same width near and far, over all that is in the world and under the 2D tree.

use epaint::{ClippedShape, Color32, Pos2, Rect, Shape, Stroke};
use glam::{DVec3, Mat4, Vec3};

use crate::{app::App, flat::ink, place::Frame, value::Value};

/// Pieces of a quarter of a circle.
const PIECES: usize = 6;

/// An outline in the tree.
pub(crate) struct Outline {
    /// Only for this person.
    only: Option<i64>,
    frame: Frame,
    half: DVec3,
    round: f64,
    width: f32,
    colour: Color32,
}

/// Someone who sees them: where from, from around there to their part of the screen, and that part
/// in points.
pub(crate) struct Sight {
    pub person: Option<i64>,
    pub at: DVec3,
    pub view: Mat4,
    pub part: Rect,
}

impl App {
    pub(crate) fn outlines(&self) -> Vec<Outline> {
        let world = self.world();
        let tree = &world.tree;
        let mut all = Vec::new();
        for id in tree.with("outline.size").iter().copied() {
            let (mut only, mut up, mut shown) = (None, Some(id), true);
            while let Some(own) = up {
                shown &= tree.get(own, "node.shown") != Some(&Value::Flag(false));
                if let Some(Value::Int(person)) = tree.get(own, "node.for") {
                    only = only.or(Some(*person));
                }
                up = tree.up(own);
            }
            let mine = only.is_none_or(|p| self.here.as_ref().is_none_or(|h| h.contains(&p)));
            let size = tree.get(id, "outline.size").and_then(Value::three);
            let Some(size) = size.filter(|_| shown && mine) else {
                continue;
            };
            let number = |name, first: f64| {
                let own = tree.get(id, name).and_then(Value::number);
                own.unwrap_or(first)
            };
            let half = DVec3::from(size).abs() / 2.0;
            let style = &self.package().style;
            let colour = tree.get(id, "outline.colour").and_then(Value::text);
            let colour = style.colour(colour.unwrap_or("shell")).unwrap_or_default();
            all.push(Outline {
                only,
                frame: world.frame(id),
                half,
                round: number("outline.round", 0.1) * 2.0 * half.min_element(),
                width: number("outline.width", 1.5) as f32,
                colour: ink(colour),
            });
        }
        all
    }
}

impl Outline {
    /// The edge of a side, whose corners are round.
    fn ring(&self, axis: usize, up: f64) -> Vec<DVec3> {
        let [b, c] = [1, 2].map(|i| (axis + i) % 3);
        // A sharp corner is one point: blueprints have many boxes, and each point of a line costs.
        let pieces = if self.round > 0.0 { PIECES } else { 0 };
        let mut all = Vec::with_capacity(4 * (pieces + 1));
        for (i, (x, y)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
            .into_iter()
            .enumerate()
        {
            for piece in 0..=pieces {
                let turn = (i as f64 + piece as f64 / PIECES as f64) * std::f64::consts::FRAC_PI_2;
                let mut at = DVec3::ZERO;
                at[axis] = up * self.half[axis];
                at[b] = x * (self.half[b] - self.round) + turn.cos() * self.round;
                at[c] = y * (self.half[c] - self.round) + turn.sin() * self.round;
                all.push(at);
            }
        }
        all
    }

    pub fn draw(&self, eye: &Sight, out: &mut Vec<ClippedShape>) {
        if self
            .only
            .is_some_and(|p| eye.person.is_some_and(|e| e != p))
        {
            return;
        }
        let on_screen = |at: DVec3| {
            let at = DVec3::from(self.frame.put(at.to_array())) - eye.at;
            let at = eye.view * at.as_vec3().extend(1.0);
            // Not what is behind the eye.
            (at.w > 0.02).then(|| {
                let at: Vec3 = at.truncate() / at.w;
                let part = eye.part;
                Pos2::new(
                    part.center().x + at.x * part.width() / 2.0,
                    part.center().y - at.y * part.height() / 2.0,
                )
            })
        };
        let from = DVec3::from(self.frame.seen(eye.at.to_array()));
        let (mut near, mut far) = (Vec::new(), Vec::new());
        for axis in 0..3 {
            for up in [-1.0, 1.0] {
                let ring: Vec<_> = self.ring(axis, up).into_iter().map(on_screen).collect();
                let looks = from[axis] * up > self.half[axis];
                let to = if looks { &mut near } else { &mut far };
                if ring.iter().all(Option::is_some) {
                    to.push((ring.into_iter().flatten().collect::<Vec<_>>(), true));
                    continue;
                }
                let ring = [ring.clone(), vec![ring[0]]].concat();
                let runs = ring.split(Option::is_none).filter(|run| run.len() > 1);
                to.extend(runs.map(|run| (run.iter().flatten().copied().collect(), false)));
            }
        }
        let mut draw = |all: &[(Vec<Pos2>, bool)], width: f32, colour: Color32| {
            for (points, closed) in all {
                let (points, pen) = (points.clone(), Stroke::new(width, colour));
                let shape = match closed {
                    true => Shape::closed_line(points, pen),
                    false => Shape::line(points, pen),
                };
                let clip_rect = eye.part;
                out.push(ClippedShape { clip_rect, shape });
            }
        };
        // The sides that look away are faint, and a dark edge keeps the others clear on snow.
        draw(&far, self.width * 0.7, self.colour.gamma_multiply(0.22));
        draw(&near, self.width + 1.6, Color32::from_black_alpha(70));
        draw(&near, self.width, self.colour);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    #[test]
    fn a_sharp_side_has_four_points() {
        let mut one = super::Outline {
            only: None,
            frame: crate::place::Frame::with(|_| None),
            half: glam::DVec3::ONE,
            round: 0.0,
            width: 1.0,
            colour: Default::default(),
        };
        assert_eq!(one.ring(0, 1.0).len(), 4);
        one.round = 0.1;
        assert_eq!(one.ring(0, 1.0).len(), 4 * (super::PIECES + 1));
    }

    use super::*;
    use crate::{Files, Package};

    #[test]
    fn who_an_outline_is_for_sees_all_of_it() {
        let nodes = "
[child.eye]
camera.fov = 60
[child.own]
node.for = 1
node.place = [0, 0, -5]
outline.size = [1, 1, 1]
[child.hidden]
node.shown = false
outline.size = [1, 1, 1]
";
        let manifest = "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\n";
        let texts = [("app.toml", manifest), ("nodes/app.toml", nodes)];
        let files = Files {
            texts: texts.map(|(p, t)| (p.to_owned(), t.to_owned())).into(),
            folder: "a".into(),
            bytes: BTreeMap::new(),
        };
        let app = App::start(Package::load(files, Vec::new()).unwrap(), 1).unwrap();
        let all = app.outlines();
        assert_eq!(all.len(), 1);
        let part = Rect::from_min_max(Pos2::ZERO, Pos2::new(200.0, 100.0));
        let drawn = |person: i64, at: DVec3| {
            let view = Mat4::perspective_rh(1.0, 2.0, 0.1, 100.0);
            let mut out = Vec::new();
            let person = Some(person);
            all[0].draw(
                &Sight {
                    person,
                    at,
                    view,
                    part,
                },
                &mut out,
            );
            out
        };
        // Straight ahead only the front looks here: faint are the other five, and it is drawn twice.
        let seen = drawn(1, DVec3::ZERO);
        assert_eq!(seen.len(), 5 + 2);
        let middle = seen[6].shape.visual_bounding_rect().center();
        assert!((middle - part.center()).length() < 0.5, "{middle:?}");
        // From above and beside it, three do.
        assert_eq!(drawn(1, DVec3::new(2.0, 2.0, 0.0)).len(), 3 + 3 * 2);
        assert!(drawn(2, DVec3::ZERO).is_empty());
    }
}
