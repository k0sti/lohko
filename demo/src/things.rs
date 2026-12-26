//! Things made of cells, each in a small octree of its own: how they look, and what they
//! are to physics. Cells here have the materials of the ground.

use std::rc::Rc;

use glam::Vec3;
use lohko::{Link, Octree, Symmetry};
use lohko_physics::{Piece, Shape, Weight};
use lohko_render::{
    contour,
    mesh::{Mesh, Vertex, View},
    models::Library,
};

use crate::scene::{IRON, PAINT, PALETTE, PLANKS, RUBBER, State, WOOD, density, state};

/// Levels from the root of a thing, which is a metre wide, to its finest cells.
const LEVELS: u8 = 4;
/// Cells per side of the root.
const CELLS: i32 = 1 << LEVELS;

pub struct Thing {
    pub tree: Octree,
    /// A cube around the thing's middle.
    pub root: Link,
    /// Side of the root in metres.
    pub size: f32,
    /// Levels down to its finest cells.
    pub levels: u8,
}

/// What is solid in a thing's cell.
struct Cell {
    at: [i32; 3],
    /// Share of it that is full.
    fill: f32,
    material: u16,
}

/// A form by how deep a place is in it, in metres from its middle, and by its material.
/// Places outside have depths under 0.
struct Form {
    depth: fn(Vec3, [f32; 3]) -> f32,
    material: fn(Vec3, [f32; 3]) -> u16,
}

/// Its numbers are half of the sides.
const CRATE: Form = Form {
    depth: |p, half| (Vec3::from_array(half) - p.abs()).min_element(),
    // Boards in a frame.
    material: |p, half| {
        let edge = Vec3::from_array(half) - p.abs();
        let near = edge.to_array().iter().filter(|e| **e < 0.125).count();
        if near > 1 { WOOD } else { PLANKS }
    },
};

/// The first number is the radius.
const BALL: Form = Form {
    depth: |p, [radius, ..]| radius - p.length(),
    // A band shows how it turns.
    material: |p, _| if p.y.abs() < 0.07 { PAINT } else { RUBBER },
};

/// Half of the height, the radius in the middle, and how much less it is at the ends.
const BARREL: Form = Form {
    depth: |p, [half, radius, less]| {
        let up = p.y / half;
        let round = radius - less * up * up - (p.x * p.x + p.z * p.z).sqrt();
        round.min(half - p.y.abs())
    },
    material: |p, [half, ..]| {
        let hoop = (p.y.abs() / half - 0.6).abs() * half;
        if hoop < 0.04 { IRON } else { PLANKS }
    },
};

/// Crates, balls and barrels, of two sizes each.
const FORMS: [(Form, [f32; 3]); KINDS] = [
    (CRATE, [0.375, 0.375, 0.375]),
    (BALL, [0.34, 0.0, 0.0]),
    (BARREL, [0.4375, 0.32, 0.06]),
    (CRATE, [0.4375, 0.25, 0.3125]),
    (BALL, [0.27, 0.0, 0.0]),
    (BARREL, [0.375, 0.27, 0.05]),
];
pub const KINDS: usize = 6;

impl Thing {
    /// One of the [`KINDS`].
    pub fn new(kind: usize) -> Self {
        let (form, numbers) = &FORMS[kind];
        Self::made(
            |p| (form.depth)(p, *numbers),
            |p| (form.material)(p, *numbers),
        )
    }

    /// A thing a metre wide at most. Depths need only be right near the surface.
    pub fn made(depth: impl Fn(Vec3) -> f32, material: impl Fn(Vec3) -> u16) -> Self {
        let mut tree = Octree::new(Symmetry::None);
        let step = 1.0 / CELLS as f32;
        let place = |p: Vec3| p * step - 0.5;
        let mut cell = |tree: &mut Octree, at: [i32; 3]| {
            let low = Vec3::from_array(at.map(|v| v as f32));
            let depths: [f32; 8] = std::array::from_fn(|i| {
                let by = [0, 1, 2].map(|a| (i >> a & 1) as f32);
                depth(place(low + Vec3::from_array(by))) / step
            });
            let material = material(place(low + 0.5));
            if depths.iter().all(|d| *d <= 0.0) {
                return Link::EMPTY;
            }
            if depths.iter().all(|d| *d >= 0.0) {
                return tree.solid(material);
            }
            // The plane nearest to the corners, which points outward.
            let mut out = [0.0f64; 3];
            for (i, depth) in depths.iter().enumerate() {
                for (a, out) in out.iter_mut().enumerate() {
                    *out -= if i >> a & 1 == 1 { *depth } else { -*depth } as f64 / 4.0;
                }
            }
            let square = out.iter().map(|v| v * v).sum::<f64>().max(1e-9);
            let middle = depths.iter().sum::<f32>() as f64 / 8.0;
            tree.plane(out.map(|v| 0.5 + v * middle / square), out, material)
        };
        let root = branch(&mut tree, [0; 3], CELLS, &mut cell);
        Self {
            tree,
            root,
            size: 1.0,
            levels: LEVELS,
        }
    }

    /// Its surface, in the thing's root from 0 to 1.
    pub fn mesh(&self, smooth: f32) -> Mesh {
        let view = View {
            palette: &PALETTE,
            eye: Vec3::ZERO,
            max_lod: self.levels,
            detail: 0.0,
            tint_lod: false,
            outlines: false,
            smooth,
        };
        contour::build(&self.tree, self.root, &view)
    }

    /// What stops others.
    fn cells(&self) -> Vec<Cell> {
        let mut cells = Vec::new();
        self.gather(self.root, [0; 3], 1 << self.levels, &mut cells);
        cells
    }

    fn gather(&self, link: Link, at: [i32; 3], size: i32, into: &mut Vec<Cell>) {
        if link == Link::EMPTY {
            return;
        }
        let half = size / 2;
        if size > 1
            && let Some(children) = self.tree.children(link)
        {
            for (i, child) in children.into_iter().enumerate() {
                let at = [0, 1, 2].map(|a| at[a] + (i as i32 >> a & 1) * half);
                self.gather(child, at, half, into);
            }
            return;
        }
        let Some(material) = self.tree.material(link) else {
            return;
        };
        if state(material) != State::Solid {
            return;
        }
        let fill = self.tree.surface(link).map_or(1.0, |s| s.fill() as f32);
        for n in 0..size * size * size {
            let by = [n % size, n / size % size, n / size / size];
            into.push(Cell {
                at: [0, 1, 2].map(|a| at[a] + by[a]),
                fill,
                material,
            });
        }
    }

    /// Its pieces and weight. None if nothing in it is solid.
    pub fn shape(&self) -> Option<Shape> {
        Shape::new(&self.pieces(), self.weight())
    }

    /// Without hollows: all of it if it has none, or else boxes.
    pub fn pieces(&self) -> Vec<Piece> {
        let wide = 1 << self.levels;
        let step = self.size / wide as f32;
        let boxes = boxes(&self.cells(), wide);
        let as_pieces = || {
            let place = |p: [i32; 3]| p.map(|v| v as f32 * step - self.size / 2.0);
            let piece = |[low, high]: &[[i32; 3]; 2]| Piece::Box(place(*low), place(*high));
            boxes.iter().map(piece).collect()
        };
        if boxes.len() < 2 {
            return as_pieces();
        }
        // Smooth and round, if it has no hollows deeper than half a cell.
        let mesh = self.mesh(1.0);
        if let Some(radius) = round(&mesh, 0.2 / wide as f32) {
            return vec![Piece::Ball(radius * self.size)];
        }
        match hull(&mesh, 1.0 / wide as f32) {
            Some(points) => {
                let place = |p: Vec3| ((p - 0.5) * self.size).to_array();
                vec![Piece::Hull(points.into_iter().map(place).collect())]
            }
            None => as_pieces(),
        }
    }

    pub fn weight(&self) -> Weight {
        let cells = self.cells();
        let step = self.size / (1 << self.levels) as f32;
        let mass = |c: &Cell| c.fill * density(c.material) * step * step * step;
        let place =
            |c: &Cell| (Vec3::from_array(c.at.map(|v| v as f32)) + 0.5) * step - self.size / 2.0;
        let all: f32 = cells.iter().map(mass).sum();
        let sum: Vec3 = cells.iter().map(|c| place(c) * mass(c)).sum();
        let centre = sum / all.max(1e-6);
        let mut inertia = [[0.0; 3]; 3];
        for cell in &cells {
            let (m, by) = (mass(cell), place(cell) - centre);
            // Of a cube around its own middle, and as far off as it is.
            let round = m * (step * step / 6.0 + by.length_squared());
            for a in 0..3 {
                inertia[a][a] += round;
                for b in 0..3 {
                    inertia[a][b] -= m * by[a] * by[b];
                }
            }
        }
        Weight {
            mass: all,
            centre: centre.to_array(),
            inertia,
        }
    }
}

fn branch(
    tree: &mut Octree,
    at: [i32; 3],
    size: i32,
    cell: &mut impl FnMut(&mut Octree, [i32; 3]) -> Link,
) -> Link {
    if size == 1 {
        return cell(tree, at);
    }
    let half = size / 2;
    let parts = std::array::from_fn(|i| {
        let at = [0, 1, 2].map(|a| at[a] + (i as i32 >> a & 1) * half);
        branch(tree, at, half, cell)
    });
    tree.branch(parts)
}

/// Cells that are at least half full, as few boxes from low to high corners: each grows
/// from the first cell left along x, then z, then y.
fn boxes(cells: &[Cell], wide: i32) -> Vec<[[i32; 3]; 2]> {
    let index = |[x, y, z]: [i32; 3]| ((y * wide + z) * wide + x) as usize;
    let mut left = vec![false; (wide * wide * wide) as usize];
    for cell in cells.iter().filter(|c| c.fill >= 0.5) {
        left[index(cell.at)] = true;
    }
    let mut found = Vec::new();
    for n in 0..wide * wide * wide {
        if !left[n as usize] {
            continue;
        }
        let low = [n % wide, n / wide / wide, n / wide % wide];
        let mut high = low.map(|v| v + 1);
        let within = |low: [i32; 3], high: [i32; 3]| {
            (low[1]..high[1]).flat_map(move |y| {
                (low[2]..high[2]).flat_map(move |z| (low[0]..high[0]).map(move |x| [x, y, z]))
            })
        };
        for axis in [0, 2, 1] {
            while high[axis] < wide {
                let (mut from, mut to) = (low, high);
                (from[axis], to[axis]) = (high[axis], high[axis] + 1);
                if !within(from, to).all(|c| left[index(c)]) {
                    break;
                }
                high[axis] += 1;
            }
        }
        within(low, high).for_each(|c| left[index(c)] = false);
        found.push([low, high]);
    }
    found
}

/// The radius of a surface around the middle that differs by less than `off`.
fn round(mesh: &Mesh, off: f32) -> Option<f32> {
    let far = |v: &Vertex| (Vec3::from_array(v.position) - 0.5).length();
    let far = || mesh.vertices.iter().map(far);
    let (low, high) = (far().fold(f32::MAX, f32::min), far().fold(0.0, f32::max));
    (high - low < off).then_some((low + high) / 2.0)
}

/// Directions along each side of a cube around a thing.
const AROUND: i32 = 5;

/// Corners of a surface that span nearly all of it, if none is more than half a cell in
/// front of any of its sides.
fn hull(mesh: &Mesh, cell: f32) -> Option<Vec<Vec3>> {
    let mut points: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    points.sort_by(|a, b| a.partial_cmp(b).expect("places are numbers"));
    points.dedup();
    let mut points: Vec<_> = points.into_iter().map(Vec3::from_array).collect();
    // Corners at the rim of a flat end are a little off it. That makes sides which are almost
    // level, and things that stand on those creep on for ever.
    let low = points.iter().copied().reduce(Vec3::min)?;
    let high = points.iter().copied().reduce(Vec3::max)?;
    for end in [low, high] {
        let level = (end / cell).round() * cell;
        for point in &mut points {
            for a in 0..3 {
                if (point[a] - level[a]).abs() < 0.3 * cell {
                    point[a] = level[a];
                }
            }
        }
    }
    let flat = mesh.indices.as_chunks::<3>().0.iter().all(|t| {
        let [a, b, c] = t.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
        let out = (b - a).cross(c - a).normalize_or_zero();
        points.iter().all(|p| out.dot(*p - a) <= 0.5 * cell)
    });
    // The farthest ones in directions all around do: with hundreds, contacts take long.
    let far = |out: Vec3| {
        let farther = |a: &Vec3, b: &Vec3| a.dot(out).total_cmp(&b.dot(out));
        points.iter().copied().max_by(farther)
    };
    let mut kept: Vec<Vec3> = Vec::new();
    for n in 0..AROUND * AROUND * AROUND {
        let last = AROUND - 1;
        let at = [n % AROUND, n / AROUND % AROUND, n / AROUND / AROUND];
        if at.iter().any(|v| *v == 0 || *v == last) {
            let point = far(Vec3::from_array(at.map(|v| (2 * v - last) as f32)))?;
            if !kept.contains(&point) {
                kept.push(point);
            }
        }
    }
    flat.then_some(kept)
}

/// All kinds, ready to be thrown.
pub struct Things {
    shapes: Vec<Rc<Shape>>,
}

impl Default for Things {
    fn default() -> Self {
        let shape = |kind| Thing::new(kind).shape().expect("they are solid");
        Self {
            shapes: (0..KINDS).map(|kind| Rc::new(shape(kind))).collect(),
        }
    }
}

impl Things {
    /// What is thrown, one after another: its kind and shape.
    pub fn nth(&self, n: usize) -> (usize, &Rc<Shape>) {
        (n % KINDS, &self.shapes[n % KINDS])
    }
}

/// How all kinds look, in metres from their middles.
pub fn library(smooth: f32) -> Library {
    let mut library = Library::default();
    for kind in 0..KINDS {
        let thing = Thing::new(kind);
        let mesh = thing.mesh(smooth);
        let first = library.vertices.len() as u32;
        let start = library.indices.len() as u32;
        library
            .vertices
            .extend(mesh.vertices.into_iter().map(|mut v| {
                v.position = v.position.map(|p| (p - 0.5) * thing.size);
                v
            }));
        library
            .indices
            .extend(mesh.indices.iter().map(|i| i + first));
        library.ranges.push((start, mesh.indices.len() as u32));
        library.tallest = library.tallest.max(thing.size);
    }
    library
}
