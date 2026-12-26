//! The system of the simulation that owns all bodies, and how a walker moves.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use holodeck_sim::{
    BodyState, EntityId, StateHasher, System, WorldApi,
    rapier3d::{
        math::{Pose, Rotation, Vector},
        parry::query::ShapeCastOptions,
        prelude::*,
    },
};

use crate::{EYE, Shape};

/// Bodies in a liquid, and the height of its surface.
pub type Wet = Rc<RefCell<BTreeMap<EntityId, f32>>>;

/// The engine's name until 2026-12-26. It is part of the hash of a state, so another one would
/// make that differ from all that was written down.
pub const NAME: &str = "atom";

/// Of the walker's body, a capsule: its radius, and half of the way between the middles
/// of its ends. The eyes are a little below its top.
const RADIUS: f32 = 0.3;
const HALF: f32 = 0.6;
/// From the feet to the middle.
const MIDDLE: f32 = HALF + RADIUS;
const _: () = assert!(EYE < 2.0 * MIDDLE as f64);
/// In kilograms.
const WALKER: f32 = 80.0;
/// Metres per second up, enough for a jump of about 1.2 m.
const JUMP: f32 = 4.9;
/// The fastest that a walker goes up a slope.
const CLIMB: f32 = 4.0;
/// How much of a direction out of the ground must be up to stand on it: up to a slope of
/// 1.6 metres up for one ahead.
const LEVEL: f32 = 0.53;
/// Feet follow ground that falls away by less than this, instead of falling.
const STEP: f32 = 0.4;
/// Metres per second in a second: how quickly a walker gets going and stops, on the
/// ground and in the air.
const GRIP: f32 = 40.0;
const AIR: f32 = 12.0;
/// How deep the feet of a swimmer are.
const SWIM: f32 = 1.1;
/// Share of the speed lost each second by what is all in a liquid. Things sink at 9.81 over
/// this many metres per second.
const DRAG: f32 = 4.0;

/// A body to make. Positions are from the origin.
pub enum Order {
    /// Triangles from a corner at `at`.
    Surface {
        triangles: Vec<[[f32; 3]; 3]>,
        at: [f32; 3],
    },
    Loose {
        shape: Rc<Shape>,
        at: [f32; 3],
        turn: [f32; 4],
        speed: [f32; 3],
        spin: [f32; 3],
    },
    /// On the ground near these feet.
    Walker { feet: [f32; 3] },
    /// Just as before.
    Moved(Walker, State),
}

#[derive(Clone, Copy)]
pub struct State {
    /// After the step before the last, and after the last.
    poses: [Pose; 2],
    speed: Vector,
    spin: Vector,
    /// Farthest that the body reaches from its middle.
    reach: f32,
}

impl State {
    fn new(state: &BodyState, reach: f32) -> Self {
        Self {
            poses: [state.pose; 2],
            speed: state.linear_velocity,
            spin: state.angular_velocity,
            reach,
        }
    }

    fn moved(mut self, by: [f32; 3]) -> Self {
        for pose in &mut self.poses {
            pose.translation += Vector::from_array(by);
        }
        self
    }

    /// To make it again elsewhere.
    pub fn order(&self, shape: Rc<Shape>, by: [f32; 3]) -> Order {
        let State {
            poses, speed, spin, ..
        } = self.moved(by);
        Order::Loose {
            shape,
            at: poses[1].translation.to_array(),
            turn: poses[1].rotation.to_array(),
            speed: speed.to_array(),
            spin: spin.to_array(),
        }
    }

    /// Between the last two steps.
    fn between(&self, part: f32) -> ([f32; 3], [f32; 4]) {
        let [a, b] = self.poses.map(|p| p.translation.to_array());
        let at = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * part);
        let [a, mut b] = self.poses.map(|p| p.rotation.to_array());
        // The same turn has two quaternions: take the nearer one.
        if (0..4).map(|i| a[i] * b[i]).sum::<f32>() < 0.0 {
            b = b.map(|v| -v);
        }
        let turn = [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * part);
        let length = turn.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        (at, turn.map(|v| v / length))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Walker {
    id: EntityId,
    /// On something level enough.
    stands: bool,
    /// Going up from a jump, so what is under the feet doesn't hold it.
    jumps: bool,
}

pub struct Bodies {
    order: Rc<RefCell<Option<Order>>>,
    /// All but the ground.
    states: BTreeMap<EntityId, State>,
    walker: Option<Walker>,
    wet: Wet,
}

impl Bodies {
    pub fn new(order: Rc<RefCell<Option<Order>>>, wet: Wet) -> Self {
        Self {
            order,
            wet,
            states: BTreeMap::new(),
            walker: None,
        }
    }

    pub fn state(&self, id: EntityId) -> Option<&State> {
        self.states.get(&id)
    }

    pub fn place(&self, id: EntityId) -> Option<[f32; 3]> {
        Some(self.states.get(&id)?.poses[1].translation.to_array())
    }

    pub fn pose(&self, id: EntityId, part: f32) -> Option<([f32; 3], [f32; 4])> {
        Some(self.states.get(&id)?.between(part))
    }

    pub fn feet(&self, id: EntityId, part: f32) -> Option<[f32; 3]> {
        let ([x, y, z], _) = self.pose(id, part)?;
        Some([x, y - MIDDLE, z])
    }

    pub fn stands(&self) -> bool {
        self.walker.is_some_and(|w| w.stands)
    }

    /// To make the walker again elsewhere.
    pub fn walker(&self, by: [f32; 3]) -> Option<Order> {
        let walker = self.walker?;
        Some(Order::Moved(walker, self.states[&walker.id].moved(by)))
    }

    /// Place, speed and reach of each body.
    pub fn all(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3], f32)> {
        let states = self.states.values();
        states.map(|s| {
            (
                s.poses[1].translation.to_array(),
                s.speed.to_array(),
                s.reach,
            )
        })
    }

    /// The same of those that move. The ground around others is solid already.
    pub fn moving(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3], f32)> {
        self.all().filter(|(_, speed, _)| *speed != [0.0; 3])
    }

    /// Where each moving body's lowest point may be. A walker's are the feet.
    pub fn lowest(&self) -> impl Iterator<Item = (EntityId, [f32; 3])> {
        let moving = self.states.iter().filter(|(_, s)| s.speed != Vector::ZERO);
        moving.map(|(&id, s)| {
            let [x, y, z] = s.poses[1].translation.to_array();
            (id, [x, y - s.reach, z])
        })
    }

    /// Liquids slow what is in them.
    fn slow(&self, api: &mut WorldApi<'_>) {
        let walker = self.walker.map(|w| w.id);
        for (&id, &top) in self
            .wet
            .borrow()
            .iter()
            .filter(|(id, _)| Some(**id) != walker)
        {
            let (Some(body), Some(state)) = (api.body(id), self.states.get(&id)) else {
                continue;
            };
            // A force would keep awake what has come to rest.
            if body.linear_velocity.length_squared() < 0.0025 {
                continue;
            }
            let deep = top - (body.pose.translation.y - state.reach);
            let share = (deep / (2.0 * state.reach)).clamp(0.0, 1.0);
            let force = body.linear_velocity * (-DRAG * share * body.mass);
            api.add_force_torque(id, force, Vector::ZERO)
                .expect("it is ours");
        }
    }

    /// A walker goes by the forces that give the speed it wants.
    fn walk(&mut self, api: &mut WorldApi<'_>, dt: f32) {
        let Some(walker) = &mut self.walker else {
            return;
        };
        let id = walker.id;
        let Some(body) = api.body(id) else { return };
        let (at, speed) = (body.pose.translation, body.linear_velocity);
        let (mut wish, jump) = match *api.input(id) {
            [x, y, z] => (Vector::new(x, 0.0, z), y > 0.0),
            _ => (Vector::ZERO, false),
        };
        // From the feet to the surface of what one wades or swims in.
        let deep = self
            .wet
            .borrow()
            .get(&id)
            .map_or(0.0, |top| top - (at.y - MIDDLE));
        wish *= 1.0 - 0.5 * (deep / SWIM).clamp(0.0, 1.0);

        // What is under the feet, by a ball a little smaller than they are.
        let ball = Ball::new(RADIUS - 0.02);
        let gap = |time: f32| time + ball.radius - MIDDLE;
        let most = MIDDLE - ball.radius + STEP;
        let options = ShapeCastOptions::with_max_time_of_impact(most);
        let under = api.cast_shape(
            &Pose::from_translation(at),
            -Vector::Y,
            &ball,
            options,
            &[id],
        );
        walker.jumps &= speed.y > 0.0;
        let near = if walker.stands { STEP } else { 0.04 };
        let level = under
            .map(|(_, hit)| (hit.normal1, gap(hit.time_of_impact)))
            .filter(|(out, gap)| out.y >= LEVEL && *gap < near && !walker.jumps);

        // Walls and steep ground take away what goes into them, or feet would climb them.
        let others: Vec<EntityId> = self.states.keys().copied().collect();
        let body_ahead = Capsule::new_y(HALF - 0.1, RADIUS - 0.02);
        for _ in 0..2 {
            let fast = wish.length();
            if fast < 1e-3 {
                break;
            }
            let options = ShapeCastOptions::with_max_time_of_impact(dt + 0.1 / fast);
            let from = Pose::from_translation(at + Vector::Y * 0.12);
            let Some((_, hit)) = api.cast_shape(&from, wish, &body_ahead, options, &others) else {
                break;
            };
            let out = hit.normal1;
            let across = (out.x * out.x + out.z * out.z).sqrt();
            if out.y >= LEVEL || across < 1e-3 {
                break;
            }
            let out = Vector::new(out.x / across, 0.0, out.z / across);
            let into = wish.dot(out);
            if into >= 0.0 {
                break;
            }
            wish -= out * into;
        }

        let fall = Vector::Y * 9.81;
        let limited = |change: Vector, most: f32| {
            let length = (change.x * change.x + change.z * change.z).sqrt();
            let share = (most * dt / length.max(1e-6)).min(1.0);
            Vector::new(change.x * share, change.y, change.z * share)
        };
        let change = match level {
            _ if deep > SWIM - 0.1 => {
                walker.stands = false;
                // Up to where one swims, or out with a leap.
                let up = if jump && deep < SWIM + 0.3 {
                    walker.jumps = true;
                    JUMP
                } else {
                    ((deep - SWIM) * 3.0).min(1.5)
                };
                let by = (up - speed.y).clamp(-GRIP * dt, if jump { JUMP } else { GRIP * dt });
                limited(Vector::new(wish.x - speed.x, by, wish.z - speed.z), AIR)
            }
            Some(_) if jump => {
                walker.stands = false;
                walker.jumps = true;
                limited(Vector::new(wish.x, JUMP, wish.z) - speed, GRIP)
            }
            Some((out, gap)) => {
                walker.stands = true;
                // Along the slope, and down to it if it falls away.
                let up = (-(out.x * wish.x + out.z * wish.z) / out.y).min(CLIMB);
                let down = (gap - 0.01).max(0.0) * 12.0;
                limited(Vector::new(wish.x, up - down, wish.z) - speed, GRIP)
            }
            None => {
                walker.stands = false;
                // Without a wish it flies on.
                let to = if wish == Vector::ZERO { speed } else { wish };
                let change = limited(Vector::new(to.x, speed.y, to.z) - speed, AIR);
                // Only a jump takes one up. The end of a slope is no ramp to fly from.
                let ramp = if walker.jumps { 0.0 } else { speed.y.max(0.0) };
                change - fall * dt - Vector::Y * ramp
            }
        };
        let force = (change / dt + fall) * body.mass;
        api.add_force_torque(id, force, Vector::ZERO)
            .expect("the walker is ours");
    }
}

fn surface(triangles: &[[[f32; 3]; 3]]) -> Result<ColliderBuilder, String> {
    let points = triangles.iter().flatten().map(|p| Vector::from_array(*p));
    let count = 3 * triangles.len() as u32;
    let sides = (0..count).step_by(3).map(|i| [i, i + 1, i + 2]).collect();
    // Without the edges between triangles, things roll as over one surface.
    let flags = TriMeshFlags::FIX_INTERNAL_EDGES | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
    ColliderBuilder::trimesh_with_flags(points.collect(), sides, flags)
        .map_err(|e| format!("{e:?}"))
}

impl System for Bodies {
    fn name(&self) -> &'static str {
        NAME
    }

    fn spawn(&mut self, api: &mut WorldApi<'_>, id: EntityId, _: &str) -> Result<(), String> {
        let order = self.order.take().ok_or("nothing to make")?;
        let fixed = |at| RigidBodyBuilder::fixed().translation(Vector::from_array(at));
        let mut reach = None;
        match order {
            Order::Surface { triangles, at } => {
                api.create_body(id, fixed(at), surface(&triangles)?.friction(0.8))?;
            }
            Order::Loose {
                shape,
                at,
                turn,
                speed,
                spin,
            } => {
                let [x, y, z, w] = turn;
                let pose =
                    Pose::from_parts(Vector::from_array(at), Rotation::from_xyzw(x, y, z, w));
                let body = RigidBodyBuilder::dynamic()
                    .pose(pose)
                    .linvel(Vector::from_array(speed))
                    .angvel(Vector::from_array(spin))
                    // As in grass, or balls would roll down each hill for ever.
                    .angular_damping(2.0);
                let collider = shape.collider().friction(0.7).restitution(0.25);
                api.create_body(id, body, collider)?;
                reach = Some(shape.reach());
            }
            Order::Walker { feet } => {
                let mut at = Vector::from_array(feet) + Vector::Y * MIDDLE;
                // Onto what is there, seen from a little over it.
                let ball = Ball::new(RADIUS);
                let from = Pose::from_translation(at + Vector::Y * 0.6);
                let options = ShapeCastOptions::with_max_time_of_impact(3.0);
                if let Some((_, hit)) = api.cast_shape(&from, -Vector::Y, &ball, options, &[]) {
                    at.y += 0.6 - hit.time_of_impact - RADIUS + MIDDLE + 0.01;
                }
                self.stand(api, id, at, Vector::ZERO)?;
                self.walker = Some(Walker {
                    id,
                    stands: true,
                    jumps: false,
                });
                reach = Some(MIDDLE);
            }
            Order::Moved(walker, state) => {
                self.stand(api, id, state.poses[1].translation, state.speed)?;
                self.walker = Some(walker);
                reach = Some(MIDDLE);
            }
        }
        if let (Some(reach), Some(body)) = (reach, api.body(id)) {
            self.states.insert(id, State::new(&body, reach));
        }
        Ok(())
    }

    fn command(&mut self, api: &mut WorldApi<'_>, id: EntityId, what: &str) -> Result<(), String> {
        debug_assert_eq!(what, "remove");
        self.states.remove(&id);
        self.walker.take_if(|w| w.id == id);
        api.remove_body(id)
    }

    fn pre_step(&mut self, api: &mut WorldApi<'_>, dt: f32) {
        self.slow(api);
        self.walk(api, dt);
    }

    fn post_step(&mut self, api: &mut WorldApi<'_>, _: f32) {
        for (id, state) in &mut self.states {
            if let Some(body) = api.body(*id) {
                *state = State {
                    poses: [state.poses[1], body.pose],
                    ..State::new(&body, state.reach)
                };
            }
        }
    }

    fn hash(&self, h: &mut StateHasher) {
        let jumps = self.walker.is_some_and(|w| w.jumps);
        h.bytes(&[self.stands() as u8 + 2 * jumps as u8]);
    }
}

impl Bodies {
    fn stand(
        &mut self,
        api: &mut WorldApi<'_>,
        id: EntityId,
        at: Vector,
        speed: Vector,
    ) -> Result<(), String> {
        let body = RigidBodyBuilder::dynamic()
            .translation(at)
            .linvel(speed)
            .lock_rotations()
            .can_sleep(false);
        // It goes by its own forces, so nothing should hold it.
        let collider = ColliderBuilder::capsule_y(HALF, RADIUS)
            .friction(0.0)
            .friction_combine_rule(CoefficientCombineRule::Min)
            .restitution(0.0)
            .restitution_combine_rule(CoefficientCombineRule::Min)
            .mass(WALKER);
        api.create_body(id, body, collider)
    }
}
