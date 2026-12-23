//! Dual contouring for the chunks of the huge terrain. Does the same as
//! [`crate::contour`], but for cells of one size in a grid of 32 per side, which
//! makes it quick, and gives patches for the GPU.
//!
//! A margin of one cell around the chunk makes neighbours of the same LOD meet
//! exactly. Those of another LOD differ slightly, so corners on the chunk's upright
//! sides stay on them, and walls and lids close what is left open.

use std::collections::HashMap;

use atom::{Link, Octree};

use crate::{
    contour::{Leaf, Quick, ends, place},
    patch::{self, Moved, Patch},
    terrain::CHUNK_CELLS,
};

const CELLS: i32 = CHUNK_CELLS as i32;
/// Cells per side with the margin.
const WIDE: usize = CELLS as usize + 2;
/// Corners per side of the chunk.
const CORNERS: usize = CELLS as usize + 1;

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
    /// Colour of a material in the square at x and z, from -1 to 32.
    fn color(&self, square: [i32; 2], material: u16) -> [u8; 3];

    /// Could the ground end just above the chunk's top in this square, in a
    /// neighbour of another LOD?
    fn lid(&self, square: [i32; 2]) -> bool;

    /// Cells that walls reach down.
    fn walls(&self) -> i32;
}

fn row([_, y, z]: [i32; 3]) -> usize {
    (y + 1) as usize * WIDE + (z + 1) as usize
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

    /// Put a node at `min`, `size` cells wide. The margin is at -1 and 32.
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
        let leaf = match self.plain.get(&link) {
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
        };
        let bits = if self.leaves[leaf as usize].solid {
            ((1u64 << size) - 1) << (min[0] + 1)
        } else {
            0
        };
        for y in min[1]..min[1] + size {
            for z in min[2]..min[2] + size {
                let row = row([0, y, z]);
                self.solid[row] |= bits;
                let first = row * WIDE + (min[0] + 1) as usize;
                self.cells[first..first + size as usize].fill(leaf);
            }
        }
    }

    fn leaf(&self, cell: [i32; 3]) -> usize {
        self.cells[row(cell) * WIDE + (cell[0] + 1) as usize] as usize
    }

    pub fn build(&mut self, tree: &Octree, outside: &impl Outside) -> Vec<Patch> {
        let mut patches = Vec::new();
        let inner = ((1u64 << CELLS) - 1) << 1;
        for y in 0..CELLS {
            for z in 0..CELLS {
                let at = |y, z| self.solid[row([0, y, z])];
                let here = at(y, z);
                let solid = here & inner;
                if solid == 0 {
                    continue;
                }
                let around = [
                    here << 1,
                    here >> 1,
                    at(y - 1, z),
                    at(y + 1, z),
                    at(y, z - 1),
                    at(y, z + 1),
                ];
                for (side, around) in around.into_iter().enumerate() {
                    let mut open = solid & !around;
                    while open != 0 {
                        let cell = [open.trailing_zeros() as i32 - 1, y, z];
                        open &= open - 1;
                        self.side(tree, outside, cell, side, &mut patches);
                    }
                }
                if y == CELLS - 1 {
                    let mut covered = solid & around[3];
                    while covered != 0 {
                        let cell = [covered.trailing_zeros() as i32 - 1, y, z];
                        covered &= covered - 1;
                        if outside.lid([cell[0], z]) {
                            self.side(tree, outside, cell, 3, &mut patches);
                        }
                    }
                }
            }
        }
        patches
    }

    fn side(
        &mut self,
        tree: &Octree,
        outside: &impl Outside,
        cell: [i32; 3],
        side: usize,
        patches: &mut Vec<Patch>,
    ) {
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
        let color = if near {
            outside.color([beyond[0], beyond[2]], empty.material.unwrap_or(0))
        } else {
            let material = tree.side_material(solid.link, axis, up).unwrap_or(0);
            outside.color([cell[0], cell[2]], material)
        };
        patches.push(Patch::surface(cell, side, moved, color));

        for edge in 0..4 {
            let [a, b] = [edge, (edge + 1) % 4];
            // Walls stand on the chunk's upright sides.
            let Some(wall) = [0, 2].into_iter().find(|&w| {
                let at = corners[a][w];
                w != axis && at == corners[b][w] && (at == 0 || at == CELLS)
            }) else {
                continue;
            };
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
            let length = if down == 2 { outside.walls() } else { 1 };
            // Of the edge and the way down, the first turns to the second one way
            // around the outward direction or the other.
            let cyclic = (along + 1) % 3 == wall;
            let outward = corners[a][wall] == CELLS;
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
        let [x, y, z] = corner.map(|v| v as usize);
        let at = (y * CORNERS + z) * CORNERS + x;
        if !self.known[at] {
            let around = std::array::from_fn(|i| {
                self.leaf([0, 1, 2].map(|a| corner[a] - 1 + (i as i32 >> a & 1)))
            });
            // Up and down, lids are enough, and gentle slopes could not end on
            // the side.
            let free = [0, 1, 2].map(|a| a == 1 || (corner[a] != 0 && corner[a] != CELLS));
            self.corners[at] = Moved::new(place(&self.leaves, corner, &around, free));
            self.known[at] = true;
        }
        self.corners[at]
    }
}
