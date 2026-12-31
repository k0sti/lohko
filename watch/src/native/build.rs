//! Model-space solids in 1/128 m units. Flat layers compress to solid nodes.
//! Rounded profiles use a tangent plane in each surface cell.
use super::*;

const STEEL: u16 = 0;
const SILVER: u16 = 1;
const DARK: u16 = 2;
const STRAP: u16 = 3;
const THREAD: u16 = 4;
const LUME: u16 = 5;
const ORANGE: u16 = 6;
const GOLD: u16 = 7;
const RUBY: u16 = 8;
const GLASS: u16 = 9;
const FACE: u16 = 10;
const BLUE: u16 = 11;
pub(super) const BURN: u16 = 12;
pub(super) const HOT: u16 = 13;
pub(super) const FINISHES: [[u8; 4]; 14] = [
    [173, 182, 193, 92],
    [233, 236, 237, 88],
    [39, 49, 60, 74],
    [96, 46, 22, 17],
    [203, 165, 104, 19],
    [211, 237, 220, 17],
    [255, 77, 12, 10],
    [227, 158, 63, 70],
    [198, 12, 39, 26],
    [245, 252, 255, 4],
    [18, 72, 76, 53],
    [51, 71, 86, 74],
    [44, 18, 8, 39],
    [255, 129, 20, 0],
];

pub(super) fn blank() -> World {
    World::new(Frame::centred(1, -7).unwrap())
}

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

pub(super) fn profile(bezel: bool) -> impl Fn(Vec3) -> f32 {
    let (radii, z, round) = if bezel {
        ([103., 126.5], [-8., 10.], 5.)
    } else {
        ([107., 127.8], [-46., -8.], 4.)
    };
    let mid = Vec2::new(radii[0] + radii[1], z[0] + z[1]) * 0.5;
    let half = Vec2::new(radii[1] - radii[0], z[1] - z[0]) * 0.5;
    move |p: Vec3| {
        let q = (Vec2::new(p.truncate().length(), p.z) - mid).abs() - half + Vec2::splat(round);
        q.max(Vec2::ZERO).length() + q.max_element().min(0.) - round
    }
}

pub(super) fn gradient(distance: &impl Fn(Vec3) -> f32, at: Vec3) -> Vec3 {
    Vec3::from([Vec3::X, Vec3::Y, Vec3::Z].map(|v| distance(at + v * 0.1) - distance(at - v * 0.1)))
        .normalize_or_zero()
}

fn turned(tree: &mut Octree, bezel: bool, mat: u16) -> World {
    let distance = profile(bezel);
    fn visit(
        tree: &mut Octree,
        at: Vec3,
        side: f32,
        mat: u16,
        distance: &impl Fn(Vec3) -> f32,
    ) -> Link {
        let d = distance(at);
        if d > side * 0.867 {
            return Link::EMPTY;
        }
        if d < -side * 0.867 {
            return tree.solid(mat);
        }
        if side <= 2. {
            let n = gradient(distance, at);
            if n == Vec3::ZERO {
                return if d <= 0. {
                    tree.solid(mat)
                } else {
                    Link::EMPTY
                };
            }
            return tree.plane(
                (Vec3::splat(0.5) - n * d / side).as_dvec3().to_array(),
                n.as_dvec3().to_array(),
                mat,
            );
        }
        let parts = std::array::from_fn(|i| {
            let offset = Vec3::from([1, 2, 4].map(|bit| if i & bit == 0 { -0.25 } else { 0.25 }));
            visit(tree, at + side * offset, side * 0.5, mat, distance)
        });
        tree.branch(parts)
    }
    World {
        root: visit(tree, Vec3::ZERO, 256., mat, &distance),
        ..blank()
    }
}

fn strap(tree: &mut Octree) -> World {
    let mut w = World::new(Frame::centred(4, -7).unwrap());
    for (lo, hi) in [(122, 520), (-520, -122)] {
        block(tree, &mut w, [-60, lo, -54], [60, hi, -28], STRAP);
        block(tree, &mut w, [-56, lo, -28], [56, hi, -24], STRAP);
        block(tree, &mut w, [-44, lo, -24], [44, hi, -20], STRAP);
        for x in [-50, 50] {
            for y in (lo + 6..hi - 10).step_by(15) {
                block(tree, &mut w, [x - 1, y, -24], [x + 1, y + 10, -21], THREAD);
            }
        }
    }
    for (lo, hi) in [(88, 150), (-150, -88)] {
        for x in [-70, 70] {
            block(tree, &mut w, [x - 8, lo, -45], [x + 8, hi, -16], STEEL);
            block(tree, &mut w, [x - 6, lo, -16], [x + 6, hi, -14], SILVER);
        }
    }
    w
}

fn markings(tree: &mut Octree) -> World {
    let mut w = blank();
    layer(tree, &mut w, 104, [-2, 0], |p| {
        let a = p.x.atan2(p.y) * 60. / TAU;
        (p.length() > 97. && p.length() < 103. && (a - a.round()).abs() < 0.09).then_some(LUME)
    });
    for (height, half, mat) in [([-2, 1], 4., SILVER), ([1, 2], 2., LUME)] {
        layer(tree, &mut w, 96, height, |p| {
            let step = TAU / 12.;
            let a = (p.x.atan2(p.y) / step).round() * step;
            let (s, c) = a.sin_cos();
            let local = Vec2::new(c * p.x - s * p.y, s * p.x + c * p.y);
            let x = if a == 0. { local.x.abs() - 5. } else { local.x };
            (x.abs() < half && (local.y - 83.).abs() < 7. + half).then_some(mat)
        });
    }
    for (i, bits) in [
        [4, 4, 4, 4, 7],
        [7, 5, 5, 5, 7],
        [5, 5, 7, 5, 5],
        [5, 5, 6, 5, 5],
        [7, 5, 5, 5, 7],
    ]
    .into_iter()
    .enumerate()
    {
        for (row, bits) in bits.into_iter().enumerate() {
            for col in 0..3 {
                if bits & (4 >> col) != 0 {
                    let x = i as i64 * 9 + col * 2 - 21;
                    let y = 52 - row as i64 * 2;
                    block(tree, &mut w, [x, y, -2], [x + 2, y + 2, -1], LUME);
                }
            }
        }
    }
    w
}

fn wheel(tree: &mut Octree, teeth: i32) -> World {
    let mut w = blank();
    let r = 1.5 * teeth as f32;
    layer(tree, &mut w, r.ceil() as i64 + 2, [-26, -22], |p| {
        let a = p.y.atan2(p.x);
        let d = p.length();
        let rim = d < r - 1.6 || (d < r + 1.6 && (a * teeth as f32).cos() > 0.25);
        let spoke = (3. * a).sin().abs() * d < 4.2;
        (rim && (d > r * 0.68 || d < 6. || spoke)).then_some(GOLD)
    });
    ring(tree, &mut w, r - 4., r - 3., [-22, -21], GOLD);
    w
}

fn bearing(tree: &mut Octree, w: &mut World, x: i64, y: i64) {
    for (r, lo, hi, m) in [
        (3, -36, -15, STEEL),
        (5, -15, -13, SILVER),
        (3, -13, -11, RUBY),
        (1, -11, -10, GOLD),
    ] {
        block(tree, w, [x - r, y - r, lo], [x + r, y + r, hi], m);
    }
}

pub(super) fn make() -> (Octree, Model, Vec<Role>) {
    let mut tree = Octree::new(Symmetry::None);
    let mut limbs = Vec::new();
    let mut roles = Vec::new();
    let mut add = |name: &str, w: World, role: Role, pivot: Vec3| {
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
    let mut base = blank();
    ring(&mut tree, &mut base, 0., 114., [-54, -44], STEEL);
    ring(&mut tree, &mut base, 0., 109., [-44, -38], DARK);
    add("back", base, Role::Fixed, Vec3::ZERO);
    add("strap", strap(&mut tree), Role::Fixed, Vec3::ZERO);
    add(
        "case",
        turned(&mut tree, false, STEEL),
        Role::Wall,
        Vec3::ZERO,
    );
    let mut crown = World::new(Frame::centred(2, -7).unwrap());
    for x in 123..149 {
        for y in -20..20 {
            let r: f32 = match x {
                123..=132 => 13.,
                133..=146 => 19.,
                _ => 16.,
            };
            let h = (r * r - (y as f32 + 0.5).powi(2)).max(0.).sqrt().round() as i64;
            if h > 0 {
                block(
                    &mut tree,
                    &mut crown,
                    [x, y, -24 - h],
                    [x + 1, y + 1, -24 + h],
                    if x == 148 { SILVER } else { STEEL },
                );
            }
        }
    }
    for i in 0..22 {
        let (s, c) = (TAU * i as f32 / 22.).sin_cos();
        let y = (19. * s).round() as i64;
        let z = (19. * c).round() as i64 - 24;
        block(
            &mut tree,
            &mut crown,
            [134, y - 1, z - 1],
            [146, y + 1, z + 1],
            SILVER,
        );
    }
    add("crown", crown, Role::Wall, Vec3::ZERO);
    add(
        "bezel",
        turned(&mut tree, true, SILVER),
        Role::Front,
        Vec3::ZERO,
    );
    add("indices", markings(&mut tree), Role::Front, Vec3::ZERO);
    let mut glass = blank();
    ring(&mut tree, &mut glass, 0., 107., [12, 16], GLASS);
    add("crystal", glass, Role::Glass, Vec3::ZERO);
    for (name, len, r, z, period) in [
        ("hour", 64, 5, 3, 43200.),
        ("minute", 91, 4, 6, 3600.),
        ("second", 99, 1, 9, 60.),
    ] {
        let mut hand = blank();
        let mat = if r == 1 { ORANGE } else { SILVER };
        block(&mut tree, &mut hand, [-r, -19, z], [r, len, z + 2], mat);
        if r > 1 {
            block(
                &mut tree,
                &mut hand,
                [2 - r, 7, z + 2],
                [r - 2, len - 7, z + 3],
                LUME,
            );
        }
        ring(&mut tree, &mut hand, 0., 6., [z - 1, z + 2], mat);
        add(name, hand, Role::Hand(period), Vec3::ZERO);
    }
    let mut bed = blank();
    ring(&mut tree, &mut bed, 0., 106., [-38, -36], BLUE);
    for i in 0..10 {
        let r = 12. + 9. * i as f32;
        ring(&mut tree, &mut bed, r - 1., r, [-36, -35], DARK);
    }
    let mut at = Vec2::ZERO;
    let mut phase = 0.;
    let mut previous = 0.;
    for (i, (teeth, angle)) in [
        (18, 0.),
        (15, 0.),
        (12, PI * 0.5),
        (17, 2.78),
        (12, PI),
        (13, 3.83),
        (14, 5.06),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            at += Vec2::from_angle(angle) * (1.5 * (previous + teeth as f32));
            phase = angle + PI - (PI - (angle - phase) * previous) / teeth as f32;
        }
        previous = teeth as f32;
        let speed = if i % 2 == 0 { 1. } else { -1. } * TAU * 1.6 / previous;
        add(
            &format!("wheel-{i}"),
            wheel(&mut tree, teeth),
            Role::Gear(phase, speed),
            at.extend(0.) / 128.,
        );
        bearing(
            &mut tree,
            &mut bed,
            at.x.round() as i64,
            at.y.round() as i64,
        );
    }
    let mut balance = blank();
    ring(&mut tree, &mut balance, 31., 35., [-20, -16], GOLD);
    block(&mut tree, &mut balance, [-33, -2, -20], [33, 2, -17], GOLD);
    layer(&mut tree, &mut balance, 30, [-16, -15], |p| {
        let a = p.y.atan2(p.x);
        let d = p.length();
        (d < 30. && (d - a * 5. / TAU).rem_euclid(5.) < 1.6).then_some(THREAD)
    });
    add(
        "balance",
        balance,
        Role::Balance,
        vec3(-32., -53., 0.) / 128.,
    );
    bearing(&mut tree, &mut bed, -32, -53);
    add(
        "barrel",
        wheel(&mut tree, 20),
        Role::Gear(0., -0.18),
        vec3(39., -53., 0.) / 128.,
    );
    bearing(&mut tree, &mut bed, 39, -53);
    block(&mut tree, &mut bed, [35, -61, -19], [76, -45, -16], STEEL);
    block(&mut tree, &mut bed, [47, -55, -16], [69, -51, -15], DARK);
    add("mainplate", bed, Role::Train, Vec3::ZERO);
    // Last so that carving a new root only changes the final GPU buffer range.
    let mut dial = World::new(dial_frame());
    ring(&mut tree, &mut dial, 0., 104., [-10, -2], FACE);
    add("dial", dial, Role::Dial, Vec3::ZERO);
    let mut model = Model::new(limbs).unwrap();
    World::sweep(&mut tree, &mut [], std::slice::from_mut(&mut model));
    (tree, model, roles)
}
