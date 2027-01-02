//! Faces as few rectangles. In a brick they are found in masks of 64 bits. Tiles that cover a
//! whole side of a brick join four by four, as far up as they can.

use glam::IVec3;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::world::{Place, World};

/// Corner in cells of its level, then how it is made: side, level, width, height and doublings in
/// 3 + 3 + 3 + 3 + 4 bits.
pub type Quad = [u16; 4];

fn quad(level: u8, side: u8, p: IVec3, width: u32, height: u32, doubled: u16) -> Quad {
    let how = side as u16 | (level as u16) << 3 | (width as u16 - 1) << 6 | (height as u16 - 1) << 9;
    [p.x as u16, p.y as u16, p.z as u16, how | doubled << 12]
}

pub fn side(q: Quad) -> usize {
    (q[3] & 7) as usize
}

pub fn level(q: Quad) -> u8 {
    (q[3] >> 3 & 7) as u8
}

fn doubled(q: Quad) -> u16 {
    q[3] >> 12
}

pub fn extent(q: Quad) -> (i32, i32) {
    let at = |by: u16| (((q[3] >> by & 7) + 1) << doubled(q)) as i32;
    (at(6), at(9))
}

/// The two axes along a side.
pub const ALONG: [(usize, usize); 3] = [(1, 2), (0, 2), (0, 1)];

const WHOLE: u16 = 0o77 << 6;

fn whole(q: Quad) -> bool {
    q[3] & WHOLE == WHOLE
}

const COLUMN: u64 = 0x0101_0101_0101_0101;

/// What is in front of each cell on a side. `beyond` is the next brick.
fn front(solid: &[u64; 8], beyond: &[u64; 8], side: u8) -> [u64; 8] {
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

/// All faces of a brick on the `sides` asked for. Beyond a side in `finer` are smaller cells,
/// which may leave gaps where a cell of this size counts as solid, so faces there are kept.
pub fn faces(world: &World, place: Place, sides: u8, finer: u8, out: &mut Vec<Quad>) {
    let solid = world.solid(place);
    for side in (0..6).filter(|s| sides >> s & 1 == 1) {
        let axis = side / 2;
        let mut next = place;
        next.at[axis as usize] += if side & 1 == 1 { 1 } else { -1 };
        let none = [0; 8];
        let beyond = if finer >> side & 1 == 1 { &none } else { world.solid(next) };
        let front = front(solid, beyond, side);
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
                let (u, v) = ALONG[axis as usize];
                let mut p = place.at * 8;
                p[axis as usize] += k as i32;
                p[u] += (at & 7) as i32;
                p[v] += (at >> 3) as i32;
                out.push(quad(place.level, side, p, width, height, 0));
            }
        }
    }
}

#[derive(Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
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

pub const PAGE: usize = 128;

/// The rectangles to draw, without gaps between them, and where each came from.
#[derive(Default)]
pub struct Mesh {
    pub quads: Vec<Quad>,
    /// Brick, and which of its rectangles. Whole tiles are in `tiles` instead.
    owners: Vec<(u32, u32)>,
    bricks: Vec<Vec<u32>>,
    own_tiles: Vec<Vec<Quad>>,
    tiles: HashMap<u64, u32, BuildHasherDefault<Quick>>,
    /// How many times tiles may join.
    pub joins: u16,
    pub dirty: Dirty,
}

fn key(q: Quad) -> u64 {
    q.iter().fold(0, |k, n| k << 16 | *n as u64)
}

fn parent(mut q: Quad) -> Quad {
    let (u, v) = ALONG[side(q) / 2];
    let low = !((16 << doubled(q)) - 1);
    q[u] &= low;
    q[v] &= low;
    q[3] += 1 << 12;
    q
}

fn children(mut q: Quad) -> [Quad; 4] {
    let (u, v) = ALONG[side(q) / 2];
    q[3] -= 1 << 12;
    let half = 8 << doubled(q);
    [(0, 0), (half, 0), (0, half), (half, half)].map(|(a, b)| {
        let mut c = q;
        c[u] += a;
        c[v] += b;
        c
    })
}

impl Mesh {
    pub fn new(joins: u16) -> Self {
        Self { joins, ..Self::default() }
    }

    fn push(&mut self, q: Quad, owner: (u32, u32)) -> u32 {
        let at = self.quads.len();
        self.quads.push(q);
        self.owners.push(owner);
        self.dirty.mark(at / PAGE);
        at as u32
    }

    fn pull(&mut self, at: u32) {
        let at = at as usize;
        self.quads.swap_remove(at);
        self.owners.swap_remove(at);
        if let Some(&q) = self.quads.get(at) {
            if whole(q) {
                self.tiles.insert(key(q), at as u32);
            } else {
                let (brick, i) = self.owners[at];
                self.bricks[brick as usize][i as usize] = at as u32;
            }
            self.dirty.mark(at / PAGE);
        }
    }

    fn join(&mut self, mut q: Quad) {
        while doubled(q) < self.joins {
            let parent = parent(q);
            let others = children(parent).into_iter().filter(|c| *c != q);
            if !others.clone().all(|c| self.tiles.contains_key(&key(c))) {
                break;
            }
            for c in others {
                let at = self.tiles.remove(&key(c)).unwrap();
                self.pull(at);
            }
            q = parent;
        }
        let at = self.push(q, (0, 0));
        self.tiles.insert(key(q), at);
    }

    fn leave(&mut self, tile: Quad) {
        let mut way = vec![tile];
        while !self.tiles.contains_key(&key(way[way.len() - 1])) {
            way.push(parent(way[way.len() - 1]));
        }
        let at = self.tiles.remove(&key(way.pop().unwrap())).unwrap();
        self.pull(at);
        while let Some(q) = way.pop() {
            for c in children(parent(q)).into_iter().filter(|c| *c != q) {
                let at = self.push(c, (0, 0));
                self.tiles.insert(key(c), at);
            }
        }
    }

    pub fn add(&mut self, brick: u32, faces: &[Quad]) {
        if brick as usize >= self.bricks.len() {
            self.bricks.resize(brick as usize + 1, vec![]);
            self.own_tiles.resize(brick as usize + 1, vec![]);
        }
        for &q in faces {
            if whole(q) {
                self.own_tiles[brick as usize].push(q);
                self.join(q);
            } else {
                let at = self.push(q, (brick, self.bricks[brick as usize].len() as u32));
                self.bricks[brick as usize].push(at);
            }
        }
    }

    pub fn remove(&mut self, brick: u32) {
        while let Some(at) = self.bricks[brick as usize].pop() {
            self.pull(at);
        }
        while let Some(q) = self.own_tiles[brick as usize].pop() {
            self.leave(q);
        }
    }

    /// One of a brick's own rectangles, by any number.
    pub fn any(&self, brick: u32, n: usize) -> Option<Quad> {
        let (small, tiles) = (&self.bricks[brick as usize], &self.own_tiles[brick as usize]);
        let n = n.checked_rem(small.len() + tiles.len())?;
        Some(small.get(n).map_or_else(|| tiles[n - small.len()], |at| self.quads[*at as usize]))
    }
}
