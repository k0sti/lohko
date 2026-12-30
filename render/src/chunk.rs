//! Dual contouring for chunks. Does the same as
//! [`crate::contour`], but for cells of one size in a grid of 32 per side, which
//! makes it quick, and gives patches for the GPU.
//!
//! A margin of cells around the chunk makes neighbours of the same LOD meet
//! exactly. Those of another LOD differ slightly. For them, each side has an apron:
//! the surface goes on for a cell, and walls and lids close what is left open.

use std::collections::HashMap;

use lohko::{Link, Node, Octree};

use crate::{
    contour::{Leaf, Quick, ends, place},
    mesh::Mesh,
    patch::{self, CHUNK_CELLS, Moved, Patch},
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
        if self.leaves.is_empty() {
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
    corners: Vec<Moved>,
    known: Vec<bool>,
}

/// What a chunk's cells do not tell.
pub trait Outside {
    /// Colour of a material in a cell, from -2 to 33.
    fn color(&self, cell: [i32; 3], material: u16) -> [u8; 3];

    /// Opacity of a translucent surface. It still closes the cell for collision.
    fn opacity(&self, _material: u16, _color: [u8; 3]) -> Option<u8> {
        None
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
            corners: vec![Moved::new([0.0; 3]); CORNERS * CORNERS * CORNERS],
            known: vec![false; CORNERS * CORNERS * CORNERS],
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
    ) -> (Patch, [Moved; 4], [f64; 3], [u8; 3], u16) {
        let corners: [_; 4] = std::array::from_fn(|k| patch::corner(cell, side, k));
        let moved = corners.map(|c| self.corner(c));
        let places: [_; 4] = std::array::from_fn(|k| patch::place(corners[k], moved[k]));
        let normal = patch::normal(places);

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
        let color = outside.color(of, material);
        (
            Patch::surface(cell, side, moved, color),
            moved,
            normal,
            color,
            material,
        )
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
        let (patch, moved, normal, color, material) = self.patch(tree, outside, cell, side);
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

    fn corner(&mut self, corner: [i32; 3]) -> Moved {
        let [x, y, z] = corner.map(|v| (v + 1) as usize);
        let at = (y * CORNERS + z) * CORNERS + x;
        if !self.known[at] {
            let around = std::array::from_fn(|i| {
                self.leaf([0, 1, 2].map(|a| corner[a] - 1 + (i as i32 >> a & 1)))
            });
            self.corners[at] = Moved::new(place(&self.leaves, corner, &around, [true; 3]));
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
