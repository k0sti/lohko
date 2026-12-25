//! Cars: a body with `car.name` drives on four tyres. How it drives is in vendor/holodeck-vehicle,
//! and what kind of car it is in data/cars/. All that it is doing is kept in the tree, so a save
//! goes on the same.

use std::collections::BTreeMap;

use holodeck_vehicle::{CarParams, DriveMode, RawInput, Vehicle, WorldApi};
use rapier3d::{
    math::{Rotation, Vector},
    prelude::*,
};

use crate::{
    host::World,
    tree::{Id, Tree},
    value::Value,
};

const STEP: f32 = 1.0 / 60.0;
/// How often a tyre is worked out in a step.
const PARTS: u32 = 8;
/// Nobody drives backwards from faster than this, in metres a second.
const SLOW: f64 = 0.4;
/// Numbers of one wheel in `car.state`.
const OF_WHEEL: usize = 5;

/// The front of a car of Holodeck is +Z, and here it is −Z.
fn turn() -> Rotation {
    Rotation::from_array([0.0, 1.0, 0.0, 0.0])
}

/// The cars of an app, by their names.
pub(crate) type Sheets = BTreeMap<String, CarParams>;

pub(crate) fn sheet(world: &World, id: Id) -> Option<&CarParams> {
    let name = world.tree.get(id, "car.name")?.text()?;
    world.package.as_ref()?.cars.get(name)
}

/// Where the middle of its weight is from the node, which is on the ground in the middle between
/// the axles.
pub(crate) fn centre(sheet: &CarParams) -> Vector {
    let c = &sheet.chassis;
    // More weight in front brings it ahead.
    let back = c.wheelbase_m * (0.5 - c.front_weight_fraction);
    Vector::new(0.0, c.cg_height_m, back)
}

/// How heavy it is, and how hard to turn, `more` times.
pub(crate) fn heft(sheet: &CarParams, more: f32) -> MassProperties {
    let [pitch, yaw, roll] = sheet.chassis.inertia_pitch_yaw_roll_kgm2;
    let around = Vector::new(pitch, yaw, roll) * more;
    MassProperties::new(centre(sheet), sheet.chassis.mass_kg * more, around)
}

pub(crate) struct Car {
    vehicle: Vehicle,
    /// Which way it changes gear now, and since how many steps.
    shift: Option<(bool, u32)>,
    asked: [f64; 5],
}

fn number(tree: &Tree, id: Id, name: &str) -> f64 {
    tree.get(id, name).and_then(Value::number).unwrap_or(0.0)
}

fn api(world: &mut PhysicsWorld, body: RigidBodyHandle) -> WorldApi<'_> {
    WorldApi {
        physics: world,
        body,
        turn: turn(),
    }
}

impl Car {
    /// For a body that is there. It goes on from what the tree says that it did.
    pub fn new(
        world: &World,
        id: Id,
        physics: &mut PhysicsWorld,
        body: RigidBodyHandle,
    ) -> Option<Self> {
        let mut sheet = sheet(world, id)?.clone();
        // Another weight is as hard to turn as it is heavier.
        if let Some(mass) = world.tree.get(id, "body.mass").and_then(Value::number) {
            let more = mass as f32 / sheet.chassis.mass_kg;
            sheet.chassis.mass_kg = mass as f32;
            (sheet.chassis.inertia_pitch_yaw_roll_kgm2.iter_mut()).for_each(|i| *i *= more);
        }
        let mut api = api(physics, body);
        let new = Vehicle::new(
            sheet,
            DriveMode::Full,
            &mut api,
            id.0.into(),
            Vector::ZERO,
            0.0,
        );
        let mut car = Self {
            vehicle: new.ok()?,
            shift: None,
            asked: [0.0; 5],
        };
        if let Some(Value::List(state)) = world.tree.get(id, "car.state") {
            car.open(state.iter().map(|v| v.number().unwrap_or(0.0)).collect());
        }
        Some(car)
    }

    fn open(&mut self, state: Vec<f64>) {
        let wheels = &mut self.vehicle.wheels;
        let (own, rest) = state
            .split_at_checked(wheels.len() * OF_WHEEL)
            .unwrap_or_default();
        let (&[turns, gear, stalled, way, since], true) = (rest, !own.is_empty()) else {
            return;
        };
        for (wheel, own) in wheels.iter_mut().zip(own.chunks(OF_WHEEL)) {
            let own: Vec<f32> = own.iter().map(|v| *v as f32).collect();
            wheel.omega = own[0];
            wheel.spin = own[1];
            wheel.compression = own[2];
            wheel.tire.u_x = own[3];
            wheel.tire.u_y = own[4];
        }
        let drive = &mut self.vehicle.drivetrain;
        drive.engine_omega = turns as f32;
        drive.gear = gear as i32;
        drive.stalled = stalled != 0.0;
        if way != 0.0 {
            // How long a change of gear still takes is known only inside, so it is done again.
            self.shift = Some((way > 0.0, since as u32));
            let params = self.vehicle.params.clone();
            let drive = &mut self.vehicle.drivetrain;
            drive.handle_shifts(&params, way > 0.0, way < 0.0, 0.0, STEP);
            for _ in 0..since as u32 {
                drive.handle_shifts(&params, false, false, 0.0, STEP);
            }
        }
    }

    fn state(&self) -> Value {
        let mut all = Vec::new();
        for w in &self.vehicle.wheels {
            all.extend([w.omega, w.spin, w.compression, w.tire.u_x, w.tire.u_y]);
        }
        let drive = &self.vehicle.drivetrain;
        let (way, since) = match self.shift {
            Some((up, since)) => (if up { 1.0 } else { -1.0 }, since as f32),
            None => (0.0, 0.0),
        };
        let stalled = drive.stalled as u8 as f32;
        all.extend([drive.engine_omega, drive.gear as f32, stalled, way, since]);
        Value::List(all.into_iter().map(|v| Value::Float(v.into())).collect())
    }

    /// Before the physics moves: what the tyres, springs and the air do to the body.
    pub fn before(
        &mut self,
        world: &World,
        id: Id,
        physics: &mut PhysicsWorld,
        body: RigidBodyHandle,
    ) {
        let tree = &world.tree;
        let names = ["throttle", "brake", "steer", "handbrake", "clutch"];
        let asked = names.map(|n| number(tree, id, &format!("car.{n}")));
        let goal = number(tree, id, "car.gear") as i32;
        let drive = &self.vehicle.drivetrain;
        let (gear, most) = (drive.gear, self.vehicle.params.gearbox.ratios.len() as i32);
        let goal = goal.clamp(-1, most);
        let own = &mut physics.bodies[body];
        if own.is_sleeping() {
            let same = asked == self.asked && goal == gear;
            if same && asked[0] == 0.0 {
                return;
            }
            own.wake_up(true);
        } else if asked != self.asked || asked[0] > 0.0 {
            own.wake_up(true);
        }
        self.asked = asked;
        let ahead = own.position().rotation * -Vector::Z;
        let speed = f64::from(own.linvel().dot(ahead));
        let mut changes = (false, false);
        let done = |since: u32| drive.is_shifting() && since < 10_000;
        self.shift = match self.shift {
            Some((up, since)) if done(since) => Some((up, since + 1)),
            _ if goal > gear => {
                changes.0 = true;
                Some((true, 0))
            }
            _ if goal < gear && (goal >= 0 || gear > 0 || speed.abs() < SLOW) => {
                changes.1 = true;
                Some((false, 0))
            }
            _ => None,
        };
        let [throttle, brake, steer, handbrake, clutch] = asked.map(|v| v as f32);
        let input = RawInput {
            steer,
            throttle,
            brake,
            handbrake,
            clutch,
            shift_up: changes.0,
            shift_down: changes.1,
        };
        (self.vehicle).pre_step(&mut api(physics, body), input, STEP, PARTS);
    }

    /// After it moved: what the car is doing, and where its wheels are.
    pub fn after(
        &mut self,
        world: &mut World,
        id: Id,
        physics: &mut PhysicsWorld,
        body: RigidBodyHandle,
    ) {
        if physics.bodies[body].is_sleeping() {
            return;
        }
        self.vehicle.post_step(&api(physics, body), STEP);
        if self.shift.is_some() && !self.vehicle.drivetrain.is_shifting() {
            self.shift = None;
        }
        let told = self.vehicle.telemetry();
        let seen = self.vehicle.observe();
        let round = |v: f32, by: f64| Value::Float((f64::from(v) * by).round() / by);
        // Slowly, a tyre bends more than it slides.
        let fast = (seen.speed.max(seen.rear_wheel_speed.abs()) / 3.0).min(1.0);
        let on = told.wheels.iter().filter(|w| w.contact);
        let slides = on.map(|w| ((w.combined_slip - 1.0) / 2.0).clamp(0.0, 1.0));
        let slides = slides.fold(0.0, f32::max) * fast;
        let drive = &self.vehicle.drivetrain;
        let (gear, stalled) = (i64::from(drive.gear), drive.stalled);
        for (name, value) in [
            ("car.speed", round(seen.v_long, 1000.0)),
            ("car.slip", round(told.body_slip_angle_deg, 100.0)),
            ("car.revs", round(drive.rpm(), 1.0)),
            ("car.in_gear", gear.into()),
            ("car.stalled", stalled.into()),
            ("car.skid", round(slides, 100.0)),
            ("car.on_ground", i64::from(seen.wheels_on_ground).into()),
            ("car.state", self.state()),
        ] {
            if world.tree.get(id, name) != Some(&value) {
                world.tree.set(id, name, Some(value));
            }
        }
        let Some(Value::List(names)) = world.tree.get(id, "car.wheels") else {
            return;
        };
        let names: Vec<String> = (names.iter().filter_map(Value::text))
            .map(str::to_owned)
            .collect();
        let middle = centre(&self.vehicle.params);
        for (name, wheel) in names.iter().zip(&told.wheels) {
            let Some(node) = world.tree.find(id, name) else {
                continue;
            };
            let [x, y, z] = wheel.center_local;
            let at = Vector::new(-x, y, -z) + middle;
            let spins = -wheel.spin.to_degrees();
            let round = |v: f32| (f64::from(v) * 1e4).round() / 1e4;
            let turn = [round(spins), round(wheel.steer_deg), 0.0];
            let at = [round(at.x), round(at.y), round(at.z)];
            for (name, value) in [("node.place", at), ("node.turn", turn)] {
                let value = Value::from(value);
                if world.tree.get(node, name) != Some(&value) {
                    world.tree.set(node, name, Some(value));
                }
            }
        }
    }
}
