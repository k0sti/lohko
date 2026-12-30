//! Clouds as octrees: a cell that is all inside or all outside stays whole, and the others are made
//! of eight smaller ones, down to the edge, where cells say how full they are. Far away, fewer sizes
//! are enough.
//!
//! The surface goes where cells are half full, so it is smooth and closed. How much one sees through
//! a cloud comes from how thick it is there: the way to all sides that look away, less the way to
//! all that look here. That sum is the same in any order, so nothing is sorted, and no side is seen
//! within a cloud. It is told as light that is lost, which is added up in numbers with a fraction.
//!
//! There are a few forms of each kind, and each tile of the sky has one of them or none. The forms
//! change slowly: one of them is always grown again, a little at a time, so no picture takes long.

use std::{cell::Cell, ops::Range};

use glam::{DVec3, Mat4, Vec3, Vec4};
use glow::HasContext;
use lohko::{Link, Node, Octree, Symmetry};

use crate::{
    air::{Air, GLSL, HEAVEN, Heaven, Places, Sight},
    light::Lit,
    shader,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    /// How much of the sky they fill: 0 to 1.
    pub cover: f32,
    /// What their places count from, with their height, and how far the wind has moved them.
    pub at: DVec3,
    pub drift: DVec3,
    /// Metres a second.
    pub wind: DVec3,
    /// How long they have been changing.
    pub seconds: f64,
    pub flash: Option<Flash>,
}

/// Lightning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    /// Where it comes out of the clouds, and how far down it goes.
    pub at: DVec3,
    pub high: f32,
    pub seed: u32,
    /// 0 to 1.
    pub power: f32,
}

/// Kinds of clouds, by what makes them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Warm air that rises in bubbles, from a flat floor where its water comes out: cumulus.
    Heap,
    /// The same with more power: towering cumulus.
    Tower,
    /// Lumps side by side under warmer air, that lets none of them rise: stratocumulus.
    Field,
    /// Ice that falls far up, drawn out by the wind: cirrus.
    Wisp,
}

/// The kind of each form.
const KINDS: [Kind; FORMS] = [
    Kind::Heap,
    Kind::Heap,
    Kind::Heap,
    Kind::Heap,
    Kind::Tower,
    Kind::Tower,
    Kind::Field,
    Kind::Field,
    Kind::Wisp,
    Kind::Wisp,
];
/// How many forms there are, and how often the cube around one is halved.
const FORMS: usize = 10;
const LEVELS: u8 = 6;
const CELLS: usize = 1 << LEVELS;
/// Sizes that a form is drawn in, each with cells twice as large.
const LODS: usize = 4;
/// Metres between clouds, and how far they are seen.
const TILE: f64 = 620.0;
const FAR: f32 = 9000.0;
/// Metres along the cube of a usual one.
const WIDE: f32 = 620.0;
/// Of those of ice: metres between them, along the cube of one, and over the others.
const ICE: (f64, f32, f64) = (2300.0, 2300.0, 650.0);
/// How much light is lost along a metre of water, and of ice.
const DENSE: [f32; 2] = [1.0 / 42.0, 1.0 / 200.0];

/// Always the same for the same numbers: 0 to 1.
pub fn dice(a: i64, b: i64, c: u32) -> f32 {
    let mut v = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ u64::from(c).wrapping_mul(0x1656_67b1_9e37_79f9);
    v = (v ^ v >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    v = (v ^ v >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    ((v ^ v >> 32) >> 40) as f32 / (1u32 << 24) as f32
}

fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * (Vec3::splat(3.0) - 2.0 * t);
    let [x, y, z] = cell.to_array().map(|v| v as i64);
    let at = |i: i64, j: i64, k: i64| dice(x + i, (y + j) << 20 | (z + k) & 0xf_ffff, 5);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let side = |k: i64| {
        let low = mix(at(0, 0, k), at(1, 0, k), t.x);
        mix(low, mix(at(0, 1, k), at(1, 1, k), t.x), t.y)
    };
    mix(side(0), side(1), t.z)
}

/// How near the nearest of many points is that lie about, one in each cell: 1 at a point, and 0 a
/// cell away. Round with creases between, like cauliflower. It is the same `again` after some cells.
fn puffs(p: Vec3, again: i64) -> f32 {
    let cell = p.floor();
    let [x, y, z] = cell.to_array().map(|v| v as i64);
    // Those behind the nearer sides are the only ones that can be near.
    let to = (p - cell).to_array().map(|v| if v < 0.5 { -1 } else { 0 });
    let mut near = 1.0f32;
    for i in 0..8 {
        let [i, j, k] = [0, 1, 2].map(|a| to[a] + (i >> a & 1));
        let [a, b, c] = [x + i, y + j, z + k].map(|v| v.rem_euclid(again));
        let luck = |n| dice(a, b << 20 | c, n);
        let off = Vec3::new(i as f32, j as f32, k as f32) + 0.5;
        let at = cell + off + 0.6 * (Vec3::new(luck(11), luck(12), luck(13)) - 0.5);
        near = near.min(p.distance_squared(at));
    }
    1.0 - near.sqrt()
}

/// Metres that the edge of a cloud may be frayed.
const FRAYED: f32 = 34.0;
/// Cells along the picture of puffs that all clouds have on them.
const FRAYS: usize = 32;

/// How far the edge is at each place of a cube that repeats, and which way that changes, as colours.
fn frays() -> Vec<[u8; 4]> {
    let side = FRAYS as i32;
    let own = (0..side.pow(3)).map(|i| {
        let at = [i, i / side, i / side / side].map(|v| (v % side) as f32 / side as f32);
        let p = Vec3::from(at);
        0.65 * puffs(p * 4.0, 4) + 0.35 * puffs(p * 9.0 + 0.3, 9)
    });
    let own: Vec<f32> = own.collect();
    let at = |[x, y, z]: [i32; 3]| {
        let [x, y, z] = [x, y, z].map(|v| v.rem_euclid(side));
        own[((z * side + y) * side + x) as usize]
    };
    let all = (0..side.pow(3)).map(|i| {
        let here = [i, i / side, i / side / side].map(|v| v % side);
        let way = [0, 1, 2].map(|a| {
            let [mut low, mut high] = [here; 2];
            low[a] -= 1;
            high[a] += 1;
            (at(high) - at(low)) * 2.0 + 0.5
        });
        [way[0], way[1], way[2], at(here)].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
    });
    all.collect()
}

/// What a form is at a moment: balls that grow into each other, in a cube of side 1.
struct Form {
    kind: Kind,
    balls: Vec<Ball>,
    /// How far the puffs have moved.
    shift: Vec3,
}

type Ball = (Vec3, f32);

/// How near balls grow into each other.
const ROUND: f32 = 0.022;
/// How far puffs of two sizes go out of the balls and into them.
const PUFFS: [f32; 2] = [0.022, 0.006];
/// How far a cloud takes to become full at its edge: a few cells, or it would have steps.
const EDGE: f32 = 2.6 / CELLS as f32;
/// Where the floor of a cloud is.
const FLOOR: f32 = 0.22;

impl Form {
    fn new(number: usize, seconds: f64) -> Self {
        let kind = KINDS[number];
        let luck = |i: usize, c: u32| dice(number as i64 + 1, i as i64, c);
        // Slowly, and each in its own time.
        let wave = |i: usize, c: u32| {
            let turn = seconds / f64::from(50.0 + 90.0 * luck(i, c)) + f64::from(luck(i, c + 1));
            (turn.fract() * std::f64::consts::TAU).sin() as f32
        };
        let mut balls: Vec<Ball> = Vec::new();
        match kind {
            Kind::Heap | Kind::Tower => {
                let tower = kind == Kind::Tower;
                // The first bubbles, in a row along the wind, and the largest in the middle.
                let count = 4 + number % 3;
                for i in 0..count {
                    let part = (i as f32 + 0.5) / count as f32 * 2.0 - 1.0;
                    let r = 0.125 * (1.0 - 0.55 * part.abs()) * (0.75 + 0.5 * luck(i, 1));
                    let r = if tower { r * 1.15 } else { r };
                    let side = 0.16 * (luck(i, 2) - 0.5);
                    let at = Vec3::new(0.5 + 0.27 * part, FLOOR + 0.45 * r, 0.5 + side);
                    balls.push((at, r));
                }
                if tower {
                    // One bubble after another, each a little aside and smaller than the last. Beside
                    // the highest there is a lower one.
                    for (first, count, large) in [(0.0, 5, 0.145), (0.17, 3, 0.10)] {
                        let turn = 6.0 * luck(count, 2);
                        let aside = Vec3::new(turn.cos(), 0.0, turn.sin()) * first;
                        let mut at = Vec3::new(0.5, FLOOR + 0.05, 0.5) + aside;
                        for i in 0..count {
                            let id = i + count * 10;
                            let r = large * (1.0 - 0.10 * i as f32) * (0.85 + 0.3 * luck(id, 3));
                            balls.push((at, r));
                            let [x, z] = [4, 5].map(|c| 0.11 * (luck(id, c) - 0.42));
                            at += Vec3::new(x, r * 0.78, z);
                        }
                    }
                }
                // Each of them bulges into smaller ones, and those again.
                let mut from = 0;
                for (sprouts, least) in [(6, 0.44), (4, 0.42)] {
                    let end = balls.len();
                    for i in from..end {
                        let (at, r) = balls[i];
                        for k in 0..sprouts {
                            let id = i * 8 + k + 100;
                            let turn = (k as f32 + luck(id, 6)) * 2.399_963 + 6.0 * luck(i, 7);
                            let up = 0.95 * (k as f32 + luck(id, 8)) / sprouts as f32;
                            let out = (1.0 - up * up).sqrt();
                            let way = Vec3::new(out * turn.cos(), up, out * turn.sin());
                            let size = r * (least + 0.2 * luck(id, 9));
                            let lives = 1.0 + 0.10 * wave(id, 40);
                            balls.push((at + way * r * 0.88 * lives, size * lives));
                        }
                    }
                    from = end;
                }
            }
            Kind::Field => {
                for i in 0..50 {
                    let part = (i as f32 + 0.5) / 50.0;
                    let turn = i as f32 * 2.399_963 + luck(0, 9);
                    let out = 0.40 * part.sqrt();
                    let r = 0.078 * (0.75 + 0.5 * luck(i, 1)) * (1.15 - 0.5 * part);
                    let [x, z] = [10, 30].map(|c| 0.03 * (luck(i, c) - 0.5) + 0.010 * wave(i, c));
                    let at = Vec3::new(
                        0.5 + out * turn.cos() + x,
                        FLOOR + 0.35 * r,
                        0.5 + out * turn.sin() * 0.8 + z,
                    );
                    balls.push((at, r * (1.0 + 0.1 * wave(i, 40))));
                }
            }
            Kind::Wisp => {
                // Ice falls from small heads, into air that is slower and slower.
                for i in 0..30 {
                    // They lie in a few sheaves.
                    let sheaf = i % 5;
                    let head = Vec3::new(
                        0.06 + 0.30 * luck(sheaf, 1) + 0.14 * luck(i, 2),
                        0.50 + 0.10 * luck(sheaf, 3) + 0.03 * luck(i, 4),
                        0.18 + 0.15 * sheaf as f32 + 0.13 * (luck(i, 5) - 0.5),
                    );
                    let long = 0.22 + 0.28 * luck(i, 6);
                    let bend = 0.20 * (luck(sheaf, 7) - 0.5) + 0.05 * (luck(i, 8) - 0.5);
                    let bend = bend + 0.02 * wave(i, 10);
                    for k in 0..30 {
                        let t = k as f32 / 29.0;
                        let way = Vec3::new(long * t, -0.06 * t * t, bend * t * t);
                        let thin = (4.0 * t * (1.0 - t)).sqrt() * (0.7 + 0.3 * luck(i, 9));
                        balls.push((head + way, 0.001 + 0.0085 * thin));
                    }
                }
            }
        }
        let shift = Vec3::new(number as f32 * 13.0, 0.0, 0.0);
        let rises = (seconds * 0.02).rem_euclid(4096.0) as f32;
        Self {
            kind,
            balls,
            shift: shift - Vec3::Y * rises,
        }
    }

    /// How far a place is outside of some balls.
    fn balls(&self, balls: &[Ball], p: Vec3) -> f32 {
        let round = ROUND;
        let all = balls.iter().map(|(at, r)| p.distance(*at) - r);
        let far = all.fold(f32::MAX, |a, b| {
            let near = (round - (a - b).abs()).max(0.0) / round;
            a.min(b) - near * near * round * 0.25
        });
        match self.kind {
            Kind::Wisp => far,
            // Flat below, where the air is warm.
            _ => far.max(FLOOR - p.y),
        }
    }

    /// How full it is at a place.
    fn full(&self, balls: &[Ball], p: Vec3) -> f32 {
        let mut far = self.balls(balls, p);
        if far.abs() < PUFFS[0] + PUFFS[1] + EDGE {
            // The floor is only a little uneven.
            let low = ((p.y - FLOOR) / 0.07).clamp(0.3, 1.0);
            let [large, small] =
                [9.0, 21.0].map(|size| 2.0 * puffs(p * size + self.shift, 1 << 20) - 1.0);
            let much = match self.kind {
                Kind::Heap | Kind::Tower => 1.0,
                Kind::Field => 0.45,
                Kind::Wisp => 0.2,
            };
            far -= (PUFFS[0] * large + PUFFS[1] * small) * low * much;
        }
        (0.5 - far / EDGE).clamp(0.0, 1.0)
    }

    /// A cell of the octree with its lowest corner, and all that is in it. The balls are those that
    /// may be near.
    fn grow(&self, tree: &mut Octree, balls: &[Ball], low: Vec3, size: f32, levels: u8) -> Link {
        let middle = low + size / 2.0;
        if levels == 0 {
            return match (self.full(balls, middle) * FULL).round() as u16 {
                0 => Link::EMPTY,
                full => tree.solid(full),
            };
        }
        let far = self.balls(balls, middle);
        let reach = size * 0.87 + PUFFS[0] + PUFFS[1] + EDGE / 2.0;
        if far > reach {
            return Link::EMPTY;
        }
        if far < -reach {
            return tree.solid(FULL as u16);
        }
        let near = |(at, r): &&Ball| middle.distance(*at) - r < far + size * 1.74 + ROUND;
        let balls: Vec<Ball> = balls.iter().filter(near).copied().collect();
        let children = std::array::from_fn(|i| {
            let low = low + corner(i) * size / 2.0;
            self.grow(tree, &balls, low, size / 2.0, levels - 1)
        });
        tree.branch(children)
    }
}

/// What a cell that is full holds.
const FULL: f32 = 255.0;

fn corner(i: usize) -> Vec3 {
    Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)
}

/// How full each cell of a cube is, x first, then y and z.
#[derive(Clone)]
struct Cells {
    side: usize,
    full: Vec<f32>,
}

impl Cells {
    fn of(tree: &Octree, root: Link) -> Self {
        let mut all = Self {
            side: CELLS,
            full: vec![0.0; CELLS.pow(3)],
        };
        all.put(tree, root, [0; 3], CELLS);
        all
    }

    fn put(&mut self, tree: &Octree, link: Link, low: [usize; 3], size: usize) {
        if link == Link::EMPTY {
            return;
        }
        let Node::Solid(full) = tree.node(link) else {
            let children = tree.children(link).unwrap_or([Link::EMPTY; 8]);
            let half = size / 2;
            for (i, child) in children.into_iter().enumerate() {
                let low = std::array::from_fn(|a| low[a] + (i >> a & 1) * half);
                self.put(tree, child, low, half);
            }
            return;
        };
        for z in low[2]..low[2] + size {
            for y in low[1]..low[1] + size {
                let first = (z * self.side + y) * self.side + low[0];
                self.full[first..first + size].fill(f32::from(full) / FULL);
            }
        }
    }

    fn at(&self, [x, y, z]: [i32; 3]) -> f32 {
        let side = self.side as i32;
        if [x, y, z].iter().any(|v| !(0..side).contains(v)) {
            return 0.0;
        }
        self.full[((z * side + y) * side + x) as usize]
    }

    /// With cells twice as large.
    fn halved(&self) -> Self {
        let side = self.side / 2;
        let mut full = vec![0.0; side.pow(3)];
        for (i, v) in self.full.iter().enumerate() {
            let [x, y, z] =
                [i, i / self.side, i / self.side / self.side].map(|v| v % self.side / 2);
            full[(z * side + y) * side + x] += v / 8.0;
        }
        Self { side, full }
    }
}

/// A corner of a cloud: its place in parts of a cell, and the way that the cloud looks.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Corner {
    at: [u16; 4],
    normal: [i8; 4],
}

/// Parts of a cell.
const PARTS: f32 = 256.0;
/// How full it is where a cloud begins.
const BEGINS: f32 = 0.5;

type Shape = (Vec<Corner>, Vec<u32>);

/// Adds the sides of cells that are full, where none is beside them, in some of the layers. Their
/// corners go to where the cloud begins between the eight cells around them.
fn sides(cells: &Cells, layers: Range<usize>, (corners, indices): &mut Shape) {
    let side = cells.side as i32;
    let full = |at: [i32; 3]| cells.at(at) >= BEGINS;
    let mut known = vec![None; (cells.side + 1).pow(2) * (layers.len() + 1)];
    let mut place = |at: [i32; 3]| {
        let [x, y, z] = at;
        let place = (((z - layers.start as i32) * (side + 1) + y) * (side + 1) + x) as usize;
        *known[place].get_or_insert_with(|| {
            let around: [f32; 8] = std::array::from_fn(|i| {
                cells.at([0, 1, 2].map(|a| at[a] - 1 + (i as i32 >> a & 1)))
            });
            let (mut way, mut sum, mut count) = (Vec3::ZERO, Vec3::ZERO, 0.0);
            for i in 0..8 {
                way -= (corner(i) * 2.0 - 1.0) * around[i];
                for a in 0..3 {
                    let k = i | 1 << a;
                    let (v, w) = (around[i], around[k]);
                    if k == i || (v >= BEGINS) == (w >= BEGINS) {
                        continue;
                    }
                    sum += corner(i).lerp(corner(k), (BEGINS - v) / (w - v)) - 0.5;
                    count += 1.0;
                }
            }
            let way = way.normalize_or(Vec3::Y);
            let at = Vec3::from(at.map(|v| v as f32)) + sum / f32::max(count, 1.0);
            let [x, y, z] = (at * PARTS).to_array().map(|v| v.max(0.0) as u16);
            let [a, b, c] = way.to_array().map(|v| (v * 127.0) as i8);
            corners.push(Corner {
                at: [x, y, z, 0],
                normal: [a, b, c, 0],
            });
            corners.len() as u32 - 1
        })
    };
    for z in layers.start as i32..layers.end as i32 {
        for y in 0..side {
            for x in 0..side {
                let cell = [x, y, z];
                if !full(cell) {
                    continue;
                }
                for face in 0..6 {
                    let (axis, up) = (face / 2, face % 2);
                    let mut beside = cell;
                    beside[axis] += up as i32 * 2 - 1;
                    if full(beside) {
                        continue;
                    }
                    let ring = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(u, v)| {
                        let mut at = cell;
                        at[axis] += up as i32;
                        at[(axis + 1) % 3] += u;
                        at[(axis + 2) % 3] += v;
                        place(at)
                    });
                    let order = if up == 1 {
                        [0, 1, 2, 0, 2, 3]
                    } else {
                        [0, 2, 1, 0, 3, 2]
                    };
                    indices.extend(order.map(|i| ring[i]));
                }
            }
        }
    }
}

/// How many cells high lightning is.
const BOLT: i32 = 200;

/// Lightning, as the sides of the cells that it goes through on its way down, with a few branches.
fn bolt(seed: u32) -> Shape {
    let (mut corners, mut indices) = (Vec::new(), Vec::new());
    let mut ways = vec![([128, BOLT, 128], 0, [0.0f32; 2])];
    let mut step = 0;
    while let Some((mut at, end, mut lean)) = ways.pop() {
        while at[1] > end {
            step += 1;
            let luck = |c: u32| dice(i64::from(seed), step, c);
            if luck(1) < 0.13 {
                lean = [luck(2), luck(3)].map(|v| (v - 0.5) * 2.2);
            }
            if end == 0 && luck(4) < 0.022 && at[1] > 40 {
                let lean = [luck(5), luck(6)].map(|v| (v - 0.5) * 3.6);
                // Never below the ground, where it would not end.
                let end = (at[1] - 20 - (luck(7) * 45.0) as i32).max(1);
                ways.push((at, end, lean));
            }
            // Down, or to a side.
            let side = [0, 1].map(|i| luck(8 + i) < lean[i as usize].abs() * 0.5);
            match side {
                [true, _] => at[0] += lean[0].signum() as i32,
                [_, true] => at[2] += lean[1].signum() as i32,
                _ => at[1] -= 1,
            }
            // Not farther to the sides than there are numbers.
            at = at.map(|v| v.clamp(0, 254));
            for face in 0..4 {
                let (axis, up) = ([0, 2][face / 2], face as i32 % 2);
                let first = corners.len() as u32;
                for (u, v) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                    let mut to = at;
                    to[axis] += up;
                    to[1] += u;
                    to[2 - axis] += v;
                    let [x, y, z] = to.map(|v| v as u16 * PARTS as u16);
                    corners.push(Corner {
                        at: [x, y, z, 0],
                        normal: [0; 4],
                    });
                }
                indices.extend([0, 1, 2, 3, 0, 2].map(|i| first + i));
            }
        }
    }
    (corners, indices)
}

/// Layers of cells that get their sides at once.
const LAYERS: usize = 16;

/// Steps in which the cells of a form are grown.
const STEPS: usize = 16;

/// A form that is being grown.
struct Growing {
    number: usize,
    form: Form,
    tree: Octree,
    /// A quarter of the cube along each way, and how many steps have made some of them.
    parts: [Link; 64],
    step: usize,
    /// The cells of the size that gets its sides now, and the next layer.
    cells: Option<(Cells, usize)>,
    shapes: Vec<Shape>,
}

impl Growing {
    fn new(number: usize, seconds: f64) -> Self {
        Self {
            number,
            form: Form::new(number, seconds),
            tree: Octree::new(Symmetry::None),
            parts: [Link::EMPTY; 64],
            step: 0,
            cells: None,
            shapes: Vec::new(),
        }
    }

    fn root(&mut self) -> Link {
        let eighths = std::array::from_fn(|i| {
            let parts = std::array::from_fn(|k| self.parts[i * 8 + k]);
            self.tree.branch(parts)
        });
        self.tree.branch(eighths)
    }

    /// Does a little more, or gives the form in all of its sizes when they are there.
    fn step(&mut self) -> Option<Vec<Shape>> {
        if self.step < STEPS {
            // Those that are done at once lie apart, as some places have much more in them.
            for i in (self.step..64).step_by(STEPS) {
                let low = corner(i / 8) / 2.0 + corner(i % 8) / 4.0;
                let balls = &self.form.balls;
                self.parts[i] = (self.form).grow(&mut self.tree, balls, low, 0.25, LEVELS - 2);
            }
            self.step += 1;
            return None;
        }
        let Some((cells, layer)) = &mut self.cells else {
            let root = self.root();
            self.cells = Some((Cells::of(&self.tree, root), 0));
            self.shapes.push(Shape::default());
            return None;
        };
        let end = (*layer + LAYERS).min(cells.side);
        let shape = self.shapes.last_mut().expect("begun with the cells");
        sides(cells, *layer..end, shape);
        *layer = end;
        if end < cells.side {
            return None;
        }
        if self.shapes.len() == LODS {
            return Some(std::mem::take(&mut self.shapes));
        }
        self.cells = Some((cells.halved(), 0));
        self.shapes.push(Shape::default());
        None
    }
}

/// One in the sky: which form, how fine, where it is from the base, how large and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    form: usize,
    lod: usize,
    at: Vec3,
    size: f32,
    turn: f32,
    /// How much light is lost along a metre.
    dense: f32,
}

/// All that are in a view, whose sides are `planes`.
fn placed(clouds: &Clouds, eye: DVec3, base: DVec3, planes: &[Vec4]) -> Vec<Placed> {
    let cover = clouds.cover.clamp(0.0, 1.0);
    let mut all = Vec::new();
    // What is in a tile, if it is seen: its place in the tile and up, and its size.
    let mut put = |tile: f64, [i, k]: [i64; 2], size: f32, up: f64, form: usize| {
        let luck = |c: u32| dice(i, k, c);
        let off = |c: u32| 0.5 + 0.7 * (f64::from(luck(c)) - 0.5);
        let up = up - f64::from(size * FLOOR);
        let place = DVec3::new((i as f64 + off(4)) * tile, up, (k as f64 + off(6)) * tile);
        let at = (clouds.at + clouds.drift + place - base).as_vec3();
        let middle = at + Vec3::Y * size / 2.0;
        let away = middle.distance((eye - base).as_vec3());
        let reach = size * 0.6;
        let hidden = |p: &Vec4| {
            let n = p.truncate();
            n.dot(middle) + p.w < -reach * n.length()
        };
        if away - reach > FAR || planes.iter().any(hidden) {
            return;
        }
        let steps = (away / (size * 1.3)).max(1.0).log2();
        let ice = KINDS[form] == Kind::Wisp;
        all.push(Placed {
            form,
            // Threads of ice are too thin for large cells.
            lod: (steps as usize).min(if ice { 1 } else { LODS - 1 }),
            at,
            size,
            turn: match ice {
                // The wind draws all of them out alike.
                true => 0.5 * (luck(9) - 0.5),
                false => (luck(8) * 4.0).floor() + 0.35 * (luck(9) - 0.5),
            },
            dense: DENSE[usize::from(ice)],
        });
    };
    let here = eye - clouds.at - clouds.drift;
    let around = |tile: f64| {
        let [x, z] = [here.x, here.z].map(|v| (v / tile).floor() as i64);
        let far = (f64::from(FAR) / tile) as i64 + 1;
        (x - far..=x + far).flat_map(move |i| (z - far..=z + far).map(move |k| [i, k]))
    };
    for [i, k] in around(TILE) {
        let luck = |c: u32| dice(i, k, c);
        // There are more in some parts of the sky than in others.
        let part = noise(Vec3::new(i as f32 * 0.23, 3.5, k as f32 * 0.23));
        let wanted = cover * (0.25 + 1.5 * part * (1.0 - cover) + 1.1 * cover);
        // They grow and shrink while the weather changes.
        let grown = ((wanted - luck(1)) * 6.0).min(1.0);
        if grown <= 0.05 {
            continue;
        }
        // Heaps in fair weather, which grow into one another when more of the sky is full.
        let fields = (cover - 0.35).max(0.0) * 1.5;
        let towers = 0.30 * cover * part;
        let one = |kind: Kind| {
            let all = (0..FORMS).filter(|i| KINDS[*i] == kind);
            let count = all.clone().count();
            let i = (luck(7) * count as f32) as usize;
            all.min().unwrap_or(0) + i.min(count - 1)
        };
        let (form, large) = match luck(10) {
            v if v < fields => (one(Kind::Field), 1.5),
            v if v < fields + towers => (one(Kind::Tower), 1.35),
            _ => (one(Kind::Heap), 1.0),
        };
        let size = grown * large * WIDE * (0.45 + 1.3 * luck(2) * luck(3) + 0.6 * cover);
        // All begin where the same air is cold enough.
        put(TILE, [i, k], size, f64::from(luck(5)) * 40.0, form);
    }
    for [i, k] in around(ICE.0) {
        let wanted = (cover * 4.0).min(1.0) * (0.75 - 0.35 * cover);
        let grown = ((wanted - dice(i, k, 21)) * 5.0).min(1.0);
        if grown > 0.05 {
            let size = grown * ICE.1 * (0.6 + 0.6 * dice(i, k, 22));
            let form = FORMS - 2 + usize::from(dice(i, k, 23) < 0.5);
            put(
                ICE.0,
                [i, k],
                size,
                ICE.2 + 200.0 * f64::from(dice(i, k, 24)),
                form,
            );
        }
    }
    all
}

const VERTEX: &str = "
layout(location = 0) in vec4 at; // in parts of a cell
layout(location = 1) in vec4 normal;
layout(location = 2) in vec4 place; // the middle of the lowest side, and its size
layout(location = 3) in vec2 more; // how it is turned, in quarters, and how dense it is
uniform mat4 view_projection;
uniform float log_depth;
uniform float cells;
uniform float far;
uniform float haze;
uniform vec4 flash; // where it is, and how bright
uniform float bolt; // 1 for the lightning itself
uniform vec4 along; // where all looks, if it looks one way as a light does
out vec4 v_colour; // what lightning adds, and how far it is gone into the sky
out vec4 v_cell; // where it is in the cloud, in metres, and how high up from its floor to its top
out vec3 v_way;
out vec3 v_normal;
flat out vec2 v_dense; // light lost along a metre, and from where metres count
void main() {
    float angle = more.x * 1.5707963, c = cos(angle), s = sin(angle);
    vec3 cell = at.xyz / PARTS, p = cell / cells - vec3(0.5, 0.0, 0.5);
    vec3 world = place.xyz + vec3(c * p.x + s * p.z, p.y, c * p.z - s * p.x) * place.w;
    vec3 n = normalize(normal.xyz + vec3(0.0, 1e-4, 0.0));
    n = vec3(c * n.x + s * n.z, n.y, c * n.z - s * n.x);
    if (bolt > 0.5) world = place.xyz + (cell - vec3(128.0, BOLT, 128.0)) * place.w;
    gl_Position = view_projection * vec4(world, 1.0);
    gl_Position.z = (log2(1.0 + max(gl_Position.w, 0.0)) * log_depth - 1.0) * gl_Position.w;
    vec3 off = world - viewer, way = normalize(off);
    v_way = off;
    v_normal = n;
    v_cell = vec4(world - place.xyz, clamp((p.y - FLOOR) / 0.3, 0.0, 1.0));
    float near = distance(world, flash.xyz) / 700.0;
    vec3 shine = vec3(0.80, 0.86, 1.0) * flash.w * (0.12 + 1.1 * exp(-near * near));
    float dist = length(off);
    // Haze lies low, so little of it is before what is high.
    float up = max(abs(off.y) / 80.0, 1e-3), low = (1.0 - exp(-up)) / up;
    float gone = max(1.0 - exp(-dist * haze * low), smoothstep(0.45, 0.97, dist / far));
    v_colour = bolt > 0.5 ? vec4(0.95, 0.96, 1.0, 1.0 - flash.w) : vec4(shine, gone);
    // Metres count from the middle, as large numbers would have no fractions. But within a cloud,
    // some of its sides are behind the eye, so there they count from that.
    vec3 middle = place.xyz + vec3(0.0, 0.5 * place.w, 0.0) - viewer;
    float from = length(middle);
    if (along.w > 0.0) from = dot(middle, along.xyz);
    else if (from < place.w) from = 0.0;
    // All of it becomes the sky at once, or its sides would not add up.
    float left = along.w > 0.0 ? 1.0 : 1.0 - smoothstep(0.75, 0.97, length(middle) / far);
    v_dense = vec2(more.y * left, from);
}";
const FRAGMENT: &str = "
in vec4 v_colour;
in vec4 v_cell;
in vec3 v_way;
in vec3 v_normal;
flat in vec2 v_dense;
uniform int how; // 0 for the nearest side, 4 only for how far it is, 1 for all of them, 2 for what a light loses, 3 for the lightning
uniform vec4 along;
uniform float log_depth;
uniform highp sampler2D nearest;
uniform highp sampler3D frays;
uniform vec3 above;
uniform vec3 below;
uniform vec3 light_from[LIGHTS];
uniform vec3 light_colour[LIGHTS];
uniform int lights;
uniform float gloom;
layout(location = 0) out vec4 fragment;
layout(location = 1) out vec2 lost; // and how much of it is frayed away, by its weight
void main() {
    float side = gl_FrontFacing ? -1.0 : 1.0, dist = length(v_way);
    lost = vec2(0.0);
    fragment = vec4(0.0);
    if (how == 4) return;
    if (how == 2) {
        fragment = vec4(side * v_dense.x * (dot(v_way, along.xyz) - v_dense.y));
        return;
    }
    vec3 way = v_way / dist;
    if (how == 3) {
        fragment = vec4(v_colour.rgb, 1.0 - v_colour.a);
        return;
    }
    // Puffs of two sizes on it: how far it is frayed, and how they lean.
    vec4 large = texture(frays, v_cell.xyz / 130.0), small = texture(frays, v_cell.zxy / 37.0);
    float frayed = 0.65 * large.a + 0.35 * small.a;
    vec3 n = normalize(v_normal);
    float thick = max(-dot(n, way), 0.0);
    n = normalize(n - 1.1 * (large.xyz - 0.5) - 0.7 * (small.yzx - 0.5));
    // Droplets pass light on to all sides, so no part is ever dark, only less bright when it looks
    // away from the light or is low.
    vec3 around = mix(below * 1.3, above, smoothstep(-1.0, 0.7, n.y));
    vec3 shine = 1.15 * mix(around, vec3(dot(around, vec3(0.299, 0.587, 0.114))), 0.75) + 0.04;
    vec3 through = vec3(0.0);
    for (int i = 0; i < lights; i++) {
        float falls = dot(n, light_from[i]) * 0.5 + 0.5;
        shine += light_colour[i] * mix(0.60, 2.1, falls * falls) * mix(0.80, 1.0, v_cell.w);
        through += light_colour[i] * pow(max(dot(way, light_from[i]), 0.0), 9.0) * 0.8;
    }
    vec3 dull = mix(vec3(1.0), vec3(0.50, 0.53, 0.60) * mix(0.75, 1.15, v_cell.w), gloom);
    shine = shine * dull + v_colour.rgb;
    // The brightest parts stay apart from each other.
    shine = mix(shine, 1.0 - 0.3 * exp(-(shine - 0.7) / 0.3), step(0.7, shine));
    vec3 colour = min(shine + through * dull * (1.0 - thick), vec3(1.0));
    if (v_colour.a > 0.0) colour = mix(colour, heaven(way), v_colour.a);
    colour = finish_colour(colour);
    if (how == 0) {
        fragment = vec4(colour, 1.0);
        return;
    }
    lost = vec2(side * v_dense.x * (dist - v_dense.y), 0.0);
    // The colour is that of the nearest side, but where that is seen from aside, there is little of
    // it, and what is behind shows.
    float first = exp2(texelFetch(nearest, ivec2(gl_FragCoord.xy), 0).r * 2.0 / log_depth) - 1.0;
    float behind = max(1.0 / gl_FragCoord.w - first, 0.0);
    float weight = gl_FrontFacing ? thick * thick * max(exp(-behind * v_dense.x), 0.02) + 1e-4 : 1e-5;
    fragment = vec4(colour * weight, weight);
    lost.y = v_dense.x * FRAYED * (1.0 - frayed) * weight;
}";

/// Puts what was added up over the sky.
const OVER_VERTEX: &str = "
void main() {
    gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0);
}";
const OVER: &str = "
uniform sampler2D colours;
uniform sampler2D losts;
uniform highp sampler2D nearest;
uniform vec4 part; // the lowest corner in the picture, and its size
uniform vec2 used; // pixels of the smaller picture
uniform int how; // 0 for what one sees through, 1 for a filter with a style, 2 only for what they know
out vec4 fragment;
void main() {
    vec2 at = clamp((gl_FragCoord.xy - part.xy) / part.zw * used, vec2(0.5), used - 0.5);
    vec2 size = vec2(textureSize(colours, 0));
    vec4 colour = texture(colours, at / size);
    vec2 lost = texture(losts, at / size).rg;
    // What is frayed is less at both ends of the way through.
    float hides = 0.97 * (1.0 - exp(-max(lost.x - 2.0 * lost.y / max(colour.a, 1e-6), 0.0)));
    gl_FragDepth = how == 2 ? texelFetch(nearest, ivec2(at), 0).r : 0.0;
    if (colour.a <= 0.0 || hides <= (how > 0 ? 0.45 : 0.0)) discard;
    colour.rgb /= colour.a;
    // Filters know clouds by this, and how light they are.
    float light = clamp(dot(colour.rgb, vec3(0.299, 0.587, 0.114)) * 0.7, 0.0, 1.0);
    fragment = vec4(colour.rgb, how > 0 ? 0.90 + 0.09 * light : hides);
}";

/// Pixels along the picture of what clouds take of a light, and how many metres it reaches to each
/// side.
const VEIL: i32 = 512;
const VEIL_REACH: f32 = 1200.0;

struct Buffers {
    array: glow::VertexArray,
    corners: glow::Buffer,
    indices: glow::Buffer,
    count: i32,
}

pub(crate) struct Drawer {
    program: (glow::Program, Places, Heaven),
    /// Each form in each size.
    forms: Vec<Vec<Buffers>>,
    places: glow::Buffer,
    growing: Option<Growing>,
    /// The one that grew last.
    last: usize,
    /// The last lightning, and its number.
    bolt: (Buffers, Option<u32>),
    /// What clouds take of the first light, as it sees them. Not if there can be no fractions.
    veil: Option<(glow::Texture, glow::Framebuffer)>,
    over: glow::Program,
    sums: Cell<Option<Sums>>,
    nothing: glow::VertexArray,
    frays: glow::Texture,
}

/// Where the sides of clouds are added up, with half the pixels along each way, as they have no
/// sharp edges.
#[derive(Clone, Copy)]
struct Sums {
    size: (i32, i32),
    /// Their colours with how much each of them counts, the light that is lost, and how far the
    /// nearest are.
    textures: [glow::Texture; 3],
    nearest: glow::Framebuffer,
    all: glow::Framebuffer,
}

impl Drawer {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        let lights = crate::light::LIGHTS;
        let plain = header;
        let header = format!(
            "{header}#define LIGHTS {lights}\n#define BOLT {BOLT}.0\n#define PARTS {PARTS:?}\n#define FLOOR {FLOOR:?}\n#define FRAYED {FRAYED:?}\n{GLSL}"
        );
        unsafe {
            let program = shader(gl, &header, VERTEX, &format!("{HEAVEN}{FRAGMENT}"))?;
            let places = gl.create_buffer()?;
            let forms = (0..FORMS).map(|_| (0..LODS).map(|_| Buffers::new(gl)).collect());
            Ok(Self {
                program: (program, Places::new(gl, program), Heaven::new(gl, program)),
                forms: forms.collect::<Result<_, String>>()?,
                bolt: (Buffers::new(gl)?, None),
                places,
                veil: veil(gl)?,
                over: shader(gl, plain, OVER_VERTEX, OVER)?,
                sums: Cell::new(None),
                nothing: gl.create_vertex_array()?,
                frays: puffed(gl)?,
                growing: None,
                last: 0,
            })
        }
    }

    /// Changes the forms a little. The first time, or if all of a picture is wanted, it makes them
    /// all at once.
    pub unsafe fn grow(&mut self, gl: &glow::Context, clouds: &Clouds, whole: bool) {
        if let Some(flash) = clouds.flash.filter(|f| self.bolt.1 != Some(f.seed)) {
            self.bolt.1 = Some(flash.seed);
            unsafe { self.bolt.0.fill(gl, &bolt(flash.seed)) };
        }
        if whole || self.forms[FORMS - 1][0].count == 0 {
            for number in 0..FORMS {
                let mut growing = Growing::new(number, clouds.seconds);
                let shapes = std::iter::repeat_with(|| growing.step()).flatten().next();
                unsafe { self.take(gl, number, &shapes.unwrap_or_default()) };
            }
            self.growing = None;
            return;
        }
        let last = &mut self.last;
        let growing = self.growing.get_or_insert_with(|| {
            *last = (*last + 1) % FORMS;
            Growing::new(*last, clouds.seconds)
        });
        if let Some(shapes) = growing.step() {
            let number = growing.number;
            self.growing = None;
            unsafe { self.take(gl, number, &shapes) };
        }
    }

    unsafe fn take(&mut self, gl: &glow::Context, number: usize, shapes: &[Shape]) {
        for (buffers, shape) in self.forms[number].iter_mut().zip(shapes) {
            unsafe { buffers.fill(gl, shape) };
        }
    }

    /// Draws them behind all else. If the world is `deep`, some of it may be behind them.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        air: &Air,
        sight: &Sight,
        haze: f32,
        deep: bool,
    ) -> usize {
        let Some(clouds) = &air.clouds else { return 0 };
        let planes = crate::draw::side_planes(sight.matrix);
        let eye = sight.base + sight.viewer.as_dvec3();
        let all = placed(clouds, eye, sight.base, &planes[..4]);
        let (width, height) = sight.size;
        let [left, low] = sight.corner;
        let used = (((width + 1) / 2).max(1), ((height + 1) / 2).max(1));
        let mut triangles = 0;
        unsafe {
            let sums = self.sums(gl, used);
            let program = self.start(gl, air, (sight.matrix, sight.log_depth), sight.lit, &all);
            self.program.2.set(gl, air, sight);
            let uniform = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_f32(uniform("haze").as_ref(), haze);
            let flash = clouds.flash.map_or(Vec4::ZERO, |f| {
                (f.at - sight.base).as_vec3().extend(f.power)
            });
            let [x, y, z, w] = flash.to_array();
            gl.uniform_4_f32(uniform("flash").as_ref(), x, y, z, w);
            gl.uniform_1_i32(uniform("nearest").as_ref(), 0);
            let (cells, how) = (uniform("cells"), uniform("how"));
            let first = if sums.is_some() { 4 } else { 0 };
            gl.uniform_1_i32(how.as_ref(), first);
            let mut draw = || {
                for (i, one) in all.iter().enumerate() {
                    gl.uniform_1_f32(cells.as_ref(), (CELLS >> one.lod) as f32);
                    let buffers = &self.forms[one.form][one.lod];
                    buffers.draw(gl, self.places, i);
                    triangles += buffers.count as usize / 3;
                }
            };
            if let Some(sums) = &sums {
                gl.disable(glow::SCISSOR_TEST);
                gl.viewport(0, 0, used.0, used.1);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sums.nearest));
                gl.clear(glow::DEPTH_BUFFER_BIT);
                draw();
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sums.all));
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                gl.bind_texture(glow::TEXTURE_2D, Some(sums.textures[2]));
                gl.uniform_1_i32(how.as_ref(), 1);
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::CULL_FACE);
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE);
                draw();
                gl.bind_framebuffer(glow::FRAMEBUFFER, sight.target);
                gl.viewport(left, low, width, height);
                gl.enable(glow::SCISSOR_TEST);
                self.over(gl, sums, sight, used, deep);
            } else {
                // One does not see through them where nothing can be added up.
                draw();
            }
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            if let Some(flash) = clouds.flash {
                gl.use_program(Some(program));
                let from = (flash.at - sight.base).as_vec3();
                let rows = [from.x, from.y, from.z, flash.high / BOLT as f32, 0.0, 0.0];
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.places));
                let bytes = bytemuck::cast_slice(&rows);
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
                gl.uniform_1_f32(uniform("bolt").as_ref(), 1.0);
                gl.uniform_1_i32(how.as_ref(), 3);
                gl.depth_mask(false);
                gl.disable(glow::CULL_FACE);
                self.bolt.0.draw(gl, self.places, 0);
                gl.depth_mask(true);
            }
            gl.enable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(None);
        }
        triangles
    }

    /// Puts what was added up into the picture. If it is `deep`, land that is behind them stays
    /// there.
    unsafe fn over(
        &self,
        gl: &glow::Context,
        sums: &Sums,
        sight: &Sight,
        used: (i32, i32),
        deep: bool,
    ) {
        let Lit { tells, styled, .. } = *sight.lit;
        let styled = tells && styled;
        unsafe {
            gl.use_program(Some(self.over));
            let uniform = |name| gl.get_uniform_location(self.over, name);
            for (i, name) in [(0, "colours"), (4, "losts"), (5, "nearest")] {
                gl.uniform_1_i32(uniform(name).as_ref(), i);
            }
            let units = [glow::TEXTURE0, glow::TEXTURE4, glow::TEXTURE5];
            for (unit, texture) in units.into_iter().zip(sums.textures) {
                gl.active_texture(unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            }
            let [x, y, w, h] =
                [sight.corner[0], sight.corner[1], sight.size.0, sight.size.1].map(|v| v as f32);
            gl.uniform_4_f32(uniform("part").as_ref(), x, y, w, h);
            gl.uniform_2_f32(uniform("used").as_ref(), used.0 as f32, used.1 as f32);
            gl.uniform_1_i32(uniform("how").as_ref(), i32::from(styled));
            gl.bind_vertex_array(Some(self.nothing));
            if styled {
                gl.disable(glow::BLEND);
            } else {
                gl.enable(glow::BLEND);
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ZERO,
                    glow::ONE,
                );
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.enable(glow::DEPTH_TEST);
            if deep || tells {
                gl.disable(glow::BLEND);
                gl.uniform_1_i32(uniform("how").as_ref(), 2);
                gl.color_mask(false, false, false, tells);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.color_mask(true, true, true, true);
            }
            // Nothing may draw to what is still bound to be read.
            for unit in units.into_iter().rev() {
                gl.active_texture(unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
        }
    }

    /// Where to add up pictures of this size, if this graphics card can.
    unsafe fn sums(&self, gl: &glow::Context, size: (i32, i32)) -> Option<Sums> {
        self.veil?;
        let old = self.sums.get();
        if let Some(old) = old
            && old.size.0 >= size.0
            && old.size.1 >= size.1
        {
            return Some(old);
        }
        // Views of other sizes take turns, so it only grows.
        let size = old.map_or(size, |o| (o.size.0.max(size.0), o.size.1.max(size.1)));
        unsafe {
            if let Some(old) = old {
                old.textures.iter().for_each(|t| gl.delete_texture(*t));
                gl.delete_framebuffer(old.nearest);
                gl.delete_framebuffer(old.all);
            }
            let sums = Sums::new(gl, size).ok();
            self.sums.set(sums);
            sums
        }
    }

    /// Makes the picture of what they take of the first light, and gives how that sees them.
    pub unsafe fn veil(
        &self,
        gl: &glow::Context,
        air: &Air,
        lit: &Lit,
        base: DVec3,
        back: Option<glow::Framebuffer>,
    ) -> Option<Mat4> {
        let clouds = air.clouds.as_ref()?;
        let (picture, framebuffer) = self.veil?;
        let way = -Vec3::from(lit.from[0]);
        // A light that is as low as this comes from below most of them.
        if way.y > -0.05 {
            return None;
        }
        let turn = Mat4::look_to_rh(Vec3::ZERO, way, Vec3::X);
        let pixel = 2.0 * VEIL_REACH / VEIL as f32;
        let at = turn.transform_point3(lit.viewer);
        // By whole pixels, or it would shiver as one moves.
        let whole = |v: f32| (v / pixel).round() * pixel;
        let at = Vec3::new(whole(at.x), whole(at.y), at.z);
        let r = VEIL_REACH;
        let seen = Mat4::orthographic_rh_gl(-r, r, -r, r, -40_000.0, 40_000.0);
        let matrix = seen * Mat4::from_translation(-at) * turn;
        let planes = crate::draw::side_planes(matrix);
        let mut all = placed(clouds, base + lit.viewer.as_dvec3(), base, &planes[..4]);
        all.iter_mut().for_each(|p| p.lod = p.lod.max(1));
        unsafe {
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.viewport(0, 0, VEIL, VEIL);
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE);
            let program = self.start(gl, air, (matrix, 0.0), lit, &all);
            let uniform = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_i32(uniform("how").as_ref(), 2);
            gl.uniform_4_f32(uniform("along").as_ref(), way.x, way.y, way.z, 1.0);
            let cells = uniform("cells");
            for (i, one) in all.iter().enumerate() {
                gl.uniform_1_f32(cells.as_ref(), (CELLS >> one.lod) as f32);
                self.forms[one.form][one.lod].draw(gl, self.places, i);
            }
            gl.bind_vertex_array(None);
            gl.disable(glow::BLEND);
            gl.enable(glow::CULL_FACE);
            gl.enable(glow::DEPTH_TEST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, back);
            gl.bind_texture(glow::TEXTURE_2D, Some(picture));
            gl.active_texture(glow::TEXTURE0);
        }
        Some(matrix)
    }

    /// Where each of them is, for the graphics card.
    unsafe fn fill(&self, gl: &glow::Context, all: &[Placed]) {
        let rows = all
            .iter()
            .map(|p| [p.at.x, p.at.y, p.at.z, p.size, p.turn, p.dense]);
        let rows: Vec<[f32; 6]> = rows.collect();
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.places));
            let bytes = bytemuck::cast_slice(rows.as_flattened());
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
        }
    }

    /// Begins with a picture of these, in a light and with a kind of depth.
    unsafe fn start(
        &self,
        gl: &glow::Context,
        air: &Air,
        (matrix, log_depth): (Mat4, f32),
        lit: &Lit,
        all: &[Placed],
    ) -> glow::Program {
        let (program, places, _) = &self.program;
        unsafe {
            gl.use_program(Some(*program));
            places.set(gl, Some(air), lit.viewer, lit.effects.grade);
            let uniform = |name| gl.get_uniform_location(*program, name);
            let matrix = matrix.to_cols_array();
            gl.uniform_matrix_4_f32_slice(uniform("view_projection").as_ref(), false, &matrix);
            gl.uniform_1_f32(uniform("log_depth").as_ref(), log_depth);
            gl.uniform_3_f32_slice(uniform("above").as_ref(), &lit.above.to_array());
            gl.uniform_3_f32_slice(uniform("below").as_ref(), &lit.below.to_array());
            gl.uniform_3_f32_slice(uniform("light_from").as_ref(), lit.from.as_flattened());
            gl.uniform_3_f32_slice(uniform("light_colour").as_ref(), lit.colours.as_flattened());
            gl.uniform_1_i32(uniform("lights").as_ref(), lit.lights);
            gl.uniform_1_f32(uniform("gloom").as_ref(), air.gloom);
            gl.uniform_1_f32(uniform("far").as_ref(), FAR);
            gl.uniform_1_f32(uniform("bolt").as_ref(), 0.0);
            gl.uniform_4_f32(uniform("along").as_ref(), 0.0, 0.0, 0.0, 0.0);
            gl.uniform_1_i32(uniform("frays").as_ref(), 3);
            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_3D, Some(self.frays));
            gl.active_texture(glow::TEXTURE0);
            self.fill(gl, all);
        }
        *program
    }
}

/// A picture of a kind, for the unit that is active.
unsafe fn picture(
    gl: &glow::Context,
    kind: u32,
    (width, height): (i32, i32),
    smooth: bool,
) -> Result<glow::Texture, String> {
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_storage_2d(glow::TEXTURE_2D, 1, kind, width, height);
        let filter = if smooth { glow::LINEAR } else { glow::NEAREST };
        for (name, value) in [
            (glow::TEXTURE_MIN_FILTER, filter),
            (glow::TEXTURE_MAG_FILTER, filter),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
        }
        Ok(texture)
    }
}

/// The picture of [`frays`].
unsafe fn puffed(gl: &glow::Context) -> Result<glow::Texture, String> {
    let (flat, side) = (glow::TEXTURE_3D, FRAYS as i32);
    unsafe {
        let texture = gl.create_texture()?;
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(flat, Some(texture));
        let levels = FRAYS.ilog2() as i32 + 1;
        gl.tex_storage_3d(flat, levels, glow::RGBA8, side, side, side);
        let (all, bytes) = (frays(), glow::UNSIGNED_BYTE);
        let all = glow::PixelUnpackData::Slice(Some(all.as_flattened()));
        gl.tex_sub_image_3d(flat, 0, 0, 0, 0, side, side, side, glow::RGBA, bytes, all);
        gl.generate_mipmap(flat);
        let smooth = glow::LINEAR_MIPMAP_LINEAR as i32;
        gl.tex_parameter_i32(flat, glow::TEXTURE_MIN_FILTER, smooth);
        gl.tex_parameter_i32(flat, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.bind_texture(flat, None);
        Ok(texture)
    }
}

/// What draws to some pictures.
unsafe fn drawn_to(
    gl: &glow::Context,
    pictures: &[(u32, glow::Texture)],
) -> Result<(glow::Framebuffer, bool), String> {
    unsafe {
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        for (place, texture) in pictures {
            let (all, flat) = (glow::FRAMEBUFFER, glow::TEXTURE_2D);
            gl.framebuffer_texture_2d(all, *place, flat, Some(*texture), 0);
        }
        let colours = pictures.iter().map(|p| p.0);
        let colours: Vec<u32> = colours.filter(|p| *p != glow::DEPTH_ATTACHMENT).collect();
        gl.draw_buffers(if colours.is_empty() {
            &[glow::NONE]
        } else {
            &colours
        });
        let whole = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        // To ask what was bound before stops the engine in a browser, when nothing was.
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Ok((framebuffer, whole))
    }
}

/// A picture with one number for each pixel, and what draws to it. Not all browsers can add up in
/// one with fractions.
unsafe fn veil(gl: &glow::Context) -> Result<Option<(glow::Texture, glow::Framebuffer)>, String> {
    unsafe {
        gl.active_texture(glow::TEXTURE2);
        let texture = picture(gl, glow::R16F, (VEIL, VEIL), true)?;
        let (framebuffer, whole) = drawn_to(gl, &[(glow::COLOR_ATTACHMENT0, texture)])?;
        gl.active_texture(glow::TEXTURE0);
        Ok(whole.then_some((texture, framebuffer)))
    }
}

impl Sums {
    unsafe fn new(gl: &glow::Context, size: (i32, i32)) -> Result<Self, String> {
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            let colours = picture(gl, glow::RGBA16F, size, true)?;
            let lost = picture(gl, glow::RG16F, size, true)?;
            let depth = picture(gl, glow::DEPTH_COMPONENT24, size, false)?;
            gl.bind_texture(glow::TEXTURE_2D, None);
            let (nearest, _) = drawn_to(gl, &[(glow::DEPTH_ATTACHMENT, depth)])?;
            let all = [
                (glow::COLOR_ATTACHMENT0, colours),
                (glow::COLOR_ATTACHMENT1, lost),
            ];
            let (all, whole) = drawn_to(gl, &all)?;
            let made = Self {
                size,
                textures: [colours, lost, depth],
                nearest,
                all,
            };
            whole
                .then_some(made)
                .ok_or("this graphics card can't add up clouds".into())
        }
    }
}

impl Buffers {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                array: gl.create_vertex_array()?,
                corners: gl.create_buffer()?,
                indices: gl.create_buffer()?,
                count: 0,
            })
        }
    }

    unsafe fn fill(&mut self, gl: &glow::Context, (corners, indices): &Shape) {
        let stride = size_of::<Corner>() as i32;
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
            let bytes = bytemuck::cast_slice(corners);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            gl.vertex_attrib_pointer_f32(0, 4, glow::UNSIGNED_SHORT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 4, glow::BYTE, true, stride, 8);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            let bytes = bytemuck::cast_slice(indices);
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            (0..4).for_each(|i| gl.enable_vertex_attrib_array(i));
            (2..4).for_each(|i| gl.vertex_attrib_divisor(i, 1));
            gl.bind_vertex_array(None);
        }
        self.count = indices.len() as i32;
    }

    /// The one at a place in `places`.
    unsafe fn draw(&self, gl: &glow::Context, places: glow::Buffer, at: usize) {
        if self.count == 0 {
            return;
        }
        unsafe {
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(places));
            let from = at as i32 * 24;
            gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, 24, from);
            gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, 24, from + 16);
            gl.draw_elements_instanced(glow::TRIANGLES, self.count, glow::UNSIGNED_INT, 0, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grown(number: usize, seconds: f64) -> Vec<Shape> {
        let mut growing = Growing::new(number, seconds);
        std::iter::repeat_with(|| growing.step())
            .flatten()
            .next()
            .unwrap()
    }

    #[test]
    fn each_form_is_a_closed_cloud_in_all_sizes() {
        for (number, kind) in KINDS.into_iter().enumerate() {
            let shapes = grown(number, 100.0);
            assert_eq!(shapes.len(), LODS);
            for (lod, (corners, indices)) in shapes.iter().enumerate() {
                let far = lod > 1 && kind == Kind::Wisp;
                assert!(indices.len() > 60 || far, "{number} {lod}");
                // All together its sides look nowhere, as those of what is closed.
                let mut sum = glam::I64Vec3::ZERO;
                for side in indices.as_chunks::<3>().0 {
                    let [a, b, c] = side.map(|i| {
                        let [x, y, z, _] = corners[i as usize].at.map(i64::from);
                        glam::I64Vec3::new(x, y, z)
                    });
                    sum += (b - a).cross(c - a);
                }
                assert_eq!(sum, glam::I64Vec3::ZERO, "{number} {lod}");
                // The cube is large enough.
                let edge = ((CELLS >> lod) as f32 * PARTS) as u16;
                let inside = |c: &Corner| c.at[..3].iter().all(|v| *v > 0 && *v < edge);
                assert!(lod > 1 || corners.iter().all(inside), "{number} {lod}");
            }
            let quads = |i: usize| shapes[i].1.len() / 6;
            assert!(quads(0) < 14_000 && quads(1) < quads(0) / 2);
        }
    }

    #[test]
    fn sides_add_up_to_how_thick_a_cloud_is() {
        for (number, kind) in KINDS.into_iter().enumerate() {
            let mut growing = Growing::new(number, 100.0);
            while growing.cells.is_none() {
                growing.step();
            }
            let cells = growing.cells.as_ref().unwrap().0.clone();
            let mut shape = Shape::default();
            sides(&cells, 0..CELLS, &mut shape);
            // Along the way down, the sides that look away less those that look here, over all of it.
            let at = |i: u32| {
                let [x, y, z, _] = shape.0[i as usize].at.map(|v| f32::from(v) / PARTS);
                Vec3::new(x, y, z).as_dvec3()
            };
            let all = shape.1.as_chunks::<3>().0.iter().map(|side| {
                let [a, b, c] = side.map(at);
                (b - a).cross(c - a).y / 2.0 * (a.y + b.y + c.y) / 3.0
            });
            let (thick, full) = (all.sum::<f64>(), f64::from(cells.full.iter().sum::<f32>()));
            let most = if kind == Kind::Wisp { 0.6 } else { 0.06 };
            assert!(
                (thick / full - 1.0).abs() < most,
                "{number}: {thick} {full}"
            );
        }
    }

    #[test]
    fn puffs_repeat_without_a_seam() {
        for i in 0..200 {
            let p = Vec3::new(dice(i, 0, 1), dice(i, 0, 2), dice(i, 0, 3)) * 4.0;
            let again = p + 4.0 * Vec3::new(1.0, -1.0, 2.0);
            assert!((puffs(p, 4) - puffs(again, 4)).abs() < 1e-3);
        }
        assert!(frays().iter().any(|c| c[3] > 150) && frays().iter().any(|c| c[3] < 90));
    }

    #[test]
    fn lightning_reaches_the_ground() {
        for seed in 0..50 {
            let (corners, indices) = bolt(seed);
            let low = corners.iter().map(|c| c.at[1]).min();
            assert_eq!(low, Some(0), "{seed}");
            assert!(indices.len() < 60_000, "{}", indices.len());
        }
    }

    #[test]
    fn large_cells_stay_whole_inside() {
        let mut tree = Octree::new(Symmetry::None);
        let form = Form::new(4, 0.0);
        let root = form.grow(&mut tree, &form.balls, Vec3::ZERO, 1.0, LEVELS);
        fn largest(tree: &Octree, link: Link, level: u8) -> u8 {
            match tree.node(link) {
                Node::Solid(_) => level,
                _ => tree.children(link).filter(|_| level > 0).map_or(0, |all| {
                    all.into_iter()
                        .map(|c| largest(tree, c, level - 1))
                        .max()
                        .unwrap_or(0)
                }),
            }
        }
        assert!(largest(&tree, root, LEVELS) >= 3);
        assert!(tree.len() < 12_000, "{}", tree.len());
    }

    #[test]
    fn forms_change_slowly() {
        let cells = |seconds: f64| {
            let mut growing = Growing::new(1, seconds);
            while growing.step < STEPS {
                growing.step();
            }
            let root = growing.root();
            Cells::of(&growing.tree, root).full
        };
        let (a, b, c) = (cells(500.0), cells(501.0), cells(560.0));
        let other = |b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>();
        let all = a.iter().sum::<f32>();
        assert!(
            other(&b) > 0.0 && other(&b) < all * 0.03,
            "{} of {all}",
            other(&b)
        );
        assert!(other(&c) > all * 0.1, "{} of {all}", other(&c));
    }

    #[test]
    fn the_wind_takes_all_along() {
        let mut clouds = Clouds {
            cover: 0.5,
            at: DVec3::new(0.0, 500.0, 0.0),
            drift: DVec3::ZERO,
            wind: DVec3::ZERO,
            seconds: 0.0,
            flash: None,
        };
        let before = placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]);
        assert!(before.len() > 100, "{}", before.len());
        clouds.drift.x = 5.0;
        let after = placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]);
        let near = |p: &&Placed| p.at.truncate().length() < 4000.0;
        for p in before.iter().filter(near) {
            let moved = |q: &Placed| q.at.distance(p.at + Vec3::X * 5.0) < 0.01;
            assert!(after.iter().any(moved), "{p:?}");
        }
        clouds.cover = 0.0;
        assert!(placed(&clouds, DVec3::ZERO, DVec3::ZERO, &[]).is_empty());
    }
}
