//! An illustrative gear train. One tooth pitch per driver step, with
//! alternating directions and a half-tooth offset at each point of contact.
use super::*;

const GOLD: Finish = [224, 152, 59, 64 + 6];
const GILT: Finish = [255, 207, 116, 85 + 4];
const GUNMETAL: Finish = [63, 72, 81, 64 + 10];
const RUBY: Finish = [175, 9, 41, 22 + 3];

pub(super) struct Movement {
    plate: Loose,
    bed: Loose,
    train: Vec<(Loose, f32, f32)>,
    balance: Loose,
}

impl Builder {
    fn wheel(&mut self, teeth: u32) -> usize {
        let r = teeth as f32 * 0.01;
        let root = r - 0.013;
        let bore = r * 0.69;
        self.turn(
            96,
            &[
                (bore, -0.018),
                (root, -0.018),
                (root, 0.014),
                (root - 0.004, 0.018),
                (bore + 0.005, 0.018),
                (bore, 0.013),
                (bore, -0.018),
            ],
            GOLD,
        );
        self.turn(96, &[(root - 0.009, 0.0185), (root - 0.012, 0.0185)], GILT);
        self.turn(
            48,
            &[(0.047, -0.018), (0.047, 0.014), (0.042, 0.021), (0., 0.021)],
            GOLD,
        );
        for i in 0..6 {
            self.rotation = Quat::from_rotation_z(i as f32 * TAU / 6.);
            self.bar(
                vec3(0., bore * 0.5, 0.),
                vec3(0.026, bore + 0.012, 0.027),
                0.004,
                GOLD,
            );
        }
        for i in 0..teeth {
            self.rotation = Quat::from_rotation_z(i as f32 * TAU / teeth as f32);
            self.bar(
                vec3(r - 0.003, 0., 0.),
                vec3(0.028, 0.026, 0.031),
                0.004,
                GILT,
            );
        }
        self.rotation = Quat::IDENTITY;
        self.end()
    }

    fn bearing(&mut self, at: Vec3, stone: bool) {
        self.origin = at;
        self.turn(
            40,
            &[
                (0.029, -0.148),
                (0.029, 0.),
                (0.038, 0.003),
                (0.038, 0.012),
                (0.033, 0.018),
                (0., 0.018),
            ],
            POLISH,
        );
        if stone {
            self.turn(
                32,
                &[(0.024, 0.018), (0.02, 0.025), (0.01, 0.029), (0., 0.029)],
                RUBY,
            );
            self.turn(24, &[(0.009, 0.028), (0.007, 0.031), (0., 0.031)], GILT);
        } else {
            self.rotation = Quat::from_rotation_z(at.x * 14. + at.y * 8.);
            self.bar(vec3(0., 0., 0.018), vec3(0.056, 0.009, 0.003), 0.001, BLACK);
            self.rotation = Quat::IDENTITY;
        }
        self.origin = Vec3::ZERO;
    }

    fn bridge(&mut self, a: Vec3, b: Vec3) {
        self.origin = (a + b) * 0.5;
        let d = b - a;
        self.rotation = Quat::from_rotation_z(d.y.atan2(d.x));
        self.bar(
            Vec3::ZERO,
            vec3(d.length() + 0.091, 0.113, 0.038),
            0.013,
            STEEL,
        );
        self.bar(
            Vec3::Z * 0.019,
            vec3(d.length() - 0.055, 0.012, 0.002),
            0.,
            GUNMETAL,
        );
        self.rotation = Quat::IDENTITY;
        self.origin = Vec3::ZERO;
    }

    pub(super) fn movement(&mut self) -> Movement {
        let mut train = Vec::new();
        let mut centres = Vec::new();
        let mut at = vec3(0., 0., -0.183);
        let mut phase = 0.;
        let mut previous = 0.;
        let mut direction = 1.;
        for (teeth, angle) in [
            (21, 0.),
            (18, 0.),
            (14, FRAC_PI_2),
            (20, 2.78),
            (14, PI),
            (15, 3.83),
            (17, 5.06),
        ] {
            let count = teeth as f32;
            if previous > 0. {
                at += vec3(angle.cos(), angle.sin(), 0.) * (0.01 * (previous + count));
                phase = angle + PI - (PI - (angle - phase) * previous) / count;
            }
            let mut wheel = instance(self.wheel(teeth));
            wheel.middle = at.to_array();
            train.push((wheel, phase, direction * TAU / count));
            centres.push(at.truncate().extend(-0.109));
            direction = -direction;
            previous = count;
        }
        // A second barrel under the train.
        let mut barrel = instance(self.wheel(24));
        barrel.middle = [0.29, -0.414, -0.243];
        train.push((barrel, 0., -0.14));

        let pivot = vec3(-0.246, -0.404, -0.155);
        self.turn(
            128,
            &[
                (0.249, -0.015),
                (0.276, -0.015),
                (0.276, 0.01),
                (0.27, 0.018),
                (0.251, 0.018),
                (0.249, 0.011),
                (0.249, -0.015),
            ],
            GILT,
        );
        for i in 0..12 {
            self.rotation = Quat::from_rotation_z(TAU * i as f32 / 12.);
            self.bar(
                vec3(0., 0.259, 0.019),
                vec3(0.023, 0.023, 0.012),
                0.004,
                STEEL,
            );
            if i % 4 == 0 {
                self.bar(
                    vec3(0., 0.128, -0.004),
                    vec3(0.033, 0.26, 0.022),
                    0.005,
                    GOLD,
                );
            }
        }
        self.rotation = Quat::IDENTITY;
        self.grid(512, 1, |u, v| {
            let (y, x) = (TAU * 7. * u).sin_cos();
            let radius = 0.032 + u * 0.202 - v * 0.009;
            (
                vec3(x * radius, y * radius, 0.018),
                Vec3::Z,
                [194, 114, 64, 43 + 6],
            )
        });
        let mut balance = instance(self.end());
        balance.middle = pivot.to_array();

        let bed = instance(mainplate(&mut self.models));
        for i in 0..16 {
            let r = 0.79 - 0.047 * i as f32;
            self.turn(
                128,
                &[(r, -0.28125), (r - 0.004, -0.278), (r - 0.006, -0.28125)],
                BLACK,
            );
        }
        self.turn(
            192,
            &[
                (0.84, -0.29),
                (0.84, -0.105),
                (0.819, -0.097),
                (0.796, -0.106),
                (0.796, -0.274),
                (0.773, -0.29),
            ],
            STEEL,
        );
        self.turn(192, &[(0.795, -0.148), (0.795, -0.172)], GILT);
        self.bridge(centres[2], centres[3]);
        self.bridge(centres[5], centres[6]);
        let axle = vec3(0.29, -0.414, -0.109);
        self.bridge(axle, vec3(0.555, -0.395, -0.109));
        self.bearing(axle, true);
        self.bearing(vec3(0.555, -0.395, -0.109), false);
        self.bearing(pivot.truncate().extend(-0.108), true);
        for (i, p) in centres.into_iter().enumerate() {
            self.bearing(p, i % 2 == 0);
        }
        for i in 0..8 {
            let (y, x) = (TAU * (i as f32 + 0.5) / 8.).sin_cos();
            self.bearing(vec3(0.738 * x, 0.738 * y, -0.165), false);
        }
        Movement {
            bed,
            plate: instance(self.end()),
            train,
            balance,
        }
    }
}

impl Movement {
    pub(super) fn pose(&self, out: &mut Vec<Loose>, time: f32) {
        out.push(self.bed);
        out.push(self.plate);
        for &(mut gear, phase, step) in &self.train {
            gear.turn = Quat::from_rotation_z(phase + time * step * 1.6).to_array();
            out.push(gear);
        }
        let mut wheel = self.balance;
        wheel.turn = Quat::from_rotation_z(0.92 * (time * TAU * 2.5).sin()).to_array();
        out.push(wheel);
    }
}

// A native Lohko part. The plate sits below the gear train and is relieved
// around each screw seat. Its octree is contoured once, like any other world.
fn mainplate(library: &mut Library) -> usize {
    use lohko::{Frame, Link, Octree, Symmetry, World};
    let mut tree = Octree::new(Symmetry::None);
    let mut world = World::new(Frame::centred(1, -6).unwrap());
    let steel = tree.solid(0);
    let brass = tree.solid(1);
    let dark = tree.solid(2);
    for y in -51..51 {
        let width = (51. * 51. - (y as f32 + 0.5).powi(2)).sqrt().round() as i64;
        world.fill(&mut tree, [-width, y, -22], [width, y + 1, -18], steel);
    }
    for i in 0..8 {
        let (sin, cos) = (TAU * (i as f32 + 0.5) / 8.).sin_cos();
        let [x, y] = [cos, sin].map(|v| (47.2 * v).round() as i64);
        world.fill(&mut tree, [x - 4, y - 4, -18], [x + 4, y + 4, -13], brass);
        world.fill(&mut tree, [x - 3, y - 3, -13], [x + 3, y + 3, -11], dark);
        world.fill(
            &mut tree,
            [x - 2, y - 2, -14],
            [x + 2, y + 2, -11],
            Link::EMPTY,
        );
    }
    library.add_world(&tree, world, glam::DVec3::ZERO, 7, &[GUNMETAL, GOLD, BLACK])
}
