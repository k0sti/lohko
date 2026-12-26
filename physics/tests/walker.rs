//! A walker on hills with sharp tops: feet stay on the ground, and only a jump leaves it.

use glam::{DVec3, Vec3};
use lohko_physics::{Ground, Physics, Solid};

/// Metres from one top to the next.
const LONG: f64 = 16.0;

/// Ridges across the way along x, `steep` metres up for one ahead.
struct Ridges {
    steep: f64,
}

impl Ridges {
    fn top(&self, x: f64) -> f64 {
        let part = x.rem_euclid(LONG);
        self.steep * part.min(LONG - part)
    }
}

impl Ground for Ridges {
    fn size(&self) -> f64 {
        8.0
    }

    fn load(&mut self, [x, y, _]: [i32; 3]) -> Option<Solid> {
        // All of a column is in its lowest chunk.
        if y != 0 {
            return None;
        }
        let mut solid = Solid::default();
        for i in 0..8 {
            let [a, b] = [i, i + 1].map(|i| {
                let top = self.top((x * 8 + i) as f64) as f32;
                [i as f32, top]
            });
            let at = |[x, y]: [f32; 2], z: f32| [x, y, z];
            solid.triangles.push([at(a, 0.0), at(a, 8.0), at(b, 8.0)]);
            solid.triangles.push([at(a, 0.0), at(b, 8.0), at(b, 0.0)]);
        }
        Some(solid)
    }
}

/// The farthest off the ground in ten seconds, and how far it got.
fn run(steep: f64, speed: f32) -> (f64, f64) {
    let mut ground = Ridges { steep };
    let start = DVec3::new(1.0, ground.top(1.0), 4.0);
    let mut physics = Physics::new(start);
    physics.stand(&mut ground, Some(start));
    let mut most = 0.0f64;
    for _ in 0..600 {
        physics.step(&mut ground, Vec3::X * speed);
        let feet = physics.feet().unwrap();
        most = most.max(feet.y - ground.top(feet.x));
    }
    (most, physics.feet().unwrap().x - start.x)
}

#[test]
fn hills_throw_nobody() {
    for steep in [0.25, 0.5, 1.0, 1.4] {
        for speed in [2.0, 4.5, 8.0] {
            let (most, far) = run(steep, speed);
            println!("{steep} steep at {speed} m/s: {most:.2} m off the ground, {far:.0} m far");
            // Round feet stand a little over a slope, and a top falls away under them.
            assert!(most < 0.6, "{most} m off, {steep} steep at {speed} m/s");
            assert!(
                far > speed as f64 * 5.0,
                "only {far} m, {steep} steep at {speed} m/s"
            );
        }
    }
}

#[test]
fn a_jump_leaves_a_slope() {
    let mut ground = Ridges { steep: 1.0 };
    let start = DVec3::new(2.0, ground.top(2.0), 4.0);
    let mut physics = Physics::new(start);
    physics.stand(&mut ground, Some(start));
    let mut most = 0.0f64;
    for step in 0..120 {
        physics.step(&mut ground, Vec3::Y * (step == 10) as i32 as f32);
        let feet = physics.feet().unwrap();
        most = most.max(feet.y - ground.top(feet.x));
    }
    assert!((1.0..1.5).contains(&most), "{most} m");
    assert!(physics.stands());
}
