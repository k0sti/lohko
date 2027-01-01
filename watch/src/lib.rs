//! One watch for both the interactive bench and the in-world programme.
mod design;
pub mod native;
mod world;
use glam::{Mat4, Vec2, Vec3, vec3};
use lohko_render::draw::{Chunks, Pass, Renderer};
use std::f32::consts::TAU;
pub use world::{CLOSED, MIRROR, OPEN, Watch, lifted, world};

pub const AIM: Vec3 = vec3(0.06, 0., -0.09);
pub const UP: Vec3 = vec3(-0.62, 1., 0.);

pub fn view(size: (i32, i32), eye: Vec3, aim: Vec3, up: Vec3) -> Pass<'static> {
    let look = Mat4::look_to_rh(Vec3::ZERO, (aim - eye).normalize(), up.normalize());
    let aspect = size.0 as f32 / size.1 as f32;
    let lens = Mat4::perspective_rh_gl(
        2. * (0.20 * 1.0_f32.max(1.25 / aspect)).atan(),
        aspect,
        0.05,
        50.,
    );
    Pass {
        view_projection: lens * look,
        chunks: Some(Chunks {
            keys: &[],
            size: 32.,
            borders: &[],
            eye: eye.as_dvec3(),
            haze: false,
            tint_lod: false,
            edges: false,
            smooth: 1.,
            plants: false,
            walls: false,
            cut: None,
        }),
    }
}

/// How the assembled watch has been opened on the workbench.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub cut: f32,
    pub lift: f32,
    pub shift: f32,
    pub torch: bool,
    pub tip: Option<Vec2>,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            cut: CLOSED,
            lift: 0.,
            shift: 0.,
            torch: false,
            tip: None,
        }
    }
}

pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Shot {
    eye: Vec3,
    aim: Vec3,
    pose: Pose,
}

// Alternate full-dial shots with macro shots. Sample independent low-discrepancy
// sequences by shot number so cuts never rewind to the start of a playlist.
fn shot(seconds: f64) -> Shot {
    // A slowly changing pace without a playlist or an accumulated time step.
    let position = seconds / 5. + 0.39 * (seconds * 0.19).sin();
    let n = position.floor();
    let t = (position - n) as f32;
    let sample = |step: f64| (n * step).rem_euclid(1.) as f32;
    let a = TAU * sample(0.6180339887498949) + (t - 0.5) * (0.55 + sample(0.4142135623730951));
    let variation = sample(0.5698402909980532);
    let framing = sample(0.2360679774997898);
    let sweep = ease((t - 0.06) / 0.31) - ease((t - 0.66) / 0.32);
    let mut pose = Pose::default();
    let (aim, pitch, radius) = if (n as u64).is_multiple_of(2) {
        (AIM, 0.86 + 0.48 * variation, 6.85 - 1.08 * ease(t))
    } else if variation < 0.4 {
        pose.lift = sweep;
        (
            vec3(0., 0., -0.12),
            1.08 + variation * 0.9,
            6.2 - 2.6 * sweep,
        )
    } else if variation < 0.72 {
        pose.cut = CLOSED - (1.22 + framing * 0.58) * sweep;
        (
            vec3(0.05, 0., -0.12),
            0.7 + 0.28 * t + framing * 0.22,
            5.85 - (2. + framing) * sweep,
        )
    } else {
        (
            vec3(0.34 * a.cos(), 0.34 * a.sin(), -0.02),
            0.49 + 0.32 * t,
            2.6 + 1.6 * variation - 0.88 * t,
        )
    };
    let yaw = if !(n as u64).is_multiple_of(2) && (0.4..0.72).contains(&variation) {
        0.48 + t * 0.56 + framing * 0.46
    } else {
        a
    };
    let dir = vec3(
        yaw.sin() * pitch.cos(),
        -yaw.cos() * pitch.cos(),
        pitch.sin(),
    );
    Shot {
        eye: aim + radius * dir,
        aim,
        pose,
    }
}

impl Watch {
    /// Unbounded programme time in seconds. The hands follow the separate
    /// authoritative world hour, including admin jumps and frozen time.
    pub fn broadcast(
        &mut self,
        renderer: &mut Renderer,
        size: (i32, i32),
        seconds: f64,
        hour: f64,
    ) -> Pass<'static> {
        let shot = shot(seconds);
        self.ad(
            renderer,
            &shot,
            size.0 as f32 / size.1 as f32,
            seconds as f32,
            hour,
        );
        view(size, shot.eye, shot.aim, UP)
    }
}

/// Happy Planet's existing TV binding, with the screen measured in model voxels.
pub mod channel {
    pub fn selected(model: &str, accent: Option<&str>) -> bool {
        model == "thing-tv" && accent == Some("home-screen-1")
    }

    pub const CENTRE: glam::DVec3 = glam::DVec3::new(0., 33., 2.5);
    pub fn screen() -> lohko_render::models::Bend {
        lohko_render::models::Bend::display([-25., 19.], [50., 28.])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programme_does_not_restart_on_hours_or_days() {
        let mut poses = std::collections::HashSet::new();
        let mut opened = false;
        let mut section = false;
        for i in 0..17280 {
            let frame = shot(i as f64 * 5. + 2.5);
            assert!(poses.insert(frame.eye.to_array().map(f32::to_bits)));
            assert!(frame.eye.z > 0.);
            opened |= frame.pose.lift > 0.9;
            section |= frame.pose.cut < 0.;
        }
        assert!(opened && section);
    }

    #[test]
    fn only_the_first_channel_selects_the_watch() {
        assert!(channel::selected("thing-tv", Some("home-screen-1")));
        for other in ["home-screen-off", "home-screen-2", "home-screen-3"] {
            assert!(!channel::selected("thing-tv", Some(other)));
        }
        assert!(!channel::selected("other", Some("home-screen-1")));
    }
}
