//! The whole surface of an octree of plain cubes at once, at its finest, as few flat
//! rectangles as can be. For worlds small enough not to need chunks, which would draw
//! more to close the borders between them.

use std::collections::HashMap;

use lohko::{Link, Node, Octree};

use crate::{contour::Quick, patch::Patch};

/// Cells per side, at most: what a patch has room for.
pub const LEVELS: u8 = 10;
/// Rows of cells before they are put together, and rectangles after. With more it is
/// better to draw less of what is far away, so in chunks.
const ROWS: usize = 4_000_000;
const PATCHES: usize = 500_000;

/// The sides of cells that can be seen, in rows of cells: from high bits the side (3), the
/// layer (10), the material (16), and the row's line, start and length less one (10
/// each).
struct Rows<'a> {
    tree: &'a Octree,
    rows: Vec<u64>,
    /// Is it solid throughout, of any materials?
    full: HashMap<Link, bool, Quick>,
    /// Something here is not a plain cube, or too much.
    failed: bool,
}

const LINE: u32 = 20;
const START: u32 = 10;
const TEN: u64 = (1 << 10) - 1;

impl Rows<'_> {
    fn full(&mut self, link: Link) -> bool {
        let Some(children) = self.tree.children(link) else {
            return link != Link::EMPTY;
        };
        if let Some(full) = self.full.get(&link) {
            return *full;
        }
        let full = children.into_iter().all(|child| self.full(child));
        self.full.insert(link, full);
        full
    }

    /// All between the cells of a node, which is `size` cells wide.
    fn within(&mut self, link: Link, min: [u32; 3], size: u32) {
        if self.failed || self.full(link) {
            return;
        }
        let Some(children) = self.tree.children(link) else {
            return;
        };
        if size < 2 {
            self.failed = true;
            return;
        }
        let half = size / 2;
        for (i, child) in children.into_iter().enumerate() {
            let at = [0, 1, 2].map(|a| min[a] + (i as u32 >> a & 1) * half);
            self.within(child, at, half);
            for axis in 0..3 {
                if i >> axis & 1 == 1 {
                    self.between(axis, [children[i ^ 1 << axis], child], at, half);
                }
            }
        }
    }

    /// Between two nodes, the second farther along an axis and with its corner at `at`.
    fn between(&mut self, axis: usize, pair: [Link; 2], at: [u32; 3], size: u32) {
        if self.failed || pair == [Link::EMPTY; 2] || pair.iter().all(|l| self.full(*l)) {
            return;
        }
        let parts = pair.map(|link| self.tree.children(link));
        if parts == [None; 2] {
            // One is empty, or both would be full.
            let up = pair[1] == Link::EMPTY;
            let Node::Solid(material) = self.tree.node(pair[!up as usize]) else {
                self.failed = true;
                return;
            };
            let layer = at[axis] - up as u32;
            let [start, line] = [1, 2].map(|by| at[(axis + by) % 3]);
            let side = (2 * axis + up as usize) as u64;
            let first = side << 56
                | (layer as u64) << 46
                | (material as u64) << 30
                | (start as u64) << START
                | (size - 1) as u64;
            let lines = line as u64..(line + size) as u64;
            self.rows.extend(lines.map(|line| first | line << LINE));
            self.failed |= self.rows.len() > ROWS;
            return;
        }
        if size < 2 {
            self.failed = true;
            return;
        }
        let half = size / 2;
        for i in (0..8).filter(|i| i >> axis & 1 == 0) {
            let [below, above] = [i | 1 << axis, i];
            let part = |k: usize, i: usize| parts[k].map_or(pair[k], |children| children[i]);
            let at = [0, 1, 2].map(|a| at[a] + (i as u32 >> a & 1) * half);
            self.between(axis, [part(0, below), part(1, above)], at, half);
        }
    }
}

/// Rectangles for all that can be seen of a root that is 2^`levels` cells wide. None if it
/// has other than plain cubes of at least a cell, or if it is too much.
pub fn surface(
    tree: &Octree,
    root: Link,
    levels: u8,
    color: &dyn Fn(u16) -> [u8; 3],
) -> Option<Vec<Patch>> {
    if levels > LEVELS {
        return None;
    }
    let size = 1 << levels;
    let mut found = Rows {
        tree,
        rows: Vec::new(),
        full: HashMap::default(),
        failed: false,
    };
    found.within(root, [0; 3], size);
    for axis in 0..3 {
        let mut far = [0; 3];
        found.between(axis, [Link::EMPTY, root], far, size);
        far[axis] = size;
        found.between(axis, [root, Link::EMPTY], far, size);
    }
    if found.failed {
        return None;
    }
    let mut rows = found.rows;

    // Rows that go on in the same line become one.
    rows.sort_unstable();
    rows.dedup_by(|next, row| {
        let goes_on = *next >> START == (*row >> START) + (*row & TEN) + 1;
        // The start may not carry over to the next line.
        let same_line = *next >> LINE == *row >> LINE;
        if goes_on && same_line {
            *row += (*next & TEN) + 1;
        }
        goes_on && same_line
    });
    // Then equal ones in lines that follow each other, with the line last.
    for row in &mut rows {
        let line = *row >> LINE & TEN;
        *row = *row >> 30 << 30 | (*row & ((1 << LINE) - 1)) << 10 | line;
    }
    rows.sort_unstable();
    let mut patches = Vec::new();
    let mut rest = &rows[..];
    while let Some(first) = rest.first() {
        let count = rest
            .iter()
            .zip(*first..)
            .take_while(|(row, next)| **row == *next && *row >> 10 == first >> 10)
            .count();
        rest = &rest[count..];
        let ten = |at: u32| (first >> at & TEN) as u32;
        let side = (first >> 56) as usize;
        let axis = side / 2;
        let mut cell = [0; 3];
        cell[axis] = ten(46);
        cell[(axis + 1) % 3] = ten(20);
        cell[(axis + 2) % 3] = ten(0);
        let wide = [ten(10) + 1, count as u32];
        let color = color((first >> 30) as u16);
        patches.push(Patch::rectangle(levels, cell, side, wide, color));
        if patches.len() > PATCHES {
            return None;
        }
    }
    Some(patches)
}
