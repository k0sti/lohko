//! What an app looks like: every stiff piece of its models with its place, and the camera of who
//! looks at it.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use atom_render::{
    draw::{Chunks, Pass, Renderer},
    models::{Library, Loose},
};
use glam::{DMat3, DMat4, DVec3, Mat4, Vec3};

use crate::{
    app::App,
    cells::{self, State},
    clips::{self, Playing},
    grid,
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
    /// All that is seen, `between` this step and the next: 0 to 1, or as `Guest::between` says. The small movements of models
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
            let mine = |person| self.here.as_ref().is_none_or(|h| h.contains(&person));
            if let Some(Value::Int(person)) = world.tree.get(id, "node.for")
                && !mine(*person)
            {
                continue;
            }
            let at = up * matrix(&self.drawn(&world, id, between));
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
            self.walls.add(&world, id, at, (now, seconds), &mut all);
            let down = world.tree.down(id).iter();
            next.extend(down.map(|d| (*d, at, model.clone())));
        }
        all
    }
}

/// Most sides and pieces of the blocks of a node that are drawn.
const MOST_SEEN: usize = 200_000;
/// Sides of larger blocks are put together from those of 32 voxels.
const TILE: u8 = 5;

/// A side of a block, or a piece of its model, from the node with the blocks.
struct Wall {
    made: Rc<Made>,
    piece: usize,
    pose: DMat4,
    power: f32,
}

/// What is seen of the blocks of each node, and for which stamp of them.
#[derive(Default)]
pub(crate) struct Walls(RefCell<BTreeMap<Id, Seen>>);

type Seen = (u64, Rc<Vec<Wall>>);

impl Walls {
    fn add(
        &self,
        world: &World,
        id: Id,
        at: DMat4,
        (now, seconds): (f64, f32),
        all: &mut Vec<Thing>,
    ) {
        let Some(field) = world.fields.get(&id) else {
            return;
        };
        let state = &field.state;
        let mut kept = self.0.borrow_mut();
        kept.retain(|id, _| world.fields.contains_key(id));
        let (stamp, walls) = kept.entry(id).or_default();
        if *stamp != state.stamp {
            (*stamp, *walls) = (state.stamp, Rc::new(still(world, state)));
        }
        let mut moving = Vec::new();
        for (&(level, place), one) in state.moving.iter() {
            if let Some((number, _)) = state.at(&world.blocks, place) {
                let playing = one.playing(id);
                model(
                    world,
                    number,
                    (level, place),
                    Some((playing, now)),
                    &mut moving,
                );
            }
        }
        all.extend(walls.iter().chain(&moving).filter_map(|wall| {
            let piece = &wall.made.model.pieces[wall.piece];
            let mut pose = at * wall.pose;
            if piece.moves() {
                pose *= piece.pose(seconds, wall.power)?.as_dmat4();
            }
            Some(Thing {
                of: id,
                made: wall.made.clone(),
                piece: wall.piece,
                pose,
                power: wall.power,
            })
        }));
    }
}

/// All blocks whose clips don't move now.
fn still(world: &World, state: &State) -> Vec<Wall> {
    let (blocks, grid) = (&world.blocks, &state.grid);
    let bounds = grid.bounds();
    let mut all = Vec::new();
    grid.each(bounds, 0, &mut |at, size, number| {
        let (Some(shown), Some(level)) = (blocks.shown(number), blocks.level(number)) else {
            return;
        };
        if shown.model.is_some() {
            for place in grid::cells(at, size, level, bounds) {
                if all.len() < MOST_SEEN && !state.moving.contains_key(&(level, place)) {
                    model(world, number, (level, place), None, &mut all);
                }
            }
            return;
        }
        let tile = level.min(TILE);
        let material = shown.material.as_deref().unwrap_or_default();
        let Some(made) = world.models.cube(material, tile) else {
            return;
        };
        let (wide, step) = (1i32 << size, 1i32 << tile);
        for side in 0..6 {
            let (axis, up) = (side / 2, side % 2 == 1);
            let (mut low, mut high) = (at, at.map(|v| v + wide));
            if up {
                low[axis] = high[axis] - step;
            } else {
                high[axis] = low[axis] + step;
            }
            for place in grid::cells(at, size, tile, [low, high]) {
                let mut beside = place;
                beside[axis] += if up { step } else { -step };
                let other = grid.get(beside, tile);
                let hidden = other.and_then(|n| blocks.shown(n));
                if hidden.is_some_and(|s| s.model.is_none()) || all.len() >= MOST_SEEN {
                    continue;
                }
                all.push(Wall {
                    made: made.clone(),
                    piece: side,
                    pose: DMat4::from_translation(cells::floor((tile, place)).into())
                        * DMat4::from_scale(DVec3::splat(1.0 / VOXELS)),
                    power: 1.0,
                });
            }
        }
    });
    all
}

/// The pieces of a block with a model. Without a clip that plays, it is as its state's clip ends.
fn model(
    world: &World,
    number: u16,
    place: cells::Place,
    playing: Option<(Playing, f64)>,
    all: &mut Vec<Wall>,
) {
    let Some(shown) = world.blocks.shown(number) else {
        return;
    };
    let Some(made) = shown.model.as_ref().and_then(|l| world.models.known(l)) else {
        return;
    };
    let (playing, now) = match (playing, &shown.clip) {
        (Some((playing, now)), _) => (vec![playing], now),
        (None, Some((clip, _))) => (vec![Playing::once(clip, Id(0), 0, false)], f64::MAX),
        (None, None) => (Vec::new(), 0.0),
    };
    // Each part after the one that it hangs on.
    let mut frames: Vec<Frame> = Vec::new();
    for number in 0..made.model.parts.len() {
        let own = made.rest(number);
        let offset = clips::offset(&made.clips, &playing, number, now);
        let own = own.of_inner(&offset.frame());
        frames.push(match frames.get(made.model.parts[number].up) {
            Some(up) => up.of_inner(&own),
            None => own,
        });
    }
    let at = DMat4::from_translation(cells::floor(place).into());
    for (piece, one) in made.model.pieces.iter().enumerate() {
        all.push(Wall {
            pose: at * matrix(&frames[one.part]) * out_of_voxels(),
            made: made.clone(),
            piece,
            power: shown.power,
        });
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

impl Look {
    /// From what is seen towards the eye.
    fn from(&self) -> DVec3 {
        let (s, c) = f64::from(self.yaw).sin_cos();
        let (u, d) = f64::from(self.pitch).sin_cos();
        DVec3::new(s * d, u, c * d)
    }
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

    /// Where the camera is, once something has been drawn.
    pub fn eye(&self, look: Look) -> Option<Frame> {
        let (middle, reach) = self.around?;
        let to = look.from();
        let right = DVec3::new(f64::from(look.yaw).cos(), 0.0, -f64::from(look.yaw).sin());
        let up = to.cross(right);
        Some(Frame {
            at: (middle + to * reach * f64::from(look.far)).to_array(),
            turn: std::array::from_fn(|i| [right[i], up[i], to[i]]),
            scale: 1.0,
        })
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
        self.renderer.set_sky(app.sky(between));
        let away = reach * f64::from(look.far);
        let to = look.from();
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
    // Pieces that are there many times are measured once.
    let mut boxes = HashMap::new();
    for thing in things {
        let key = (thing.made.number, thing.piece);
        let (low, high) = *boxes.entry(key).or_insert_with(|| {
            let corners = thing.made.model.pieces[thing.piece].vertices.iter();
            let corners = corners.map(|v| Vec3::from(v.position));
            let none = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            corners.fold(none, |(lo, hi), at| (lo.min(at), hi.max(at)))
        });
        for i in (0..8).filter(|_| low.x <= high.x) {
            let pick = |a: usize| if i >> a & 1 == 1 { high[a] } else { low[a] };
            let at = DVec3::from([pick(0), pick(1), pick(2)].map(f64::from));
            let at = thing.pose.transform_point3(at);
            (lo, hi) = (lo.min(at), hi.max(at));
        }
    }
    if lo.x > hi.x {
        return (DVec3::ZERO, 1.0);
    }
    ((lo + hi) / 2.0, ((hi - lo).length() / 2.0).max(0.05))
}
