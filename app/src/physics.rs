//! Bodies that fall, push each other and hang on joints, by Rapier in steps of 1/60 s. The tree is
//! what counts: this is made from the properties of nodes, and after each step their places and
//! speeds are written back.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use rapier3d::{
    math::{Pose, Vector},
    parry::query::{DefaultQueryDispatcher, QueryDispatcher},
    prelude::*,
};

use crate::{
    app::from_engine,
    bends::{Bends, corners, meet, meet_pillar},
    cars::{self, Car},
    cells::Place,
    clips::Offset,
    components,
    grid::{self, Corner},
    host::{Message, World},
    models::{Made, VOXELS},
    place::Frame,
    seams::{Seams, Sweeps},
    solids::{self, CHUNK, Heft, Lump, Solid, frame, pose, vector},
    tree::{Change, Id, Tree},
    value::Value,
};

mod areas;
mod effects;
mod ground;
mod joints;
mod later;

use areas::Area;
pub(crate) use ground::over_land;
use ground::{Ground, LAYERS, of_chunk, part};
use joints::Joint;
use later::Later;

const STEP: f32 = 1.0 / 60.0;
/// Metres per second squared, where no area says otherwise.
const GRAVITY: f64 = 9.81;
/// More bodies than this can't move.
const MOST: usize = 10_000;
/// In metres from the middle of the world. Beyond it, places are too coarse.
const FAR: f64 = 30_000.0;
/// Metres a second. Rapier lets nothing go faster.
const FASTEST: f64 = 400.0;
/// A driven body that comes farther than this in one step was put there, and pushes nothing.
const JUMP: f64 = 2.0;
/// A change of speed that is told, in metres a second. Resting on something gives 0.16 a step.
const HIT: f32 = 0.5;
/// How quickly a motor nears its goal: this share of the way in a second, at first.
const NEARS: f64 = 30.0;
/// How many times more forces are worked out for bodies with joints.
const PASSES: usize = 7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Fixed,
    Moving,
    Driven,
}

struct Body {
    kind: Kind,
    handle: RigidBodyHandle,
    /// What is solid of it, and which node that is of.
    solids: Vec<Piece>,
    /// In cubic metres.
    volume: f32,
    /// How many nodes are above it.
    depth: usize,
    /// It wants to know what it hits.
    script: bool,
    /// It moved in the last step.
    moved: bool,
    /// It is too far away, and stays there.
    lost: bool,
}

/// So many solids that a ray is far from are as much work as one step of a script.
const PASSED_A_STEP: usize = 8;

/// A solid as rays see it until the next physics step.
struct RayPiece {
    node: Id,
    collider: ColliderHandle,
    at: Pose,
    middle: Vector,
    reach: f32,
}

struct Piece {
    node: Id,
    collider: ColliderHandle,
    /// A ball around it, as the collider has its places: its middle, and how far it reaches.
    ball: (Vector, f32),
    lumps: Vec<Lump>,
    /// Where it is from the body, and what it weighs from there.
    at: Frame,
    heft: Heft,
}

/// What a script does to a body in this step.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Push {
    Force,
    Kick,
    Twist,
}

/// To which body, how, how much, and where.
pub(crate) type Pushed = (Id, Push, [f64; 3], Option<[f64; 3]>);

#[derive(Default)]
pub(crate) struct Physics {
    /// None while nothing can move.
    sim: Option<Sim>,
    /// Nodes that make physics worth it: those with a body that moves or is driven.
    movers: BTreeSet<Id>,
    /// The tree was looked at once.
    known: bool,
    /// The app goes on from a save, where all that touches was told already.
    opened: bool,
    /// A script looks for what is in the way, so all that is solid is needed, though nothing moves.
    asked: bool,
    /// All that is solid was made for a message that may still fail: what `opened` and the weights
    /// were before.
    before: Option<(bool, BTreeMap<Id, f64>)>,
    /// While a step is run ahead of the host: whose steps these are. What else stands still sleeps
    /// until something touches it, or a world full of loose things is too much for a guest.
    pub ahead: Option<BTreeSet<Id>>,
}

/// What a ray meets first.
pub(crate) struct Hit {
    pub node: Id,
    pub far: f64,
    /// Which way the surface looks.
    pub face: [f64; 3],
    /// Does the ray begin in it?
    pub inside: bool,
    pub block: Option<String>,
    /// The middle of that block.
    pub middle: Option<[f64; 3]>,
    /// How wide it is.
    pub wide: Option<f64>,
}

/// Where it begins, which way it goes, and how far.
type Ray3 = ([f64; 3], [f64; 3], f64);

struct Sim {
    world: PhysicsWorld,
    /// Where joints with the world hang.
    ground: RigidBodyHandle,
    bodies: BTreeMap<Id, Body>,
    ray_pieces: Vec<RayPiece>,
    /// Nodes with bodies or parts below them, so moving a model skips its decorations.
    branches: Option<BTreeSet<Id>>,
    grounds: BTreeMap<Id, Ground>,
    joints: BTreeMap<Id, Joint>,
    cars: BTreeMap<Id, Car>,
    /// What is new to stand on, that casts don't find yet.
    fresh: Vec<ColliderHandle>,
    areas: Vec<Area>,
    /// Which body the shape of a node belongs to.
    held: BTreeMap<Id, Id>,
    layers: Vec<String>,
    /// Those that touch, and whether that was told.
    touching: BTreeMap<(Id, Id), bool>,
    effects: effects::Effects,
    /// Which bodies are in which areas.
    inside: BTreeSet<(Id, Id)>,
    /// Those whose clips moved something in the last step.
    played: BTreeSet<Id>,
    /// Something of these has moved, and its weight with it.
    shifted: BTreeSet<Id>,
    /// Those that others move, and that stand still. See `Physics::ahead`.
    rests: BTreeSet<Id>,
    /// Boxes in which something has changed, by its node, with one around them all.
    stirred: BTreeMap<Id, (Aabb, Vec<Aabb>)>,
    /// Bodies that a guest makes when someone comes near.
    later: BTreeMap<Id, Later>,
    /// Until then none is made before it is needed, in milliseconds.
    pause: f64,
    /// When land is made next before it is needed, in milliseconds.
    looks: f64,
    quiet: bool,
    /// It has made no step yet.
    new: bool,
}

/// What has to be made anew.
#[derive(Default)]
struct Stale {
    bodies: BTreeSet<Id>,
    joints: BTreeSet<Id>,
    areas: bool,
    /// Only numbers of the body have changed.
    tuned: BTreeSet<Id>,
    speeds: BTreeSet<Id>,
    /// Cars that go on from what the tree says, as after a step that was taken back.
    cars: BTreeSet<Id>,
    /// Put somewhere else by a script.
    put: BTreeSet<Id>,
    blocks: Vec<(Id, [Corner; 2])>,
    /// Nodes that have another land now.
    lands: BTreeSet<Id>,
}

fn text<'a>(tree: &'a Tree, id: Id, name: &str) -> Option<&'a str> {
    tree.get(id, name)?.text()
}

fn number(tree: &Tree, id: Id, name: &str) -> Option<f64> {
    tree.get(id, name)?.number()
}

fn three(tree: &Tree, id: Id, name: &str) -> Option<[f64; 3]> {
    tree.get(id, name)?.three()
}

fn moves(tree: &Tree, id: Id) -> bool {
    matches!(text(tree, id, "body.kind"), Some("moving" | "driven"))
}

fn is_area(tree: &Tree, id: Id) -> bool {
    let of_area = tree
        .properties(id)
        .any(|(name, _)| name.starts_with("area."));
    of_area && tree.get(id, "area.on") != Some(&Value::Flag(false))
}

/// The shape that a node gives to its body, if it has one of its own.
fn form(tree: &Tree, id: Id) -> Option<&str> {
    if is_area(tree, id) {
        return None;
    }
    if let Some(form) = text(tree, id, "shape.form") {
        return Some(form).filter(|f| *f != "none");
    }
    // The wheels of its model are no part of it.
    if text(tree, id, "car.name").is_some() {
        return Some("car");
    }
    let solid = tree.get(id, "cells.solid") != Some(&Value::Flag(false));
    if solid && tree.get(id, "cells.size").is_some() {
        return Some("cells");
    }
    let body = tree.get(id, "body.kind").is_some();
    let model = ["model.name", "model.part"].iter();
    let model = model.into_iter().any(|name| tree.get(id, name).is_some());
    (body && model).then_some("model")
}

/// Is it a part whose shape comes with that of the model above it?
fn goes_along(tree: &Tree, id: Id) -> bool {
    let free = |id| tree.get(id, "body.kind").is_none() && text(tree, id, "shape.form").is_none();
    let mut at = id;
    while tree.get(at, "model.part").is_some() && free(at) {
        let Some(up) = tree.up(at) else {
            return false;
        };
        if form(tree, up) == Some("model") {
            return true;
        }
        at = up;
    }
    false
}

/// The node whose model this one shows, or a part of it.
fn owner(tree: &Tree, id: Id) -> Option<Id> {
    let mut owner = Some(id);
    while let Some(part) = owner
        && tree.get(part, "model.part").is_some()
    {
        owner = tree.up(part);
    }
    owner
}

/// Which part of the model it shows.
fn part_of(tree: &Tree, id: Id, made: &Made) -> Option<usize> {
    text(tree, id, "model.part").map_or(Some(0), |name| made.part(name))
}

/// The nearest node at or above one that has a body. Without one, a node with a shape is a body
/// that stands still.
fn holder(tree: &Tree, id: Id) -> Option<Id> {
    let mut at = Some(id);
    while let Some(id) = at {
        if tree.get(id, "body.kind").is_some() {
            return Some(id);
        }
        at = tree.up(id);
    }
    let mut at = id;
    while goes_along(tree, at) {
        at = tree.up(at)?;
    }
    form(tree, at).map(|_| at)
}

impl World {
    /// The body that a push on a node goes to. An error if there is none that can move.
    pub fn pushed(&self, id: Id) -> Result<Id, String> {
        let body = holder(&self.tree, id);
        match body.filter(|b| text(&self.tree, *b, "body.kind") == Some("moving")) {
            Some(body) => Ok(body),
            None => Err(format!("{} has no body that moves", self.called(id))),
        }
    }
}

impl Physics {
    /// Does anything still move? `tree` counts before the first step.
    pub fn awake(&self, tree: &Tree) -> bool {
        match &self.sim {
            // Before its first step it doesn't know yet what is at rest.
            Some(sim) if sim.new => sim.bodies.values().any(|b| b.kind == Kind::Moving),
            Some(sim) => sim.world.active_bodies().any(|(_, b)| b.is_dynamic()),
            None => !self.known && tree.ids().any(|id| moves(tree, id)),
        }
    }

    /// How many bodies move by themselves now.
    pub fn moving(&self) -> usize {
        let sim = self.sim.iter();
        sim.flat_map(|sim| sim.world.active_bodies())
            .filter(|(_, b)| b.is_dynamic() && !b.is_sleeping())
            .count()
    }

    pub fn bodies(&self) -> usize {
        self.sim.as_ref().map_or(0, |sim| sim.bodies.len())
    }

    /// What is solid within some metres of a place, apart from blocks and ground: each part's node and the two corners
    /// of the box around it.
    pub fn solids_near(&self, at: [f64; 3], far: f64) -> Vec<(Id, [[f64; 3]; 2])> {
        let Some(sim) = &self.sim else {
            return Vec::new();
        };
        let mut near = Vec::new();
        for body in sim.bodies.values().filter(|b| !b.lost) {
            let place = sim.world.bodies[body.handle].position();
            for piece in &body.solids {
                let collider = &sim.world.colliders[piece.collider];
                let within = collider.position_wrt_parent().copied();
                let own = *place * within.unwrap_or(Pose::IDENTITY);
                let bounds = collider.shape().compute_aabb(&own);
                let [low, high] =
                    [bounds.mins, bounds.maxs].map(|p| [p.x, p.y, p.z].map(f64::from));
                let out = |i: usize| (low[i] - at[i]).max(at[i] - high[i]).max(0.0);
                if out(0).hypot(out(1)).hypot(out(2)) <= far {
                    near.push((piece.node, [low, high]));
                }
            }
        }
        near
    }

    /// The app goes on from a save.
    pub fn open(&mut self, world: &mut World) {
        self.opened = true;
        if world.tree.ids().any(|id| moves(&world.tree, id)) {
            self.ready(world);
        }
    }

    /// All that is solid is there, as the tree has it now.
    fn ready(&mut self, world: &mut World) -> &mut Sim {
        let new = self.sim.is_none();
        let opened = std::mem::take(&mut self.opened);
        let sim = self.sim.get_or_insert_with(|| Sim::new(opened));
        if new {
            let mut stale = Stale::default();
            sim.look_at_all(world, &mut stale);
            sim.refresh(world, stale, &BTreeSet::new());
        }
        sim
    }

    /// What is in the way, but for a node and all below it. Also how much work it was.
    pub fn ray(
        &mut self,
        world: &mut World,
        ray: Ray3,
        without: Option<Id>,
    ) -> (Option<Hit>, usize) {
        self.asked = true;
        if self.sim.is_none() {
            self.before = Some((self.opened, world.masses.clone()));
        }
        let sim = self.ready(world);
        sim.come_along(world, ray);
        sim.ray(world, ray, without)
    }

    /// A message was handled, and what it has changed stays or not.
    pub fn heard(&mut self, world: &mut World, stays: bool) {
        let Some((opened, masses)) = self.before.take().filter(|_| !stays) else {
            return;
        };
        self.sim = None;
        self.opened = opened;
        world.masses = masses;
    }

    /// One step, after all that scripts and rules have changed in it. Gives what is told.
    pub fn step(&mut self, world: &mut World, players: &BTreeSet<Id>) -> Vec<Message> {
        self.before = None;
        let pushes = std::mem::take(&mut world.pushes);
        if self.known {
            for change in world.tree.since(0) {
                if let Change::Set { id, name, .. } = change
                    && name == "body.kind"
                {
                    if moves(&world.tree, *id) {
                        self.movers.insert(*id);
                    } else {
                        self.movers.remove(id);
                    }
                }
            }
        } else {
            let ids = world.tree.ids();
            self.movers = ids.filter(|id| moves(&world.tree, *id)).collect();
            self.known = true;
        }
        if self.movers.is_empty() && !self.asked {
            if self.sim.take().is_some() {
                world.masses.clear();
            }
            return Vec::new();
        }
        let mut stale = Stale::default();
        let sim = match &mut self.sim {
            Some(sim) => {
                sim.look(world, &mut stale);
                sim
            }
            none => {
                let sim = none.insert(Sim::new(std::mem::take(&mut self.opened)));
                sim.look_at_all(world, &mut stale);
                sim
            }
        };
        sim.ray_pieces.clear();
        sim.refresh(world, stale, players);
        sim.come_near(world, self.ahead.as_ref());
        sim.rest(world, self.ahead.as_ref());
        sim.motors(world);
        sim.push(world, pushes);
        let mut told = Vec::new();
        // A guest replays predicted steps many times. Only the host sends the sounds.
        sim.effects.begin(world, !sim.quiet && self.ahead.is_none());
        sim.areas(world, &mut told);
        sim.near(world);
        sim.land_ahead(world, self.ahead.as_ref());
        sim.drive(world);
        sim.world.step_with_events(&Seams, &());
        sim.write(world);
        sim.driven(world);
        sim.read_joints(world, &mut told);
        // What a guest runs ahead tells nobody of hits: that comes from the host.
        if self.ahead.is_none() {
            sim.hits(world, &mut told);
        }
        sim.effects.finish(world);
        sim.quiet = false;
        sim.new = false;
        told
    }
}

impl Sim {
    fn new(quiet: bool) -> Self {
        let mut world = PhysicsWorld::new();
        let sweeps = Sweeps.chain(DefaultQueryDispatcher);
        world.narrow_phase = NarrowPhase::with_query_dispatcher(sweeps);
        let how = &mut world.integration_parameters;
        how.dt = STEP;
        // With more passes for bodies with joints, motors hold what is heavy.
        how.warmstart_joints = true;
        let ground = world.insert_body(RigidBodyBuilder::fixed());
        Self {
            world,
            ground,
            bodies: BTreeMap::new(),
            ray_pieces: Vec::new(),
            branches: None,
            grounds: BTreeMap::new(),
            joints: BTreeMap::new(),
            cars: BTreeMap::new(),
            fresh: Vec::new(),
            areas: Vec::new(),
            held: BTreeMap::new(),
            layers: vec![String::new()],
            touching: BTreeMap::new(),
            effects: effects::Effects::default(),
            inside: BTreeSet::new(),
            played: BTreeSet::new(),
            shifted: BTreeSet::new(),
            rests: BTreeSet::new(),
            stirred: BTreeMap::new(),
            later: BTreeMap::new(),
            pause: 0.0,
            looks: 0.0,
            quiet,
            new: true,
        }
    }

    // Bodies stand still during the scripts. Put their bounding balls in world space just
    // once, in the same order as the bodies and their pieces, including ties.
    fn prepare_rays(&mut self) {
        for body in self.bodies.values().filter(|b| !b.lost) {
            let place = self.world.bodies[body.handle].position();
            for piece in &body.solids {
                let collider = &self.world.colliders[piece.collider];
                let within = collider.position_wrt_parent().copied();
                let at = *place * within.unwrap_or(Pose::IDENTITY);
                let (middle, reach) = piece.ball;
                self.ray_pieces.push(RayPiece {
                    node: piece.node,
                    collider: piece.collider,
                    at,
                    middle: at * middle,
                    reach,
                });
            }
        }
    }

    fn ray(&mut self, world: &World, ray: Ray3, without: Option<Id>) -> (Option<Hit>, usize) {
        let (from, along, far) = ray;
        let mut best: Option<Hit> = None;
        let mut cost = 0;
        let left_out = |id: Id| without.is_some_and(|w| world.tree.below(id, w));
        let mut meet = |hit: Hit| {
            // Of two that are as far, always the same one.
            let nearer = best
                .as_ref()
                .is_none_or(|b| hit.far < b.far || (hit.far == b.far && hit.node < b.node));
            if nearer && hit.far <= far {
                best = Some(hit);
            }
        };
        let own = Ray::new(vector(from), vector(along));
        if self.ray_pieces.is_empty() {
            self.prepare_rays();
        }
        let passed = self.ray_pieces.len();
        for piece in &self.ray_pieces {
            let node = piece.node;
            // Nearly all are far from the ray, and the box of one with many corners takes long.
            let to = piece.middle - own.origin;
            let off = to - own.dir * to.dot(own.dir).clamp(0.0, far as f32);
            let reach = piece.reach + 0.01 + to.length() * 1e-5;
            if off.length_squared() > reach * reach || left_out(node) {
                continue;
            }
            cost += 1;
            let shape = self.world.colliders[piece.collider].shape();
            if !shape
                .compute_aabb(&piece.at)
                .intersects_local_ray(&own, far as f32)
            {
                continue;
            }
            cost += 4;
            if let Some(hit) = shape.cast_ray_and_get_normal(&piece.at, &own, far as f32, true) {
                let face = [hit.normal.x, hit.normal.y, hit.normal.z];
                meet(Hit {
                    node,
                    far: f64::from(hit.time_of_impact),
                    face: face.map(f64::from),
                    inside: hit.time_of_impact <= 0.0,
                    block: None,
                    middle: None,
                    wide: None,
                });
            }
        }
        for id in self.grounds.keys().filter(|id| !left_out(**id)) {
            let (hit, steps) = through(world, *id, ray);
            cost += steps;
            hit.into_iter().for_each(&mut meet);
            let (hit, steps) = over_land(world, *id, ray);
            cost += steps;
            hit.into_iter().for_each(&mut meet);
        }
        (best, cost + passed / PASSED_A_STEP)
    }

    fn look_at_all(&self, world: &World, stale: &mut Stale) {
        let tree = &world.tree;
        for id in tree.ids() {
            stale.bodies.extend(holder(tree, id));
            if tree.get(id, "joint.form").is_some() {
                stale.joints.insert(id);
            }
        }
        stale.areas = true;
    }

    /// What has changed since the last step.
    fn look(&self, world: &World, stale: &mut Stale) {
        let tree = &world.tree;
        for change in tree.since(0) {
            let (id, name) = match change {
                Change::Set { id, name, new, .. } => {
                    if (name == "body.friction" || name == "body.bounce") && new.is_none() {
                        // Its materials have their own again.
                        stale
                            .bodies
                            .extend(self.bodies.get_key_value(id).map(|b| *b.0));
                    }
                    (*id, name.as_str())
                }
                Change::Moved { id, .. } => (*id, "node.scale"),
                Change::Blocks { id, low, high } => {
                    stale.blocks.push((*id, [*low, *high]));
                    continue;
                }
                Change::Made { .. } | Change::Gone { .. } => continue,
            };
            let Some((component, property)) = name.split_once('.') else {
                continue;
            };
            match (component, property) {
                ("body", "speed" | "spin") => _ = stale.speeds.insert(id),
                ("car", "state") => _ = stale.cars.insert(id),
                ("body", "kind" | "mass")
                | ("car", "name")
                | ("shape", _)
                | ("node", "scale")
                | ("model", "name" | "material" | "accent" | "part")
                | ("cells" | "terrain", _) => {
                    // Its shapes, and all below it, may belong to other bodies now.
                    let mut next = vec![id];
                    while let Some(id) = next.pop() {
                        stale.bodies.extend(self.held.get(&id));
                        stale.bodies.extend(holder(tree, id));
                        if self.bodies.contains_key(&id) || self.later.contains_key(&id) {
                            stale.bodies.insert(id);
                        }
                        next.extend(tree.down(id));
                    }
                    stale.areas |= component == "shape" || property == "scale";
                    if component == "terrain" {
                        stale.lands.insert(id);
                        // What sleeps may lie on nothing now.
                        stale.areas = true;
                    }
                }
                ("body", _) => _ = stale.tuned.insert(id),
                ("node", "place" | "turn") => _ = stale.put.insert(id),
                ("joint", "speed" | "goal" | "force" | "breaks" | "at" | "rest") => {}
                ("joint", _) => _ = stale.joints.insert(id),
                ("area", _) => {
                    stale.areas = true;
                    // It was solid, or is so now.
                    stale.bodies.extend(self.held.get(&id));
                    stale.bodies.extend(holder(tree, id));
                }
                _ => {}
            }
        }
    }

    fn refresh(&mut self, world: &mut World, stale: Stale, players: &BTreeSet<Id>) {
        let mut joints = stale.joints;
        if !stale.bodies.is_empty() {
            let made = |id: &Id| stale.bodies.contains(id);
            let hang = self.joints.iter();
            let hang = hang.filter(|(id, j)| made(id) || j.with.as_ref().is_some_and(made));
            joints.extend(hang.map(|(id, _)| *id));
            // One that waits for a body to hang on may have it now.
            let waits = self.joints.iter().filter(|(_, j)| j.handle.is_none());
            joints.extend(waits.map(|(id, _)| *id));
        }
        for id in &stale.bodies {
            // What it held may lie on nothing now, or have another thing in it.
            self.wake_by(*id);
            self.make_or_wait(world, *id);
            self.wake_by(*id);
        }
        // A land that comes is thousands of boxes of one node.
        let of_one = |a: &(Id, _), b: &(Id, _)| a.0 == b.0;
        for boxes in stale.blocks.chunk_by(of_one) {
            self.dug(world, boxes[0].0, boxes);
        }
        let put: Vec<(Id, bool)> = stale.put.iter().map(|id| (*id, true)).collect();
        let played = players.union(&self.played).map(|id| (*id, false));
        let put: Vec<_> = put.into_iter().chain(played).collect();
        self.played = players.clone();
        for (id, by_script) in put {
            self.put(world, id, by_script);
        }
        for id in std::mem::take(&mut self.shifted) {
            self.weigh(world, id);
            // Rapier keeps contacts of what rests, from the old centre of its weight. A shape that
            // is set makes them anew.
            for piece in self.bodies.get(&id).iter().flat_map(|b| &b.solids) {
                let collider = &mut self.world.colliders[piece.collider];
                collider.set_shape(collider.shared_shape().clone());
            }
        }
        for id in &stale.tuned {
            self.tune(world, *id);
        }
        for id in &stale.speeds {
            if !stale.bodies.contains(id) {
                self.hurry(world, *id);
            }
        }
        for id in &stale.cars {
            let body = self.bodies.get(id).filter(|_| !stale.bodies.contains(id));
            if let (Some(body), true) = (body, self.cars.contains_key(id)) {
                let car = Car::new(world, *id, &mut self.world, body.handle);
                self.cars.extend(car.map(|car| (*id, car)));
            }
        }
        for id in joints {
            self.join(world, id);
        }
        if stale.areas {
            let tree = &world.tree;
            let ids = tree.ids().filter(|id| is_area(tree, *id));
            let area = |id| Area {
                id,
                form: text(tree, id, "shape.form").map(|form| {
                    let size = tree.get(id, "shape.size").and_then(components::sizes);
                    (form.to_owned(), size.unwrap_or_default())
                }),
                frame: world.frame(id),
                gravity: three(tree, id, "area.gravity").map(DVec3::from),
                wind: three(tree, id, "area.wind").map(DVec3::from),
                liquid: number(tree, id, "area.liquid"),
            };
            let areas: Vec<Area> = ids.map(area).collect();
            // Every new thing with a shape comes here, and most are no areas. To wake all for each
            // would keep whole worlds awake.
            if areas != self.areas || !stale.lands.is_empty() {
                self.areas = areas;
                let there = |id: &Id| self.areas.iter().any(|a| a.id == *id);
                self.inside.retain(|(area, _)| there(area));
                self.world.wake_up_all(true);
            }
        }
        for id in &stale.lands {
            self.lift(world, *id, None);
        }
        for boxes in stale.blocks.chunk_by(of_one) {
            if world.land_level(boxes[0].0).is_some() {
                for (id, bounds) in boxes {
                    self.lift(world, *id, Some(*bounds));
                }
            }
        }
        // Those that are driven come to where they are now.
        for (id, body) in &self.bodies {
            if body.kind != Kind::Driven {
                continue;
            }
            let to = pose(&world.frame(*id));
            let own = &mut self.world.bodies[body.handle];
            if !near_enough(&to) {
                continue;
            }
            let far = (to.translation - own.position().translation).length();
            if f64::from(far) > JUMP {
                own.set_position(to, true);
            } else if *own.next_position() != to {
                own.set_next_kinematic_position(to);
            }
        }
        self.wake_stirred();
    }

    /// Makes a body anew, or takes it away if there is none any more.
    fn make(&mut self, world: &mut World, id: Id) {
        // A guest can bring a body into play between two rays.
        self.ray_pieces.clear();
        // This is also where we rebuild bodies when a subtree changes parent.
        self.branches = None;
        let old = self.bodies.remove(&id);
        self.cars.remove(&id);
        if let Some(old) = &old {
            self.world.remove_body(old.handle);
            self.held.retain(|_, body| *body != id);
            self.clear_ground(id);
            self.grounds.retain(|_, g| g.body != id);
            world.masses.remove(&id);
        }
        let tree = &world.tree;
        if !tree.has(id) || holder(tree, id) != Some(id) {
            self.inside.retain(|(_, body)| *body != id);
            self.touching.retain(|(a, b), _| *a != id && *b != id);
            return;
        }
        let kind = match text(tree, id, "body.kind") {
            Some("moving") => Kind::Moving,
            Some("driven") => Kind::Driven,
            _ => Kind::Fixed,
        };
        if kind != Kind::Fixed && old.is_none() && self.bodies.len() >= MOST {
            let line = format!("there are {MOST} bodies: {} can't move", world.called(id));
            world.log(line);
            return;
        }
        let place = world.frame(id);
        let at = pose(&place);
        let lost = !near_enough(&at);
        let own = match kind {
            Kind::Fixed => RigidBodyBuilder::fixed(),
            Kind::Moving => RigidBodyBuilder::dynamic().ccd_enabled(true),
            Kind::Driven => RigidBodyBuilder::kinematic_position_based(),
        };
        let own = own
            .pose(if lost { Pose::IDENTITY } else { at })
            .enabled(!lost);
        let handle = self.world.insert_body(own);
        let mut found = Vec::new();
        let mut faults = Vec::new();
        self.gather(world, id, (kind, &place), &mut found, &mut faults);
        for fault in faults {
            world.log(fault);
        }
        let tree = &world.tree;
        let heft = found
            .iter()
            .fold(Heft::default(), |a, (_, s)| a.and(s.heft));
        let wanted = number(tree, id, "body.mass");
        let car = cars::sheet(world, id).filter(|_| kind == Kind::Moving);
        if kind == Kind::Moving {
            let own = car.map_or(or_ball(heft, wanted).weight, |c| c.chassis.mass_kg.into());
            let mass = wanted.unwrap_or(own);
            world.masses.insert(id, mass);
        }
        let mut solids = Vec::new();
        let mut volume = 0.0;
        for (node, solid) in found {
            volume += solid.lumps.iter().map(|l| l.volume).sum::<f32>();
            let (lumps, at) = (solid.lumps.clone(), solid.at);
            let heft = solid.heft.from(&at);
            let collider = self.insert(id, handle, solid);
            let ball = self.world.colliders[collider].shape();
            let ball = ball.compute_local_bounding_sphere();
            solids.push(Piece {
                node,
                collider,
                ball: (ball.center, ball.radius),
                lumps,
                at,
                heft,
            });
        }
        let body = Body {
            kind,
            handle,
            solids,
            volume,
            depth: world.tree.depth(id),
            script: world.tree.get(id, "script.file").is_some(),
            moved: false,
            lost,
        };
        self.bodies.insert(id, body);
        self.weigh(world, id);
        self.tune(world, id);
        self.hurry(world, id);
        self.cars.remove(&id);
        if kind == Kind::Moving {
            let car = Car::new(world, id, &mut self.world, handle);
            self.cars.extend(car.map(|car| (id, car)));
        }
    }

    /// How heavy a body is, and where.
    fn weigh(&mut self, world: &World, id: Id) {
        let Some(body) = self.bodies.get(&id) else {
            return;
        };
        let wanted = number(&world.tree, id, "body.mass");
        let car = cars::sheet(world, id).filter(|_| body.kind == Kind::Moving);
        let properties = match car {
            Some(sheet) => {
                let more = wanted.map_or(1.0, |w| w as f32 / sheet.chassis.mass_kg);
                cars::heft(sheet, more)
            }
            None => {
                let all = body.solids.iter().map(|p| p.heft.at(&p.at));
                or_ball(all.fold(Heft::default(), Heft::and), wanted).properties(wanted)
            }
        };
        let own = &mut self.world.bodies[body.handle];
        own.set_additional_mass_properties(properties, true);
        // A push in this step needs it already.
        own.recompute_mass_properties_from_colliders(&self.world.colliders);
    }

    /// Lets sleep what stands still or is far away, but for these. It has no weight meanwhile: what
    /// it stands on may not hold it in the first step, and to take that back would wake it again and
    /// again.
    fn rest(&mut self, world: &World, but: Option<&BTreeSet<Id>>) {
        let before = std::mem::take(&mut self.rests);
        let Some(but) = but else {
            return;
        };
        let tree = &world.tree;
        let zero =
            |id: Id, name: &str| three(tree, id, name).is_none_or(|v| v.iter().all(|v| *v == 0.0));
        // The host says where all others are. What is far from these people needs no steps here, and
        // above all no ground under it.
        let people = later::people(world, but);
        let is_far = |id: Id, body: &Body| {
            let speed = DVec3::from(three(tree, id, "body.speed").unwrap_or_default()).length();
            let around = self.wide_box(body);
            let far = |at: DVec3| {
                let at = vector(at.to_array());
                f64::from((at - at.clamp(around.mins, around.maxs)).length())
            };
            people.iter().all(|(at, gap)| far(*at) > gap + speed)
        };
        let stands = |(id, body): &(&Id, &Body)| {
            body.kind == Kind::Moving
                && !but.iter().any(|b| tree.below(**id, *b))
                && (zero(**id, "body.speed") && zero(**id, "body.spin") || is_far(**id, body))
        };
        let all = self.bodies.iter().filter(stands).map(|(id, _)| *id);
        self.rests = all.collect();
        let mut woken = Vec::new();
        for (id, body) in &self.bodies {
            let own = &self.world.bodies[body.handle];
            if self.rests.contains(id) {
                if !own.is_sleeping() || own.gravity_scale() != 0.0 {
                    let own = &mut self.world.bodies[body.handle];
                    own.set_gravity_scale(0.0, false);
                    own.sleep();
                }
            } else if before.contains(id) {
                let weight = number(tree, *id, "body.gravity").unwrap_or(1.0) as f32;
                self.world.bodies[body.handle].set_gravity_scale(weight, true);
                woken.push(*id);
            }
        }
        // Sleep has taken its speed.
        woken.into_iter().for_each(|id| self.hurry(world, id));
    }

    /// What the tyres of cars do in this step.
    fn drive(&mut self, world: &World) {
        let fresh = std::mem::take(&mut self.fresh);
        if self.cars.is_empty() {
            return;
        }
        // Wheels feel the ground with rays, which find only what was there in the step before. It
        // is only shown to them: new bodies that touch before their first step are never known to
        // hold each other, and what lies on one that sleeps would fall through it.
        for handle in fresh {
            let Some(collider) = self.world.colliders.get(handle) else {
                continue;
            };
            let around = collider.compute_aabb();
            let how = &self.world.integration_parameters;
            self.world.broad_phase.set_aabb(how, handle, around);
        }
        for (id, car) in &mut self.cars {
            let body = &self.bodies[id];
            if !body.lost && !self.rests.contains(id) {
                car.before(world, *id, &mut self.world, body.handle);
            }
        }
    }

    /// What cars tell after it.
    fn driven(&mut self, world: &mut World) {
        for (id, car) in &mut self.cars {
            let body = &self.bodies[id];
            if !body.lost && !self.rests.contains(id) {
                car.after(world, *id, &mut self.world, body.handle);
            }
        }
    }

    fn insert(&mut self, body: Id, to: RigidBodyHandle, solid: Solid) -> ColliderHandle {
        // What it weighs is the matter of the whole body.
        let shape = &solid.shape;
        let land = shape.as_trimesh();
        let land = land.is_some_and(|t| t.flags().contains(TriMeshFlags::ORIENTED));
        let hooks = if land || shape.as_ball().is_some() {
            ActiveHooks::MODIFY_SOLVER_CONTACTS
        } else {
            ActiveHooks::empty()
        };
        let collider = ColliderBuilder::new(solid.shape)
            .active_hooks(hooks)
            .position(pose(&solid.at))
            .density(0.0)
            .friction(solid.grip)
            .restitution(solid.bounce)
            .friction_combine_rule(CoefficientCombineRule::GeometricMean)
            .restitution_combine_rule(CoefficientCombineRule::Max)
            .user_data(u128::from(body.0));
        let handle = self.world.insert_collider(collider, Some(to));
        self.fresh.push(handle);
        handle
    }

    /// All that is solid of a body.
    fn gather(
        &mut self,
        world: &World,
        body: Id,
        (kind, place): (Kind, &Frame),
        found: &mut Vec<(Id, Solid)>,
        faults: &mut Vec<String>,
    ) {
        let tree = &world.tree;
        let own = tree.get(body, "body.kind").is_some();
        let mut next = vec![body];
        while let Some(id) = next.pop() {
            for &down in tree.down(id).iter().rev() {
                let other = tree.get(down, "body.kind").is_some();
                // Without a body, a shape has only the parts of its model with it.
                if !other && (own || goes_along(tree, down)) {
                    next.push(down);
                }
            }
            let along = goes_along(tree, id);
            let Some(form) = form(tree, id).or(along.then_some("model")) else {
                continue;
            };
            self.held.insert(id, body);
            let at = world.frame(id).within(&Frame {
                scale: 1.0,
                ..*place
            });
            match form {
                "cells" if kind == Kind::Moving => {
                    let Some(field) = world.fields.get(&id) else {
                        continue;
                    };
                    let mut used = BTreeSet::new();
                    let all = field.state.grid.bounds();
                    field.state.blocks(&world.blocks, all, &mut |_, (_, at)| {
                        used.insert(at.map(|v| v >> CHUNK));
                    });
                    for chunk in used {
                        let with = (&*world.blocks, &*world.models);
                        let bounds = of_chunk(chunk);
                        let solids = solids::blocks(&field.state, with, bounds, at, false);
                        found.extend(solids.into_iter().map(|s| (id, s)));
                    }
                }
                "cells" => {
                    let chunks = BTreeMap::new();
                    let land = BTreeMap::new();
                    self.grounds.insert(
                        id,
                        Ground {
                            body,
                            chunks,
                            land,
                            added: 0,
                        },
                    );
                }
                "model" => {
                    let owner = owner(tree, id);
                    let Some(made) = owner.and_then(|id| world.made(id)) else {
                        faults.push(format!("{} has no model to be solid", world.called(id)));
                        continue;
                    };
                    let Some(part) = part_of(tree, id, &made) else {
                        continue;
                    };
                    let look = owner.and_then(|id| text(tree, id, "model.material"));
                    // A material that the node names is that of most of it.
                    let named = look.map(|_| world.models.material(look));
                    let named = named.map(|m| [m.grip, m.bounce]);
                    let touch =
                        named.or_else(|| made.touch().map(|[grip, bounce, _]| [grip, bounce]));
                    let touch = touch.unwrap_or_else(|| {
                        let any = world.models.material(None);
                        [any.grip, any.bounce]
                    });
                    let exact = kind == Kind::Fixed;
                    let solids = solids::model(&made, part, at, touch, exact);
                    found.extend(solids.into_iter().map(|s| (id, s)));
                }
                "car" => {
                    let sheet = cars::sheet(world, id);
                    found.extend(sheet.map(|s| (id, solids::car(s, at))));
                }
                form => match solids::plain(world, id, form, at) {
                    Ok(solid) => found.push((id, solid)),
                    Err(text) => faults.push(format!("{}: {text}", world.called(id))),
                },
            }
        }
    }

    /// The numbers of a body that need no new one.
    fn tune(&mut self, world: &mut World, id: Id) {
        let tree = &world.tree;
        let Some(body) = self.bodies.get(&id) else {
            return;
        };
        let handle = body.handle;
        let car = text(tree, id, "car.name").is_some();
        let get = |name: &str, first: f64| number(tree, id, name).unwrap_or(first) as f32;
        let own = &mut self.world.bodies[handle];
        own.set_linear_damping(get("body.drag", 0.0));
        // The air and the tyres of a car do that.
        let turns = if car { 0.0 } else { 0.1 };
        own.set_angular_damping(get("body.turn_drag", turns));
        own.set_gravity_scale(get("body.gravity", 1.0), true);
        own.wake_up(true);
        let mut full = false;
        let mut bit = |name: &str| {
            let known = self.layers.iter().position(|l| l == name);
            let at = known.unwrap_or_else(|| {
                full |= self.layers.len() == LAYERS;
                if self.layers.len() < LAYERS {
                    self.layers.push(name.to_owned());
                }
                self.layers.len() - 1
            });
            Group::from_bits_truncate(1 << at)
        };
        let layer = bit(text(tree, id, "body.layer").unwrap_or(""));
        let meets = match tree.get(id, "body.meets") {
            Some(Value::List(all)) => {
                let all = all.iter().filter_map(Value::text);
                all.fold(Group::NONE, |a, name| a | bit(name))
            }
            _ => Group::ALL,
        };
        let groups = InteractionGroups::new(layer, meets, InteractionTestMode::And);
        let friction = number(tree, id, "body.friction").map(|n| n as f32);
        let bounce = number(tree, id, "body.bounce").map(|n| n as f32);
        let mut all = self.world.bodies[handle].colliders().to_vec();
        for ground in self.grounds.values().filter(|g| g.body == id) {
            all.extend(ground.chunks.values().flatten());
            all.extend(ground.land.values().flatten());
        }
        for collider in all {
            let collider = &mut self.world.colliders[collider];
            collider.set_collision_groups(groups);
            if let Some(bounce) = bounce {
                collider.set_restitution(bounce);
            }
            if let Some(friction) = friction {
                collider.set_friction(friction);
            }
        }
        if full {
            world.log(format!("there can be {} layers of bodies", LAYERS - 1));
        }
    }

    /// Takes its speed from the tree.
    fn hurry(&mut self, world: &World, id: Id) {
        let Some(body) = self.bodies.get(&id).filter(|b| b.kind == Kind::Moving) else {
            return;
        };
        let get = |name: &str| three(&world.tree, id, name).unwrap_or_default();
        let most = DVec3::splat(FASTEST);
        let speed = DVec3::from(get("body.speed")).clamp(-most, most);
        let spin = DVec3::from(get("body.spin").map(f64::to_radians));
        let most = DVec3::splat(1000.0);
        let own = &mut self.world.bodies[body.handle];
        own.set_linvel(vector(speed), true);
        own.set_angvel(vector(spin.clamp(-most, most)), true);
    }

    /// A node is somewhere else, by a script or by a clip. So all below it is.
    fn put(&mut self, world: &World, id: Id, by_script: bool) {
        // Bodies waiting for a model can still have parts anywhere below this node.
        if self.later.is_empty() && self.branches.is_none() {
            let mut branches = BTreeSet::new();
            for node in self.bodies.keys().chain(self.held.keys()) {
                let mut up = world.tree.up(*node);
                while let Some(parent) = up {
                    if !branches.insert(parent) {
                        break;
                    }
                    up = world.tree.up(parent);
                }
            }
            self.branches = Some(branches);
        }
        let mut next = vec![(id, by_script)];
        let mut later = BTreeSet::new();
        while let Some((id, carried)) = next.pop() {
            if !self.later.is_empty() {
                later.extend(holder(&world.tree, id));
            }
            let mut carries = carried;
            // The ground of a body that is put elsewhere is made there anew.
            let mut moved = false;
            if let Some(body) = self.bodies.get_mut(&id) {
                let was = (body.kind == Kind::Fixed).then(|| body_box(&self.world, body.handle));
                let own = &mut self.world.bodies[body.handle];
                let to = pose(&world.frame(id));
                match body.kind {
                    // It comes there by itself, and what stands on it with it.
                    Kind::Driven => carries = false,
                    Kind::Moving if !carried => {}
                    _ => {
                        let lost = !near_enough(&to);
                        if !lost && *own.position() != to {
                            own.set_position(to, true);
                            moved = true;
                        }
                        if lost != body.lost {
                            moved = true;
                            own.set_enabled(!lost);
                            body.lost = lost;
                        }
                    }
                }
                if let Some(was) = was {
                    let handle = body.handle;
                    self.wake_near(id, was);
                    self.wake_near(id, body_box(&self.world, handle));
                }
            } else if let Some(of) = self.held.get(&id) {
                let body = self.bodies.get_mut(of).expect("it holds this");
                let place = Frame {
                    scale: 1.0,
                    ..world.frame(*of)
                };
                let at = world.frame(id).within(&place);
                if body.solids.iter().any(|p| p.node == id) {
                    // A ball, a box or a capsule is not at the place of its node.
                    let sized = match form(&world.tree, id) {
                        Some(form @ ("ball" | "box" | "capsule")) => {
                            solids::plain(world, id, form, at).ok()
                        }
                        _ => None,
                    };
                    let at = sized.map_or(at, |s| s.at);
                    let was = body_box(&self.world, body.handle);
                    for piece in body.solids.iter_mut().filter(|p| p.node == id) {
                        self.world.colliders[piece.collider].set_position_wrt_parent(pose(&at));
                        piece.at = at;
                    }
                    if body.kind == Kind::Moving {
                        self.shifted.insert(*of);
                    }
                    let around = body_box(&self.world, body.handle);
                    self.wake_near(id, was);
                    self.wake_near(id, around);
                }
                if let Some(ground) = self.grounds.get_mut(&id) {
                    let all = std::mem::take(&mut ground.chunks).into_values().flatten();
                    let land = std::mem::take(&mut ground.land).into_values().flatten();
                    let all: Vec<_> = all.chain(land).collect();
                    self.take_ground(all);
                }
            }
            if moved {
                self.clear_ground(id);
            }
            if !self.later.is_empty() || self.branches.as_ref().is_some_and(|b| b.contains(&id)) {
                next.extend(world.tree.down(id).iter().map(|d| (*d, carries)));
            }
        }
        later.into_iter().for_each(|id| self.moved_later(world, id));
    }

    /// Notes that what touches a body is to be woken. Before the first step nothing sleeps yet.
    fn wake_by(&mut self, id: Id) {
        if self.new {
            return;
        }
        if let Some(body) = self.bodies.get(&id).filter(|b| !b.lost) {
            self.wake_near(id, body_box(&self.world, body.handle));
        }
    }

    /// Notes that what touches a box of a node is to be woken, as what it lies on may be gone.
    fn wake_near(&mut self, id: Id, around: Aabb) {
        let around = around.loosened(0.1);
        let (all, each) = self
            .stirred
            .entry(id)
            .or_insert_with(|| (Aabb::new_invalid(), Vec::new()));
        all.merge(&around);
        each.push(around);
    }

    /// Wakes what touches the boxes that `wake_near` has noted. A new land is thousands of them, so
    /// each body that sleeps is looked at once.
    fn wake_stirred(&mut self) {
        let stirred = std::mem::take(&mut self.stirred);
        if stirred.is_empty() {
            return;
        }
        let touches = |around: &Aabb| {
            let near = stirred.values().filter(|(all, _)| all.intersects(around));
            near.flat_map(|(_, each)| each)
                .any(|one| one.intersects(around))
        };
        // The box of one with many corners takes long, and nearly all are far away.
        let sleeps = |b: &&Body| {
            b.kind == Kind::Moving
                && self.world.bodies[b.handle].is_sleeping()
                && touches(&self.wide_box(b))
                && touches(&body_box(&self.world, b.handle))
        };
        let near = self.bodies.values().filter(sleeps).map(|b| b.handle);
        let near: Vec<_> = near.collect();
        near.into_iter().for_each(|h| self.world.wake_up(h, true));
    }

    /// A box that `body_box` is in, from the balls around the pieces.
    fn wide_box(&self, body: &Body) -> Aabb {
        let place = *self.world.bodies[body.handle].position();
        let mut all = Aabb::new(place.translation, place.translation);
        for piece in &body.solids {
            let (middle, reach) = piece.ball;
            let on = self.world.colliders[piece.collider].position_wrt_parent();
            let at = place * on.copied().unwrap_or(Pose::IDENTITY) * middle;
            let reach = Vector::splat(reach + 0.01 + at.length() * 1e-5);
            all.merge(&Aabb::new(at - reach, at + reach));
        }
        all
    }

    /// New colliders of a body get what `tune` has given to the others.
    fn dress(&mut self, world: &World, id: Id, all: &[ColliderHandle]) {
        let tree = &world.tree;
        let bit = |name: &str| {
            let at = self.layers.iter().position(|l| l == name);
            at.map_or(Group::NONE, |at| Group::from_bits_truncate(1 << at))
        };
        let layer = bit(text(tree, id, "body.layer").unwrap_or(""));
        let meets = match tree.get(id, "body.meets") {
            Some(Value::List(all)) => all
                .iter()
                .filter_map(Value::text)
                .fold(Group::NONE, |a, name| a | bit(name)),
            _ => Group::ALL,
        };
        for handle in all {
            let collider = &mut self.world.colliders[*handle];
            let and = InteractionTestMode::And;
            collider.set_collision_groups(InteractionGroups::new(layer, meets, and));
            if let Some(bounce) = number(tree, id, "body.bounce") {
                collider.set_restitution(bounce as f32);
            }
            if let Some(friction) = number(tree, id, "body.friction") {
                collider.set_friction(friction as f32);
            }
        }
    }

    /// What scripts push.
    fn push(&mut self, world: &World, pushes: Vec<Pushed>) {
        for body in self.bodies.values().filter(|b| b.kind == Kind::Moving) {
            let own = &mut self.world.bodies[body.handle];
            own.reset_forces(false);
            own.reset_torques(false);
        }
        for (id, how, much, at) in pushes {
            let body = self.bodies.get(&id).filter(|b| b.kind == Kind::Moving);
            let Some(body) = body.filter(|_| world.tree.has(id)) else {
                continue;
            };
            let most = DVec3::splat(1e12);
            let much = vector(DVec3::from(much).clamp(-most, most));
            let own = &mut self.world.bodies[body.handle];
            let most = DVec3::splat(FAR * 2.0);
            let at = at.map(|at| vector(DVec3::from(at).clamp(-most, most)));
            let at = at.unwrap_or(own.center_of_mass());
            match how {
                Push::Force => own.add_force_at_point(much, at, true),
                Push::Kick => own.apply_impulse_at_point(much, at, true),
                Push::Twist => own.add_torque(much, true),
            }
        }
    }

    /// Writes where all that moved is now.
    fn write(&mut self, world: &mut World) {
        let mut moved: Vec<(usize, Id, bool)> = Vec::new();
        for (id, body) in &mut self.bodies {
            if body.kind != Kind::Moving || body.lost {
                continue;
            }
            let own = &self.world.bodies[body.handle];
            // To take back what is less would wake it again and again.
            if self.rests.contains(id) {
                let (was, now) = (pose(&world.frame(*id)), own.position());
                let near = (was.translation - now.translation).length() < 0.001;
                if near && was.rotation.dot(now.rotation).abs() > 0.999_999 {
                    continue;
                }
            }
            let awake = !own.is_sleeping();
            if awake || body.moved {
                moved.push((body.depth, *id, awake));
            }
            body.moved = awake;
        }
        // From the top, as places count from the node above.
        moved.sort();
        let mut above: BTreeMap<Id, Frame> = BTreeMap::new();
        for (_, id, awake) in moved {
            let body = &self.bodies[&id];
            let own = &self.world.bodies[body.handle];
            let at = *own.position();
            if !near_enough(&at) || !own.is_enabled() {
                let line = format!("{} is too far away, and stays there", world.called(id));
                world.log(line);
                let handle = body.handle;
                self.world.bodies[handle].set_enabled(false);
                self.bodies.entry(id).and_modify(|b| b.lost = true);
                continue;
            }
            let of = |v: Vector| DVec3::from(v.to_array().map(f64::from));
            let (speed, spin) = if awake {
                (of(own.linvel()), of(own.angvel()))
            } else {
                (DVec3::ZERO, DVec3::ZERO)
            };
            let up = world.tree.up(id);
            let up = up.map(|up| *above.entry(up).or_insert_with(|| world.frame(up)));
            let mut own = frame(&at);
            if let Some(up) = up {
                own = own.within(&up);
            }
            if let Some((rest, offset)) = world.posed(id, world.now as f64) {
                own = own.within(&rest);
                if offset != Offset::NONE {
                    let still = frame(&Pose::IDENTITY);
                    own = own.of_inner(&still.within(&offset.frame()));
                }
            }
            let spin = spin.to_array().map(f64::to_degrees);
            for (name, value) in [
                ("node.place", own.at),
                ("node.turn", own.angles()),
                ("body.speed", speed.to_array()),
                ("body.spin", spin),
            ] {
                world.tree.set(id, name, Some(value.into()));
            }
        }
    }

    /// Tells those that have begun to touch, once they feel it.
    fn hits(&mut self, world: &World, told: &mut Vec<Message>) {
        let mut now = BTreeMap::new();
        for pair in self.world.contact_pairs() {
            let of = |c: ColliderHandle| Id(self.world.colliders[c].user_data as u32);
            let (a, b) = (of(pair.collider1), of(pair.collider2));
            let key = (a.min(b), a.max(b));
            let hears = |id: &Id| self.bodies.get(id).is_some_and(|b| b.script);
            if !pair.has_any_active_contact() {
                continue;
            }
            let source = self.effects.source(&world.tree, key);
            if source.is_none() && !(hears(&a) || hears(&b)) {
                continue;
            }
            let all = now.entry(key).or_insert((0.0, None, source));
            all.0 += pair.total_impulse_magnitude();
            if all.1.is_none()
                && let Some((manifold, contact)) = pair.find_deepest_contact()
            {
                let own = &self.world.colliders[pair.collider1];
                let part = manifold.subshape_pos1().copied().unwrap_or(Pose::IDENTITY);
                let at = (*own.position() * part).transform_point(contact.local_p1);
                let normal = manifold.data.normal;
                all.1 = Some((at, if a == key.0 { normal } else { -normal }));
            }
        }
        self.touching.retain(|key, _| now.contains_key(key));
        for (key, (impulse, contact, source)) in now {
            let known = self.touching.entry(key).or_insert(self.quiet);
            if *known && source.is_none() {
                continue;
            }
            let mass = |id: &Id| {
                let body = self.bodies.get(id).filter(|b| b.kind == Kind::Moving);
                body.map_or(f32::MAX, |b| self.world.bodies[b.handle].mass())
            };
            let mass = mass(&key.0).min(mass(&key.1));
            let hard = impulse / mass;
            if let (Some(source), Some((at, normal))) = (source, contact)
                && impulse > 0.0
                && mass.is_finite()
                && mass > 0.0
            {
                let speed = |id: Id| {
                    let body = &self.world.bodies[self.bodies[&id].handle];
                    body.velocity_at_point(at)
                };
                let relative = speed(key.0) - speed(key.1);
                let slip = (relative - normal * relative.dot(normal)).length();
                self.effects.contact(
                    world,
                    effects::Contact {
                        pair: key,
                        source,
                        at,
                        normal,
                        slip,
                        mass,
                        hard,
                        first: !*known,
                    },
                );
            }
            if *known || hard < HIT {
                continue;
            }
            *known = true;
            let at = contact
                .map(|c| c.0)
                .unwrap_or_default()
                .to_array()
                .map(f64::from);
            for (to, with) in [key, (key.1, key.0)] {
                if self.bodies.get(&to).is_some_and(|b| b.script) {
                    let ground = world.world_of(to).map(|id| world.frame(id));
                    let at = ground.map_or(at, |g| g.seen(at));
                    let with = [
                        ("with", Value::Node(with)),
                        ("at", at.into()),
                        ("how_hard", Value::Float(f64::from(hard))),
                        ("hard", Value::Float(world.hard(with).min(world.hard(to)))),
                    ];
                    told.push(from_engine(to, "hit", with));
                }
            }
        }
    }
}

/// Without a shape it is like a small ball.
fn or_ball(heft: Heft, wanted: Option<f64>) -> Heft {
    if heft.weight > 0.0 {
        return heft;
    }
    Heft::new(wanted.unwrap_or(1.0), DVec3::splat(0.01))
}

fn near_enough(pose: &Pose) -> bool {
    let at = pose.translation.to_array();
    pose.is_finite() && at.iter().all(|v| f64::from(v.abs()) <= FAR)
}

fn body_box(world: &PhysicsWorld, handle: RigidBodyHandle) -> Aabb {
    let own = &world.bodies[handle];
    let at = own.position().translation;
    let mut all = Aabb::new(at, at);
    for collider in own.colliders() {
        let solid = &world.colliders[*collider];
        // A body that was put elsewhere takes its solids there only in the next step. With where they
        // are now, the box would reach all the way from there, and all land on it would be made.
        let on = solid.position_wrt_parent().copied().unwrap_or_default();
        all.merge(&solid.shape().compute_aabb(&(*own.position() * on)));
    }
    all
}

/// Does a ray come into a box in voxels?
fn crosses([low, high]: [Corner; 2], (start, way): (DVec3, DVec3)) -> bool {
    let [low, high] = [low, high].map(|c| DVec3::from(c.map(f64::from)) - start);
    // Along an axis on which it doesn't go, one is inside always or never.
    let way = DVec3::from(
        way.to_array()
            .map(|v| if v.abs() < 1e-12 { 1e-12 } else { v }),
    );
    let [a, b] = [low / way, high / way];
    a.min(b).max_element().max(0.0) <= a.max(b).min_element().min(1.0)
}

/// Goes from cell to cell through the blocks of a node, to the first that is solid.
pub(crate) fn through(world: &World, id: Id, (from, along, far): Ray3) -> (Option<Hit>, usize) {
    let Some(field) = world.fields.get(&id) else {
        return (None, 0);
    };
    let frame = world.frame(id);
    let size = number(&world.tree, id, "cells.size").unwrap_or(1.0) * VOXELS;
    // Those with `round` come out of their cells a little.
    let bulge = world.blocks.bulge;
    let mut bends = Bends::new(&field.state, &world.blocks);
    let (mut tried, mut bent) = (BTreeSet::new(), None::<(f64, u16, Place, DVec3)>);
    let [low, high] = field.state.grid.bounds();
    let bounds = [low.map(|v| v - bulge), high.map(|v| v + bulge)];
    let start = DVec3::from(frame.seen(from)) * VOXELS / size;
    let end: [f64; 3] = std::array::from_fn(|i| from[i] + along[i] * far);
    let way = DVec3::from(frame.seen(end)) * VOXELS / size - start;
    // The share of the way where it comes into the box with all blocks, and where it leaves.
    let (mut enters, mut leaves) = (0.0f64, 1.0f64);
    let mut side = None;
    for a in 0..3 {
        let [low, high] = [bounds[0][a], bounds[1][a]].map(|v| f64::from(v) / size);
        if way[a].abs() < 1e-12 {
            if !(low..high).contains(&start[a]) {
                return (None, 1);
            }
            continue;
        }
        let ends = [(low - start[a]) / way[a], (high - start[a]) / way[a]];
        let first = ends[0].min(ends[1]);
        if first > enters {
            (enters, side) = (first, Some(a));
        }
        leaves = leaves.min(ends[0].max(ends[1]));
    }
    if enters >= leaves {
        return (None, 1);
    }
    let at = start + way * enters;
    let mut cell: [i64; 3] = std::array::from_fn(|a| {
        let on = at[a].round();
        // On the edge, it is the cell that lies ahead.
        if (at[a] - on).abs() < 1e-9 {
            on as i64 - i64::from(way[a] < 0.0)
        } else {
            at[a].floor() as i64
        }
    });
    let mut steps = 0;
    let mut now = enters;
    while now < leaves {
        steps += 1;
        let voxel = cell.map(|v| ((v as f64 + 0.5) * size).floor() as i32);
        let next = |a: usize| {
            if way[a].abs() < 1e-12 {
                return f64::INFINITY;
            }
            let edge = cell[a] + i64::from(way[a] > 0.0);
            (edge as f64 - start[a]) / way[a]
        };
        let ends = [0, 1, 2].map(next);
        let a = (0..3)
            .min_by(|a, b| ends[*a].total_cmp(&ends[*b]))
            .unwrap_or(0);
        if bulge > 0 {
            let low = cell.map(|v| (v as f64 * size).floor() as i32 - bulge);
            let high = cell.map(|v| ((v + 1) as f64 * size).ceil() as i32 + bulge);
            let ray = (start * size, way * size);
            let around = [low, high];
            let state = &field.state;
            state.leaves(&world.blocks, around, &mut |at, wide, number| {
                let shown = world.blocks.shown(number);
                let Some(shown) = shown.filter(|s| s.solid && s.round > 0.0) else {
                    return;
                };
                let level = shown.level;
                for low in grid::cells(at, wide.max(level), level, around) {
                    let ends = [
                        low.map(|v| v - bulge),
                        low.map(|v| v + (1 << level) + bulge),
                    ];
                    if !tried.insert((level, low)) || !crosses(ends, ray) {
                        continue;
                    }
                    steps += 1;
                    let Some(moved) = bends.of(number, (level, low)) else {
                        continue;
                    };
                    let Some((there, side)) = meet(&corners((level, low), &moved), ray) else {
                        continue;
                    };
                    if bent.is_none_or(|b| there < b.0) {
                        let mut face = -way.normalize();
                        if let Some(side) = side {
                            face = DVec3::ZERO;
                            face[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
                        }
                        bent = Some((there, number, (level, low), face));
                    }
                }
            });
        }
        let block = field.state.at(&world.blocks, voxel);
        let block = block.filter(|(n, place)| bulge == 0 || bends.of(*n, *place).is_none());
        let solid = block.filter(|(n, _)| {
            world
                .blocks
                .shown(*n)
                .is_some_and(|s| s.solid && s.natural.is_none())
        });
        let met = solid.and_then(|(number, place)| {
            let mut face = DVec3::ZERO;
            match side {
                Some(a) => face[a] = -way[a].signum(),
                // It began inside.
                None => face = -way.normalize(),
            }
            if world.blocks.is_full(number) {
                return Some((now, number, place, face));
            }
            if world.blocks.shown(number).is_some_and(|s| s.pillar) {
                let (there, side) = meet_pillar(place, (start * size, way * size))?;
                return (there <= ends[a].min(leaves)).then(|| {
                    if let Some(side) = side {
                        face = DVec3::ZERO;
                        face[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
                    }
                    (there.max(now), number, place, face)
                });
            }
            // Not all of its cell is full: what is met is one of its parts.
            let low = cell.map(|v| (v as f64 * size).floor() as i32);
            let bounds = [low, low.map(|v| v + (size as i32).max(1))];
            let mut first: Option<(f64, Place, DVec3)> = None;
            world.blocks.leaves(number, place, bounds, &mut |n, leaf| {
                steps += 1;
                let shown = world.blocks.shown(n).filter(|s| s.solid);
                let ray = (start * size, way * size, [now, ends[a].min(leaves)]);
                let found = shown.and_then(|s| part(leaf, s.slant, ray, face));
                if let Some((at, face)) = found.filter(|h| first.is_none_or(|f| h.0 < f.0)) {
                    first = Some((at, leaf, face));
                }
            });
            first.map(|(at, leaf, face)| (at, number, leaf, face))
        });
        let bent = bent.filter(|b| b.0 <= ends[a].min(leaves));
        let met = met.into_iter().chain(bent);
        let met = met.min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((now, number, (level, low), face)) = met {
            let half = f64::from(1u32 << level) / 2.0;
            let middle = low.map(|v| (f64::from(v) + half) / VOXELS);
            let [a, b] = [DVec3::ZERO, face].map(|v| DVec3::from(frame.put(v.to_array())));
            let hit = Hit {
                node: id,
                far: now * far,
                face: (b - a).normalize_or_zero().to_array(),
                inside: now * far <= 1e-9,
                block: Some(world.blocks.named(number).0.to_owned()),
                middle: Some(frame.put(middle)),
                wide: Some(half * 2.0 / VOXELS * frame.scale),
            };
            return (Some(hit), steps);
        }
        now = ends[a];
        cell[a] += if way[a] > 0.0 { 1 } else { -1 };
        side = Some(a);
    }
    (None, steps)
}
