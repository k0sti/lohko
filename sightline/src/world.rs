//! Cells in bricks of 8 x 8 x 8, at every level of detail. A cell of level L is 2^L wide, and
//! solid if anything in it is. So an empty one can be stepped over whole, and a coarse surface
//! never has a hole that the fine one hasn't.

use glam::{IVec3, Vec3};
use lohko::{Link, Node, Octree};

pub const AIR: u8 = 0;

/// A brick's place: its level, and its corner in bricks of that level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    pub level: u8,
    pub at: IVec3,
}

impl Place {
    /// Width in the finest cells.
    pub fn size(self) -> i32 {
        8 << self.level
    }

    pub fn bounds(self) -> (Vec3, Vec3) {
        let low = (self.at * self.size()).as_vec3();
        (low, low + self.size() as f32)
    }

    pub fn parent(self) -> Self {
        Self { level: self.level + 1, at: self.at >> 1 }
    }

    pub fn child(self, i: i32) -> Self {
        Self { level: self.level - 1, at: self.at * 2 + IVec3::new(i & 1, i >> 1 & 1, i >> 2) }
    }
}

/// Which bricks are fine enough: those whose cells look no larger than asked from `eye`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Detail {
    pub eye: Vec3,
    /// How far away a finest cell looks as large as is allowed.
    pub reach: f32,
}

impl Detail {
    /// Whether to draw the eight finer bricks instead. True for a brick only if it is for its
    /// parent, so the bricks where it turns false cover everything once.
    pub fn split(&self, p: Place) -> bool {
        if p.level == 0 {
            return false;
        }
        let (low, high) = p.bounds();
        let away = self.eye - self.eye.clamp(low, high);
        let reach = self.reach * (1 << p.level) as f32;
        away.length_squared() < reach * reach
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    pub place: Place,
    /// In cells of that level.
    pub cell: IVec3,
    /// -X, +X, -Y, +Y, -Z or +Z, as in `Address::neighbour`.
    pub side: u8,
}

struct Level {
    size: IVec3,
    bricks: Vec<u32>,
}

impl Level {
    fn index(&self, at: IVec3) -> Option<usize> {
        at.as_uvec3()
            .cmplt(self.size.as_uvec3())
            .all()
            .then(|| (at.x + self.size.x * (at.y + self.size.y * at.z)) as usize)
    }
}

pub struct World {
    pub size: IVec3,
    levels: Vec<Level>,
    /// One bit for each cell: 64 for each z, and in it eight for each y. Brick 0 is empty.
    solid: Vec<[u64; 8]>,
    cells: Vec<[u8; 512]>,
    /// Above this height, the sky is open over each column.
    pub sky: Vec<u16>,
    /// The same along each line towards the sun. See [`World::sunward`].
    pub sun: Vec<u16>,
}

fn inside(c: IVec3) -> usize {
    ((c.x & 7) + 8 * ((c.y & 7) + 8 * (c.z & 7))) as usize
}

impl World {
    /// `size` in cells, each a multiple of eight.
    pub fn new(size: IVec3) -> Self {
        let mut levels = Vec::new();
        for l in 0.. {
            let size = (size + (8 << l) - 1) >> (3 + l);
            levels.push(Level { size, bricks: vec![0; size.element_product() as usize] });
            if size == IVec3::ONE {
                break;
            }
        }
        let sun = Self::sun_size(size);
        Self {
            size,
            levels,
            solid: vec![[0; 8]],
            cells: vec![[AIR; 512]],
            sky: vec![0; (size.x * size.z) as usize],
            sun: vec![0; (sun.0 * sun.1) as usize],
        }
    }

    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    /// How many bricks there is room for at each side of a level.
    pub fn level_size(&self, level: u8) -> IVec3 {
        self.levels[level as usize].size
    }

    /// Where a brick is among all of the same level.
    pub fn index(&self, p: Place) -> Option<usize> {
        self.levels.get(p.level as usize)?.index(p.at)
    }

    fn brick(&self, level: u8, at: IVec3) -> usize {
        let level = &self.levels[level as usize];
        level.index(at).map_or(0, |i| level.bricks[i] as usize)
    }

    pub fn exists(&self, p: Place) -> bool {
        self.brick(p.level, p.at) != 0
    }

    pub fn solid(&self, p: Place) -> &[u64; 8] {
        &self.solid[self.brick(p.level, p.at)]
    }

    pub fn cells(&self, p: Place) -> &[u8; 512] {
        &self.cells[self.brick(p.level, p.at)]
    }

    pub fn get(&self, level: u8, cell: IVec3) -> u8 {
        self.cells[self.brick(level, cell >> 3)][inside(cell)]
    }

    fn write(&mut self, level: u8, cell: IVec3, material: u8) {
        let grid = &mut self.levels[level as usize];
        let Some(i) = grid.index(cell >> 3) else { return };
        let mut brick = grid.bricks[i] as usize;
        if brick == 0 {
            if material == AIR {
                return;
            }
            brick = self.cells.len();
            grid.bricks[i] = brick as u32;
            self.cells.push([AIR; 512]);
            self.solid.push([0; 8]);
        }
        let i = inside(cell);
        self.cells[brick][i] = material;
        let bit = 1 << (i & 63);
        if material == AIR {
            self.solid[brick][i >> 6] &= !bit;
        } else {
            self.solid[brick][i >> 6] |= bit;
        }
    }

    /// Only the finest cells. [`World::finish`] does the rest.
    pub fn put(&mut self, cell: IVec3, material: u8) {
        self.write(0, cell, material);
    }

    /// A model of whole cells, each part as large as in the octree.
    pub fn stamp(&mut self, tree: &Octree, link: Link, at: IVec3, size: i32) {
        match tree.node(link) {
            Node::Empty => (),
            Node::Solid(m) => {
                for i in 0..size * size * size {
                    self.put(at + IVec3::new(i % size, i / size % size, i / size / size), m as u8);
                }
            }
            Node::Branch(parts) if size > 1 => {
                for (i, part) in parts.into_iter().enumerate() {
                    let i = i as i32;
                    let at = at + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * (size / 2);
                    self.stamp(tree, part, at, size / 2);
                }
            }
            _ => panic!("expected a finite model of whole cells"),
        }
    }

    /// What eight cells look like together: as most of their upper ones.
    fn together(&self, level: u8, cell: IVec3) -> u8 {
        for y in [1, 0] {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(x, z)| self.get(level - 1, cell * 2 + IVec3::new(x, y, z)));
            let many = |m: u8| four.iter().filter(|n| **n == m).count();
            if let Some(m) = four.into_iter().filter(|m| *m != AIR).max_by_key(|m| many(*m)) {
                return m;
            }
        }
        AIR
    }

    /// The coarser levels and the light, once all cells are there.
    pub fn finish(&mut self) {
        for level in 1..self.levels.len() as u8 {
            let size = self.level_size(level);
            for i in 0..size.element_product() {
                let at = IVec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y);
                let place = Place { level, at };
                if !(0..8).any(|i| self.exists(place.child(i))) {
                    continue;
                }
                for i in 0..512 {
                    let cell = at * 8 + IVec3::new(i & 7, i >> 3 & 7, i >> 6);
                    let m = self.together(level, cell);
                    self.write(level, cell, m);
                }
            }
        }
        for z in 0..self.size.z {
            for x in 0..self.size.x {
                for y in 0..self.size.y {
                    let cell = IVec3::new(x, y, z);
                    if self.solid[self.brick(0, cell >> 3)][z as usize & 7] >> (inside(cell) & 63) & 1 == 1 {
                        let top = y as u16 + 1;
                        self.sky[(x + z * self.size.x) as usize] = top;
                        let i = self.sunward(cell);
                        self.sun[i] = self.sun[i].max(top);
                    }
                }
            }
        }
    }

    /// Change one cell, and all that follows from it.
    pub fn set(&mut self, cell: IVec3, material: u8) {
        self.put(cell, material);
        for level in 1..self.levels.len() as u8 {
            let cell = cell >> level as i32;
            let m = self.together(level, cell);
            self.write(level, cell, m);
        }
        let top = |mut cells: Box<dyn Iterator<Item = IVec3>>| {
            cells.find(|c| self.get(0, *c) != AIR).map_or(0, |c| c.y as u16 + 1)
        };
        let line = cell.x + ((3 * cell.y) >> 2);
        let other = cell.z - (cell.y >> 1);
        let down = (0..self.size.y).rev();
        let sky = top(Box::new(down.clone().map(|y| IVec3::new(cell.x, y, cell.z))));
        let sun = top(Box::new(down.map(|y| IVec3::new(line - ((3 * y) >> 2), y, other + (y >> 1)))));
        let i = self.sunward(cell);
        self.sun[i] = sun;
        self.sky[(cell.x + cell.z * self.size.x) as usize] = sky;
    }

    pub fn sun_size(size: IVec3) -> (i32, i32) {
        (size.x + ((3 * size.y) >> 2), size.z + (size.y >> 1))
    }

    /// Light falls in parallel: one cell up is 3/4 cells west and 1/2 south. All cells on a line
    /// share one number, the height of its topmost solid, which is all there is to know of shadows.
    fn sunward(&self, c: IVec3) -> usize {
        let u = c.x + ((3 * c.y) >> 2);
        let v = c.z - (c.y >> 1) + (self.size.y >> 1);
        (u + v * Self::sun_size(self.size).0) as usize
    }

    /// What a ray meets first, at the level of detail of that place. `eye` is in air, in the world.
    pub fn cast(&self, eye: Vec3, ray: Vec3, detail: &Detail) -> Option<Hit> {
        let mut p = eye.floor().as_ivec3();
        if !p.as_uvec3().cmplt(self.size.as_uvec3()).all() {
            return None;
        }
        let ahead = ray.cmpge(Vec3::ZERO);
        let over = ray.abs().max(Vec3::splat(1e-20)).recip();
        let over = Vec3::select(ahead, over, -over);
        let ahead = IVec3::new(ahead.x.into(), ahead.y.into(), ahead.z.into());
        let mut side = 0;
        let top = self.levels.len() as i32 - 1;
        let mut level = top;
        loop {
            // Down to the largest empty cell around p, or to a solid one that is fine enough.
            loop {
                let cell = p >> level;
                let brick = self.brick(level as u8, cell >> 3);
                let i = inside(cell);
                if self.solid[brick][i >> 6] >> (i & 63) & 1 == 0 {
                    break;
                }
                let place = Place { level: level as u8, at: cell >> 3 };
                if !detail.split(place) {
                    return Some(Hit { place, cell, side });
                }
                level -= 1;
            }
            // Over to the next cell of that size.
            let low = p >> level << level;
            let times = ((low + (ahead << level)).as_vec3() - eye) * over;
            let axis = if times.x <= times.y && times.x <= times.z {
                0
            } else if times.y <= times.z {
                1
            } else {
                2
            };
            let to = (eye + ray * times[axis]).floor().as_ivec3();
            let mut next = to.clamp(low, low + (1 << level) - 1);
            next[axis] = if ahead[axis] == 1 { low[axis] + (1 << level) } else { low[axis] - 1 };
            if next[axis] < 0 || next[axis] >= self.size[axis] {
                return None;
            }
            side = (2 * axis as i32 + 1 - ahead[axis]) as u8;
            // The largest cell that this leads into. The one around it holds both.
            level = top.min(31 - (p[axis] ^ next[axis]).leading_zeros() as i32);
            p = next;
        }
    }
}
