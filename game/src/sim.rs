//! Marbles that roll and bump into each other, by Rapier. Not by Holodeck's simulation as
//! elsewhere: that one looks for contacts between steps, after which Rapier's checks fail
//! when a touching marble comes or goes.

use std::collections::{BTreeMap, HashMap};

use crate::soil::Chunk;
use glam::{Quat, Vec3};
use rapier3d::{
    math::{Pose, Vector},
    parry::query::ShapeCastOptions,
    prelude::*,
};

/// Seconds.
pub const STEP: f32 = 1.0 / 60.0;
/// Of a marble, in metres.
pub const RADIUS: f32 = 0.6;
/// More than on Earth, or marbles of this size would seem slow.
const GRAVITY: f32 = 18.0;
/// A marble stands on what is this near below it.
const NEAR: f32 = 0.12;

/// A change of speed at once, in metres per second, that is a knock. Rolling over the edges of
/// the course's triangles gives less.
const KNOCK: f32 = 1.5;
/// The same between two marbles.
const CLACK: f32 = 0.6;
/// Seconds after a knock in which a marble gives no other, as one can take several steps.
const CALM: f32 = 0.09;

/// A marble or a gate. No number is used twice.
pub type Id = u32;

#[derive(Clone, Copy, Debug)]
pub struct Marble {
    pub place: Vec3,
    pub turn: Quat,
    pub speed: Vec3,
    /// On something.
    pub stands: bool,
    before: (Vec3, Quat),
    calm: f32,
}

/// A marble hit something.
#[derive(Clone, Copy, Debug)]
pub struct Knock {
    pub marble: Id,
    /// The other marble, if it was one.
    pub other: Option<Id>,
    pub place: Vec3,
    /// How the speed of the marble changed.
    pub by: Vec3,
}

impl Marble {
    /// Where it is between the last two steps, by a part from 0 to 1.
    pub fn between(&self, part: f32) -> (Vec3, Quat) {
        let (place, turn) = self.before;
        (place.lerp(self.place, part), turn.slerp(self.turn, part))
    }
}

pub struct Sim {
    world: PhysicsWorld,
    marbles: BTreeMap<Id, (RigidBodyHandle, Marble)>,
    gates: BTreeMap<Id, RigidBodyHandle>,
    soil: HashMap<Chunk, ColliderHandle>,
    next: Id,
    /// Of the last step.
    pub knocks: Vec<Knock>,
}

fn vector(v: Vec3) -> Vector {
    Vector::from_array(v.to_array())
}

/// Something solid to roll on. None without triangles.
pub fn surface(triangles: &[[[f32; 3]; 3]]) -> Option<ColliderBuilder> {
    if triangles.is_empty() {
        return None;
    }
    let points = triangles.iter().flatten().map(|p| Vector::from_array(*p));
    let count = 3 * triangles.len() as u32;
    let sides = (0..count).step_by(3).map(|i| [i, i + 1, i + 2]);
    // Without the edges between triangles, marbles roll as over one surface.
    let flags = TriMeshFlags::FIX_INTERNAL_EDGES | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
    let surface = ColliderBuilder::trimesh_with_flags(points.collect(), sides.collect(), flags);
    Some(surface.ok()?.friction(1.0).restitution(0.0))
}

impl Sim {
    /// With nothing solid if there are no triangles.
    pub fn new(course: &[[[f32; 3]; 3]]) -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = STEP;
        world.gravity = Vector::Y * -GRAVITY;
        if let Some(surface) = surface(course) {
            world.insert(RigidBodyBuilder::fixed(), surface);
        }
        Self {
            soil: HashMap::new(),
            world,
            marbles: BTreeMap::new(),
            gates: BTreeMap::new(),
            next: 0,
            knocks: Vec::new(),
        }
    }

    fn id(&mut self) -> Id {
        self.next += 1;
        self.next
    }

    /// Make a chunk of the land solid.
    pub fn lay(&mut self, chunk: Chunk, solid: Option<ColliderBuilder>) {
        self.lift(chunk);
        if let Some(solid) = solid {
            let handle = self.world.insert_collider(solid, None);
            self.soil.insert(chunk, handle);
        }
    }

    pub fn lift(&mut self, chunk: Chunk) {
        if let Some(handle) = self.soil.remove(&chunk) {
            self.world.remove_collider(handle);
        }
    }

    /// Keep a marble where it is, or let it go on as it was.
    pub fn hold(&mut self, id: Id, held: bool) {
        if let Some((handle, _)) = self.marbles.get(&id) {
            let body = &mut self.world.bodies[*handle];
            if body.is_enabled() == held {
                body.set_enabled(!held);
            }
        }
    }

    /// What is straight below a place, and which way it faces.
    pub fn under(&self, place: Vec3) -> Option<(Vec3, Vec3)> {
        let ray = Ray::new(vector(place), -Vector::Y);
        let filter = QueryFilter::only_fixed();
        let (_, hit) = self
            .world
            .cast_ray_and_get_normal(&ray, 80.0, true, filter)?;
        let normal = Vec3::from_array(hit.normal.to_array());
        Some((place - Vec3::Y * hit.time_of_impact, normal))
    }

    /// Something solid that stays, by its middle and half of its sides.
    pub fn gate(&mut self, middle: Vec3, half: Vec3) -> Id {
        let body = RigidBodyBuilder::fixed().translation(vector(middle));
        let shape = ColliderBuilder::cuboid(half.x, half.y, half.z);
        let (handle, _) = self.world.insert(body, shape);
        let id = self.id();
        self.gates.insert(id, handle);
        id
    }

    /// Put a marble with its middle at a place. Heavier ones, in kilograms per cubic metre,
    /// push others away.
    pub fn marble(&mut self, place: Vec3, density: f32) -> Id {
        let body = RigidBodyBuilder::dynamic()
            .translation(vector(place))
            .angular_damping(0.2)
            .ccd_enabled(true)
            .can_sleep(false);
        // The mean of two counts: marbles bounce off each other more than off the course.
        let shape = ColliderBuilder::ball(RADIUS)
            .density(density)
            .friction(1.0)
            .restitution(0.6);
        let (handle, _) = self.world.insert(body, shape);
        let marble = Marble {
            place,
            turn: Quat::IDENTITY,
            speed: Vec3::ZERO,
            stands: false,
            before: (place, Quat::IDENTITY),
            calm: 0.0,
        };
        let id = self.id();
        self.marbles.insert(id, (handle, marble));
        id
    }

    /// Take a marble or a gate away.
    pub fn remove(&mut self, id: Id) {
        let marble = self.marbles.remove(&id).map(|(handle, _)| handle);
        if let Some(handle) = marble.or_else(|| self.gates.remove(&id)) {
            self.world.remove_body(handle);
        }
    }

    pub fn get(&self, id: Id) -> Option<&Marble> {
        self.marbles.get(&id).map(|(_, marble)| marble)
    }

    /// One step, with a push for each marble in metres per second in a second.
    pub fn step(&mut self, pushes: &[(Id, Vec3)]) {
        for (handle, _) in self.marbles.values() {
            self.world.bodies[*handle].reset_forces(true);
        }
        for (id, push) in pushes {
            if let Some((handle, _)) = self.marbles.get(id) {
                let body = &mut self.world.bodies[*handle];
                let force = vector(*push) * body.mass();
                body.add_force(force, true);
            }
        }
        self.world.step();

        let ball = Ball::new(0.9 * RADIUS);
        // What changed the speeds, other than gravity and the pushes.
        let mut jolts: Vec<(Id, Vec3, Vec3)> = Vec::new();
        let options = ShapeCastOptions::with_max_time_of_impact(0.1 * RADIUS + NEAR);
        for (id, (handle, marble)) in &mut self.marbles {
            let body = &self.world.bodies[*handle];
            let from = Pose::from_translation(body.translation());
            let others = QueryFilter::default().exclude_rigid_body(*handle);
            let under = self
                .world
                .cast_shape(&from, -Vector::Y, &ball, options, others);
            let place = Vec3::from_array(body.translation().to_array());
            let speed = Vec3::from_array(body.linvel().to_array());
            let push = pushes
                .iter()
                .find(|(i, _)| i == id)
                .map_or(Vec3::ZERO, |p| p.1);
            jolts.push((
                *id,
                place,
                speed - marble.speed - (push - Vec3::Y * GRAVITY) * STEP,
            ));
            *marble = Marble {
                place,
                turn: Quat::from_array(body.rotation().to_array()),
                speed,
                stands: under.is_some(),
                before: (marble.place, marble.turn),
                calm: (marble.calm - STEP).max(0.0),
            };
        }
        self.listen(&jolts);
    }

    /// Find who knocked against what, by where the marbles are and how their speeds changed.
    fn listen(&mut self, jolts: &[(Id, Vec3, Vec3)]) {
        self.knocks.clear();
        for (i, (marble, place, by)) in jolts.iter().enumerate() {
            // Two marbles are pushed apart along the line between them.
            let touching = jolts.iter().enumerate().find(|(_, (_, other, theirs))| {
                let line = *place - *other;
                let apart = line.normalize_or_zero();
                let near = (0.01..2.0 * RADIUS + NEAR).contains(&line.length());
                near && by.dot(apart) > CLACK && theirs.dot(apart) < 0.0
            });
            let (other, at) = match touching {
                // The other one tells of it.
                Some((j, _)) if j < i => continue,
                Some((_, (other, at, _))) => (Some(*other), (*place + *at) / 2.0),
                None => (None, *place - by.normalize_or_zero() * RADIUS),
            };
            let calm = &mut self.marbles.get_mut(marble).expect("it moved").1.calm;
            if other.is_none() && by.length() < KNOCK || *calm > 0.0 {
                continue;
            }
            *calm = CALM;
            if let Some((_, other)) = other.and_then(|id| self.marbles.get_mut(&id)) {
                other.calm = CALM;
            }
            self.knocks.push(Knock {
                marble: *marble,
                other,
                place: at,
                by: *by,
            });
        }
    }
}
