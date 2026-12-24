//! Example worlds. Only +, -, *, / and sqrt are used, so that native and wasm
//! builds produce identical trees.

use std::collections::HashSet;

use atom::{Address, Link, Octree, Part, Paste, Plane, Symmetry, Transform};
use glam::Vec3;

use crate::camera::Camera;

pub const GOLD: u16 = 0;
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
/// Of trees, which have their own colours.
pub const WOOD: u16 = 11;
pub const LEAVES: u16 = 12;
pub const BOULDER: u16 = 13;
/// Of things.
pub const PLANKS: u16 = 14;
pub const IRON: u16 = 15;
pub const RUBBER: u16 = 16;
pub const PAINT: u16 = 17;

/// How a material behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Stops things.
    Solid,
    /// Things sink into it and are slowed.
    Liquid,
    /// Only looks: things go through.
    Passable,
}

/// Lava is still as hard as rock, as nothing says how deep it is.
pub fn state(material: u16) -> State {
    match material {
        WATER => State::Liquid,
        LEAVES => State::Passable,
        _ => State::Solid,
    }
}

/// Kilograms per cubic metre. Things are light, as if partly hollow, so that one can push
/// them.
pub fn density(material: u16) -> f32 {
    match material {
        WOOD | PLANKS => 400.0,
        IRON => 1200.0,
        RUBBER | PAINT => 150.0,
        SNOW => 300.0,
        WATER | ICE => 1000.0,
        LEAVES => 50.0,
        DIRT | GRASS | SAND => 1600.0,
        GOLD => 19300.0,
        _ => 2600.0,
    }
}

/// Demo material table.
pub const PALETTE: [[u8; 3]; 18] = [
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
    [104, 80, 58],
    [88, 138, 54],
    [128, 128, 128],
    [184, 142, 90],
    [74, 78, 86],
    [204, 74, 56],
    [238, 228, 204],
];

/// A tree cell is this many levels coarser than the finest voxels.
const TREE_LEVELS: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Terrain,
    Sierpinski,
    World,
    Shapes,
    /// Streamed by [`crate::world`] instead of built whole.
    Huge,
    /// One grown form, by [`crate::grow::local`].
    Form,
    /// Only for the testbed.
    Placed,
}

impl Scene {
    pub const ALL: [Scene; 6] = [
        Scene::Terrain,
        Scene::Sierpinski,
        Scene::World,
        Scene::Shapes,
        Scene::Huge,
        Scene::Form,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Scene::Terrain => "terrain",
            Scene::Sierpinski => "sierpinski",
            Scene::World => "world",
            Scene::Shapes => "shapes",
            Scene::Huge => "huge",
            Scene::Form => "form",
            Scene::Placed => "placed",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([Self::Placed])
            .find(|s| s.name() == name)
    }

    /// Where the orbiting camera starts.
    pub fn camera(self) -> Camera {
        match self {
            Scene::Form => Camera {
                target: Vec3::new(0.5, 0.45, 0.5),
                pitch: 0.25,
                distance: 1.9,
                ..Camera::default()
            },
            _ => Camera::default(),
        }
    }

    /// Build with the finest cells of the terrain at `depth`; slopes and
    /// fractals have no end. Huge and form are made elsewhere.
    pub fn build(self, depth: u8) -> (Octree, Link) {
        let mut tree = Octree::new(Symmetry::Upright);
        let root = match self {
            Scene::Terrain => Terrain::new(depth, 7, false).build(&mut tree),
            Scene::World => Terrain::new(depth, 7, true).build(&mut tree),
            Scene::Sierpinski => sierpinski(&mut tree),
            Scene::Shapes => shapes(&mut tree),
            Scene::Huge | Scene::Form => Link::EMPTY,
            Scene::Placed => placed(&mut tree, depth),
        };
        (tree, root)
    }
}

/// Octants 0, 3, 5 and 6 hold the corners of a regular tetrahedron inscribed in
/// the cube, and also its four half-size copies.
pub const TETRA: [u8; 4] = [0, 3, 5, 6];

/// The Sierpinski tetrahedron: one node with itself in four of its octants.
pub fn sierpinski(tree: &mut Octree) -> Link {
    let children = std::array::from_fn(|i| {
        if TETRA.contains(&(i as u8)) {
            Part::New(0, Transform::IDENTITY)
        } else {
            Part::Known(Link::EMPTY)
        }
    });
    tree.define(&[children], GOLD).expect("only itself")[0]
}

/// One house at several sizes, off the grid of its own size, on a floor.
fn placed(tree: &mut Octree, depth: u8) -> Link {
    let roof = tree.convex(&[([1, 1, 0], 1), ([-1, 1, 0], 0)], REDROCK);
    let wall = tree.solid(SAND);
    let house = tree.branch([wall, wall, roof, roof, wall, wall, roof, roof]);
    let floor = tree.solid(GRASS);
    // 64 units wide.
    let mut root = tree
        .fill_box(Link::EMPTY, 6, [0; 3], [64, 9, 64], floor)
        .expect("small");
    for (size, at) in [
        (4, [5, 9, 11]),
        (4, [37, 9, 35]),
        (3, [27, 9, 9]),
        (3, [15, 9, 41]),
        (2, [41, 9, 17]),
        (2, [49, 9, 21]),
        (1, [31, 9, 27]),
    ] {
        let copied = tree.paste(root, 6, house, size, at, Paste::Replace);
        root = copied.expect("small");
    }
    tree.open(root, depth)
}

/// Slopes and solids with flat sides, each a few nodes that contain themselves.
fn shapes(tree: &mut Octree) -> Link {
    let steep = ([1, 1, 0], 1);
    let gentle = ([1, 2, 0], 2);
    let skew = ([2, 3, 1], 3);
    // Around the middle of the bottom, and around the middle.
    let pyramid = [
        ([2, 1, 0], 2),
        ([-2, 1, 0], 0),
        ([0, 1, 2], 2),
        ([0, 1, -2], 0),
    ];
    let octahedron: Vec<Plane> = (0..8)
        .map(|i| {
            let n = [0, 1, 2].map(|a| if i >> a & 1 == 1 { 2 } else { -2 });
            (n, 1 + n.iter().sum::<i32>() / 2)
        })
        .collect();
    let house = [([1, 1, 0], 1), ([-1, 1, 0], 0)];
    let objects = [
        ([0, 0], tree.convex(&[steep], REDROCK)),
        ([2, 0], tree.convex(&[gentle], GRASS)),
        ([4, 0], tree.convex(&[skew], STONE)),
        ([6, 0], tree.convex(&pyramid, SAND)),
        ([0, 3], tree.convex(&octahedron, ICE)),
        ([2, 3], sierpinski(tree)),
        // A quarter turn and a flip of the first one.
        ([6, 3], {
            let slope = tree.convex(&[steep], REDROCK);
            let turn = Transform::new([2, 1, 0], [false, false, true]).expect("a permutation");
            tree.turned(slope, turn)
        }),
    ];
    let mut root = Link::EMPTY;
    let mut put = |tree: &mut Octree, place: [u64; 3], lod: u8, node: Link| {
        let address = Address::from_grid(place, lod).expect("inside the root");
        root = tree.set(root, &address, node);
    };
    let ground = tree.solid(DIRT);
    for i in 0..64 {
        put(tree, [i % 8, 0, i / 8], 3, ground);
    }
    for ([x, z], node) in objects {
        put(tree, [x, 1, z], 3, node);
    }
    // A house: plain voxels below a roof.
    let wall = tree.solid(STONE);
    let roof = tree.convex(&house, LAVA);
    for i in 0..8 {
        let [x, y, z] = [0, 1, 2].map(|a| i >> a & 1);
        put(tree, [8 + x, 2 + y, 12 + z], 4, wall);
    }
    put(tree, [4, 2, 6], 3, roof);
    // A cube standing on its own, and one voxel dug out of the ground.
    put(tree, [1, 2, 13], 4, wall);
    put(tree, [13, 1, 13], 4, Link::EMPTY);
    root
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

/// A heightmap with y up: grass on dirt on stone.
struct Terrain {
    depth: u8,
    /// Heights in finest cells, at their corners.
    heights: Vec<f64>,
    /// `mips[k]` holds (min, max) heights per square of 2^k columns.
    mips: Vec<Vec<(f64, f64)>>,
    /// Coordinates of tree cells at `depth - TREE_LEVELS`.
    trees: HashSet<[u32; 3]>,
}

impl Terrain {
    fn new(depth: u8, seed: u64, with_trees: bool) -> Self {
        let n = 1u32 << depth;
        let row = n + 1;
        let mut heights: Vec<f64> = (0..row * row)
            .map(|i| {
                let (x, z) = ((i % row) as f64 / n as f64, (i / row) as f64 / n as f64);
                let (mut v, mut amp, mut freq) = (0.0, 0.5, 3.0);
                for octave in 0..6 {
                    v += amp * noise(x * freq, z * freq, seed + octave);
                    amp *= 0.5;
                    freq *= 2.0;
                }
                n as f64 * (0.1 + 0.6 * v)
            })
            .collect();

        let mut trees = HashSet::new();
        if with_trees && depth > TREE_LEVELS {
            let size = 1u32 << TREE_LEVELS;
            for (tx, tz) in (0..n / size).flat_map(|z| (0..n / size).map(move |x| (x, z))) {
                if hash(tx as i64, tz as i64, seed + 99) > 0.12 {
                    continue;
                }
                // Level the ground so that the tree cell stands on it.
                let corners = (0..(size + 1) * (size + 1)).map(|i| {
                    ((tz * size + i / (size + 1)) * row + tx * size + i % (size + 1)) as usize
                });
                let sum: f64 = corners.clone().map(|i| heights[i]).sum();
                let ty = (sum / ((size + 1) * (size + 1)) as f64 / size as f64 + 0.5) as u32;
                corners.for_each(|i| heights[i] = (ty * size) as f64);
                trees.insert([tx, ty, tz]);
            }
        }

        let span = |parts: [(f64, f64); 4]| {
            let join = |a: (f64, f64), b: (f64, f64)| (a.0.min(b.0), a.1.max(b.1));
            parts.into_iter().reduce(join).expect("four")
        };
        let finest = (0..n * n)
            .map(|i| {
                let at = (i / n * row + i % n) as usize;
                let row = row as usize;
                span([at, at + 1, at + row, at + row + 1].map(|i| (heights[i], heights[i])))
            })
            .collect::<Vec<_>>();
        let mut mips = vec![finest];
        for k in 1..=depth {
            let w = (n >> k) as usize;
            let fine = &mips[k as usize - 1];
            let coarse = (0..w * w)
                .map(|i| {
                    let at = (i / w * 2) * (w * 2) + i % w * 2;
                    span([at, at + 1, at + w * 2, at + w * 2 + 1].map(|j| fine[j]))
                })
                .collect();
            mips.push(coarse);
        }
        Self {
            depth,
            heights,
            mips,
            trees,
        }
    }

    fn build(&self, tree: &mut Octree) -> Link {
        self.cell(tree, [0; 3], 0)
    }

    fn cell(&self, tree: &mut Octree, coord: [u32; 3], lod: u8) -> Link {
        let k = self.depth - lod;
        if k == TREE_LEVELS && self.trees.contains(&coord) {
            return sierpinski(tree);
        }
        let (lo, hi) = self.mips[k as usize][((coord[2] << lod) + coord[0]) as usize];
        let [bottom, top] = [coord[1], coord[1] + 1].map(|y| (y << k) as f64);
        // Trees stand on the ground, so space this far up is surely empty.
        if bottom >= hi + (1 << TREE_LEVELS) as f64 || (bottom >= hi && self.trees.is_empty()) {
            return Link::EMPTY;
        }
        if top + 3.0 <= lo {
            return tree.solid(STONE);
        }
        if k == 0 {
            if bottom >= hi {
                return Link::EMPTY;
            }
            if top <= lo {
                return tree.solid(if top == lo { GRASS } else { DIRT });
            }
            // The plane closest to the four corners.
            let row = (1usize << self.depth) + 1;
            let at = coord[2] as usize * row + coord[0] as usize;
            let [a, b, c, d] = [at, at + 1, at + row, at + row + 1].map(|i| self.heights[i]);
            let normal = [(a + c - b - d) / 2.0, 1.0, (a + b - c - d) / 2.0];
            let middle = (a + b + c + d) / 4.0 - bottom;
            return tree.plane([0.5, middle, 0.5], normal, GRASS);
        }
        let children = std::array::from_fn(|i| {
            let child = [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1));
            self.cell(tree, child, lod + 1)
        });
        tree.branch(children)
    }
}
