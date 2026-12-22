//! Generator for a huge terrain, y up. Any cell at any LOD can be made on its
//! own, from the seed. Heights use only operations that are exact in every
//! runtime (no trigonometry or powers).
//!
//! The surface keeps splitting cells at every level. Where a chunk stops, such
//! a cell gets a polygon model of the surface through it instead of a cube.

use std::{collections::HashMap, sync::Arc};

use atom::{Cell, Payload, PolygonModel};

use crate::scene::{DIRT, Forms, GRASS, SAND, SNOW, STONE, TETRA, TREE_GENERATOR, WATER};

/// LOD of the finest cells, two levels below one metre.
pub const DEPTH: u8 = 24;
const SUB_LEVELS: u8 = 2;
const METRE: i32 = 1 << SUB_LEVELS;
/// Water surface: the middle of the world, so on a cell boundary at every LOD.
pub const SEA: i32 = 1 << (DEPTH - 1);
pub const SEA_METRES: f64 = (SEA / METRE) as f64;
pub const WORLD_METRES: f64 = 2.0 * SEA_METRES;
/// A chunk spans this many levels, so 32 cells per side.
pub const CHUNK_LEVELS: u8 = 5;
pub const CHUNK_CELLS: u32 = 1 << CHUNK_LEVELS;
/// Cells that hold a whole tree have 16 metres per side.
const TREE_LOD: u8 = DEPTH - SUB_LEVELS - 4;
const TREE_METRES: i32 = 16;
const TREE_SIZE: i32 = TREE_METRES * METRE;
/// Trees are drawn in cells up to this many levels coarser than their own, with
/// one recursion less for each.
const DISTANT_LEVELS: u8 = 2;
/// Trees recurse this deep.
const TREE_LEVELS: u8 = 5;
/// Heights within a cell are multiples of its size over this, so that slopes
/// repeat and their models can be shared.
const FINE: i32 = 8;

/// Finest cells per side of a cell at `lod`.
pub fn cell_size(lod: u8) -> i32 {
    1 << (DEPTH - lod)
}

pub fn metres(lod: u8) -> f64 {
    cell_size(lod) as f64 / METRE as f64
}

pub struct Terrain {
    seed: u32,
}

impl Terrain {
    pub fn new(seed: u32) -> Self {
        Self { seed }
    }

    /// Ground height in metres, without the levelling under trees. Waves too
    /// short for samples `step` apart are left out.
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
        let hills = fbm(20, 2048.0, 130.0, 0.47, 1.0);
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
        SEA_METRES + land + hills + range * ridges
    }

    /// Ground height in metres of the tree in a tile. Tiles with trees never
    /// touch, as each one levels the ground up to its edges.
    fn tree(&self, tx: i32, tz: i32) -> Option<i32> {
        if (tx | tz) & 1 != 0 || hash(tx, tz, self.seed.wrapping_add(99)) % 1000 >= 100 {
            return None;
        }
        let at = |dx: i32, dz: i32| {
            self.height(
                (tx * TREE_METRES + dx) as f64,
                (tz * TREE_METRES + dz) as f64,
                1.0,
            )
        };
        let (a, b, c) = (at(0, 0), at(TREE_METRES, TREE_METRES), at(TREE_METRES, 0));
        let above = (a + b) / 2.0 - SEA_METRES;
        if !(24.0..1800.0).contains(&above) || (a - b).abs() > 10.0 || (a - c).abs() > 10.0 {
            return None;
        }
        Some(((a + b) / 2.0 / TREE_METRES as f64 + 0.5) as i32 * TREE_METRES)
    }
}

/// Polygon models of surface cells, one per distinct shape.
#[derive(Default)]
pub struct Shapes {
    surfaces: HashMap<Shape, Arc<PolygonModel>>,
    /// Forget unused shapes when there are this many.
    limit: usize,
    trees: Forms,
}

/// Surface heights over the cell's bottom at corners (x, z) = 00, 10, 01, 11,
/// where `FINE` is the cell's top; the sides that need walls; and the material.
type Shape = ([i32; 4], u8, u16);

impl Shapes {
    fn surface(&mut self, shape: Shape) -> Payload {
        if self.surfaces.len() >= self.limit {
            self.surfaces
                .retain(|_, model| Arc::strong_count(model) > 1);
            self.limit = (2 * self.surfaces.len()).max(100_000);
        }
        let model = self
            .surfaces
            .entry(shape)
            .or_insert_with(|| Arc::new(surface_model(shape)));
        Payload::Model(model.clone())
    }

    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }
}

/// The surface as two triangles between the corners, and walls below it, all
/// cut to the cell. Neighbours cut shared edges at the same points.
fn surface_model((heights, walls, material): Shape) -> PolygonModel {
    let corner = |i: usize| [(i & 1) as f64, heights[i] as f64, (i >> 1) as f64];
    let [a, b, c, d] = [0, 1, 2, 3].map(corner);
    // Fold along the flatter diagonal.
    let fold_ad = (heights[0] - heights[3]).abs() <= (heights[1] - heights[2]).abs();
    let tops = if fold_ad {
        [[a, d, b], [a, c, d]]
    } else {
        [[a, c, b], [b, c, d]]
    };
    let mut triangles = Vec::new();
    for top in tops {
        cut(&top, [0, FINE], &mut triangles);
        if walls >> 3 & 1 == 1 {
            // A lid on what continues above the cell.
            let lid = triangles.len();
            cut(&top, [FINE, i32::MAX], &mut triangles);
            triangles[lid..]
                .iter_mut()
                .flatten()
                .for_each(|p| p[1] = u16::MAX);
        }
    }
    for (side, [from, to]) in [(0, [a, c]), (1, [d, b]), (4, [b, a]), (5, [c, d])] {
        if walls >> side & 1 == 1 {
            let low = [from, to].map(|p| [p[0], p[1].min(0.0) - 1.0, p[2]]);
            cut(&[low[0], low[1], to, from], [0, FINE], &mut triangles);
        }
    }
    PolygonModel {
        triangles,
        material,
        filled_sides: 0b11_1111,
        generator: Some("terrain".into()),
    }
}

/// Cut a convex polygon to a range of heights and add it as triangles.
fn cut(polygon: &[[f64; 3]], [low, high]: [i32; 2], triangles: &mut Vec<[[u16; 3]; 3]>) {
    let mut polygon = polygon.to_vec();
    for (limit, keep) in [(low as f64, 1.0), (high as f64, -1.0)] {
        let inside = |p: &[f64; 3]| (p[1] - limit) * keep >= 0.0;
        let mut kept = Vec::with_capacity(polygon.len() + 1);
        for (i, p) in polygon.iter().enumerate() {
            let next = &polygon[(i + 1) % polygon.len()];
            if inside(p) {
                kept.push(*p);
            }
            if inside(p) != inside(next) {
                // The same direction whichever cell asks, for equal rounding.
                let (p, q) = if (p[0], p[2]) <= (next[0], next[2]) {
                    (p, next)
                } else {
                    (next, p)
                };
                let t = (limit - p[1]) / (q[1] - p[1]);
                kept.push([p[0] + t * (q[0] - p[0]), limit, p[2] + t * (q[2] - p[2])]);
            }
        }
        polygon = kept;
    }
    let mut points: Vec<[u16; 3]> = polygon
        .iter()
        .map(|p| [p[0], p[1] / FINE as f64, p[2]].map(|v| (v * u16::MAX as f64 + 0.5) as u16))
        .collect();
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    for i in 2..points.len() {
        triangles.push([points[0], points[i - 1], points[i]]);
    }
}

/// Everything about the ground under one chunk column, sampled at the corners
/// of the chunk's finest cells.
pub struct Column {
    /// Finest cells per sample.
    pub step: i32,
    origin: [i32; 2],
    /// Surface, water included, in finest cells over `FINE`.
    heights: Vec<i32>,
    /// `ranges[k]`: (min, max) surface per square of 2^k samples.
    ranges: Vec<Vec<(i32, i32)>>,
    /// Coordinates of tree cells at `TREE_LOD`.
    trees: Vec<[u32; 3]>,
    /// The same where samples are too coarse for tree cells.
    distant: Vec<[u32; 3]>,
}

const ROW: i32 = CHUNK_CELLS as i32 + 1;

impl Column {
    pub fn new(terrain: &Terrain, lod: u8, x: u32, z: u32) -> Self {
        let step = cell_size(lod + CHUNK_LEVELS);
        let origin = [x, z].map(|c| c as i32 * cell_size(lod));
        let position = |i: i32, axis: usize| origin[axis] + i * step;
        let mut heights: Vec<i32> = (0..ROW * ROW)
            .map(|i| {
                let at = |i, axis| position(i, axis) as f64 / METRE as f64;
                let spacing = step as f64 / METRE as f64;
                let height = terrain.height(at(i % ROW, 0), at(i / ROW, 1), spacing);
                // In steps over FINE, then back to finest cells over FINE.
                (height * (METRE * FINE) as f64 / step as f64 + 0.5) as i32 * step
            })
            .map(|h| h.max(SEA * FINE))
            .collect();

        let (mut trees, mut distant) = (Vec::new(), Vec::new());
        if step > TREE_SIZE && step <= TREE_SIZE << DISTANT_LEVELS {
            let tiles = CHUNK_CELLS as i32 * step / TREE_SIZE;
            let [x, z] = origin.map(|o| o / TREE_SIZE);
            for tz in z..z + tiles {
                for tx in x..x + tiles {
                    if let Some(ground) = terrain.tree(tx, tz) {
                        distant.push([tx, ground / TREE_METRES, tz].map(|c| c as u32));
                    }
                }
            }
        } else if step <= TREE_SIZE {
            // A tile levels all corners it touches, on both edges.
            let tiles = |axis| {
                (position(0, axis) - 1).div_euclid(TREE_SIZE)
                    ..=position(ROW - 1, axis).div_euclid(TREE_SIZE)
            };
            for tz in tiles(1) {
                for tx in tiles(0) {
                    let Some(ground) = terrain.tree(tx, tz) else {
                        continue;
                    };
                    let corners = |t: i32, axis: usize| {
                        let tile = t * TREE_SIZE..=(t + 1) * TREE_SIZE;
                        (0..ROW).filter(move |&i| tile.contains(&position(i, axis)))
                    };
                    for j in corners(tz, 1) {
                        for i in corners(tx, 0) {
                            heights[(j * ROW + i) as usize] = ground * METRE * FINE;
                        }
                    }
                    trees.push([tx, ground / TREE_METRES, tz].map(|c| c as u32));
                }
            }
        }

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
                    let at = n / width * ROW as usize + n % width;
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
        Self {
            step,
            origin,
            heights,
            ranges,
            trees,
            distant,
        }
    }

    /// Lowest and highest surface, in finest cells.
    pub fn range(&self) -> (i32, i32) {
        let (lo, hi) = self.ranges[CHUNK_LEVELS as usize][0];
        (lo.div_euclid(FINE), hi.div_euclid(FINE) + 1)
    }

    /// Could finer LODs have surface or trees in the cell from `bottom` up?
    pub fn may_split(&self, bottom: i32, size: i32) -> bool {
        // Left-out waves and slopes within a sample, then trees.
        let slack = 4 * self.step + 3 * TREE_SIZE;
        let (lo, hi) = self.range();
        bottom < hi + slack && bottom + size > lo - slack
    }

    /// Surface at corner `i`, `j`, from 0 to `CHUNK_CELLS` inclusive, rounded
    /// down to finest cells.
    pub fn surface(&self, i: i32, j: i32) -> i32 {
        self.heights[(j * ROW + i) as usize].div_euclid(FINE)
    }

    /// Is corner `i`, `j` above a height in finest cells?
    pub fn is_above(&self, i: i32, j: i32, height: i32) -> bool {
        self.heights[(j * ROW + i) as usize] > height * FINE
    }

    /// Trees too small for cells of this column: the model for all of them, and
    /// their lowest corners and size in finest cells.
    pub fn distant_trees<'a>(
        &'a self,
        shapes: &'a Shapes,
    ) -> (&'a PolygonModel, i32, impl Iterator<Item = [i32; 3]> + 'a) {
        let coarser = (self.step / TREE_SIZE).max(1).trailing_zeros() as u8;
        let model = shapes.trees.model(DISTANT_LEVELS.saturating_sub(coarser));
        (
            model,
            TREE_SIZE,
            self.distant.iter().map(|c| c.map(|c| c as i32 * TREE_SIZE)),
        )
    }

    pub fn origin(&self) -> [i32; 2] {
        self.origin
    }

    /// A little grain helps to tell cells apart.
    pub fn shade(&self, i: i32, j: i32) -> f32 {
        let [x, z] = [(i, 0), (j, 1)].map(|(c, axis)| self.origin[axis] / self.step + c);
        0.95 + 0.1 * (hash(x, z, 7) >> 24) as f32 / 255.0
    }

    /// Refine the cell at `coord` and `lod` to the chunk's finest level, where
    /// the surface or a tree passes through it. Existing cells are kept.
    pub fn refine(&self, shapes: &mut Shapes, cell: &mut Cell, coord: [u32; 3], lod: u8) {
        let size = cell_size(lod);
        if size == self.step {
            return;
        }
        // The generator tells how a stand-in continues: terrain asks for the
        // height function again, at the finer LOD.
        let tree = match &cell.payload {
            Payload::Model(model) => model.generator.as_deref() == Some(TREE_GENERATOR),
            _ => false,
        };
        if tree {
            let Some(left) = (TREE_LOD + TREE_LEVELS).checked_sub(lod + 1) else {
                return;
            };
            let children = cell.subdivide(|i| {
                if TETRA.contains(&i) {
                    shapes.trees.payload(left)
                } else {
                    Payload::Empty
                }
            });
            for i in TETRA {
                self.refine(shapes, &mut children[i as usize], child(coord, i), lod + 1);
            }
            return;
        }
        if !self.splits(coord, size) {
            return;
        }
        let children = cell.subdivide(|i| self.payload(shapes, child(coord, i), lod + 1));
        for (i, cell) in children.iter_mut().enumerate() {
            self.refine(shapes, cell, child(coord, i as u8), lod + 1);
        }
    }

    fn splits(&self, coord: [u32; 3], size: i32) -> bool {
        let [x, y, z] = coord.map(|c| c as i32 * size);
        let k = (size / self.step).trailing_zeros();
        let width = CHUNK_CELLS as i32 >> k;
        let (i, j) = ((x - self.origin[0]) / size, (z - self.origin[1]) / size);
        let (lo, hi) = self.ranges[k as usize][(j * width + i) as usize];
        let (bottom, top) = (y * FINE, (y + size) * FINE);
        // Level ground on top of a cell is a voxel face. It needs cells as small
        // as the slopes', or pixels show through where their edges meet.
        if (bottom < hi && top > lo) || (top == lo && k > 0) {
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

    fn payload(&self, shapes: &mut Shapes, coord: [u32; 3], lod: u8) -> Payload {
        if lod == TREE_LOD && self.trees.contains(&coord) {
            return shapes.trees.payload(TREE_LEVELS);
        }
        let size = cell_size(lod);
        let [x, y, z] = coord.map(|c| c as i32 * size);
        let middle = if size > self.step { size / 2 } else { 0 };
        let i = (x + middle - self.origin[0]) / self.step;
        let j = (z + middle - self.origin[1]) / self.step;
        let at = (j * ROW + i) as usize;
        let corners =
            [at, at + 1, at + ROW as usize, at + ROW as usize + 1].map(|i| self.heights[i]);
        let material = self.material(corners);
        let (bottom, top) = (y * FINE, (y + size) * FINE);
        if size > self.step {
            // Coarser than anything drawn here: solid if its middle is.
            return if corners[0] > (bottom + top) / 2 {
                Payload::Voxel(material)
            } else {
                Payload::Empty
            };
        }
        let [lo, hi] = [corners.iter().min().unwrap(), corners.iter().max().unwrap()];
        if *hi <= bottom {
            Payload::Empty
        } else if *lo >= top {
            // Shows only in walls between LODs, so it should not stand out.
            Payload::Voxel(material)
        } else {
            let end = CHUNK_CELLS as i32 - 1;
            let upper = coord[1] % CHUNK_CELLS == CHUNK_CELLS - 1;
            let walls = [
                i == 0,
                i == end,
                false,
                upper && *hi > top,
                j == 0,
                j == end,
            ];
            let walls = (0..6).map(|side| (walls[side] as u8) << side).sum();
            shapes.surface((corners.map(|h| (h - bottom) / self.step), walls, material))
        }
    }

    /// Material of the surface between four corners.
    fn material(&self, corners: [i32; 4]) -> u16 {
        let [lo, hi] = [
            *corners.iter().min().unwrap(),
            *corners.iter().max().unwrap(),
        ];
        if hi <= SEA * FINE {
            return WATER;
        }
        let above = (lo + (hi - lo) / 2 - SEA * FINE) as f32 / (METRE * FINE) as f32;
        let slope = (hi - lo) as f32 / (self.step * FINE) as f32;
        match above {
            _ if lo <= SEA * FINE || above < 5.0 => SAND,
            _ if slope > 1.5 => STONE,
            // Snow slides off slopes.
            _ if above > 2300.0 + 900.0 * slope => SNOW,
            _ if slope > 1.1 || above > 2300.0 => STONE,
            _ if slope > 0.95 => DIRT,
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
    // Noise is 0 at grid points. Moving each wave's grid keeps them from meeting
    // in one place, where they would form spikes.
    let shift = (seed % 61) as f64 * 0.618_033_988_75;
    let (x, z) = (x + shift, z + shift * 0.7);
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
