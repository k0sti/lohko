//! Streaming LOD. Octree nodes act as chunks, each drawn with the cells five
//! levels below it. Chunks near the viewer split into eight; a chunk stays visible
//! until all eight are ready, so there are never holes or overlaps. Leaving an
//! area drops its finer chunks.

use std::collections::HashSet;

use atom::Address;
use glam::DVec3;

use crate::{chunk::Mesher, contour::Quick, mesh::Mesh, patch::CHUNK_CELLS};

/// LOD and coordinate of a chunk.
pub type Key = (u8, [u32; 3]);

/// While streaming, chunks merge only this much farther out than they split, so
/// that small movements do not reload them.
const HYSTERESIS: f64 = 1.1;

/// What a chunk holds.
pub struct Loaded {
    /// None if there is nothing to draw.
    pub mesh: Option<Mesh>,
    /// Would chunks inside this one show more?
    pub finer: bool,
}

/// Where chunks come from.
pub trait Source {
    /// A chunk is asked for again only after it was dropped, and never before the
    /// one it is in. `mesher` is any, to be cleared first.
    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded;

    /// The chunks inside this one were dropped.
    fn merged(&mut self, _: Key) {}
}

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
pub struct Stats {
    /// Chunks loaded, drawn or not.
    pub chunks: usize,
    /// Chunks waited for before the view is complete, as far as known.
    pub pending: usize,
}

/// Which chunks are loaded and drawn. The chunks themselves are with a [`Sink`].
pub struct Stream {
    /// Side of the root, in metres.
    size: f64,
    mesher: Mesher,
    top: Chunk,
    /// Chunks to draw: they cover the root exactly once.
    pub drawn: Vec<Key>,
    /// For each of them, a bit per side where the neighbour has another LOD.
    pub borders: Vec<u8>,
    pub stats: Stats,
}

#[derive(Default)]
struct Selection {
    drawn: Vec<Key>,
    /// Missing chunks with distance per size.
    wanted: Vec<(f64, Key)>,
    merged: Vec<Key>,
    removed: Vec<Key>,
}

impl Stream {
    /// For a root cube of this many metres, from the origin up.
    pub fn new(size: f64) -> Self {
        Self {
            size,
            mesher: Mesher::default(),
            top: Chunk::new((0, [0; 3])),
            drawn: Vec::new(),
            borders: Vec::new(),
            stats: Stats::default(),
        }
    }

    pub fn size(&self) -> f64 {
        self.size
    }

    /// Take everything back from the sink, before dropping the stream.
    pub fn clear(self, sink: &mut impl Sink) {
        let mut selection = Selection::default();
        remove(&self.top, &mut selection);
        selection.removed.into_iter().for_each(|k| sink.remove(k));
    }

    /// LOD of the smallest chunks drawn.
    pub fn finest_drawn(&self) -> u8 {
        self.drawn.iter().map(|k| k.0).max().unwrap_or(0)
    }

    /// Choose the chunks for a viewer at `eye` (in metres) and load missing
    /// ones, most needed first, until `late` says so: it is asked after each. Cells
    /// split when nearer than `detail` times their size. Without `late` the
    /// view is completed, and then depends only on `eye` and `detail`.
    pub fn update(
        &mut self,
        source: &mut impl Source,
        eye: DVec3,
        detail: f64,
        late: Option<&dyn Fn() -> bool>,
        sink: &mut impl Sink,
    ) {
        if !self.top.ready {
            self.load(source, self.top.key, sink);
        }
        // Chunk sides are 32 cells, so the limit in chunk sizes is smaller.
        let reach = detail / CHUNK_CELLS as f64;
        let keep = if late.is_some() {
            reach * HYSTERESIS
        } else {
            reach
        };
        let late = || late.is_some_and(|late| late());
        loop {
            let mut selection = Selection::default();
            select(&mut self.top, self.size, eye, [reach, keep], &mut selection);
            for key in selection.removed {
                self.stats.chunks -= 1;
                sink.remove(key);
            }
            selection.merged.into_iter().for_each(|k| source.merged(k));
            if self.drawn != selection.drawn {
                self.borders = borders(&selection.drawn);
                self.drawn = selection.drawn;
            }
            self.stats.pending = selection.wanted.len();
            if selection.wanted.is_empty() || late() {
                return;
            }
            selection.wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, key) in selection.wanted {
                self.load(source, key, sink);
                if late() {
                    break;
                }
            }
        }
    }

    fn load(&mut self, source: &mut impl Source, key: Key, sink: &mut impl Sink) {
        let (lod, coord) = key;
        let loaded = source.load(key, &mut self.mesher);
        if let Some(mesh) = loaded.mesh
            && (mesh.triangles() > 0 || !mesh.plants.is_empty())
        {
            sink.insert(key, &mesh);
        }
        self.stats.chunks += 1;
        let mut chunk = &mut self.top;
        for level in (0..lod).rev() {
            chunk = &mut chunk.children.as_mut().expect("wanted chunks have parents")
                [octant(coord, level)];
        }
        chunk.ready = true;
        chunk.can_split = loaded.finer;
    }
}

pub fn address((lod, coord): Key) -> Address {
    Address::from_grid(coord.map(u64::from), lod).expect("inside the root")
}

/// Octant taken `level` levels above the bottom of the path to `coord`.
fn octant(coord: [u32; 3], level: u8) -> usize {
    (0..3)
        .map(|a| ((coord[a] >> level & 1) as usize) << a)
        .sum()
}

/// Side of a cell at `lod`, in metres, in a root of `size`.
pub fn lod_size(size: f64, lod: u8) -> f64 {
    size / (1u64 << lod) as f64
}

fn child(coord: [u32; 3], octant: u8) -> [u32; 3] {
    [0, 1, 2].map(|a| coord[a] << 1 | (octant >> a & 1) as u32)
}

/// Distance from `eye` to the chunk, and the chunk's size, in metres, in a root of
/// `size`.
pub fn distance(size: f64, (lod, coord): Key, eye: DVec3) -> (f64, f64) {
    let size = lod_size(size, lod);
    let min = DVec3::from_array(coord.map(|c| c as f64 * size));
    ((eye.clamp(min, min + size) - eye).length(), size)
}

/// Chunks split nearer than `reach` times their size and stay split nearer than
/// `keep` times it.
fn select(chunk: &mut Chunk, root: f64, eye: DVec3, [reach, keep]: [f64; 2], out: &mut Selection) {
    let (near, size) = distance(root, chunk.key, eye);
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
            .for_each(|c| select(c, root, eye, [reach, keep], out));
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
