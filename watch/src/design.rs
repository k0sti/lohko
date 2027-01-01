//! Dimensions and finishes shared by the studio and octree builders.
use std::f32::consts::{FRAC_PI_2, PI};

pub(crate) type Finish = [u8; 4];
// Last byte is 1 + 20 * roughness + 21 * (4 * metallic).
pub(crate) const STEEL: Finish = [180, 184, 188, 85 + 7];
pub(crate) const POLISH: Finish = [225, 228, 230, 85 + 2];
pub(crate) const BLACK: Finish = [29, 34, 39, 85 + 9];
pub(crate) const LUME: Finish = [221, 231, 211, 1 + 18];
pub(crate) const PAINT: Finish = [180, 203, 202, 1 + 18];
pub(crate) const ORANGE: Finish = [255, 88, 14, 1 + 10];
pub(crate) const GOLD: Finish = [224, 152, 59, 64 + 6];
pub(crate) const GILT: Finish = [255, 207, 116, 85 + 4];
pub(crate) const GUNMETAL: Finish = [63, 72, 81, 64 + 10];
pub(crate) const RUBY: Finish = [175, 9, 41, 22 + 3];

const TRAIN: [(u32, f32); 7] = [
    (21, 0.),
    (18, 0.),
    (14, FRAC_PI_2),
    (20, 2.78),
    (14, PI),
    (15, 3.83),
    (17, 5.06),
];

/// Pitch circles, meshing phase and angular step of the seven moving wheels.
pub(crate) fn wheels() -> impl Iterator<Item = (u32, glam::Vec3, f32, f32)> {
    let mut at = glam::vec3(0., 0., -0.183);
    let mut phase = 0.;
    let mut previous = 0.;
    let mut direction = 1.;
    TRAIN.into_iter().map(move |(teeth, angle)| {
        let count = teeth as f32;
        if previous > 0. {
            at += glam::vec3(angle.cos(), angle.sin(), 0.) * (0.01 * (previous + count));
            phase = angle + PI - (PI - (angle - phase) * previous) / count;
        }
        let step = direction * std::f32::consts::TAU / count;
        direction = -direction;
        previous = count;
        (teeth, at, phase, step)
    })
}

pub(crate) const HANDS: [(f32, f32, f32); 3] = [
    (0.498, 0.083, 0.026),
    (0.713, 0.057, 0.049),
    (0.768, 0.013, 0.068),
];

pub(crate) fn inlay_radius(teeth: u32) -> f32 {
    0.01 * teeth as f32 - 0.013 - 0.0105
}

pub(crate) fn wheel_rim(teeth: u32) -> [(f32, f32); 7] {
    let radius = teeth as f32 * 0.01;
    let bore = radius * 0.69;
    let root = radius - 0.013;
    [
        (bore, -0.018),
        (root, -0.018),
        (root, 0.014),
        (root - 0.004, 0.018),
        (bore + 0.005, 0.018),
        (bore, 0.013),
        (bore, -0.018),
    ]
}

pub(crate) const BACK: &[(f32, f32)] = &[
    (0., -0.42),
    (0.81, -0.42),
    (0.88, -0.39),
    (0.90, -0.355),
    (0.889, -0.337),
    (0., -0.337),
];
pub(crate) const COLLAR: &[(f32, f32)] = &[
    (0.84, -0.29),
    (0.84, -0.105),
    (0.819, -0.097),
    (0.796, -0.106),
    (0.796, -0.274),
    (0.773, -0.29),
];
pub(crate) const WALL: &[(f32, f32)] = &[
    (0.84, -0.34),
    (0.90, -0.355),
    (0.97, -0.33),
    (1., -0.30),
    (1., -0.085),
    (0.98, -0.064),
    (0.84, -0.064),
    (0.84, -0.34),
];
pub(crate) const BEZEL: &[(f32, f32)] = &[
    (0.98, -0.064),
    (0.96, -0.05),
    (0.96, -0.035),
    (0.98, -0.03),
    (0.99, -0.019),
    (0.99, 0.038),
    (0.96, 0.067),
    (0.872, 0.085),
    (0.85, 0.077),
    (0.845, 0.062),
    (0.831, 0.06),
    (0.811, -0.012),
    (0.805, -0.02),
    (0.805, -0.064),
    (0.98, -0.064),
];
pub(crate) fn bezel_finish(edge: usize) -> Finish {
    match edge {
        3..=5 | 7..=8 => POLISH,
        6 => STEEL,
        _ => BLACK,
    }
}

pub(crate) fn logo(mut line: impl FnMut(glam::Vec3, glam::Vec3)) {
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
            let d = glam::vec3(x1 - x0, y1 - y0, 0.);
            line(glam::vec3(x + 0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.), d);
        }
    }
}
