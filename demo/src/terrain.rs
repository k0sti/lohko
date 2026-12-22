//! Cells of the huge terrain, y up. Any cell at any LOD can be made on its own,
//! from the seed. [`crate::landscape`] gives the heights and climate.
//!
//! The surface keeps splitting cells at every level. Where a chunk stops, such
//! a cell gets a polygon model of the surface through it instead of a cube.

use std::{collections::HashMap, sync::Arc};

use atom::{Cell, Model, Payload, PolygonModel, Pool, Symmetry};

use crate::{
    landscape::{Climate, Terrain, hash, ramp32},
    patch::{Patch, STEPS, WALLS, folds_ad},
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
/// repeat and their models can be shared.
pub const FINE: i32 = 8;

/// Finest cells per side of a cell at `lod`.
pub fn cell_size(lod: u8) -> i32 {
    1 << (DEPTH - lod)
}

pub fn metres(lod: u8) -> f64 {
    cell_size(lod) as f64 / METRE as f64
}

/// Polygon models of surface cells, one per distinct shape up to turns and
/// flips, and the cells that hold them.
pub struct Shapes {
    /// Cells share only in the same orientation: looking for turned ones would
    /// slow loading more than it saves.
    pool: Pool,
    surfaces: HashMap<Shape, Model>,
    /// Forget unused parts when the pool holds this many.
    limit: usize,
}

/// Surface heights over the cell's bottom at corners (x, z) = 00, 10, 01, 11,
/// where `FINE` is the cell's top, and the sides that need walls.
type Shape = ([i32; 4], u8);

impl Default for Shapes {
    fn default() -> Self {
        Self {
            pool: Pool::new(Symmetry::Upright, Symmetry::None),
            surfaces: HashMap::new(),
            limit: MIN_PARTS,
        }
    }
}

const MIN_PARTS: usize = 200_000;

impl Shapes {
    fn surface(&mut self, shape: Shape, material: u16) -> Payload {
        let model = self.surfaces.entry(shape).or_insert_with(|| {
            let model = Model::new(Arc::new(surface_model(shape)), 0);
            self.pool.share_model(&model)
        });
        Payload::Model(Model {
            material,
            ..model.clone()
        })
    }

    /// Store equal parts of a cell once.
    pub fn share(&mut self, cell: &mut Cell) {
        *cell = self.pool.share(cell);
        if self.pool.models() + self.pool.groups() >= self.limit {
            self.surfaces.clear();
            self.pool.sweep();
            self.limit = (2 * (self.pool.models() + self.pool.groups())).max(MIN_PARTS);
        }
    }

    /// Distinct models, and distinct groups of eight cells.
    pub fn stored(&self) -> (usize, usize) {
        (self.pool.models(), self.pool.groups())
    }
}

/// The surface as two triangles between the corners, and walls below it, all
/// cut to the cell. Neighbours cut shared edges at the same points.
fn surface_model((heights, walls): Shape) -> PolygonModel {
    let corner = |i: usize| [(i & 1) as f64, heights[i] as f64, (i >> 1) as f64];
    let [a, b, c, d] = [0, 1, 2, 3].map(corner);
    let tops = if folds_ad(heights) {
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
                .for_each(|p| p[1] = PolygonModel::SIZE);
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
        .map(|p| {
            [p[0], p[1] / FINE as f64, p[2]].map(|v| (v * PolygonModel::SIZE as f64 + 0.5) as u16)
        })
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
    /// At the same corners.
    climates: Vec<Climate>,
    /// Neighbouring LODs differ by at most this many samples in height.
    slack: i32,
    /// Depth of walls along the chunk's sides, in cells.
    pub walls: i32,
    /// Positions are in metres, from the column's corner and the sea.
    pub plants: Vec<Plant>,
}

/// Squares of a chunk that are drawn without its cells: a bit per x, for each z.
pub struct Covered([u32; CHUNK_CELLS as usize]);

impl Covered {
    /// Are all squares of a cell of the chunk covered?
    pub fn contains(&self, [x, _, z]: [u32; 3], lod: u8) -> bool {
        let cells = CHUNK_CELLS >> lod;
        let columns = (u32::MAX >> (CHUNK_CELLS - cells)) << (x * cells);
        self.0[(z * cells) as usize..((z + 1) * cells) as usize]
            .iter()
            .all(|row| row & columns == columns)
    }
}

const ROW: i32 = CHUNK_CELLS as i32 + 1;

impl Column {
    pub fn new(terrain: &Terrain, lod: u8, x: u32, z: u32) -> Self {
        let step = cell_size(lod + CHUNK_LEVELS);
        let origin = [x, z].map(|c| c as i32 * cell_size(lod));
        let position = |i: i32, axis: usize| origin[axis] + i * step;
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
        let steepness = terrain.params().steepness();
        let mut column = Self {
            step,
            origin,
            heights,
            ranges,
            climates,
            slack: (4.0 * steepness).ceil() as i32,
            walls: (5.0 * steepness).ceil() as i32,
            plants: Vec::new(),
        };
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
        self.heights[(j * ROW + i) as usize].div_euclid(FINE)
    }

    /// Is corner `i`, `j` above a height in finest cells?
    pub fn is_above(&self, i: i32, j: i32, height: i32) -> bool {
        self.heights[(j * ROW + i) as usize] > height * FINE
    }

    /// Colour of the surface square at `i`, `j`. A little grain helps to tell
    /// cells apart.
    pub fn color(&self, i: i32, j: i32, material: u16) -> [u8; 3] {
        let at = (j * ROW + i) as usize;
        let climate = &self.climates[at];
        let color = PALETTE[material as usize].map(f32::from);
        let color = match material {
            GRASS => {
                let slope = self.slope(self.corners(at));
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
        let material = self.material((j * ROW + i) as usize);
        (material, self.color(i, j, material))
    }

    /// The surface of the chunk from `bottom` up as patches, with walls along the
    /// chunk's sides, except squares that its top or bottom would cut.
    pub fn patches(&self, bottom: i32) -> (Vec<Patch>, Covered) {
        let mut patches = Vec::with_capacity((CHUNK_CELLS * (CHUNK_CELLS + 4)) as usize);
        let mut covered = Covered([0; CHUNK_CELLS as usize]);
        let end = CHUNK_CELLS as i32 - 1;
        for (j, row) in covered.0.iter_mut().enumerate() {
            for i in 0..CHUNK_CELLS as i32 {
                let j = j as i32;
                let corners = self.corners((j * ROW + i) as usize);
                let heights = corners.map(|h| (h - bottom * FINE) / self.step);
                let [lo, hi] = [corners.iter().min().unwrap(), corners.iter().max().unwrap()];
                if *hi <= bottom * FINE {
                    // Nothing here; level ground belongs to the chunk below it.
                    *row |= 1 << i;
                    continue;
                }
                if *lo < bottom * FINE || *hi > bottom * FINE + STEPS * self.step {
                    continue;
                }
                *row |= 1 << i;
                let square = [i as u32, j as u32];
                let color = self.ground(i, j).1;
                patches.push(Patch::surface(square, heights, color));
                // Neighbouring chunks may have another LOD, whose surface
                // differs slightly. Walls hide the seam.
                let low = (heights.iter().min().unwrap() - self.walls * FINE).max(0);
                for (wall, (side, _)) in WALLS.iter().enumerate() {
                    if [i == 0, i == end, false, false, j == 0, j == end][*side] {
                        patches.push(Patch::wall(square, wall, heights, low, color));
                    }
                }
            }
        }
        (patches, covered)
    }

    /// The drawn surface at a point in metres from the column's corner.
    fn spot(&self, x: f32, z: f32) -> Spot {
        let [x, z] = [x, z].map(|v| v * METRE as f32 / self.step as f32);
        let [i, j] = [x, z].map(|v| (v as i32).clamp(0, CHUNK_CELLS as i32 - 1));
        let (u, v) = (x - i as f32, z - j as f32);
        let at = (j * ROW + i) as usize;
        let corners = self.corners(at);
        let [a, b, c, d] = corners.map(|h| (h - SEA * FINE) as f32 / (METRE * FINE) as f32);
        // The same two triangles as in `surface_model`.
        let height = if folds_ad(corners) {
            if u > v {
                a + (b - a) * u + (d - b) * v
            } else {
                a + (d - c) * u + (c - a) * v
            }
        } else if u + v < 1.0 {
            a + (b - a) * u + (c - a) * v
        } else {
            d + (c - d) * (1.0 - u) + (b - d) * (1.0 - v)
        };
        Spot {
            height,
            slope: self.slope(corners),
            climate: self.climates[at],
        }
    }

    /// Surface at the corners of a square, in finest cells over `FINE`.
    fn corners(&self, at: usize) -> [i32; 4] {
        // The last row and column have no square of their own.
        let (i, j) = (at % ROW as usize, at / ROW as usize);
        let last = CHUNK_CELLS as usize - 1;
        let at = j.min(last) * ROW as usize + i.min(last);
        [at, at + 1, at + ROW as usize, at + ROW as usize + 1].map(|i| self.heights[i])
    }

    fn slope(&self, corners: [i32; 4]) -> f32 {
        let lo = corners.iter().min().unwrap();
        let hi = corners.iter().max().unwrap();
        (hi - lo) as f32 / (self.step * FINE) as f32
    }

    /// Refine the cell at `coord` and `lod` to the chunk's finest level, where
    /// the surface passes through it. Existing cells are kept.
    pub fn refine(&self, shapes: &mut Shapes, cell: &mut Cell, coord: [u32; 3], lod: u8) {
        let size = cell_size(lod);
        if size == self.step {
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
        (bottom < hi && top > lo) || (top == lo && k > 0)
    }

    fn payload(&self, shapes: &mut Shapes, coord: [u32; 3], lod: u8) -> Payload {
        let size = cell_size(lod);
        let [x, y, z] = coord.map(|c| c as i32 * size);
        let middle = if size > self.step { size / 2 } else { 0 };
        let i = (x + middle - self.origin[0]) / self.step;
        let j = (z + middle - self.origin[1]) / self.step;
        let at = (j * ROW + i) as usize;
        let corners = self.corners(at);
        let material = self.material(at);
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
            shapes.surface((corners.map(|h| (h - bottom) / self.step), walls), material)
        }
    }

    /// Material of a surface square.
    fn material(&self, at: usize) -> u16 {
        let corners = self.corners(at);
        let climate = &self.climates[at];
        // Borders between materials fray.
        // Halving keeps the world as it was when cells ended at 1/4 metre.
        let column = (self.origin[0] ^ self.origin[1]) / 2;
        let fray = (hash(at as i32, column, 11) >> 24) as f32 / 255.0;
        let warmth = climate.warmth() + 0.012 * (fray - 0.5);
        if corners.iter().all(|&h| h <= SEA * FINE) {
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
