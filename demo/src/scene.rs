//! Example worlds. Only +, -, *, / and sqrt are used, so that native and wasm
//! builds produce identical trees.

use std::sync::Arc;

use atom::{Cell, CellRef, Model, Payload, PolygonModel, Pool, Symmetry, Transform};

pub const STONE: u16 = 1;
pub const DIRT: u16 = 2;
pub const GRASS: u16 = 3;
pub const SAND: u16 = 4;
pub const SNOW: u16 = 5;
pub const WATER: u16 = 6;
pub const ICE: u16 = 7;
pub const REDROCK: u16 = 8;
pub const BASALT: u16 = 9;
pub const LAVA: u16 = 10;

/// Demo material table, indexed by voxel material. Entry 0 colours models.
pub const PALETTE: [[u8; 3]; 11] = [
    [226, 170, 62],
    [122, 124, 130],
    [118, 84, 54],
    [88, 152, 70],
    [206, 190, 138],
    [236, 240, 246],
    [52, 104, 158],
    [186, 214, 230],
    [172, 92, 56],
    [66, 60, 62],
    [255, 116, 32],
];

/// Merged stand-ins larger than this are dropped instead of drawn.
const MAX_STAND_IN_TRIANGLES: usize = 1024;
/// A tree cell is this many levels coarser than the finest voxels.
const TREE_LEVELS: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Terrain,
    Sierpinski,
    World,
    /// Streamed by [`crate::world`] instead of built whole.
    Huge,
}

impl Scene {
    pub const ALL: [Scene; 4] = [Scene::Terrain, Scene::Sierpinski, Scene::World, Scene::Huge];

    pub fn name(self) -> &'static str {
        match self {
            Scene::Terrain => "terrain",
            Scene::Sierpinski => "sierpinski",
            Scene::World => "world",
            Scene::Huge => "huge",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Build with the finest cells at `depth`. Huge starts as a bare root.
    pub fn build(self, depth: u8) -> Cell {
        let share = |cell| Pool::new(Symmetry::Upright, Symmetry::Upright).share(&cell);
        match self {
            Scene::Terrain => share(Terrain::new(depth, 7, false).build()),
            Scene::World => share(Terrain::new(depth, 7, true).build()),
            Scene::Sierpinski => sierpinski(depth),
            Scene::Huge => Cell::default(),
        }
    }
}

/// Octants 0, 3, 5 and 6 hold the corners of a regular tetrahedron inscribed in
/// the cube, and also its four half-size copies: the shape is octree-recursive.
pub const TETRA: [u8; 4] = [0, 3, 5, 6];

/// Generator of the recursive tetrahedron, in models that stand in for it.
pub const TREE_GENERATOR: &str = "sierpinski";

/// Recursions shown by the stand-in of a node that would recurse further.
pub const FORM_LEVELS: u8 = 2;

/// The recursive tetrahedron cut off after `levels` splits, as one model.
pub fn tetrahedron(levels: u8) -> PolygonModel {
    fn split(origin: [u32; 3], size: u32, scale: u32, triangles: &mut Vec<[[u16; 3]; 3]>) {
        let corner = |o: u8, size: u32| [0, 1, 2].map(|a| origin[a] + (o as u32 >> a & 1) * size);
        if size == 1 {
            let [a, b, c, d] =
                TETRA.map(|o| corner(o, 1).map(|v| (v * PolygonModel::SIZE as u32 / scale) as u16));
            triangles.extend([[a, b, c], [a, d, b], [a, c, d], [b, d, c]]);
        } else {
            for o in TETRA {
                split(corner(o, size / 2), size / 2, scale, triangles);
            }
        }
    }
    let mut triangles = Vec::new();
    split([0; 3], 1 << levels, 1 << levels, &mut triangles);
    PolygonModel {
        triangles,
        filled_sides: 0,
        generator: Some(TREE_GENERATOR.into()),
    }
}

/// Stand-ins for nodes with 0, 1 and at least 2 splits to go.
pub struct Forms([Arc<PolygonModel>; FORM_LEVELS as usize + 1]);

impl Default for Forms {
    fn default() -> Self {
        Self(std::array::from_fn(|levels| {
            Arc::new(tetrahedron(levels as u8))
        }))
    }
}

impl Forms {
    pub fn payload(&self, levels: u8) -> Payload {
        let shape = self.0[levels.min(FORM_LEVELS) as usize].clone();
        Payload::Model(Model::new(shape, 0))
    }
}

/// Recursive polygon model, `levels` splits deep. Its four parts are one shared
/// cell, so every level is stored once.
pub fn sierpinski(levels: u8) -> Cell {
    let forms = Forms::default();
    let mut cell = Cell::new(forms.payload(0));
    for level in 1..=levels {
        let children = std::array::from_fn(|i| {
            if TETRA.contains(&(i as u8)) {
                cell.clone()
            } else {
                Cell::default()
            }
        });
        cell = Cell::with_children(forms.payload(level), children);
    }
    cell
}

fn hash(x: i64, z: i64, seed: u64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ seed.wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

fn noise(x: f64, z: f64, seed: u64) -> f64 {
    let (xi, zi) = (x as i64, z as i64);
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v) = (smooth(x - xi as f64), smooth(z - zi as f64));
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    lerp(
        lerp(hash(xi, zi, seed), hash(xi + 1, zi, seed), u),
        lerp(hash(xi, zi + 1, seed), hash(xi + 1, zi + 1, seed), u),
        v,
    )
}

/// Heightmap terrain with y up: grass on dirt on stone.
struct Terrain {
    depth: u8,
    /// `mips[k]` holds (min, max) heights per square of 2^k columns.
    mips: Vec<Vec<(u32, u32)>>,
    /// Coordinates of tree cells at `depth - TREE_LEVELS`.
    trees: Vec<[u32; 3]>,
}

impl Terrain {
    fn new(depth: u8, seed: u64, with_trees: bool) -> Self {
        let n = 1u32 << depth;
        let mut heights: Vec<u32> = (0..n * n)
            .map(|i| {
                let (x, z) = ((i % n) as f64 / n as f64, (i / n) as f64 / n as f64);
                let (mut v, mut amp, mut freq) = (0.0, 0.5, 3.0);
                for octave in 0..6 {
                    v += amp * noise(x * freq, z * freq, seed + octave);
                    amp *= 0.5;
                    freq *= 2.0;
                }
                (n as f64 * (0.1 + 0.6 * v)) as u32
            })
            .collect();

        let mut trees = Vec::new();
        if with_trees && depth > TREE_LEVELS {
            let size = 1u32 << TREE_LEVELS;
            for tz in 0..n / size {
                for tx in 0..n / size {
                    if hash(tx as i64, tz as i64, seed + 99) > 0.12 {
                        continue;
                    }
                    // Level the ground so that the tree cell stands on it.
                    let columns = (0..size * size)
                        .map(|i| ((tz * size + i / size) * n + tx * size + i % size) as usize);
                    let sum: u32 = columns.clone().map(|i| heights[i]).sum();
                    let ty = (sum / (size * size) + size / 2) / size;
                    columns.for_each(|i| heights[i] = ty * size);
                    trees.push([tx, ty, tz]);
                }
            }
        }

        let mut mips = vec![heights.into_iter().map(|h| (h, h)).collect::<Vec<_>>()];
        for k in 1..=depth {
            let w = (n >> k) as usize;
            let fine = &mips[k as usize - 1];
            let coarse = (0..w * w)
                .map(|i| {
                    let at = (i / w * 2) * (w * 2) + i % w * 2;
                    [at, at + 1, at + w * 2, at + w * 2 + 1]
                        .map(|j| fine[j])
                        .into_iter()
                        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                        .unwrap()
                })
                .collect();
            mips.push(coarse);
        }
        Self { depth, mips, trees }
    }

    fn build(&self) -> Cell {
        self.cell([0; 3], 0)
    }

    fn cell(&self, coord: [u32; 3], lod: u8) -> Cell {
        let k = self.depth - lod;
        if k == TREE_LEVELS && self.trees.contains(&coord) {
            return sierpinski(TREE_LEVELS);
        }
        let (lo, hi) = self.mips[k as usize][((coord[2] << lod) + coord[0]) as usize];
        let (bottom, top) = (coord[1] << k, (coord[1] + 1) << k);
        // Trees stand on the ground, so space this far up is surely empty.
        if bottom >= hi + (1 << TREE_LEVELS) || (bottom >= hi && self.trees.is_empty()) {
            return Cell::default();
        }
        if top + 4 <= lo {
            return Cell::new(Payload::Voxel(STONE));
        }
        if k == 0 {
            return Cell::new(match bottom {
                y if y >= hi => Payload::Empty,
                y if y + 1 == hi => Payload::Voxel(GRASS),
                y if y + 4 >= hi => Payload::Voxel(DIRT),
                _ => Payload::Voxel(STONE),
            });
        }
        join(std::array::from_fn(|i| {
            self.cell(
                [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1)),
                lod + 1,
            )
        }))
    }
}

/// Parent of eight finished cells: a leaf if they are the same leaf, otherwise
/// a branch whose payload is the coarse version of theirs.
fn join(children: [Cell; 8]) -> Cell {
    let first = &children[0];
    if !matches!(first.payload, Payload::Model(_))
        && children
            .iter()
            .all(|c| c.children().is_none() && c.payload == first.payload)
    {
        return first.clone();
    }
    Cell::with_children(coarse(&children), children)
}

/// Mostly solid cells become a voxel with their surface material. Otherwise the
/// children's models merge into one stand-in at half scale.
fn coarse(children: &[Cell; 8]) -> Payload {
    let material = |i: usize| match children[i].payload {
        Payload::Voxel(m) => Some(m),
        _ => None,
    };
    if (0..8).filter_map(material).count() >= 4 {
        // Most common top material of the four columns, so grass stays on top.
        let tops = [0, 1, 4, 5].map(|i| material(i | 2).or(material(i)));
        let votes = |m: u16| tops.iter().filter(|t| **t == Some(m)).count();
        let top = tops.into_iter().flatten().max_by_key(|&m| (votes(m), m));
        return Payload::Voxel(top.unwrap());
    }
    let mut triangles = Vec::new();
    for (i, child) in children.iter().enumerate() {
        if let Payload::Model(model) = &child.payload {
            triangles.extend(model.triangles(Transform::IDENTITY).map(|t| {
                t.map(|v| {
                    [0, 1, 2].map(|a| {
                        let high = (i >> a & 1) as u32 * PolygonModel::SIZE as u32;
                        ((v[a] as u32 + high) / 2) as u16
                    })
                })
            }));
        }
    }
    if triangles.is_empty() || triangles.len() > MAX_STAND_IN_TRIANGLES {
        return Payload::Empty;
    }
    let shape = PolygonModel {
        triangles,
        ..Default::default()
    };
    Payload::Model(Model::new(Arc::new(shape), 0))
}

/// Number of cells in the tree, shared ones each time they appear.
pub fn count(cell: &Cell) -> usize {
    fn visit(cell: CellRef) -> usize {
        1 + cell
            .children()
            .map_or(0, |c| c.into_iter().map(visit).sum())
    }
    visit(cell.view())
}
