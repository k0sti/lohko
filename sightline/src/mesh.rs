//! The faces of a brick as few rectangles, found in masks of 64 bits.

use glam::IVec3;

use crate::world::COLUMN;

/// Brick, side, how deep in the brick, first cell along, and width and height less one, in
/// 14 + 3 + 3 + 6 + 3 + 3 bits.
pub type Quad = u32;

pub fn side(q: Quad) -> usize {
    (q >> 14 & 7) as usize
}

/// Lowest cell in the brick, and how many in both directions along the side.
pub fn extent(q: Quad) -> (IVec3, i32, i32) {
    let axis = side(q) / 2;
    let (u, v) = ALONG[axis];
    let at = |by: u32| (q >> by & 7) as i32;
    let mut p = IVec3::ZERO;
    (p[axis], p[u], p[v]) = (at(17), at(20), at(23));
    (p, at(26) + 1, at(29) + 1)
}

/// The two axes along a side.
pub const ALONG: [(usize, usize); 3] = [(1, 2), (0, 2), (0, 1)];

/// What is in front of each cell on a side. `beyond` is the next brick.
pub fn front(solid: &[u64; 8], beyond: &[u64; 8], side: u8) -> [u64; 8] {
    std::array::from_fn(|z| match side {
        0 => solid[z] << 1 & !COLUMN | beyond[z] >> 7 & COLUMN,
        1 => solid[z] >> 1 & !(COLUMN << 7) | (beyond[z] & COLUMN) << 7,
        2 => solid[z] << 8 | beyond[z] >> 56,
        3 => solid[z] >> 8 | beyond[z] << 56,
        4 => if z > 0 { solid[z - 1] } else { beyond[7] },
        _ => if z < 7 { solid[z + 1] } else { beyond[0] },
    })
}

/// One of the eight planes along an axis, as rows of eight bits in the order of [`ALONG`].
fn plane(cells: &[u64; 8], axis: u8, k: usize) -> u64 {
    if axis == 2 {
        return cells[k];
    }
    let mut out = 0;
    for (z, slice) in cells.iter().enumerate() {
        let row = if axis == 1 {
            slice >> (8 * k) & 255
        } else {
            (slice >> k & COLUMN).wrapping_mul(0x0102_0408_1020_4080) >> 56
        };
        out |= row << (8 * z);
    }
    out
}

fn cover(at: u32, width: u32, height: u32) -> u64 {
    let row = (1u64 << width) - 1;
    (row * (COLUMN >> (8 * (8 - height)))) << at
}

/// The largest of two rectangles from the first cell of `wanted`, over `allowed`.
fn grow(wanted: u64, allowed: u64) -> (u32, u32, u32) {
    let at = wanted.trailing_zeros();
    let (u, v) = (at & 7, at >> 3);
    let fits = |w, h| u + w <= 8 && v + h <= 8 && cover(at, w, h) & !allowed == 0;
    let more = |mut w: u32, mut h: u32, wide: bool| {
        while if wide { fits(w + 1, h) } else { fits(w, h + 1) } {
            if wide { w += 1 } else { h += 1 }
        }
        (w, h)
    };
    let (w, h) = more(1, 1, true);
    let a = more(w, h, false);
    let (w, h) = more(1, 1, false);
    let b = more(w, h, true);
    let gain = |(w, h)| (cover(at, w, h) & wanted).count_ones();
    let (w, h) = if gain(a) >= gain(b) { a } else { b };
    (at, w, h)
}

/// All faces of a brick on the `sides` asked for. `beside` gives the cells of the next brick, or
/// none if those are of another size. Then faces there are kept, as gaps could be between them.
pub fn faces<'a>(solid: &[u64; 8], sides: u8, beside: impl Fn(u8) -> Option<&'a [u64; 8]>, out: &mut Vec<Quad>) {
    for side in (0..6).filter(|s| sides >> s & 1 == 1) {
        let axis = side / 2;
        let front = front(solid, beside(side).unwrap_or(&[0; 8]), side);
        let open = std::array::from_fn(|z| solid[z] & !front[z]);
        for k in 0..8 {
            let mut wanted = plane(&open, axis, k);
            if wanted == 0 {
                continue;
            }
            // Nobody sees what is right behind something solid, so a rectangle may go on there.
            let allowed = wanted | plane(&front, axis, k);
            while wanted != 0 {
                let (at, width, height) = grow(wanted, allowed);
                wanted &= !cover(at, width, height);
                out.push((side as u32) << 14 | (k as u32) << 17 | at << 20 | (width - 1) << 26 | (height - 1) << 29);
            }
        }
    }
}

/// Which parts of a buffer have to be sent to the graphics card.
#[derive(Default)]
pub struct Dirty {
    marked: Vec<bool>,
    list: Vec<u32>,
}

impl Dirty {
    pub fn mark(&mut self, i: usize) {
        if i >= self.marked.len() {
            self.marked.resize(i + 1, false);
        }
        if !std::mem::replace(&mut self.marked[i], true) {
            self.list.push(i as u32);
        }
    }

    /// First and count of each stretch. Short gaps are sent along.
    pub fn take(&mut self) -> Vec<u32> {
        self.list.sort_unstable();
        let mut out: Vec<u32> = Vec::new();
        for i in self.list.drain(..) {
            self.marked[i as usize] = false;
            if let [.., first, count] = &mut out[..]
                && i <= *first + *count + 2
            {
                *count = i - *first + 1;
            } else {
                out.extend([i, 1]);
            }
        }
        out
    }
}

/// Rectangles that are sent together.
pub const PAGE: usize = 256;

/// The rectangles to draw, without gaps between them, and where each came from.
#[derive(Default)]
pub struct Mesh {
    pub quads: Vec<Quad>,
    /// Which of its brick's rectangles each is.
    which: Vec<u32>,
    bricks: Vec<Vec<u32>>,
    pub dirty: Dirty,
}

impl Mesh {
    pub fn add(&mut self, brick: u32, faces: &[Quad]) {
        if brick as usize >= self.bricks.len() {
            self.bricks.resize(brick as usize + 1, vec![]);
        }
        for q in faces {
            let at = self.quads.len();
            self.which.push(self.bricks[brick as usize].len() as u32);
            self.bricks[brick as usize].push(at as u32);
            self.quads.push(q | brick);
            self.dirty.mark(at / PAGE);
        }
    }

    pub fn remove(&mut self, brick: u32) {
        while let Some(at) = self.bricks[brick as usize].pop() {
            let at = at as usize;
            self.quads.swap_remove(at);
            self.which.swap_remove(at);
            if let Some(q) = self.quads.get(at) {
                self.bricks[(q & 0x3fff) as usize][self.which[at] as usize] = at as u32;
                self.dirty.mark(at / PAGE);
            }
        }
    }

    /// One of a brick's rectangles, by any number.
    pub fn any(&self, brick: u32, n: usize) -> Option<Quad> {
        let all = &self.bricks[brick as usize];
        Some(self.quads[all[n.checked_rem(all.len())?] as usize])
    }
}
