//! Dual contouring: cuts an octree into polygons.
//!
//! A view picks the cells to draw. Each counts as solid or empty, whichever
//! there is more of, and every side between a solid and an empty cell becomes a
//! polygon. That alone would look like steps. But the corners of those sides
//! move to where the surfaces in the cells around them meet, so steps become
//! slopes, while the corners of plain voxels stay sharp.
//!
//! A corner's place depends only on the cells around it, and larger sides bend
//! at the corners of smaller ones next to them. So the surface is closed
//! everywhere, also between LODs, without skirts.

use std::collections::HashMap;

use glam::DVec3;
use lohko::{Link, Octree, SETTLE_ROUNDS, finish, pause, settle_steps};

use crate::mesh::{self, Mesh, Vertex, View, lod_color};
use crate::surface::{Face, SurfaceCache};

/// A cell that is drawn as a whole.
pub(crate) struct Leaf {
    pub link: Link,
    /// Lowest corner and side, in units of the finest drawn cells.
    pub min: [i32; 3],
    pub size: i32,
    pub lod: u8,
    pub solid: bool,
    /// Point, direction and weight of its surface. The cell spans 0 to 1.
    plane: Option<([f64; 3], [f64; 3], f64)>,
    /// None for an empty cell.
    pub material: Option<u16>,
}

impl Leaf {
    pub const EMPTY: Self = Self {
        link: Link::EMPTY,
        min: [0; 3],
        size: 1,
        lod: 0,
        solid: false,
        plane: None,
        material: None,
    };

    pub fn new(tree: &Octree, link: Link, min: [i32; 3], size: i32, lod: u8) -> Self {
        let surface = tree.surface(link);
        Self {
            link,
            min,
            size,
            lod,
            solid: surface.map_or(link != Link::EMPTY, |s| s.is_solid()),
            plane: surface.and_then(|s| {
                // On a ridge, the flat cells beside it know better.
                let square = |v: f64| v * v;
                let weight = square(square(square(s.flatness())));
                Some((s.point(), s.normal()?, weight))
            }),
            material: tree.material(link),
        }
    }

    /// Does it have no surface inside?
    pub fn is_plain(&self) -> bool {
        self.plane.is_none()
    }
}

/// Octree over the drawn cells.
struct Cut {
    /// Index of eight more places, or a leaf's index with every bit flipped.
    places: Vec<u32>,
    leaves: Vec<Leaf>,
    size: i32,
}

const OUTSIDE: usize = usize::MAX;

/// Places up to so many finest cells wide are done in one go.
const AT_ONCE: i32 = 16;

/// What is drawn at a place: a link with its coordinate and LOD, and where it goes.
type Added = (Link, [u32; 3], u8, usize);

fn is_leaf(entry: u32) -> bool {
    entry >> 31 == 1
}

impl Cut {
    async fn new(tree: &Octree, root: Link, view: &View<'_>) -> Self {
        fn deepest(tree: &Octree, link: Link, coord: [u32; 3], lod: u8, view: &View) -> u8 {
            match tree.children(link) {
                Some(children) if view.splits(coord, lod) => (0..8)
                    .map(|i| deepest(tree, children[i], child(coord, i), lod + 1, view))
                    .max()
                    .unwrap_or(lod),
                _ => lod,
            }
        }
        let lod = deepest(tree, root, [0; 3], 0, view);
        let mut cut = Self {
            places: vec![0],
            leaves: Vec::new(),
            size: 1 << lod,
        };
        let mut next: Vec<Added> = vec![(root, [0; 3], 0, 0)];
        while let Some(one) = next.pop() {
            if cut.size >> one.2 <= AT_ONCE {
                cut.add(tree, one, view);
                pause().await;
            } else if let Some(children) = cut.split(tree, one, view) {
                next.extend(children.into_iter().rev());
            }
        }
        cut
    }

    fn add(&mut self, tree: &Octree, one: Added, view: &View) {
        for child in self.split(tree, one, view).into_iter().flatten() {
            self.add(tree, child, view);
        }
    }

    /// Makes room for the eight in a place, or for its leaf.
    fn split(
        &mut self,
        tree: &Octree,
        (link, coord, lod, place): Added,
        view: &View,
    ) -> Option<[Added; 8]> {
        if let Some(children) = tree.children(link)
            && view.splits(coord, lod)
        {
            let first = self.places.len();
            self.places[place] = first as u32;
            self.places.resize(first + 8, 0);
            return Some(std::array::from_fn(|i| {
                (children[i], child(coord, i), lod + 1, first + i)
            }));
        }
        let size = self.size >> lod;
        let min = coord.map(|c| c as i32 * size);
        self.places[place] = !(self.leaves.len() as u32);
        self.leaves.push(Leaf::new(tree, link, min, size, lod));
        None
    }

    /// The leaf that holds a finest cell.
    fn find(&self, at: [i32; 3]) -> usize {
        if at.iter().any(|v| *v < 0 || *v >= self.size) {
            return OUTSIDE;
        }
        let (mut place, mut half) = (0, self.size / 2);
        loop {
            let entry = self.places[place];
            if is_leaf(entry) {
                return !entry as usize;
            }
            let octant: usize = (0..3)
                .map(|a| ((at[a] & half != 0) as usize) << a)
                .sum::<usize>();
            place = entry as usize + octant;
            half /= 2;
        }
    }

    fn solid(&self, leaf: usize) -> bool {
        self.leaves.get(leaf).is_some_and(|l| l.solid)
    }

    /// Leaves in the eight directions from a corner of the finest grid.
    fn around(&self, corner: [i32; 3]) -> [usize; 8] {
        let mut around = [OUTSIDE; 8];
        for i in 0..8 {
            // The one before often fills several directions.
            let at = [0, 1, 2].map(|a| corner[a] - 1 + (i as i32 >> a & 1));
            let holds = |leaf: &Leaf| {
                (0..3).all(|a| at[a] >= leaf.min[a] && at[a] < leaf.min[a] + leaf.size)
            };
            let known = [1, 2, 4]
                .iter()
                .filter(|bit| i & **bit != 0)
                .map(|bit| around[i ^ bit])
                .find(|&l| self.leaves.get(l).is_some_and(holds));
            around[i] = known.unwrap_or_else(|| self.find(at));
        }
        around
    }
}

/// Does what a cell holds stop at its side toward a plain cell? Not if its
/// surface passes that side by. `side` is 1 for the upper side along `axis`.
pub(crate) fn ends(cell: &Leaf, plain: &Leaf, axis: usize, side: i32) -> bool {
    if plain.plane.is_some() {
        return false;
    }
    let Some((point, normal, weight)) = cell.plane else {
        return true;
    };
    // Its plane does not tell where a bent surface goes.
    if weight < 0.5 {
        return false;
    }
    // Height of the side over the surface: in its middle, and how much more or
    // less in its corners.
    let (mut height, mut reach) = (0.0, 0.0);
    for a in 0..3 {
        let mut at = 0.5;
        if a == axis {
            at = side as f64;
        } else {
            reach += normal[a].abs() / 2.0;
        }
        height += normal[a] * (at - point[a]);
    }
    let past = if cell.solid {
        reach - height
    } else {
        reach + height
    };
    past > 0.3
}

/// How far a corner between solid and empty cells moves, along axes that are
/// `free`. `around` has the leaves in the eight directions from it. Equal
/// surroundings give equal results anywhere.
pub(crate) fn place(
    leaves: &[Leaf],
    corner: [i32; 3],
    around: &[usize; 8],
    free: [bool; 3],
    rounds: usize,
) -> ([f64; 3], DVec3) {
    let mut planes = [([0.0; 3], [0.0; 3], 1.0); 20];
    let mut count = 0;
    let mut add = |point, normal, weight| {
        planes[count] = (point, normal, weight);
        count += 1;
    };
    // Visit only pairs across the surface. The same eight bits tell
    // which of the planes within cells contribute to this corner.
    let mut full = 0u8;
    for (i, &leaf) in around.iter().enumerate() {
        full |= u8::from(leaves.get(leaf).is_some_and(|l| l.solid)) << i;
    }
    let mut stepped = 0u8;
    for (axis, mask) in [0x55, 0x33, 0x0f].into_iter().enumerate() {
        let stride = 1 << axis;
        let mut crossings = (full ^ (full >> stride)) & mask;
        while crossings != 0 {
            let low = crossings.trailing_zeros() as usize;
            crossings &= crossings - 1;
            let high = low + stride;
            let [a, b] = [around[low], around[high]];
            // The world's edge is an end too, and stays straight.
            let edge = a == OUTSIDE || b == OUTSIDE;
            if edge
                || ends(&leaves[a], &leaves[b], axis, 1)
                || ends(&leaves[b], &leaves[a], axis, 0)
            {
                let mut normal = [0.0; 3];
                normal[axis] = if full & (1 << low) != 0 { 1.0 } else { -1.0 };
                add([0.0; 3], normal, 1.0);
            } else {
                stepped |= (1 << low) | (1 << high);
            }
        }
    }
    // With only cell sides all planes pass through the corner.
    if stepped == 0 {
        let out = [0x55u8, 0x33, 0x0f]
            .map(|mask| (full & mask).count_ones() as f64 - (full & !mask).count_ones() as f64);
        return ([0.; 3], out.into());
    }
    let mut reach = 0;
    for (i, &leaf) in around.iter().enumerate() {
        let Some(cell) = leaves.get(leaf) else {
            continue;
        };
        reach = reach.max(cell.size);
        let same = |j: usize| around[j] == leaf;
        if let Some((point, normal, weight)) = cell.plane
            && !(0..i).any(same)
            && (i..8).any(|j| same(j) && stepped & (1 << j) != 0)
        {
            let from = |a: usize| (cell.min[a] - corner[a]) as f64 + point[a] * cell.size as f64;
            add([0, 1, 2].map(from), normal, weight);
        }
    }
    let reach = reach as f64;
    let planes = &planes[..count];
    let moved = settle_steps([0.; 3], planes, free, rounds).map(|v| v.clamp(-reach, reach));
    let out = planes.iter().map(|(_, n, w)| DVec3::from(*n) * *w).sum();
    (moved, out)
}

fn child(coord: [u32; 3], i: usize) -> [u32; 3] {
    [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1))
}

struct Contour<'a> {
    rounds: usize,
    tree: &'a Octree,
    cut: Cut,
    view: &'a View<'a>,
    finishes: &'a [[u8; 4]],
    cache: Option<&'a mut SurfaceCache>,
    /// Places of corners seen so far, and the size of the smallest cell there.
    corners: HashMap<[i32; 3], (DVec3, i32), Quick>,
    mesh: Mesh,
    /// Corners of the polygon at hand.
    polygon: Vec<DVec3>,
}

/// Sides of cells: all within a place, all between two next to each other along an axis, or all of a place
/// at one side of the world.
#[derive(Clone, Copy)]
enum Sides {
    Inside(usize),
    Between([usize; 2], usize),
    Border(usize, usize),
}

/// The surface of a tree as triangles.
pub fn build(tree: &Octree, root: Link, view: &View) -> Mesh {
    finish(build_in_parts(tree, root, view))
}

/// The same, with a pause now and then.
pub async fn build_in_parts(tree: &Octree, root: Link, view: &View<'_>) -> Mesh {
    surfaces(tree, root, view, &[], None, SETTLE_ROUNDS).await
}

/// Shade cut voxels while a model is being built. Drop the editing data
/// before expanding the indexed mesh into render batches.
pub async fn styled_in_parts(
    tree: &Octree,
    root: Link,
    view: &View<'_>,
    styles: &crate::surface::SurfaceMap,
    degrees: f32,
) -> Mesh {
    let mut cache = SurfaceCache::default();
    let mut mesh = surfaces(tree, root, view, &[], Some(&mut cache), SETTLE_ROUNDS).await;
    cache
        .shade_in_parts(&mut mesh.vertices, styles, degrees)
        .await;
    mesh
}

/// Contour once and keep the material IDs and original face directions for
/// independent finish and surface edits via [`SurfaceCache`].
pub fn editable(
    tree: &Octree,
    root: Link,
    view: &View,
    finishes: &[[u8; 4]],
) -> (Mesh, SurfaceCache) {
    let mut cache = SurfaceCache::default();
    let mesh = finish(surfaces(
        tree,
        root,
        view,
        finishes,
        Some(&mut cache),
        SETTLE_ROUNDS,
    ));
    (mesh, cache)
}

pub(crate) async fn surfaces(
    tree: &Octree,
    root: Link,
    view: &View<'_>,
    finishes: &[[u8; 4]],
    cache: Option<&mut SurfaceCache>,
    rounds: usize,
) -> Mesh {
    let mut contour = Contour {
        rounds,
        cache,
        finishes,
        tree,
        cut: Cut::new(tree, root, view).await,
        view,
        corners: HashMap::default(),
        mesh: Mesh::default(),
        polygon: Vec::new(),
    };
    for i in 0..contour.cut.leaves.len() {
        let leaf = &contour.cut.leaves[i];
        let (min, size) = (leaf.min, leaf.size);
        if leaf.material.is_some() {
            contour.mesh.cells += 1;
            if view.outlines {
                let unit = 1.0 / contour.cut.size as f32;
                contour
                    .mesh
                    .outline(min.map(|v| v as f32 * unit), size as f32 * unit);
            }
        }
    }
    let borders = (0..6).rev().map(|side| Sides::Border(0, side));
    let all = borders.chain([Sides::Inside(0)]);
    let mut next: Vec<_> = all.map(|sides| (sides, contour.cut.size)).collect();
    while let Some((sides, wide)) = next.pop() {
        if wide <= AT_ONCE {
            contour.draw(sides);
            pause().await;
            continue;
        }
        let from = next.len();
        contour.split(sides, &mut |s| next.push((s, wide / 2)));
        if next.len() == from {
            // Large cells, which aren't many.
            contour.draw(sides);
        }
        next[from..].reverse();
    }
    contour.mesh
}

impl Contour<'_> {
    /// The same sides by smaller places, in order. Nothing if there are none. Walking down on both sides
    /// of them at once finds every pair of neighbours without searching.
    fn split(&self, sides: Sides, to: &mut dyn FnMut(Sides)) {
        let places = &self.cut.places;
        match sides {
            Sides::Inside(place) => {
                if is_leaf(places[place]) {
                    return;
                }
                let first = places[place] as usize;
                (0..8).for_each(|i| to(Sides::Inside(first + i)));
                for axis in 0..3 {
                    for low in (0..8).filter(|i| i >> axis & 1 == 0) {
                        to(Sides::Between(
                            [first + low, first + (low | 1 << axis)],
                            axis,
                        ));
                    }
                }
            }
            Sides::Between([low, high], axis) => {
                let [a, b] = [places[low], places[high]];
                if is_leaf(a) && is_leaf(b) {
                    return;
                }
                for i in (0..8).filter(|i| i >> axis & 1 == 0) {
                    let low = if is_leaf(a) {
                        low
                    } else {
                        a as usize + (i | 1 << axis)
                    };
                    let high = if is_leaf(b) { high } else { b as usize + i };
                    to(Sides::Between([low, high], axis));
                }
            }
            Sides::Border(place, side) => {
                if is_leaf(places[place]) {
                    return;
                }
                let first = places[place] as usize;
                for i in (0..8).filter(|i| i >> (side / 2) & 1 == side & 1) {
                    to(Sides::Border(first + i, side));
                }
            }
        }
    }

    fn draw(&mut self, sides: Sides) {
        // At most the eight in a place and the twelve sides between them.
        let mut all = [sides; 20];
        let mut count = 0;
        self.split(sides, &mut |s| {
            all[count] = s;
            count += 1;
        });
        if count > 0 {
            all[..count].iter().for_each(|s| self.draw(*s));
            return;
        }
        let leaf = |place: usize| !self.cut.places[place] as usize;
        match sides {
            Sides::Inside(_) => {}
            Sides::Between([low, high], axis) => {
                let [a, b] = [leaf(low), leaf(high)];
                match (self.cut.solid(a), self.cut.solid(b)) {
                    (true, false) => self.side(a, b, axis, true),
                    (false, true) => self.side(b, a, axis, false),
                    _ => {}
                }
            }
            Sides::Border(place, side) => {
                let leaf = leaf(place);
                if self.cut.solid(leaf) {
                    self.side(leaf, OUTSIDE, side / 2, side & 1 == 1);
                }
            }
        }
    }

    /// The side of a solid leaf toward an empty one, as large as the smaller.
    fn side(&mut self, leaf: usize, other: usize, axis: usize, positive: bool) {
        let solid = &self.cut.leaves[leaf];
        let small = match self.cut.leaves.get(other) {
            Some(empty) if empty.size < solid.size => empty,
            _ => solid,
        };
        let (min, size) = (small.min, small.size);
        let level = solid.min[axis] + if positive { solid.size } else { 0 };
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut corner = min;
        corner[axis] = level;
        let mut polygon = std::mem::take(&mut self.polygon);
        polygon.clear();
        // Counterclockwise from outside.
        let edges = [(u, 1), (v, 1), (u, -1), (v, -1)];
        for (along, sign) in edges {
            if self.view.smooth == 0. {
                // Unmoved sides are rectangles even at mixed depths.
                polygon.push(DVec3::from_array(corner.map(f64::from)));
            } else {
                self.edge(corner, along, sign * size, &mut polygon);
            }
            corner[along] += sign * size;
        }
        if !positive {
            polygon.reverse();
        }
        // In voxel mode the exposed face belongs to the occupied cube,
        // even when an empty neighbour carries a surface sample.
        let (owner, material) = if self.view.smooth == 0. {
            (
                leaf,
                self.tree
                    .side_material(self.cut.leaves[leaf].link, axis, positive)
                    .unwrap_or(0),
            )
        } else {
            self.material(leaf, other, axis, positive)
        };
        let color = if self.view.tint_lod {
            let [r, g, b] = lod_color(self.cut.leaves[leaf].lod);
            [r, g, b, 255]
        } else {
            self.finishes
                .get(material as usize)
                .copied()
                .unwrap_or_else(|| {
                    let [r, g, b] = mesh::color(self.view.palette, material);
                    [r, g, b, 255]
                })
        };
        self.add(&polygon, color);
        if let Some(cache) = &mut self.cache {
            let cell = &self.cut.leaves[owner];
            cache.record(
                Face {
                    coord: cell.min.map(|c| (c / cell.size) as u32),
                    lod: cell.lod,
                    side: (axis * 2 + usize::from(positive)) as u8,
                    material,
                    plane: cell
                        .plane
                        .filter(|(_, _, weight)| *weight > 0.8)
                        .map(|(_, n, _)| n.map(|x| (x * 127.).round() as i8))
                        .unwrap_or_default(),
                    plain: cell.is_plain(),
                    end: self.mesh.vertices.len(),
                },
                &self.mesh.vertices,
            );
        }
        self.polygon = polygon;
    }

    /// Corners from `from` until before `from + length`.
    fn edge(&mut self, from: [i32; 3], along: usize, length: i32, out: &mut Vec<DVec3>) {
        if length.abs() > 1 {
            let mut middle = from;
            middle[along] += length / 2;
            if self.corner(middle).1 < length.abs() {
                self.edge(from, along, length / 2, out);
                self.edge(middle, along, length / 2, out);
                return;
            }
        }
        out.push(self.corner(from).0);
    }

    fn corner(&mut self, corner: [i32; 3]) -> (DVec3, i32) {
        if let Some(&known) = self.corners.get(&corner) {
            return known;
        }
        let around = self.cut.around(corner);
        let sizes = around
            .iter()
            .filter_map(|&l| self.cut.leaves.get(l))
            .map(|l| l.size);
        let smallest = sizes.min().unwrap_or(1);
        let (moved, _) = place(&self.cut.leaves, corner, &around, [true; 3], self.rounds);
        let place = [0, 1, 2].map(|a| {
            (corner[a] as f64 + moved[a] * self.view.smooth as f64).clamp(0.0, self.cut.size as f64)
        });
        let place = DVec3::from_array(place);
        self.corners.insert(corner, (place, smallest));
        (place, smallest)
    }

    // A plane cut in the mostly empty neighbour can own this surface.
    // Use the same cell for material lookup and root-relative overrides.
    fn material(&self, solid: usize, empty: usize, axis: usize, positive: bool) -> (usize, u16) {
        let leaf = &self.cut.leaves[solid];
        if let Some(other) = self.cut.leaves.get(empty)
            && !other.is_plain()
            && !ends(other, leaf, axis, !positive as i32)
            && let Some(id) = other.material
        {
            return (empty, id);
        }
        (
            solid,
            self.tree
                .side_material(leaf.link, axis, positive)
                .unwrap_or(0),
        )
    }

    fn add(&mut self, points: &[DVec3], color: [u8; 4]) {
        match *points {
            [a, b, c, d] => {
                // Twice the areas of the triangles beside each diagonal.
                let [n, m] = [(b - a).cross(c - a), (c - a).cross(d - a)];
                let [k, l] = [(c - b).cross(d - b), (d - b).cross(a - b)];
                let flat = |n: DVec3, m: DVec3| {
                    let along = n.dot(m);
                    // Squared cosine, with its sign.
                    along * along.abs() / (n.length_squared() * m.length_squared()).max(1e-24)
                };
                let (ac, bd) = (flat(n, m), flat(k, l));
                if ac > 0.999_999 {
                    self.flat([a, b, c, d], n + m, color);
                } else if ac + 1e-9 >= bd {
                    self.flat([a, b, c], n, color);
                    self.flat([a, c, d], m, color);
                } else {
                    self.flat([b, c, d], k, color);
                    self.flat([b, d, a], l, color);
                }
            }
            _ => {
                let middle = points.iter().sum::<DVec3>() / points.len() as f64;
                for (i, a) in points.iter().enumerate() {
                    let b = points[(i + 1) % points.len()];
                    self.flat([*a, b, middle], (b - *a).cross(middle - *a), color);
                }
            }
        }
    }

    /// A triangle or a flat convex quad, and any vector along its normal.
    fn flat<const N: usize>(&mut self, points: [DVec3; N], normal: DVec3, color: [u8; 4]) {
        if normal.length_squared() < 1e-18 {
            return;
        }
        let n = normal.normalize() * 127.0;
        let unit = 1.0 / self.cut.size as f64;
        let base = self.mesh.vertices.len() as u32;
        self.mesh.vertices.extend(points.map(|p| Vertex {
            position: (p * unit).as_vec3().to_array(),
            normal: [n.x as i8, n.y as i8, n.z as i8, 0],
            color,
        }));
        for i in 2..N as u32 {
            self.mesh.indices.extend([base, base + i - 1, base + i]);
        }
    }
}

/// A quick hash for short keys made of small numbers.
#[derive(Default)]
pub struct Mix(u64);

pub type Quick = std::hash::BuildHasherDefault<Mix>;

impl std::hash::Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }

    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    fn write_u16(&mut self, value: u16) {
        self.write_u64(value.into());
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(21) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}
