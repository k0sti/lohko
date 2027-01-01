//! Dual contouring for chunks. Does the same as
//! [`crate::contour`], but for cells of one size in a grid of 32 per side, which
//! makes it quick, and gives patches for the GPU.
//!
//! A margin of cells around the chunk makes neighbours of the same LOD meet
//! exactly. Those of another LOD differ slightly. For them, each side has an apron:
//! the surface goes on for a cell, and walls and lids close what is left open.

use std::collections::HashMap;

use glam::Vec3;
use lohko::{Link, Node, Octree};

use crate::{
    contour::{Leaf, Quick, ends, place},
    mesh::Mesh,
    patch::{self, CHUNK_CELLS, Moved, Patch},
    surface::{Rule, SurfaceStyle},
};

const CELLS: i32 = CHUNK_CELLS as i32;
/// Cells of margin: one for the aprons, and one that their corners depend on.
pub const MARGIN: i32 = 2;
/// Cells per side with the margin.
const WIDE: usize = (CELLS + 2 * MARGIN) as usize;
/// Corners per side of the chunk with its aprons.
const CORNERS: usize = CELLS as usize + 3;

/// What a chunk shows.
#[derive(Default)]
pub struct Shape {
    pub surface: Vec<Patch>,
    pub leaves: Vec<u8>,
    pub normals: Vec<[u8; 4]>,
    pub clear: Vec<Patch>,
    /// What looks up of water that moves.
    pub seas: Vec<Patch>,
    /// Per side (-x, +x, -y, +y, -z, +z), for neighbours of another LOD.
    pub aprons: [Vec<Patch>; 6],
    /// On the ground that goes on above the chunk's top, for the same.
    pub lids: Vec<Patch>,
}

impl Shape {
    /// All that closes the ground from outside, water too.
    pub fn outside(&self) -> impl Iterator<Item = &Patch> {
        self.surface.iter().chain(&self.seas)
    }

    /// See [`patch::merge`].
    pub fn merge(&mut self) {
        if self.leaves.is_empty() && self.normals.is_empty() {
            patch::merge(&mut self.surface);
        }
        patch::merge(&mut self.clear);
        patch::merge(&mut self.seas);
        self.aprons.iter_mut().for_each(patch::merge);
        patch::merge(&mut self.lids);
    }
}

impl From<Shape> for Mesh {
    fn from(shape: Shape) -> Self {
        let mut patches = shape.surface;
        let mut aprons = [shape.lids.len(); 7];
        for (count, apron) in aprons.iter_mut().zip(&shape.aprons) {
            *count = apron.len();
            patches.extend(apron);
        }
        patches.extend(shape.lids);
        let clear = shape.clear.len();
        patches.extend(shape.clear);
        let seas = shape.seas.len();
        patches.extend(shape.seas);
        Self {
            leaves: shape.leaves,
            normals: shape.normals,
            patches,
            aprons,
            clear,
            seas,
            ..Self::default()
        }
    }
}

/// Reused from chunk to chunk.
pub struct Mesher {
    /// A place in `leaves` per cell, x first, then z and y.
    cells: Vec<u16>,
    /// A bit per x for each z and y.
    solid: Vec<u64>,
    /// The first is an empty one.
    leaves: Vec<Leaf>,
    /// Leaves without a surface.
    plain: HashMap<Link, u16, Quick>,
    corners: Vec<(Moved, u8)>,
    known: Vec<bool>,
    rounded: Vec<Moved>,
    relaxed: Vec<bool>,
    face_normals: HashMap<usize, Option<(Rule, Vec3)>, Quick>,
}

/// What a chunk's cells do not tell.
pub trait Outside {
    /// Colour of a material in a cell, from -2 to 33.
    fn color(&self, cell: [i32; 3], material: u16) -> [u8; 3];

    /// Opacity of a translucent surface. It still closes the cell for collision.
    fn opacity(&self, _material: u16, _color: [u8; 3]) -> Option<u8> {
        None
    }

    /// Does a placed block hold the surrounding corners still?
    fn fixed(&self, _cell: [i32; 3]) -> bool {
        false
    }

    /// Maximum displacement in cells before rounding to the patch grid.
    fn max_move(&self) -> f32 {
        0.32
    }

    fn round(&self, _cell: [i32; 3], _material: u16) -> f32 {
        0.
    }

    /// Optional continuity rule for an opaque face. Coordinates include
    /// the margin so adjacent chunks see the same surrounding faces.
    /// Returning None keeps the existing light behaviour.
    fn surface(&self, _cell: [i32; 3], _side: u8, _material: u16) -> Option<SurfaceStyle> {
        None
    }

    /// How to light this surface. A crown gives its centre in cells.
    fn light(&self, _cell: [i32; 3], _material: u16) -> Light {
        Light::Flat
    }

    fn leaf(&self, _material: u16) -> bool {
        false
    }

    /// Is it water that moves?
    fn waves(&self, _material: u16) -> bool {
        false
    }

    /// Could the ground end just above the chunk's top in this square, in a
    /// neighbour of another LOD?
    fn lid(&self, square: [i32; 2]) -> bool;

    /// Cells that a wall reaches down from this one, within the ground.
    fn walls(&self, cell: [i32; 3]) -> i32;
}

pub enum Light {
    Flat,
    Smooth,
    Crown([f32; 3]),
}

fn face_normal(cell: [i32; 3], side: usize, moved: [Moved; 4]) -> Vec3 {
    let points = std::array::from_fn(|k| patch::place(patch::corner(cell, side, k), moved[k]));
    Vec3::from(patch::normal(points).map(|x| x as f32)).normalize_or_zero()
}

/// Fold the lower half of an octahedron out onto a square. Zero keeps the face normal.
fn direction(n: Vec3) -> u8 {
    let length = n.abs().element_sum();
    if length < 1e-5 {
        return 0;
    }
    let [x, y, z] = (n / length).to_array();
    let fold = |a: f32, b: f32| {
        let v = if y < 0. {
            (1. - b.abs()).copysign(a)
        } else {
            a
        };
        (v * 7.).round() as i32 + 8
    };
    (fold(x, z) | fold(z, x) << 4) as u8
}

/// A bit for each cell of a chunk and its margin.
pub struct Solid(Vec<u64>);

impl Solid {
    pub fn at(&self, cell: [i32; 3]) -> bool {
        self.0[row(cell)] >> (cell[0] + MARGIN) & 1 == 1
    }
}

fn row([_, y, z]: [i32; 3]) -> usize {
    (y + MARGIN) as usize * WIDE + (z + MARGIN) as usize
}

impl Default for Mesher {
    fn default() -> Self {
        Self {
            cells: vec![0; WIDE * WIDE * WIDE],
            solid: vec![0; WIDE * WIDE],
            leaves: Vec::new(),
            plain: HashMap::default(),
            corners: vec![(Moved::new([0.0; 3]), 0); CORNERS * CORNERS * CORNERS],
            known: vec![false; CORNERS * CORNERS * CORNERS],
            rounded: Vec::new(),
            relaxed: Vec::new(),
            face_normals: HashMap::default(),
        }
    }
}

impl Mesher {
    /// Begin a chunk, all empty.
    pub fn clear(&mut self) {
        self.cells.fill(0);
        self.solid.fill(0);
        self.known.fill(false);
        self.plain.clear();
        self.leaves.clear();
        self.leaves.push(Leaf::EMPTY);
    }

    /// Put a node at `min`, `size` cells wide. The margin is from -2 to -1
    /// and from 32 to 33.
    pub fn put(&mut self, tree: &Octree, link: Link, min: [i32; 3], size: i32) {
        if link == Link::EMPTY {
            return;
        }
        if size > 1
            && let Some(children) = tree.children(link)
        {
            let half = size / 2;
            for (i, child) in children.into_iter().enumerate() {
                let min = [0, 1, 2].map(|a| min[a] + (i as i32 >> a & 1) * half);
                self.put(tree, child, min, half);
            }
            return;
        }
        let leaf = self.add(tree, link, min, size);
        self.fill(leaf, min, size);
    }

    /// The same for a node that may be partly or all outside the margin. Goes into
    /// placed nodes.
    pub fn put_part(&mut self, tree: &mut Octree, link: Link, min: [i32; 3], size: i32) {
        let (low, high) = (-MARGIN, CELLS + MARGIN);
        if link == Link::EMPTY || min.iter().any(|v| *v >= high || v + size <= low) {
            return;
        }
        if size > 1 && matches!(tree.node(link), Node::Branch(_) | Node::Placed(_)) {
            let half = size / 2;
            for (i, child) in tree.split(link).into_iter().enumerate() {
                let min = [0, 1, 2].map(|a| min[a] + (i as i32 >> a & 1) * half);
                self.put_part(tree, child, min, half);
            }
            return;
        }
        let leaf = self.add(tree, link, min, size);
        if min.iter().all(|v| *v >= low && v + size <= high) {
            self.fill(leaf, min, size);
            return;
        }
        let [xs, ys, zs] = min.map(|v| v.max(low)..(v + size).min(high));
        for y in ys {
            for z in zs.clone() {
                xs.clone().for_each(|x| self.fill(leaf, [x, y, z], 1));
            }
        }
    }

    /// Take away what is beyond these sides (as bits: -x, +x, -y, +y, -z, +z), so that the
    /// chunk ends there. Full cells that then show get a material by their place.
    pub fn cut(&mut self, tree: &mut Octree, sides: u8, material: impl Fn([i32; 3]) -> u16) {
        for side in (0..6).filter(|side| sides >> side & 1 == 1) {
            let (axis, up) = (side / 2, side & 1 == 1);
            let place = |n: i32, depth: i32| {
                let wide = WIDE as i32;
                let mut cell = [0; 3];
                cell[axis] = if up { CELLS - 1 + depth } else { -depth };
                cell[(axis + 1) % 3] = n % wide - MARGIN;
                cell[(axis + 2) % 3] = n / wide - MARGIN;
                cell
            };
            for n in 0..(WIDE * WIDE) as i32 {
                for depth in 1..=MARGIN {
                    let cell = place(n, depth);
                    let row = row(cell);
                    self.solid[row] &= !(1 << (cell[0] + MARGIN));
                    self.cells[row * WIDE + (cell[0] + MARGIN) as usize] = 0;
                }
                let cell = place(n, 0);
                let leaf = &self.leaves[self.leaf(cell)];
                if leaf.solid && leaf.is_plain() {
                    let link = tree.solid(material(cell));
                    let leaf = self.add(tree, link, cell, 1);
                    self.fill(leaf, cell, 1);
                }
            }
        }
    }

    /// Which cells count as solid.
    pub fn solid(&self) -> Solid {
        Solid(self.solid.clone())
    }

    fn add(&mut self, tree: &Octree, link: Link, min: [i32; 3], size: i32) -> u16 {
        match self.plain.get(&link) {
            Some(&leaf) => leaf,
            None => {
                let new = self.leaves.len() as u16;
                let leaf = Leaf::new(tree, link, min, size, 0);
                if leaf.is_plain() {
                    self.plain.insert(link, new);
                }
                self.leaves.push(leaf);
                new
            }
        }
    }

    fn fill(&mut self, leaf: u16, min: [i32; 3], size: i32) {
        let bits = if self.leaves[leaf as usize].solid {
            ((1u64 << size) - 1) << (min[0] + MARGIN)
        } else {
            0
        };
        for y in min[1]..min[1] + size {
            for z in min[2]..min[2] + size {
                let row = row([0, y, z]);
                self.solid[row] |= bits;
                let first = row * WIDE + (min[0] + MARGIN) as usize;
                self.cells[first..first + size as usize].fill(leaf);
            }
        }
    }

    fn leaf(&self, cell: [i32; 3]) -> usize {
        self.cells[row(cell) * WIDE + (cell[0] + MARGIN) as usize] as usize
    }

    pub fn build(&mut self, tree: &Octree, outside: &impl Outside) -> Shape {
        self.relaxed.fill(false);
        self.face_normals.clear();
        let mut shape = Shape::default();
        let inner = ((1u64 << CELLS) - 1) << MARGIN;
        let [before, after] = [-1, CELLS].map(|x| 1u64 << (x + MARGIN));
        for y in -1..=CELLS {
            for z in -1..=CELLS {
                let at = |y, z| self.solid[row([0, y, z])];
                let here = at(y, z);
                let around = [
                    here << 1,
                    here >> 1,
                    at(y - 1, z),
                    at(y + 1, z),
                    at(y, z - 1),
                    at(y, z + 1),
                ];
                // The apron of cells beside the chunk; none beyond its edges.
                let beyond = |v: i32, axis: usize| match v {
                    -1 => Some(2 * axis),
                    CELLS => Some(2 * axis + 1),
                    _ => None,
                };
                let parts = match (beyond(y, 1), beyond(z, 2)) {
                    (None, None) => [(inner, None), (before, Some(0)), (after, Some(1))],
                    (Some(side), None) | (None, Some(side)) => {
                        [(inner, Some(side)), (0, None), (0, None)]
                    }
                    _ => continue,
                };
                for (mask, apron) in parts {
                    for (side, around) in around.into_iter().enumerate() {
                        let mut open = here & mask & !around;
                        while open != 0 {
                            let cell = [open.trailing_zeros() as i32 - MARGIN, y, z];
                            open &= open - 1;
                            self.side(tree, outside, cell, side, apron, &mut shape);
                        }
                    }
                }
                if y == CELLS - 1 && (0..CELLS).contains(&z) {
                    let mut covered = here & inner & around[3];
                    while covered != 0 {
                        let cell = [covered.trailing_zeros() as i32 - MARGIN, y, z];
                        covered &= covered - 1;
                        if outside.lid([cell[0], z]) {
                            let lid = self.patch(tree, outside, cell, 3).0;
                            shape.lids.push(lid);
                        }
                    }
                }
            }
        }
        shape
    }

    /// A side of a cell, with its moved corners, its normal, its colour and material.
    fn patch(
        &mut self,
        tree: &Octree,
        outside: &impl Outside,
        cell: [i32; 3],
        side: usize,
    ) -> (Patch, [Moved; 4], [u8; 4], [i32; 3], u16) {
        let corners: [_; 4] = std::array::from_fn(|k| patch::corner(cell, side, k));

        let (axis, up) = (side / 2, side & 1 == 1);
        let mut beyond = cell;
        beyond[axis] += if up { 1 } else { -1 };
        let [leaf, other] = [cell, beyond].map(|c| self.leaf(c));
        let [solid, empty] = [leaf, other].map(|l| &self.leaves[l]);
        // As in `contour`: the surface has the material of the cell it is in.
        let near = !empty.is_plain() && !empty.solid && !ends(empty, solid, axis, !up as i32);
        let (of, material) = if near {
            (beyond, empty.material)
        } else {
            (cell, tree.side_material(solid.link, axis, up))
        };
        let material = material.unwrap_or(0);
        let points = corners.map(|c| self.corner(c));
        let original = points.map(|p| p.0);
        let moved = if outside.round(of, material) > 0. {
            std::array::from_fn(|k| self.rounded(corners[k], original[k], outside))
        } else {
            original
        };
        let color = outside.color(of, material);
        (
            Patch::rounded(cell, side, original, moved, color),
            moved,
            points.map(|p| p.1),
            of,
            material,
        )
    }

    // Reuse a face across all of its corners and neighbours.
    fn adjacent_normal(
        &mut self,
        tree: &Octree,
        outside: &impl Outside,
        cell: [i32; 3],
        side: usize,
    ) -> Option<(Rule, Vec3)> {
        let key = (row(cell) * WIDE + (cell[0] + MARGIN) as usize) * 6 + side;
        if let Some(&known) = self.face_normals.get(&key) {
            return known;
        }
        let (patch, moved, _, of, material) = self.patch(tree, outside, cell, side);
        let value = outside
            .surface(of, side as u8, material)
            .filter(|_| {
                outside.opacity(material, patch.color()).is_none()
                    && !(side == 3 && outside.waves(material))
            })
            .map(|style| {
                (
                    style.rule(self.leaves[self.leaf(of)].is_plain()),
                    face_normal(cell, side, moved),
                )
            });
        self.face_normals.insert(key, value);
        value
    }

    // At most twelve faces touch a grid corner. Include the neighbour
    // chunk's margin so a material change across a chunk join is seamless.
    fn smooth_corner(
        &mut self,
        tree: &Octree,
        outside: &impl Outside,
        corner: [i32; 3],
        n: Vec3,
        rule: Rule,
    ) -> u8 {
        let mut sum = Vec3::ZERO;
        for axis in 0..3 {
            for i in 0..4 {
                let mut low = corner;
                low[axis] -= 1;
                low[(axis + 1) % 3] -= i & 1;
                low[(axis + 2) % 3] -= i >> 1;
                let mut high = low;
                high[axis] += 1;
                let up = self.leaves[self.leaf(low)].solid;
                if up == self.leaves[self.leaf(high)].solid {
                    continue;
                }
                let cell = if up { low } else { high };
                let side = 2 * axis + usize::from(up);
                let Some((adjacent, m)) = self.adjacent_normal(tree, outside, cell, side) else {
                    continue;
                };
                if rule.joins(n, adjacent, m) {
                    sum += m;
                }
            }
        }
        direction(sum)
    }

    fn side(
        &mut self,
        tree: &Octree,
        outside: &impl Outside,
        cell: [i32; 3],
        side: usize,
        apron: Option<usize>,
        shape: &mut Shape,
    ) {
        let (patch, moved, directions, of, material) = self.patch(tree, outside, cell, side);
        let color = patch.color();
        if let Some(alpha) = outside.opacity(material, color) {
            // An opaque apron behind the glass would hide the room.
            if apron.is_none() {
                let [r, g, b] = color;
                shape.clear.push(Patch::surface(
                    cell,
                    side,
                    moved,
                    patch::clear([r, g, b, alpha]),
                ));
            }
            return;
        }
        let waves = side == 3 && outside.waves(material);
        let Some(apron) = apron else {
            let all = if waves {
                &mut shape.seas
            } else {
                &mut shape.surface
            };
            if !waves {
                let rule = outside
                    .surface(of, side as u8, material)
                    .map(|style| style.rule(self.leaves[self.leaf(of)].is_plain()));
                let light = if rule.is_some() {
                    Light::Flat
                } else {
                    outside.light(of, material)
                };
                let smooth = rule
                    .filter(|rule| rule.active())
                    .map(|rule| (rule, face_normal(cell, side, moved)));
                if smooth.is_some() || !matches!(light, Light::Flat) || !shape.normals.is_empty() {
                    shape.normals.resize(all.len(), [0; 4]);
                    shape.normals.push(std::array::from_fn(|k| {
                        let corner = patch::corner(cell, side, k);
                        if let Some((rule, n)) = smooth {
                            return self.smooth_corner(tree, outside, corner, n, rule);
                        }
                        match light {
                            Light::Flat => 0,
                            Light::Smooth => directions[k],
                            Light::Crown(middle) => {
                                let point = patch::place(corner, moved[k])
                                    .map(|v| v as f32 / patch::STEPS as f32);
                                direction(Vec3::from(point) - Vec3::from(middle))
                            }
                        }
                    }));
                }
            }
            all.push(patch);
            if !waves && outside.leaf(material) {
                // A corner held by wood or ground stays put on every side that shares it.
                let free = |k| {
                    let at = patch::corner(cell, side, k);
                    (0..8).all(|i| {
                        let near = [0, 1, 2].map(|a| at[a] - ((i >> a) & 1));
                        self.leaves[self.leaf(near)]
                            .material
                            .is_none_or(|m| m == material)
                    })
                };
                let mask = (0..4).fold(0, |bits, k| bits | (u8::from(free(k)) << k));
                let last = all.len() - 1;
                all.swap(shape.leaves.len(), last);
                if !shape.normals.is_empty() {
                    shape.normals.swap(shape.leaves.len(), last);
                }
                shape.leaves.push(mask);
            }
            return;
        };
        // An apron of water has no waves, so it stays a little under the water of the neighbour.
        let (patch, moved) = if waves {
            let moved = moved.map(Moved::sunk);
            (Patch::surface(cell, side, moved, color), moved)
        } else {
            (patch, moved)
        };
        let patches = &mut shape.aprons[apron];
        patches.push(patch);

        let (wall, axis) = (apron / 2, side / 2);
        if wall == 1 || wall == axis {
            return;
        }
        let corners: [_; 4] = std::array::from_fn(|k| patch::corner(cell, side, k));
        let places: [_; 4] = std::array::from_fn(|k| patch::place(corners[k], moved[k]));
        let normal = patch::normal(places);
        for edge in 0..4 {
            let [a, b] = [edge, (edge + 1) % 4];
            // Walls hang from the far edges of upright aprons.
            let far = if apron & 1 == 1 { CELLS + 1 } else { -1 };
            if corners[a][wall] != far || corners[b][wall] != far {
                continue;
            }
            // Into the ground, within the side: down if the edge is not upright.
            // Under a ceiling or beside a cliff there may be air again soon.
            let level = 2 - wall;
            let run = |axis: usize| places[b][axis] - places[a][axis];
            let along = if run(level) != 0 && normal[1] != 0.0 {
                1
            } else {
                level
            };
            let run = run(3 - wall - along);
            if run == 0 || normal[along] == 0.0 {
                continue;
            }
            let down = 2 * along + (normal[along] < 0.0) as usize;
            let length = if down == 2 { outside.walls(cell) } else { 1 };
            // Of the edge and the way down, the first turns to the second one way
            // around the outward direction or the other.
            let cyclic = (along + 1) % 3 == wall;
            let outward = apron & 1 == 1;
            let turned = (run > 0) ^ cyclic ^ outward ^ (down & 1 == 1);
            patches.push(Patch::wall(
                (cell, side, edge),
                [moved[a], moved[b]],
                down,
                length.clamp(1, 63),
                turned,
                normal,
                color,
            ));
        }
    }

    fn rounded(&mut self, corner: [i32; 3], own: Moved, outside: &impl Outside) -> Moved {
        // Leave the overlap with other levels of detail exactly as it was.
        if corner.iter().any(|v| !(2..CELLS - 1).contains(v)) {
            return own;
        }
        if self.rounded.is_empty() {
            self.rounded.resize(self.corners.len(), own);
            self.relaxed.resize(self.corners.len(), false);
        }
        let [x, y, z] = corner.map(|v| (v + 1) as usize);
        let at = (y * CORNERS + z) * CORNERS + x;
        if self.relaxed[at] {
            return self.rounded[at];
        }
        let moved = self.relax(corner, own, outside);
        self.rounded[at] = moved;
        self.relaxed[at] = true;
        moved
    }

    /// Go partway to the mean of the corners joined to this one by an edge.
    /// Always read the old positions so the order of the faces makes no difference.
    fn relax(&mut self, corner: [i32; 3], own: Moved, outside: &impl Outside) -> Moved {
        let mut amount = 1.0f32;
        let mut full = 0u8;
        for i in 0..8 {
            let at = [0, 1, 2].map(|a| corner[a] - 1 + (i >> a & 1));
            let leaf = &self.leaves[self.leaf(at)];
            if let Some(m) = leaf.material {
                amount = amount.min(outside.round(at, m));
                if amount <= 0. {
                    return own;
                }
            }
            if outside.fixed(at) {
                return own;
            }
            full |= u8::from(leaf.solid) << i;
        }
        let steps = patch::STEPS as f32;
        let point = |at, by| Vec3::from(patch::place(at, by).map(|v| v as f32 / steps));
        let here = point(corner, own);
        let mut sum = Vec3::ZERO;
        let mut count = 0.;
        let mut shortest = 1.0f32;
        // An edge lies on the surface if some of its four cells are full and some empty.
        for (axis, low) in [0x55u8, 0x33, 0x0f].into_iter().enumerate() {
            for (mask, step) in [(low, -1), (!low, 1)] {
                if full & mask == 0 || full & mask == mask {
                    continue;
                }
                let mut next = corner;
                next[axis] += step;
                let by = point(next, self.corner(next).0) - here;
                shortest = shortest.min(by.length_squared());
                sum += by;
                count += 1.;
            }
        }
        if count == 0. {
            return own;
        }
        let by = (sum * (amount / count))
            .clamp_length_max((0.32 * shortest.sqrt()).min(outside.max_move()));
        Moved::new((point([0; 3], own) + by).as_dvec3().to_array())
    }

    fn corner(&mut self, corner: [i32; 3]) -> (Moved, u8) {
        let [x, y, z] = corner.map(|v| (v + 1) as usize);
        let at = (y * CORNERS + z) * CORNERS + x;
        if !self.known[at] {
            let around = std::array::from_fn(|i| {
                self.leaf([0, 1, 2].map(|a| corner[a] - 1 + (i as i32 >> a & 1)))
            });
            let (by, out) = place(
                &self.leaves,
                corner,
                &around,
                [true; 3],
                lohko::SETTLE_ROUNDS,
            );
            self.corners[at] = (Moved::new(by), direction(out.as_vec3()));
            self.known[at] = true;
        }
        self.corners[at]
    }
}

#[test]
fn leaves_hold_to_wood() {
    struct Branch;
    impl Outside for Branch {
        fn color(&self, _: [i32; 3], material: u16) -> [u8; 3] {
            [material as u8; 3]
        }
        fn leaf(&self, material: u16) -> bool {
            material == 2
        }
        fn lid(&self, _: [i32; 2]) -> bool {
            false
        }
        fn walls(&self, _: [i32; 3]) -> i32 {
            1
        }
    }
    let mut tree = Octree::new(lohko::Symmetry::None);
    let mut mesher = Mesher::default();
    mesher.clear();
    for material in [1, 2] {
        let link = tree.solid(material);
        mesher.put(&tree, link, [1, i32::from(material), 1], 1);
    }
    let mesh: Mesh = mesher.build(&tree, &Branch).into();
    assert_eq!(mesh.leaves.len(), 5);
    assert!(mesh.surface()[..5].iter().all(|p| p.color() == [2; 3]));
    let mut free: Vec<_> = mesh.leaves.iter().map(|m| m.count_ones()).collect();
    free.sort_unstable();
    assert_eq!(free, [2, 2, 2, 2, 4]);
}

#[test]
fn light_leaves_the_surface_alone() {
    struct Branch(bool);
    impl Outside for Branch {
        fn color(&self, _: [i32; 3], m: u16) -> [u8; 3] {
            [m as u8; 3]
        }
        fn lid(&self, _: [i32; 2]) -> bool {
            false
        }
        fn walls(&self, _: [i32; 3]) -> i32 {
            1
        }
        fn leaf(&self, m: u16) -> bool {
            m == 2
        }
        fn light(&self, _: [i32; 3], m: u16) -> Light {
            match (self.0, m) {
                (true, 1) => Light::Smooth,
                (true, 2) => Light::Crown([5., 5., 5.]),
                _ => Light::Flat,
            }
        }
    }
    let mut tree = Octree::new(lohko::Symmetry::None);
    let mut mesher = Mesher::default();
    mesher.clear();
    for (m, x) in [(3, 1), (1, 3), (2, 8)] {
        let link = tree.solid(m);
        mesher.put(&tree, link, [x, 5, 5], 1);
    }
    let flat: Mesh = mesher.build(&tree, &Branch(false)).into();
    let soft: Mesh = mesher.build(&tree, &Branch(true)).into();
    assert_eq!(flat.patches, soft.patches);
    assert_eq!(flat.leaves, soft.leaves);
    assert!(flat.normals.is_empty());
    assert_eq!(soft.normals.len(), soft.surface().len());
    for (patch, directions) in soft.surface().iter().zip(&soft.normals) {
        match patch.color()[0] {
            1 => assert!(directions.iter().all(|n| *n > 1)),
            2 => assert!(directions.iter().all(|n| n & 15 > 8)),
            _ => assert_eq!(*directions, [0; 4]),
        }
    }
}

#[test]
fn rounding_keeps_the_join_and_the_walls_closed() {
    struct Bank(f32);
    impl Outside for Bank {
        fn color(&self, _: [i32; 3], m: u16) -> [u8; 3] {
            [m as u8; 3]
        }
        fn lid(&self, _: [i32; 2]) -> bool {
            false
        }
        fn walls(&self, _: [i32; 3]) -> i32 {
            1
        }
        fn round(&self, _: [i32; 3], m: u16) -> f32 {
            if m == 1 { self.0 } else { 0. }
        }
        fn fixed(&self, cell: [i32; 3]) -> bool {
            cell == [27, 11, 8]
        }
    }
    let mut tree = Octree::new(lohko::Symmetry::None);
    let mut mesher = Mesher::default();
    let mut edges = HashMap::new();
    for origin in [0, CELLS] {
        mesher.clear();
        // Earth across a chunk boundary, with masonry at one end.
        for x in 26..39 {
            let at = x - origin;
            if !(-MARGIN..CELLS + MARGIN).contains(&at) {
                continue;
            }
            let link = tree.solid(if x == 38 { 2 } else { 1 });
            for z in 8..12 {
                for y in 7..11 {
                    mesher.put(&tree, link, [at, y, z], 1);
                }
            }
        }
        let flat = mesher.build(&tree, &Bank(0.));
        let soft = mesher.build(&tree, &Bank(0.8));
        assert_eq!(flat.aprons, soft.aprons);
        assert!(!soft.aprons[usize::from(origin == 0)].is_empty());
        assert_ne!(flat.surface, soft.surface);
        assert_eq!(flat.surface.len(), soft.surface.len());
        for (old, new) in flat.surface.iter().zip(&soft.surface) {
            if old.color() == [2; 3] {
                assert_eq!(old, new);
            }
            for triangle in new.shifted([origin, 0, 0]) {
                let points = triangle.map(|p| p.map(f32::to_bits));
                for k in 0..3 {
                    let mut edge = [points[k], points[(k + 1) % 3]];
                    edge.sort();
                    *edges.entry(edge).or_insert(0) += 1;
                }
            }
        }
        if origin == 0 {
            let at = [27, 11, 8];
            assert_eq!(
                mesher.rounded(at, Moved::new([0.; 3]), &Bank(0.8)),
                Moved::new([0.; 3])
            );
        }
    }
    assert!(edges.values().all(|n| *n == 2));
}
