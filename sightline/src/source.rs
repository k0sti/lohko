//! Where land comes from: cells that are all there, or land without an end.

use glam::{IVec3, Vec3Swizzles};

use crate::land::Land;
use crate::world::{AIR, HEIGHT, Key, Tile, WIDE};

/// Cells in a box, with its low corner at 0. Nothing is around it.
pub struct Block {
    pub size: IVec3,
    pub cells: Vec<u8>,
}

impl Block {
    pub fn new(size: IVec3) -> Self {
        Self { size, cells: vec![AIR; size.element_product() as usize] }
    }

    fn index(&self, c: IVec3) -> Option<usize> {
        c.as_uvec3()
            .cmplt(self.size.as_uvec3())
            .all()
            .then(|| (c.x + self.size.x * (c.y + self.size.y * c.z)) as usize)
    }

    pub fn get(&self, c: IVec3) -> u8 {
        self.index(c).map_or(AIR, |i| self.cells[i])
    }

    pub fn put(&mut self, c: IVec3, material: u8) {
        if let Some(i) = self.index(c) {
            self.cells[i] = material;
        }
    }

    fn tile(&self, key: Key) -> Tile {
        let (level, x, z) = key;
        let corner = IVec3::new(x, 0, z) * 64;
        let middle = |c: IVec3| (c << level as i32) + ((1 << level) >> 1);
        let columns: Vec<u128> = (0..(WIDE * WIDE) as i32)
            .map(|i| {
                let c = corner + IVec3::new(i % WIDE as i32 - 1, 0, i / WIDE as i32 - 1);
                (0..HEIGHT >> level)
                    .filter(|y| self.get(middle(c.with_y(*y))) != AIR)
                    .fold(0, |bits, y| bits | 1 << y)
            })
            .collect();
        Tile::new(key, &columns, |x, y, z| self.get(middle(corner + IVec3::new(x as i32, y, z as i32))))
    }
}

pub enum Source {
    Block(Block),
    Land(Land),
}

impl Source {
    pub fn tile(&self, key: Key) -> Tile {
        match self {
            Self::Block(block) => block.tile(key),
            Self::Land(land) => land.tile(key),
        }
    }

    /// Of a cell in the ground that nobody has seen so far.
    pub fn material(&self, cell: IVec3) -> u8 {
        match self {
            Self::Block(block) => block.get(cell).max(1),
            Self::Land(land) => {
                let at = cell.xz();
                land.ground(&land.column(at.x, at.y, 0), cell.y)
            }
        }
    }

    /// How high the ground or the water is, without trees.
    pub fn high(&self, x: i32, z: i32) -> i32 {
        match self {
            Self::Block(block) => (0..block.size.y).rev().find(|y| block.get(IVec3::new(x, *y, z)) != AIR).unwrap_or(0),
            Self::Land(land) => land.column(x, z, 0).top.max(crate::land::SEA),
        }
    }
}
