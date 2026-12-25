//! Car parameters. Everything that tuning or upgrades change lives here and is loaded from a
//! data file (TOML), never hard-coded in the model.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarParams {
    #[serde(default)]
    pub name: String,
    /// Optional cosmetic model; never used by physics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<CarVisual>,
    pub chassis: ChassisParams,
    pub suspension: SuspensionParams,
    pub wheels: WheelParams,
    pub tire: TireParams,
    pub steering: SteeringParams,
    pub brakes: BrakeParams,
    pub engine: EngineParams,
    pub clutch: ClutchParams,
    pub gearbox: GearboxParams,
    pub differential: DiffParams,
}

/// World-owned glTF layout. Wheel order is FL, FR, RL, RR; model origin is ground.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarVisual {
    pub model: String,
    pub credits: String,
    pub wheel_nodes: [String; 4],
    #[serde(default)]
    pub yaw_deg: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChassisParams {
    pub mass_kg: f32,
    pub front_weight_fraction: f32,
    pub wheelbase_m: f32,
    pub track_front_m: f32,
    pub track_rear_m: f32,
    pub cg_height_m: f32,
    /// Principal inertia about the car's X (pitch), Y (yaw) and Z (roll) axes, kg m².
    pub inertia_pitch_yaw_roll_kgm2: [f32; 3],
    /// Collision box: width, height, length.
    pub body_size_m: [f32; 3],
    pub body_bottom_clearance_m: f32,
    pub drag_coefficient: f32,
    pub frontal_area_m2: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuspensionParams {
    pub travel_m: f32,
    /// Where the static ride height sits in the travel (0 = full droop, 1 = full bump).
    pub static_compression_fraction: f32,
    pub spring_front_n_per_m: f32,
    pub spring_rear_n_per_m: f32,
    pub damper_bump_front_n_s_per_m: f32,
    pub damper_rebound_front_n_s_per_m: f32,
    pub damper_bump_rear_n_s_per_m: f32,
    pub damper_rebound_rear_n_s_per_m: f32,
    pub arb_front_n_per_m: f32,
    pub arb_rear_n_per_m: f32,
    pub bump_stop_n_per_m: f32,
    pub bump_stop_range_m: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WheelParams {
    pub radius_front_m: f32,
    pub radius_rear_m: f32,
    pub width_front_m: f32,
    pub width_rear_m: f32,
    pub inertia_kgm2: f32,
    pub rolling_resistance: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TireParams {
    pub mu_x: f32,
    pub mu_y: f32,
    /// Friction drops by this fraction per nominal load of extra load.
    pub load_sensitivity: f32,
    pub nominal_load_n: f32,
    pub peak_slip_ratio: f32,
    pub peak_slip_angle_deg: f32,
    /// Magic Formula shape factors C and curvature factors E.
    pub shape_x: f32,
    pub shape_y: f32,
    pub curvature_x: f32,
    pub curvature_y: f32,
    pub relaxation_x_m: f32,
    pub relaxation_y_m: f32,
    /// Damping ratio of the tire deflection at walking speed (fades out by 4 m/s).
    pub low_speed_damping: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringParams {
    pub max_lock_deg: f32,
    /// 0 = parallel steer, 1 = full Ackermann.
    pub ackermann: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrakeParams {
    /// Total brake torque of all four wheels at full pedal.
    pub max_torque_nm: f32,
    pub front_bias: f32,
    /// Per rear wheel at full handbrake.
    pub handbrake_torque_nm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineParams {
    pub torque_curve_rpm_nm: Vec<[f32; 2]>,
    pub idle_rpm: f32,
    pub limiter_rpm: f32,
    pub stall_rpm: f32,
    pub inertia_kgm2: f32,
    pub friction_nm: f32,
    pub friction_per_krpm_nm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClutchParams {
    pub max_torque_nm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GearboxParams {
    pub ratios: Vec<f32>,
    pub reverse_ratio: f32,
    pub final_drive: f32,
    pub shift_time_s: f32,
    pub efficiency: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffType {
    Open,
    Lsd,
    Welded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiffParams {
    #[serde(rename = "type")]
    pub kind: DiffType,
    pub preload_nm: f32,
    /// Locking torque per unit of drive torque on power (clutch-type LSD ramp).
    pub power_lock: f32,
    pub coast_lock: f32,
}

impl CarParams {
    pub fn from_toml(file: &str, text: &str) -> Result<Self, String> {
        let params: Self = toml::from_str(text).map_err(|e| format!("{file}:{e}"))?;
        // Inspect parsed numeric leaves as well as typed fields, retaining the offending key
        // so NaN/inf errors point to the original file instead of a reserialized copy.
        let value: toml::Value = toml::from_str(text).map_err(|e| format!("{file}:{e}"))?;
        fn nonfinite(v: &toml::Value) -> Option<&str> {
            match v {
                toml::Value::Table(t) => t.iter().find_map(|(key, v)| {
                    if matches!(v, toml::Value::Float(x) if !x.is_finite()) {
                        Some(key.as_str())
                    } else {
                        nonfinite(v).map(|_| key.as_str())
                    }
                }),
                toml::Value::Array(a) => a.iter().find_map(|v| match v {
                    toml::Value::Float(x) if !x.is_finite() => Some("array"),
                    _ => nonfinite(v),
                }),
                _ => None,
            }
        }
        let error = |key: &str, message: &str| {
            let line = text
                .lines()
                .position(|l| l.trim_start().starts_with(key))
                .map_or(1, |i| i + 1);
            format!("{file}:{line}: {key}: {message}")
        };
        // Descend top-level groups to retain the actual field name.
        if let Some(key) = value
            .as_table()
            .and_then(|t| t.values().find_map(nonfinite))
        {
            return Err(error(key, "all numbers must be finite"));
        }
        if let Some(v) = &params.visual {
            let safe = |p: &str| {
                p.starts_with("models/")
                    && p.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
                    && !p.contains("..")
                    && p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b))
            };
            if !safe(&v.model)
                || !v.model.ends_with(".glb")
                || !safe(&v.credits)
                || !v.credits.ends_with(".md")
                || !v.yaw_deg.is_finite()
                || v.wheel_nodes.iter().any(|n| n.is_empty() || n.len() > 128)
                || (0..4).any(|i| (i + 1..4).any(|j| v.wheel_nodes[i] == v.wheel_nodes[j]))
            {
                return Err(error("visual", "invalid model, credits or wheel layout"));
            }
        }
        params
            .validate()
            .map_err(|(key, message)| error(key, message))?;
        Ok(params)
    }

    fn validate(&self) -> Result<(), (&'static str, &'static str)> {
        macro_rules! positive { ($($key:literal => $v:expr),* $(,)?) => {$ (
            if $v <= 0.0 { return Err(($key, "must be positive")); }
        )*}; }
        positive!(
            "mass_kg" => self.chassis.mass_kg,
            "wheelbase_m" => self.chassis.wheelbase_m,
            "track_front_m" => self.chassis.track_front_m,
            "track_rear_m" => self.chassis.track_rear_m,
            "cg_height_m" => self.chassis.cg_height_m,
            "travel_m" => self.suspension.travel_m,
            "spring_front_n_per_m" => self.suspension.spring_front_n_per_m,
            "spring_rear_n_per_m" => self.suspension.spring_rear_n_per_m,
            "radius_front_m" => self.wheels.radius_front_m,
            "radius_rear_m" => self.wheels.radius_rear_m,
            "width_front_m" => self.wheels.width_front_m,
            "width_rear_m" => self.wheels.width_rear_m,
            "inertia_kgm2" => self.wheels.inertia_kgm2,
            "inertia_kgm2" => self.engine.inertia_kgm2,
            "nominal_load_n" => self.tire.nominal_load_n,
            "mu_x" => self.tire.mu_x,
            "mu_y" => self.tire.mu_y,
            "peak_slip_ratio" => self.tire.peak_slip_ratio,
            "peak_slip_angle_deg" => self.tire.peak_slip_angle_deg,
            "relaxation_x_m" => self.tire.relaxation_x_m,
            "relaxation_y_m" => self.tire.relaxation_y_m,
            "final_drive" => self.gearbox.final_drive,
            "reverse_ratio" => self.gearbox.reverse_ratio,
            "max_lock_deg" => self.steering.max_lock_deg,
        );
        for (key, v) in [
            ("drag_coefficient", self.chassis.drag_coefficient),
            ("frontal_area_m2", self.chassis.frontal_area_m2),
            (
                "body_bottom_clearance_m",
                self.chassis.body_bottom_clearance_m,
            ),
            (
                "damper_bump_front_n_s_per_m",
                self.suspension.damper_bump_front_n_s_per_m,
            ),
            (
                "damper_bump_rear_n_s_per_m",
                self.suspension.damper_bump_rear_n_s_per_m,
            ),
            (
                "damper_rebound_front_n_s_per_m",
                self.suspension.damper_rebound_front_n_s_per_m,
            ),
            (
                "damper_rebound_rear_n_s_per_m",
                self.suspension.damper_rebound_rear_n_s_per_m,
            ),
            ("arb_front_n_per_m", self.suspension.arb_front_n_per_m),
            ("arb_rear_n_per_m", self.suspension.arb_rear_n_per_m),
            ("bump_stop_n_per_m", self.suspension.bump_stop_n_per_m),
            ("bump_stop_range_m", self.suspension.bump_stop_range_m),
            ("max_torque_nm", self.brakes.max_torque_nm),
            ("handbrake_torque_nm", self.brakes.handbrake_torque_nm),
            ("max_torque_nm", self.clutch.max_torque_nm),
            ("shift_time_s", self.gearbox.shift_time_s),
            ("preload_nm", self.differential.preload_nm),
            ("power_lock", self.differential.power_lock),
            ("coast_lock", self.differential.coast_lock),
            ("rolling_resistance", self.wheels.rolling_resistance),
            ("friction_nm", self.engine.friction_nm),
            ("friction_per_krpm_nm", self.engine.friction_per_krpm_nm),
            ("load_sensitivity", self.tire.load_sensitivity),
            ("low_speed_damping", self.tire.low_speed_damping),
        ] {
            if v < 0.0 {
                return Err((key, "must be nonnegative"));
            }
        }
        for (key, v) in [
            ("shape_x", self.tire.shape_x),
            ("shape_y", self.tire.shape_y),
        ] {
            if !(1.0..2.0).contains(&v) {
                return Err((key, "must be in 1..2"));
            }
        }
        for (key, v) in [
            ("curvature_x", self.tire.curvature_x),
            ("curvature_y", self.tire.curvature_y),
        ] {
            if v >= 1.0 {
                return Err((key, "must be below 1"));
            }
        }
        if self.tire.peak_slip_angle_deg >= 85.0 {
            return Err(("peak_slip_angle_deg", "must be below 85"));
        }
        if self.steering.max_lock_deg >= 90.0 {
            return Err(("max_lock_deg", "must be below 90"));
        }
        if self.suspension.bump_stop_range_m > self.suspension.travel_m {
            return Err(("bump_stop_range_m", "must not exceed suspension travel"));
        }
        for (key, v) in [
            ("front_weight_fraction", self.chassis.front_weight_fraction),
            ("front_bias", self.brakes.front_bias),
            (
                "static_compression_fraction",
                self.suspension.static_compression_fraction,
            ),
            ("ackermann", self.steering.ackermann),
            ("efficiency", self.gearbox.efficiency),
        ] {
            if !(0.0..=1.0).contains(&v) {
                return Err((key, "must be in 0..1"));
            }
        }
        if self
            .chassis
            .inertia_pitch_yaw_roll_kgm2
            .iter()
            .chain(&self.chassis.body_size_m)
            .any(|x| *x <= 0.0)
        {
            return Err((
                "inertia_pitch_yaw_roll_kgm2",
                "inertias and body sizes must be positive",
            ));
        }
        if self.wheels.radius_front_m <= self.wheels.width_front_m * 0.5
            || self.wheels.radius_rear_m <= self.wheels.width_rear_m * 0.5
        {
            return Err(("width_front_m", "tire width must be less than diameter"));
        }
        if self.gearbox.ratios.is_empty() || self.gearbox.ratios.iter().any(|r| *r <= 0.0) {
            return Err(("ratios", "need positive forward gear ratios"));
        }
        let curve = &self.engine.torque_curve_rpm_nm;
        if curve.len() < 2
            || curve.windows(2).any(|w| w[0][0] >= w[1][0])
            || curve.iter().any(|p| p[0] < 0.0 || p[1] < 0.0)
        {
            return Err((
                "torque_curve_rpm_nm",
                "need at least two nonnegative points with increasing rpm",
            ));
        }
        if !(0.0 < self.engine.stall_rpm
            && self.engine.stall_rpm < self.engine.idle_rpm
            && self.engine.idle_rpm < self.engine.limiter_rpm)
        {
            return Err(("idle_rpm", "need 0 < stall < idle < limiter"));
        }
        Ok(())
    }

    pub fn engine_torque(&self, rpm: f32) -> f32 {
        let c = &self.engine.torque_curve_rpm_nm;
        if rpm <= c[0][0] {
            return c[0][1];
        }
        for w in c.windows(2) {
            if rpm <= w[1][0] {
                let t = (rpm - w[0][0]) / (w[1][0] - w[0][0]);
                return w[0][1] + (w[1][1] - w[0][1]) * t;
            }
        }
        c[c.len() - 1][1]
    }
}
