//! Bodies that fall, push each other and hang on joints, by Rapier in steps of 1/60 s. The tree is
//! what counts: this is made from the properties of nodes, and after each step their places and
//! speeds are written back.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use rapier3d::{
    math::{Pose, Rotation, Vector},
    parry::query::{DefaultQueryDispatcher, QueryDispatcher},
    prelude::*,
};

use crate::{
    app::from_engine,
    cars::{self, Car},
    clips::Offset,
    components,
    grid::{Corner, EMPTY},
    host::{Message, World},
    land::is_land,
    models::VOXELS,
    place::Frame,
    seams::{Seams, Sweeps},
    solids::{self, CHUNK, Heft, Lump, Solid, frame, matrix, pose, vector},
    tree::{Change, Id, Tree},
    value::Value,
};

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
/// How far out of an area something must be to have left it, in metres.
const EDGE: f64 = 0.1;
/// How quickly a motor nears its goal: this share of the way in a second, at first.
const NEARS: f64 = 30.0;
/// Names of layers.
const LAYERS: usize = 32;
/// Chunks of land that stay solid when nothing is near them any more.
const MOST_LAND: usize = 512;
/// Metres.
const SEA_DEPTH: f64 = 10_000.0;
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

struct Piece {
    node: Id,
    collider: ColliderHandle,
    lumps: Vec<Lump>,
    /// Where it is from the body, and what it weighs from there.
    at: Frame,
    heft: Heft,
}

/// Blocks of a node that become solid only where something is near.
struct Ground {
    body: Id,
    chunks: BTreeMap<Corner, Vec<ColliderHandle>>,
    /// The land, by its smallest chunks. None where nothing is solid.
    land: BTreeMap<[u32; 3], Option<ColliderHandle>>,
}

struct Joint {
    handle: Option<ImpulseJointHandle>,
    /// The other body. None is the world.
    with: Option<Id>,
    form: Form,
    /// From the other body, and from its own: x is the axis.
    frames: [Pose; 2],
    /// Speed and force that its motor has now.
    motor: Option<[f32; 2]>,
    /// The goal, speed and force that the motor has from the tree.
    asked: [Option<f64>; 3],
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Hinge,
    Slider,
    Ball,
    Spring,
    Fixed,
}

struct Area {
    id: Id,
    /// Without one it is everywhere.
    form: Option<(String, Vec<f64>)>,
    frame: Frame,
    gravity: Option<DVec3>,
    wind: Option<DVec3>,
    liquid: Option<f64>,
}

impl Area {
    /// How far below its surface a place is, in metres. Less than 0 is outside.
    fn depth(&self, at: [f64; 3]) -> f64 {
        let Some((form, size)) = &self.form else {
            return f64::INFINITY;
        };
        let s = self.frame.scale;
        let [x, y, z] = self.frame.seen(at);
        let own = match (form.as_str(), size.as_slice()) {
            ("ball", [r]) => r - (x * x + y * y + z * z).sqrt(),
            ("box", [w, h, d]) => {
                let aside = (w / 2.0 - x.abs()).min(d / 2.0 - z.abs()).min(y);
                if aside < 0.0 { aside.min(h - y) } else { h - y }
            }
            ("capsule", [r, h]) => {
                let near = y.clamp(*r, h - r);
                r - (x * x + (y - near) * (y - near) + z * z).sqrt()
            }
            _ => -1.0,
        };
        own * s
    }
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
}

/// What a ray meets first.
pub(crate) struct Hit {
    pub node: Id,
    pub far: f64,
    /// Which way the surface looks.
    pub face: [f64; 3],
    pub block: Option<String>,
}

/// Where it begins, which way it goes, and how far.
type Ray3 = ([f64; 3], [f64; 3], f64);

struct Sim {
    world: PhysicsWorld,
    /// Where joints with the world hang.
    ground: RigidBodyHandle,
    bodies: BTreeMap<Id, Body>,
    grounds: BTreeMap<Id, Ground>,
    joints: BTreeMap<Id, Joint>,
    cars: BTreeMap<Id, Car>,
    /// There is something new to stand on, that casts don't find yet.
    fresh: bool,
    areas: Vec<Area>,
    /// Which body the shape of a node belongs to.
    held: BTreeMap<Id, Id>,
    layers: Vec<String>,
    /// Those that touch, and whether that was told.
    touching: BTreeMap<(Id, Id), bool>,
    /// Which bodies are in which areas.
    inside: BTreeSet<(Id, Id)>,
    /// Those whose clips moved something in the last step.
    played: BTreeSet<Id>,
    /// Something of these has moved, and its weight with it.
    shifted: BTreeSet<Id>,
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
        self.ready(world).ray(world, ray, without)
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
        sim.refresh(world, stale, players);
        sim.motors(world);
        sim.push(world, pushes);
        let mut told = Vec::new();
        sim.areas(world, &mut told);
        sim.near(world);
        sim.drive(world);
        sim.world.step_with_events(&Seams, &());
        sim.write(world);
        sim.driven(world);
        sim.read_joints(world, &mut told);
        sim.hits(&mut told);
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
            grounds: BTreeMap::new(),
            joints: BTreeMap::new(),
            cars: BTreeMap::new(),
            fresh: false,
            areas: Vec::new(),
            held: BTreeMap::new(),
            layers: vec![String::new()],
            touching: BTreeMap::new(),
            inside: BTreeSet::new(),
            played: BTreeSet::new(),
            shifted: BTreeSet::new(),
            quiet,
            new: true,
        }
    }

    fn ray(&self, world: &World, ray: Ray3, without: Option<Id>) -> (Option<Hit>, usize) {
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
        for body in self.bodies.values().filter(|b| !b.lost) {
            let place = self.world.bodies[body.handle].position();
            for Piece { node, collider, .. } in &body.solids {
                if left_out(*node) {
                    continue;
                }
                cost += 1;
                let collider = &self.world.colliders[*collider];
                let within = collider.position_wrt_parent().copied();
                let at = *place * within.unwrap_or(Pose::IDENTITY);
                let shape = collider.shape();
                if !shape
                    .compute_aabb(&at)
                    .intersects_local_ray(&own, far as f32)
                {
                    continue;
                }
                cost += 4;
                if let Some(hit) = shape.cast_ray_and_get_normal(&at, &own, far as f32, true) {
                    let face = [hit.normal.x, hit.normal.y, hit.normal.z];
                    meet(Hit {
                        node: *node,
                        far: f64::from(hit.time_of_impact),
                        face: face.map(f64::from),
                        block: None,
                    });
                }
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
        (best, cost)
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
                    if name == "body.friction" && new.is_none() {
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
                        if self.bodies.contains_key(&id) {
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
            self.make(world, *id);
        }
        for (id, bounds) in &stale.blocks {
            self.dug(world, *id, *bounds);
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
            self.areas = ids.map(area).collect();
            let there = |id: &Id| self.areas.iter().any(|a| a.id == *id);
            self.inside.retain(|(area, _)| there(area));
            self.world.wake_up_all(true);
        }
        for id in &stale.lands {
            self.lift(world, *id, None);
        }
        for (id, bounds) in &stale.blocks {
            self.lift(world, *id, Some(*bounds));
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
    }

    /// Makes a body anew, or takes it away if there is none any more.
    fn make(&mut self, world: &mut World, id: Id) {
        let old = self.bodies.remove(&id);
        self.cars.remove(&id);
        if let Some(old) = &old {
            self.world.remove_body(old.handle);
            self.held.retain(|_, body| *body != id);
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
            solids.push(Piece {
                node,
                collider,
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

    /// What the tyres of cars do in this step.
    fn drive(&mut self, world: &World) {
        if self.cars.is_empty() {
            return;
        }
        if std::mem::take(&mut self.fresh) {
            self.world.detect_collisions(&Seams, &());
        }
        for (id, car) in &mut self.cars {
            let body = &self.bodies[id];
            if !body.lost {
                car.before(world, *id, &mut self.world, body.handle);
            }
        }
    }

    /// What cars tell after it.
    fn driven(&mut self, world: &mut World) {
        for (id, car) in &mut self.cars {
            let body = &self.bodies[id];
            if !body.lost {
                car.after(world, *id, &mut self.world, body.handle);
            }
        }
    }

    fn insert(&mut self, body: Id, to: RigidBodyHandle, solid: Solid) -> ColliderHandle {
        // What it weighs is the matter of the whole body.
        let round = solid.shape.as_ball().is_some();
        let hooks = if round {
            ActiveHooks::MODIFY_SOLVER_CONTACTS
        } else {
            ActiveHooks::empty()
        };
        let collider = ColliderBuilder::new(solid.shape)
            .active_hooks(hooks)
            .position(pose(&solid.at))
            .density(0.0)
            .friction(solid.grip)
            .friction_combine_rule(CoefficientCombineRule::GeometricMean)
            .restitution_combine_rule(CoefficientCombineRule::Max)
            .user_data(u128::from(body.0));
        self.fresh = true;
        self.world.insert_collider(collider, Some(to))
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
                        let solids = solids::blocks(&field.state, with, bounds, at);
                        found.extend(solids.into_iter().map(|s| (id, s)));
                    }
                }
                "cells" => {
                    let chunks = BTreeMap::new();
                    let land = BTreeMap::new();
                    self.grounds.insert(id, Ground { body, chunks, land });
                }
                "model" => {
                    let part = text(tree, id, "model.part");
                    let mut owner = Some(id);
                    if part.is_some() {
                        while let Some(up) = owner
                            && tree.get(up, "model.part").is_some()
                        {
                            owner = tree.up(up);
                        }
                    }
                    let Some(made) = owner.and_then(|id| world.made(id)) else {
                        faults.push(format!("{} has no model to be solid", world.called(id)));
                        continue;
                    };
                    let Some(part) = part.map_or(Some(0), |name| made.part(name)) else {
                        continue;
                    };
                    let look = owner.and_then(|id| text(tree, id, "model.material"));
                    let grip = world.models.material(look).grip;
                    let exact = kind == Kind::Fixed;
                    let solids = solids::model(&made, part, at, grip, exact);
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
        let bounce = get("body.bounce", 0.0);
        let all = self.world.bodies[handle].colliders().to_vec();
        for collider in all {
            let collider = &mut self.world.colliders[collider];
            collider.set_collision_groups(groups);
            collider.set_restitution(bounce);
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
        let mut next = vec![(id, by_script)];
        while let Some((id, carried)) = next.pop() {
            let mut carries = carried;
            if let Some(body) = self.bodies.get_mut(&id) {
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
                        }
                        if lost != body.lost {
                            own.set_enabled(!lost);
                            body.lost = lost;
                        }
                    }
                }
                if body.kind == Kind::Fixed {
                    self.wake_near(body_box(&self.world, self.bodies[&id].handle));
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
                    for piece in body.solids.iter_mut().filter(|p| p.node == id) {
                        self.world.colliders[piece.collider].set_position_wrt_parent(pose(&at));
                        piece.at = at;
                    }
                    if body.kind == Kind::Moving {
                        self.shifted.insert(*of);
                    }
                    let around = body_box(&self.world, body.handle);
                    self.wake_near(around);
                }
                if let Some(ground) = self.grounds.get_mut(&id) {
                    let all = std::mem::take(&mut ground.chunks).into_values().flatten();
                    let land = std::mem::take(&mut ground.land).into_values().flatten();
                    for handle in all.chain(land) {
                        self.world.remove_collider(handle);
                    }
                }
            }
            next.extend(world.tree.down(id).iter().map(|d| (*d, carries)));
        }
    }

    /// Blocks of a node have changed.
    fn dug(&mut self, world: &mut World, id: Id, [low, high]: [Corner; 2]) {
        let Some(ground) = self.grounds.get_mut(&id) else {
            // A body that moves is all there at once.
            if let Some(body) = self.held.get(&id).copied() {
                self.make(world, body);
                let joints = self.joints.iter();
                let hang = joints.filter(|(j, joint)| **j == body || joint.with == Some(body));
                let hang: Vec<Id> = hang.map(|(id, _)| *id).collect();
                hang.into_iter().for_each(|id| self.join(world, id));
            }
            return;
        };
        let touched = |c: &Corner| {
            // Those beside it too, as blocks at an edge know what is beside them.
            (0..3).all(|a| c[a] << CHUNK <= high[a] && (c[a] + 1) << CHUNK >= low[a])
        };
        let gone: Vec<Corner> = ground.chunks.keys().copied().filter(touched).collect();
        let gone: Vec<_> = gone
            .iter()
            .filter_map(|c| ground.chunks.remove(c))
            .collect();
        let near = world.land(id, |lay, _| lay.around([low, high]));
        let near = near.into_iter().flatten();
        let land = near.filter_map(|c| ground.land.remove(&c).flatten());
        for handle in gone.into_iter().flatten().chain(land.collect::<Vec<_>>()) {
            self.world.remove_collider(handle);
        }
        let frame = world.frame(id);
        let corners = [low, high].map(|c| c.map(|v| f64::from(v) / VOXELS));
        let mut around = Aabb::new_invalid();
        for i in 0..8 {
            let at = std::array::from_fn(|a| corners[i >> a & 1][a]);
            around.take_point(vector(frame.put(at)));
        }
        self.wake_near(around);
    }

    /// Puts bodies on the ground whose middle is in it now, as land has only a surface: they would
    /// fall for ever. With a box of changed cells, only those that are in what fills these.
    fn lift(&mut self, world: &World, id: Id, bounds: Option<[Corner; 2]>) {
        if !self.grounds.contains_key(&id) || world.land_level(id).is_none() {
            return;
        }
        let frame = world.frame(id);
        let seen = |p: Vector| frame.seen(p.to_array().map(f64::from));
        let grid = world.fields.get(&id).map(|f| &f.state.grid);
        let filled = |at: Corner| {
            let Some([low, high]) = bounds else {
                return true;
            };
            (0..3).all(|a| (low[a]..high[a]).contains(&at[a]))
                && grid.and_then(|g| g.get(at, 0)) != Some(EMPTY)
        };
        let is_there = |b: &&Body| b.kind == Kind::Moving && !b.lost && !b.solids.is_empty();
        let mut lifted = Vec::new();
        for body in self.bodies.values().filter(is_there) {
            let middle = seen(self.world.bodies[body.handle].center_of_mass());
            let voxel = middle.map(|v| (v * VOXELS).floor() as i32);
            if !filled(voxel) {
                continue;
            }
            let around = body_box(&self.world, body.handle);
            let ends = [around.mins, around.maxs].map(|p| p.to_array());
            let (mut low, mut high) = (f64::MAX, f64::MIN);
            for i in 0..8 {
                let y = seen(Vector::from_array([0, 1, 2].map(|a| ends[i >> a & 1][a])))[1];
                (low, high) = (low.min(y), high.max(y));
            }
            let Some(free) = world.free_over(id, voxel, high - low) else {
                continue;
            };
            // The ground is smooth, and so is not where its cells end.
            let size = number(&world.tree, id, "cells.size").unwrap_or(1.0);
            let from = frame.put([middle[0], free + size, middle[2]]);
            let down = frame.put([middle[0], free - 2.0 * size, middle[2]]);
            let way = DVec3::from(down) - DVec3::from(from);
            let ray = (from, way.normalize_or_zero().to_array(), way.length());
            let hits = [through(world, id, ray).0, over_land(world, id, ray).0];
            let near = hits.into_iter().flatten().map(|h| h.far);
            let top = near
                .min_by(f64::total_cmp)
                .map_or(free, |far| free + size - far / frame.scale);
            if top > middle[1] {
                let up = -way.normalize_or_zero();
                lifted.push((body.handle, up, (top - low) * frame.scale + 0.01));
            }
        }
        for (handle, up, far) in lifted {
            let own = &mut self.world.bodies[handle];
            let mut at = *own.position();
            at.translation += vector(up * far);
            own.set_position(at, true);
            let (speed, up) = (own.linvel(), vector(up));
            own.set_linvel(speed - up * speed.dot(up).min(0.0), true);
        }
    }

    /// Wakes what touches a box, as what it lies on may be gone.
    fn wake_near(&mut self, around: Aabb) {
        let around = around.loosened(0.1);
        let sleeps =
            |b: &&Body| b.kind == Kind::Moving && self.world.bodies[b.handle].is_sleeping();
        let near = self.bodies.values().filter(sleeps).map(|b| b.handle);
        let near = near.filter(|h| body_box(&self.world, *h).intersects(&around));
        let near: Vec<_> = near.collect();
        near.into_iter().for_each(|h| self.world.wake_up(h, true));
    }

    /// Makes the blocks solid that are near something that moves.
    fn near(&mut self, world: &World) {
        if self.grounds.is_empty() {
            return;
        }
        let awake = |b: &&Body| {
            b.kind == Kind::Moving && !self.world.bodies[b.handle].is_sleeping() && !b.lost
        };
        let boxes = self.bodies.values().filter(awake).map(|b| {
            let speed = self.world.bodies[b.handle].linvel().length();
            let speed = speed.min(FASTEST as f32);
            (
                b.handle,
                body_box(&self.world, b.handle).loosened(0.25 + speed * STEP * 2.0),
            )
        });
        let boxes: Vec<_> = boxes.collect();
        self.near_land(world, boxes.iter().map(|(_, around)| *around).collect());
        let mut wanted: Vec<(Id, Corner)> = Vec::new();
        for (id, ground) in &self.grounds {
            let Some(field) = world.fields.get(id) else {
                continue;
            };
            let all = field.state.grid.bounds();
            let frame = world.frame(*id);
            let mut new = BTreeSet::new();
            for (_, around) in &boxes {
                let (mut low, mut high) = ([i32::MAX; 3], [i32::MIN; 3]);
                for i in 0..8 {
                    let ends = [around.mins, around.maxs].map(|p| p.to_array());
                    let at = std::array::from_fn(|a| f64::from(ends[i >> a & 1][a]));
                    let at = frame.seen(at).map(|v| (v * VOXELS).floor() as i32);
                    (0..3).for_each(|a| {
                        low[a] = low[a].min(at[a]);
                        high[a] = high[a].max(at[a].saturating_add(1));
                    });
                }
                (0..3).for_each(|a| {
                    low[a] = low[a].max(all[0][a]);
                    high[a] = high[a].min(all[1][a]);
                });
                for chunk in chunks([low, high]) {
                    if !ground.chunks.contains_key(&chunk) {
                        new.insert(chunk);
                    }
                }
            }
            wanted.extend(new.into_iter().map(|c| (*id, c)));
        }
        for (id, chunk) in wanted {
            let body = self.grounds[&id].body;
            let place = Frame {
                scale: 1.0,
                ..world.frame(body)
            };
            let at = world.frame(id).within(&place);
            let bounds = of_chunk(chunk);
            let with = (&*world.blocks, &*world.models);
            let solids = solids::blocks(&world.fields[&id].state, with, bounds, at);
            let to = self.bodies[&body].handle;
            let made = solids.into_iter().map(|s| self.insert(body, to, s));
            let made: Vec<_> = made.collect();
            self.dress(world, body, &made);
            if let Some(ground) = self.grounds.get_mut(&id) {
                ground.chunks.insert(chunk, made);
            }
        }
    }

    /// Makes the land solid near something that moves.
    fn near_land(&mut self, world: &World, boxes: Vec<Aabb>) {
        let ids: Vec<Id> = self.grounds.keys().copied().collect();
        for id in ids {
            let frame = world.frame(id);
            let chunks = |boxes: &[Aabb]| -> Option<BTreeSet<[u32; 3]>> {
                world.land(id, |lay, _| {
                    let touched = boxes.iter().flat_map(|around| {
                        let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
                        for i in 0..8 {
                            let ends = [around.mins, around.maxs].map(|p| p.to_array());
                            let at = std::array::from_fn(|a| f64::from(ends[i >> a & 1][a]));
                            let at = frame.seen(at);
                            (0..3).for_each(|a| {
                                low[a] = low[a].min(at[a]);
                                high[a] = high[a].max(at[a]);
                            });
                        }
                        lay.chunks(low, high)
                    });
                    touched.collect()
                })
            };
            let Some(wanted) = chunks(&boxes) else {
                continue;
            };
            let body = self.grounds[&id].body;
            if self.grounds[&id].land.len() > MOST_LAND {
                // Also where something sleeps.
                let moving = self
                    .bodies
                    .values()
                    .filter(|b| b.kind == Kind::Moving && !b.lost);
                let all = moving.map(|b| body_box(&self.world, b.handle).loosened(1.0));
                let mut keep = chunks(&all.collect::<Vec<_>>()).unwrap_or_default();
                keep.extend(&wanted);
                let ground = self.grounds.get_mut(&id).expect("it was there");
                let far = |c: &[u32; 3]| !keep.contains(c);
                let gone: Vec<_> = ground.land.keys().copied().filter(far).collect();
                let gone = gone.iter().filter_map(|c| ground.land.remove(c).flatten());
                for handle in gone.collect::<Vec<_>>() {
                    self.world.remove_collider(handle);
                }
            }
            let place = Frame {
                scale: 1.0,
                ..world.frame(body)
            };
            let at = frame.within(&place);
            let grip = world.models.material(None).grip;
            for chunk in wanted {
                if self.grounds[&id].land.contains_key(&chunk) {
                    continue;
                }
                let shape = world.land(id, |lay, dug| lay.solid(chunk, dug)).flatten();
                let made = shape.map(|shape| {
                    let solid = Solid {
                        shape,
                        at,
                        heft: Heft::default(),
                        grip,
                        lumps: Vec::new(),
                    };
                    self.insert(body, self.bodies[&body].handle, solid)
                });
                self.dress(world, body, made.as_slice());
                let ground = self.grounds.get_mut(&id).expect("it was there");
                ground.land.insert(chunk, made);
            }
        }
    }

    /// The sea of the land where a body is, as an area with water.
    fn sea(&self, world: &World, middle: [f64; 3]) -> Option<Area> {
        self.grounds.keys().find_map(|id| {
            let frame = world.frame(*id);
            let [x, y, z] = frame.seen(middle);
            let top = world.land(*id, |lay, _| lay.water([x, y.min(-0.05), z].into()))??;
            let low = [x, top - SEA_DEPTH, z];
            Some(Area {
                id: *id,
                form: Some(("box".into(), vec![1e4, SEA_DEPTH, 1e4])),
                frame: Frame {
                    at: frame.put(low),
                    ..frame
                },
                gravity: None,
                wind: None,
                liquid: Some(1000.0),
            })
        })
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
            collider.set_restitution(number(tree, id, "body.bounce").unwrap_or(0.0) as f32);
            if let Some(friction) = number(tree, id, "body.friction") {
                collider.set_friction(friction as f32);
            }
        }
    }

    /// Hangs a body on another, or lets it go.
    fn join(&mut self, world: &mut World, id: Id) {
        let old = self.joints.remove(&id);
        let old = old.and_then(|j| Some((j.handle?, j.with)));
        if let Some((handle, _)) = old {
            self.world.remove_impulse_joint(handle);
        }
        let tree = &world.tree;
        let form = match text(tree, id, "joint.form") {
            Some("hinge") => Form::Hinge,
            Some("slider") => Form::Slider,
            Some("ball") => Form::Ball,
            Some("spring") => Form::Spring,
            Some(_) => Form::Fixed,
            None => {
                for name in ["joint.rest", "joint.at"] {
                    world.tree.set(id, name, None);
                }
                return;
            }
        };
        let own = self.bodies.get(&id).filter(|b| b.kind == Kind::Moving);
        let Some(own) = own.map(|b| b.handle) else {
            let line = format!("{} has a joint, but no body that moves", world.called(id));
            world.log(line);
            return;
        };
        // The node that it hangs on, and the body of that.
        let named = tree.get(id, "joint.with");
        let node = match named {
            Some(Value::Node(node)) => Some(*node).filter(|n| tree.has(*n)),
            Some(Value::Text(name)) => {
                let above = std::iter::successors(tree.up(id), |id| tree.up(*id));
                above.into_iter().find_map(|up| tree.find(up, name))
            }
            _ => tree.up(id),
        };
        let with = node.and_then(|node| {
            let above = std::iter::successors(Some(node), |id| tree.up(*id));
            above.into_iter().find(|id| self.bodies.contains_key(id))
        });
        let waits = named.is_some() && node.is_none() || with == Some(id);
        if waits {
            let line = format!("{} has a joint with nothing", world.called(id));
            world.log(line);
        }
        if old.is_some_and(|(_, old)| waits || old != with) {
            // It hung on something else, and where it was from that says nothing here.
            world.tree.set(id, "joint.rest", None);
        }
        let tree = &world.tree;
        let mut joint = Joint {
            handle: None,
            with,
            form,
            frames: [Pose::IDENTITY; 2],
            motor: None,
            asked: [None; 3],
        };
        if waits {
            self.joints.insert(id, joint);
            return;
        }
        let world_frame = Frame {
            at: [0.0; 3],
            ..frame(&Pose::IDENTITY)
        };
        let place = with.map_or(world_frame, |with| Frame {
            scale: 1.0,
            ..world.frame(with)
        });
        // It counts from how the two were at first, also after a save.
        let kept = match tree.get(id, "joint.rest") {
            Some(Value::List(all)) => {
                let all: Vec<f64> = all.iter().filter_map(Value::number).collect();
                <[f64; 6]>::try_from(all).ok()
            }
            _ => None,
        };
        let now = world.frame(id).within(&place);
        let rest = match kept {
            Some([x, y, z, a, b, c]) => Frame {
                at: [x, y, z],
                turn: crate::place::turn([a, b, c]),
                scale: 1.0,
            },
            None => Frame { scale: 1.0, ..now },
        };
        if kept.is_none() {
            let all = rest.at.into_iter().chain(rest.angles());
            let all = Value::List(all.map(Value::Float).collect());
            world.tree.set(id, "joint.rest", Some(all));
        }
        let tree = &world.tree;
        let axis = DVec3::from(three(tree, id, "joint.axis").unwrap_or([0.0, 1.0, 0.0]));
        let axis = axis.try_normalize().unwrap_or(DVec3::Y);
        let axis = Pose::from_rotation(Rotation::from_rotation_arc(Vector::X, vector(axis)));
        joint.frames = [pose(&rest) * axis, axis];
        let limits = [("joint.least", f64::MIN), ("joint.most", f64::MAX)]
            .map(|(name, first)| number(tree, id, name).unwrap_or(first));
        let limited = ["joint.least", "joint.most"]
            .iter()
            .any(|n| tree.get(id, n).is_some());
        let locked = match form {
            Form::Hinge => JointAxesMask::LOCKED_REVOLUTE_AXES,
            Form::Slider => JointAxesMask::LOCKED_PRISMATIC_AXES,
            Form::Ball => JointAxesMask::LOCKED_SPHERICAL_AXES,
            Form::Fixed => JointAxesMask::LOCKED_FIXED_AXES,
            Form::Spring => JointAxesMask::empty(),
        };
        let mut data = GenericJointBuilder::new(locked).contacts_enabled(false);
        match form {
            Form::Hinge if limited => {
                let turns = limits.map(|v| v.clamp(-180.0, 180.0).to_radians() as f32);
                data = data.limits(JointAxis::AngX, turns);
            }
            Form::Slider if limited => {
                let ways = limits.map(|v| v.clamp(-FAR, FAR) as f32);
                data = data.limits(JointAxis::LinX, ways);
            }
            Form::Spring => {
                // Between the two nodes, wherever those are in their bodies.
                let to = node.map_or(DVec3::ZERO, |n| world.frame(n).within(&place).at.into());
                joint.frames = [Pose::from_translation(vector(to)), Pose::IDENTITY];
                let long = (DVec3::from(rest.at) - to).length();
                let long = number(tree, id, "joint.goal").unwrap_or(long).max(0.0);
                let force = number(tree, id, "joint.force").unwrap_or(1000.0);
                let mass = world.masses.get(&id).copied().unwrap_or(1.0);
                // It comes to rest after a few swings.
                let slows = 2.0 * 0.15 * (force * mass).sqrt();
                data = data
                    .coupled_axes(JointAxesMask::LIN_AXES)
                    .motor_position(JointAxis::LinX, long as f32, force as f32, slows as f32)
                    .motor_model(JointAxis::LinX, MotorModel::ForceBased);
            }
            _ => {}
        }
        let data = data
            .local_frame1(joint.frames[0])
            .local_frame2(joint.frames[1]);
        let to = with.map_or(self.ground, |with| self.bodies[&with].handle);
        joint.handle = Some(self.world.insert_impulse_joint(to, own, data));
        for body in [to, own] {
            self.world.bodies[body].set_additional_pgs_iterations(PASSES);
        }
        self.joints.insert(id, joint);
    }

    /// How far a joint is from where it began, in degrees or metres.
    fn at(&self, id: Id, joint: &Joint) -> f64 {
        let of = |handle: RigidBodyHandle| *self.world.bodies[handle].position();
        let to = joint.with.and_then(|w| self.bodies.get(&w));
        let to = of(to.map_or(self.ground, |b| b.handle)) * joint.frames[0];
        let own = of(self.bodies[&id].handle) * joint.frames[1];
        let between = to.inv_mul(&own);
        match joint.form {
            Form::Hinge => {
                let [x, _, _, w] = between.rotation.to_array().map(f64::from);
                let turn = 2.0 * libm::atan2(x, w).to_degrees();
                (turn + 180.0).rem_euclid(360.0) - 180.0
            }
            Form::Slider => f64::from(between.translation.x),
            _ => f64::from(between.translation.length()),
        }
    }

    /// Motors that go to a goal slow down before it.
    fn motors(&mut self, world: &World) {
        let tree = &world.tree;
        let mut again = Vec::new();
        for (id, joint) in &self.joints {
            let Some(handle) = joint.handle else {
                continue;
            };
            let get = |name| number(tree, *id, name);
            let (speed, goal, force) = (get("joint.speed"), get("joint.goal"), get("joint.force"));
            if joint.form == Form::Spring {
                let old = self.world.impulse_joints.get(handle);
                let old = old.and_then(|j| j.data.motor(JointAxis::LinX).copied());
                if let (Some(old), Some(goal)) = (old, goal)
                    && old.target_pos != goal.max(0.0) as f32
                {
                    again.push((handle, JointAxis::LinX, None, goal.max(0.0) as f32, old));
                }
                continue;
            }
            let (axis, unit) = match joint.form {
                Form::Hinge => (JointAxis::AngX, 1f64.to_radians()),
                Form::Slider => (JointAxis::LinX, 1.0),
                _ => continue,
            };
            let wanted = match (goal, speed, force) {
                (None, None, None) => None,
                (Some(goal), ..) => {
                    let mut left = goal - self.at(*id, joint);
                    let free = get("joint.least").is_none() && get("joint.most").is_none();
                    if joint.form == Form::Hinge && free {
                        // The shorter way round.
                        left = (left + 180.0).rem_euclid(360.0) - 180.0;
                    }
                    let most = speed.map_or(f64::MAX, f64::abs);
                    let still = left.abs() * unit < 1e-4;
                    Some(if still {
                        0.0
                    } else {
                        (left * NEARS).clamp(-most, most)
                    })
                }
                // With only a force it holds against what turns it.
                (None, speed, _) => Some(speed.unwrap_or(0.0)),
            };
            let wanted = wanted.map(|speed| {
                let force = force.unwrap_or(f64::from(f32::MAX));
                [(speed * unit) as f32, force as f32]
            });
            // It is kept from its rest only while it has some way to go.
            let at = self.at(*id, joint);
            let slack = if joint.form == Form::Hinge { 0.5 } else { 0.01 };
            let busy = match (goal, speed.unwrap_or(0.0)) {
                (Some(goal), _) => {
                    let left = (goal - at).abs();
                    let left = if joint.form == Form::Hinge {
                        left.min(360.0 - left)
                    } else {
                        left
                    };
                    left > slack
                }
                (None, speed) if speed > 0.0 => get("joint.most").is_none_or(|m| at < m - slack),
                (None, speed) if speed < 0.0 => get("joint.least").is_none_or(|m| at > m + slack),
                _ => false,
            };
            let asked = [goal, speed, force];
            let wakes = busy || asked != joint.asked;
            let same = wanted == joint.motor && !wakes;
            if !same {
                let none = JointMotor::default();
                again.push((handle, axis, Some((*id, wanted, asked, wakes)), 0.0, none));
            }
        }
        for (handle, axis, wanted, length, old) in again {
            let wakes = wanted.is_none_or(|w| w.3);
            let Some(own) = self.world.impulse_joints.get_mut(handle, wakes) else {
                continue;
            };
            match wanted {
                None => {
                    _ = own
                        .data
                        .set_motor(axis, length, 0.0, old.stiffness, old.damping)
                }
                Some((id, None, asked, _)) => {
                    own.data.motor_axes = JointAxesMask::empty();
                    self.joints
                        .entry(id)
                        .and_modify(|j| (j.motor, j.asked) = (None, asked));
                }
                Some((id, Some([speed, force]), asked, _)) => {
                    own.data.set_motor_velocity(axis, speed, 1e4);
                    own.data.set_motor_max_force(axis, force);
                    let motor = Some([speed, force]);
                    self.joints
                        .entry(id)
                        .and_modify(|j| (j.motor, j.asked) = (motor, asked));
                }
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

    /// Gravity, wind and liquids, and who comes and goes.
    fn areas(&mut self, world: &mut World, told: &mut Vec<Message>) {
        let mut woken = false;
        for area in &mut self.areas {
            let frame = world.frame(area.id);
            woken |= frame != area.frame;
            area.frame = frame;
        }
        if woken {
            self.world.wake_up_all(true);
        }
        let everywhere = self.areas.iter().rev().filter(|a| a.form.is_none());
        let gravity = everywhere.clone().find_map(|a| a.gravity);
        let gravity = gravity.unwrap_or(DVec3::Y * -GRAVITY);
        self.world.gravity = vector(gravity);
        let land = self.grounds.keys().any(|id| is_land(&world.tree, *id));
        if self.areas.is_empty() && !land {
            return;
        }
        for (id, body) in &self.bodies {
            let own = &self.world.bodies[body.handle];
            if body.kind == Kind::Fixed || body.lost || own.is_sleeping() {
                continue;
            }
            let middle = own.center_of_mass().to_array().map(f64::from);
            for area in self.areas.iter().filter(|a| a.form.is_some()) {
                let depth = area.depth(middle);
                let key = (area.id, *id);
                let what = if depth >= 0.0 && self.inside.insert(key) {
                    "entered"
                } else if depth < -EDGE && self.inside.remove(&key) {
                    "left"
                } else {
                    continue;
                };
                if self.quiet {
                    continue;
                }
                for (to, node) in [(area.id, *id), (*id, area.id)] {
                    if world.tree.get(to, "script.file").is_some() {
                        told.push(from_engine(to, what, [("node", Value::Node(node))]));
                    }
                }
            }
            if body.kind != Kind::Moving {
                continue;
            }
            // Of those that say the same thing, one with a shape counts before one without, and
            // then the one that was made last.
            let here = |a: &&Area| a.form.is_some() && a.depth(middle) >= 0.0;
            let mut here: Vec<&Area> = self.areas.iter().rev().filter(here).collect();
            here.extend(everywhere.clone());
            let mass = own.mass();
            let mut force = Vector::ZERO;
            let mut torque = Vector::ZERO;
            let mut down = gravity;
            if let Some(other) = here.iter().find_map(|a| a.gravity) {
                force += vector(other - gravity) * (mass * own.gravity_scale());
                down = other;
            }
            let mut wet = 0.0;
            let sea = land.then(|| self.sea(world, middle)).flatten();
            let areas = self.areas.iter().rev().chain(&sea);
            let liquids: Vec<Liquid> = areas.filter_map(Liquid::of).collect();
            if !liquids.is_empty() {
                let (f, t, w) = floats(&self.world, body, &liquids, down);
                force += f;
                torque += t;
                wet = w;
            }
            if let Some(wind) = here.iter().find_map(|a| a.wind) {
                // Half of the weight of air, for each square metre that it blows against.
                let by = vector(wind) - own.linvel();
                let wide = libm::cbrtf(body.volume).powi(2) * (1.0 - wet);
                let most = mass / STEP / 2.0;
                force += by * (0.6 * wide * by.length()).min(most);
            }
            let own = &mut self.world.bodies[body.handle];
            own.add_force(force, false);
            own.add_torque(torque, false);
        }
    }

    /// Writes where all that moved is now.
    fn write(&mut self, world: &mut World) {
        let mut moved: Vec<(usize, Id, bool)> = Vec::new();
        for (id, body) in &mut self.bodies {
            if body.kind != Kind::Moving || body.lost {
                continue;
            }
            let awake = !self.world.bodies[body.handle].is_sleeping();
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

    /// Where joints are, and which have broken.
    fn read_joints(&mut self, world: &mut World, told: &mut Vec<Message>) {
        let mut broken = Vec::new();
        for (id, joint) in &self.joints {
            let Some(own) = joint.handle.and_then(|h| self.world.impulse_joints.get(h)) else {
                continue;
            };
            let force = Vector::new(own.impulses[0], own.impulses[1], own.impulses[2]).length();
            // Rapier divides a step, and keeps what the last part of it took.
            let parts = self.world.integration_parameters.num_solver_iterations;
            let force = f64::from(force / STEP * parts as f32);
            if number(&world.tree, *id, "joint.breaks").is_some_and(|most| force > most) {
                broken.push((*id, joint.with, force));
            }
            if matches!(joint.form, Form::Hinge | Form::Slider | Form::Spring) {
                let at = (self.at(*id, joint) * 1e4).round() / 1e4;
                world.tree.set(*id, "joint.at", Some(Value::Float(at)));
            }
        }
        for (id, with, force) in broken {
            if let Some(handle) = self.joints.remove(&id).and_then(|j| j.handle) {
                self.world.remove_impulse_joint(handle);
            }
            for name in ["joint.form", "joint.rest", "joint.at"] {
                world.tree.set(id, name, None);
            }
            if world.tree.get(id, "script.file").is_some() {
                let with = with.map_or(Value::Null, Value::Node);
                let with = [("with", with), ("force", Value::Float(force))];
                told.push(from_engine(id, "broke", with));
            }
        }
    }

    /// Tells those that have begun to touch, once they feel it.
    fn hits(&mut self, told: &mut Vec<Message>) {
        let mut now: BTreeMap<(Id, Id), (f32, Option<Vector>)> = BTreeMap::new();
        for pair in self.world.contact_pairs() {
            let of = |c: ColliderHandle| Id(self.world.colliders[c].user_data as u32);
            let (a, b) = (of(pair.collider1), of(pair.collider2));
            let key = (a.min(b), a.max(b));
            let hears = |id: &Id| self.bodies.get(id).is_some_and(|b| b.script);
            if !pair.has_any_active_contact() || !(hears(&a) || hears(&b)) {
                continue;
            }
            let all = now.entry(key).or_default();
            all.0 += pair.total_impulse_magnitude();
            if all.1.is_none()
                && let Some((manifold, contact)) = pair.find_deepest_contact()
            {
                let own = &self.world.colliders[pair.collider1];
                let part = manifold.subshape_pos1().copied().unwrap_or(Pose::IDENTITY);
                let at = (*own.position() * part).transform_point(contact.local_p1);
                all.1 = Some(at);
            }
        }
        self.touching.retain(|key, _| now.contains_key(key));
        for (key, (impulse, at)) in now {
            let known = self.touching.entry(key).or_insert(self.quiet);
            if *known {
                continue;
            }
            let mass = |id: &Id| {
                let body = self.bodies.get(id).filter(|b| b.kind == Kind::Moving);
                body.map_or(f32::MAX, |b| self.world.bodies[b.handle].mass())
            };
            let hard = impulse / mass(&key.0).min(mass(&key.1));
            if hard < HIT {
                continue;
            }
            *known = true;
            let at = at.unwrap_or_default().to_array().map(f64::from);
            for (to, with) in [key, (key.1, key.0)] {
                if self.bodies.get(&to).is_some_and(|b| b.script) {
                    let with = [
                        ("with", Value::Node(with)),
                        ("at", at.into()),
                        ("how_hard", Value::Float(f64::from(hard))),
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

/// An area with something to float in.
struct Liquid<'a> {
    area: &'a Area,
    /// Of a cubic metre.
    weight: f32,
    /// Where up is in it.
    up: Vector,
}

impl<'a> Liquid<'a> {
    fn of(area: &'a Area) -> Option<Self> {
        let up = matrix(&area.frame).y_axis.as_vec3();
        Some(Self {
            area,
            weight: area.liquid? as f32,
            up: Vector::from_array(up.to_array()),
        })
    }
}

/// What a liquid does to a body: it lifts what is in it by its size, and holds it back. Gives the
/// force, the torque and how much of the body is wet. The first liquid that a lump is in counts.
fn floats(
    world: &PhysicsWorld,
    body: &Body,
    liquids: &[Liquid],
    down: DVec3,
) -> (Vector, Vector, f32) {
    let own = &world.bodies[body.handle];
    let (middle, mass) = (own.center_of_mass(), own.mass());
    let (mut force, mut torque, mut wet) = (Vector::ZERO, Vector::ZERO, 0.0);
    for Piece {
        collider, lumps, ..
    } in &body.solids
    {
        let at = *world.colliders[*collider].position();
        for lump in lumps {
            let place = at.transform_point(Vector::from_array(lump.at.to_array()));
            let far = place.to_array().map(f64::from);
            let there = liquids.iter().find_map(|l| {
                let half = at.inverse_transform_vector(l.up).abs().to_array();
                let half: f32 = (0..3).map(|i| half[i] * lump.half[i]).sum();
                let part = l.area.depth(far) as f32 / (half * 2.0).max(1e-4) + 0.5;
                (part > 0.0).then_some((l, part.min(1.0)))
            });
            let Some((liquid, part)) = there else {
                continue;
            };
            let heavy = lump.volume * part * liquid.weight;
            let flows = vector(liquid.area.wind.unwrap_or(DVec3::ZERO));
            let speed = own.velocity_at_point(place) - flows;
            let size = (lump.volume).max(1e-9);
            let slows = heavy * (1.0 + 0.5 * speed.length() / libm::cbrtf(size));
            // Never more than would stop it, or it would shake.
            let most = mass * lump.volume / body.volume.max(1e-9) / STEP / 4.0;
            let push = vector(-down) * heavy - speed * slows.min(most);
            force += push;
            torque += (place - middle).cross(push);
            wet += lump.volume * part;
        }
    }
    (force, torque, (wet / body.volume.max(1e-9)).min(1.0))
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
        all.merge(&world.colliders[*collider].compute_aabb());
    }
    all
}

fn of_chunk(chunk: Corner) -> [Corner; 2] {
    [chunk, chunk.map(|v| v + 1)].map(|c| c.map(|v| v << CHUNK))
}

/// The chunks that a box in voxels touches.
fn chunks([low, high]: [Corner; 2]) -> impl Iterator<Item = Corner> {
    let side = move |a: usize| (low[a] >> CHUNK)..((high[a] + (1 << CHUNK) - 1) >> CHUNK);
    side(0).flat_map(move |x| side(1).flat_map(move |y| side(2).map(move |z| [x, y, z])))
}

/// The first that a ray meets of the land of a node, and what a script pays for it.
fn over_land(world: &World, id: Id, (from, along, far): Ray3) -> (Option<Hit>, usize) {
    let frame = world.frame(id);
    let end: [f64; 3] = std::array::from_fn(|i| from[i] + along[i] * far);
    let start = DVec3::from(frame.seen(from));
    let way = DVec3::from(frame.seen(end)) - start;
    let (long, along) = (way.length(), way.normalize_or_zero());
    let found = world.land(id, |lay, dug| lay.ray((start, along, long), dug));
    let Some((hit, columns)) = found else {
        return (None, 0);
    };
    let hit = hit.map(|(there, face)| {
        let inside = start + along * there - face * 0.05;
        let [a, b] = [DVec3::ZERO, face].map(|v| DVec3::from(frame.put(v.to_array())));
        Hit {
            node: id,
            far: there * far / long.max(1e-9),
            face: (b - a).normalize_or_zero().to_array(),
            block: world.material_at(id, inside.to_array()).ok().flatten(),
        }
    });
    (hit, world.asks(id, columns))
}

/// Where a ray, in voxels, comes into a part of a block between two shares of its way, and where that
/// side looks. `face` is for one that is inside from the beginning.
fn part(
    (level, low): (u8, Corner),
    slant: Option<[i8; 3]>,
    (start, way, [mut enters, mut leaves]): (DVec3, DVec3, [f64; 2]),
    mut face: DVec3,
) -> Option<(f64, DVec3)> {
    let wide = f64::from(1u32 << level);
    let low = DVec3::from(low.map(f64::from));
    // It is within all of these planes: how far out it begins, and how fast it goes out.
    let mut within = |out: DVec3, on: DVec3| {
        let (far, goes) = ((start - on).dot(out), way.dot(out));
        if goes.abs() < 1e-12 {
            return far <= 0.0;
        }
        let there = -far / goes;
        if goes > 0.0 {
            leaves = leaves.min(there);
        } else if there > enters {
            (enters, face) = (there, out);
        }
        true
    };
    let sides = DVec3::AXES
        .into_iter()
        .all(|a| within(-a, low) && within(a, low + wide));
    let cut = slant.is_none_or(|out| {
        let out = DVec3::from(out.map(f64::from)).normalize();
        within(out, low + wide / 2.0)
    });
    (sides && cut && enters < leaves).then_some((enters, face))
}

/// Goes from cell to cell through the blocks of a node, to the first that is solid.
pub(crate) fn through(world: &World, id: Id, (from, along, far): Ray3) -> (Option<Hit>, usize) {
    let Some(field) = world.fields.get(&id) else {
        return (None, 0);
    };
    let frame = world.frame(id);
    let size = number(&world.tree, id, "cells.size").unwrap_or(1.0) * VOXELS;
    let bounds = field.state.grid.bounds();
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
        let block = field.state.at(&world.blocks, voxel);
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
                return Some((number, now, face));
            }
            // Not all of its cell is full: what is met is one of its parts.
            let low = cell.map(|v| (v as f64 * size).floor() as i32);
            let bounds = [low, low.map(|v| v + (size as i32).max(1))];
            let mut first: Option<(f64, DVec3)> = None;
            world.blocks.leaves(number, place, bounds, &mut |n, leaf| {
                steps += 1;
                let shown = world.blocks.shown(n).filter(|s| s.solid);
                let ray = (start * size, way * size, [now, ends[a].min(leaves)]);
                let found = shown.and_then(|s| part(leaf, s.slant, ray, face));
                if let Some(hit) = found.filter(|h| first.is_none_or(|f| h.0 < f.0)) {
                    first = Some(hit);
                }
            });
            first.map(|(at, face)| (number, at, face))
        });
        if let Some((number, now, face)) = met {
            let [a, b] = [DVec3::ZERO, face].map(|v| DVec3::from(frame.put(v.to_array())));
            let hit = Hit {
                node: id,
                far: now * far,
                face: (b - a).normalize_or_zero().to_array(),
                block: Some(world.blocks.named(number).0.to_owned()),
            };
            return (Some(hit), steps);
        }
        now = ends[a];
        cell[a] += if way[a] > 0.0 { 1 } else { -1 };
        side = Some(a);
    }
    (None, steps)
}
