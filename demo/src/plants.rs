//! Trees and foliage. Each species is grown by a cellular automaton in a few variants
//! and levels of detail, see [`models`]; the renderer draws many instances of each.
//! Placement depends only on the seed and the ground, so it is the same in
//! every runtime and whichever way an area is reached.

pub mod models;

use glam::{Vec2, Vec3};

use self::models::Shape;
use crate::{
    landscape::{Climate, hash, ramp32},
    mesh::{Instance, Plant, Vertex},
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

pub const VARIANTS: usize = 3;
/// Models of a variant, from finest to coarsest.
pub const DETAILS: usize = 4;

fn model_index(species: Species, variant: usize, detail: usize) -> u16 {
    ((species as usize * VARIANTS + variant) * DETAILS + detail) as u16
}

/// The species of a model, and which individual it is.
pub fn who(model: u16) -> (Species, usize) {
    let model = model as usize / DETAILS;
    (Species::ALL[model / VARIANTS], model % VARIANTS)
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

// Rocks. The other models are grown, in [`models`].

/// A lumpy ellipsoid: 8, 20 or 80 triangles.
fn blob(
    shape: &mut Shape,
    middle: Vec3,
    radius: Vec3,
    fineness: usize,
    rough: f32,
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
        // Darker below.
        let up = (t[0] + t[1] + t[2]).normalize_or(Vec3::Y).y;
        let light = (255.0 * (0.9 + 0.1 * up)) as u8;
        let points = t.map(point);
        let [a, b, c] = points;
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y) * 127.0;
        let base = shape.vertices.len() as u32;
        shape.vertices.extend(points.map(|p| Vertex {
            position: p.to_array(),
            normal: [normal.x as i8, normal.y as i8, normal.z as i8, 0],
            color: [light, light, light, 255],
        }));
        shape.indices.extend([base, base + 1, base + 2]);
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

/// Point on the unit circle, about `t` of the way around, without
/// trigonometry: runtimes may round that differently.
pub(crate) fn circle(t: f32) -> Vec2 {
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

pub(crate) fn icosahedron() -> [[Vec3; 3]; 20] {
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
}
