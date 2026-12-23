//! Trees and foliage. Each species is grown from random numbers in a few
//! variants and levels of detail; the renderer draws many instances of each.
//! Placement depends only on the seed and the ground, so it is the same in
//! every runtime and whichever way an area is reached.

use glam::{Vec2, Vec3};

use crate::{
    landscape::{Climate, hash, ramp32},
    mesh::Vertex,
    params::{Param, Params, Trait},
    terrain::{METRE, canopy_color, grass_color},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    Oak,
    Birch,
    Spruce,
    SnowySpruce,
    Pine,
    Jungle,
    Acacia,
    Palm,
    Dead,
    Cactus,
    Shrub,
    Fern,
    Rock,
    Reed,
    Tuft,
    Flower,
}

use Species::*;

impl Species {
    pub const ALL: [Species; 16] = [
        Oak,
        Birch,
        Spruce,
        SnowySpruce,
        Pine,
        Jungle,
        Acacia,
        Palm,
        Dead,
        Cactus,
        Shrub,
        Fern,
        Rock,
        Reed,
        Tuft,
        Flower,
    ];
}

const VARIANTS: usize = 3;
/// Models of a variant, from finest to coarsest.
const DETAILS: usize = 4;
pub const MODELS: usize = Species::ALL.len() * VARIANTS * DETAILS;

fn model_index(species: Species, variant: usize, detail: usize) -> u16 {
    ((species as usize * VARIANTS + variant) * DETAILS + detail) as u16
}

/// One plant, relative to its chunk, in metres.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub position: [f32; 3],
    pub width: f32,
    pub height: f32,
    /// Cosine and sine of the turn around y.
    pub turn: [f32; 2],
    /// Colour of the parts that take one, such as leaves.
    pub color: [u8; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct Plant {
    pub model: u16,
    pub instance: Instance,
}

// Placement

/// A square grid with at most one plant per tile.
struct Layer {
    seed: u32,
    /// Finest cells per tile.
    tile: i32,
    /// At most this many tiles per chunk side. In larger chunks, each plant
    /// stands for several and is larger.
    side: i32,
    /// Coarsest samples that still show the layer, in finest cells.
    last: i32,
    /// Growth when standing for four times as many.
    growth: f32,
    /// Model for samples this many quarters of a metre apart.
    details: fn(i32) -> usize,
    density: Param,
    size: Param,
    choose: fn(&Climate, f32, &mut Random) -> Option<Choice>,
}

const LAYERS: [Layer; 3] = [
    Layer {
        seed: 400,
        tile: 8 * METRE,
        side: 32,
        last: 32 * METRE,
        growth: 1.45,
        details: |step| match step {
            0 | 1 => 0,
            2 | 4 => 1,
            8 | 16 => 2,
            _ => 3,
        },
        density: Param::Trees,
        size: Param::TreeSize,
        choose: tree,
    },
    Layer {
        seed: 420,
        tile: 4 * METRE,
        side: 16,
        last: 4 * METRE,
        growth: 1.3,
        details: |step| match step {
            0 | 1 => 0,
            2 => 1,
            4 => 2,
            _ => 3,
        },
        density: Param::Bushes,
        size: Param::BushSize,
        choose: undergrowth,
    },
    Layer {
        seed: 440,
        tile: METRE / 2,
        side: 16,
        last: METRE,
        growth: 1.6,
        details: |step| match step {
            0 | 1 => 0,
            2 => 1,
            _ => 2,
        },
        density: Param::Grass,
        size: Param::GrassSize,
        choose: grass,
    },
];

/// Ground under a point: surface height in metres over the sea, slope, and
/// climate.
pub struct Spot {
    pub height: f32,
    pub slope: f32,
    pub climate: Climate,
}

/// Plants of a chunk column with `size` finest cells per side, sampled every
/// `step`. Heights stay relative to the sea. `spot` takes positions in metres
/// within the column.
pub fn place(
    params: &Params,
    origin: [i32; 2],
    size: i32,
    step: i32,
    spot: impl Fn(f32, f32) -> Spot,
) -> Vec<Plant> {
    let mut plants = Vec::new();
    let nearer = 2f64.powi(-params.whole(Param::ObjectRange));
    let kinds = [Trait::Trees, Trait::Bushes, Trait::Grass];
    for (kind, layer) in LAYERS.iter().enumerate() {
        // As in the biome with the most; fewer in others, below.
        let most = params.most(kinds[kind]);
        let density = params[layer.density] * most;
        if step as f64 * nearer > layer.last as f64 || density == 0.0 {
            continue;
        }
        // Tiles of half the size hold up to four times as many.
        let halves = (density > 1.0) as i32 + (density > 4.0) as i32;
        let share = density / (1 << (2 * halves)) as f64;
        let tile = layer.tile >> halves;
        // A tile may be larger than the smallest chunks.
        let tiles = (size / tile).max(1);
        let levels = (tiles / (layer.side << halves)).max(1).trailing_zeros();
        let side = tiles >> levels;
        let block = tile << levels;
        let seed = (params.whole(Param::Seed) as u32).wrapping_add(layer.seed);
        let detail = (layer.details)(step * 4 / METRE) as i32 - params.whole(Param::ObjectDetail);
        let detail = detail.clamp(0, DETAILS as i32 - 1) as usize;
        let growth = (0..levels).fold(1.0, |g, _| g * layer.growth);
        for n in 0..side * side {
            // Descend to one tile of the block. Smaller blocks on the way choose
            // alike, so coarser chunks show a part of the same plants.
            let mut at = [n % side, n / side];
            for (at, origin) in at.iter_mut().zip(origin) {
                *at += origin / block;
            }
            for level in (0..levels).rev() {
                let h = hash(at[0], at[1], seed.wrapping_add(level + 1));
                at = [
                    at[0] * 2 + (h >> 30 & 1) as i32,
                    at[1] * 2 + (h >> 31) as i32,
                ];
            }
            let rank = hash(at[0], at[1], seed.wrapping_add(15)) as f64;
            if rank >= share * 2f64.powi(32) {
                continue;
            }
            let mut random = Random(hash(at[0], at[1], seed) | 1);
            let [x, z] = [0, 1].map(|axis| {
                let corner = (at[axis] * tile - origin[axis]) as f32;
                (corner + tile as f32 * random.within(0.05, 0.95)) / METRE as f32
            });
            let inside = 0.0..size as f32 / METRE as f32;
            if !(inside.contains(&x) && inside.contains(&z)) {
                continue;
            }
            let spot = spot(x, z);
            let mut climate = spot.climate;
            climate.above = spot.height;
            let here = climate.plants[kind] as f64 / most;
            if climate.lava || rank >= here * share * 2f64.powi(32) {
                continue;
            }
            let Some(choice) = (layer.choose)(&climate, spot.slope, &mut random) else {
                continue;
            };
            let size = choice.size * params[layer.size] as f32 * random.within(0.75, 1.3);
            let light = random.within(0.82, 1.15);
            let half = random.within(-1.0, 1.0);
            let [cos, sin] = [1.0 - half * half, 2.0 * half].map(|v| v / (1.0 + half * half));
            let sign = if random.chance(0.5) { 1.0 } else { -1.0 };
            let [r, g, b] = choice.color.map(|c| (c * light).min(255.0) as u8);
            plants.push(Plant {
                model: model_index(choice.species, random.below(VARIANTS), detail),
                instance: Instance {
                    position: [x, spot.height, z],
                    width: size * growth,
                    height: size * random.within(0.9, 1.15) * (1.0 + 0.3 * (growth - 1.0)),
                    turn: [cos * sign, sin * sign],
                    color: [r, g, b, 255],
                },
            });
        }
    }
    plants.sort_by_key(|p| p.model);
    plants
}

struct Choice {
    species: Species,
    size: f32,
    color: [f32; 3],
}

fn choice(species: Species, size: f32, color: [f32; 3]) -> Option<Choice> {
    Some(Choice {
        species,
        size,
        color,
    })
}

fn scaled(color: [f32; 3], by: f32) -> [f32; 3] {
    color.map(|c| c * by)
}

const DRY_WOOD: [f32; 3] = [150.0, 128.0, 104.0];

fn tree(c: &Climate, slope: f32, random: &mut Random) -> Option<Choice> {
    if c.above < 0.4 || slope > 1.1 {
        return None;
    }
    let warmth = c.warmth();
    let leaves = scaled(canopy_color(c), 1.15);
    let (roll, kind) = (random.within(0.0, 1.0), random.within(0.0, 1.0));
    if warmth > 0.62 && c.above < 14.0 && c.swamp < 0.5 && roll < 0.22 {
        // Coasts and river banks.
        return choice(Palm, 1.0, [106.0, 150.0, 58.0]);
    }
    if c.volcano > 0.4 {
        return (roll < 0.03)
            .then_some(())
            .and_then(|()| choice(Dead, 0.8, DRY_WOOD));
    }
    let forest = c.forest();
    if roll > 0.9 * forest {
        // Lone trees in open land.
        let open = (1.0 - c.dunes) * (1.0 - c.mesa) * ramp32(warmth, 0.24, 0.34);
        let savanna = ramp32(warmth, 0.58, 0.66) * ramp32(c.moisture, 0.2, 0.34);
        if roll < 1.0 - open * (0.008 + 0.06 * savanna) {
            return None;
        }
    }
    let autumn = c.autumn();
    let birch = random.chance(0.25 + 0.5 * ramp32(c.groves, 0.0, 0.3));
    match warmth {
        _ if c.swamp > 0.5 && kind < 0.3 => choice(Dead, 0.9, DRY_WOOD),
        w if w < 0.27 + 0.04 * kind => choice(SnowySpruce, 0.75, leaves),
        w if w < 0.42 + 0.06 * kind => match kind {
            k if k < 0.15 => choice(Pine, 1.0, leaves),
            k if k > 0.9 => choice(Birch, 0.9, [190.0, 178.0, 70.0]),
            _ => choice(Spruce, 1.0, leaves),
        },
        w if w < 0.62 + 0.06 * kind => {
            let species = if birch { Birch } else { Oak };
            if random.chance(autumn * 0.8) {
                let color = match kind {
                    k if k < 0.35 => [206.0, 122.0, 40.0],
                    k if k < 0.65 => [214.0, 168.0, 54.0],
                    _ => [170.0, 66.0, 40.0],
                };
                return choice(species, 1.0, color);
            }
            if kind < 0.12 {
                return choice(Pine, 1.0, leaves);
            }
            choice(species, 1.0, leaves)
        }
        _ if c.moisture > 0.52 => match kind {
            k if k < 0.12 => choice(Palm, 1.2, [92.0, 146.0, 52.0]),
            _ => choice(Jungle, 1.0, leaves),
        },
        _ => choice(Acacia, 1.0, leaves),
    }
}

fn undergrowth(c: &Climate, slope: f32, random: &mut Random) -> Option<Choice> {
    let warmth = c.warmth();
    let (roll, kind) = (random.within(0.0, 1.0), random.within(0.0, 1.0));
    if c.above < 0.5 {
        // In shallow water and at its edge.
        let grows = c.above > 0.05 && warmth > 0.35 && c.dunes < 0.5 && roll < 0.6;
        return if grows {
            choice(Reed, 1.0, [128.0, 142.0, 74.0])
        } else {
            None
        };
    }
    let rock = |size: f32| {
        let color = if c.mesa > 0.5 {
            [178.0, 100.0, 62.0]
        } else if c.volcano > 0.5 {
            [70.0, 64.0, 66.0]
        } else {
            [128.0, 128.0, 128.0]
        };
        choice(Rock, size * (0.5 + kind), color)
    };
    let stony = 0.015 + 0.12 * c.volcano + 0.05 * c.mesa + 0.08 * ramp32(slope, 0.6, 1.0);
    if roll < stony * (1.0 - 0.9 * c.dunes) {
        return rock(1.0);
    }
    if slope > 1.2 || warmth < 0.19 || c.volcano > 0.6 {
        return None;
    }
    let roll = random.within(0.0, 1.0);
    if c.dunes.max(c.mesa) > 0.5 {
        return match roll {
            r if r < 0.02 => choice(Cactus, 1.0, [86.0, 128.0, 70.0]),
            r if r < 0.05 => choice(Shrub, 0.6, [150.0, 140.0, 82.0]),
            _ => None,
        };
    }
    let forest = c.forest();
    let fern = 0.5 * forest * ramp32(warmth, 0.36, 0.46);
    let shrub = 0.04 + 0.16 * forest + 0.1 * ramp32(c.groves, 0.1, 0.4);
    if roll < fern {
        choice(
            Fern,
            0.8 + 0.7 * ramp32(warmth, 0.6, 0.75),
            scaled(canopy_color(c), 1.35),
        )
    } else if roll < fern + shrub {
        // Tundra has only low ones.
        choice(
            Shrub,
            0.4 + 0.6 * ramp32(warmth, 0.28, 0.42),
            scaled(canopy_color(c), 1.2),
        )
    } else {
        None
    }
}

fn grass(c: &Climate, slope: f32, random: &mut Random) -> Option<Choice> {
    let warmth = c.warmth();
    if c.above < 0.3 || slope > 1.1 || (c.above < 3.5 && c.swamp < 0.3) {
        return None;
    }
    let bare = c.dunes.max(c.mesa).max(c.volcano);
    let cover =
        (1.0 - bare) * ramp32(warmth, 0.19, 0.4) * (0.45 + 0.5 * ramp32(c.moisture, 0.2, 0.5));
    if !random.chance(cover * (1.0 - 0.45 * c.forest())) {
        return None;
    }
    let meadow = ramp32(c.groves, 0.0, 0.35) * ramp32(c.moisture, 0.35, 0.5);
    if random.chance(0.015 + 0.12 * meadow) {
        // Patches lean to one colour.
        let colors = [
            [240.0, 236.0, 226.0],
            [238.0, 200.0, 60.0],
            [206.0, 76.0, 66.0],
            [142.0, 104.0, 198.0],
        ];
        let patch = ((c.groves + 1.0) * 14.0) as usize + random.below(2);
        return choice(Flower, 1.0, colors[patch % 4]);
    }
    // Savanna grass is tall.
    let tall = ramp32(warmth, 0.56, 0.66) * (1.0 - ramp32(c.moisture, 0.4, 0.55));
    choice(Tuft, 0.8 + 0.7 * tall, scaled(grass_color(c), 1.05))
}

// Models

/// All models in one pair of buffers.
pub struct Library {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// First index and number of indices per model.
    pub ranges: Vec<(u32, u32)>,
}

impl Library {
    pub fn grow(params: &Params) -> Self {
        let mut parts = Parts {
            branches: params.whole(Param::Branches),
            forks: params.whole(Param::Forks),
            leafiness: params[Param::Leaves],
            ..Parts::default()
        };
        let mut ranges = Vec::with_capacity(MODELS);
        for species in Species::ALL {
            for variant in 0..VARIANTS {
                for detail in 0..DETAILS {
                    let first = parts.indices.len() as u32;
                    let mut random = Random(hash(species as i32, variant as i32, 77) | 1);
                    parts.plant(species, detail, &mut random);
                    ranges.push((first, parts.indices.len() as u32 - first));
                }
            }
        }
        Self {
            vertices: parts.vertices,
            indices: parts.indices,
            ranges,
        }
    }
}

const BARK: [f32; 3] = [104.0, 80.0, 58.0];
const WHITE: [f32; 3] = [255.0, 255.0, 255.0];

/// How a branching tree grows. Lengths in metres.
struct Habit {
    height: f32,
    radius: f32,
    /// Part of the height below the first branches.
    bare: f32,
    forks: usize,
    levels: usize,
    /// Sideways against upward growth.
    spread: f32,
    leaves: Vec3,
    bark: [f32; 3],
}

#[derive(Default)]
struct Parts {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    branches: i32,
    forks: i32,
    leafiness: f64,
}

impl Parts {
    /// A usual number of branches as changed by the parameters.
    fn more(&self, branches: usize) -> usize {
        (branches as i32 + self.branches).max(1) as usize
    }

    /// Leaves are white and take the colour of the instance; other parts keep
    /// their own.
    fn triangle(&mut self, points: [Vec3; 3], normal: Vec3, color: [f32; 3], tinted: bool) {
        let base = self.vertices.len() as u32;
        let normal = normal.normalize_or(Vec3::Y) * 127.0;
        let [r, g, b] = color.map(|c| c.clamp(0.0, 255.0) as u8);
        self.vertices.extend(points.map(|p| Vertex {
            position: p.to_array(),
            normal: [normal.x as i8, normal.y as i8, normal.z as i8, 0],
            color: [r, g, b, if tinted { 255 } else { 0 }],
        }));
        self.indices.extend([base, base + 1, base + 2]);
    }

    fn flat(&mut self, points: [Vec3; 3], color: [f32; 3], tinted: bool) {
        let [a, b, c] = points;
        self.triangle(points, (b - a).cross(c - a), color, tinted);
    }

    fn limb(
        &mut self,
        [from, to]: [Vec3; 2],
        [r0, r1]: [f32; 2],
        sides: usize,
        color: [f32; 3],
        tinted: bool,
    ) {
        let along = (to - from).normalize_or(Vec3::Y);
        let across = along.cross(if along.x.abs() < 0.7 {
            Vec3::X
        } else {
            Vec3::Z
        });
        let u = across.normalize_or(Vec3::X);
        let v = u.cross(along);
        let ring = |i: usize| {
            let p = circle(i as f32 / sides as f32);
            u * p.x + v * p.y
        };
        for i in 0..sides {
            let (p, q) = (ring(i), ring((i + 1) % sides));
            let quad = [from + p * r0, from + q * r0, to + q * r1, to + p * r1];
            self.triangle([quad[0], quad[2], quad[1]], p + q, color, tinted);
            if r1 > 0.0 {
                self.triangle([quad[0], quad[3], quad[2]], p + q, color, tinted);
            }
        }
    }

    /// A lumpy ellipsoid: 8, 20 or 80 triangles.
    fn blob(
        &mut self,
        middle: Vec3,
        radius: Vec3,
        fineness: usize,
        rough: f32,
        color: [f32; 3],
        random: &mut Random,
    ) {
        let salt = random.next();
        let point = |p: Vec3| {
            let p = p.normalize();
            // The same corner moves alike in all its triangles.
            let [x, y, z] = (p * 50.0).to_array().map(|v| v.round() as i32);
            let h = hash(x + 131 * y, z, salt) >> 16;
            middle + p * radius * (1.0 + rough * (h as f32 / 32768.0 - 1.0))
        };
        let mut face = |t: [Vec3; 3]| {
            // Darker below, as if shaded by the leaves above.
            let up = (t[0] + t[1] + t[2]).normalize_or(Vec3::Y).y;
            self.flat(t.map(point), scaled(color, 0.9 + 0.1 * up), true);
        };
        if fineness == 0 {
            for i in 0..8 {
                let sign = |bit: u32| if i >> bit & 1 == 0 { 1.0 } else { -1.0 };
                let (x, y, z) = (Vec3::X * sign(0), Vec3::Y * sign(1), Vec3::Z * sign(2));
                let odd = sign(0) * sign(1) * sign(2) < 0.0;
                face(if odd { [x, z, y] } else { [x, y, z] });
            }
            return;
        }
        for t in icosahedron() {
            if fineness == 1 {
                face(t);
                continue;
            }
            let [a, b, c] = t;
            let [d, e, f] = [(a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0];
            [[a, d, f], [d, b, e], [f, e, c], [d, e, f]]
                .into_iter()
                .for_each(&mut face);
        }
    }

    /// Loose leaves around an ellipsoid.
    fn leaves(&mut self, middle: Vec3, radius: Vec3, count: usize, size: f32, random: &mut Random) {
        for _ in 0..(count as f64 * self.leafiness) as usize {
            let out = random.direction();
            let at = middle + out * radius * random.within(0.9, 1.15);
            let side = out.cross(random.direction()).normalize_or(Vec3::X) * size;
            let tip = (random.direction() + out).normalize_or(Vec3::Y) * size * 1.6;
            let shade = 0.85 + 0.25 * out.y + random.within(-0.08, 0.08);
            self.triangle(
                [at - side * 0.5, at + side * 0.5, at + tip],
                out,
                scaled(WHITE, shade.min(1.0)),
                true,
            );
        }
    }

    /// A blade or leaf from `from`, bending toward the ground.
    fn blade(
        &mut self,
        from: Vec3,
        out: Vec3,
        width: f32,
        droop: f32,
        parts: usize,
        color: [f32; 3],
    ) {
        let side = out.cross(Vec3::Y).normalize_or(Vec3::X) * width / 2.0;
        let at = |i: usize| {
            let t = i as f32 / parts as f32;
            from + out * t - Vec3::Y * (droop * t * t)
        };
        let half = |i: usize| side * (1.0 - i as f32 / parts as f32);
        for i in 0..parts {
            let (a, b) = (at(i), at(i + 1));
            // Lit like the ground, so that grass blends into it.
            let color = scaled(color, 0.7 + 0.3 * (i + 1) as f32 / parts as f32);
            self.triangle(
                [a - half(i), a + half(i), b + half(i + 1)],
                Vec3::Y,
                color,
                true,
            );
            if i + 1 < parts {
                self.triangle(
                    [a - half(i), b + half(i + 1), b - half(i + 1)],
                    Vec3::Y,
                    color,
                    true,
                );
            }
        }
    }

    fn plant(&mut self, species: Species, detail: usize, random: &mut Random) {
        let habit = |height, radius, bare, forks, levels, spread, leaves: [f32; 3], bark| Habit {
            height,
            radius,
            bare,
            forks,
            levels,
            spread,
            leaves: Vec3::from_array(leaves),
            bark,
        };
        let white_bark = [214.0, 210.0, 200.0];
        match species {
            Oak => self.tree(
                habit(11.0, 0.42, 0.3, 4, 2, 1.0, [2.1, 1.7, 2.1], BARK),
                detail,
                random,
            ),
            Birch => self.tree(
                habit(12.5, 0.2, 0.35, 3, 2, 0.45, [1.3, 1.7, 1.3], white_bark),
                detail,
                random,
            ),
            Pine => self.tree(
                habit(
                    16.0,
                    0.34,
                    0.6,
                    4,
                    1,
                    1.0,
                    [2.0, 0.9, 2.0],
                    [134.0, 88.0, 58.0],
                ),
                detail,
                random,
            ),
            Jungle => self.tree(
                habit(
                    23.0,
                    0.7,
                    0.55,
                    4,
                    2,
                    1.1,
                    [3.3, 1.9, 3.3],
                    [112.0, 96.0, 76.0],
                ),
                detail,
                random,
            ),
            Acacia => self.tree(
                habit(
                    7.5,
                    0.28,
                    0.4,
                    4,
                    2,
                    1.5,
                    [2.0, 0.55, 2.0],
                    [110.0, 90.0, 68.0],
                ),
                detail,
                random,
            ),
            Dead => self.tree(
                habit(7.5, 0.24, 0.3, 3, 2, 0.8, [0.0; 3], DRY_WOOD),
                detail,
                random,
            ),
            Spruce => self.conifer(false, detail, random),
            SnowySpruce => self.conifer(true, detail, random),
            Palm => self.palm(detail, random),
            Cactus => self.cactus(detail, random),
            Shrub => {
                for i in 0..[5, 4, 2, 1][detail] {
                    let p = circle(random.within(0.0, 1.0)) * if i == 0 { 0.0 } else { 0.7 };
                    let r = random.within(0.45, 0.75) * if detail == 3 { 1.5 } else { 1.0 };
                    let (middle, radius) =
                        (Vec3::new(p.x, r * 0.6, p.y), Vec3::new(r, r * 0.85, r));
                    self.blob(middle, radius, [2, 1, 1, 0][detail], 0.18, WHITE, random);
                    if detail == 0 {
                        self.leaves(middle, radius, 36, 0.12, random);
                    }
                }
            }
            Fern => {
                let count = [9, 7, 5, 3][detail];
                for i in 0..count {
                    let p = circle((i as f32 + random.within(0.0, 0.6)) / count as f32);
                    let out = Vec3::new(p.x, 0.75, p.y) * random.within(0.7, 1.1);
                    self.blade(Vec3::ZERO, out, 0.34, 0.6, [4, 3, 2, 1][detail], WHITE);
                }
            }
            Rock => {
                let radius = Vec3::new(
                    random.within(0.6, 1.1),
                    random.within(0.4, 0.8),
                    random.within(0.6, 1.0),
                );
                self.blob(
                    Vec3::Y * 0.15,
                    radius,
                    [2, 1, 1, 0][detail],
                    0.25,
                    WHITE,
                    random,
                );
            }
            Reed => {
                for i in 0..[14, 9, 6, 4][detail] {
                    let p = circle(random.within(0.0, 1.0)) * random.within(0.1, 1.3);
                    let from = Vec3::new(p.x, -0.4, p.y);
                    let lean = random.direction() * 0.25;
                    let height = random.within(1.5, 2.4);
                    self.blade(from, Vec3::new(lean.x, height, lean.z), 0.09, 0.0, 1, WHITE);
                    if i % 3 == 0 && detail < 2 {
                        let top = from + Vec3::new(lean.x, height, lean.z) * 0.9;
                        self.limb(
                            [top, top + Vec3::Y * 0.3],
                            [0.05, 0.05],
                            3,
                            [96.0, 62.0, 38.0],
                            false,
                        );
                    }
                }
            }
            Tuft => {
                for _ in 0..[9, 6, 4, 3][detail] {
                    let p = circle(random.within(0.0, 1.0));
                    let from = Vec3::new(p.x, 0.0, p.y) * random.within(0.0, 0.25);
                    let out = Vec3::new(p.x * 0.28, random.within(0.3, 0.55), p.y * 0.28);
                    let width = [0.06, 0.09, 0.14, 0.2][detail];
                    self.blade(
                        from,
                        out,
                        width,
                        0.08,
                        if detail == 0 { 2 } else { 1 },
                        WHITE,
                    );
                }
            }
            Flower => {
                for _ in 0..[4, 3, 2, 1][detail] {
                    let p = circle(random.within(0.0, 1.0)) * random.within(0.0, 0.25);
                    let height = random.within(0.25, 0.5);
                    let (foot, head) = (
                        Vec3::new(p.x, 0.0, p.y),
                        Vec3::new(p.x * 1.4, height, p.y * 1.4),
                    );
                    self.triangle(
                        [foot - Vec3::X * 0.012, foot + Vec3::X * 0.012, head],
                        Vec3::Y,
                        [84.0, 132.0, 58.0],
                        false,
                    );
                    let petals = [5, 4, 3, 3][detail];
                    let size = [0.075, 0.085, 0.11, 0.15][detail];
                    for i in 0..petals {
                        let [a, b] = [i, i + 1].map(|i| {
                            let p = circle((i % petals) as f32 / petals as f32) * size;
                            head + Vec3::new(p.x, 0.02, p.y)
                        });
                        self.triangle([head, b, a], Vec3::Y, WHITE, true);
                    }
                }
            }
        }
    }

    /// Branches that fork again and again, with leaves at the tips.
    fn tree(&mut self, habit: Habit, detail: usize, random: &mut Random) {
        let habit = Habit {
            forks: self.more(habit.forks),
            levels: (habit.levels as i32 + self.forks).max(1) as usize,
            ..habit
        };
        let mut tips = Vec::new();
        let fork = Vec3::new(
            random.within(-0.06, 0.06) * habit.height,
            habit.bare * habit.height,
            random.within(-0.06, 0.06) * habit.height,
        );
        let sides = [6, 4, 3, 3][detail];
        let root = Vec3::Y * -0.8;
        let thin = habit.radius * 0.65;
        self.limb(
            [root, fork],
            [habit.radius * 1.15, thin],
            sides,
            habit.bark,
            false,
        );
        // Levels shrink by this much, and together reach the top.
        let shrink: f32 = 0.7;
        let total = (0..habit.levels)
            .fold((0.0, 1.0), |(sum, l), _| (sum + l, l * shrink))
            .0;
        let length = (habit.height * (1.0 - habit.bare) - habit.leaves.y) / total;
        self.branch(
            &habit,
            detail,
            [fork, Vec3::Y],
            [length, thin],
            habit.levels,
            &mut tips,
            random,
        );
        if habit.leaves == Vec3::ZERO {
            return;
        }
        if detail < 2 {
            for &tip in &tips {
                let radius = habit.leaves * random.within(0.8, 1.2);
                self.blob(tip, radius, 2 - detail, 0.16, WHITE, random);
                if detail == 0 {
                    self.leaves(tip, radius, 44, 0.24, random);
                }
            }
            return;
        }
        // One shape around all tips, less than full as the gaps are gone.
        let (lo, hi) = tips
            .iter()
            .fold((tips[0], tips[0]), |(lo, hi), &t| (lo.min(t), hi.max(t)));
        let radius = (hi - lo) / 2.0 + habit.leaves * 0.8;
        self.blob(
            (lo + hi) / 2.0,
            radius,
            3 - detail,
            0.12,
            scaled(WHITE, 0.93),
            random,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn branch(
        &mut self,
        habit: &Habit,
        detail: usize,
        [from, along]: [Vec3; 2],
        [length, radius]: [f32; 2],
        levels: usize,
        tips: &mut Vec<Vec3>,
        random: &mut Random,
    ) {
        let start = random.within(0.0, 1.0);
        // One goes on upward, the others around it.
        for i in 0..=habit.forks {
            let p = circle(start + (i as f32 + random.within(-0.15, 0.15)) / habit.forks as f32);
            let out =
                Vec3::new(p.x, 0.0, p.y) * habit.spread * if i == habit.forks { 0.1 } else { 1.0 };
            let direction = (along * 0.75 + Vec3::Y * 0.25 + out).normalize_or(Vec3::Y);
            let to = from + direction * length * random.within(0.8, 1.1);
            if detail < 2 && (detail == 0 || levels == habit.levels)
                || habit.leaves == Vec3::ZERO && detail < 3
            {
                self.limb(
                    [from, to],
                    [radius * 0.75, radius * 0.4],
                    [4, 3, 3, 3][detail],
                    habit.bark,
                    false,
                );
            }
            if levels > 1 {
                self.branch(
                    habit,
                    detail,
                    [to, direction],
                    [length * 0.7, radius * 0.5],
                    levels - 1,
                    tips,
                    random,
                );
            } else {
                tips.push(to);
            }
        }
    }

    /// Whorls of drooping branches, as jagged cones.
    fn conifer(&mut self, snowy: bool, detail: usize, random: &mut Random) {
        let height = random.within(13.0, 17.0);
        let sides = [5, 4, 3, 3][detail];
        self.limb(
            [Vec3::Y * -0.8, Vec3::Y * height * 0.6],
            [0.3, 0.12],
            sides,
            BARK,
            false,
        );
        let (tiers, points) = [(9, 9), (6, 7), (3, 5), (1, 4)][detail];
        let tiers = if detail < 3 { self.more(tiers) } else { tiers };
        for tier in 0..tiers {
            let t = tier as f32 / tiers as f32;
            let foot = height * (0.12 + 0.8 * t);
            let top = Vec3::Y * (foot + height * (0.1 + 0.95 / tiers as f32)).min(height);
            let reach = height * 0.23 * (1.0 - t) + 0.35;
            let start = random.within(0.0, 1.0);
            // Tips reach out and hang; notches between them lie further in.
            let ring: Vec<Vec3> = (0..points * 2)
                .map(|i| {
                    let tip = i % 2 == 0;
                    let r = reach * if tip { random.within(0.9, 1.15) } else { 0.62 };
                    let p = circle(start + i as f32 / (points * 2) as f32) * r;
                    Vec3::new(p.x, foot + if tip { 0.0 } else { height * 0.03 }, p.y)
                })
                .collect();
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let light = 0.78 + 0.22 * t + random.within(-0.05, 0.05);
                if snowy {
                    // Snow above, needles at the tips.
                    let [c, d] = [a, b].map(|p| p + (top - p) * 0.3);
                    self.flat([a, d, b], scaled(WHITE, light), true);
                    self.flat([a, c, d], scaled(WHITE, light), true);
                    self.flat([c, top, d], [232.0, 238.0, 244.0], false);
                } else {
                    self.flat([a, top, b], scaled(WHITE, light), true);
                }
                if detail < 2 {
                    self.flat(
                        [a, b, Vec3::Y * (foot + height * 0.05)],
                        scaled(WHITE, 0.5),
                        true,
                    );
                }
            }
        }
    }

    fn palm(&mut self, detail: usize, random: &mut Random) {
        let height = random.within(7.0, 10.0);
        let lean = circle(random.within(0.0, 1.0)) * random.within(0.8, 2.4);
        let joints = [6, 4, 2, 1][detail];
        let at = |i: usize| {
            let t = i as f32 / joints as f32;
            Vec3::new(lean.x * t * t, height * t, lean.y * t * t)
        };
        for i in 0..joints {
            let from = if i == 0 { Vec3::Y * -0.8 } else { at(i) };
            let radius = |i: usize| 0.24 - 0.1 * i as f32 / joints as f32;
            self.limb(
                [from, at(i + 1)],
                [radius(i), radius(i + 1)],
                [6, 4, 3, 3][detail],
                [140.0, 116.0, 84.0],
                false,
            );
        }
        let count = self.more([13, 10, 7, 5][detail]);
        for i in 0..count {
            let p = circle((i as f32 + random.within(-0.2, 0.2)) / count as f32);
            let out = Vec3::new(p.x * 3.4, random.within(0.6, 1.9), p.y * 3.4);
            let light = random.within(0.8, 1.0);
            let width = [0.7, 0.8, 1.0, 1.3][detail];
            self.blade(
                at(joints),
                out,
                width,
                3.0,
                [5, 3, 2, 1][detail],
                scaled(WHITE, light),
            );
        }
    }

    fn cactus(&mut self, detail: usize, random: &mut Random) {
        let sides = [8, 6, 4, 3][detail];
        let height = random.within(2.6, 4.5);
        let mut column = |from: Vec3, to: Vec3, radius: f32| {
            self.limb([from, to], [radius, radius], sides, WHITE, true);
            let cap = (to - from).normalize_or(Vec3::Y) * radius;
            self.limb([to, to + cap], [radius, 0.0], sides, WHITE, true);
        };
        column(Vec3::Y * -0.3, Vec3::Y * height, 0.26);
        for _ in 0..if detail < 3 { 2 + random.below(2) } else { 0 } {
            let p = circle(random.within(0.0, 1.0));
            let start = Vec3::Y * height * random.within(0.35, 0.6);
            let elbow = start + Vec3::new(p.x, 0.15, p.y) * 0.85;
            column(start, elbow, 0.16);
            column(elbow, elbow + Vec3::Y * random.within(0.7, 1.5), 0.17);
        }
    }
}

/// Point on the unit circle, about `t` of the way around, without
/// trigonometry: runtimes may round that differently.
fn circle(t: f32) -> Vec2 {
    let quarters = (t - t.floor()) * 4.0;
    let u = quarters - quarters.floor();
    let p = Vec2::new(1.0 - u * u, 2.0 * u) / (1.0 + u * u);
    match quarters as i32 & 3 {
        0 => p,
        1 => Vec2::new(-p.y, p.x),
        2 => -p,
        _ => Vec2::new(p.y, -p.x),
    }
}

fn icosahedron() -> [[Vec3; 3]; 20] {
    const T: f32 = std::f32::consts::GOLDEN_RATIO;
    let points = [
        [-1., T, 0.],
        [1., T, 0.],
        [-1., -T, 0.],
        [1., -T, 0.],
        [0., -1., T],
        [0., 1., T],
        [0., -1., -T],
        [0., 1., -T],
        [T, 0., -1.],
        [T, 0., 1.],
        [-T, 0., -1.],
        [-T, 0., 1.],
    ];
    [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ]
    .map(|t: [usize; 3]| t.map(|i| Vec3::from_array(points[i]).normalize()))
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        hash(self.0 as i32, 0, 1)
    }

    fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.next() >> 8) as f32 / (1 << 24) as f32
    }

    fn chance(&mut self, p: f32) -> bool {
        self.within(0.0, 1.0) < p
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 16) as usize * n) >> 16
    }

    fn direction(&mut self) -> Vec3 {
        loop {
            let v = Vec3::from_array([0; 3].map(|_| self.within(-1.0, 1.0)));
            if (0.01..1.0).contains(&v.length_squared()) {
                return v.normalize();
            }
        }
    }
}
