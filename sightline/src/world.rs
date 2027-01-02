//! Land in tiles of 64 x 64 columns, made when a ray wants them. Tiles of level L have cells 2^L
//! wide. Each tile has its cells in bricks of 8 x 8 x 8, so rays step over empty ones whole.

use glam::{DVec3, IVec3, Vec3};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::source::Source;

pub const AIR: u8 = 0;
pub const HEIGHT: i32 = 128;
/// The coarsest level. Its tiles are made all around, so there is always something to see.
pub const TOP: u8 = 3;
/// Columns of a tile, and with those around it.
pub const WIDE: usize = 66;

pub const COLUMN: u64 = 0x0101_0101_0101_0101;
const FULL: [u64; 8] = [!0; 8];
const NONE: [u64; 8] = [0; 8];

/// Level, and place among tiles of that level.
pub type Key = (u8, i32, i32);

const EMPTY: u16 = 0x8000;

#[derive(Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n.into());
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

pub type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// A brick's place: its level, and its corner in bricks of that level.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Place {
    pub level: u8,
    pub at: IVec3,
}

impl Place {
    /// Width in the finest cells.
    pub fn size(self) -> i32 {
        8 << self.level
    }

    pub fn corner(self) -> IVec3 {
        self.at * self.size()
    }

    /// Lowest and highest corner from a point.
    pub fn from(self, eye: DVec3) -> (Vec3, Vec3) {
        let low = (self.corner().as_dvec3() - eye).as_vec3();
        (low, low + self.size() as f32)
    }

    pub fn tile(self) -> Key {
        (self.level, self.at.x >> 3, self.at.z >> 3)
    }

    /// Which of the tile's bricks it is.
    pub fn index(self) -> usize {
        ((self.at.x & 7) + 8 * ((self.at.z & 7) + 8 * self.at.y)) as usize
    }
}

pub fn inside(c: IVec3) -> usize {
    ((c.x & 7) + 8 * ((c.y & 7) + 8 * (c.z & 7))) as usize
}

pub struct Tile {
    pub key: Key,
    /// For each brick, 1 if full and nothing of it seen, or else which of those below. If it is empty,
    /// [`EMPTY`] and how many bricks away the nearest other one in the tile is.
    bricks: Vec<u16>,
    /// One bit for each cell: 64 for each z, and in it eight for each y.
    solid: Vec<[u64; 8]>,
    /// Materials of cells that have air beside them. Others have 0.
    cells: Vec<[u8; 512]>,
    /// How high each column is, and the highest, in cells.
    heights: Vec<u8>,
    top: u8,
    /// The number of each brick that is drawn, or 0.
    pub live: Vec<u16>,
    /// The last frame that a ray met it.
    pub used: u32,
}

/// Spreads eight bits to one in each byte.
const SPREAD: [u64; 256] = {
    let mut all = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut b = 0;
        while b < 8 {
            all[i] |= ((i as u64 >> b) & 1) << (8 * b);
            b += 1;
        }
        i += 1;
    }
    all
};

impl Tile {
    /// From columns of bits, the lowest first, with one more column on all sides, and the
    /// materials of cells in them by x, y and z.
    pub fn new(key: Key, columns: &[u128], mut material: impl FnMut(usize, i32, usize) -> u8) -> Self {
        let tall = (HEIGHT >> key.0) as usize;
        let count = 64 * tall.div_ceil(8);
        let mut tile = Self {
            key,
            bricks: vec![0; count],
            solid: vec![NONE, FULL],
            cells: vec![[AIR; 512]; 2],
            heights: vec![0; 64 * 64],
            top: 0,
            live: vec![0; count],
            used: 0,
        };
        let column = |x: usize, z: usize| columns[x + WIDE * z];
        // Bits with air beside them.
        let open: Vec<u128> = (0..64 * 64)
            .map(|i| {
                let (x, z) = (i % 64 + 1, i / 64 + 1);
                let c = column(x, z);
                let beside = column(x - 1, z) & column(x + 1, z) & column(x, z - 1) & column(x, z + 1);
                c & !(beside & (c << 1 | 1) & c >> 1)
            })
            .collect();
        for (i, height) in tile.heights.iter_mut().enumerate() {
            *height = 128 - column(i % 64 + 1, i / 64 + 1).leading_zeros() as u8;
        }
        tile.top = tile.heights.iter().copied().max().unwrap();
        for b in 0..count {
            let (bx, bz, by) = (b % 8 * 8, b / 8 % 8 * 8, b / 64 * 8);
            if by >= tile.top as usize {
                break;
            }
            let (mut solid, mut seen) = (NONE, 0);
            for z in 0..8 {
                for x in 0..8 {
                    let bits = (column(bx + x + 1, bz + z + 1) >> by) as u8;
                    solid[z] |= SPREAD[bits as usize] << x;
                    seen |= (open[bx + x + 64 * (bz + z)] >> by) as u8;
                }
            }
            if solid == NONE {
                continue;
            }
            tile.bricks[b] = 1;
            if solid == FULL && seen == 0 {
                continue;
            }
            tile.bricks[b] = tile.cells.len() as u16;
            let mut cells = [AIR; 512];
            for z in 0..8 {
                for x in 0..8 {
                    let mut bits = (open[bx + x + 64 * (bz + z)] >> by) as u8;
                    while bits != 0 {
                        let y = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        cells[x + 8 * (y + 8 * z)] = material(bx + x, (by + y) as i32, bz + z);
                    }
                }
            }
            tile.solid.push(solid);
            tile.cells.push(cells);
        }
        tile.measure();
        tile
    }

    /// How far it is empty around each empty brick.
    fn measure(&mut self) {
        let tall = self.bricks.len() as i32 / 64;
        let index = |p: IVec3| (p.x + 8 * (p.z + 8 * p.y)) as usize;
        let mut away: Vec<u16> = self.bricks.iter().map(|b| if b & !EMPTY == 0 || b & EMPTY != 0 { 64 } else { 0 }).collect();
        // Once forwards and once back, from the thirteen that came before.
        for back in [false, true] {
            for n in 0..away.len() as i32 {
                let n = if back { away.len() as i32 - 1 - n } else { n };
                let p = IVec3::new(n & 7, n >> 6, n >> 3 & 7);
                for i in 0..13 {
                    let by = IVec3::new(i % 3 - 1, i / 9 - 1, i / 3 % 3 - 1);
                    let q = if back { p - by } else { p + by };
                    if q.cmpge(IVec3::ZERO).all() && q.cmplt(IVec3::new(8, tall, 8)).all() {
                        away[n as usize] = away[n as usize].min(away[index(q)] + 1);
                    }
                }
            }
        }
        for (b, away) in self.bricks.iter_mut().zip(away) {
            if away != 0 {
                *b = EMPTY | away;
            }
        }
    }

    /// For the way from a worker.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.bricks.len() * 2 + self.cells.len() * 576 + 4096);
        for n in [self.key.0 as i32, self.key.1, self.key.2, self.cells.len() as i32] {
            out.extend(n.to_le_bytes());
        }
        out.push(self.top);
        out.extend(self.bricks.iter().flat_map(|n| n.to_le_bytes()));
        out.extend(self.solid.iter().flatten().flat_map(|n| n.to_le_bytes()));
        out.extend(self.cells.iter().flatten());
        out.extend(&self.heights);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes;
        let mut take = |n: usize| -> Option<&[u8]> {
            let (a, b) = rest.split_at_checked(n)?;
            rest = b;
            Some(a)
        };
        let head: Vec<i32> = take(16)?.chunks(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect();
        let key = (head[0] as u8, head[1], head[2]);
        if key.0 > TOP || !(2..=1026).contains(&head[3]) {
            return None;
        }
        let (count, many) = (64 * (HEIGHT as usize >> key.0).div_ceil(8), head[3] as usize);
        let top = take(1)?[0];
        let bricks = take(count * 2)?.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let solid = take(many * 64)?
            .chunks(64)
            .map(|b| std::array::from_fn(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())))
            .collect();
        let cells = take(many * 512)?.chunks(512).map(|b| b.try_into().unwrap()).collect();
        let heights = take(64 * 64)?.to_vec();
        Some(Self { key, bricks, solid, cells, heights, top, live: vec![0; count], used: 0 })
    }

    pub fn size(&self) -> usize {
        self.cells.len() * 576 + self.bricks.len() * 4 + 4096
    }

    pub fn brick(&self, index: usize) -> bool {
        self.bricks[index] & EMPTY == 0
    }

    fn slot(&self, index: usize) -> usize {
        match self.bricks[index] {
            b if b & EMPTY != 0 => 0,
            b => b as usize,
        }
    }

    pub fn solid(&self, index: usize) -> &[u64; 8] {
        &self.solid[self.slot(index)]
    }

    pub fn cells(&self, index: usize) -> &[u8; 512] {
        &self.cells[self.slot(index)]
    }

    /// Change a cell, by its place in the tile.
    fn set(&mut self, c: IVec3, material: u8) {
        let brick = ((c.x >> 3) + 8 * ((c.z >> 3) + 8 * (c.y >> 3))) as usize;
        let mut at = self.slot(brick);
        if at < 2 {
            self.solid.push(self.solid[at]);
            self.cells.push([AIR; 512]);
            at = self.cells.len() - 1;
            self.bricks[brick] = at as u16;
            self.measure();
        }
        let i = inside(c);
        self.cells[at][i] = material;
        let bit = 1 << (i & 63);
        if material == AIR {
            self.solid[at][i >> 6] &= !bit;
        } else {
            self.solid[at][i >> 6] |= bit;
        }
        let high = (0..(HEIGHT >> self.key.0)).rev().find(|y| {
            let i = inside(IVec3::new(c.x, *y, c.z));
            self.solid(((c.x >> 3) + 8 * ((c.z >> 3) + 8 * (y >> 3))) as usize)[i >> 6] >> (i & 63) & 1 == 1
        });
        self.heights[(c.x + 64 * c.z) as usize] = high.map_or(0, |y| y as u8 + 1);
        self.top = self.heights.iter().copied().max().unwrap();
    }
}

/// What is drawn of 64 x 64 finest columns.
#[derive(Clone, Copy, Default)]
struct Cover {
    /// Or 0.
    tile: u32,
    /// The tile that should be there.
    wanted: Key,
    exact: bool,
    /// It is the same for so many times twice the columns.
    span: u8,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    pub tile: u32,
    pub place: Place,
    /// In cells of that level.
    pub cell: IVec3,
    /// -X, +X, -Y, +Y, -Z or +Z, as in `Address::neighbour`.
    pub side: u8,
    /// Whether the land is as fine there as it should be.
    pub exact: bool,
}

pub struct World {
    pub source: Source,
    /// Number 0 is none.
    tiles: Vec<Option<Box<Tile>>>,
    free: Vec<u32>,
    numbers: Map<Key, u32>,
    cover: Vec<Cover>,
    /// Width of `cover`, a power of two, and where its middle is.
    wide: i32,
    middle: (i32, i32),
    /// All that was ever changed, as tiles come and go.
    edits: HashMap<IVec3, u8>,
    pub bytes: usize,
}

fn local(level: u8, cell: IVec3) -> Option<IVec3> {
    // A coarse cell is what is in its middle.
    let half = (1 << level) >> 1;
    (cell & ((1 << level) - 1) == IVec3::splat(half)).then(|| {
        let c = cell >> level as i32;
        IVec3::new(c.x & 63, c.y, c.z & 63)
    })
}

impl World {
    pub fn new(source: Source, radius: i32) -> Self {
        let wide = (radius / 32).max(16) as u32;
        let wide = wide.next_power_of_two() as i32;
        Self {
            source,
            tiles: vec![None],
            free: vec![],
            numbers: Map::default(),
            cover: vec![Cover::default(); (wide * wide) as usize],
            wide,
            middle: (0, 0),
            edits: HashMap::new(),
            bytes: 0,
        }
    }

    pub fn radius(&self) -> i32 {
        self.wide * 32
    }

    pub fn tile(&self, number: u32) -> &Tile {
        self.tiles[number as usize].as_deref().unwrap()
    }

    pub fn tile_mut(&mut self, number: u32) -> &mut Tile {
        self.tiles[number as usize].as_deref_mut().unwrap()
    }

    pub fn number(&self, key: Key) -> Option<u32> {
        self.numbers.get(&key).copied()
    }

    pub fn count(&self) -> usize {
        self.numbers.len()
    }

    pub fn add(&mut self, mut tile: Tile) -> bool {
        if self.numbers.contains_key(&tile.key) {
            return false;
        }
        for (cell, material) in &self.edits {
            let size = tile.key.0 + 6;
            if (cell.x >> size, cell.z >> size) == (tile.key.1, tile.key.2)
                && let Some(c) = local(tile.key.0, *cell)
            {
                tile.set(c, *material);
            }
        }
        self.bytes += tile.size();
        let key = tile.key;
        let number = self.free.pop().unwrap_or_else(|| {
            self.tiles.push(None);
            self.tiles.len() as u32 - 1
        });
        self.tiles[number as usize] = Some(Box::new(tile));
        self.numbers.insert(key, number);
        true
    }

    /// Forget the fine tiles that were not met for longest and have nothing drawn, until it fits.
    pub fn shrink(&mut self, most: usize, now: u32) -> bool {
        if self.bytes <= most {
            return false;
        }
        let mut old: Vec<(u32, u32)> = self.numbers.iter()
            .filter(|(key, n)| key.0 < TOP && self.tile(**n).live.iter().all(|l| *l == 0))
            .map(|(_, n)| (now.wrapping_sub(self.tile(*n).used), *n))
            .filter(|(age, _)| *age > 30)
            .collect();
        old.sort_unstable();
        let mut any = false;
        while self.bytes > most / 10 * 9 && let Some((_, n)) = old.pop() {
            let tile = self.tiles[n as usize].take().unwrap();
            self.bytes -= tile.size();
            self.numbers.remove(&tile.key);
            self.free.push(n);
            any = true;
        }
        any
    }

    fn covered(&self, x: i32, z: i32) -> Option<&Cover> {
        let half = self.wide / 2;
        let (a, b) = (x - self.middle.0 + half, z - self.middle.1 + half);
        ((a | b) >= 0 && a < self.wide && b < self.wide)
            .then(|| &self.cover[((x & (self.wide - 1)) + self.wide * (z & (self.wide - 1))) as usize])
    }

    /// The tile that is drawn at a place.
    pub fn tile_at(&self, x: i32, z: i32) -> Option<u32> {
        self.covered(x >> 6, z >> 6).map(|c| c.tile).filter(|t| *t != 0)
    }

    /// The brick that is drawn there, if any.
    pub fn brick_at(&self, p: IVec3) -> Option<(u32, Place)> {
        if p.y < 0 || p.y >= HEIGHT {
            return None;
        }
        let number = self.tile_at(p.x, p.z)?;
        let level = self.tile(number).key.0;
        let place = Place { level, at: p >> (3 + level as i32) };
        self.tile(number).brick(place.index()).then_some((number, place))
    }

    /// Choose the tiles to draw from `eye`: fine enough within `reach` of their level, or else the
    /// closest to it that is there.
    pub fn arrange(&mut self, eye: DVec3, reach: f32) {
        self.middle = ((eye.x.floor() as i32) >> 6, (eye.z.floor() as i32) >> 6);
        let (half, big) = (self.wide / 2, 1 << TOP);
        let from = ((self.middle.0 - half) & -big, (self.middle.1 - half) & -big);
        for z in (from.1..self.middle.1 + half).step_by(big as usize) {
            for x in (from.0..self.middle.0 + half).step_by(big as usize) {
                self.fill((TOP, x >> TOP, z >> TOP), 0, eye, reach);
            }
        }
    }

    fn fill(&mut self, key: Key, coarser: u32, eye: DVec3, reach: f32) {
        let (level, x, z) = key;
        let size = (64 << level) as f64;
        let away = |e: f64, n: i32| (n as f64 * size - e).max(e - (n + 1) as f64 * size).max(0.);
        let (a, b) = (away(eye.x, x) as f32, away(eye.z, z) as f32);
        let mine = self.number(key);
        let children = |key: Key| (0..4).map(move |i| (key.0 - 1, key.1 * 2 + (i & 1), key.2 * 2 + (i >> 1)));
        let far = reach * (1 << level) as f32;
        if level > 0 && a * a + b * b < far * far {
            for child in children(key) {
                self.fill(child, mine.unwrap_or(coarser), eye, reach);
            }
        } else if let Some(tile) = mine {
            self.write(key, Cover { tile, wanted: key, exact: true, span: level });
        } else if level > 0 && children(key).any(|k| self.numbers.contains_key(&k)) {
            for child in children(key) {
                let tile = self.number(child).unwrap_or(coarser);
                self.write(child, Cover { tile, wanted: key, exact: false, span: level - 1 });
            }
        } else {
            self.write(key, Cover { tile: coarser, wanted: key, exact: false, span: level });
        }
    }

    fn write(&mut self, (level, x, z): Key, cover: Cover) {
        let half = self.wide / 2;
        for z in z << level..(z + 1) << level {
            for x in x << level..(x + 1) << level {
                let (a, b) = (x - self.middle.0 + half, z - self.middle.1 + half);
                if (a | b) >= 0 && a < self.wide && b < self.wide {
                    self.cover[((x & (self.wide - 1)) + self.wide * (z & (self.wide - 1))) as usize] = cover;
                }
            }
        }
    }

    /// The coarsest tiles that aren't there yet, nearest first.
    pub fn ground(&self) -> Vec<Key> {
        let mut out = Vec::new();
        let (half, big) = (self.wide / 2, 1 << TOP);
        for z in ((self.middle.1 - half) & -big..self.middle.1 + half).step_by(big as usize) {
            for x in ((self.middle.0 - half) & -big..self.middle.0 + half).step_by(big as usize) {
                let key = (TOP, x >> TOP, z >> TOP);
                if !self.numbers.contains_key(&key) {
                    let (a, b) = (x + big / 2 - self.middle.0, z + big / 2 - self.middle.1);
                    out.push((a * a + b * b, key));
                }
            }
        }
        out.sort_unstable();
        out.into_iter().map(|(_, key)| key).collect()
    }

    /// The cells beyond a brick's side, if they have the same size.
    pub fn beside(&self, place: Place, side: u8) -> Option<&[u64; 8]> {
        let mut next = place;
        next.at[side as usize / 2] += if side & 1 == 1 { 1 } else { -1 };
        if next.at.y < 0 {
            return Some(&FULL);
        }
        if next.at.y >= (HEIGHT >> place.level) / 8 {
            return Some(&NONE);
        }
        let p = next.corner();
        let tile = self.tile(self.tile_at(p.x, p.z)?);
        (tile.key.0 == place.level).then(|| tile.solid(next.index()))
    }

    /// What a cell is made of, in a brick that is there.
    pub fn material(&self, tile: &Tile, place: Place, i: usize) -> u8 {
        match tile.cells(place.index())[i] {
            AIR => {
                let c = place.at * 8 + IVec3::new(i as i32 & 7, i as i32 >> 3 & 7, i as i32 >> 6);
                self.source.material((c << place.level as i32) + ((1 << place.level) >> 1))
            }
            m => m,
        }
    }

    pub fn is_solid(&self, p: IVec3) -> bool {
        self.brick_at(p).is_some_and(|(number, place)| {
            let i = inside(p >> place.level as i32);
            self.tile(number).solid(place.index())[i >> 6] >> (i & 63) & 1 == 1
        })
    }

    /// How high the land is, in finest cells.
    pub fn high(&self, x: i32, z: i32) -> i32 {
        self.tile_at(x, z).map_or(0, |n| {
            let tile = self.tile(n);
            let l = tile.key.0;
            (tile.heights[((x >> l & 63) + 64 * (z >> l & 63)) as usize] as i32) << l
        })
    }

    pub fn set(&mut self, cell: IVec3, material: u8) {
        if cell.y < 0 || cell.y >= HEIGHT {
            return;
        }
        self.edits.insert(cell, material);
        for level in 0..=TOP {
            let key = (level, cell.x >> (level + 6), cell.z >> (level + 6));
            if let (Some(c), Some(n)) = (local(level, cell), self.number(key)) {
                let tile = self.tiles[n as usize].as_deref_mut().unwrap();
                self.bytes -= tile.size();
                tile.set(c, material);
                self.bytes += tile.size();
            }
        }
    }

    /// What a ray meets first, no further than `far` lengths of it. `want` hears of tiles that
    /// should be there, or finer. Anything solid that begins before `near` is seen through, as
    /// its faces are not drawn.
    pub fn cast(&self, eye: DVec3, ray: Vec3, near: f32, far: f32, mut want: impl FnMut(Key)) -> Option<Hit> {
        // Numbers near the eye stay small, however far that is from the middle of the world.
        let base = IVec3::new(eye.x.floor() as i32 & -64, 0, eye.z.floor() as i32 & -64);
        let eye = (eye - base.as_dvec3()).as_vec3();
        let mut p = eye.floor().as_ivec3();
        let ahead = ray.cmpge(Vec3::ZERO);
        let over = ray.abs().max(Vec3::splat(1e-20)).recip();
        let over = Vec3::select(ahead, over, -over);
        let ahead = IVec3::new(ahead.x.into(), ahead.y.into(), ahead.z.into());
        let (mut side, mut within, mut time) = (0, false, 0.);
        loop {
            let at = p + base;
            let cover = self.covered(at.x >> 6, at.z >> 6)?;
            let span = 64 << cover.span;
            let low = IVec3::new(at.x & -span, 0, at.z & -span) - base;
            let high = low + IVec3::new(span, 1 << 20, span);
            let tile = if cover.tile == 0 {
                want(cover.wanted);
                None
            } else {
                Some(self.tile(cover.tile))
            };
            let level = tile.map_or(0, |t| t.key.0) as i32;
            let top = tile.map_or(0, |t| (t.top as i32) << level);
            loop {
                let (low, high) = if p.y >= top {
                    within = false;
                    if ahead.y == 1 && p.y >= HEIGHT {
                        return None;
                    }
                    (low.with_y(top), high)
                } else {
                    let tile = tile.unwrap();
                    let cell = (p + base) >> level;
                    let place = Place { level: level as u8, at: cell >> 3 };
                    let brick = tile.bricks[place.index()];
                    if brick & EMPTY != 0 {
                        within = false;
                        let (size, more) = (8 << level, ((brick & !EMPTY) as i32 - 1) << (3 + level));
                        let corner = p & -size;
                        (low.max(corner - more), high.min(corner + size + more))
                    } else {
                        let i = inside(cell);
                        let solid = tile.solid[brick as usize][i >> 6] >> (i & 63) & 1 == 1;
                        within = solid && (within || time < near);
                        if solid && !within {
                            if !cover.exact {
                                want(cover.wanted);
                            }
                            return Some(Hit { tile: cover.tile, place, cell, side, exact: cover.exact });
                        }
                        let low = p & -(1 << level);
                        (low, low + (1 << level))
                    }
                };
                let times = (IVec3::select(ahead.cmpeq(IVec3::ONE), high, low).as_vec3() - eye) * over;
                let axis = if times.x <= times.y && times.x <= times.z {
                    0
                } else if times.y <= times.z {
                    1
                } else {
                    2
                };
                if times[axis] > far {
                    return None;
                }
                time = times[axis];
                let to = eye + ray * time;
                let whole = to.as_ivec3();
                let to = whole - IVec3::select(whole.as_vec3().cmpgt(to), IVec3::ONE, IVec3::ZERO);
                // Never back, or rounding could lead around an edge for ever.
                let to = IVec3::select(ahead.cmpeq(IVec3::ONE), to.max(p), to.min(p));
                p = to.clamp(low, high - 1);
                p[axis] = if ahead[axis] == 1 { high[axis] } else { low[axis] - 1 };
                side = (2 * axis as i32 + 1 - ahead[axis]) as u8;
                if p.y < 0 {
                    return None;
                }
                if p[axis] < low[axis] && axis != 1 || axis != 1 && p[axis] >= high[axis] {
                    let out = (p + base) >> (6 + cover.span as i32);
                    if (out.x, out.z) != (at.x >> (6 + cover.span), at.z >> (6 + cover.span)) {
                        break;
                    }
                }
            }
        }
    }
}
