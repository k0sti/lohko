//! Generator for a huge terrain: 2^20 voxels per side, y up. Any cell at any
//! LOD can be made on its own, from the seed. Heights use only operations that
//! are exact in every runtime (no trigonometry or powers).

use std::sync::Arc;

use atom::{Cell, Payload, PolygonModel};

use crate::scene::{self, DIRT, GRASS, SAND, SNOW, STONE, TETRA, WATER};

/// LOD of the finest voxels, which have size 1.
pub const DEPTH: u8 = 20;
/// Water surface: the middle of the world, so on a cell boundary at every LOD.
pub const SEA: i32 = 1 << (DEPTH - 1);
/// A chunk spans this many levels, so 32 cells per side.
pub const CHUNK_LEVELS: u8 = 5;
pub const CHUNK_CELLS: u32 = 1 << CHUNK_LEVELS;
/// LOD of cells that hold a whole tree: 16 voxels per side.
const TREE_LOD: u8 = DEPTH - 4;
const TREE_SIZE: i32 = 1 << (DEPTH - TREE_LOD);

/// Voxels per side of a cell at `lod`.
pub fn cell_size(lod: u8) -> i32 {
    1 << (DEPTH - lod)
}

pub struct Terrain {
    seed: u32,
    tree: Arc<PolygonModel>,
}

impl Terrain {
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            tree: Arc::new(scene::tetrahedron()),
        }
    }

    /// Ground height without trees' levelling. Waves too short for samples
    /// `step` apart are left out.
    pub fn height(&self, x: f64, z: f64, step: f64) -> f64 {
        let fbm = |seed: u32, mut wave: f64, mut amp: f64, gain: f64, last: f64| {
            let (mut sum, mut seed) = (0.0, self.seed.wrapping_add(seed));
            while wave >= last && wave >= 2.0 * step {
                sum += amp * noise(x / wave, z / wave, seed);
                (wave, amp, seed) = (wave / 2.0, amp * gain, seed.wrapping_add(1));
            }
            sum
        };
        let land = fbm(0, 131072.0, 2600.0, 0.5, 2048.0) + 350.0;
        let hills = fbm(20, 2048.0, 130.0, 0.47, 4.0);
        let range = (0.5 + 1.3 * fbm(40, 65536.0, 1.0, 0.4, 16384.0)).clamp(0.0, 1.0);
        let range = range * range * (3.0 - 2.0 * range) * ((land + 400.0) / 1200.0).clamp(0.0, 1.0);

        // Sharp crests where the noise crosses zero; valleys stay smoother.
        let mut ridges = 0.0;
        if range > 0.0 {
            let (mut wave, mut amp, mut weight) = (16384.0, 3600.0, 1.0);
            for octave in 60..72 {
                let ridge = if wave >= 2.0 * step {
                    let r = 1.0 - noise(x / wave, z / wave, self.seed.wrapping_add(octave)).abs();
                    r * r
                } else {
                    0.5
                };
                ridges += amp * weight * ridge;
                weight *= ridge;
                (wave, amp) = (wave / 2.0, amp * 0.5);
            }
        }
        SEA as f64 + land + hills + range * ridges
    }

    /// Ground height, in voxels, of the tree in a tile of `TREE_SIZE` columns.
    fn tree(&self, tx: i32, tz: i32) -> Option<i32> {
        if hash(tx, tz, self.seed.wrapping_add(99)) % 1000 >= 25 {
            return None;
        }
        let at = |dx: i32, dz: i32| {
            self.height(
                (tx * TREE_SIZE + dx) as f64,
                (tz * TREE_SIZE + dz) as f64,
                1.0,
            )
        };
        let (a, b, c) = (at(0, 0), at(TREE_SIZE, TREE_SIZE), at(TREE_SIZE, 0));
        let above = (a + b) / 2.0 - SEA as f64;
        if !(24.0..1800.0).contains(&above) || (a - b).abs() > 10.0 || (a - c).abs() > 10.0 {
            return None;
        }
        Some(((a + b) / 2.0 / TREE_SIZE as f64 + 0.5) as i32 * TREE_SIZE)
    }
}

/// Everything about the ground under one chunk column, sampled at the chunk's
/// finest cells and one cell around them.
pub struct Column {
    /// Voxels per sample.
    pub step: i32,
    origin: [i32; 2],
    heights: Vec<i32>,
    /// `ranges[k]`: (min, max) surface per square of 2^k samples and its rim.
    ranges: Vec<Vec<(i32, i32)>>,
    /// Coordinates of tree cells at `TREE_LOD`.
    trees: Vec<[u32; 3]>,
}

const ROW: i32 = CHUNK_CELLS as i32 + 2;

impl Column {
    pub fn new(terrain: &Terrain, lod: u8, x: u32, z: u32) -> Self {
        let step = cell_size(lod + CHUNK_LEVELS);
        let origin = [x, z].map(|c| c as i32 * cell_size(lod));
        let position = |i: i32, axis: usize| origin[axis] + (i - 1) * step;
        let mut heights: Vec<i32> = (0..ROW * ROW)
            .map(|i| {
                let middle = |i, axis| position(i, axis) as f64 + step as f64 / 2.0;
                terrain.height(middle(i % ROW, 0), middle(i / ROW, 1), step as f64) as i32
            })
            .collect();

        let mut trees = Vec::new();
        if step <= TREE_SIZE {
            let tiles = |axis| {
                position(0, axis).div_euclid(TREE_SIZE)
                    ..=(position(ROW, axis) - 1).div_euclid(TREE_SIZE)
            };
            for tz in tiles(1) {
                for tx in tiles(0) {
                    let Some(ground) = terrain.tree(tx, tz) else {
                        continue;
                    };
                    let samples = |t: i32, axis: usize| {
                        (0..ROW).filter(move |&i| position(i, axis).div_euclid(TREE_SIZE) == t)
                    };
                    for j in samples(tz, 1) {
                        samples(tx, 0).for_each(|i| heights[(j * ROW + i) as usize] = ground);
                    }
                    if tx >= 0 && tz >= 0 {
                        trees.push([tx, ground / TREE_SIZE, tz].map(|c| c as u32));
                    }
                }
            }
        }

        let surface = |i: i32, j: i32| heights[(j * ROW + i) as usize].max(SEA);
        let mut width = CHUNK_CELLS as usize;
        let mut ranges = vec![
            (0..(width * width) as i32)
                .map(|n| {
                    let (i, j) = (n % width as i32 + 1, n / width as i32 + 1);
                    [(i, j), (i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]
                        .map(|(i, j)| surface(i, j))
                        .into_iter()
                        .fold((i32::MAX, i32::MIN), |(lo, hi), h| (lo.min(h), hi.max(h)))
                })
                .collect::<Vec<_>>(),
        ];
        while width > 1 {
            let fine = ranges.last().unwrap();
            let half = width / 2;
            let coarse = (0..half * half)
                .map(|n| {
                    let at = n / half * 2 * width + n % half * 2;
                    [at, at + 1, at + width, at + width + 1]
                        .map(|i| fine[i])
                        .into_iter()
                        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                        .unwrap()
                })
                .collect();
            ranges.push(coarse);
            width = half;
        }
        Self {
            step,
            origin,
            heights,
            ranges,
            trees,
        }
    }

    /// Lowest and highest surface, water included.
    pub fn range(&self) -> (i32, i32) {
        self.ranges[CHUNK_LEVELS as usize][0]
    }

    /// Could finer LODs have surface or trees in the cell from `bottom` up?
    pub fn may_split(&self, bottom: i32, size: i32) -> bool {
        // Left-out waves and slopes within a sample, then trees.
        let slack = 4 * self.step + 3 * TREE_SIZE;
        let (lo, hi) = self.range();
        bottom < hi + slack && bottom + size > lo - slack
    }

    /// Surface of sample `i`, `j`, from -1 to `CHUNK_CELLS` inclusive.
    pub fn surface(&self, i: i32, j: i32) -> i32 {
        self.heights[((j + 1) * ROW + i + 1) as usize].max(SEA)
    }

    /// Light on the slope at sample `i`, `j` relative to flat ground: cell faces
    /// point only along the axes, so they do not show it. A little grain helps
    /// to tell cells apart.
    pub fn shade(&self, i: i32, j: i32) -> f32 {
        let run = (2 * self.step) as f32;
        let dx = (self.surface(i + 1, j) - self.surface(i - 1, j)) as f32 / run;
        let dz = (self.surface(i, j + 1) - self.surface(i, j - 1)) as f32 / run;
        // The renderer's sun direction, (0.5, 0.8, 0.3), over its height.
        let sun = (1.0 - 0.625 * dx - 0.375 * dz).max(0.0) / (1.0 + dx * dx + dz * dz).sqrt();
        let [x, z] = [(i, 0), (j, 1)].map(|(c, axis)| self.origin[axis] / self.step + c);
        let grain = (hash(x, z, 7) >> 24) as f32 / 255.0;
        (0.45 + 0.55 * sun) * (0.96 + 0.08 * grain)
    }

    /// Refine the cell at `coord` and `lod` to the chunk's finest level, where
    /// the surface or a tree passes through it. Existing cells are kept.
    pub fn refine(&self, terrain: &Terrain, cell: &mut Cell, coord: [u32; 3], lod: u8) {
        let size = cell_size(lod);
        if size == self.step {
            return;
        }
        let tree = matches!(cell.payload, Payload::Model(_));
        if !tree && !self.splits(coord, size) {
            return;
        }
        let children = cell.subdivide(|i| {
            if !tree {
                self.payload(terrain, child(coord, i), lod + 1)
            } else if TETRA.contains(&i) {
                Payload::Model(terrain.tree.clone())
            } else {
                Payload::Empty
            }
        });
        for (i, cell) in children.iter_mut().enumerate() {
            self.refine(terrain, cell, child(coord, i as u8), lod + 1);
        }
    }

    fn splits(&self, coord: [u32; 3], size: i32) -> bool {
        let [x, y, z] = coord.map(|c| c as i32 * size);
        let k = (size / self.step).trailing_zeros();
        let width = CHUNK_CELLS as i32 >> k;
        let (i, j) = ((x - self.origin[0]) / size, (z - self.origin[1]) / size);
        let (lo, hi) = self.ranges[k as usize][(j * width + i) as usize];
        if y < hi + self.step && y + size > lo - self.step {
            return true;
        }
        size > TREE_SIZE
            && self.trees.iter().any(|tree| {
                let inside = |axis: usize, min: i32| {
                    (min..min + size).contains(&(tree[axis] as i32 * TREE_SIZE))
                };
                inside(0, x) && inside(1, y) && inside(2, z)
            })
    }

    fn payload(&self, terrain: &Terrain, coord: [u32; 3], lod: u8) -> Payload {
        if lod == TREE_LOD && self.trees.contains(&coord) {
            return Payload::Model(terrain.tree.clone());
        }
        let size = cell_size(lod);
        let [x, y, z] = coord.map(|c| c as i32 * size + size / 2);
        let (i, j) = (
            (x - self.origin[0]) / self.step,
            (z - self.origin[1]) / self.step,
        );
        let depth = self.surface(i, j) - y;
        if depth <= 0 {
            return Payload::Empty;
        }
        let top = self.top(i, j);
        Payload::Voxel(match top {
            _ if depth <= size => top,
            GRASS if depth <= 3 * size => DIRT,
            SAND | WATER if depth <= 3 * size => top,
            _ => STONE,
        })
    }

    /// Surface material of a sample inside the chunk.
    fn top(&self, i: i32, j: i32) -> u16 {
        let height = |i: i32, j: i32| self.heights[((j + 1) * ROW + i + 1) as usize];
        let above = height(i, j) - SEA;
        let rise = |a: i32, b: i32| (a - b).abs() as f32 / (2 * self.step) as f32;
        let slope =
            rise(height(i + 1, j), height(i - 1, j)).max(rise(height(i, j + 1), height(i, j - 1)));
        match above {
            ..=0 => WATER,
            1..=12 => SAND,
            _ if slope > 1.3 => STONE,
            2600.. => SNOW,
            _ if slope > 0.95 => STONE,
            _ => GRASS,
        }
    }
}

pub fn child(coord: [u32; 3], i: u8) -> [u32; 3] {
    [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1))
}

fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (z as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Gradient noise, about -1 to 1.
fn noise(x: f64, z: f64, seed: u32) -> f64 {
    const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
    const GRADIENTS: [(f64, f64); 8] = [
        (1., 0.),
        (D, D),
        (0., 1.),
        (-D, D),
        (-1., 0.),
        (-D, -D),
        (0., -1.),
        (D, -D),
    ];
    let (fx, fz) = (x.floor(), z.floor());
    let (xi, zi) = (fx as i32, fz as i32);
    let (u, v) = (x - fx, z - fz);
    let corner = |dx: i32, dz: i32| {
        let (gx, gz) = GRADIENTS[(hash(xi + dx, zi + dz, seed) >> 29) as usize];
        gx * (u - dx as f64) + gz * (v - dz as f64)
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let (s, t) = (fade(u), fade(v));
    1.4 * lerp(
        lerp(corner(0, 0), corner(1, 0), s),
        lerp(corner(0, 1), corner(1, 1), s),
        t,
    )
}
