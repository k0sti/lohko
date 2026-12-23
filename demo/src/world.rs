//! Streaming LOD for the huge terrain. Octree nodes act as chunks, each drawn
//! with the cells five levels below it. Chunks near the viewer split into
//! eight; a chunk stays visible until all eight are ready, so there are never
//! holes or overlaps. Leaving an area drops its finer chunks and cells.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use atom::{Address, Link};
use glam::DVec3;

use crate::{
    chunk::{Mesher, Outside},
    contour::Quick,
    landscape::Terrain,
    mesh::Mesh,
    now_ms,
    params::{Param, Params},
    plants::Plant,
    terrain::{
        CHUNK_CELLS, CHUNK_LEVELS, Column, Ground, METRE, METRE_LOD, SEA, cell_size, child, metres,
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
    pub ground: Ground,
    root: Link,
    mesher: Mesher,
    top: Chunk,
    /// LOD of the smallest chunks.
    finest: u8,
    columns: HashMap<(u8, u32, u32), Rc<Column>>,
    /// Chunks to draw: they cover the world exactly once.
    pub drawn: Vec<Key>,
    /// For each of them, a bit per side where the neighbour has another LOD.
    pub borders: Vec<u8>,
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
            ground: Ground::default(),
            root: Link::EMPTY,
            mesher: Mesher::default(),
            top: Chunk::new((0, [0; 3])),
            finest: METRE_LOD + params.whole(Param::Subdivisions) as u8 - CHUNK_LEVELS,
            columns: HashMap::new(),
            drawn: Vec::new(),
            borders: Vec::new(),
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

    /// The whole world as a node of `ground.tree`, valid until the next update.
    pub fn root(&self) -> Link {
        self.root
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
                let (tree, address) = (&mut self.ground.tree, address(key));
                let short = tree.truncate(tree.get(self.root, &address), CHUNK_LEVELS);
                self.root = tree.set(self.root, &address, short);
            }
            if self.drawn != selection.drawn {
                self.borders = borders(&selection.drawn);
                self.drawn = selection.drawn;
            }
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
            let bottom = coord[1] as i32 * size;
            let node = column.build(&mut self.ground, bottom);
            self.root = self.ground.tree.set(self.root, &address(key), node);
            let mesh = chunk_mesh(&mut self.mesher, &mut self.ground, node, &column, bottom);
            if mesh.triangles() > 0 || !mesh.plants.is_empty() {
                sink.insert(key, &mesh);
            }
            self.ground.sweep(&mut self.root);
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

fn address((lod, coord): Key) -> Address {
    Address::from_grid(coord.map(u64::from), lod).expect("inside the world")
}

/// Octant taken `level` levels above the bottom of the path to `coord`.
fn octant(coord: [u32; 3], level: u8) -> usize {
    (0..3)
        .map(|a| ((coord[a] >> level & 1) as usize) << a)
        .sum()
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

/// Sides (-x, +x, -y, +y, -z, +z) where no chunk of the same size is drawn.
fn borders(drawn: &[Key]) -> Vec<u8> {
    let known: HashSet<Key, Quick> = drawn.iter().copied().collect();
    let open = |&(lod, coord): &Key| {
        (0..6)
            .filter(|side| {
                let mut beside = coord;
                let step = if side & 1 == 1 { 1 } else { u32::MAX };
                beside[side / 2] = beside[side / 2].wrapping_add(step);
                !known.contains(&(lod, beside))
            })
            .fold(0, |sides, side| sides | 1 << side)
    };
    drawn.iter().map(open).collect()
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

fn chunk_mesh(
    mesher: &mut Mesher,
    ground: &mut Ground,
    node: Link,
    column: &Column,
    bottom: i32,
) -> Mesh {
    mesher.clear();
    mesher.put(&ground.tree, node, [0; 3], CHUNK_CELLS as i32);
    column.margin(ground, bottom, mesher);
    let shape = mesher.build(&ground.tree, &Seams::new(column, bottom));
    let mut patches = shape.surface;
    let mut aprons = [shape.lids.len(); 7];
    for (count, apron) in aprons.iter_mut().zip(&shape.aprons) {
        *count = apron.len();
        patches.extend(apron);
    }
    patches.extend(shape.lids);

    // Each plant belongs to the chunk that holds its foot.
    let [low, size] =
        [bottom - SEA, CHUNK_CELLS as i32 * column.step].map(|v| v as f32 / METRE as f32);
    let stands = |p: &&Plant| (low..low + size).contains(&p.instance.position[1]);
    let mut plants: Vec<Plant> = column.plants.iter().filter(stands).copied().collect();
    for plant in &mut plants {
        plant.instance.position[1] -= low;
    }
    Mesh {
        patches,
        aprons,
        plants,
        ..Mesh::default()
    }
}

/// What a column knows about the surroundings of one of its chunks.
pub struct Seams<'a> {
    column: &'a Column,
    /// Height of the chunk's top.
    top: i32,
}

impl<'a> Seams<'a> {
    pub fn new(column: &'a Column, bottom: i32) -> Self {
        let top = bottom + CHUNK_CELLS as i32 * column.step;
        Self { column, top }
    }
}

impl Outside for Seams<'_> {
    fn color(&self, [x, z]: [i32; 2], material: u16) -> [u8; 3] {
        self.column.color(x, z, material)
    }

    fn lid(&self, [x, z]: [i32; 2]) -> bool {
        let buried = self.top + self.column.step * self.column.reach();
        // On steep ground it may be somewhat under the top at some corners.
        let under = self.top - 2 * self.column.step;
        self.column.has_surface(x, z, [under, buried])
    }

    fn walls(&self, [x, y, z]: [i32; 3]) -> i32 {
        let bottom = self.top + (y - CHUNK_CELLS as i32) * self.column.step;
        self.column.wall([x, z], bottom)
    }
}
