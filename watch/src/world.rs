//! Parametric watch in dial radii, +Z towards the glass. Sample the surfaces
//! once, then move the parts separately and deform only the dial.

mod ident;
mod movement;
mod torch;

use glam::{Quat, Vec2, Vec3, vec3};
use lohko_render::{
    draw::{Mirror, Renderer},
    light::{Light, Sky},
    mesh::Vertex,
    models::{Bend, Library, Loose},
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

type Finish = [u8; 4];
// Last byte is 1 + 20 * roughness + 21 * (4 * metallic).
const STEEL: Finish = [180, 184, 188, 85 + 7];
const POLISH: Finish = [225, 228, 230, 85 + 2];
const BLACK: Finish = [29, 34, 39, 85 + 9];
const LUME: Finish = [221, 231, 211, 1 + 18];
const PAINT: Finish = [180, 203, 202, 1 + 18];
const ORANGE: Finish = [255, 88, 14, 1 + 10];
const FLOOR: f32 = -0.44;

pub const MIRROR: Mirror = Mirror {
    point: glam::DVec3::new(0.0, 0.0, FLOOR as f64),
    normal: Vec3::Z,
};

#[derive(Default)]
struct Builder {
    models: Library,
    origin: Vec3,
    rotation: Quat,
}

impl Builder {
    fn end(&mut self) -> usize {
        let start = self.models.ranges.last().map_or(0, |(i, n)| i + n);
        self.models
            .ranges
            .push((start, self.models.indices.len() as u32 - start));
        self.models.ranges.len() - 1
    }

    fn grid(&mut self, w: u32, h: u32, sample: impl Fn(f32, f32) -> (Vec3, Vec3, Finish)) {
        let first = self.models.vertices.len() as u32;
        for j in 0..=h {
            for i in 0..=w {
                let (p, n, color) = sample(i as f32 / w as f32, j as f32 / h as f32);
                self.models.vertices.push(Vertex {
                    position: (self.origin + self.rotation * p).to_array(),
                    normal: (self.rotation * n)
                        .extend(0.0)
                        .to_array()
                        .map(|v| (127.0 * v).round() as i8),
                    color,
                });
                if i < w && j < h {
                    let a = first + j * (w + 1) + i;
                    let b = a + w + 1;
                    self.models.indices.extend([a, a + 1, b, b, a + 1, b + 1]);
                }
            }
        }
    }

    // Follow the cross section from the outside in.
    fn turn(&mut self, steps: u32, profile: &[(f32, f32)], finish: Finish) {
        for pair in profile.windows(2) {
            let [(r, z), (s, t)] = [pair[0], pair[1]];
            self.grid(steps, 1, |u, v| {
                let (y, x) = (TAU * u).sin_cos();
                let radial = vec3(x, y, 0.);
                let normal = (radial * (t - z) + Vec3::Z * (r - s)).normalize();
                // Slight crown on the machined surfaces catches the strip lights.
                let crown = if finish == STEEL { 0.11 } else { 0.035 };
                let normal = (normal
                    + (radial * normal.z - Vec3::Z * normal.dot(radial)) * (0.5 - v) * crown)
                    .normalize();
                (
                    radial * (r + (s - r) * v) + Vec3::Z * (z + (t - z) * v),
                    normal,
                    finish,
                )
            });
        }
    }

    // A bar with a chamfer all around the top.
    fn bar(&mut self, centre: Vec3, size: Vec3, bevel: f32, finish: Finish) {
        let corner = |i: usize, inset: f32, height: f32| {
            let x = [-1., 1., 1., -1.][i % 4];
            let y = [-1., -1., 1., 1.][i % 4];
            centre
                + vec3(
                    x * (size.x * 0.5 - inset),
                    y * (size.y * 0.5 - inset),
                    height,
                )
        };
        let z = size.z * 0.5;
        let mut face = |[a, b, c, d]: [Vec3; 4]| {
            let n = (b - a).cross(d - a).normalize();
            self.grid(1, 1, |u, v| (a.lerp(b, u).lerp(d.lerp(c, u), v), n, finish));
        };
        face([0, 1, 2, 3].map(|i| corner(i, bevel, z)));
        if z == 0.0 {
            return;
        }
        face([3, 2, 1, 0].map(|i| corner(i, 0., -z)));
        for i in 0..4 {
            let a = corner(i, 0., z - bevel);
            let b = corner(i + 1, 0., z - bevel);
            face([corner(i, 0., -z), corner(i + 1, 0., -z), b, a]);
            if bevel > 0.0 {
                face([a, b, corner(i + 1, bevel, z), corner(i, bevel, z)]);
            }
        }
    }

    fn case(&mut self) {
        self.turn(
            192,
            &[
                (0., -0.42),
                (0.81, -0.42),
                (0.88, -0.39),
                (0.90, -0.355),
                (0.889, -0.337),
                (0., -0.337),
            ],
            STEEL,
        );
    }

    fn wall(&mut self) {
        self.turn(
            192,
            &[
                (0.84, -0.34),
                (0.90, -0.355),
                (0.97, -0.33),
                (1., -0.30),
                (1., -0.085),
                (0.98, -0.064),
                (0.84, -0.064),
                (0.84, -0.34),
            ],
            STEEL,
        );
    }

    fn bezel(&mut self) {
        self.turn(
            192,
            &[(0.98, -0.064), (0.96, -0.05), (0.96, -0.035), (0.98, -0.03)],
            BLACK,
        );
        self.turn(
            192,
            &[(0.98, -0.03), (0.99, -0.019), (0.99, 0.038), (0.96, 0.067)],
            POLISH,
        );
        self.turn(192, &[(0.96, 0.067), (0.872, 0.085)], STEEL);
        self.turn(
            192,
            &[(0.872, 0.085), (0.85, 0.077), (0.845, 0.062)],
            POLISH,
        );
        self.turn(
            192,
            &[
                (0.845, 0.062),
                (0.831, 0.06),
                (0.811, -0.012),
                (0.805, -0.02),
                (0.805, -0.064),
                (0.98, -0.064),
            ],
            BLACK,
        );
    }

    fn crown(&mut self) {
        // Fluted crown, with a polished cap.
        self.origin = vec3(0.97, 0., -0.187);
        self.rotation = Quat::from_rotation_y(FRAC_PI_2);
        self.turn(
            80,
            &[
                (0.11, 0.),
                (0.11, 0.059),
                (0.145, 0.063),
                (0.154, 0.077),
                (0.154, 0.176),
                (0.14, 0.192),
                (0.102, 0.196),
                (0.097, 0.19),
                (0., 0.19),
            ],
            STEEL,
        );
        for i in 0..40 {
            self.rotation =
                Quat::from_rotation_y(FRAC_PI_2) * Quat::from_rotation_z(TAU * i as f32 / 40.);
            self.bar(
                vec3(0., 0.153, 0.127),
                vec3(0.015, 0.016, 0.103),
                0.004,
                POLISH,
            );
        }
        self.origin = Vec3::ZERO;
        self.rotation = Quat::IDENTITY;
    }

    fn dial(&mut self) -> torch::Dial {
        self.turn(192, &[(0., -0.053), (0.82, -0.053), (0.82, -0.02)], BLACK);
        let first = self.models.vertices.len();
        // Radial brushing and the shadow inside the chapter ring.
        self.grid(512, 96, |u, v| {
            let (y, x) = (TAU * u).sin_cos();
            let r = 0.82 * (1. - v);
            let grain = (u * 12791.).sin();
            let gain = (1. - 0.65 * (r / 0.82).powi(8)) * (1. + 0.10 * grain);
            let c = |x: f32| (x * gain) as u8;
            let n = (Vec3::Z + vec3(-y, x, 0.) * (0.135 + 0.009 * grain)).normalize();
            (
                vec3(r * x, r * y, -0.02),
                n,
                [c(18.), c(68.), c(70.), 43 + 10],
            )
        });
        let dial = torch::Dial::new(first, &self.models.vertices[first..]);
        for i in 0..60 {
            self.rotation = Quat::from_rotation_z(TAU * i as f32 / 60.);
            let major = i % 5 == 0;
            let (w, h) = if major { (0.016, 0.043) } else { (0.007, 0.03) };
            self.bar(vec3(0., 0.792 - h * 0.5, -0.019), vec3(w, h, 0.), 0., PAINT);
            if major {
                let marks: &[f32] = if i == 0 { &[-0.037, 0.037] } else { &[0.] };
                for &x in marks {
                    self.bar(
                        vec3(x, 0.65, -0.003),
                        vec3(0.065, 0.171, 0.034),
                        0.011,
                        POLISH,
                    );
                    self.bar(vec3(x, 0.65, 0.015), vec3(0.032, 0.139, 0.), 0., LUME);
                }
            }
        }
        self.rotation = Quat::IDENTITY;
        self.logo(vec3(0., 0.37, -0.018), LUME);
        // Short graduation marks inside the minute track.
        for i in 0..120 {
            if i % 2 == 1 {
                self.rotation = Quat::from_rotation_z(TAU * i as f32 / 120.);
                self.bar(vec3(0., 0.786, -0.019), vec3(0.003, 0.013, 0.), 0., PAINT);
            }
        }
        self.rotation = Quat::IDENTITY;
        dial
    }

    fn logo(&mut self, at: Vec3, finish: Finish) {
        for (i, glyph) in "LOHKO".chars().enumerate() {
            let x = (i as f32 - 2.) * 0.09;
            let stroke = |i| match i {
                0 => (-0.024, 0.034),
                1 => (-0.024, -0.034),
                2 => (0.024, -0.034),
                3 => (0.024, 0.034),
                4 => (-0.024, 0.),
                5 => (0.024, 0.),
                _ => unreachable!(),
            };
            let lines: &[(i32, i32)] = match glyph {
                'L' => &[(0, 1), (1, 2)],
                'O' => &[(0, 1), (1, 2), (2, 3), (3, 0)],
                'H' => &[(0, 1), (4, 5), (2, 3)],
                _ => &[(0, 1), (4, 3), (4, 2)],
            };
            for &(a, b) in lines {
                let (x0, y0) = stroke(a);
                let (x1, y1) = stroke(b);
                let d = vec3(x1 - x0, y1 - y0, 0.);
                self.origin = at + vec3(x + 0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.);
                self.rotation = Quat::from_rotation_z(d.y.atan2(d.x));
                self.bar(Vec3::ZERO, vec3(d.length() + 0.008, 0.01, 0.), 0., finish);
            }
        }
        self.rotation = Quat::IDENTITY;
        self.origin = Vec3::ZERO;
    }

    fn strap(&mut self) {
        for side in [0., PI] {
            self.rotation = Quat::from_rotation_z(side);
            self.bar(
                vec3(0., 1.074, -0.264),
                vec3(1.13, 0.07, 0.07),
                0.018,
                BLACK,
            );
            let leather = [98, 50, 27, 1 + 16];
            self.bar(
                vec3(0., 2.55, -0.34),
                vec3(0.96, 3.18, 0.19),
                0.026,
                leather,
            );
            self.grid(36, 36, |u, v| {
                let t = 2. * u - 1.;
                let edge = t.powi(8);
                let z = -0.141 - 0.056 * t * t - 0.127 * edge;
                let n = vec3(0.24 * t + 2.1 * t.powi(7), 0., 1.).normalize();
                let fade = (0.55 + 3. * v).min(1.) * (1. - 0.45 * edge);
                (
                    vec3(t * 0.48, 0.96 + v * 3.18, z),
                    n,
                    [
                        (98. * fade) as u8,
                        (50. * fade) as u8,
                        (27. * fade) as u8,
                        17,
                    ],
                )
            });
            for x in [-1., 1.] {
                let first = self.models.vertices.len();
                self.bar(
                    vec3(0.544 * x, 0.923, -0.217),
                    vec3(0.128, 0.51, 0.242),
                    0.026,
                    STEEL,
                );
                for v in &mut self.models.vertices[first..] {
                    let end = (v.position[1].abs() - 0.668) / 0.51;
                    v.position[0] *= 1. + 0.11 * (1. - end);
                    v.position[2] -= 0.082 * end * end;
                    let sign = v.position[1].signum();
                    let n = Vec3::from_array([
                        v.normal[0] as f32,
                        v.normal[1] as f32,
                        v.normal[2] as f32,
                    ]);
                    let bent = (n + Vec3::Y * sign * end * 0.32 * n.z).normalize();
                    v.normal = bent.extend(0.).to_array().map(|x| (x * 127.).round() as i8);
                }
                self.bar(
                    vec3(0.387 * x, 2.61, -0.192),
                    vec3(0.034, 3.16, 0.),
                    0.,
                    [55, 30, 17, 19],
                );
                for i in 0..26 {
                    self.bar(
                        vec3(0.387 * x, 1.083 + i as f32 * 0.12, -0.189),
                        vec3(0.019, 0.093, 0.018),
                        0.007,
                        [201, 163, 112, 19],
                    );
                }
            }
        }
        self.rotation = Quat::IDENTITY;
    }
}

pub(crate) fn instance(model: usize) -> Loose {
    Loose {
        model,
        casts: model,
        middle: [0.; 3],
        size: [1.; 3],
        turn: Quat::IDENTITY.to_array(),
        own: false,
        block: false,
        dark: 0.,
        bend: Default::default(),
    }
}

pub struct Watch {
    back: Loose,
    wall: Loose,
    face: Loose,
    crystal: Loose,
    hands: [Loose; 3],
    cap: Loose,
    nozzle: Loose,
    movement: movement::Movement,
    dial: torch::Dial,
    ident: ident::Ident,
    parts: Vec<Loose>,
}

pub const CLOSED: f32 = 1.2;
pub const OPEN: f32 = -1.02;

pub fn lifted(lift: f32) -> Vec3 {
    // Lift clear of the winding stem before sliding off to the left.
    let slide = ((lift - 0.18) / 0.82).clamp(0., 1.);
    vec3(
        -2.28 * slide,
        0.,
        0.38 * (PI * lift).sin() - 0.372 * crate::ease((lift - 0.90) * 10.),
    )
}

pub fn world(renderer: &mut Renderer) -> Watch {
    let mut b = Builder::default();
    let Studio { nozzle, cap, floor } = studio(renderer, &mut b.models);
    b.case();
    b.strap();
    let back = instance(b.end());
    b.wall();
    b.crown();
    let wall = instance(b.end());
    b.bezel();
    let dial = b.dial();
    let face = instance(b.end());
    let movement = b.movement();
    let mut hands = [instance(0); 3];
    for (i, (length, width, z)) in [
        (0.498, 0.083, 0.026),
        (0.713, 0.057, 0.049),
        (0.768, 0.013, 0.068),
    ]
    .into_iter()
    .enumerate()
    {
        if i < 2 {
            b.bar(
                vec3(0., length * 0.5, z),
                vec3(width, length, 0.02),
                0.009,
                POLISH,
            );
            b.bar(
                vec3(0., length * 0.54, z + 0.011),
                vec3(width - 0.031, length - 0.12, 0.),
                0.,
                LUME,
            );
        } else {
            b.bar(
                vec3(0., (length - 0.18) * 0.5, z),
                vec3(width, length + 0.23, 0.009),
                0.003,
                ORANGE,
            );
            b.origin = vec3(0., -0.204, z);
            b.turn(
                32,
                &[
                    (0.04, -0.005),
                    (0.04, 0.005),
                    (0.025, 0.005),
                    (0.025, -0.005),
                ],
                ORANGE,
            );
            b.origin = Vec3::ZERO;
        }
        b.turn(
            48,
            &[
                (width * 0.75, z - 0.012),
                (width * 0.75, z + 0.012),
                (0., z + 0.012),
            ],
            STEEL,
        );
        hands[i] = instance(b.end());
    }
    // Shallow crystal. Its centre clears the second hand.
    let first = b.models.vertices.len();
    b.grid(128, 12, |u, v| {
        let r = 0.844 * (1. - v);
        let (y, x) = (TAU * u).sin_cos();
        let n = vec3(0.135 * x * r, 0.135 * y * r, 1.).normalize();
        (
            vec3(x * r, y * r, 0.115 - 0.0675 * r * r),
            n,
            [248, 251, 255, 1 + 3],
        )
    });
    for v in &mut b.models.vertices[first..] {
        v.normal[3] = 126;
    }
    let crystal = instance(b.end());

    let ident = b.ident();
    renderer.set_things(b.models);
    renderer.set_still(&[instance(floor)], &[1], Default::default());
    Watch {
        back,
        ident,
        wall,
        face,
        crystal,
        hands,
        movement,
        dial,
        cap,
        nozzle,
        parts: Vec::with_capacity(32),
    }
}

impl Watch {
    pub fn fresh(&mut self) {
        self.dial.reset();
    }

    pub fn burn(&mut self, a: Vec2, b: Vec2, time: f32, cut: f32) {
        self.dial.stroke(a, b, time, cut);
    }

    // Fill the material exposed by a plane crossing a turned part. The
    // intersection of an annulus and x = cut is one or two chords.
    fn section(&mut self, cut: f32, offset: Vec3, radii: [f32; 2], z: [f32; 2]) {
        let [inner, outer] = radii.map(|r| (r * r - cut * cut).max(0.).sqrt());
        if outer <= inner {
            return;
        }
        for y in [-outer, inner] {
            let mut cap = self.cap;
            cap.middle = (offset + vec3(cut, y, z[0])).to_array();
            cap.size = [1., outer - inner, z[1] - z[0]];
            self.parts.push(cap);
        }
    }

    pub fn tick(&mut self, renderer: &mut Renderer, seconds: f32, time: f32, pose: crate::Pose) {
        self.assemble(renderer, seconds, time, pose);
        renderer.set_loose(&self.parts, Default::default(), None);
    }

    pub(super) fn ad(
        &mut self,
        renderer: &mut Renderer,
        shot: &crate::Shot,
        aspect: f32,
        seconds: f32,
        hour: f64,
    ) {
        self.assemble(
            renderer,
            seconds,
            (hour.rem_euclid(12.) * 3600.) as f32,
            shot.pose,
        );
        self.ident
            .place(&mut self.parts, shot, aspect, hour, self.crystal.model);
        renderer.set_loose(&self.parts, Default::default(), None);
    }

    fn assemble(&mut self, renderer: &mut Renderer, seconds: f32, time: f32, pose: crate::Pose) {
        let crate::Pose {
            cut,
            lift,
            shift,
            torch,
            tip,
        } = pose;
        self.dial.update(renderer, seconds);
        self.parts.clear();
        self.parts.push(self.back);
        let offset = lifted(lift);
        let mut wall = self.wall;
        let slice = cut < CLOSED;
        if slice {
            wall.bend = Bend::section(Vec3::X, cut);
            self.section(cut, Vec3::ZERO, [0.84, 1.], [-0.33, -0.071]);
            self.section(cut, offset, [0.811, 0.979], [-0.063, 0.066]);
            self.section(cut, offset, [0., 0.812], [-0.053, -0.02]);
        }
        self.parts.push(wall);
        if slice || lift > 0. {
            self.movement.pose(&mut self.parts, seconds);
        }

        for (hand, period) in self.hands.iter_mut().zip([43200., 3600., 60.]) {
            hand.turn = Quat::from_rotation_z(-TAU * (time % period) / period).to_array();
        }
        if let Some(at) = tip {
            let mut nozzle = self.nozzle;
            nozzle.middle = (at.extend(-0.015) + offset).to_array();
            nozzle.turn =
                Quat::from_rotation_arc(Vec3::Z, vec3(0.72, 0.48, 0.60).normalize()).to_array();
            self.parts.push(nozzle);
        }
        let top = std::iter::once(self.crystal)
            .chain(self.hands)
            .filter(|_| !torch);
        for mut part in std::iter::once(self.face).chain(top) {
            part.middle = offset.to_array();
            if slice {
                part.bend = Bend::section(Quat::from_array(part.turn).inverse() * Vec3::X, cut);
            }
            self.parts.push(part);
        }
        for part in &mut self.parts {
            part.middle[0] += shift;
        }
    }
}

pub(crate) struct Studio {
    pub nozzle: Loose,
    pub cap: Loose,
    pub floor: usize,
}

pub(crate) fn studio(renderer: &mut Renderer, models: &mut Library) -> Studio {
    let mut b = Builder::default();
    b.grid(1, 1, |u, v| {
        (vec3(0., u, v), Vec3::X, [223, 160, 91, 43 + 10])
    });
    let cap = instance(b.end());

    b.turn(
        32,
        &[(0.002, 0.), (0.013, 0.048), (0.007, 0.128)],
        [112, 213, 255, 0],
    );
    b.turn(
        32,
        &[
            (0., 0.116),
            (0.027, 0.116),
            (0.035, 0.145),
            (0.035, 0.24),
            (0.046, 0.252),
            (0.046, 0.28),
        ],
        [207, 122, 69, 64 + 6],
    );
    b.turn(
        40,
        &[
            (0.046, 0.28),
            (0.052, 0.29),
            (0.052, 0.4),
            (0.07, 0.413),
            (0.07, 1.3),
            (0., 1.3),
        ],
        BLACK,
    );
    for i in 0..4 {
        let z = 0.29 + i as f32 * 0.025;
        b.turn(
            40,
            &[(0.052, z), (0.055, z + 0.004), (0.052, z + 0.014)],
            STEEL,
        );
    }
    let nozzle = instance(b.end());
    // Smoked glass over the virtual copy of the watch.
    let first = b.models.vertices.len();
    b.grid(48, 48, |u, v| {
        // More samples in the contact shadow than at the edges of the sheet.
        let axis = |u: f32| {
            let t = 2. * u - 1.;
            1.8 * t + 10.2 * t.powi(9) + 18. * t.powi(61)
        };
        let p = vec3(axis(u), axis(v), FLOOR);
        let distance = p.truncate().length().min(p.x.abs() + 0.5);
        let contact = 1. - 0.68 * (-5. * (distance - 0.98).max(0.)).exp();
        let shade = (1.1 - 0.5 * p.x + 0.35 * p.y).clamp(0.3, 2.2) * contact;
        (
            p,
            Vec3::Z,
            [
                (32. * shade) as u8,
                (37. * shade) as u8,
                (41. * shade) as u8,
                1 + 9,
            ],
        )
    });
    for v in &mut b.models.vertices[first..] {
        v.normal[3] = 67;
    }
    let floor = b.end();
    renderer.set_sky(Sky {
        colour: vec3(0.025, 0.031, 0.04),
        above: vec3(0.33, 0.37, 0.42),
        below: vec3(0.13, 0.13, 0.14),
        lights: vec![
            Light {
                to: vec3(1., -0.23, -1.34),
                colour: vec3(0.73, 0.76, 0.79),
                shadows: true,
            },
            Light {
                to: vec3(-1., 1., -0.5),
                colour: vec3(0.35, 0.29, 0.24),
                shadows: false,
            },
        ],
        ..Sky::default()
    });
    renderer.mirror = Some(MIRROR);
    renderer.effects.surfaces = true;
    renderer.effects.grain = true;
    *models = b.models;
    Studio { nozzle, cap, floor }
}
