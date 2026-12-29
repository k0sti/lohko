//! What people have changed about the land: it is asked for while a chunk is made, so the land
//! itself stays as its seed gives it.

use crate::terrain::CHUNK_CELLS;

/// What became of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The ground there is gone.
    Air,
    /// Something else stands there, which is drawn by others. The ground ends at it.
    Taken,
    /// Ground of a material.
    Of(u16),
}

/// Places and sizes are in the finest cells of the terrain.
pub trait Changes {
    /// Could anything in this cube be changed?
    fn meets(&self, low: [i32; 3], size: i32) -> bool;

    /// What became of a cell. Of a large one, its middle counts.
    fn at(&self, low: [i32; 3], size: i32) -> Option<Change>;
}

/// Cells on each side of a chunk that count for it.
const BESIDE: i32 = 4;
/// Cells along a side of what is `Read`.
const SIDE: i32 = CHUNK_CELLS as i32 + 2 * BESIDE;

/// The changes in a chunk and right beside it, looked up once: each of its cells asks for those of
/// all around it, many times.
pub struct Read<'a> {
    all: &'a dyn Changes,
    low: [i32; 3],
    step: i32,
    cells: Vec<Option<Change>>,
    /// Outside of these nothing is changed, in cells.
    from: [i32; 3],
    to: [i32; 3],
}

impl<'a> Read<'a> {
    /// The changes of the chunk that begins at `low`. None if there are none.
    pub fn new(all: &'a dyn Changes, low: [i32; 3], step: i32) -> Option<Self> {
        let low = low.map(|v| v - BESIDE * step);
        if !all.meets(low, SIDE * step) {
            return None;
        }
        let mut read = Self {
            all,
            low,
            step,
            cells: vec![None; (SIDE * SIDE * SIDE) as usize],
            from: [SIDE; 3],
            to: [0; 3],
        };
        read.look([0; 3], (SIDE as u32).next_power_of_two() as i32);
        Some(read)
    }

    fn look(&mut self, cell: [i32; 3], size: i32) {
        let low = self.place(cell);
        if cell.iter().any(|v| *v >= SIDE) || !self.all.meets(low, size * self.step) {
            return;
        }
        if size > 1 {
            let half = size / 2;
            for i in 0..8 {
                self.look([0, 1, 2].map(|a| cell[a] + (i >> a & 1) * half), half);
            }
        } else if let Some(change) = self.all.at(low, self.step) {
            self.cells[index(cell)] = Some(change);
            for (a, v) in cell.into_iter().enumerate() {
                self.from[a] = self.from[a].min(v);
                self.to[a] = self.to[a].max(v + 1);
            }
        }
    }

    fn place(&self, cell: [i32; 3]) -> [i32; 3] {
        [0, 1, 2].map(|a| self.low[a] + cell[a] * self.step)
    }

    /// Which cell begins at a place, if it is one of those here.
    fn cell(&self, low: [i32; 3]) -> Option<[i32; 3]> {
        let by = [0, 1, 2].map(|a| low[a] - self.low[a]);
        let whole = by.iter().all(|v| v.rem_euclid(self.step) == 0);
        let cell = by.map(|v| v.div_euclid(self.step));
        (whole && cell.iter().all(|v| (0..SIDE).contains(v))).then_some(cell)
    }
}

fn index([x, y, z]: [i32; 3]) -> usize {
    ((y * SIDE + z) * SIDE + x) as usize
}

impl Changes for Read<'_> {
    /// Of whole cells, only those whose change counts.
    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        let last = low.map(|v| v + size - self.step);
        let (Some(first), Some(last)) = (self.cell(low), self.cell(last)) else {
            return self.all.meets(low, size);
        };
        let [xs, ys, zs] =
            [0, 1, 2].map(|a| first[a].max(self.from[a])..(last[a] + 1).min(self.to[a]));
        ys.into_iter().any(|y| {
            zs.clone()
                .any(|z| xs.clone().any(|x| self.cells[index([x, y, z])].is_some()))
        })
    }

    fn at(&self, low: [i32; 3], size: i32) -> Option<Change> {
        match self.cell(low).filter(|_| size == self.step) {
            Some(cell) => self.cells[index(cell)],
            None => self.all.at(low, size),
        }
    }
}
