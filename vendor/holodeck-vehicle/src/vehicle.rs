//! The vehicle model: a 6-DOF rapier rigid body for the chassis, four wheels with spring-damper
//! suspension and anti-roll bars found by shape casts, a spin state per wheel, the tire model,
//! steering with Ackermann geometry, brakes and the drivetrain.
//!
//! Per tick (`pre_step`): cast each wheel against the world, then run `substeps` wheel/tire
//! substeps (≈1 kHz) on a local copy of the chassis velocity, accumulate the impulses and hand
//! them to rapier, which then integrates the chassis with gravity and collisions (`post_step`).

// Corner indices intentionally address parallel FL/FR/RL/RR arrays, preserving source math.
#![allow(clippy::needless_range_loop)]

use crate::drivetrain::{DriveMode, Drivetrain, DrivetrainTelemetry};
use crate::input::RawInput;
use crate::m;
use crate::params::CarParams;
use crate::tire::{TireModel, TireState};
use holodeck_sim::rapier3d::parry::shape::{Cylinder, RoundShape};
use holodeck_sim::rapier3d::prelude::*;
use holodeck_sim::{BodyState, EntityId, StateHasher, WorldApi};
use serde::Serialize;

pub const FL: usize = 0;
pub const FR: usize = 1;
pub const RL: usize = 2;
pub const RR: usize = 3;

const GRAVITY: f32 = 9.81;
const AIR_DENSITY: f32 = 1.225;

/// Fixed geometry of one corner, in chassis space (origin at the centre of mass,
/// +Z forward, +Y up, +X left).
#[derive(Clone, Debug)]
struct Corner {
    /// Wheel centre at full bump (top of travel).
    mount: Vector,
    radius: f32,
    width: f32,
    spring: f32,
    bump: f32,
    rebound: f32,
}

#[derive(Clone, Debug, Default)]
pub struct WheelState {
    pub omega: f32,
    pub spin: f32,
    pub steer: f32,
    /// Compression from full droop (m).
    pub compression: f32,
    pub contact: bool,
    pub contact_point: Vector,
    pub normal: Vector,
    pub tire: TireState,
    pub fz: f32,
    pub fx: f32,
    pub fy: f32,
    pub slip_ratio: f32,
    pub slip_angle: f32,
    pub combined_slip: f32,
    pub force_world: Vector,
    pub brake_torque: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct WheelTelemetry {
    /// Wheel centre in chassis space.
    pub center_local: [f32; 3],
    pub radius: f32,
    pub width: f32,
    pub steer_deg: f32,
    pub spin: f32,
    pub omega: f32,
    pub contact: bool,
    pub load_n: f32,
    pub fx_n: f32,
    pub fy_n: f32,
    pub slip_ratio: f32,
    pub slip_angle_deg: f32,
    pub combined_slip: f32,
    pub compression_m: f32,
    pub contact_point: [f32; 3],
    /// Tire force on the chassis (including the normal load), world space.
    pub force_world: [f32; 3],
}

#[derive(Clone, Debug, Serialize)]
pub struct CarTelemetry {
    pub tick: u64,
    pub pos: [f32; 3],
    /// Quaternion x, y, z, w.
    pub rot: [f32; 4],
    pub vel: [f32; 3],
    pub speed_kmh: f32,
    /// Signed angle between heading and horizontal velocity (deg, positive = sliding to the left
    /// of the heading, i.e. the car points right of where it goes).
    pub body_slip_angle_deg: f32,
    pub yaw_rate_dps: f32,
    pub lat_g: f32,
    pub long_g: f32,
    pub input: RawInput,
    pub drivetrain: DrivetrainTelemetry,
    pub airborne_wheels: u32,
    pub wheels: Vec<WheelTelemetry>,
}

/// What a controller may observe about the car (read-only, derived from state).
#[derive(Clone, Copy, Debug, Default)]
pub struct CarObs {
    pub pos: Vector,
    pub heading: f32,
    pub fwd: Vector,
    pub left: Vector,
    pub vel: Vector,
    pub speed: f32,
    /// Velocity in the car frame (forward, left).
    pub v_long: f32,
    pub v_lat: f32,
    /// Slip angle of the body (rad), sign as `body_slip_angle_deg`.
    pub beta: f32,
    pub yaw_rate: f32,
    pub rpm: f32,
    pub gear: i32,
    pub shifting: bool,
    pub stalled: bool,
    pub rear_wheel_speed: f32,
    pub front_axle_offset: f32,
    pub wheels_on_ground: u32,
    pub max_lock: f32,
}

pub struct Vehicle {
    pub params: CarParams,
    tire: TireModel,
    corners: [Corner; 4],
    pub entity: EntityId,
    state: BodyState,
    pub wheels: [WheelState; 4],
    pub drivetrain: Drivetrain,
    pub input: RawInput,
    prev_vel: Vector,
    accel: Vector,
    pub tick: u64,
}

fn v3(v: Vector) -> [f32; 3] {
    [v.x, v.y, v.z]
}

impl Vehicle {
    pub fn new(
        params: CarParams,
        mode: DriveMode,
        api: &mut WorldApi<'_>,
        entity: EntityId,
        pos: Vector,
        yaw: f32,
    ) -> Result<Self, String> {
        let c = &params.chassis;
        let s = &params.suspension;
        let a = c.wheelbase_m * (1.0 - c.front_weight_fraction); // CoM to front axle
        let b = c.wheelbase_m * c.front_weight_fraction; // CoM to rear axle
        let mut corners: Vec<Corner> = Vec::new();
        for i in 0..4 {
            let front = i < 2;
            let left = i % 2 == 0;
            let track = if front {
                c.track_front_m
            } else {
                c.track_rear_m
            };
            let radius = if front {
                params.wheels.radius_front_m
            } else {
                params.wheels.radius_rear_m
            };
            let width = if front {
                params.wheels.width_front_m
            } else {
                params.wheels.width_rear_m
            };
            let spring = if front {
                s.spring_front_n_per_m
            } else {
                s.spring_rear_n_per_m
            };
            let axle_load = c.mass_kg
                * GRAVITY
                * if front {
                    c.front_weight_fraction
                } else {
                    1.0 - c.front_weight_fraction
                };
            let static_x = (axle_load * 0.5 / spring).min(s.travel_m * 0.95);
            // Static wheel centre sits at y = radius − cg_height; the mount is `travel − static_x` above.
            let mount_y = radius - c.cg_height_m + (s.travel_m - static_x);
            corners.push(Corner {
                mount: Vector::new(
                    if left { track * 0.5 } else { -track * 0.5 },
                    mount_y,
                    if front { a } else { -b },
                ),
                radius,
                width,
                spring,
                bump: if front {
                    s.damper_bump_front_n_s_per_m
                } else {
                    s.damper_bump_rear_n_s_per_m
                },
                rebound: if front {
                    s.damper_rebound_front_n_s_per_m
                } else {
                    s.damper_rebound_rear_n_s_per_m
                },
            });
        }
        let corners: [Corner; 4] = corners.try_into().unwrap();

        let rot = Rotation::from_rotation_y(yaw);
        let body = RigidBodyBuilder::dynamic()
            .pose(Pose::from_parts(
                pos + Vector::new(0.0, c.cg_height_m + 0.02, 0.0),
                rot,
            ))
            .additional_mass_properties(MassProperties::new(
                Vector::ZERO,
                c.mass_kg,
                Vector::new(
                    c.inertia_pitch_yaw_roll_kgm2[0],
                    c.inertia_pitch_yaw_roll_kgm2[1],
                    c.inertia_pitch_yaw_roll_kgm2[2],
                ),
            ))
            .can_sleep(false);
        let [w, h, l] = c.body_size_m;
        let collider = ColliderBuilder::cuboid(w * 0.5, h * 0.5, l * 0.5)
            .density(0.0)
            .friction(0.4)
            .translation(Vector::new(
                0.0,
                -c.cg_height_m + c.body_bottom_clearance_m + h * 0.5,
                0.5 * (a - b),
            ));
        api.create_body(entity, body, collider)?;

        let drivetrain = Drivetrain::new(&params, mode);
        let mut wheels: [WheelState; 4] = Default::default();
        for (i, w) in wheels.iter_mut().enumerate() {
            w.compression = s.travel_m * 0.5;
            w.normal = Vector::Y;
            let _ = i;
        }
        Ok(Vehicle {
            tire: TireModel::new(&params.tire),
            params,
            corners,
            entity,
            state: api.body(entity).unwrap(),
            wheels,
            drivetrain,
            input: RawInput::default(),
            prev_vel: Vector::ZERO,
            accel: Vector::ZERO,
            tick: 0,
        })
    }

    pub fn tire_model(&self) -> &TireModel {
        &self.tire
    }

    /// Road-wheel angles (rad, positive = left) for a steering input, with Ackermann.
    pub fn steer_angles(&self, steer: f32) -> [f32; 2] {
        let lock = self.params.steering.max_lock_deg.to_radians();
        let d = -steer * lock;
        let l = self.params.chassis.wheelbase_m;
        let ack = self.params.steering.ackermann;
        let mut out = [d, d];
        if m::abs(d) > 1e-5 {
            let t = m::tan(d);
            for (k, o) in out.iter_mut().enumerate() {
                let x = self.corners[k].mount.x;
                let full = m::atan2(l * t, l - x * t);
                // atan2 keeps the sign of `l·t`, so a negative denominator cannot flip it.
                *o = d + ack * (full - d);
            }
        }
        out
    }

    fn corner_mount_world(&self, pose: &Pose, i: usize) -> Vector {
        pose.transform_point(self.corners[i].mount)
    }

    /// Wheel shape casts, the substepped wheel/tire/drivetrain integration and the resulting
    /// impulses on the chassis. Call before the rapier step.
    pub fn pre_step(&mut self, api: &mut WorldApi<'_>, input: RawInput, dt: f32, substeps: u32) {
        let input = input.clamped();
        self.input = input;
        let p = self.params.clone();
        let travel = p.suspension.travel_m;

        let rb = api.body(self.entity).unwrap();
        let pose = rb.pose;
        let rot = pose.rotation;
        let up = rot * Vector::Y;
        // The body origin is the centre of mass. Mass and inertia come from the car data (rapier
        // only computes its own copy during the first step).
        let com = pose.translation;
        let mut v = rb.linear_velocity;
        let mut w = rb.angular_velocity;
        let mass = p.chassis.mass_kg;
        let [ix, iy, iz] = p.chassis.inertia_pitch_yaw_roll_kgm2;
        let inv_diag = Vector::new(1.0 / ix, 1.0 / iy, 1.0 / iz);
        let inv_rot = rot.inverse();
        let inv_i = |t: Vector| rot * (inv_diag * (inv_rot * t));
        self.prev_vel = v;

        // Steering.
        let steer = self.steer_angles(input.steer);
        for k in 0..4 {
            self.wheels[k].steer = if k < 2 { steer[k] } else { 0.0 };
        }

        // Ground contact per wheel: cast the wheel cylinder down the suspension axis.
        {
            for i in 0..4 {
                let c = &self.corners[i];
                // Tire shape: a thin disk swept by a sphere of half the tread width, so the contact
                // point moves continuously with camber (a flat cylinder jumps between rim edges).
                let b = c.width * 0.5;
                let shape = RoundShape {
                    inner_shape: Cylinder::new(0.005, c.radius - b),
                    border_radius: b,
                };
                let wrot = rot
                    * Rotation::from_rotation_y(self.wheels[i].steer)
                    * Rotation::from_rotation_z(core::f32::consts::FRAC_PI_2);
                let start = Pose::from_parts(self.corner_mount_world(&pose, i), wrot);
                let opts = holodeck_sim::rapier3d::parry::query::ShapeCastOptions {
                    max_time_of_impact: travel,
                    target_distance: 0.0,
                    stop_at_penetration: true,
                    compute_impact_geometry_on_penetration: true,
                };
                let ws = &mut self.wheels[i];
                ws.contact = false;
                if let Some((_, hit)) = api.cast_shape(&start, -up, &shape, opts, &[self.entity]) {
                    let n = hit.normal1;
                    if n.dot(up) > 0.25 {
                        ws.contact = true;
                        ws.compression = (travel - hit.time_of_impact).clamp(0.0, travel);
                        ws.contact_point = hit.witness1;
                        ws.normal = n.normalize();
                    }
                }
                if !ws.contact {
                    ws.compression = 0.0;
                }
            }
        }

        // Drivetrain events once per tick.
        self.drivetrain.handle_shifts(
            &p,
            input.shift_up,
            input.shift_down,
            v.dot(rot * Vector::Z),
            dt,
        );

        let h = dt / substeps as f32;
        let fwd_local = |steer: f32| Vector::new(m::sin(steer), 0.0, m::cos(steer));
        let mut x: [f32; 4] = core::array::from_fn(|i| self.wheels[i].compression);
        let levers: [Vector; 4] = core::array::from_fn(|i| self.wheels[i].contact_point - com);
        let wheel_fwd: [Vector; 4] =
            core::array::from_fn(|i| rot * fwd_local(self.wheels[i].steer));
        let brake_total = p.brakes.max_torque_nm * input.brake;
        let mut brake_cap = [0.0f32; 4];
        for i in 0..4 {
            let share = if i < 2 {
                p.brakes.front_bias
            } else {
                1.0 - p.brakes.front_bias
            };
            brake_cap[i] = brake_total * share * 0.5;
            if i >= 2 {
                brake_cap[i] += p.brakes.handbrake_torque_nm * input.handbrake;
            }
        }
        let gravity = Vector::new(0.0, -GRAVITY, 0.0);
        let cda = 0.5 * AIR_DENSITY * p.chassis.drag_coefficient * p.chassis.frontal_area_m2;
        let mut impulse = Vector::ZERO;
        let mut ang_impulse = Vector::ZERO;

        for _ in 0..substeps {
            let mut force = -cda * v.length() * v;
            let mut torque = Vector::ZERO;
            let mut spring = [0.0f32; 4];
            let mut xdot = [0.0f32; 4];
            for i in 0..4 {
                if !self.wheels[i].contact {
                    continue;
                }
                let vc = v + w.cross(levers[i]);
                xdot[i] = -vc.dot(self.wheels[i].normal);
                x[i] = (x[i] + xdot[i] * h).clamp(-0.05, travel);
                let c = &self.corners[i];
                let damp = if xdot[i] > 0.0 { c.bump } else { c.rebound };
                let mut f = c.spring * x[i] + damp * xdot[i];
                let bs_start = travel - p.suspension.bump_stop_range_m;
                if x[i] > bs_start {
                    f += p.suspension.bump_stop_n_per_m * (x[i] - bs_start);
                }
                spring[i] = f;
            }
            for axle in 0..2 {
                let (l, r) = (axle * 2, axle * 2 + 1);
                let k = if axle == 0 {
                    p.suspension.arb_front_n_per_m
                } else {
                    p.suspension.arb_rear_n_per_m
                };
                let f = k * (x[l] - x[r]);
                spring[l] += f;
                spring[r] -= f;
            }

            let mut wheel_torque = [0.0f32; 4];
            let mut cap = brake_cap;
            for i in 0..4 {
                let c = &self.corners[i];
                let ws = &mut self.wheels[i];
                let fz = if ws.contact && x[i] >= 0.0 {
                    spring[i].max(0.0)
                } else {
                    0.0
                };
                let n = ws.normal;
                let f_dir = (wheel_fwd[i] - n * wheel_fwd[i].dot(n)).normalize_or_zero();
                let l_dir = n.cross(f_dir);
                let vc = v + w.cross(levers[i]);
                let vx = vc.dot(f_dir);
                let vy = vc.dot(l_dir);
                let wheel_mass = p.wheels.inertia_kgm2 / (c.radius * c.radius);
                let out =
                    self.tire
                        .update(&mut ws.tire, vx, vy, ws.omega * c.radius, fz, wheel_mass, h);
                let fw = f_dir * out.fx + l_dir * out.fy + n * fz;
                if fz > 0.0 {
                    force += fw;
                    torque += levers[i].cross(fw);
                }
                wheel_torque[i] = -out.fx * c.radius;
                cap[i] += p.wheels.rolling_resistance * fz * c.radius;
                ws.fz = fz;
                ws.fx = out.fx;
                ws.fy = out.fy;
                ws.slip_ratio = out.slip_ratio;
                ws.slip_angle = out.slip_angle;
                ws.combined_slip = out.combined;
                ws.force_world = if fz > 0.0 { fw } else { Vector::ZERO };
                ws.brake_torque = cap[i];
            }

            let mut omega: [f32; 4] = core::array::from_fn(|i| self.wheels[i].omega);
            self.drivetrain.substep(
                &p,
                &mut omega,
                wheel_torque,
                cap,
                input.throttle,
                input.clutch,
                h,
            );
            for i in 0..4 {
                self.wheels[i].omega = omega[i];
                self.wheels[i].spin = m::wrap(self.wheels[i].spin + omega[i] * h);
            }

            v += (force / mass + gravity) * h;
            w += inv_i(torque * h);
            impulse += force * h;
            ang_impulse += torque * h;
        }
        for i in 0..4 {
            self.wheels[i].compression = x[i].max(0.0);
        }

        // Constant force over the tick; World resets forces before systems run.
        api.add_force_torque(self.entity, impulse / dt, ang_impulse / dt)
            .unwrap();
    }

    /// Call after the rapier step.
    pub fn post_step(&mut self, api: &WorldApi<'_>, dt: f32) {
        self.state = api.body(self.entity).unwrap();
        let v = self.state.linear_velocity;
        self.accel = (v - self.prev_vel) / dt + Vector::new(0.0, GRAVITY, 0.0);
        self.tick += 1;
    }

    pub fn observe(&self) -> CarObs {
        let rb = self.state;
        let rot = rb.pose.rotation;
        let fwd3 = rot * Vector::Z;
        let fwd = Vector::new(fwd3.x, 0.0, fwd3.z).normalize_or(Vector::Z);
        let left = Vector::new(fwd.z, 0.0, -fwd.x);
        let vel = rb.linear_velocity;
        let vh = Vector::new(vel.x, 0.0, vel.z);
        let v_long = vh.dot(fwd);
        let v_lat = vh.dot(left);
        let speed = vh.length();
        let beta = if speed > 0.5 {
            m::atan2(v_lat, v_long)
        } else {
            0.0
        };
        let r = &self.params.wheels;
        CarObs {
            pos: rb.pose.translation,
            heading: m::atan2(fwd.x, fwd.z),
            fwd,
            left,
            vel,
            speed,
            v_long,
            v_lat,
            beta,
            yaw_rate: rb.angular_velocity.dot(rot * Vector::Y),
            rpm: self.drivetrain.rpm(),
            gear: self.drivetrain.tel.gear,
            shifting: self.drivetrain.is_shifting(),
            stalled: self.drivetrain.stalled,
            rear_wheel_speed: 0.5
                * (self.wheels[RL].omega + self.wheels[RR].omega)
                * r.radius_rear_m,
            front_axle_offset: self.corners[FL].mount.z,
            wheels_on_ground: self.wheels.iter().filter(|w| w.contact).count() as u32,
            max_lock: self.params.steering.max_lock_deg.to_radians(),
        }
    }

    pub fn telemetry(&self) -> CarTelemetry {
        let rb = self.state;
        let rot = rb.pose.rotation;
        let o = self.observe();
        let left = rot * Vector::X;
        let fwd = rot * Vector::Z;
        let travel = self.params.suspension.travel_m;
        let wheels = (0..4)
            .map(|i| {
                let c = &self.corners[i];
                let ws = &self.wheels[i];
                let center = c.mount - Vector::Y * (travel - ws.compression);
                WheelTelemetry {
                    center_local: v3(center),
                    radius: c.radius,
                    width: c.width,
                    steer_deg: ws.steer.to_degrees(),
                    spin: ws.spin,
                    omega: ws.omega,
                    contact: ws.contact,
                    load_n: ws.fz,
                    fx_n: ws.fx,
                    fy_n: ws.fy,
                    slip_ratio: ws.slip_ratio,
                    slip_angle_deg: ws.slip_angle.to_degrees(),
                    combined_slip: ws.combined_slip,
                    compression_m: ws.compression,
                    contact_point: v3(ws.contact_point),
                    force_world: v3(ws.force_world),
                }
            })
            .collect();
        CarTelemetry {
            tick: self.tick,
            pos: v3(rb.pose.translation),
            rot: [rot.x, rot.y, rot.z, rot.w],
            vel: v3(rb.linear_velocity),
            speed_kmh: o.speed * 3.6,
            // Reversing: the angle off the car's axis, not ~180°.
            body_slip_angle_deg: if o.v_long < -0.5 {
                m::atan2(-o.v_lat, -o.v_long).to_degrees()
            } else {
                o.beta.to_degrees()
            },
            yaw_rate_dps: o.yaw_rate.to_degrees(),
            lat_g: self.accel.dot(left) / GRAVITY,
            long_g: self.accel.dot(fwd) / GRAVITY,
            input: self.input,
            drivetrain: self.drivetrain.tel.clone(),
            airborne_wheels: 4 - o.wheels_on_ground,
            wheels,
        }
    }

    /// Reset to track: upright at ground-relative `pos` facing `yaw`, stopped, wheels at
    /// rest. The gearbox and engine keep their state.
    pub fn place(&mut self, api: &mut WorldApi<'_>, pos: Vector, yaw: f32) -> Result<(), String> {
        let c = &self.params.chassis;
        api.place_body(
            self.entity,
            Pose::from_parts(
                pos + Vector::new(0.0, c.cg_height_m + 0.02, 0.0),
                Rotation::from_rotation_y(yaw),
            ),
        )?;
        let travel = self.params.suspension.travel_m;
        for w in &mut self.wheels {
            *w = WheelState {
                compression: travel * 0.5,
                normal: Vector::Y,
                spin: w.spin,
                ..Default::default()
            };
        }
        self.prev_vel = Vector::ZERO;
        self.accel = Vector::ZERO;
        self.state = api.body(self.entity).ok_or("missing car body")?;
        Ok(())
    }

    /// All persistent state, including the gearbox's pending shift.
    pub fn hash_state(&self, h: &mut StateHasher) {
        h.u64(self.entity);
        h.u64(self.tick);
        for ws in &self.wheels {
            for f in [ws.omega, ws.compression, ws.tire.u_x, ws.tire.u_y, ws.spin] {
                h.f32(f);
            }
        }
        self.drivetrain.hash_state(h);
    }
}
