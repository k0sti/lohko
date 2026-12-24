//! A course in the huge world of the demo: where it lies, and how the ground makes room for
//! it. Where the track has rims, the ground comes up to it, by cuttings and embankments.
//! Under bridges and beside holes there is a ravine, and where the land falls away the
//! track stands on pillars.

use std::sync::Arc;

use atom::{Link, Octree};
use atom_demo::{
    inlay::{self, Inlay},
    landscape::{Climate, START as HOME, Terrain, ramp},
    params::{Biome, Param, Params},
    terrain::{METRE, SEA_METRES},
};
use glam::{DVec3, Vec3};

use crate::{
    course::{Course, PALETTE, Part, Plan, SIDE, START, progress},
    levels::{self, Luck},
};

/// Places of courses are multiples of this many metres, which is also the side of the
/// largest cells that still show them.
const GRID: i32 = 32;
/// Height of the start in the cube of the course. Up to `GRID` more, to suit the land.
const TOP: f32 = 200.0;
/// How far under the track the ground is, where it has rims and where it has not.
const BENCH: f32 = 3.0;
const RAVINE: f32 = 16.0;
/// Metres that the ground at most rises for each to the side.
const CUTTING: f64 = 0.75;
/// The same behind the start, from where one looks over the land.
const BEHIND: f64 = 0.12;
const BANK: f64 = 0.7;
/// Metres from the track without trees, as they would hide marbles.
const OPEN: [f64; 2] = [24.0, 40.0];
/// Metres around the middle of the world in which courses are.
const AROUND: f32 = 500_000.0;
/// Metres that all of a course is over the sea, at least.
const DRY: f32 = 6.0;
/// Places that are compared for a course.
const TRIES: usize = 400;

/// What the ground does beside a metre of the course.
#[derive(Clone, Copy)]
struct Bed {
    /// Of the track, in metres from the cube's side.
    sides: [f32; 2],
    /// The ground under the track is no higher than the first, and no lower than the
    /// second unless that takes too much earth.
    high: f32,
    low: f32,
}

pub struct Site {
    pub course: Arc<Course>,
    /// Corner of the course's cube, in metres.
    origin: [i32; 3],
    beds: Vec<Bed>,
    land: Terrain,
    pub biome: Biome,
    /// Where the ship begins, on the water, and the way it faces, as an angle to the right.
    pub berth: Option<(Vec3, f32)>,
}

/// The world of all courses. Cells are a metre wide, as those of courses.
pub fn params() -> Params {
    let mut params = Params::default();
    params.set(Param::Subdivisions, 0.0);
    params
}

impl Site {
    /// The course of a number, and its place.
    pub fn find(seed: u32) -> Self {
        let land = Terrain::new(&params());
        let mut luck = Luck::new(seed ^ 0x00a7_0301);
        let biome = Biome::ALL[luck.below(Biome::ALL.len())];
        let rough = Course::built(levels::plan(seed, 0.0));
        let near = [0, 1].map(|a| HOME[a] + luck.within([-AROUND, AROUND]) as f64);
        let near = land.find(biome, near).unwrap_or(HOME);

        // As its start is at 0.
        let lowest = DRY - rough.level(rough.length());

        // Where the land goes down much as the course does.
        let mut best: Option<(f32, [i32; 2], f32)> = None;
        for i in 0..TRIES {
            // Farther and farther away.
            let far = 200.0 + 12.0 * i as f32;
            let corner = [0, 1].map(|a| {
                let at = near[a] + luck.within([-far, far]) as f64 - SIDE as f64 / 2.0;
                (at / GRID as f64).round() as i32 * GRID
            });
            let mut gaps = Vec::new();
            let mut bad = 0.0;
            for p in (0..rough.length() as usize).step_by(16) {
                let (way, _) = rough.way(p as f32);
                for aside in [-30.0, 0.0, 30.0] {
                    let x = corner[0] as f64 + (way.x + aside) as f64;
                    let z = corner[1] as f64 + way.z as f64;
                    let (height, climate) = land.ground(x, z, 8.0);
                    gaps.push((height - SEA_METRES) as f32 - way.y);
                    let wrong = climate.above < 2.0 || climate.lava || climate.biome != biome;
                    bad += if wrong { 1.0 } else { 0.0 };
                }
            }
            gaps.sort_by(f32::total_cmp);
            // A little more of it in cuttings than in the air.
            let start = gaps[gaps.len() * 2 / 5].max(lowest);
            let off = |g: &f32| (g - start).abs().min(60.0);
            let count = gaps.len() as f32;
            let score = gaps.iter().map(off).sum::<f32>() / count + 40.0 * bad / count;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, corner, start));
            }
        }
        let (_, corner, start) = best.expect("there were tries");
        let bottom = ((start - TOP) / GRID as f32).floor() as i32 * GRID;
        let top = start - bottom as f32;
        let mut plan = levels::plan(seed, top);
        plan.pillars = true;
        plan.first = inlay::FIRST;
        let course = Course::built(plan);
        Self {
            beds: beds(&course),
            course: Arc::new(course),
            origin: [corner[0], SEA_METRES as i32 + bottom, corner[1]],
            land,
            biome,
            berth: None,
        }
    }

    /// A shore for the ship to begin at, without a course: of one of these biomes, or of any
    /// if there are none.
    pub fn shore(seed: u32, biomes: &[Biome]) -> Self {
        let land = Terrain::new(&params());
        let mut luck = Luck::new(seed ^ 0x5ea0_0301);
        let over = |[x, z]: [f64; 2]| land.ground(x, z, 8.0).0 - SEA_METRES;
        let between = |a: [f64; 2], b: [f64; 2], part: f64| {
            let at = |i: usize| a[i] + (b[i] - a[i]) * part;
            [at(0), at(1)]
        };
        let around = |at: [f64; 2], far: f64, i: usize| {
            let (s, c) = (i as f64 / 8.0 * std::f64::consts::TAU).sin_cos();
            [at[0] + c * far, at[1] + s * far]
        };
        let found = (0..40_000).find_map(|i| {
            // Somewhere on land, and somewhere in the sea not too far from there.
            let dry = [0, 1].map(|a| HOME[a] + luck.within([-AROUND, AROUND]) as f64);
            let wet = dry.map(|v| v + luck.within([-20_000.0, 20_000.0]) as f64);
            if over(dry) < 1.0 || over(wet) > -1.0 {
                return None;
            }
            // The coast is between them.
            let (mut dry, mut wet) = (dry, wet);
            while (wet[0] - dry[0]).hypot(wet[1] - dry[1]) > 2.0 {
                let middle = between(dry, wet, 0.5);
                match over(middle) > 0.0 {
                    true => dry = middle,
                    false => wet = middle,
                }
            }
            // From there out, until it is deep enough all around.
            let out = [wet[0] - dry[0], wet[1] - dry[1]];
            let long = out[0].hypot(out[1]).max(1e-6);
            let far = |by: f64| [0, 1].map(|a| wet[a] + out[a] / long * by);
            let berth = (2..12).map(|i| far(10.0 * i as f64)).find(|at| {
                let deep = |far| (0..8).all(|i| over(around(*at, far, i)) < -3.0);
                deep(12.0) && deep(6.0)
            })?;
            // Open water ahead, and a beach rather than a cliff.
            let open = |i: i32| [0, 1].map(|a| berth[a] + out[a] / long * 40.0 * i as f64);
            let beach = far(-12.0);
            let (_, climate) = land.ground(beach[0], beach[1], 8.0);
            let good = (1..12).all(|i| over(open(i)) < -3.0)
                && (0.3..6.0).contains(&over(beach))
                && !climate.lava
                // Rather another land than none.
                && (biomes.is_empty() || i > 30_000 || biomes.contains(&climate.biome));
            good.then_some((berth, out, climate.biome))
        });
        let (berth, out, biome) = found.expect("the world has shores");
        // The sea is at this height in the cube.
        let level = 5 * GRID;
        let corner = berth.map(|v| ((v - SIDE as f64 / 2.0) / GRID as f64).round() as i32 * GRID);
        let mut course = Course::built(Plan {
            parts: vec![Part::new(1, 0.0, 1.0, |_, _| None)],
            sway: Box::new(|_| 0.0),
            steel: Vec::new(),
            top: level as f32,
            pillars: false,
            first: inlay::FIRST,
        });
        // There is nothing of it in the land.
        course.rows.clear();
        let place = Vec3::new(
            (berth[0] - corner[0] as f64) as f32,
            level as f32,
            (berth[1] - corner[1] as f64) as f32,
        );
        Self {
            course: Arc::new(course),
            origin: [corner[0], SEA_METRES as i32 - level, corner[1]],
            beds: Vec::new(),
            land,
            biome,
            berth: Some((place, out[0].atan2(-out[1]) as f32)),
        }
    }

    /// Height of the sea in the cube.
    pub fn sea(&self) -> f32 {
        (SEA_METRES - self.origin[1] as f64) as f32
    }

    /// Corner of the course's cube in the world, in metres.
    pub fn origin(&self) -> DVec3 {
        DVec3::from_array(self.origin.map(f64::from))
    }

    /// Height of the ground at a place in the cube, water included.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        let [px, pz] = [(0, x), (2, z)].map(|(a, v)| self.origin[a] as f64 + v as f64);
        let (height, _) = self.land.ground(px, pz, 1.0);
        let height = self.shape([px, pz], height - SEA_METRES, &mut Climate::default());
        (height.max(0.0) + SEA_METRES - self.origin[1] as f64) as f32
    }

    fn shape(&self, [x, z]: [f64; 2], height: f64, climate: &mut Climate) -> f64 {
        if self.beds.is_empty() {
            return height;
        }
        let along = progress(glam::Vec3::Z * (z - self.origin[2] as f64) as f32);
        let across = (x - self.origin[0] as f64) as f32;
        let end = self.beds.len() as f32 - 0.5;
        let row = along.clamp(0.0, end);
        let bed = self.beds[row as usize];
        let aside = (bed.sides[0] - across).max(across - bed.sides[1]).max(0.0) as f64;
        let beyond = (along - row).abs() as f64;
        let far = (aside * aside + beyond * beyond).sqrt();
        if far > 1500.0 {
            return height;
        }
        climate.plants[0] *= ramp(far, OPEN[0], OPEN[1]) as f32;
        climate.plants[1] *= ramp(far, 4.0, 12.0) as f32;
        climate.plants[2] *= ramp(far, 0.5, 1.5) as f32;

        // Heights over the sea from here on.
        let over = self.origin[1] as f64 - SEA_METRES;
        let [high, low] = [bed.high, bed.low].map(|v| v as f64 + over);
        // Little by little, or there would be a wall along the first row.
        let steep = CUTTING + (BEHIND - CUTTING) * ramp(-along as f64, 0.0, 25.0);
        let high = high + steep * (far - 1.0).max(0.0);
        let low = low - BANK * (far - 5.0).max(0.0);
        // An embankment, but not as high as a hill.
        let short = low - height;
        let filled = height + short.max(0.0) * (1.0 - ramp(short, 10.0, 26.0));
        filled.min(high)
    }

    /// From a place in the finest cells of the world to metres in the cube.
    fn inside(&self, at: [i32; 3]) -> [i32; 3] {
        [0, 1, 2].map(|a| at[a].div_euclid(METRE) - self.origin[a])
    }

    /// Rows of the course from `z` on, if there are any.
    fn rows(&self, z: i32, size: i32) -> &[crate::course::Row] {
        let count = self.course.rows.len() as i32;
        let start = START as i32;
        let [from, to] = [start - z - size, start - z].map(|r| r.clamp(0, count) as usize);
        &self.course.rows[from..to]
    }
}

fn beds(course: &Course) -> Vec<Bed> {
    let rows = &course.rows;
    let count = rows.len() as i32;
    // The most or least of what the rows around give, by how far they are.
    let around = |row: i32, reach: i32, of: &dyn Fn(usize, f32) -> f32| {
        let near = (row - reach).max(0)..(row + reach + 1).min(count);
        near.map(|r| of(r as usize, (r - row).abs() as f32))
            .fold(f32::MAX, f32::min)
    };
    let level = |r: usize| course.level(r as f32 + 0.5);
    let empty = |r: usize| rows[r].tiles[0] > rows[r].tiles[1];
    (0..count)
        .map(|row| {
            let side = |r: usize, far: f32, which: usize, sign: f32| match empty(r) {
                true => f32::MAX,
                false => sign * (rows[r].tiles[which] + which) as f32 + far,
            };
            let under = |r: usize| if rows[r].closed { BENCH } else { RAVINE };
            let high = around(row, 40, &|r, far| {
                level(r) - under(r) + (far - 1.0).max(0.0)
            });
            let low = around(row, 14, &|r, far| match rows[r].closed {
                true => f32::MAX,
                false => level(r) - RAVINE + far,
            });
            Bed {
                sides: [
                    around(row, 30, &|r, far| side(r, far, 0, 1.0)),
                    -around(row, 30, &|r, far| side(r, far, 1, -1.0)),
                ],
                high,
                low: low.min(level(row as usize) - BENCH).min(high),
            }
        })
        .collect()
}

impl Inlay for Site {
    fn ground(&self, place: [f64; 2], height: f64, climate: &mut Climate) -> f64 {
        self.shape(place, height, climate)
    }

    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        let [x, y, z] = self.inside(low);
        let size = (size / METRE).max(1);
        let ([left, right], [bottom, top]) = ([x, x + size], [y as f32, (y + size) as f32]);
        self.rows(z, size).iter().any(|row| {
            let [first, last] = row.tiles.map(|t| t as i32);
            first < right && last >= left && row.heights[1] > bottom && {
                let deep = row.heights[0] - self.course.depth();
                deep < top
            }
        })
    }

    fn cell(&self, tree: &mut Octree, low: [i32; 3], size: i32) -> Link {
        if !(METRE..=GRID * METRE).contains(&size) || !self.meets(low, size) {
            return Link::EMPTY;
        }
        let (at, size) = (self.inside(low), size / METRE);
        if at.iter().any(|v| *v < 0 || v + size > SIDE as i32) {
            return Link::EMPTY;
        }
        self.course
            .cell(tree, at.map(|v| v as usize), size as usize)
    }

    fn top(&self, [x, z]: [i32; 2], size: i32) -> Option<i32> {
        let [x, _, z] = self.inside([x, 0, z]);
        let size = (size / METRE).max(1);
        // With the margin around a chunk.
        let more = size / 8 + 2;
        let (left, right) = (x - more, x + size + more);
        (self.rows(z - more, size + 2 * more).iter())
            .filter(|row| (row.tiles[0] as i32) < right && row.tiles[1] as i32 >= left)
            .map(|row| (self.origin[1] + row.heights[1].ceil() as i32) * METRE)
            .max()
    }

    fn color(&self, material: u16) -> [u8; 3] {
        PALETTE[(material - inlay::FIRST) as usize % PALETTE.len()]
    }
}

/// What the land is like at a place of the game's world.
pub fn biomes(place: &str) -> &'static [Biome] {
    match place {
        "shore" => &[Biome::Forest],
        "mountains" => &[Biome::Taiga],
        "jungle" => &[Biome::Jungle, Biome::Swamp],
        "desert" => &[Biome::Desert],
        "saltflat" => &[Biome::Steppe, Biome::Savanna],
        "volcano" => &[Biome::RedRock],
        "sky" => &[Biome::Tundra],
        _ => &[],
    }
}

/// Of the music.
pub fn mood(biome: Biome) -> usize {
    match biome {
        Biome::Forest | Biome::Steppe => 0,
        Biome::Swamp => 1,
        Biome::Desert | Biome::Savanna => 2,
        Biome::RedRock => 3,
        Biome::Tundra | Biome::Taiga => 4,
        Biome::Jungle => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::Kind;

    #[test]
    fn ships_begin_in_deep_water_near_land() {
        for seed in 0..6 {
            let start = std::time::Instant::now();
            let all = [Biome::Desert, Biome::Jungle, Biome::Taiga, Biome::Steppe];
            let one = [all[seed as usize % 4]];
            let site = Site::shore(seed, &one);
            assert_eq!(site.biome, one[0]);
            let took = start.elapsed().as_millis();
            let (berth, _) = site.berth.unwrap();
            assert_eq!(berth.y, site.sea());
            let over = |x: f32, z: f32| {
                let (px, pz) = (
                    site.origin[0] as f64 + x as f64,
                    site.origin[2] as f64 + z as f64,
                );
                site.land.ground(px, pz, 1.0).0 - SEA_METRES
            };
            assert!(over(berth.x, berth.z) < -2.0);
            let near = (0..64).any(|i| {
                let (s, c) = (i as f32 * 0.1).sin_cos();
                (2..16).any(|r| {
                    over(berth.x + c * 10.0 * r as f32, berth.z + s * 10.0 * r as f32) > 0.2
                })
            });
            assert!(near, "{seed}: no land");
            println!("{seed}: {:?} at {:?}, {took} ms", site.biome, site.origin);
        }
    }

    #[test]
    fn the_ground_makes_room() {
        for seed in 0..6 {
            let start = std::time::Instant::now();
            let site = Site::find(seed);
            let took = start.elapsed().as_millis();
            let course = &site.course;
            let (mut cut, mut air) = (0, 0);
            for p in 0..course.length() as usize {
                let (way, _) = course.way(p as f32 + 0.5);
                for x in -60..=60 {
                    let (x, z) = (way.x + x as f32, way.z);
                    let ground = site.ground(x, z);
                    match (course.tile(x, z), course.height(x, z)) {
                        (Some(tile), Some(height)) => {
                            // Rims are higher than the floor, but not under it.
                            let under = if tile.kind == Kind::Rim { 4.0 } else { 2.0 };
                            let level = course.level(p as f32 + 0.5);
                            assert!(
                                ground < height - under,
                                "{seed}: ground {ground}, track {height}, level {level} at {p}, {x}, {:?}",
                                tile
                            );
                        }
                        // Beside and ahead of the camera it may rise, but not at once.
                        _ => {
                            let over = ground - course.level(p as f32);
                            let far = (x - way.x).abs();
                            assert!(over < 0.8 * far, "{seed}: {over} over at {p}, {x}");
                        }
                    }
                }
                let deep = course.level(p as f32) - site.ground(way.x, way.z);
                cut += (deep < 6.0) as u32;
                air += (deep > 20.0) as u32;
            }
            println!(
                "{seed}: {:?} {:?}, {took} ms, {cut} m on the ground, {air} m in the air",
                site.biome, site.origin,
            );
        }
    }
}
