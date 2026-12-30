//! Streaming LOD. Octree nodes act as chunks, each drawn with the cells five
//! levels below it. Chunks near the viewer split into eight; a chunk stays visible
//! until all eight are ready, so there are never holes or overlaps. Leaving an
//! area drops its finer chunks.

use std::collections::{BTreeSet, HashSet};

use glam::DVec3;
use lohko::Address;

use crate::{chunk::Mesher, contour::Quick, mesh::Mesh, patch::CHUNK_CELLS};

/// LOD and coordinate of a chunk.
pub type Key = (u8, [u32; 3]);

/// While streaming, chunks merge only this much farther out than they split, so
/// that small movements do not reload them.
const HYSTERESIS: f64 = 1.1;

/// A part of the root to show alone: a cube of chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// LOD of these chunks.
    pub lod: u8,
    /// The first of them.
    pub low: [u32; 3],
    /// How many there are along a side.
    pub side: u32,
}

/// Where a chunk is, seen from a region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    Outside,
    /// Partly.
    Across,
    /// With a bit for each side (-x, +x, -y, +y, -z, +z) that lies on the region's own.
    Inside(u8),
}

impl Region {
    pub fn find(&self, (lod, coord): Key) -> Within {
        let mut sides = 0;
        let mut across = false;
        for (a, (&low, &c)) in self.low.iter().zip(&coord).enumerate() {
            // Both in chunks of the finer LOD.
            let [up, down] = [self.lod.saturating_sub(lod), lod.saturating_sub(self.lod)];
            let [first, end] = [c, c + 1].map(|v| (v as u64) << up);
            let [low, high] = [low, low + self.side].map(|v| (v as u64) << down);
            if end <= low || first >= high {
                return Within::Outside;
            }
            across |= first < low || end > high;
            sides |= ((first == low) as u8) << (2 * a) | ((end == high) as u8) << (2 * a + 1);
        }
        if across {
            Within::Across
        } else {
            Within::Inside(sides)
        }
    }
}

/// Where a chunk is if there may be no region.
pub fn within(region: Option<&Region>, key: Key) -> Within {
    region.map_or(Within::Inside(0), |r| r.find(key))
}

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

    /// Offer the first missing children in priority order, even when
    /// the upload allowance has run out.
    fn request(&mut self, _: &[(bool, f64, Key)]) {}

    /// For new children only. A source may schedule background work and
    /// return false until it can supply the mesh. Replacements stay synchronous.
    fn ready(&mut self, _: Key) -> bool {
        true
    }

    /// The chunks inside this one were dropped.
    fn merged(&mut self, _: Key) {}
}

/// Receives chunk meshes; positions span 0 to 1 within the chunk.
pub trait Sink {
    fn insert(&mut self, key: Key, mesh: &Mesh);
    fn remove(&mut self, key: Key);
}

struct Chunk {
    triangles: usize,
    key: Key,
    ready: bool,
    /// Finer chunks could show more.
    can_split: bool,
    /// A box around changes that it does not show, as they are smaller than its cells.
    missed: Option<[DVec3; 2]>,
    children: Option<Box<[Chunk; 8]>>,
}

impl Chunk {
    fn new(key: Key) -> Self {
        Self {
            key,
            triangles: 0,
            ready: false,
            can_split: false,
            missed: None,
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

/// Whether something can be seen that is in a ball around a place, both in metres.
pub type Sight<'a> = &'a dyn Fn(DVec3, f64) -> bool;

/// Which chunks are loaded and drawn. The chunks themselves are with a [`Sink`].
pub struct Stream {
    /// Side of the root, in metres.
    size: f64,
    mesher: Mesher,
    top: Chunk,
    /// Chunks to draw: they cover the root, or the region, exactly once.
    pub drawn: Vec<Key>,
    /// For each of them, a bit per side where the neighbour has another LOD.
    pub borders: Vec<u8>,
    pub stats: Stats,
    pub draw_limit: Option<f64>,
    pub draw_units: f64,
    region: Option<Region>,
    /// Chunks that show what is not so any more.
    stale: BTreeSet<Key>,
}

#[derive(Default)]
struct Selection {
    drawn: Vec<Key>,
    /// Missing chunks: whether they are out of sight, and their distance per size.
    wanted: Vec<(bool, f64, Key)>,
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
            draw_limit: None,
            draw_units: 0.,
            region: None,
            stale: BTreeSet::new(),
        }
    }

    /// Something in a box, in metres, is not as it was. What shows it is loaded again by the next
    /// updates, the finest first, and stays as it is until then.
    pub fn again(&mut self, low: DVec3, high: DVec3) {
        let mut next = vec![&mut self.top];
        while let Some(chunk) = next.pop() {
            let size = lod_size(self.size, chunk.key.0);
            let at = DVec3::from_array(chunk.key.1.map(|c| c as f64 * size));
            let cell = size / CHUNK_CELLS as f64;
            // Cells beside a chunk count for its edge.
            let more = 2.0 * cell;
            if at.cmpgt(high + more).any() || (at + size).cmplt(low - more).any() {
                continue;
            }
            if chunk.ready {
                // Many small ones can be a large one together.
                let [from, to] = chunk.missed.unwrap_or([low, high]);
                let all = [from.min(low), to.max(high)];
                if cell > (all[1] - all[0]).max_element() {
                    // Too small to be seen in it, but not in what is inside it.
                    chunk.can_split = true;
                    chunk.missed = Some(all);
                } else {
                    self.stale.insert(chunk.key);
                }
            }
            next.extend(chunk.children.iter_mut().flat_map(|c| c.iter_mut()));
        }
    }

    pub fn region(&self) -> Option<&Region> {
        self.region.as_ref()
    }

    /// Show only a part from now on, or all. The source must give the chunks to match.
    /// Those that lie in it as before stay. Gives chunks whose insides were dropped.
    pub fn set_region(&mut self, region: Option<Region>, sink: &mut impl Sink) -> Vec<Key> {
        let old = std::mem::replace(&mut self.region, region);
        let mut out = Selection::default();
        if old != region {
            renew(&mut self.top, old.as_ref(), region.as_ref(), &mut out);
            // Nothing that is gone may be drawn.
            self.drawn.clear();
            self.borders.clear();
        }
        self.stats.chunks -= out.removed.len();
        out.removed.into_iter().for_each(|k| sink.remove(k));
        out.merged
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
    /// ones, most needed first, until `late` says so. Cells
    /// split when nearer than `detail` times their size. Without `late` the
    /// view is completed, and then depends only on `eye` and `detail`.
    ///
    /// Those with something in a ball that `sight` sees come first. `late` hears whether the next
    /// one is such a one. It is asked after each, and also before the first one out of sight.
    pub fn update(
        &mut self,
        source: &mut impl Source,
        eye: DVec3,
        detail: f64,
        sight: Option<Sight>,
        late: Option<&dyn Fn(bool) -> bool>,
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
        let late = |seen: bool| late.is_some_and(|late| late(seen));
        while let Some(key) = self.stale.pop_last() {
            if self.find(key).is_some_and(|c| c.ready) {
                self.stats.chunks -= 1;
                sink.remove(key);
                self.load(source, key, sink);
            }
            if late(true) {
                break;
            }
        }
        let mut drawn = loop {
            let mut selection = Selection::default();
            let region = self.region.as_ref();
            let view = (self.size, eye, [reach, keep], region, sight);
            select(&mut self.top, view, &mut selection);
            for key in selection.removed {
                self.stats.chunks -= 1;
                sink.remove(key);
            }
            selection.merged.into_iter().for_each(|k| source.merged(k));
            self.stats.pending = selection.wanted.len() + self.stale.len();
            let mut wanted = selection.wanted;
            wanted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            source.request(&wanted);
            if wanted.first().is_none_or(|(hidden, ..)| late(!hidden)) {
                break selection.drawn;
            }
            let mut progressed = false;
            for (i, (hidden, _, key)) in wanted.into_iter().enumerate() {
                if i > 0 && late(!hidden) {
                    break;
                }
                if source.ready(key) {
                    self.load(source, key, sink);
                    progressed = true;
                }
            }
            if !progressed {
                break selection.drawn;
            }
        };
        // Clipped parents cannot substitute for their children.
        if let Some(limit) = self.draw_limit
            && self.region.is_none()
        {
            drawn.clear();
            self.draw_units = fill(&self.top, self.size, eye, sight, limit, &mut drawn);
        }
        if self.drawn != drawn {
            self.borders = borders(&drawn, self.region.as_ref());
            self.drawn = drawn;
        }
    }

    fn find(&mut self, (lod, coord): Key) -> Option<&mut Chunk> {
        let mut chunk = &mut self.top;
        for level in (0..lod).rev() {
            chunk = &mut chunk.children.as_mut()?[octant(coord, level)];
        }
        Some(chunk)
    }

    fn load(&mut self, source: &mut impl Source, key: Key, sink: &mut impl Sink) {
        let loaded = source.load(key, &mut self.mesher);
        let triangles = loaded.mesh.as_ref().map_or(0, Mesh::triangles);
        if let Some(mesh) = loaded.mesh
            && (mesh.triangles() > 0 || !mesh.plants.is_empty())
        {
            sink.insert(key, &mesh);
        }
        self.stats.chunks += 1;
        let chunk = self.find(key).expect("wanted chunks have parents");
        chunk.triangles = triangles;
        chunk.ready = true;
        chunk.missed = None;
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

/// Forget the chunks that lie otherwise in a region than they did.
fn renew(chunk: &mut Chunk, old: Option<&Region>, new: Option<&Region>, out: &mut Selection) {
    let [before, now] = [old, new].map(|r| within(r, chunk.key));
    if now == Within::Outside {
        if chunk.children.is_some() {
            out.merged.push(chunk.key);
        }
        remove(chunk, out);
        *chunk = Chunk::new(chunk.key);
        return;
    }
    if before != now && chunk.ready {
        out.removed.push(chunk.key);
        chunk.ready = false;
    }
    let children = chunk.children.iter_mut().flat_map(|c| c.iter_mut());
    children.for_each(|c| renew(c, old, new, out));
}

/// Side of the root, the eye, how near chunks split, and the region.
type View<'a> = (f64, DVec3, [f64; 2], Option<&'a Region>, Option<Sight<'a>>);

/// Chunks split nearer than `reach` times their size and stay split nearer than
/// `keep` times it. Those across the edge of the region always do.
fn select(chunk: &mut Chunk, view: View, out: &mut Selection) {
    let (root, eye, [reach, keep], region, sight) = view;
    let across = match within(region, chunk.key) {
        Within::Outside => return,
        Within::Across => true,
        Within::Inside(_) => false,
    };
    let (near, size) = distance(root, chunk.key, eye);
    let limit = if chunk.children.is_some() {
        keep
    } else {
        reach
    };
    if !chunk.can_split || (near >= limit * size && !across) {
        if let Some(children) = chunk.children.take() {
            out.merged.push(chunk.key);
            children.iter().for_each(|c| remove(c, out));
        }
        if !across {
            out.drawn.push(chunk.key);
        }
        return;
    }
    let (lod, coord) = chunk.key;
    let children = chunk.children.get_or_insert_with(|| {
        Box::new(std::array::from_fn(|i| {
            Chunk::new((lod + 1, child(coord, i as u8)))
        }))
    });
    let missing = |c: &&Chunk| !c.ready && within(region, c.key) != Within::Outside;
    if !children.iter().any(|c| missing(&c)) {
        children.iter_mut().for_each(|c| select(c, view, out));
        return;
    }
    // It stands in for all of them until the last one is there.
    let middle = DVec3::from_array(coord.map(|c| (f64::from(c) + 0.5) * size));
    let hidden = sight.is_some_and(|sees| !sees(middle, size * 0.75_f64.sqrt()));
    for child in children.iter().filter(missing) {
        out.wanted.push((hidden, near / size, child.key));
    }
    if across {
        // It cannot stand in for them, but those that are there show.
        let ready = children.iter_mut().filter(|c| c.ready);
        ready.for_each(|c| select(c, view, out));
        return;
    }
    out.drawn.push(chunk.key);
}

/// Spend a draw allowance on resident groups. Loading and eviction still
/// follow the full view so a turn does not need to reload discarded detail.
fn fill(
    top: &Chunk,
    root: f64,
    eye: DVec3,
    sight: Option<Sight>,
    limit: f64,
    drawn: &mut Vec<Key>,
) -> f64 {
    use std::collections::BinaryHeap;
    let measure = |c: &Chunk| {
        let (near, size) = distance(root, c.key, eye);
        let middle = DVec3::from_array(c.key.1.map(|v| (v as f64 + 0.5) * size));
        let visible = sight.is_none_or(|sees| sees(middle, size * 0.75_f64.sqrt()));
        let span = size / (near + size);
        // Relative weights for a draw call, geometry and projected area.
        let cost = if visible && c.triangles > 0 {
            1. + c.triangles as f64 / 1024. + 4. * span * span
        } else {
            0.
        };
        ((visible, span.to_bits()), cost)
    };
    let (rank, mut used) = measure(top);
    let mut nodes = vec![(top, used)];
    let mut queue = BinaryHeap::from([(rank, 0usize)]);
    while let Some((_, index)) = queue.pop() {
        let (parent, cost) = nodes[index];
        if let Some(group) = &parent.children
            && group.iter().all(|c| c.ready)
        {
            let measures = group.each_ref().map(measure);
            let next = used - cost + measures.iter().map(|m| m.1).sum::<f64>();
            // Keep the eye's path and edits that the coarse mesh missed.
            if next <= limit
                || next <= used
                || parent.triangles == 0
                || parent.missed.is_some()
                || distance(root, parent.key, eye).0 == 0.
            {
                used = next;
                for (child, (rank, units)) in group.iter().zip(measures) {
                    queue.push((rank, nodes.len()));
                    nodes.push((child, units));
                }
                continue;
            }
        }
        drawn.push(parent.key);
    }
    // Camera motion alone should not invalidate the border cache.
    drawn.sort_unstable();
    used
}

/// Sides (-x, +x, -y, +y, -z, +z) where no chunk of the same size is drawn, but another.
fn borders(drawn: &[Key], region: Option<&Region>) -> Vec<u8> {
    let known: HashSet<Key, Quick> = drawn.iter().copied().collect();
    let open = |&(lod, coord): &Key| {
        let ends = match within(region, (lod, coord)) {
            Within::Inside(sides) if region.is_some() => sides,
            _ => 0,
        };
        (0..6)
            .filter(|side| ends >> side & 1 == 0)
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

#[cfg(test)]
mod delayed {
    use super::*;

    struct Chunks(usize);
    impl Source for Chunks {
        fn ready(&mut self, _: Key) -> bool {
            if self.0 == 0 {
                return false;
            }
            self.0 -= 1;
            true
        }
        fn load(&mut self, key: Key, _: &mut Mesher) -> Loaded {
            Loaded {
                mesh: None,
                finer: key.0 == 0,
            }
        }
    }
    struct Nothing;
    impl Sink for Nothing {
        fn insert(&mut self, _: Key, _: &Mesh) {}
        fn remove(&mut self, _: Key) {}
    }
    #[test]
    fn seven_children_keep_the_parent_visible() {
        let mut stream = Stream::new(1.);
        let mut update = |n| {
            stream.update(
                &mut Chunks(n),
                DVec3::splat(0.5),
                64.,
                None,
                None,
                &mut Nothing,
            );
            stream.drawn.clone()
        };
        assert_eq!(update(7), vec![(0, [0; 3])]);
        assert_eq!(update(0), vec![(0, [0; 3])]);
        let complete = update(1);
        assert_eq!(complete.len(), 8);
        assert!(complete.iter().all(|key| key.0 == 1));
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    fn tree(key: Key) -> Chunk {
        let mut node = Chunk::new(key);
        node.ready = true;
        node.triangles = 1024;
        if key.0 < 2 {
            node.children = Some(Box::new(std::array::from_fn(|i| {
                tree((key.0 + 1, child(key.1, i as u8)))
            })));
        }
        node
    }
    #[test]
    fn buys_the_nearest_complete_group() {
        let top = tree((0, [0; 3]));
        let mut drawn = Vec::new();
        let used = fill(&top, 1., DVec3::splat(-0.1), None, 45., &mut drawn);
        assert!(used <= 45.);
        assert_eq!(drawn.len(), 15);
        assert!(!drawn.contains(&(1, [0; 3])));
        for i in 0..8 {
            assert!(drawn.contains(&(2, child([0; 3], i))));
        }
        drawn.clear();
        fill(&top, 1., DVec3::splat(-0.1), None, 0., &mut drawn);
        assert_eq!(drawn, [top.key]);
    }
}
