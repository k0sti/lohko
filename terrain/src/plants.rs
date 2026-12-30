//! Trees and foliage. Each species is grown by a cellular automaton in a few variants,
//! see [`models`]. Trees, bushes, cacti and boulders are cells of the ground, see [`cells`];
//! of ferns, reeds, grass and flowers the renderer draws many instances.
//! Placement depends only on the seed and the ground, so it is the same in
//! every runtime and whichever way an area is reached.

pub mod cells;
pub mod models;

use glam::Vec2;

use crate::{
    landscape::{Climate, LAPSE, hash, ramp32},
    mesh::{Instance, Plant},
    params::{Param, Params, Trait},
    terrain::{METRE, canopy_color, grass_color},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    Pebble,
}

use Species::*;

impl Species {
    pub const ALL: [Species; 17] = [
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
        Pebble,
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

const LAYERS: [Layer; 4] = [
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
    Layer {
        seed: 460,
        tile: METRE,
        side: 16,
        last: METRE,
        growth: 1.3,
        details: |step| match step {
            0 | 1 => 0,
            2 => 1,
            _ => 2,
        },
        density: Param::Pebbles,
        size: Param::PebbleSize,
        choose: pebble,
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
/// `step`: of trees (0), bushes (1), grass (2) and pebbles (3). Heights stay relative to
/// the sea. `spot` takes positions in metres within the column.
pub fn place(
    params: &Params,
    origin: [i32; 2],
    size: i32,
    step: i32,
    layers: std::ops::Range<usize>,
    spot: impl Fn(f32, f32) -> Spot,
) -> Vec<Plant> {
    let mut plants = Vec::new();
    let variety = params[Param::Variety] as f32;
    let nearer = 2f64.powi(-params.whole(Param::ObjectRange));
    let kinds = [Trait::Trees, Trait::Bushes, Trait::Grass];
    for kind in layers {
        let layer = &LAYERS[kind];
        // As in the biome with the most; fewer in others, below.
        let most = kinds.get(kind).map_or(1.0, |k| params.most(*k));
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
            // None grow in a lake or river, but for reeds at its edge, as at the sea.
            if let Some(water) = climate.fresh
                && spot.height < water + 0.5
            {
                climate.temperature -= water / LAPSE;
                climate.above -= water;
            }
            let here = climate.plants.get(kind).map_or(1.0, |p| *p as f64 / most);
            let stone = climate.boulder.is_some_and(|b| b > 0.1);
            if climate.lava || stone || rank >= here * share * 2f64.powi(32) {
                continue;
            }
            let Some(choice) = (layer.choose)(&climate, spot.slope, &mut random) else {
                continue;
            };
            // Most are near the middle, and the few far from it differ much.
            let usual = SIZES * if kind == 3 { 2.0 } else { 1.0 };
            let size = choice.size * params[layer.size] as f32 * random.about(usual * variety);
            let light = random.about(LIGHTS * variety);
            let half = random.within(-1.0, 1.0);
            let [cos, sin] = [1.0 - half * half, 2.0 * half].map(|v| v / (1.0 + half * half));
            let sign = if random.chance(0.5) { 1.0 } else { -1.0 };
            let color = choice
                .color
                .map(|c| c * light * random.about(0.5 * LIGHTS * variety));
            let [r, g, b] = color.map(|c| c.min(255.0) as u8);
            // The last byte tells the picture which plants can sway, and where fireflies live.
            let mark = match choice.species {
                Pebble => 0,
                Tuft | Reed | Fern if climate.warmth() > 0.44 && climate.above > 0.0 => 255,
                _ => 254,
            };
            plants.push(Plant {
                model: model_index(choice.species, random.below(VARIANTS), detail),
                instance: Instance {
                    position: [x, spot.height, z],
                    width: size * growth,
                    height: size * random.about(HEIGHTS * variety) * (1.0 + 0.3 * (growth - 1.0)),
                    turn: [cos * sign, sin * sign],
                    color: [r, g, b, mark],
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
        // Not where they are part of the ground.
        return c.boulder.is_none().then(|| rock(1.0)).flatten();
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

/// Small stones that lie loose: on shores, on slopes and where the ground is bare.
fn pebble(c: &Climate, slope: f32, random: &mut Random) -> Option<Choice> {
    if c.above < -1.5 || slope > 1.3 || c.swamp > 0.6 {
        return None;
    }
    let shore = 1.0 - ramp32(c.above, 0.5, 3.5);
    let bare = (1.0 - ramp32(c.warmth(), 0.15, 0.3)).max(1.0 - ramp32(c.moisture, 0.15, 0.35));
    // They lie together here and there.
    let heap = ramp32(c.groves, -0.1, 0.4);
    let share = 0.02
        + 0.05 * heap
        + 0.3 * shore * (0.2 + heap)
        + 0.2 * ramp32(slope, 0.4, 1.0)
        + 0.08 * bare
        + 0.2 * c.volcano.max(c.mesa);
    if !random.chance(share * (1.0 - 0.9 * c.dunes)) {
        return None;
    }
    let color = match () {
        _ if c.mesa > 0.5 => [178.0, 100.0, 62.0],
        _ if c.volcano > 0.5 => [70.0, 64.0, 66.0],
        _ if random.chance(0.3) => [150.0, 142.0, 130.0],
        _ => [128.0, 128.0, 128.0],
    };
    choice(Pebble, 1.0, color)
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

/// How far from the usual two of three plants are in their size, light and height.
const SIZES: f32 = 0.22;
const LIGHTS: f32 = 0.09;
const HEIGHTS: f32 = 0.06;

/// Nothing is more deviations from the middle than this.
const FARTHEST: f32 = 2.5;

/// Times the usual, for one that is so many deviations from it. Squared, so that some are much
/// larger and none is less than nothing.
fn times(spread: f32, deviations: f32) -> f32 {
    let root = (1.0 + 0.5 * spread * deviations).max(0.2);
    root * root
}

/// Times the usual height, at the most.
pub(crate) fn highest(params: &Params) -> f32 {
    let variety = params[Param::Variety] as f32;
    times(SIZES * variety, FARTHEST) * times(HEIGHTS * variety, FARTHEST)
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

    /// About 1, as things in nature are: normally distributed. `spread` is how far from 1 two of
    /// three stay.
    fn about(&mut self, spread: f32) -> f32 {
        // The sum of a few even ones is nearly normal, and the same in every runtime.
        let sum = (0..4).fold(0.0, |s, _| s + self.within(-1.0, 1.0));
        // Four have a deviation of 2 / sqrt(3).
        let deviations = (sum * 0.866_025_4).clamp(-FARTHEST, FARTHEST);
        times(spread, deviations)
    }

    fn chance(&mut self, p: f32) -> bool {
        self.within(0.0, 1.0) < p
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 16) as usize * n) >> 16
    }
}
