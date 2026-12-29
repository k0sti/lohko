//! Hinges, sliders, balls, springs and their motors.

use glam::DVec3;
use rapier3d::{
    math::{Pose, Rotation, Vector},
    prelude::*,
};

use crate::{
    app::from_engine,
    host::{Message, World},
    place::Frame,
    solids::{frame, pose, vector},
    tree::Id,
    value::Value,
};

use super::{FAR, Kind, NEARS, PASSES, STEP, Sim, number, text, three};

pub(super) struct Joint {
    pub handle: Option<ImpulseJointHandle>,
    /// The other body. None is the world.
    pub with: Option<Id>,
    pub form: Form,
    /// From the other body, and from its own: x is the axis.
    pub frames: [Pose; 2],
    /// Speed and force that its motor has now.
    pub motor: Option<[f32; 2]>,
    /// The goal, speed and force that the motor has from the tree.
    pub asked: [Option<f64>; 3],
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Form {
    Hinge,
    Slider,
    Ball,
    Spring,
    Fixed,
}

impl Sim {
    /// Hangs a body on another, or lets it go.
    pub(super) fn join(&mut self, world: &mut World, id: Id) {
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
        if self.later.contains_key(&id) {
            // It hangs there once it is made.
            return;
        }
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
            let is_there = |id: &Id| self.bodies.contains_key(id) || self.later.contains_key(id);
            above.into_iter().find(is_there)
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
        if let Some(with) = with {
            self.make_now(world, with);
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
    pub(super) fn at(&self, id: Id, joint: &Joint) -> f64 {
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
    pub(super) fn motors(&mut self, world: &World) {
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

    /// Where joints are, and which have broken.
    pub(super) fn read_joints(&mut self, world: &mut World, told: &mut Vec<Message>) {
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
}
