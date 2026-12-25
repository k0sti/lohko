//! Engine, clutch, sequential gearbox and rear differential, solved on angular velocities.
//!
//! Each substep the free torques (engine, tire reaction) are integrated first, then the couplings
//! are solved as velocity constraints with torque limits (projected Gauss-Seidel with clamped
//! accumulated torque): the clutch is a slipping friction coupling whose capacity follows the
//! pedal, the LSD a coupling whose capacity is preload + ramp × drive torque, a welded diff an
//! unlimited one, and each brake a friction coupling to the hub. A coupling that can carry the
//! torque locks exactly; one that cannot slips at its capacity.

use crate::m;
use crate::params::{CarParams, DiffType};
use serde::{Deserialize, Serialize};

const RPM_PER_RADS: f32 = 60.0 / (2.0 * core::f32::consts::PI);
const UNLIMITED: f32 = 1.0e9;
/// Reverse can only be engaged below this speed (m/s).
pub const REVERSE_MAX_SPEED: f32 = 0.5;

/// How the drivetrain is connected. `Rigid` is useful for steady-state tests.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum DriveMode {
    /// Engine rigidly coupled to a welded rear axle in one fixed gear; clutch and shifts ignored.
    Rigid { gear: i32 },
    /// Engine inertia, clutch, sequential gearbox and the differential from the car data.
    Full,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DrivetrainTelemetry {
    pub rpm: f32,
    pub gear: i32,
    pub shifting: bool,
    pub stalled: bool,
    pub throttle_effective: f32,
    pub engine_torque_nm: f32,
    pub clutch_torque_nm: f32,
    pub clutch_capacity_nm: f32,
    pub clutch_slip_rpm: f32,
    pub diff_torque_nm: f32,
    pub refused_shifts: u32,
}

#[derive(Clone, Debug)]
pub struct Drivetrain {
    pub mode: DriveMode,
    pub engine_omega: f32,
    pub gear: i32,
    target_gear: i32,
    shift_timer: f32,
    pub stalled: bool,
    /// Shift requests the gearbox refused (reverse at speed).
    pub refused_shifts: u32,
    pub tel: DrivetrainTelemetry,
}

impl Drivetrain {
    pub fn hash_state(&self, h: &mut holodeck_sim::StateHasher) {
        h.f32(self.engine_omega);
        h.u64(self.gear as u64);
        h.u64(self.target_gear as u64);
        h.f32(self.shift_timer);
        h.u64(self.stalled as u64);
        h.u64(self.refused_shifts as u64);
    }

    pub fn new(p: &CarParams, mode: DriveMode) -> Self {
        let gear = match mode {
            DriveMode::Rigid { gear } => gear,
            DriveMode::Full => 1,
        };
        Drivetrain {
            mode,
            engine_omega: p.engine.idle_rpm / RPM_PER_RADS,
            gear,
            target_gear: gear,
            shift_timer: 0.0,
            stalled: false,
            refused_shifts: 0,
            tel: DrivetrainTelemetry::default(),
        }
    }

    pub fn rpm(&self) -> f32 {
        self.engine_omega * RPM_PER_RADS
    }

    pub fn is_shifting(&self) -> bool {
        self.shift_timer > 0.0
    }

    /// Total ratio engine : carrier for a gear (signed; 0 in neutral).
    pub fn gear_ratio(p: &CarParams, gear: i32) -> f32 {
        let fd = p.gearbox.final_drive;
        match gear {
            g if g > 0 => p.gearbox.ratios.get(g as usize - 1).map_or(0.0, |r| r * fd),
            -1 => -p.gearbox.reverse_ratio * fd,
            _ => 0.0,
        }
    }

    pub fn num_gears(p: &CarParams) -> i32 {
        p.gearbox.ratios.len() as i32
    }

    /// Gear events, once per tick. Order R, N, 1, 2, … ; `speed` is the car's forward speed
    /// (m/s). Engaging reverse is refused unless the car is nearly stopped.
    pub fn handle_shifts(&mut self, p: &CarParams, up: bool, down: bool, speed: f32, dt: f32) {
        if let DriveMode::Rigid { gear } = self.mode {
            self.gear = gear;
            return;
        }
        if self.shift_timer > 0.0 {
            self.shift_timer -= dt;
            if self.shift_timer <= 0.0 {
                self.shift_timer = 0.0;
                self.gear = self.target_gear;
            }
            return;
        }
        let target = if up {
            (self.gear + 1).min(Self::num_gears(p))
        } else if down {
            (self.gear - 1).max(-1)
        } else {
            self.gear
        };
        if target == -1 && self.gear != -1 && speed.abs() > REVERSE_MAX_SPEED {
            self.refused_shifts += 1;
            return;
        }
        if target != self.gear {
            self.target_gear = target;
            self.shift_timer = p.gearbox.shift_time_s.max(dt);
        }
    }

    /// One substep: integrate engine and wheel spin with the given free torques, then solve the
    /// clutch, differential and brake couplings. Wheels are FL, FR, RL, RR; the rear ones driven.
    #[allow(clippy::too_many_arguments)]
    pub fn substep(
        &mut self,
        p: &CarParams,
        omega: &mut [f32; 4],
        wheel_torque: [f32; 4],
        brake_capacity: [f32; 4],
        throttle: f32,
        clutch_pedal: f32,
        dt: f32,
    ) {
        let iw = p.wheels.inertia_kgm2;
        let ie = p.engine.inertia_kgm2;
        let rigid = matches!(self.mode, DriveMode::Rigid { .. });
        let rpm = self.rpm();

        // Engine.
        if !rigid && !self.stalled && rpm < p.engine.stall_rpm {
            self.stalled = true;
        }
        if self.stalled && (self.gear == 0 || clutch_pedal > 0.85) && !self.is_shifting() {
            // Starter: restart at idle when the engine is free to spin.
            self.stalled = false;
            self.engine_omega = p.engine.idle_rpm / RPM_PER_RADS;
        }
        let mut th = throttle;
        if !rigid && !self.stalled {
            let idle = ((p.engine.idle_rpm - rpm) / 150.0).clamp(0.0, 1.0) * 0.5;
            th = th.max(idle);
        }
        if rpm >= p.engine.limiter_rpm || self.stalled {
            th = 0.0;
        }
        let friction = p.engine.friction_nm + p.engine.friction_per_krpm_nm * rpm.max(0.0) / 1000.0;
        let mut te = th * p.engine_torque(rpm.max(0.0)) - (1.0 - th) * friction;
        if te > 0.0 {
            te *= p.gearbox.efficiency;
        }
        if self.engine_omega <= 0.0 && te < 0.0 {
            te = 0.0;
        }
        self.engine_omega += te * dt / ie;
        if self.stalled {
            self.engine_omega = self.engine_omega.max(0.0);
        }

        for i in 0..4 {
            omega[i] += wheel_torque[i] * dt / iw;
        }

        let g = if self.is_shifting() {
            0.0
        } else {
            Self::gear_ratio(p, self.gear)
        };
        let clutch_cap = if rigid {
            UNLIMITED
        } else {
            let e = ((1.0 - clutch_pedal - 0.08) / 0.84).clamp(0.0, 1.0);
            p.clutch.max_torque_nm * e
        };
        let diff = if rigid {
            DiffType::Welded
        } else {
            p.differential.kind
        };

        let (mut acc_c, mut acc_d) = (0.0f32, 0.0f32);
        let mut acc_b = [0.0f32; 4];
        for _ in 0..8 {
            if g != 0.0 && clutch_cap > 0.0 {
                let w_in = g * 0.5 * (omega[2] + omega[3]);
                let k = dt * (1.0 / ie + g * g / (2.0 * iw));
                let lambda = (self.engine_omega - w_in) / k;
                let new = (acc_c + lambda).clamp(-clutch_cap, clutch_cap);
                let d = new - acc_c;
                acc_c = new;
                self.engine_omega -= d * dt / ie;
                omega[2] += d * g * 0.5 * dt / iw;
                omega[3] += d * g * 0.5 * dt / iw;
            }
            if diff != DiffType::Open {
                let cap = match diff {
                    DiffType::Welded => UNLIMITED,
                    _ => {
                        let drive = acc_c * g;
                        let ramp = if drive >= 0.0 {
                            p.differential.power_lock
                        } else {
                            p.differential.coast_lock
                        };
                        p.differential.preload_nm + ramp * m::abs(drive)
                    }
                };
                let k = dt * 2.0 / iw;
                let lambda = (omega[2] - omega[3]) / k;
                let new = (acc_d + lambda).clamp(-cap, cap);
                let d = new - acc_d;
                acc_d = new;
                omega[2] -= d * dt / iw;
                omega[3] += d * dt / iw;
            }
            for i in 0..4 {
                let cap = brake_capacity[i];
                if cap > 0.0 {
                    let lambda = -omega[i] * iw / dt;
                    let new = (acc_b[i] + lambda).clamp(-cap, cap);
                    let d = new - acc_b[i];
                    acc_b[i] = new;
                    omega[i] += d * dt / iw;
                }
            }
        }
        if rigid {
            // Rigid coupling: the engine turns with the axle.
            self.engine_omega = g * 0.5 * (omega[2] + omega[3]);
        }

        let w_in = g * 0.5 * (omega[2] + omega[3]);
        self.tel = DrivetrainTelemetry {
            rpm: self.rpm(),
            gear: if self.is_shifting() {
                self.target_gear
            } else {
                self.gear
            },
            shifting: self.is_shifting(),
            stalled: self.stalled,
            throttle_effective: th,
            engine_torque_nm: te,
            clutch_torque_nm: acc_c,
            clutch_capacity_nm: if rigid { -1.0 } else { clutch_cap },
            clutch_slip_rpm: if g != 0.0 {
                (self.engine_omega - w_in) * RPM_PER_RADS
            } else {
                0.0
            },
            diff_torque_nm: acc_d,
            refused_shifts: self.refused_shifts,
        };
    }
}
