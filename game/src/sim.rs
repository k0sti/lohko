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
pub const GRAVITY: f32 = 18.0;
/// Of the ship: what its parts and their numbers are made for.
const CALM_GRAVITY: f32 = 9.81;
/// Newtons for each metre per second, and for each square metre per second squared, that a block
/// of the hull that is all under water is held back by: aside and along.
const SLOW: [f32; 2] = [90.0, 8.0];
const HOLDS: [f32; 2] = [70.0, 6.0];
/// The same up and down for a block that is in the water at all, by its lift in kilograms.
const BOBS: f32 = 2.2;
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
    /// The speed of the ship under it, if it stands on that.
    pub aboard: Option<Vec3>,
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

/// A ship as the physics sees it, in its own metres. Boxes are their middles and halves.
#[derive(Clone, Debug, Default)]
pub struct Build {
    pub solid: Vec<(Vec3, Vec3)>,
    /// With kilograms.
    pub weights: Vec<(Vec3, Vec3, f32)>,
    /// With the kilograms that they carry when they are all under water.
    pub floats: Vec<(Vec3, Vec3, f32)>,
}

/// A push on the ship: where, and in newtons, both its own.
#[derive(Clone, Copy, Debug)]
pub struct Thrust {
    pub place: Vec3,
    pub push: Vec3,
    /// It does nothing out of the water.
    pub in_water: bool,
}

/// Where the ship is.
#[derive(Clone, Copy, Debug)]
pub struct Ride {
    pub place: Vec3,
    pub turn: Quat,
    pub speed: Vec3,
    /// Around each axis.
    pub spin: Vec3,
    before: (Vec3, Quat),
}

impl Ride {
    /// From the ship's own metres to the world, and back.
    pub fn out(&self, own: Vec3) -> Vec3 {
        self.place + self.turn * own
    }

    pub fn own(&self, place: Vec3) -> Vec3 {
        self.turn.inverse() * (place - self.place)
    }

    /// Where it is between the last two steps, by a part from 0 to 1.
    pub fn between(&self, part: f32) -> (Vec3, Quat) {
        let (place, turn) = self.before;
        (place.lerp(self.place, part), turn.slerp(self.turn, part))
    }
}

struct Craft {
    /// Its thrusters hold it level, and the air slows it.
    flies: bool,
    handle: RigidBodyHandle,
    ride: Ride,
    floats: Vec<(Vec3, Vec3, f32)>,
}

pub struct Sim {
    craft: Option<Craft>,
    /// Height of the water, if there is any.
    pub sea: Option<f32>,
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
            craft: None,
            sea: None,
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
        // The ship is as good as ground.
        let ship = self.craft.as_ref().map(|c| c.handle);
        let is_floor = |_: ColliderHandle, collider: &Collider| {
            let body = collider.parent();
            body.is_none_or(|b| Some(b) == ship || self.world.bodies[b].is_fixed())
        };
        let filter = QueryFilter::default().predicate(&is_floor);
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
            aboard: None,
            before: (place, Quat::IDENTITY),
            calm: 0.0,
        };
        let id = self.id();
        self.marbles.insert(id, (handle, marble));
        id
    }

    /// Give a marble a speed at once.
    pub fn send(&mut self, id: Id, speed: Vec3) {
        if let Some((handle, marble)) = self.marbles.get_mut(&id) {
            self.world.bodies[*handle].set_linvel(vector(speed), true);
            marble.speed = speed;
        }
    }

    /// Put the ship in the water, instead of the one that was there.
    pub fn launch(&mut self, build: Build, place: Vec3, turn: Quat) {
        if let Some(old) = self.craft.take() {
            self.world.remove_body(old.handle);
        }
        let mass = (build.weights.iter())
            .map(|(middle, half, weight)| {
                let density = weight / (8.0 * half.x * half.y * half.z);
                MassProperties::from_cuboid(density, vector(*half))
                    .transform_by(&Pose::from_translation(vector(*middle)))
            })
            .sum::<MassProperties>();
        let pose = Pose::from_parts(vector(place), Rotation::from_array(turn.to_array()));
        let body = RigidBodyBuilder::dynamic()
            .pose(pose)
            .additional_mass_properties(mass)
            .gravity_scale(CALM_GRAVITY / GRAVITY)
            .can_sleep(false);
        let handle = self.world.insert_body(body);
        for (middle, half) in build.solid {
            let shape = ColliderBuilder::cuboid(half.x, half.y, half.z)
                .translation(vector(middle))
                .density(0.0)
                .friction(1.0)
                .restitution(0.0);
            self.world.insert_collider(shape, Some(handle));
        }
        self.craft = Some(Craft {
            flies: false,
            handle,
            ride: Ride {
                place,
                turn,
                speed: Vec3::ZERO,
                spin: Vec3::ZERO,
                before: (place, turn),
            },
            floats: build.floats,
        });
    }

    /// The ship was changed: the same place and speed, with other parts.
    pub fn refit(&mut self, build: Build) {
        let Some(ride) = self.ride().copied() else {
            return;
        };
        self.launch(build, ride.place, ride.turn);
        if let Some(craft) = &mut self.craft {
            let body = &mut self.world.bodies[craft.handle];
            body.set_linvel(vector(ride.speed), true);
            body.set_angvel(vector(ride.spin), true);
            craft.ride = ride;
        }
    }

    pub fn fly(&mut self, flies: bool) {
        if let Some(craft) = &mut self.craft {
            craft.flies = flies;
        }
    }

    /// Make a marble weigh so many kilograms.
    pub fn weigh(&mut self, id: Id, kilograms: f32) {
        if let Some((handle, _)) = self.marbles.get(&id) {
            for collider in self.world.bodies[*handle].colliders().to_vec() {
                self.world.colliders[collider].set_mass(kilograms);
            }
        }
    }

    pub fn ride(&self) -> Option<&Ride> {
        self.craft.as_ref().map(|c| &c.ride)
    }

    /// What water and propellers do to the ship.
    fn push_ship(&mut self, thrusts: &[Thrust]) {
        let Some(craft) = &self.craft else { return };
        let ride = craft.ride;
        let body = &mut self.world.bodies[craft.handle];
        body.reset_forces(true);
        body.reset_torques(true);
        let sea = self.sea.unwrap_or(f32::MIN);
        for thrust in thrusts {
            let at = ride.out(thrust.place);
            if !thrust.in_water || at.y < sea {
                body.add_force_at_point(vector(ride.turn * thrust.push), vector(at), true);
            }
        }
        if craft.flies {
            // Upright again, as heavy as it is, without swinging.
            let up = ride.turn * Vec3::Y;
            let mass = body.mass() * craft.floats.len().max(1) as f32 / 8.0;
            let lean = up.cross(Vec3::Y) * 12.0 - ride.spin * Vec3::new(5.0, 1.2, 5.0);
            body.add_torque(vector(lean * mass), true);
            let slow = -(ride.speed * Vec3::new(1.0, 0.0, 1.0)) * body.mass() * 0.12;
            body.add_force(vector(slow), true);
        }
        for (middle, half, lift) in &craft.floats {
            let at = ride.out(*middle);
            let wet = ((sea - at.y) / (2.0 * half.y) + 0.5).clamp(0.0, 1.0);
            if wet == 0.0 {
                continue;
            }
            let speed = body.velocity_at_point(vector(at));
            let speed = ride.turn.inverse() * Vec3::from_array(speed.to_array());
            let hold = |v: f32, by: usize| -(SLOW[by] + HOLDS[by] * v.abs()) * v * wet;
            let touches = (wet * 20.0).min(1.0);
            let push = Vec3::new(
                hold(speed.x, 0),
                -BOBS * lift * speed.y * touches,
                hold(speed.z, 1),
            );
            let force = ride.turn * push + Vec3::Y * wet * *lift * CALM_GRAVITY;
            body.add_force_at_point(vector(force), vector(at), true);
        }
    }

    /// Kilograms.
    pub fn weight(&self, id: Id) -> f32 {
        let marble = self.marbles.get(&id);
        marble.map_or(0.0, |(handle, _)| self.world.bodies[*handle].mass())
    }

    /// Set a marble down somewhere else, to try something there.
    #[cfg(test)]
    pub fn put(&mut self, id: Id, place: Vec3) {
        if let Some((handle, _)) = self.marbles.get(&id) {
            let body = &mut self.world.bodies[*handle];
            body.set_translation(vector(place), true);
            body.set_linvel(vector(Vec3::ZERO), true);
            body.set_angvel(vector(Vec3::ZERO), true);
        }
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

    /// One step, with a push for each marble in metres per second in a second, and pushes on the
    /// ship.
    pub fn step(&mut self, pushes: &[(Id, Vec3)], thrusts: &[Thrust]) {
        self.push_ship(thrusts);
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
        let vec = |v: Vector| Vec3::from_array(v.to_array());
        if let Some(Craft { handle, ride, .. }) = &mut self.craft {
            let body = &self.world.bodies[*handle];
            *ride = Ride {
                place: vec(body.translation()),
                turn: Quat::from_array(body.rotation().to_array()),
                speed: vec(body.linvel()),
                spin: vec(body.angvel()),
                before: (ride.place, ride.turn),
            };
        }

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
            let aboard = under.and_then(|(collider, _)| {
                let ship = self.craft.as_ref()?.handle;
                let on = self.world.colliders[collider].parent() == Some(ship);
                let below = body.translation() - Vector::Y * RADIUS;
                on.then(|| vec(self.world.bodies[ship].velocity_at_point(below)))
            });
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
                aboard,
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
