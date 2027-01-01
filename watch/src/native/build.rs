//! Fields use metres. The flat stock and editable dial use 1/128 m units.
//! Rounded profiles use a tangent plane in each surface cell.
use super::*;
use crate::design;
use lohko_render::field;

// Only the smallest lettering and indices use the finest spacing.
pub(super) const UNIT: i8 = -9;
pub(super) const STEEL: u16 = 0;
pub(super) const SILVER: u16 = 1;
const DARK: u16 = 2;
pub(super) const STRAP: u16 = 3;
const THREAD: u16 = 4;
const LUME: u16 = 5;
const ORANGE: u16 = 6;
pub(super) const GOLD: u16 = 7;
const RUBY: u16 = 8;
const GLASS: u16 = 9;
pub(super) const FACE: u16 = 10;
const BLUE: u16 = 11;
pub(super) const BURN: u16 = 12;
pub(super) const HOT: u16 = 13;
const PAINT: u16 = 14;
pub(super) const GILT: u16 = 15;
const COPPER: u16 = 16;
pub(super) const FINISHES: [[u8; 4]; 17] = [
    design::STEEL,
    design::POLISH,
    design::BLACK,
    [98, 50, 27, 17],
    [201, 163, 112, 19],
    design::LUME,
    design::ORANGE,
    design::GOLD,
    design::RUBY,
    [248, 251, 255, 4],
    [18, 68, 70, 53],
    design::GUNMETAL,
    [44, 18, 8, 39],
    [255, 129, 20, 0],
    design::PAINT,
    design::GILT,
    [194, 114, 64, 49],
];

fn block(tree: &mut Octree, w: &mut World, lo: [i64; 3], hi: [i64; 3], mat: u16) {
    let node = tree.solid(mat);
    assert!(w.fill(tree, lo, hi, node));
}

// Extrude runs with the same material together.
fn layer(
    tree: &mut Octree,
    w: &mut World,
    r: i64,
    z: [i64; 2],
    sample: impl Fn(Vec2) -> Option<u16>,
) {
    for y in -r..r {
        let mut start = -r;
        let mut prev = None;
        for x in -r..=r {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let next = if x == r { None } else { sample(at) };
            if prev != next {
                if let Some(mat) = prev {
                    block(tree, w, [start, y, z[0]], [x, y + 1, z[1]], mat);
                }
                start = x;
                prev = next;
            }
        }
    }
}

fn ring(tree: &mut Octree, w: &mut World, inner: f32, outer: f32, z: [i64; 2], mat: u16) {
    layer(tree, w, outer.ceil() as i64, z, |p| {
        (inner * inner..outer * outer)
            .contains(&p.length_squared())
            .then_some(mat)
    });
}

// Bias the root so that the uncut face is a multiple of eight cells
// thick on an octant boundary. Most of it then stays coarse while carving.
pub(super) fn dial_frame() -> Frame {
    Frame::new(1, -7, [-128, -128, -130]).unwrap()
}

// Signed distance to a closed lathe section. For shading, prefer the
// segment facing the contour facet at a shared rim.
fn section(path: &[(f32, f32)], q: Vec2, face: Vec2) -> (f32, usize, Vec2, f32) {
    let mut best = f32::INFINITY;
    let mut inside = false;
    let mut edge = 0;
    let mut normal = Vec2::ZERO;
    let mut along = 0.;
    for (i, pair) in path.windows(2).enumerate() {
        let a = Vec2::from(pair[0]);
        let b = Vec2::from(pair[1]);
        let d = b - a;
        if (q.y < a.y) != (q.y < b.y) && q.x < a.x + (q.y - a.y) * d.x / d.y {
            inside = !inside;
        }
        let v = ((q - a).dot(d) / d.length_squared()).clamp(0., 1.);
        let n = -d.perp().normalize();
        let error = q.distance_squared(a + d * v) - 0.00006 * n.dot(face);
        if error < best {
            best = error;
            edge = i;
            normal = n;
            along = v;
        }
    }
    (
        best.max(0.).sqrt() * if inside { -1. } else { 1. },
        edge,
        normal,
        along,
    )
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ring {
    Case,
    Bezel,
    Back,
    Collar,
}

impl Ring {
    fn path(self) -> &'static [(f32, f32)] {
        match self {
            Self::Case => design::WALL,
            Self::Bezel => design::BEZEL,
            Self::Back => design::BACK,
            Self::Collar => design::COLLAR,
        }
    }

    fn finish(self, edge: usize) -> u16 {
        if self == Self::Bezel {
            match design::bezel_finish(edge) {
                design::POLISH => SILVER,
                design::BLACK => DARK,
                _ => STEEL,
            }
        } else {
            STEEL
        }
    }

    pub(super) fn shade(self, p: Vec3, face: Vec3) -> (Vec3, [u8; 4]) {
        let radial = p.truncate().normalize_or_zero().extend(0.);
        let (_, edge, mut n, along) = section(
            self.path(),
            Vec2::new(p.truncate().length(), p.z),
            Vec2::new(face.dot(radial), face.z),
        );
        let mat = self.finish(edge);
        let crown = if mat == STEEL { 0.11 } else { 0.035 };
        n -= n.perp() * ((0.5 - along) * crown);
        (radial * n.x + Vec3::Z * n.y, FINISHES[mat as usize])
    }
}

fn turned(tree: &mut Octree, ring: Ring) -> World {
    field::bake(tree, Frame::centred(1, -7).unwrap(), 0.0625, 0.0006, |p| {
        let (d, edge, ..) = section(
            ring.path(),
            Vec2::new(p.truncate().length(), p.z),
            Vec2::ZERO,
        );
        (d, ring.finish(edge))
    })
}

fn back(tree: &mut Octree) -> World {
    field::bake(tree, Frame::centred(1, -6).unwrap(), 0.125, 0.001, |p| {
        let r = p.truncate().length();
        let lower = (-0.42 - p.z).max((r - 0.81) * 0.394 - (p.z + 0.42) * 0.919);
        let side = ((r - 0.88) * 0.868 - (p.z + 0.39) * 0.496)
            .max((r - 0.9) * 0.853 + (p.z + 0.355) * 0.522);
        (lower.max(side).max(p.z + 0.337), STEEL)
    })
}

fn crown(tree: &mut Octree) -> World {
    field::bake(tree, Frame::centred(2, -8).unwrap(), 0.03125, 0.0003, |p| {
        let xy = Vec2::new(p.y, p.z + 0.187);
        let x = p.x - 0.97;
        let r = xy.length();
        let stem = (r - 0.11).max((x - 0.035).abs() - 0.035);
        let body = chamfer(r - 0.154, x - 0.127, 0.065, 0.016)
            .max((r - 0.140 + 0.062 - x) * std::f32::consts::FRAC_1_SQRT_2);
        let cap = (r - 0.102).max((x - 0.192).abs() - 0.004);
        let q = sector(xy, 40);
        let flute = chamfer(
            (q.y.abs() - 0.0075).max((q.x - 0.153).abs() - 0.008),
            x - 0.127,
            0.0515,
            0.004,
        );
        let d = stem.min(body).min(cap).min(flute);
        (d, if d == flute { SILVER } else { STEEL })
    })
}

fn strap(tree: &mut Octree) -> World {
    let mut w = field::bake(tree, Frame::centred(4, -5).unwrap(), 0.125, 0.0015, |p| {
        let t = (p.x / 0.48).clamp(-1., 1.);
        let top = -0.141 - 0.056 * t * t - 0.127 * t.powi(8);
        let slope = 0.24 * t + 2.1 * t.powi(7);
        let height = ((p.z - top) / (1. + slope * slope).sqrt()).max(-0.435 - p.z);
        (
            height
                .max(p.x.abs() - 0.48)
                .max((p.y.abs() - 2.55).abs() - 1.59),
            STRAP,
        )
    });
    assert!(w.refine(-7));
    for side in [-1, 1] {
        for x in [-50, 50] {
            for i in 0..26 {
                let y = side * (128. * (1.083 + i as f32 * 0.12)).round() as i64;
                block(
                    tree,
                    &mut w,
                    [x - 1, y - 6, -27],
                    [x + 1, y + 6, -23],
                    THREAD,
                );
            }
        }
    }
    let lugs = field::bake(tree, Frame::centred(2, -7).unwrap(), 0.0625, 0.0006, |p| {
        let end = ((p.y.abs() - 0.668) / 0.51).clamp(0., 1.);
        let x = p.x.abs() / (1. + 0.11 * (1. - end));
        let z = p.z + 0.082 * end * end;
        let side = ((x - 0.544).abs() - 0.064).max((p.y.abs() - 0.923).abs() - 0.255);
        (chamfer(side, z + 0.217, 0.121, 0.026), STEEL)
    });
    overlay(tree, &mut w, lugs);
    w
}

fn crystal(tree: &mut Octree) -> World {
    // Clear the hands with a flat centre. The edge slopes down into
    // the bezel seat, keeping the side of the glass below the rim.
    field::bake(tree, Frame::centred(1, -6).unwrap(), 0.0625, 0.0005, |p| {
        let r = p.truncate().length();
        let top = 0.112 - (r - 0.765).max(0.) * 0.52;
        let height = ((p.z - top + 0.011).abs() - 0.011) / (1.0_f32 + 0.52 * 0.52).sqrt();
        ((r - 0.850).max(height), GLASS)
    })
}

// Rotate into the nearest repeated sector, measured from the +X ray.
fn sector(p: Vec2, repeat: u32) -> Vec2 {
    let step = TAU / repeat as f32;
    let angle = (p.y.atan2(p.x) / step).round() * step;
    Vec2::from_angle(-angle).rotate(p)
}

fn chamfer(side: f32, z: f32, half: f32, bevel: f32) -> f32 {
    let cap = z.abs() - half;
    side.max(cap)
        .max((side + z - half + bevel) * std::f32::consts::FRAC_1_SQRT_2)
}

fn markings(tree: &mut Octree) -> World {
    let mut logo = Vec::new();
    design::logo(|c, d| {
        logo.push((
            c.truncate() + Vec2::Y * 0.37,
            d.truncate().normalize(),
            Vec2::new(0.5 * d.length() + 0.004, 0.005),
        ));
    });
    field::bake(
        tree,
        Frame::centred(1, UNIT).unwrap(),
        0.03125,
        0.00015,
        |p| {
            let xy = p.truncate();
            let r = xy.length();
            // Skip the centre and the space behind the markings before
            // evaluating individual strokes or polar sectors.
            let bounds = (p.z.abs() - 0.023).max((r - 0.55).abs() - 0.26);
            if bounds > 0.03 {
                return (bounds, PAINT);
            }
            let ink = (p.z + 0.015).abs() - 0.002;
            if r < 0.5 {
                let mut dist = 1_f32;
                for &(centre, axis, half) in &logo {
                    let v = Vec2::new(axis.x, -axis.y).rotate(xy - centre);
                    dist = dist.min((v.abs() - half).max_element());
                }
                return (dist.max(ink).min(0.56 - r), LUME);
            }
            let major = sector(xy, 12);
            let x = if p.y > 0. && p.x.abs() < 0.268 * p.y {
                major.y.abs() - 0.037
            } else {
                major.y
            };
            let mark = Vec2::new(x, major.x - 0.65).abs();
            let side = (mark - Vec2::new(0.0325, 0.0855)).max_element();
            let hour = chamfer(side, p.z + 0.003, 0.017, 0.011);
            let q = sector(xy, 120);
            let tick = sector(xy, 60);
            let minor = (tick.y.abs() - 0.0035).max((tick.x - 0.777).abs() - 0.015);
            let half = (q.y.abs() - 0.0015).max((q.x - 0.786).abs() - 0.0065);
            let long = (major.y.abs() - 0.008).max((major.x - 0.7705).abs() - 0.0215);
            let paint = minor.min(half).min(long).max(ink);
            if paint < hour {
                (paint, PAINT)
            } else {
                (
                    hour,
                    if p.z > 0.008 && mark.x < 0.016 && mark.y < 0.0695 {
                        LUME
                    } else {
                        SILVER
                    },
                )
            }
        },
    )
}

// Use the lathe normal near the turned rim. Teeth and spokes each have
// their own local axes and a 45 degree chamfer above their straight sides.
pub(super) fn wheel_normal(teeth: u32, p: Vec3, face: Vec3) -> Vec3 {
    let xy = p.truncate();
    let radius = xy.length();
    let rim = design::wheel_rim(teeth);
    let bore = rim[0].0;
    let root = rim[1].0;
    if (bore - 0.001..=root + 0.001).contains(&radius) {
        let radial = xy.normalize().extend(0.);
        let (_, _, mut n, along) = section(
            &rim,
            Vec2::new(radius, p.z),
            Vec2::new(face.dot(radial), face.z),
        );
        n -= n.perp() * ((0.5 - along) * 0.035);
        let candidate = radial * n.x + Vec3::Z * n.y;
        if candidate.dot(face) > 0.75 {
            return candidate;
        }
    }
    let dir = if radius >= root {
        let step = TAU / teeth as f32;
        Vec2::from_angle((xy.y.atan2(xy.x) / step).round() * step)
    } else if radius < bore && radius > 0.047 {
        let step = TAU / 6.;
        Vec2::from_angle((xy.x.atan2(-xy.y) / step).round() * step)
    } else {
        return face;
    };
    let a = dir.dot(face.truncate());
    let b = dir.perp_dot(face.truncate());
    let flat = if a.abs() > b.abs() {
        dir * a.signum()
    } else {
        dir.perp() * b.signum()
    };
    if face.z.abs() > 0.92 {
        Vec3::Z * face.z.signum()
    } else if face.z > 0.38 {
        flat.extend(1.)
    } else {
        flat.extend(0.)
    }
}

pub(super) fn wheel(tree: &mut Octree, teeth: u32) -> World {
    wheel_body(tree, teeth, true)
}

pub(super) fn wheel_body(tree: &mut Octree, teeth: u32, spokes: bool) -> World {
    let r = 0.01 * teeth as f32;
    let bore = r * 0.69;
    let root = r - 0.013;
    // Keep the broad sides at 1/256. Resolve the bevels and narrow gilt
    // stripe on top at 1/512. Larger planes can skip the entire stripe.
    field::bake_adaptive(
        tree,
        Frame::centred(0, UNIT).unwrap(),
        1. / 256.,
        0.0004,
        |p, side| side > 1. / 256. || p.z > 0.008,
        |p| {
            let xy = p.truncate();
            let radius = xy.length();
            let bounds = (radius - r - 0.012).max(p.z.abs() - 0.022);
            if bounds > 0.02 {
                return (bounds, GOLD);
            }
            let rim = chamfer((radius - root).max(bore - radius), p.z, 0.018, 0.004);
            let hub = chamfer(radius - 0.047, p.z - 0.0015, 0.0195, 0.005);
            let spoke = sector(xy.perp(), 6);
            let arm = chamfer(
                (spoke.y.abs() - 0.013).max(spoke.x - bore - 0.006),
                p.z,
                0.0135,
                0.004,
            );
            let body = if spokes {
                rim.min(hub).min(arm)
            } else {
                rim.min(hub)
            };
            let tooth = sector(xy, teeth);
            let side = (tooth.y.abs() - 0.013).max((tooth.x - r + 0.003).abs() - 0.014);
            let tip = chamfer(side, p.z, 0.0155, 0.004);
            let gilt = tip < body
                || (p.z > 0.014 && (radius - design::inlay_radius(teeth)).abs() < 0.0016);
            (body.min(tip), if gilt { GILT } else { GOLD })
        },
    )
}

// Keep the low-resolution plate and the bearings in one articulated root.
// Combining independent fields avoids sampling every tiny screw across the
// full diameter of the case at the finest spacing.
fn overlay(tree: &mut Octree, base: &mut World, detail: World) {
    assert!(base.paste(
        tree,
        detail.root,
        detail.frame.root(),
        detail.frame.unit(),
        detail.frame.corner(),
        lohko::Paste::Add { detail: 0 }
    ));
}

fn bed(tree: &mut Octree) -> World {
    let mut w = field::bake(tree, Frame::centred(1, -7).unwrap(), 0.0625, 0.0007, |p| {
        let r = p.truncate().length();
        let side = (r - 0.818).abs() - 0.022;
        let d = side
            .max(-0.29 - p.z)
            .max(p.z + 0.097 + (r - 0.819).abs() * 0.38);
        (
            d,
            if r < 0.801 && (p.z + 0.16).abs() < 0.012 {
                GILT
            } else {
                STEEL
            },
        )
    });
    ring(tree, &mut w, 0., 103., [-44, -36], BLUE);
    // Turn the thin raised rings on the plate in a single finer layer.
    // Its two boundaries are tangent cuts in the native octree.
    assert!(w.refine(-8));
    const SCALE: f32 = 256.;
    const HALF_WIDTH: f32 = 0.003 * SCALE;
    for y in -203..203 {
        for x in -203..203 {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let r = at.length() / SCALE;
            let index = ((0.787 - r) / 0.047).round();
            if !(0. ..=15.).contains(&index) {
                continue;
            }
            let delta = (r - (0.787 - 0.047 * index)) * SCALE;
            // Skip the cell if even its nearest corner cannot reach the ring.
            if delta.abs() > HALF_WIDTH + std::f32::consts::FRAC_1_SQRT_2 {
                continue;
            }
            let normal = (at.normalize() * delta.signum()).extend(0.);
            let point = Vec3::splat(0.5) + normal * (HALF_WIDTH - delta.abs());
            let cut = tree.plane(
                point.as_dvec3().to_array(),
                normal.as_dvec3().to_array(),
                DARK,
            );
            if cut != Link::EMPTY {
                assert!(w.fill(tree, [x, y, -72], [x + 1, y + 1, -71], cut));
            }
        }
    }
    for i in 0..8 {
        let c = Vec2::from_angle(TAU * (i as f32 + 0.5) / 8.) * 47.2;
        let [x, y] = (c.round().as_i64vec2() * 4).to_array();
        block(
            tree,
            &mut w,
            [x - 16, y - 16, -72],
            [x + 16, y + 16, -52],
            GOLD,
        );
        block(
            tree,
            &mut w,
            [x - 12, y - 12, -52],
            [x + 12, y + 12, -44],
            DARK,
        );
    }
    w
}

fn mounts(tree: &mut Octree, centres: &[Vec2], pivot: Vec2, axle: Vec2) -> World {
    let end = Vec2::new(0.555, -0.395);
    let bridges = [
        (centres[2], centres[3]),
        (centres[5], centres[6]),
        (axle, end),
    ]
    .map(|(a, b)| {
        let d = b - a;
        (
            (a + b) * 0.5,
            Vec2::new(d.x, -d.y).normalize(),
            d.length() * 0.5,
        )
    });
    let mut pins = vec![
        (axle, true, -0.109),
        (end, false, -0.109),
        (pivot, true, -0.108),
    ];
    for (i, &p) in centres.iter().enumerate() {
        pins.push((p, i % 2 == 0, -0.109));
    }
    for i in 0..8 {
        pins.push((
            Vec2::from_angle(TAU * (i as f32 + 0.5) / 8.) * 0.738,
            false,
            -0.165,
        ));
    }
    field::bake(tree, Frame::centred(1, -9).unwrap(), 0.03125, 0.001, |p| {
        let mut d = 10_f32;
        let mut mat = STEEL;
        for &(c, axis, half) in &bridges {
            let q = axis.rotate(p.truncate() - c).abs();
            let side = (q.x - half - 0.0455).max(q.y - 0.0565);
            let dist = chamfer(side, p.z + 0.109, 0.019, 0.013);
            if dist < d {
                d = dist;
                mat = if q.y < 0.006 && q.x < half - 0.0275 && p.z > -0.10 {
                    BLUE
                } else {
                    STEEL
                };
            }
        }
        for &(centre, stone, height) in &pins {
            let xy = p.truncate() - centre;
            let r = xy.length();
            if r - 0.039 >= d {
                continue;
            }
            let z = p.z - height;
            let shaft = (r - 0.029).max(-z - 0.148).max(z);
            let head = chamfer(r - 0.038, z - 0.009, 0.009, 0.005);
            let cap = if stone {
                (r - 0.024).max(z - 0.031 + r * 0.48).max(0.015 - z)
            } else {
                f32::INFINITY
            };
            // A recess with its own floor and walls keeps the diagonal
            // sides of the screw slot straight even at close range.
            let slot = if stone {
                f32::INFINITY
            } else {
                let axis = Vec2::from_angle(centre.x * 14. + centre.y * 8.);
                (xy.dot(axis).abs() - 0.028)
                    .max(xy.perp_dot(axis).abs() - 0.0045)
                    .max(0.0145 - z)
            };
            let dist = shaft.min(head.max(-slot)).min(cap);
            if dist < d {
                d = dist;
                mat = if stone && z >= 0.017 && r < 0.024 {
                    if r < 0.008 { GILT } else { RUBY }
                } else if -slot >= head {
                    DARK
                } else {
                    SILVER
                };
            }
        }
        (d, mat)
    })
}

fn balance(tree: &mut Octree) -> World {
    field::bake(
        tree,
        Frame::centred(0, -8).unwrap(),
        0.03125,
        0.00045,
        |p| {
            let xy = p.truncate();
            let r = xy.length();
            let rim = chamfer((r - 0.2625).abs() - 0.0135, p.z - 0.0015, 0.0165, 0.006);
            let q = sector(-xy.perp(), 3);
            let bar = chamfer(
                (q.x - 0.26).max(q.y.abs() - 0.0165),
                p.z + 0.004,
                0.011,
                0.005,
            );
            let q = sector(xy, 12);
            let bolt = chamfer(
                (q.x - 0.259).abs().max(q.y.abs()) - 0.0115,
                p.z - 0.019,
                0.006,
                0.004,
            );
            let pitch = 0.202 / 7.;
            let phase = r - 0.0275 - xy.y.atan2(xy.x) * pitch / TAU;
            let spiral = (phase - pitch * (phase / pitch).round()).abs() - 0.0045;
            let spring = spiral
                .max(0.023 - r)
                .max(r - 0.234)
                .max((p.z - 0.016).abs() - 0.0025);
            let d = spring.min(rim).min(bar).min(bolt);
            (
                d,
                if d == spring {
                    COPPER
                } else if d == bolt {
                    STEEL
                } else if d == bar {
                    GOLD
                } else {
                    GILT
                },
            )
        },
    )
}

fn hand(tree: &mut Octree, length: f32, width: f32, z: f32, second: bool) -> World {
    field::bake(tree, Frame::centred(1, -8).unwrap(), 0.03125, 0.0002, |p| {
        let hub = (p.truncate().length() - 0.75 * width).max((p.z - z).abs() - 0.012);
        let end = if second { -0.205 } else { 0. };
        let tip = if second { length + 0.025 } else { length };
        let side = (p.x.abs() - width * 0.5).max(p.y - tip).max(end - p.y);
        let (body, mat) = if second {
            let tail = ((p.truncate() + Vec2::Y * 0.204).length() - 0.0325).abs() - 0.0075;
            (
                chamfer(side, p.z - z, 0.0045, 0.003).min(tail.max((p.z - z).abs() - 0.005)),
                ORANGE,
            )
        } else {
            let lume = p.z > z
                && p.x.abs() < (width - 0.031) * 0.5
                && (p.y - length * 0.54).abs() < length * 0.5 - 0.06;
            (
                chamfer(side, p.z - z, 0.01, 0.009),
                if lume { LUME } else { SILVER },
            )
        };
        if hub < body {
            (hub, STEEL)
        } else {
            (body, mat)
        }
    })
}

pub(super) fn make() -> (Octree, Model, Vec<Role>) {
    let mut tree = Octree::new(Symmetry::None);
    let mut limbs = Vec::new();
    let mut roles = Vec::new();
    let mut add = |name: &str, w: World, role: Role, pivot: Vec3| {
        debug_assert!(w.frame.unit() >= UNIT);
        let (low, _) = w.frame.place(&lohko::Address::root());
        limbs.push(lohko::Limb {
            name: name.to_string(),
            link: w.root,
            level: w.frame.root(),
            pivot: pivot.as_dvec3().to_array(),
            corner: (glam::DVec3::from(low) + pivot.as_dvec3()).to_array(),
            parent: (!roles.is_empty()).then_some(0),
        });
        roles.push(role);
    };
    add("back", back(&mut tree), Role::Fixed, Vec3::ZERO);
    add("strap", strap(&mut tree), Role::Fixed, Vec3::ZERO);
    add(
        "case",
        turned(&mut tree, Ring::Case),
        Role::Wall,
        Vec3::ZERO,
    );
    add("crown", crown(&mut tree), Role::Wall, Vec3::ZERO);
    add(
        "bezel",
        turned(&mut tree, Ring::Bezel),
        Role::Front,
        Vec3::ZERO,
    );
    add("indices", markings(&mut tree), Role::Front, Vec3::ZERO);
    add("crystal", crystal(&mut tree), Role::Glass, Vec3::ZERO);
    for ((len, width, z), (name, period)) in
        design::HANDS
            .into_iter()
            .zip([("hour", 43200.), ("minute", 3600.), ("second", 60.)])
    {
        add(
            name,
            hand(&mut tree, len, width, z, name == "second"),
            Role::Hand(period),
            Vec3::ZERO,
        );
    }
    let mut centres = Vec::new();
    for (i, (teeth, at, phase, step)) in design::wheels().enumerate() {
        add(
            &format!("wheel-{i}"),
            wheel(&mut tree, teeth),
            Role::Gear(teeth, phase, 1.6 * step),
            at,
        );
        centres.push(at.truncate());
    }
    let pivot = Vec2::new(-0.246, -0.404);
    add(
        "balance",
        balance(&mut tree),
        Role::Balance,
        pivot.extend(-0.155),
    );
    let axle = Vec2::new(0.29, -0.414);

    add(
        "barrel",
        wheel(&mut tree, 24),
        Role::Gear(24, 0., -0.224),
        axle.extend(-0.243),
    );
    let mut bed = bed(&mut tree);
    let mounts = mounts(&mut tree, &centres, pivot, axle);
    overlay(&mut tree, &mut bed, mounts);
    add("mainplate", bed, Role::Train, Vec3::ZERO);
    // Last so that carving a new root only changes the final GPU buffer range.
    let mut dial = World::new(dial_frame());
    ring(&mut tree, &mut dial, 0., 104., [-10, -2], FACE);
    add("dial", dial, Role::Dial, Vec3::ZERO);
    let mut model = Model::new(limbs).unwrap();
    World::sweep(&mut tree, &mut [], std::slice::from_mut(&mut model));
    (tree, model, roles)
}
