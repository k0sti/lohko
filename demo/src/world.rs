//! Streaming LOD for the huge terrain. Octree nodes act as chunks, each drawn
//! with the cells five levels below it. Chunks near the viewer split into
//! eight; a chunk stays visible until all eight are ready, so there are never
//! holes or overlaps. Leaving an area drops its finer chunks and cells.

use std::{collections::HashMap, rc::Rc};

use atom::Cell;
use glam::{DVec3, Vec3};

use crate::{
    mesh::{Mesh, Surroundings, View},
    now_ms,
    terrain::{CHUNK_CELLS, CHUNK_LEVELS, Column, DEPTH, Terrain, cell_size, child},
};

/// LOD and coordinate of a chunk.
pub type Key = (u8, [u32; 3]);

const FINEST_CHUNK: u8 = DEPTH - CHUNK_LEVELS;
/// While streaming, chunks merge only this much farther out than they split, so
/// that small movements do not reload them.
const HYSTERESIS: f64 = 1.1;
const CACHED_COLUMNS: usize = 1024;

/// Receives chunk meshes; positions span 0 to 1 within the chunk.
pub trait Sink {
    fn insert(&mut self, key: Key, mesh: &Mesh);
    fn remove(&mut self, key: Key);
}

struct Chunk {
    key: Key,
    ready: bool,
    /// Finer chunks could show more.
    can_split: bool,
    children: Option<Box<[Chunk; 8]>>,
}

impl Chunk {
    fn new(key: Key) -> Self {
        Self {
            key,
            ready: false,
            can_split: false,
            children: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldStats {
    /// Chunks loaded, drawn or not.
    pub chunks: usize,
    /// Chunks waited for before the view is complete, as far as known.
    pub pending: usize,
}

pub struct World {
    pub terrain: Terrain,
    root: Cell,
    top: Chunk,
    columns: HashMap<(u8, u32, u32), Rc<Column>>,
    /// Chunks to draw: they cover the world exactly once.
    pub drawn: Vec<Key>,
    pub stats: WorldStats,
}

#[derive(Default)]
struct Selection {
    drawn: Vec<Key>,
    /// Missing chunks with distance per size.
    wanted: Vec<(f64, Key)>,
    merged: Vec<Key>,
    removed: Vec<Key>,
}

impl World {
    pub fn new(seed: u32) -> Self {
        Self {
            terrain: Terrain::new(seed),
            root: Cell::default(),
            top: Chunk::new((0, [0; 3])),
            columns: HashMap::new(),
            drawn: Vec::new(),
            stats: WorldStats::default(),
        }
    }

    pub fn root(&self) -> &Cell {
        &self.root
    }

    /// Choose the chunks for a viewer at `eye` (in voxels) and load missing
    /// ones, most needed first, for about `budget_ms`. Cells split when nearer
    /// than `detail` times their size. An infinite budget completes the
    /// view, which then depends only on `eye` and `detail`.
    pub fn update(&mut self, eye: DVec3, detail: f64, budget_ms: f64, sink: &mut impl Sink) {
        let start = now_ms();
        if !self.top.ready {
            self.load(self.top.key, sink);
        }
        // Chunk sides are 32 cells, so the limit in chunk sizes is smaller.
        let reach = detail / CHUNK_CELLS as f64;
        let keep = if budget_ms.is_finite() {
            reach * HYSTERESIS
        } else {
            reach
        };
        loop {
            let mut selection = Selection::default();
            select(&mut self.top, eye, [reach, keep], &mut selection);
            for key in selection.removed {
                self.stats.chunks -= 1;
                sink.remove(key);
            }
            for key in selection.merged {
                if let Some(cell) = self.existing(key) {
                    truncate(cell, CHUNK_LEVELS);
                }
            }
            self.drawn = selection.drawn;
            self.stats.pending = selection.wanted.len();
            if selection.wanted.is_empty() || now_ms() - start >= budget_ms {
                return;
            }
            selection.wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, key) in selection.wanted {
                self.load(key, sink);
                if now_ms() - start >= budget_ms {
                    break;
                }
            }
        }
    }

    fn column(&mut self, lod: u8, x: u32, z: u32) -> Rc<Column> {
        if self.columns.len() >= CACHED_COLUMNS {
            self.columns.clear();
        }
        let column = self.columns.entry((lod, x, z));
        column
            .or_insert_with(|| Rc::new(Column::new(&self.terrain, lod, x, z)))
            .clone()
    }

    fn load(&mut self, key: Key, sink: &mut impl Sink) {
        let (lod, coord) = key;
        let column = self.column(lod, coord[0], coord[2]);
        let size = cell_size(lod);
        let surface = column.may_split(coord[1] as i32 * size, size);
        // Anything else is buried or open air, and draws nothing.
        if surface {
            let terrain = &self.terrain;
            let mut cell = &mut self.root;
            for level in (0..lod).rev() {
                let octant = octant(coord, level);
                let payload = cell.payload.clone();
                cell = &mut cell.subdivide(|_| payload.clone())[octant];
            }
            column.refine(terrain, cell, coord, lod);
            let mesh = chunk_mesh(cell, &column, coord[1] as i32 * size);
            if mesh.triangles() > 0 {
                sink.insert(key, &mesh);
            }
        }
        self.stats.chunks += 1;
        let mut chunk = &mut self.top;
        for level in (0..lod).rev() {
            chunk = &mut chunk.children.as_mut().expect("wanted chunks have parents")
                [octant(coord, level)];
        }
        chunk.ready = true;
        chunk.can_split = surface && lod < FINEST_CHUNK;
    }

    fn existing(&mut self, (lod, coord): Key) -> Option<&mut Cell> {
        (0..lod).rev().try_fold(&mut self.root, |cell, level| {
            Some(&mut cell.children_mut()?[octant(coord, level)])
        })
    }
}

/// Octant taken `level` levels above the bottom of the path to `coord`.
fn octant(coord: [u32; 3], level: u8) -> usize {
    (0..3)
        .map(|a| ((coord[a] >> level & 1) as usize) << a)
        .sum()
}

fn truncate(cell: &mut Cell, levels: u8) {
    if levels == 0 {
        cell.prune();
    } else if let Some(children) = cell.children_mut() {
        children.iter_mut().for_each(|c| truncate(c, levels - 1));
    }
}

/// Distance from `eye` to the chunk, and the chunk's size, in voxels.
pub fn distance((lod, coord): Key, eye: DVec3) -> (f64, f64) {
    let size = cell_size(lod) as f64;
    let min = DVec3::from_array(coord.map(|c| c as f64 * size));
    ((eye.clamp(min, min + size) - eye).length(), size)
}

/// Chunks split nearer than `reach` times their size and stay split nearer than
/// `keep` times it.
fn select(chunk: &mut Chunk, eye: DVec3, [reach, keep]: [f64; 2], out: &mut Selection) {
    let (near, size) = distance(chunk.key, eye);
    let limit = if chunk.children.is_some() {
        keep
    } else {
        reach
    };
    if !chunk.can_split || near >= limit * size {
        if let Some(children) = chunk.children.take() {
            out.merged.push(chunk.key);
            children.iter().for_each(|c| remove(c, out));
        }
        out.drawn.push(chunk.key);
        return;
    }
    let (lod, coord) = chunk.key;
    let children = chunk.children.get_or_insert_with(|| {
        Box::new(std::array::from_fn(|i| {
            Chunk::new((lod + 1, child(coord, i as u8)))
        }))
    });
    if children.iter().all(|c| c.ready) {
        children
            .iter_mut()
            .for_each(|c| select(c, eye, [reach, keep], out));
        return;
    }
    for child in children.iter().filter(|c| !c.ready) {
        out.wanted.push((near / size, child.key));
    }
    out.drawn.push(chunk.key);
}

fn remove(chunk: &Chunk, out: &mut Selection) {
    if chunk.ready {
        out.removed.push(chunk.key);
    }
    chunk
        .children
        .iter()
        .flat_map(|c| c.iter())
        .for_each(|c| remove(c, out));
}

fn chunk_mesh(cell: &Cell, column: &Column, bottom: i32) -> Mesh {
    let view = View {
        eye: Vec3::ZERO,
        max_lod: CHUNK_LEVELS,
        detail: 0.0,
        tint_lod: false,
        outlines: false,
    };
    Mesh::build_within(cell, &view, &Ground { column, bottom })
}

struct Ground<'a> {
    column: &'a Column,
    /// Lowest voxel height in the chunk.
    bottom: i32,
}

impl Surroundings for Ground<'_> {
    /// Neighbouring chunks may have another LOD, whose surface differs
    /// slightly. So sides stay closed down to a few cells below the surface,
    /// hiding the seam.
    fn hidden(&self, coord: [u32; 3], lod: u8, direction: usize) -> bool {
        let cells = (CHUNK_CELLS >> lod) as i32;
        let [x, y, z] = coord.map(|c| c as i32 * cells);
        let step = self.column.step;
        let buried = self.bottom + (y + cells) * step + 4 * step;
        let covered = |i: i32, j: i32| self.column.surface(i, j) >= buried;
        let end = CHUNK_CELLS as i32;
        match direction {
            0 => (z..z + cells).all(|j| covered(-1, j)),
            1 => (z..z + cells).all(|j| covered(end, j)),
            4 => (x..x + cells).all(|i| covered(i, -1)),
            5 => (x..x + cells).all(|i| covered(i, end)),
            _ => (z..z + cells).all(|j| (x..x + cells).all(|i| covered(i, j))),
        }
    }

    fn shade(&self, coord: [u32; 3], lod: u8) -> f32 {
        let cells = (CHUNK_CELLS >> lod) as i32;
        self.column
            .shade(coord[0] as i32 * cells, coord[2] as i32 * cells)
    }
}
