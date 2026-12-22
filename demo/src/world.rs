//! Streaming LOD for the huge terrain. Octree nodes act as chunks, each drawn
//! with the cells five levels below it. Chunks near the viewer split into
//! eight; a chunk stays visible until all eight are ready, so there are never
//! holes or overlaps. Leaving an area drops its finer chunks and cells.

use std::{collections::HashMap, rc::Rc};

use atom::Cell;
use glam::{DVec3, Vec3};

use crate::{
    landscape::Terrain,
    mesh::{Mesh, Surroundings, View},
    now_ms,
    params::{Param, Params},
    plants::Plant,
    terrain::{
        CHUNK_CELLS, CHUNK_LEVELS, Column, Covered, METRE, METRE_LOD, SEA, Shapes, cell_size,
        child, metres,
    },
};

/// LOD and coordinate of a chunk.
pub type Key = (u8, [u32; 3]);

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
    pub shapes: Shapes,
    root: Cell,
    top: Chunk,
    /// LOD of the smallest chunks.
    finest: u8,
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
    pub fn new(params: &Params) -> Self {
        Self {
            terrain: Terrain::new(params),
            shapes: Shapes::default(),
            root: Cell::default(),
            top: Chunk::new((0, [0; 3])),
            finest: METRE_LOD + params.whole(Param::Subdivisions) as u8 - CHUNK_LEVELS,
            columns: HashMap::new(),
            drawn: Vec::new(),
            stats: WorldStats::default(),
        }
    }

    /// Take everything back from the sink, before dropping the world.
    pub fn clear(self, sink: &mut impl Sink) {
        let mut selection = Selection::default();
        remove(&self.top, &mut selection);
        selection.removed.into_iter().for_each(|k| sink.remove(k));
    }

    /// Side of the smallest cells drawn, in metres.
    pub fn finest_drawn(&self) -> f64 {
        let lod = self.drawn.iter().map(|k| k.0).max().unwrap_or(0);
        metres(lod + CHUNK_LEVELS)
    }

    pub fn root(&self) -> &Cell {
        &self.root
    }

    /// Choose the chunks for a viewer at `eye` (in metres) and load missing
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
                if let Some(cell) = existing(&mut self.root, key) {
                    truncate(cell, CHUNK_LEVELS);
                    self.shapes.share(cell);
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
            let mut cell = &mut self.root;
            for level in (0..lod).rev() {
                let octant = octant(coord, level);
                let payload = cell.payload.clone();
                cell = &mut cell.subdivide(|_| payload.clone())[octant];
            }
            column.refine(&mut self.shapes, cell, coord, lod);
            self.shapes.share(cell);
            let mesh = chunk_mesh(cell, &column, coord[1] as i32 * size);
            if mesh.triangles() > 0 || !mesh.plants.is_empty() {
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
        chunk.can_split = surface && lod < self.finest;
    }
}

fn existing(root: &mut Cell, (lod, coord): Key) -> Option<&mut Cell> {
    (0..lod).rev().try_fold(root, |cell, level| {
        Some(&mut cell.children_mut()?[octant(coord, level)])
    })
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

/// Distance from `eye` to the chunk, and the chunk's size, in metres.
pub fn distance((lod, coord): Key, eye: DVec3) -> (f64, f64) {
    let size = metres(lod);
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

/// The mesh holds only what patches cannot show: surface cut by the chunk's top
/// or bottom, and what continues beyond them.
fn chunk_mesh(cell: &Cell, column: &Column, bottom: i32) -> Mesh {
    let view = View {
        eye: Vec3::ZERO,
        max_lod: CHUNK_LEVELS,
        detail: 0.0,
        tint_lod: false,
        outlines: false,
    };
    let (patches, covered) = column.patches(bottom);
    let ground = Ground {
        column,
        bottom,
        covered,
    };
    let mut mesh = Mesh::build_within(cell, &view, &ground);
    mesh.patches = patches;
    // Only walls at seams are upright. Lit like level ground, they do not stand
    // out where a pixel of them shows.
    for vertex in mesh.vertices.iter_mut().filter(|v| v.normal[1] == 0) {
        vertex.normal = [0, 127, 0, 0];
    }

    // Each plant belongs to the chunk that holds its foot.
    let [low, size] =
        [bottom - SEA, CHUNK_CELLS as i32 * column.step].map(|v| v as f32 / METRE as f32);
    let stands = |p: &&Plant| (low..low + size).contains(&p.instance.position[1]);
    mesh.plants = column.plants.iter().filter(stands).copied().collect();
    for plant in &mut mesh.plants {
        plant.instance.position[1] -= low;
    }
    mesh
}

struct Ground<'a> {
    column: &'a Column,
    /// Height of the chunk's lowest side.
    bottom: i32,
    covered: Covered,
}

impl Surroundings for Ground<'_> {
    fn covered(&self, coord: [u32; 3], lod: u8) -> bool {
        self.covered.contains(coord, lod)
    }

    /// Neighbouring chunks may have another LOD, whose surface differs
    /// slightly. So sides stay closed down to a few cells below the surface,
    /// hiding the seam. Cells on the surface bring their own walls and lids.
    fn hidden(&self, coord: [u32; 3], lod: u8, direction: usize) -> bool {
        let cells = (CHUNK_CELLS >> lod) as i32;
        let [x, y, z] = coord.map(|c| c as i32 * cells);
        let step = self.column.step;
        let buried = self.bottom + (y + cells + self.column.walls - 1) * step;
        let end = CHUNK_CELLS as i32;
        let (columns, rows) = match direction {
            0 => (0..=0, z..=z + cells),
            1 => (end..=end, z..=z + cells),
            4 => (x..=x + cells, 0..=0),
            5 => (x..=x + cells, end..=end),
            _ => (x..=x + cells, z..=z + cells),
        };
        rows.into_iter()
            .all(|j| columns.clone().all(|i| self.column.surface(i, j) >= buried))
    }

    fn color(&self, coord: [u32; 3], lod: u8, material: u16) -> [u8; 3] {
        let cells = (CHUNK_CELLS >> lod) as i32;
        self.column
            .color(coord[0] as i32 * cells, coord[2] as i32 * cells, material)
    }
}
