//! Cells of the huge terrain, y up. Any cell at any LOD can be made on its own,
//! from the seed. [`crate::landscape`] gives the heights and climate.
//!
//! The surface keeps splitting cells at every level. Where a chunk stops, such
//! a cell gets the plane of the surface through it. How it is drawn is up to the
//! renderer.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use lohko::{Link, Node, Octree, Symmetry};

use lohko_render::{
    chunk::{MARGIN, Mesher},
    contour::Quick,
    mesh::Plant,
    patch::{self, Moved, Patch},
};

use crate::{
    changes::{Change, Changes},
    city::{self, Builder, Cover, Quarter},
    inlay::{self, Inlay},
    landscape::{Climate, Profile, Terrain, hash, noise, ramp, ramp32},
    materials::{
        ASPHALT, BASALT, DIRT, GRASS, ICE, LAVA, LEAVES, MARKING, PALETTE, PAVING, REDROCK, SAND,
        SNOW, STONE, WATER,
    },
    nature::{self, Nature, ROW, Relief, Sheet, Square, sample},
    plants::{
        self, Spot,
        cells::{Forest, Tree, Wood},
    },
    real::{self, Standing},
    water::bed,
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
pub use lohko_render::patch::{CHUNK_CELLS, CHUNK_LEVELS};
/// Heights within a cell are multiples of its size over this, so that slopes
/// repeat and their nodes can be shared.
pub const FINE: i32 = 8;
/// How deep water is at least, in the same.
const POOL: i32 = FINE * METRE / 8;
/// Cells along the largest patches of its surface.
const WIDEST: usize = 4;

/// Most patches along one side of a square of falling water: corners move in steps of 1/64.
const STEEPEST: i32 = 63;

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
    /// The same by the direction of the surface and its distance from the middle of
    /// the cell, in steps of 1/`TILT`.
    tilted: HashMap<([i32; 4], u16), Link, Quick>,
    /// Cells by which of their eighths are full.
    eighths: HashMap<(u8, u16), Link, Quick>,
    /// Sweep when the tree has this many nodes.
    limit: usize,
}

const TILT: f32 = 32.0;
const MIN_NODES: usize = 200_000;

impl Default for Ground {
    fn default() -> Self {
        Self {
            // Looking for turned nodes would slow loading more than it saves.
            tree: Octree::new(Symmetry::None),
            cut: HashMap::default(),
            tilted: HashMap::default(),
            eighths: HashMap::default(),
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

    /// A cell by how deep its corners are in the ground, in cells.
    fn tilted(&mut self, depths: [f32; 8], material: u16) -> Link {
        // Down the slope, and how deep the middle is.
        let mut out = [0.0; 3];
        for (i, depth) in depths.iter().enumerate() {
            for (a, out) in out.iter_mut().enumerate() {
                *out -= if i >> a & 1 == 1 { *depth } else { -*depth } / 4.0;
            }
        }
        let depth = depths.iter().sum::<f32>() / 8.0;
        let length = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        let step = |v: f32| (v / length * TILT + 128.5) as i32 - 128;
        let [x, y, z] = out.map(step);
        // No farther than the corners.
        let depth = step(depth.clamp(-length, length));
        *(self.tilted.entry(([x, y, z, depth], material))).or_insert_with(|| {
            let [x, y, z, depth] = [x, y, z, depth].map(|v| v as f64 / TILT as f64);
            let middle = [x, y, z].map(|v| 0.5 + v * depth);
            self.tree.plane(middle, [x, y, z], material)
        })
    }

    fn eighths(&mut self, full: u8, material: u16) -> Link {
        let tree = &mut self.tree;
        *self.eighths.entry((full, material)).or_insert_with(|| {
            let solid = tree.solid(material);
            let part = |i| {
                if full >> i & 1 == 1 {
                    solid
                } else {
                    Link::EMPTY
                }
            };
            let whole = tree.branch(std::array::from_fn(part));
            tree.truncate(whole, 0)
        })
    }

    /// Drop nodes that `root` no longer uses, once there are many.
    pub fn sweep(&mut self, root: &mut Link) {
        if self.tree.len() >= self.limit {
            self.cut.clear();
            self.tilted.clear();
            self.eighths.clear();
            self.tree.sweep(std::slice::from_mut(root));
            self.limit = (2 * self.tree.len()).max(MIN_NODES);
        }
    }
}

/// Everything about the ground under one chunk column, sampled at the corners
/// of the chunk's finest cells and of the margin around it.
pub struct Column {
    /// Finest cells per sample.
    pub step: i32,
    origin: [i32; 2],
    /// Surface, water included, in finest cells over `FINE`. The highest, if there
    /// are several.
    heights: Vec<i32>,
    /// `ranges[k]`: (min, max) surface per square of 2^k samples, without the
    /// margin.
    ranges: Vec<Vec<(i32, i32)>>,
    /// The ground as it was given, at the same corners.
    sheet: Rc<Sheet>,
    /// Of the surface square from each corner.
    materials: Vec<u16>,
    /// Neighbouring LODs differ by at most this many samples in height.
    slack: i32,
    /// Depth of walls along the chunk's sides, in cells.
    walls: i32,
    /// Positions are in metres, from the column's corner and the sea.
    pub plants: Vec<Plant>,
    /// Those that are cells of the ground, and how high they may reach here at any LOD,
    /// in finest cells.
    trees: Vec<Rc<Tree>>,
    /// What a city has built there.
    built: Vec<Quarter>,
    /// The buildings of a real place.
    standing: Option<Standing>,
    canopy: i32,
    /// With water, or only what is under it.
    wet: bool,
    inlay: Option<Arc<dyn Inlay>>,
}

/// What is in the ground of a chunk besides the ground itself.
#[derive(Clone, Copy, Default)]
pub struct With<'a> {
    pub wood: Option<&'a Wood>,
    pub changes: Option<&'a dyn Changes>,
}

/// The square that stands for one beyond the margin: the last one before it.
fn known(square: [i32; 2]) -> [i32; 2] {
    square.map(|v| v.clamp(-MARGIN, CHUNK_CELLS as i32 + MARGIN - 1))
}

/// Fresh water over a square, in metres over the sea.
pub(crate) struct Fresh {
    height: f32,
    deep: f32,
    corners: [f32; 4],
}

/// The parts of a square of water with corners (x, z) = 00, 10, 01, 11 so high, each moved by `ahead`, in
/// cells. Corners of a patch reach only one cell up or down, so where water falls it has several, along
/// the way down. None is higher than a cell.
fn falling([a, b, c, d]: [f64; 4], ahead: [[f64; 2]; 4]) -> Vec<[[f64; 3]; 4]> {
    let across = (b - a).abs().max((d - c).abs());
    let along = (c - a).abs().max((d - b).abs());
    let parts = |by: f64, other: f64| {
        let most = if other > 0.25 { 0.5 } else { 0.75 };
        ((by / most).ceil() as i32).clamp(1, STEEPEST)
    };
    let (wide, long) = if across + along <= 1.0 {
        (1, 1)
    } else {
        (parts(across, along), parts(along, across))
    };
    let corner = |i: i32, j: i32| {
        let [u, v] = [(i, wide), (j, long)].map(|(n, of)| f64::from(n) / f64::from(of));
        let even = |[a, b, c, d]: [f64; 4]| {
            (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v
        };
        let by = [0, 1].map(|k| even(ahead.map(|p| p[k])));
        [u + by[0], even([a, b, c, d]), v + by[1]]
    };
    (0..long)
        .flat_map(|j| (0..wide).map(move |i| [i, j]))
        .map(|[i, j]| [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[k, l]| corner(i + k, j + l)))
        .collect()
}

impl Column {
    pub fn new(nature: &dyn Nature, lod: u8, x: u32, z: u32) -> Self {
        let square = Square { lod, at: [x, z] };
        Self::of(nature, square, nature::alone(nature, square).into(), true)
    }

    /// The same without water: only what stops things. Ice does.
    pub fn bed(nature: &dyn Nature, lod: u8, x: u32, z: u32) -> Self {
        let square = Square { lod, at: [x, z] };
        Self::of(nature, square, nature::alone(nature, square).into(), false)
    }

    /// From the sheet of its square, with water or only what is under it.
    pub fn of(nature: &dyn Nature, square: Square, sheet: Rc<Sheet>, wet: bool) -> Self {
        let (step, origin) = (square.step(), square.origin());
        // In steps over FINE, then back to finest cells over FINE.
        let least = if wet { SEA * FINE } else { 0 };
        let round = |steps: f64| ((steps * FINE as f64 + 0.5) as i32 * step).max(least);
        let mut lowest = Vec::new();
        let heights: Vec<i32> = match &sheet.relief {
            Relief::Heights(heights) => {
                let steps = heights.iter().map(|h| h * METRE as f64 / step as f64);
                steps.map(round).collect()
            }
            Relief::Profiles(profiles) => {
                let of = |h: Option<f64>| round(h.unwrap_or(0.0));
                let heights = profiles.iter().map(|p| of(p.surfaces().next()));
                lowest = profiles.iter().map(|p| of(p.surfaces().last())).collect();
                heights.collect()
            }
        };
        let mut heights = heights;
        if !wet {
            // Lowland that is levelled to pools is as high as the sea, and they have a ground, too.
            for surface in [&mut heights, &mut lowest] {
                for (height, climate) in surface.iter_mut().zip(&sheet.climates) {
                    if climate.above <= 0.0 {
                        *height = (*height).min(SEA * FINE - POOL);
                    }
                }
            }
        }
        let steepness = nature.params().steepness(step as f64 / METRE as f64);
        let mut column = Self {
            step,
            origin,
            heights,
            ranges: Vec::new(),
            sheet,
            materials: Vec::new(),
            slack: (4.0 * steepness).ceil() as i32,
            walls: (5.0 * steepness).ceil() as i32,
            plants: Vec::new(),
            trees: Vec::new(),
            built: Vec::new(),
            standing: None,
            canopy: (nature.inlay().iter())
                .find_map(|i| i.top(origin, cell_size(square.lod)))
                .unwrap_or(0),
            wet,
            inlay: nature.inlay().cloned(),
        };
        column.materials = (0..ROW * ROW)
            .map(|n| column.find_material(n % ROW - MARGIN, n / ROW - MARGIN))
            .collect();
        if !wet {
            for n in (0..ROW * ROW).filter(|n| column.materials[*n as usize] == ICE) {
                let [i, j] = [n % ROW, n / ROW].map(|v| v.min(ROW - 2) - MARGIN);
                for (i, j) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
                    let height = &mut column.heights[sample(i, j)];
                    *height = (*height).max(SEA * FINE);
                }
            }
        }
        // Cells go by exact depths there, which may be a little beyond.
        let (lowest, rounded) = if column.profiles().is_some() {
            (&lowest, step)
        } else {
            (&column.heights, 0)
        };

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
                    of([at, at + 1, at + row, at + row + 1]
                        .map(|i| (lowest[i] - rounded, column.heights[i] + rounded)))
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
        column.ranges = ranges;
        let size = cell_size(square.lod);
        column.plants = plants::place(nature.params(), origin, size, step, 0..4, |x, z| {
            column.spot(x, z)
        });
        column
    }

    /// Let trees grow in it.
    pub fn grow(&mut self, forest: &mut Forest, terrain: &Terrain, lod: u8) {
        let cells = lod + CHUNK_LEVELS;
        let size = cell_size(lod);
        self.trees = forest.near(
            terrain,
            cells,
            self.origin.map(|v| v - MARGIN * self.step),
            size + 2 * MARGIN * self.step,
        );
        self.canopy = self.canopy.max(plants::cells::top(&self.trees));
        // Finer chunks may have trees that are not shown here.
        let some = |c: &Climate| c.plants[0] + c.plants[1] > 0.0;
        if self.step > METRE && self.sheet.climates.iter().any(some) {
            let over = Forest::tallest(terrain) * METRE as f64;
            self.canopy = self.canopy.max(self.range().1 + over as i32);
        }
    }

    /// Let a city stand on it, if one is there, and its trees after those that [`Self::grow`]
    /// brings.
    pub fn settle(
        &mut self,
        builder: &mut Builder,
        mut forest: Option<&mut Forest>,
        terrain: &Terrain,
        lod: u8,
    ) {
        let low = self.origin.map(|v| f64::from(v) / f64::from(METRE));
        let high = low.map(|v| v + metres(lod));
        if let Some(real) = terrain.real() {
            self.standing = real.standing(self.origin, self.step);
            if let Some(standing) = &self.standing {
                self.canopy = self.canopy.max(standing.top());
            }
            if let Some(forest) = forest.as_deref_mut() {
                let step = f64::from(self.step) / f64::from(METRE);
                let trees = forest.lone(terrain, &real.trees(low, high, step));
                self.canopy = self.canopy.max(plants::cells::top(&trees));
                self.trees.extend(trees);
            }
        }
        for city in terrain.cities(low, high) {
            // Finer chunks may show what these don't.
            self.canopy = self.canopy.max(city::highest(&city));
            let plan = terrain.plan(&city);
            let quarter = Quarter::new(
                builder,
                &city,
                plan,
                &terrain.clearings,
                self.origin,
                self.step,
            );
            if let Some(quarter) = quarter {
                // No grass comes up through floors.
                let corner = self.origin;
                self.plants.retain(|p| {
                    let [x, _, z] = p.instance.position;
                    let at = [x, z].map(|v| (v * METRE as f32).floor() as i32);
                    !quarter.covers([corner[0] + at[0], corner[1] + at[1]])
                });
                self.built.push(quarter);
            }
            // Those of large cells would only be lumps.
            if self.step <= 4 * METRE
                && let Some(forest) = forest.as_deref_mut()
            {
                let places = city::trees(&city, plan, low, high);
                self.trees.extend(forest.planted(terrain, &city, &places));
            }
        }
    }

    /// Only the chunk holding the top brick has the chimney, even at its edges.
    pub(crate) fn chimneys(&self, bottom: i32, changes: Option<&dyn Changes>) -> Vec<[f32; 3]> {
        let low = [self.origin[0], bottom, self.origin[1]];
        let size = self.step * CHUNK_CELLS as i32;
        self.built
            .iter()
            .flat_map(Quarter::chimneys)
            .filter_map(|at| {
                let brick = [at[0], at[1] - 1, at[2]];
                if !(0..3).all(|a| (low[a]..low[a] + size).contains(&brick[a]))
                    || changes.is_some_and(|c| c.at(brick, 1).is_some())
                {
                    return None;
                }
                Some(std::array::from_fn(|a| {
                    (at[a] - low[a]) as f32 / METRE as f32
                }))
            })
            .collect()
    }

    /// What its trees put into the chunk from `bottom` up.
    pub fn wood(&self, bottom: i32, leaves: bool) -> Option<Wood> {
        let [x, z] = self.origin;
        let corner = [x, bottom, z];
        let mut wood = Wood::new(&self.trees, corner, self.step, leaves);
        for built in &self.built {
            built.fill(&mut wood, corner, self.step, leaves);
        }
        if let Some(standing) = &self.standing {
            standing.fill(&mut wood, bottom, self.step);
        }
        wood
    }

    pub fn sheet(&self) -> &Rc<Sheet> {
        &self.sheet
    }

    /// If ground may be over air.
    fn profiles(&self) -> Option<&[Profile]> {
        match &self.sheet.relief {
            Relief::Heights(_) => None,
            Relief::Profiles(profiles) => Some(profiles),
        }
    }

    /// Where it begins, in finest cells.
    pub fn corner(&self) -> [i32; 2] {
        self.origin
    }

    /// The place of a cell of the chunk from `bottom` up, in finest cells.
    pub(crate) fn place(&self, bottom: i32, [x, y, z]: [i32; 3]) -> [i32; 3] {
        [
            self.origin[0] + x * self.step,
            bottom + y * self.step,
            self.origin[1] + z * self.step,
        ]
    }

    /// Could something else than ground be in a cube of so many cells?
    pub fn is_inlaid(&self, bottom: i32, cell: [i32; 3], size: i32) -> bool {
        let inlay = self.inlay.as_ref();
        inlay.is_some_and(|i| i.meets(self.place(bottom, cell), size * self.step))
    }

    /// Lowest and highest surface, in finest cells.
    pub fn range(&self) -> (i32, i32) {
        let (lo, hi) = self.ranges[CHUNK_LEVELS as usize][0];
        (lo.div_euclid(FINE), hi.div_euclid(FINE) + 1)
    }

    /// Could finer LODs have surface in the cell from `bottom` up?
    pub fn may_split(&self, bottom: i32, size: i32, with: With) -> bool {
        // Left-out waves and slopes within a sample.
        let slack = self.slack * self.step;
        let (lo, hi) = self.range();
        bottom < (hi + slack).max(self.canopy) && bottom + size > lo - slack
            || self.is_inlaid(bottom, [0; 3], CHUNK_CELLS as i32)
            || self.is_touched(bottom, [0; 3], CHUNK_CELLS as i32, with)
    }

    /// Surface at corner `i`, `j`, from 0 to `CHUNK_CELLS` inclusive, rounded
    /// down to finest cells.
    pub fn surface(&self, i: i32, j: i32) -> i32 {
        self.heights[sample(i, j)].div_euclid(FINE)
    }

    /// Is there a surface in this square from `bottom` up to `top`, in finest cells?
    pub fn has_surface(&self, i: i32, j: i32, [bottom, top]: [i32; 2]) -> bool {
        let within = |h: f64| h >= bottom as f64 && h < top as f64;
        [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
            .iter()
            .any(|&(i, j)| match self.profiles() {
                Some(profiles) => profiles[sample(i, j)]
                    .surfaces()
                    .any(|h| within((h * self.step as f64).max(SEA as f64))),
                None => within(self.surface(i, j) as f64),
            })
    }

    /// Cells over a chunk's top where ground could end in a neighbour of another LOD.
    pub fn reach(&self) -> i32 {
        self.walls - 1
    }

    /// Cells that a wall may hang down from the surface in a cell with this `bottom`:
    /// not out of a ceiling.
    pub fn wall(&self, [i, j]: [i32; 2], bottom: i32) -> i32 {
        let Some(profiles) = self.profiles() else {
            return self.walls;
        };
        let level = (bottom / self.step) as f64;
        let mut length = self.walls;
        for (i, j) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
            let ceilings = profiles[sample(i, j)].surfaces().skip(1).step_by(2);
            if let Some(ceiling) = ceilings.into_iter().find(|h| *h < level + 1.0) {
                length = length.min((level - ceiling) as i32);
            }
        }
        length.max(1)
    }

    /// What the bed of a lake or river and its shore is made of, and its colour: mud in swamps, stone where it is
    /// steep, and else gravel and sand in patches.
    fn shore(&self, i: i32, j: i32) -> (u16, [u8; 3]) {
        let climate = &self.sheet.climates[sample(i, j)];
        let slope = self.slope(self.corners(i, j));
        let at = [(i, 0), (j, 1)]
            .map(|(c, axis)| f64::from(self.origin[axis] + c * self.step) / f64::from(METRE));
        let patch = |long: f64, seed| noise(at[0] / long, at[1] / long, seed) as f32;
        let patches = patch(7.0, 750) + 0.6 * patch(2.1, 751);
        // Sand comes to rest low down, where it is warm and the ground nearly level.
        let sand = 0.9
            * ramp32(climate.warmth(), 0.3, 0.5)
            * (1.0 - ramp32(climate.above, 10.0, 160.0))
            * (1.0 - ramp32(slope, 0.1, 0.35));
        match climate.swamp {
            s if s > 0.4 => (DIRT, bed::MUD),
            _ if slope > 1.1 => (STONE, bed::WET_STONE),
            _ if slope > 0.7 => (STONE, bed::STONE),
            _ if patches < sand - 0.45 => (SAND, bed::SAND),
            _ if patches > 0.35 => (STONE, bed::PEBBLES),
            _ => (STONE, bed::GRAVEL),
        }
    }

    /// Colour of the surface square at `i`, `j`. A little grain helps to tell
    /// cells apart.
    pub fn color(&self, i: i32, j: i32, material: u16) -> [u8; 3] {
        let at = sample(i, j);
        let climate = &self.sheet.climates[at];
        let color = PALETTE[material as usize].map(f32::from);
        let wet = climate.fresh.is_some_and(|h| climate.above < h + 0.35) && !climate.lava;
        let color = match material {
            DIRT | SAND | STONE if wet => self.shore(i, j).1.map(f32::from),
            _ if material != WATER
                && let Cover::Real(n) = climate.cover =>
            {
                let class = real::class_of(n);
                let at = [(i, 0), (j, 1)]
                    .map(|(c, a)| f64::from(self.origin[a] + c * self.step) / f64::from(METRE));
                let patch = |long: f64, seed| noise(at[0] / long, at[1] / long, seed) as f32;
                let patches = 0.6 * patch(9.0, 760) + 0.4 * patch(2.3, 761);
                let color = class.color.map(|c| c * (1.0 + class.patchy * patches));
                let far = ramp32(self.step as f32 / METRE as f32, 4.0, 40.0);
                blend(color, canopy_color(climate), climate.forest() * far)
            }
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
            // The ground under it: sand, or mud in a swamp, and darker where it is deep.
            WATER if !self.wet => {
                let mud = ramp32(climate.swamp, 0.2, 0.6);
                let ground = blend([186.0, 170.0, 126.0], [92.0, 82.0, 58.0], mud);
                let dark = 0.7 * ramp32(-climate.above, 1.0, 14.0);
                blend(ground, [84.0, 92.0, 76.0], dark)
            }
            WATER => {
                let shallow = [58.0, 104.0 + 50.0 * climate.temperature, 150.0];
                let water = blend(
                    shallow,
                    [30.0, 70.0, 124.0],
                    ramp32(-climate.above, 0.0, 70.0),
                );
                // Close to the shore one sees the sand through it.
                let sand = 0.55 * (1.0 - ramp32(-climate.above, 0.0, 3.0));
                let water = blend(water, [176.0, 178.0, 140.0], sand);
                // Its surface moves, so it has no grain.
                return water.map(|c| c as u8);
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

    /// The same in a cell, which may be under the surface: seen from the side, rock lies
    /// in level layers, `thick` in finest cells if there are any.
    pub fn color_at(&self, bottom: i32, [x, y, z]: [i32; 3], material: u16, thick: i32) -> [u8; 3] {
        if let (Some(inlay), inlay::FIRST..) = (&self.inlay, material) {
            return inlay.color(material);
        }
        let height = bottom + y * self.step;
        let surface = self.corners(x, z).iter().min().unwrap() / FINE;
        if thick == 0
            || height + 2 * self.step >= surface
            || !matches!(material, STONE | REDROCK | BASALT)
        {
            return self.color(x, z, material);
        }
        let band = (hash(height / thick, 0, 5) >> 24) as f32 / 255.0;
        let color = PALETTE[material as usize].map(f32::from);
        let layer = match material {
            REDROCK => blend(color, [218.0, 168.0, 120.0], band * 0.7),
            _ => color.map(|c| c * (0.88 + 0.24 * band)),
        };
        layer.map(|c| c.min(255.0) as u8)
    }

    /// Material and colour of the surface square at `i`, `j`, below
    /// `CHUNK_CELLS`.
    pub fn ground(&self, i: i32, j: i32) -> (u16, [u8; 3]) {
        let material = self.materials[sample(i, j)];
        (material, self.color(i, j, material))
    }

    /// Is a lake or river seen on a square from above?
    pub fn is_fresh(&self, i: i32, j: i32) -> bool {
        self.fresh_at(i, j).is_some_and(|w| w.deep > 0.0)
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
            climate: self.sheet.climates[sample(i, j)],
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
        let [i, j] = [i, j].map(|v| v.min(CHUNK_CELLS as i32 + MARGIN - 1));
        [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].map(|(i, j)| self.heights[sample(i, j)])
    }

    fn slope(&self, corners: [i32; 4]) -> f32 {
        let lo = corners.iter().min().unwrap();
        let hi = corners.iter().max().unwrap();
        (hi - lo) as f32 / (self.step * FINE) as f32
    }

    /// The chunk from `bottom` up as octree nodes, down to its finest cells
    /// where the surface passes.
    pub fn build(&self, ground: &mut Ground, bottom: i32, with: With) -> Link {
        self.part(ground, bottom, with, [0; 3], CHUNK_LEVELS)
    }

    /// A cell of the chunk, `levels` above the finest. `min` is in finest cells.
    fn part(
        &self,
        ground: &mut Ground,
        bottom: i32,
        with: With,
        min: [i32; 3],
        levels: u8,
    ) -> Link {
        let [x, y, z] = min;
        let (size, width) = (1 << levels, CHUNK_CELLS as i32 >> levels);
        let place = (z >> levels) * width + (x >> levels);
        let (lo, hi) = self.ranges[levels as usize][place as usize];
        let [low, high] = [y, y + size].map(|y| (bottom + y * self.step) * FINE);
        let inlaid = self.is_inlaid(bottom, min, size);
        let touched = self.is_touched(bottom, min, size, with);
        if low >= hi && !inlaid && !touched && with.wood.is_none_or(|w| !w.meets(min, size)) {
            return Link::EMPTY;
        }
        if levels == 0 {
            return self.filled_cell(ground, bottom, with, min);
        }
        // Not if the surface is the top, which shows the material of each square.
        if high < lo && !inlaid && !touched {
            let middle = sample(x + size / 2, z + size / 2);
            let material = if self.profiles().is_some() {
                self.rock(x + size / 2, z + size / 2)
            } else {
                self.materials[middle]
            };
            return ground.tree.solid(material);
        }
        let children = std::array::from_fn(|i| {
            let half = size / 2;
            let min = [0, 1, 2].map(|a| min[a] + (i as i32 >> a & 1) * half);
            self.part(ground, bottom, with, min, levels - 1)
        });
        ground.tree.branch(children)
    }

    /// A finest cell with what grows in it, also of the margin.
    fn filled_cell(&self, ground: &mut Ground, bottom: i32, with: With, cell: [i32; 3]) -> Link {
        if let Some(inlay) = &self.inlay {
            let link = inlay.cell(&mut ground.tree, self.place(bottom, cell), self.step);
            if link != Link::EMPTY {
                return link;
            }
        }
        let mut wood = with.wood;
        let is_changed = |n| self.change(bottom, beside(cell, n), with).is_some();
        let link = if self.is_touched(bottom, cell, 1, with) && (0..27).any(is_changed) {
            // What stood there is gone too.
            wood = wood.filter(|_| self.change(bottom, cell, with).is_none());
            self.changed_cell(ground, bottom, cell, with)
        } else {
            self.cell(ground, bottom, cell)
        };
        match wood.and_then(|w| w.at(cell)) {
            Some((full, material)) if link == Link::EMPTY => ground.eighths(full, material),
            // A trunk hides the ground at its foot.
            Some((full, material))
                if material != LEAVES
                    && full.count_ones() >= 4
                    && !matches!(ground.tree.node(link), Node::Solid(_)) =>
            {
                ground.tree.solid(material)
            }
            _ => link,
        }
    }

    /// Is something changed in a cube of so many cells, or right beside it?
    pub fn is_touched(&self, bottom: i32, cell: [i32; 3], size: i32, with: With) -> bool {
        let low = self.place(bottom, cell).map(|v| v - self.step);
        with.changes
            .is_some_and(|c| c.meets(low, (size + 2) * self.step))
    }

    fn change(&self, bottom: i32, cell: [i32; 3], with: With) -> Option<Change> {
        let change = with.changes?.at(self.place(bottom, cell), self.step)?;
        // Where the sea is over the ground, it fills what is dug, but it stops nothing. Over it is
        // air anyway.
        let [x, z] = known([cell[0], cell[2]]);
        let sea = self.wet && self.materials[sample(x, z)] == WATER;
        let flooded = sea && change == Change::Air;
        (!flooded).then_some(change)
    }

    /// How deep the middle of a cell is in the ground as its seed gave it, in cells.
    fn middle(&self, bottom: i32, [x, y, z]: [i32; 3]) -> f32 {
        // Beyond the margin it goes on as at its edge.
        let [x, z] = known([x, z]);
        let low = bottom + y * self.step;
        match self.profiles() {
            Some(profiles) => self.depths(profiles, low, [x, z]).iter().sum::<f32>() / 8.0,
            None => {
                let height = self
                    .corners(x, z)
                    .iter()
                    .map(|h| h - low * FINE)
                    .sum::<i32>();
                height as f32 / (4 * FINE * self.step) as f32 - 0.5
            }
        }
    }

    /// A finest cell where something is changed in it or beside it. Edges of what was dug or
    /// heaped up are cut off, and what was not touched stays as it is.
    fn changed_cell(&self, ground: &mut Ground, bottom: i32, cell: [i32; 3], with: With) -> Link {
        let own = self.change(bottom, cell, with);
        if own == Some(Change::Taken) {
            return Link::EMPTY;
        }
        // The little that was in a cell over something else is gone.
        let below = beside(cell, 4);
        if own.is_none()
            && self.change(bottom, below, with) == Some(Change::Taken)
            && self.middle(bottom, cell) <= 0.0
        {
            return Link::EMPTY;
        }
        // Of the cells around it, from -1 in the air to 1 in the ground.
        let full: [f32; 27] = std::array::from_fn(|n| {
            let at = beside(cell, n);
            let natural = || self.middle(bottom, at).clamp(-1.0, 1.0);
            match self.change(bottom, at, with) {
                Some(Change::Air) => -1.0,
                Some(Change::Taken) => 1.0,
                Some(Change::Of(_)) => Some(natural()).filter(|v| *v > 0.0).unwrap_or(1.0),
                None => natural(),
            }
        });
        // In the corner of a room there is none of the ground, as only what others draw is beside it.
        let is_ground = |n: usize| {
            full[n] > 0.0 && self.change(bottom, beside(cell, n), with) != Some(Change::Taken)
        };
        if full[13] <= 0.0 && !(0..27).any(is_ground) {
            return Link::EMPTY;
        }
        let depths: [f32; 8] = std::array::from_fn(|corner| {
            let first = [0, 1, 2].map(|a| corner >> a & 1);
            let around = (0..8).map(|i| {
                let [x, y, z] = [0, 1, 2].map(|a| first[a] + (i >> a & 1));
                full[(y * 3 + z) * 3 + x]
            });
            around.sum::<f32>() / 8.0
        });
        if depths.iter().all(|d| *d <= 0.0) {
            return Link::EMPTY;
        }
        let material = if let Some(Change::Of(material)) = own {
            material
        } else if full[13] > 0.0 {
            self.layer(bottom, cell, self.soil())
        } else {
            // Only a little of the ground beside it is in it: that below it first.
            let of = |n: usize| match self.change(bottom, beside(cell, n), with) {
                Some(Change::Of(material)) => Some(material),
                None if full[n] > 0.0 => Some(self.layer(bottom, beside(cell, n), self.soil())),
                _ => None,
            };
            let order = [4, 12, 14, 10, 16, 3, 5, 1, 7, 22];
            let found = order.into_iter().find_map(of);
            found.unwrap_or_else(|| self.layer(bottom, cell, self.soil()))
        };
        if depths.iter().all(|d| *d >= 0.0) {
            ground.tree.solid(material)
        } else {
            ground.tilted(depths, material)
        }
    }

    /// How thick the soil over the rock is, in finest cells.
    fn soil(&self) -> i32 {
        (2 * METRE).max(2 * self.step)
    }

    /// What fills a cell of the chunk as its seed gave it, if anything does. Water does not.
    pub fn holds(&self, bottom: i32, cell: [i32; 3], wood: Option<&Wood>) -> Option<u16> {
        let grown = wood.and_then(|w| w.at(cell));
        if let Some((_, material)) = grown.filter(|(full, _)| full.count_ones() >= 4) {
            return Some(material);
        }
        (self.middle(bottom, cell) > 0.0).then(|| self.layer(bottom, cell, self.soil()))
    }

    /// A finest cell, also of the margin.
    fn cell(&self, ground: &mut Ground, bottom: i32, [x, y, z]: [i32; 3]) -> Link {
        let material = self.materials[sample(x, z)];
        if let Some(profiles) = self.profiles() {
            return self.deep_cell(profiles, ground, bottom, [x, y, z]);
        }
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

    /// The same where ground may be over air.
    fn deep_cell(
        &self,
        profiles: &[Profile],
        ground: &mut Ground,
        bottom: i32,
        [x, y, z]: [i32; 3],
    ) -> Link {
        let low = bottom + y * self.step;
        // Close below the top there is soil, or water.
        let top = *self.corners(x, z).iter().min().unwrap() / FINE;
        let prop = self.sheet.climates[sample(x, z)].prop;
        let propped =
            prop.is_some_and(|p| f64::from(low) < (f64::from(p) + SEA_METRES) * f64::from(METRE));
        let material = if propped && low >= SEA {
            DIRT
        } else if low + self.soil() >= top || low < SEA {
            self.materials[sample(x, z)]
        } else {
            self.rock(x, z)
        };
        // Below the sea is ground or water.
        if self.is_wet(x, z) && low + self.step <= SEA {
            return ground.tree.solid(material);
        }
        let depths = self.depths(profiles, low, [x, z]);
        if depths.iter().all(|d| *d <= 0.0) {
            Link::EMPTY
        } else if depths.iter().all(|d| *d >= 0.0) {
            ground.tree.solid(material)
        } else {
            ground.tilted(depths.map(|d| d.clamp(-2.0, 2.0)), material)
        }
    }

    fn is_wet(&self, x: i32, z: i32) -> bool {
        self.wet || self.materials[sample(x, z)] == ICE
    }

    /// How deep the corners of a cell are in the ground, or in water, in cells.
    fn depths(&self, profiles: &[Profile], low: i32, [x, z]: [i32; 2]) -> [f32; 8] {
        let wet = self.is_wet(x, z);
        std::array::from_fn(|n| {
            let [i, up, j] = [0, 1, 2].map(|a| (n >> a & 1) as i32);
            let depth = profiles[sample(x + i, z + j)].depth(low / self.step + up);
            let water = (SEA - low) as f32 / self.step as f32 - up as f32;
            if wet {
                depth.max(water)
            } else if self.sheet.climates[sample(x + i, z + j)].above <= 0.0 {
                depth.min(water - (POOL / FINE) as f32 / self.step as f32)
            } else {
                depth
            }
        })
    }

    /// Is this square, at a place in finest cells, water?
    pub fn is_water(&self, [x, z]: [i32; 2]) -> bool {
        let [i, j] = [x - self.origin[0], z - self.origin[1]].map(|v| v.div_euclid(self.step));
        self.materials[sample(i, j)] == WATER
    }

    /// Is this material here the water itself, and not the ground under it, which has its name too?
    pub fn shows_water(&self, material: u16) -> bool {
        self.wet && material == WATER
    }

    /// The surface of the water in a chunk, from this column and its bed. It goes on a little
    /// under the shore, so that no gap is left there. Instead of a colour each has how deep
    /// the water is, how warm and how white: see `SEAS` in the shaders of `render`.
    pub fn seas(&self, bed: &Column, bottom: i32, with: With) -> Vec<Patch> {
        let y = (SEA - bottom) / self.step - 1;
        let cells = CHUNK_CELLS as i32;
        if SEA <= bottom || y >= cells {
            return Vec::new();
        }
        let mut seas = Vec::new();
        // Depth is only right at corners, and what reaches behind the eye would seem to be under
        // the ground. So only a few become one.
        let blocks = (0..cells)
            .step_by(WIDEST)
            .flat_map(|z| (0..cells).step_by(WIDEST).map(move |x| [x, z]));
        for [left, back] in blocks {
            let mut block = Vec::new();
            let wide = WIDEST as i32;
            for (z, x) in (back..back + wide).flat_map(|z| (left..left + wide).map(move |x| (z, x)))
            {
                let around = (-1..2).flat_map(|j| (-1..2).map(move |i| (x + i, z + j)));
                let mut around = around.map(|(i, j)| self.materials[sample(i, j)]);
                let corners = bed.corners(x, z);
                let dry = corners.iter().all(|h| *h >= SEA * FINE);
                if dry && self.materials[sample(x, z)] != WATER
                    || self.materials[sample(x, z)] == ICE
                    || !around.any(|m| m == WATER)
                {
                    continue;
                }
                // Something else may stand there, or be built up to it.
                let changed = with
                    .changes
                    .and_then(|c| c.at(self.place(bottom, [x, y, z]), self.step));
                if changed.is_some_and(|c| c != Change::Air) {
                    continue;
                }
                let deep: i32 = corners.iter().map(|h| (SEA * FINE - h).max(0)).sum();
                let deep = deep as f32 / (4 * FINE * METRE) as f32;
                let warm = self.sheet.climates[sample(x, z)].temperature;
                let code = [
                    (8.0 * deep.sqrt()).round().min(255.0) as u8,
                    (warm.clamp(0.0, 1.0) * 15.0).round() as u8 * 16,
                    0,
                ];
                block.push(Patch::surface(
                    [x, y, z],
                    3,
                    [Moved::new([0.0; 3]); 4],
                    code,
                ));
            }
            patch::merge(&mut block);
            seas.append(&mut block);
        }
        seas
    }

    /// The surface of lakes and rivers in a chunk, as [`Self::seas`] has that of the sea. It goes up and
    /// down with the water, and on under the banks.
    pub fn fresh(&self, bottom: i32, with: With) -> Vec<Patch> {
        let mut fresh = Vec::new();
        if self.sheet.climates.iter().all(|c| c.fresh.is_none()) {
            return fresh;
        }
        let cells = CHUNK_CELLS as i32;
        let blocks = (0..cells)
            .step_by(WIDEST)
            .flat_map(|z| (0..cells).step_by(WIDEST).map(move |x| [x, z]));
        for [left, back] in blocks {
            let mut block = Vec::new();
            let wide = WIDEST as i32;
            for (z, x) in (back..back + wide).flat_map(|z| (left..left + wide).map(move |x| (z, x)))
            {
                let Some(water) = self.fresh_at(x, z) else {
                    continue;
                };
                // In cells of the chunk.
                let up = |h: f32| {
                    let high = (SEA_METRES + f64::from(h)) * f64::from(METRE);
                    (high - f64::from(bottom)) / f64::from(self.step)
                };
                let climate = &self.sheet.climates[sample(x, z)];
                let (warm, foam) = (climate.temperature, climate.foam);
                let code = [
                    (8.0 * water.deep.sqrt()).round().min(255.0) as u8,
                    (warm.clamp(0.0, 1.0) * 15.0).round() as u8 * 16
                        + (foam.clamp(0.0, 1.0) * 15.0).round() as u8,
                    0,
                ];
                let ahead =
                    [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)].map(|(i, j)| self.ahead(i, j));
                for square in falling(water.corners.map(up), ahead) {
                    // The chunk that its lowest corner is in has it, at every LOD. Rounded first, a coarse
                    // chunk could show what a finer one above or below it shows too while the land loads.
                    let low = square.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                    if low <= 0.0 || low > f64::from(cells) {
                        continue;
                    }
                    let y = low.ceil() as i32 - 1;
                    let changed = with
                        .changes
                        .and_then(|c| c.at(self.place(bottom, [x, y, z]), self.step));
                    if changed.is_some_and(|c| c != Change::Air) {
                        continue;
                    }
                    // Water that hangs before the rock may be nearest to another cell.
                    let mean = |a: usize| square.iter().map(|p| p[a]).sum::<f64>() / 4.0 - 0.5;
                    let nearest = |v: i32, by: f64| (v + by.round() as i32).clamp(0, cells - 1);
                    let cell = [nearest(x, mean(0)), y, nearest(z, mean(2))];
                    // The patch goes around the other way than corners are counted.
                    let moved = [0, 2, 3, 1].map(|k: usize| {
                        let [u, high, v] = square[k];
                        let own = [cell[0] - x + (k as i32 & 1), cell[2] - z + (k as i32 >> 1)];
                        Moved::new([
                            u - f64::from(own[0]),
                            high - f64::from(y + 1),
                            v - f64::from(own[1]),
                        ])
                    });
                    block.push(Patch::surface(cell, 3, moved, code));
                }
            }
            patch::merge(&mut block);
            fresh.append(&mut block);
        }
        fresh
    }

    /// How far falling water hangs before its corner, in cells along x and z, or the rock, whose cells are
    /// as large, would show through it.
    fn ahead(&self, i: i32, j: i32) -> [f64; 2] {
        let high = |i, j| self.sheet.climates[sample(i, j)].fresh.map(f64::from);
        let Some(here) = high(i, j) else {
            return [0.0; 2];
        };
        let by = |a: Option<f64>, b: Option<f64>| {
            let run = 2.0 * f64::from(self.step) / f64::from(METRE);
            (a.unwrap_or(here) - b.unwrap_or(here)) / run
        };
        let down = [
            by(high(i - 1, j), high(i + 1, j)),
            by(high(i, j - 1), high(i, j + 1)),
        ];
        let steep = (down[0] * down[0] + down[1] * down[1]).sqrt();
        let far = 0.8 * ramp(steep, 0.8, 3.0);
        down.map(|v| v * far / steep.max(1.0))
    }

    /// The water of a lake or river over a square, if there is any.
    pub(crate) fn fresh_at(&self, i: i32, j: i32) -> Option<Fresh> {
        let square = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].map(|(i, j)| sample(i, j));
        let known = square.map(|n| self.sheet.climates[n].fresh);
        if known.iter().all(|h| h.is_none()) {
            return None;
        }
        let (mut sum, mut deep, mut wet) = (0.0, 0.0, 0.0);
        for (n, height) in square.into_iter().zip(known) {
            let ground = (self.heights[n] - SEA * FINE) as f32 / (METRE * FINE) as f32;
            if let Some(over) = height.map(|h| h - ground).filter(|d| *d > 0.0) {
                (sum, deep, wet) = (sum + ground + over, deep + over, wet + 1.0);
            }
        }
        if wet == 0.0 {
            return None;
        }
        let height = sum / wet;
        // Squares beside each other agree on their corners, also where the water falls.
        let corners = known.map(|h| h.unwrap_or(height));
        Some(Fresh {
            height,
            deep: deep / 4.0,
            corners,
        })
    }

    /// How high the water of a lake or river is at a place in finest cells, and the ground under it: in
    /// metres over the sea.
    pub fn fresh_over(&self, [x, z]: [i32; 2]) -> Option<[f64; 2]> {
        let [i, j] = [x - self.origin[0], z - self.origin[1]].map(|v| v.div_euclid(self.step));
        let water = self.fresh_at(i, j)?;
        let ground = self.corners(i, j).iter().sum::<i32>() / 4 - SEA * FINE;
        let ground = f64::from(ground) / f64::from(METRE * FINE);
        let height = f64::from(water.height);
        (ground < height).then_some([height, ground])
    }

    /// Is there water anywhere in the chunk or beside it?
    pub fn has_water(&self) -> bool {
        self.materials.contains(&WATER)
    }

    /// Is a cell at least partly under the surface of the ground?
    pub fn is_ground(&self, bottom: i32, [x, y, z]: [i32; 3]) -> bool {
        bottom + y * self.step < self.corners(x, z).iter().max().unwrap() / FINE
    }

    /// What the ground is made of below its surface.
    fn rock(&self, i: i32, j: i32) -> u16 {
        match &self.sheet.climates[sample(i, j)] {
            c if c.volcano > 0.5 => BASALT,
            c if c.mesa > 0.5 => REDROCK,
            c if c.dunes > 0.5 => SAND,
            _ => STONE,
        }
    }

    /// Give the mesher the cells around the chunk.
    pub fn margin(&self, ground: &mut Ground, bottom: i32, with: With, mesher: &mut Mesher) {
        let end = CHUNK_CELLS as i32;
        let inside = 0..end;
        let whole = end + 2 * MARGIN;
        let touched = self.is_touched(bottom, [-MARGIN; 3], whole, with);
        for z in -MARGIN..end + MARGIN {
            for x in -MARGIN..end + MARGIN {
                let within = inside.contains(&x) && inside.contains(&z);
                for y in -MARGIN..end + MARGIN {
                    if within && inside.contains(&y) {
                        continue;
                    }
                    let link = self.filled_cell(ground, bottom, with, [x, y, z]);
                    if link == Link::EMPTY {
                        let one = self.profiles().is_none() && self.inlay.is_none() && !touched;
                        if one && with.wood.is_none_or(|w| y >= w.top()) {
                            break;
                        }
                        continue;
                    }
                    mesher.put(&ground.tree, link, [x, y, z], 1);
                }
            }
        }
    }

    /// What a cut through the ground shows in a cell, in cells from the chunk's corner:
    /// layers under the surface, `soil` thick in finest cells.
    pub fn layer(&self, bottom: i32, [x, y, z]: [i32; 3], soil: i32) -> u16 {
        let [x, z] = known([x, z]);
        let (at, middle) = (sample(x, z), bottom + y * self.step + self.step / 2);
        let material = self.materials[at];
        let depth = self.corners(x, z).iter().min().unwrap() / FINE - middle;
        if matches!(material, WATER | ICE) {
            let bed = SEA + (self.sheet.climates[at].above.min(0.0) * METRE as f32) as i32;
            return if middle > bed { material } else { STONE };
        }
        if depth < self.step {
            material
        } else if depth < soil && material != REDROCK && material != BASALT {
            DIRT
        } else {
            self.rock(x, z)
        }
    }

    /// Material of a surface square.
    fn find_material(&self, i: i32, j: i32) -> u16 {
        let corners = self.corners(i, j);
        let climate = &self.sheet.climates[sample(i, j)];
        // Borders between materials fray.
        // Halving keeps the world as it was when cells ended at 1/4 metre.
        let column = (self.origin[0] ^ self.origin[1]) / 2;
        let fray = (hash(j * (CHUNK_CELLS as i32 + 1) + i, column, 11) >> 24) as f32 / 255.0;
        let warmth = climate.warmth() + 0.012 * (fray - 0.5);
        // Not by the rounded heights: far away, low land is at sea level there.
        let [right, below] = [i, j].map(|v| (v + 1).min(CHUNK_CELLS as i32 + MARGIN));
        let around = [(i, j), (right, j), (i, below), (right, below)];
        if around
            .iter()
            .all(|&(i, j)| self.sheet.climates[sample(i, j)].above <= 0.0)
        {
            return if warmth < 0.14 { ICE } else { WATER };
        }
        let slope = self.slope(corners);
        // The bed of a lake or river and its shore.
        if climate.fresh.is_some_and(|h| climate.above < h + 0.35) && !climate.lava {
            return self.shore(i, j).0;
        }
        if climate.prop.is_some_and(|p| p > climate.above - 0.1) {
            return DIRT;
        }
        if climate.boulder.is_some_and(|b| b > 0.1) {
            return self.rock(i, j);
        }
        let share = |weight: f32| weight > 0.35 + 0.3 * fray;
        match climate.cover {
            Cover::Real(n) => return real::class_of(n).material,
            Cover::Road => return ASPHALT,
            Cover::Line => return MARKING,
            Cover::Paving => return PAVING,
            Cover::Track => return DIRT,
            // Greener than what is around the city, if that is sand.
            Cover::Yard | Cover::Park if warmth >= 0.17 => return GRASS,
            _ => {}
        }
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

/// One of the 27 cells around a cell, which is number 13: x goes first, then z and y.
fn beside(cell: [i32; 3], n: usize) -> [i32; 3] {
    let by = [n % 3, n / 9, n / 3 % 3];
    [0, 1, 2].map(|a| cell[a] + by[a] as i32 - 1)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falling_water_is_whole_and_in_parts_that_a_patch_can_be() {
        for corners in [
            [0.3, 0.3, 0.3, 0.3],
            [9.0, 8.5, 1.0, 0.2],
            [4.0, 0.0, 20.0, 3.0],
            [30.0, 30.0, 0.0, 0.0],
        ] {
            let parts = falling(corners, [[0.0; 2]; 4]);
            assert_eq!(parts.len() == 1, corners[0] == 0.3);
            for part in &parts {
                let high = part.map(|p| p[1]);
                let most = high.into_iter().fold(f64::NEG_INFINITY, f64::max);
                let least = high.into_iter().fold(f64::INFINITY, f64::min);
                assert!(most - least <= 1.0 + 1e-9, "{corners:?}: {part:?}");
            }
            // Along each side they are on the straight line that the next square has there, too.
            let [a, b, c, d] = corners;
            for [x, y, z] in parts.into_iter().flatten() {
                let sides = [
                    (x, 0.0, z, a, c),
                    (x, 1.0, z, b, d),
                    (z, 0.0, x, a, b),
                    (z, 1.0, x, c, d),
                ];
                for (at, side, along, from, to) in sides {
                    if at == side {
                        let line = from * (1.0 - along) + to * along;
                        assert!((y - line).abs() < 1e-9, "{corners:?}: {y} for {line}");
                    }
                }
            }
        }
    }
}
