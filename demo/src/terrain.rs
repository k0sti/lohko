//! Cells of the huge terrain, y up. Any cell at any LOD can be made on its own,
//! from the seed. [`crate::landscape`] gives the heights and climate.
//!
//! The surface keeps splitting cells at every level. Where a chunk stops, such
//! a cell gets the plane of the surface through it. How it is drawn is up to the
//! renderer.

use std::collections::HashMap;

use atom::{Link, Octree, Symmetry};

use crate::{
    chunk::Mesher,
    contour::Quick,
    landscape::{Climate, Terrain, hash, ramp32},
    plants::{self, Plant, Spot},
    scene::{BASALT, GRASS, ICE, LAVA, PALETTE, REDROCK, SAND, SNOW, STONE, WATER},
};

/// LOD of the finest cells possible, three levels below one metre.
/// [`Param::Subdivisions`](crate::params::Param) may end the world above them.
pub const DEPTH: u8 = METRE_LOD + 3;
/// LOD of cells of one metre.
pub const METRE_LOD: u8 = 22;
pub const METRE: i32 = 1 << (DEPTH - METRE_LOD);
/// Water surface: the middle of the world, so on a cell boundary at every LOD.
pub const SEA: i32 = 1 << (DEPTH - 1);
pub const SEA_METRES: f64 = (SEA / METRE) as f64;
pub const WORLD_METRES: f64 = 2.0 * SEA_METRES;
/// A chunk spans this many levels, so 32 cells per side.
pub const CHUNK_LEVELS: u8 = 5;
pub const CHUNK_CELLS: u32 = 1 << CHUNK_LEVELS;
/// Heights within a cell are multiples of its size over this, so that slopes
/// repeat and their nodes can be shared.
pub const FINE: i32 = 8;

/// Finest cells per side of a cell at `lod`.
pub fn cell_size(lod: u8) -> i32 {
    1 << (DEPTH - lod)
}

pub fn metres(lod: u8) -> f64 {
    cell_size(lod) as f64 / METRE as f64
}

/// The octree of the terrain, and what makes building it quick.
pub struct Ground {
    pub tree: Octree,
    /// Cells that the surface passes through, by the surface's height over the
    /// cell's bottom at corners (x, z) = 00, 10, 01, 11, where `FINE` is its top,
    /// and by material.
    cut: HashMap<([i32; 4], u16), Link, Quick>,
    /// Sweep when the tree has this many nodes.
    limit: usize,
}

const MIN_NODES: usize = 200_000;

impl Default for Ground {
    fn default() -> Self {
        Self {
            // Looking for turned nodes would slow loading more than it saves.
            tree: Octree::new(Symmetry::None),
            cut: HashMap::default(),
            limit: MIN_NODES,
        }
    }
}

impl Ground {
    fn cut(&mut self, heights: [i32; 4], material: u16) -> Link {
        *self.cut.entry((heights, material)).or_insert_with(|| {
            // The plane nearest to the corners.
            let [a, b, c, d] = heights.map(|h| h as f64 / FINE as f64);
            let normal = [(a + c - b - d) / 2.0, 1.0, (a + b - c - d) / 2.0];
            let middle = [0.5, (a + b + c + d) / 4.0, 0.5];
            self.tree.plane(middle, normal, material)
        })
    }

    /// Drop nodes that `root` no longer uses, once there are many.
    pub fn sweep(&mut self, root: &mut Link) {
        if self.tree.len() >= self.limit {
            self.cut.clear();
            self.tree.sweep(std::slice::from_mut(root));
            self.limit = (2 * self.tree.len()).max(MIN_NODES);
        }
    }
}

/// Everything about the ground under one chunk column, sampled at the corners
/// of the chunk's finest cells and one cell around it.
pub struct Column {
    /// Finest cells per sample.
    pub step: i32,
    origin: [i32; 2],
    /// Surface, water included, in finest cells over `FINE`.
    heights: Vec<i32>,
    /// `ranges[k]`: (min, max) surface per square of 2^k samples, without the
    /// margin.
    ranges: Vec<Vec<(i32, i32)>>,
    /// At the same corners.
    climates: Vec<Climate>,
    /// Of the surface square from each corner.
    materials: Vec<u16>,
    /// Neighbouring LODs differ by at most this many samples in height.
    slack: i32,
    /// Depth of walls along the chunk's sides, in cells.
    pub walls: i32,
    /// Positions are in metres, from the column's corner and the sea.
    pub plants: Vec<Plant>,
}

/// Samples from -1 to 33.
const ROW: i32 = CHUNK_CELLS as i32 + 3;

fn sample(i: i32, j: i32) -> usize {
    ((j + 1) * ROW + i + 1) as usize
}

impl Column {
    pub fn new(terrain: &Terrain, lod: u8, x: u32, z: u32) -> Self {
        let step = cell_size(lod + CHUNK_LEVELS);
        let origin = [x, z].map(|c| c as i32 * cell_size(lod));
        let position = |i: i32, axis: usize| origin[axis] + (i - 1) * step;
        let spacing = step as f64 / METRE as f64;
        let (heights, climates): (Vec<i32>, Vec<Climate>) = (0..ROW * ROW)
            .map(|i| {
                let at = |i, axis| position(i, axis) as f64 / METRE as f64;
                let (height, climate) = terrain.ground(at(i % ROW, 0), at(i / ROW, 1), spacing);
                // In steps over FINE, then back to finest cells over FINE.
                let height = (height * (METRE * FINE) as f64 / step as f64 + 0.5) as i32 * step;
                (height.max(SEA * FINE), climate)
            })
            .unzip();

        let mut width = CHUNK_CELLS as usize;
        let of = |parts: [(i32, i32); 4]| {
            parts
                .into_iter()
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                .unwrap()
        };
        let mut ranges = vec![
            (0..width * width)
                .map(|n| {
                    let at = sample((n % width) as i32, (n / width) as i32);
                    let row = ROW as usize;
                    of([at, at + 1, at + row, at + row + 1].map(|i| (heights[i], heights[i])))
                })
                .collect::<Vec<_>>(),
        ];
        while width > 1 {
            let fine = ranges.last().unwrap();
            let half = width / 2;
            let coarse = (0..half * half)
                .map(|n| {
                    let at = n / half * 2 * width + n % half * 2;
                    of([at, at + 1, at + width, at + width + 1].map(|i| fine[i]))
                })
                .collect();
            ranges.push(coarse);
            width = half;
        }
        let steepness = terrain.params().steepness(step as f64 / METRE as f64);
        let mut column = Self {
            step,
            origin,
            heights,
            ranges,
            climates,
            materials: Vec::new(),
            slack: (4.0 * steepness).ceil() as i32,
            walls: (5.0 * steepness).ceil() as i32,
            plants: Vec::new(),
        };
        column.materials = (0..ROW * ROW)
            .map(|n| column.find_material(n % ROW - 1, n / ROW - 1))
            .collect();
        let size = cell_size(lod);
        column.plants = plants::place(terrain.params(), origin, size, step, |x, z| {
            column.spot(x, z)
        });
        column
    }

    /// Lowest and highest surface, in finest cells.
    pub fn range(&self) -> (i32, i32) {
        let (lo, hi) = self.ranges[CHUNK_LEVELS as usize][0];
        (lo.div_euclid(FINE), hi.div_euclid(FINE) + 1)
    }

    /// Could finer LODs have surface in the cell from `bottom` up?
    pub fn may_split(&self, bottom: i32, size: i32) -> bool {
        // Left-out waves and slopes within a sample.
        let slack = self.slack * self.step;
        let (lo, hi) = self.range();
        bottom < hi + slack && bottom + size > lo - slack
    }

    /// Surface at corner `i`, `j`, from 0 to `CHUNK_CELLS` inclusive, rounded
    /// down to finest cells.
    pub fn surface(&self, i: i32, j: i32) -> i32 {
        self.heights[sample(i, j)].div_euclid(FINE)
    }

    /// Colour of the surface square at `i`, `j`. A little grain helps to tell
    /// cells apart.
    pub fn color(&self, i: i32, j: i32, material: u16) -> [u8; 3] {
        let at = sample(i, j);
        let climate = &self.climates[at];
        let color = PALETTE[material as usize].map(f32::from);
        let color = match material {
            GRASS => {
                let slope = self.slope(self.corners(i, j));
                let bare = ramp32(slope, 0.75, 1.3) * 0.8;
                // Trees too small or many to draw still darken the ground.
                let canopy =
                    climate.forest() * ramp32(self.step as f32 / METRE as f32, 1.0, 40.0).max(0.25);
                let leaves = blend(
                    canopy_color(climate),
                    [176.0, 112.0, 46.0],
                    climate.autumn() * 0.5,
                );
                let grass = blend(grass_color(climate), leaves, canopy);
                blend(grass, [122.0, 104.0, 82.0], bare)
            }
            WATER => {
                let shallow = [58.0, 104.0 + 50.0 * climate.temperature, 150.0];
                blend(
                    shallow,
                    [30.0, 70.0, 124.0],
                    ramp32(-climate.above, 0.0, 70.0),
                )
            }
            SAND => blend(color, [214.0, 162.0, 98.0], climate.dunes),
            REDROCK => {
                // Strata.
                let height = self.heights[at] / (METRE * FINE);
                let band = hash(height / 6, 0, 5) >> 24;
                blend(color, [218.0, 168.0, 120.0], band as f32 / 255.0 * 0.7)
            }
            _ => color,
        };
        let [x, z] = [(i, 0), (j, 1)].map(|(c, axis)| self.origin[axis] / self.step + c);
        let grain = 0.95 + 0.1 * (hash(x, z, 7) >> 24) as f32 / 255.0;
        color.map(|c| (c * grain).min(255.0) as u8)
    }

    /// Material and colour of the surface square at `i`, `j`, below
    /// `CHUNK_CELLS`.
    pub fn ground(&self, i: i32, j: i32) -> (u16, [u8; 3]) {
        let material = self.materials[sample(i, j)];
        (material, self.color(i, j, material))
    }

    /// The drawn surface at a point in metres from the column's corner.
    fn spot(&self, x: f32, z: f32) -> Spot {
        let [x, z] = [x, z].map(|v| v * METRE as f32 / self.step as f32);
        let [i, j] = [x, z].map(|v| (v as i32).clamp(0, CHUNK_CELLS as i32 - 1));
        let (u, v) = (x - i as f32, z - j as f32);
        let [a, b, c, d] = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .map(|(di, dj)| self.settled(i + di, j + dj) / (METRE * FINE) as f32);
        let height = (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v;
        Spot {
            height,
            slope: self.slope(self.corners(i, j)),
            climate: self.climates[sample(i, j)],
        }
    }

    /// Height over the sea where a drawn corner ends up: the mean of the planes
    /// through the four squares around it.
    fn settled(&self, i: i32, j: i32) -> f32 {
        let at = |di, dj| (self.heights[sample(i + di, j + dj)] - SEA * FINE) as f32;
        let beside = at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1);
        let across = at(-1, -1) + at(1, -1) + at(-1, 1) + at(1, 1);
        0.75 * at(0, 0) + 0.125 * beside - 0.0625 * across
    }

    /// Surface at the corners of a square, in finest cells over `FINE`.
    fn corners(&self, i: i32, j: i32) -> [i32; 4] {
        // The last row and column have no square of their own.
        let [i, j] = [i, j].map(|v| v.min(CHUNK_CELLS as i32));
        [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].map(|(i, j)| self.heights[sample(i, j)])
    }

    fn slope(&self, corners: [i32; 4]) -> f32 {
        let lo = corners.iter().min().unwrap();
        let hi = corners.iter().max().unwrap();
        (hi - lo) as f32 / (self.step * FINE) as f32
    }

    /// The chunk from `bottom` up as octree nodes, down to its finest cells
    /// where the surface passes.
    pub fn build(&self, ground: &mut Ground, bottom: i32) -> Link {
        self.part(ground, bottom, [0; 3], CHUNK_LEVELS)
    }

    /// A cell of the chunk, `levels` above the finest. `min` is in finest cells.
    fn part(&self, ground: &mut Ground, bottom: i32, min: [i32; 3], levels: u8) -> Link {
        let [x, y, z] = min;
        let (size, width) = (1 << levels, CHUNK_CELLS as i32 >> levels);
        let place = (z >> levels) * width + (x >> levels);
        let (lo, hi) = self.ranges[levels as usize][place as usize];
        let [low, high] = [y, y + size].map(|y| (bottom + y * self.step) * FINE);
        if low >= hi {
            return Link::EMPTY;
        }
        if levels == 0 {
            return self.cell(ground, bottom, min);
        }
        // Not if the surface is the top, which shows the material of each square.
        if high < lo {
            let middle = sample(x + size / 2, z + size / 2);
            return ground.tree.solid(self.materials[middle]);
        }
        let children = std::array::from_fn(|i| {
            let half = size / 2;
            let min = [0, 1, 2].map(|a| min[a] + (i as i32 >> a & 1) * half);
            self.part(ground, bottom, min, levels - 1)
        });
        ground.tree.branch(children)
    }

    /// A finest cell, also of the margin.
    fn cell(&self, ground: &mut Ground, bottom: i32, [x, y, z]: [i32; 3]) -> Link {
        let material = self.materials[sample(x, z)];
        let low = (bottom + y * self.step) * FINE;
        let heights = self.corners(x, z).map(|h| (h - low) / self.step);
        if heights.iter().all(|h| *h <= 0) {
            Link::EMPTY
        } else if heights.iter().all(|h| *h >= FINE) {
            ground.tree.solid(material)
        } else {
            ground.cut(heights, material)
        }
    }

    /// Give the mesher the cells around the chunk.
    pub fn margin(&self, ground: &mut Ground, bottom: i32, mesher: &mut Mesher) {
        let end = CHUNK_CELLS as i32;
        let sides = [-1, end];
        for z in -1..=end {
            for x in -1..=end {
                let inside = !sides.contains(&x) && !sides.contains(&z);
                let step = if inside { end + 1 } else { 1 };
                for y in (-1..=end).step_by(step as usize) {
                    let link = self.cell(ground, bottom, [x, y, z]);
                    if link == Link::EMPTY {
                        break;
                    }
                    mesher.put(&ground.tree, link, [x, y, z], 1);
                }
            }
        }
    }

    /// Material of a surface square.
    fn find_material(&self, i: i32, j: i32) -> u16 {
        let corners = self.corners(i, j);
        let climate = &self.climates[sample(i, j)];
        // Borders between materials fray.
        // Halving keeps the world as it was when cells ended at 1/4 metre.
        let column = (self.origin[0] ^ self.origin[1]) / 2;
        let fray = (hash(j * (CHUNK_CELLS as i32 + 1) + i, column, 11) >> 24) as f32 / 255.0;
        let warmth = climate.warmth() + 0.012 * (fray - 0.5);
        // Not by the rounded heights: far away, low land is at sea level there.
        let [right, below] = [i, j].map(|v| v.min(CHUNK_CELLS as i32) + 1);
        let around = [(i, j), (right, j), (i, below), (right, below)];
        if around
            .iter()
            .all(|&(i, j)| self.climates[sample(i, j)].above <= 0.0)
        {
            return if warmth < 0.14 { ICE } else { WATER };
        }
        let slope = self.slope(corners);
        let share = |weight: f32| weight > 0.35 + 0.3 * fray;
        match climate {
            c if c.lava => LAVA,
            // Snow slides off slopes.
            _ if warmth < 0.17 - 0.12 * slope => SNOW,
            c if share(c.volcano) => BASALT,
            c if share(c.mesa) => REDROCK,
            c if share(c.dunes) => SAND,
            _ if slope > 1.4 || warmth < 0.17 => STONE,
            c if c.above < 3.5 && c.swamp < 0.3 && slope < 0.8 => {
                if warmth < 0.3 {
                    STONE
                } else {
                    SAND
                }
            }
            _ => GRASS,
        }
    }
}

fn blend(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// Between the colours of six climates.
fn between(table: [[[f32; 3]; 2]; 3], climate: &Climate) -> [f32; 3] {
    let wet = ramp32(climate.moisture, 0.25, 0.65);
    let [cold, mild, hot] = table.map(|[dry, moist]| blend(dry, moist, wet));
    let warmth = climate.warmth();
    blend(
        blend(cold, mild, ramp32(warmth, 0.2, 0.45)),
        hot,
        ramp32(warmth, 0.5, 0.75),
    )
}

pub fn grass_color(climate: &Climate) -> [f32; 3] {
    let color = between(
        [
            [[150.0, 142.0, 108.0], [104.0, 122.0, 84.0]],
            [[168.0, 164.0, 92.0], [84.0, 146.0, 62.0]],
            [[198.0, 172.0, 92.0], [66.0, 138.0, 48.0]],
        ],
        climate,
    );
    let color = blend(color, [92.0, 100.0, 58.0], climate.swamp * 0.7);
    // Meadows vary a little.
    let light = 1.0 + 0.1 * climate.groves;
    color.map(|c| c * light)
}

pub fn canopy_color(climate: &Climate) -> [f32; 3] {
    between(
        [
            [[62.0, 84.0, 62.0], [44.0, 76.0, 56.0]],
            [[122.0, 122.0, 56.0], [56.0, 108.0, 44.0]],
            [[122.0, 130.0, 58.0], [34.0, 96.0, 36.0]],
        ],
        climate,
    )
}

pub fn child(coord: [u32; 3], i: u8) -> [u32; 3] {
    [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1))
}
