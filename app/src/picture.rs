//! What an app looks like: every stiff piece of its models with its place, and the camera of who
//! looks at it.

use std::{collections::HashMap, rc::Rc};

use atom_render::{
    draw::{Chunks, Pass, Renderer},
    models::{Library, Loose},
};
use glam::{DMat3, DMat4, DVec3, Mat4, Vec3};

use crate::{
    app::App,
    host::World,
    models::{Made, VOXELS},
    place::Frame,
    tree::Id,
    value::Value,
};

/// A piece of a model, somewhere.
pub struct Thing {
    /// The node that shows it.
    pub of: Id,
    pub made: Rc<Made>,
    /// Its number among the pieces of the model.
    pub piece: usize,
    /// From the voxels of the piece to metres in the world.
    pub pose: DMat4,
    pub power: f32,
}

fn matrix(frame: &Frame) -> DMat4 {
    let turn = DMat3::from_cols_array_2d(&frame.turn).transpose();
    DMat4::from_translation(frame.at.into()) * DMat4::from_mat3(turn * frame.scale)
}

/// Models are made in voxels, and with their front towards +Z.
fn out_of_voxels() -> DMat4 {
    DMat4::from_scale(DVec3::new(-1.0, 1.0, -1.0) / VOXELS)
}

impl App {
    /// All that is seen, `between` this step and the next: 0 to 1. The small movements of models
    /// follow `seconds`, which nothing in the app knows.
    pub fn things(&self, between: f64, seconds: f32) -> Vec<Thing> {
        let world = self.world();
        let mut all = Vec::new();
        let Some(root) = world.tree.root() else {
            return all;
        };
        let now = world.now as f64 + between;
        let mut next = vec![(root, DMat4::IDENTITY, None)];
        while let Some((id, up, model)) = next.pop() {
            if world.tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
                continue;
            }
            let at = up * matrix(&world.own(id, now));
            let (model, part) = seen(&world, id, model);
            if let Some((made, power)) = &model {
                let pieces = made.model.pieces.iter().enumerate();
                for (number, piece) in pieces.filter(|(_, p)| Some(p.part) == part) {
                    let Some(own) = piece.pose(seconds, *power) else {
                        continue;
                    };
                    all.push(Thing {
                        of: id,
                        made: made.clone(),
                        piece: number,
                        pose: at * out_of_voxels() * own.as_dmat4(),
                        power: *power,
                    });
                }
            }
            let down = world.tree.down(id).iter();
            next.extend(down.map(|d| (*d, at, model.clone())));
        }
        all
    }
}

type Model = Option<(Rc<Made>, f32)>;

/// The model that a node shows, and which part of it.
fn seen(world: &World, id: Id, above: Model) -> (Model, Option<usize>) {
    if let Some(name) = world.tree.get(id, "model.part").and_then(Value::text) {
        let part = above.as_ref().and_then(|(made, _)| made.part(name));
        return (above, part);
    }
    let power = world.tree.get(id, "model.power").and_then(Value::number);
    let made = world.made(id);
    (made.map(|m| (m, power.unwrap_or(1.0) as f32)), Some(0))
}

/// Draws an app, seen by a camera that goes around all that is in it.
pub struct Picture {
    renderer: Renderer,
    /// Where the pieces are in `library`, by the numbers of the model and the piece.
    places: HashMap<(usize, usize), usize>,
    library: Library,
    /// The middle of what was there first, and how far it reaches.
    around: Option<(DVec3, f64)>,
}

/// Where someone looks from.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Radians: around, and up.
    pub yaw: f32,
    pub pitch: f32,
    /// In sizes of what there is.
    pub far: f32,
}

impl Picture {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            places: HashMap::new(),
            library: Library::default(),
            around: None,
        }
    }

    /// For another app.
    pub fn clear(&mut self) {
        self.places.clear();
        self.library = Library::default();
        self.around = None;
    }

    /// Whether anything moves by itself, so that the next picture is another one.
    pub fn draw(
        &mut self,
        app: &App,
        size: (i32, i32),
        look: Look,
        between: f64,
        seconds: f32,
    ) -> bool {
        let things = app.things(between, seconds);
        let known = self.places.len();
        for thing in &things {
            let piece = &thing.made.model.pieces[thing.piece];
            let key = (thing.made.number, thing.piece);
            self.places.entry(key).or_insert_with(|| {
                let library = &mut self.library;
                let (first, count) = (library.vertices.len(), piece.vertices.len());
                library.vertices.extend_from_slice(&piece.vertices);
                let first_index = library.indices.len() as u32;
                library.indices.extend(first as u32..(first + count) as u32);
                library.ranges.push((first_index, count as u32));
                library.ranges.len() - 1
            });
        }
        if self.places.len() != known {
            self.renderer.set_things(self.library.clone());
        }
        let (middle, reach) = *self.around.get_or_insert_with(|| around(&things));
        if things.is_empty() {
            self.around = None;
        }
        let loose = things.iter().map(|thing| {
            let from = DMat4::from_translation(-middle) * thing.pose;
            let (size, turn, at) = from.as_mat4().to_scale_rotation_translation();
            Loose {
                model: self.places[&(thing.made.number, thing.piece)],
                middle: at.to_array(),
                turn: turn.to_array(),
                size: size.to_array(),
                dark: 1.0 - thing.power,
            }
        });
        self.renderer.set_loose(&loose.collect::<Vec<_>>(), middle);
        let away = reach * f64::from(look.far);
        let (s, c) = f64::from(look.yaw).sin_cos();
        let (u, d) = f64::from(look.pitch).sin_cos();
        let to = DVec3::new(s * d, u, c * d);
        let near = (away * 0.02).clamp(1e-3, 1.0) as f32;
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let view = Mat4::perspective_rh_gl(0.6, aspect, near, (away + reach * 50.0) as f32)
            * Mat4::look_to_rh(Vec3::ZERO, -to.as_vec3(), Vec3::Y);
        let pass = Pass {
            view_projection: view,
            chunks: Some(Chunks {
                keys: &[],
                size: 1.0,
                borders: &[],
                eye: middle + to * away,
                haze: false,
                tint_lod: false,
                edges: false,
                smooth: 1.0,
                plants: false,
                walls: false,
                holes: &[],
            }),
        };
        self.renderer.draw(&pass, size, 1.0);
        let moves = |t: &Thing| t.power > 0.0 && t.made.model.pieces[t.piece].moves();
        things.iter().any(moves)
    }
}

/// The middle of all things, and how far they reach from there.
fn around(things: &[Thing]) -> (DVec3, f64) {
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for thing in things {
        for v in &thing.made.model.pieces[thing.piece].vertices {
            let at = Vec3::from(v.position).as_dvec3();
            let at = thing.pose.transform_point3(at);
            (lo, hi) = (lo.min(at), hi.max(at));
        }
    }
    if lo.x > hi.x {
        return (DVec3::ZERO, 1.0);
    }
    ((lo + hi) / 2.0, ((hi - lo).length() / 2.0).max(0.05))
}
