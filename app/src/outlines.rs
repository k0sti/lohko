//! The edges of boxes in the world, such as the cursor of someone who builds. They are lines of the
//! same width near and far, over all that is in the world and under the 2D tree.

use std::{collections::BTreeMap, rc::Rc};

use epaint::{ClippedShape, Color32, Pos2, Rect, Shape, Stroke};
use glam::{DVec3, Mat4, Vec3};

use crate::{
    app::App, flat::ink, grid::Corner, host::World, models::VOXELS, place::Frame, tree::Id,
    value::Value,
};

/// Integer corners relative to the low corner of the cursor. Each edge runs in
/// a positive direction. Keep all incident face normals for the near/far test.
struct Edge {
    middle: DVec3,
    half: DVec3,
    normals: u8,
    alpha: f32,
}

pub(crate) struct Grid {
    pub layer: Id,
    finest: Option<u8>,
    samples: BTreeMap<Corner, bool>,
    low: Corner,
    level: u8,
    radius: i32,
    edges: Rc<[Edge]>,
}

impl Grid {
    pub fn overlaps(&self, [low, high]: [Corner; 2]) -> bool {
        // One more neighbour decides whether the outer face is exposed.
        let margin = (self.radius + 1) << self.level;
        (0..3).all(|a| {
            high[a] > self.low[a] - margin && low[a] < self.low[a] + (1 << self.level) + margin
        })
    }
}

fn edges(radius: i32, mut occupied: impl FnMut(Corner) -> bool) -> Rc<[Edge]> {
    let mut lines = BTreeMap::new();
    let range = -radius..=radius;
    for x in range.clone() {
        for y in range.clone() {
            for z in range.clone() {
                let cell = [x, y, z];
                if cell == [0; 3]
                    || DVec3::from(cell.map(f64::from)).length() > radius as f64 + 0.5
                    || !occupied(cell)
                {
                    continue;
                }
                for axis in 0..3 {
                    for side in 0..2 {
                        let mut neighbour = cell;
                        neighbour[axis] += 2 * side - 1;
                        if occupied(neighbour) {
                            continue;
                        }
                        for along in [(axis + 1) % 3, (axis + 2) % 3] {
                            for end in 0..2 {
                                let mut start = cell;
                                start[axis] += side;
                                start[3 - axis - along] += end;
                                *lines.entry((start, along)).or_insert(0u8) |=
                                    1 << (2 * axis + side as usize);
                            }
                        }
                    }
                }
            }
        }
    }
    lines
        .into_iter()
        .filter_map(|((start, along), normals)| {
            let half = DVec3::AXES[along] * 0.5;
            let middle = DVec3::from(start.map(f64::from)) + half - DVec3::splat(0.5);
            // Leave the twelve edges of the pointer to its own rounded strokes.
            if middle.abs().max_element() <= 0.5 {
                return None;
            }
            let t = (1.0 - middle.length() / (radius as f64 + 0.75)).max(0.0) as f32;
            let alpha = 0.84 * t * t * (3.0 - 2.0 * t);
            (alpha > 0.015).then_some(Edge {
                middle,
                half,
                normals,
                alpha,
            })
        })
        .collect()
}

fn nearby(
    world: &World,
    id: Id,
    frame: Frame,
    size: DVec3,
    radius: i32,
) -> Option<(f64, Rc<[Edge]>)> {
    if radius <= 0 || size.min_element() != size.max_element() {
        return None;
    }
    let root = world.tree.root()?;
    let land = if world.tree.get(root, "cells.size").is_some() {
        root
    } else {
        world.first_land()?
    };
    // Refresh a replaced terrain before consulting its samples.
    world.land(land, |_, _| ());
    let finest = world.land_level(land);
    let ground = world.frame(land);
    if frame.turn != ground.turn {
        return None;
    }
    let side = size.x * frame.scale / ground.scale;
    let level = (3..=6).find(|l| {
        let extra = side - f64::from(1 << l) / VOXELS;
        extra.abs() < 1e-6 || (extra - 0.01).abs() < 1e-6
    })?;
    let width = 1 << level;
    let low = ground
        .seen(frame.at)
        .map(|v| (v * VOXELS - f64::from(width) / 2.0).round() as i32);
    if low
        .iter()
        .any(|v| v.unsigned_abs() >= crate::grid::FAR as u32)
    {
        return None;
    }
    let side = f64::from(width) / VOXELS * ground.scale / frame.scale;
    let mut grids = world.grids.borrow_mut();
    let old = grids
        .get(&id)
        .filter(|g| g.layer == land && g.level == level && g.finest == finest);
    if let Some(grid) = old.filter(|g| g.low == low && g.radius == radius) {
        return Some((side, grid.edges.clone()));
    }
    // Carry only the overlap with the previous neighbourhood across a step.
    let mut samples = BTreeMap::new();
    let edges = edges(radius, |offset| {
        let at = std::array::from_fn(|a| low[a] + offset[a] * width);
        *samples.entry(at).or_insert_with(|| {
            old.and_then(|grid| grid.samples.get(&at).copied())
                .unwrap_or_else(|| world.occupied(land, (level, at)))
        })
    });
    grids.retain(|key, _| world.tree.has(*key));
    grids.insert(
        id,
        Grid {
            layer: land,
            finest,
            samples,
            low,
            level,
            radius,
            edges: edges.clone(),
        },
    );
    Some((side, edges))
}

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
    grid: Option<(f64, Rc<[Edge]>)>,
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
            let frame = world.frame(id);
            let grid = nearby(
                &world,
                id,
                frame,
                half * 2.0,
                number("outline.grid", 0.0).min(2.0) as i32,
            );
            all.push(Outline {
                only,
                frame,
                grid,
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
        if let Some((side, edges)) = &self.grid {
            let side = *side;
            for edge in edges.iter() {
                let [Some(a), Some(b)] =
                    [-1.0, 1.0].map(|s| on_screen((edge.middle + edge.half * s) * side))
                else {
                    continue;
                };
                let delta = from - edge.middle * side;
                let near = (0..3).any(|axis| {
                    let side = usize::from(delta[axis] > 0.0);
                    edge.normals & (1 << (2 * axis + side)) != 0
                });
                let alpha = edge.alpha * if near { 1.0 } else { 0.22 };
                let pen = Stroke::new(self.width * 0.9, self.colour.gamma_multiply(alpha));
                out.push(ClippedShape {
                    clip_rect: eye.part,
                    shape: Shape::line_segment([a, b], pen),
                });
            }
        }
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
            grid: None,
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
    fn bricks_need_no_terrain() {
        let mut app = quarry();
        let root = app.tree().root().unwrap();
        app.world_mut().tree.set(root, "terrain.seed", None);
        let number = app
            .world()
            .blocks
            .number("crate", &Default::default(), 0)
            .unwrap();
        app.write(
            root,
            &[crate::editing::Brick {
                level: 4,
                at: [64, 32000, 0],
                number,
            }],
        )
        .unwrap();
        let mut mark = app.outlines().remove(0);
        let grid = mark.grid.take().unwrap();
        assert_eq!(grid.1.len(), 8);
        let id = *app.tree().with("outline.size").first().unwrap();
        app.world_mut()
            .tree
            .set(id, "node.place", Some([3.0, 1001.0, 1.0].into()));
        assert!(app.outlines()[0].grid.as_ref().unwrap().1.is_empty());
    }
    fn quarry() -> App {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/quarry");
        let mut files = Files::from_folder(folder.as_ref()).unwrap();
        files.texts.get_mut("nodes/app.toml").unwrap().push_str(
            "
[child.mark]
node.for = 1
node.place = [1, 1001, 1]
outline.size = [2.01, 2.01, 2.01]
outline.grid = 2
",
        );
        let nodes = files.texts.get_mut("nodes/app.toml").unwrap();
        *nodes = nodes.replace("size = 0.5", "size = 0.25");
        let blocks = files.texts.get_mut("data/blocks.toml").unwrap();
        blocks.push_str("\n[water]\nsize = 16\nmaterial = 'wood'\n");
        App::start(Package::load(files, vec![]).unwrap(), 1).unwrap()
    }

    #[test]
    fn only_exposed_edges_once() {
        assert!(edges(2, |_| true).is_empty());
        assert!(edges(2, |_| false).is_empty());
        let flat = edges(2, |[_, y, _]| y < 0);
        let mut seen = std::collections::BTreeSet::new();
        for edge in flat.iter() {
            assert_eq!(edge.middle.y, -0.5);
            assert!(seen.insert((edge.middle * 2.0).as_ivec3().to_array()));
            assert!(edge.alpha < 0.6);
        }
        assert!(seen.len() > 12);
    }

    #[test]
    fn a_partial_brick_counts_and_water_does_not() {
        let mut app = quarry();
        let land = app.tree().root().unwrap();
        let grid = |app: &App| app.outlines().remove(0).grid.unwrap().1;
        let put = |app: &mut App, x: i32, name| {
            let number = app
                .world()
                .blocks
                .number(name, &Default::default(), 0)
                .unwrap();
            app.write(
                land,
                &[crate::editing::Brick {
                    level: 4,
                    at: [x * 32, 32000, 0],
                    number,
                }],
            )
            .unwrap()
        };
        let empty = grid(&app);
        assert!(empty.is_empty());
        put(&mut app, 100, "crate");
        assert!(Rc::ptr_eq(&empty, &grid(&app)));
        put(&mut app, 2, "water");
        assert!(grid(&app).is_empty());
        put(&mut app, 2, "crate");
        let one = grid(&app);
        assert_eq!(one.len(), 8);
        assert!(Rc::ptr_eq(&one, &grid(&app)));
        put(&mut app, 2, "empty");
        assert!(grid(&app).is_empty());
    }

    #[test]
    fn smooth_ground_matches_what_scripts_count_at_every_size() {
        let app = quarry();
        let world = app.world();
        let land = world.tree.root().unwrap();
        let y = world
            .land(land, |lay, _| lay.nature([0.0; 2]).unwrap().0)
            .unwrap();
        for level in 3..=6 {
            let width = 1 << level;
            let base = (y * VOXELS).floor() as i32;
            for step in -2..=2 {
                let at = [0, base.div_euclid(width) * width + step * width, 0];
                let shape =
                    crate::cells::Shape::Box(at.map(f64::from), at.map(|v| f64::from(v + width)));
                let inside = world.untouched(land, shape).unwrap();
                assert_eq!(world.occupied(land, (level, at)), !inside.is_empty());
            }
        }
    }

    #[test]
    fn a_grid_follows_its_owner_and_size() {
        let app = quarry();
        let mark = *app.tree().with("outline.size").first().unwrap();
        let eye = Sight {
            person: Some(1),
            at: DVec3::new(1.0, 1003.0, 7.0),
            view: Mat4::perspective_rh(1.0, 2.0, 0.1, 100.0),
            part: Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 400.0)),
        };
        let mut outline = app.outlines().remove(0);
        outline.grid = Some((2.0, edges(2, |[_, y, _]| y < 0)));
        let mut out = Vec::new();
        outline.draw(&eye, &mut out);
        assert!(out.len() > 10 && out.iter().all(|s| s.clip_rect == eye.part));
        out.clear();
        outline.draw(
            &Sight {
                person: Some(2),
                ..eye
            },
            &mut out,
        );
        assert!(out.is_empty());
        app.world_mut()
            .tree
            .set(mark, "outline.size", Some([0.26; 3].into()));
        let grid = app.outlines().remove(0).grid.unwrap();
        assert_eq!(grid.0, 0.25);
        assert!(!Rc::ptr_eq(&grid.1, &outline.grid.unwrap().1));
    }

    #[test]
    #[ignore = "timing on warm terrain"]
    fn cost() {
        let app = quarry();
        let root = app.tree().root().unwrap();
        let mark = *app.tree().with("outline.size").first().unwrap();
        let y = app
            .world()
            .land(root, |lay, _| lay.nature([0.0; 2]).unwrap().0)
            .unwrap();
        for size in [0.25, 2.0] {
            app.world_mut()
                .tree
                .set(mark, "outline.size", Some([size + 0.01; 3].into()));
            let eye = Sight {
                person: Some(1),
                at: DVec3::new(0.0, y + 3.0, 6.0),
                view: Mat4::perspective_rh(1.0, 2.0, 0.1, 100.0),
                part: Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 720.0)),
            };
            for step in [8, 1, 0] {
                let mut times = Vec::new();
                for i in 0..201 {
                    if step > 0 {
                        let at = [
                            size * (0.5 + (step * (i % 2)) as f64),
                            ((y / size).floor() + 0.5) * size,
                            size * 0.5,
                        ];
                        app.world_mut()
                            .tree
                            .set(mark, "node.place", Some(at.into()));
                    }
                    let start = std::time::Instant::now();
                    let mut out = Vec::new();
                    app.outlines()[0].draw(&eye, &mut out);
                    std::hint::black_box(out);
                    times.push(start.elapsed());
                }
                times.sort();
                eprintln!(
                    "{size} m step={step} median {:?} p95 {:?}",
                    times[100], times[190]
                );
            }
        }
    }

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
