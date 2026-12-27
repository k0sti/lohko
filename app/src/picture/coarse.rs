//! Ground that is `fine`, as it is drawn where nobody is near: in whole blocks, with their corners
//! where the surface is. So it is as smooth as what is near, with a few sides instead of many.

use glam::Vec3;

use crate::{
    around::Around,
    bends::{FINEST, Moved, corner_at},
    blocks::Blocks,
    cells::{Place, State},
    grid::{self, Corner, EMPTY},
    models::VOXELS,
    picture::TILE,
};

use super::walls::CHUNK;

/// Smallest cells along a block.
const PARTS: i32 = 1 << (TILE - FINEST);
/// So far a corner goes at most, in voxels.
const FARTHEST: f32 = 24.0;

/// The surface at a corner of a block.
#[derive(Clone, Copy, Default)]
struct Known {
    by: Vec3,
    look: Vec3,
    /// Of what is there, and none if that is nothing.
    colour: Option<Vec3>,
}

/// Corners along a chunk.
const CORNERS: usize = (1 << (CHUNK - TILE)) + 1;

pub(super) struct Coarse<'a> {
    state: &'a State,
    blocks: &'a Blocks,
    chunk: Corner,
    around: Around,
    known: [Option<Known>; CORNERS.pow(3)],
}

impl<'a> Coarse<'a> {
    /// None if there is no such ground in a chunk.
    pub fn new(state: &'a State, blocks: &'a Blocks, chunk: Corner) -> Option<Self> {
        let is_other = |n: u16| !blocks.shown(n).is_some_and(|own| own.fine);
        if state.grid.all(chunk, CHUNK, &is_other) {
            return None;
        }
        Some(Self {
            state,
            blocks,
            chunk,
            around: Around::new(state, blocks, (chunk, 1 << CHUNK), 0)?,
            known: [None; CORNERS.pow(3)],
        })
    }

    /// The smallest cells of a block, 1 for ground.
    fn cells(&self, at: Corner) -> impl Iterator<Item = f32> {
        let rows = (0..PARTS * PARTS).map(move |i| {
            let by = [i % PARTS, i / PARTS].map(|v| v << FINEST);
            [at[0], at[1] + by[0], at[2] + by[1]]
        });
        rows.flat_map(|row| self.around.row(row, PARTS as usize))
            .copied()
    }

    /// Is a block drawn there? It is if half of it or more is ground. A block farther than one from
    /// the chunk isn't known.
    pub fn is_there(&self, at: Corner) -> bool {
        self.cells(at).filter(|v| *v == 1.0).count() as i32 * 2 >= PARTS.pow(3)
    }

    /// Is some of a block ground, but not all of it?
    pub fn is_mixed(&self, at: Corner) -> bool {
        let count = self.cells(at).filter(|v| *v == 1.0).count() as i32;
        (1..PARTS.pow(3)).contains(&count)
    }

    fn corner(&mut self, at: Corner, of: &mut dyn FnMut(u16) -> Vec3) -> Known {
        let [x, y, z]: [usize; 3] =
            std::array::from_fn(|a| ((at[a] - self.chunk[a]) >> TILE) as usize);
        let own = (z * CORNERS + y) * CORNERS + x;
        if let Some(known) = self.known[own] {
            return known;
        }
        let (full, out) = self.around.near(at);
        // A flat surface so far away leaves this much full.
        let (mut near, mut far) = (-1.0f32, 1.0f32);
        for _ in 0..10 {
            let half = (near + far) / 2.0;
            let turn = half * std::f32::consts::PI;
            match 0.5 + half / 2.0 + turn.sin() / (2.0 * std::f32::consts::PI) < full {
                true => near = half,
                false => far = half,
            }
        }
        let by = out * (near * VOXELS as f32).clamp(-FARTHEST, FARTHEST);
        let look = match out == Vec3::ZERO {
            true => out,
            false => self.around.wide(at, out),
        };
        // Of what is right under the surface.
        let place = Vec3::from(at.map(|v| v as f32)) + by - out * 6.0;
        let (mut sum, mut count) = (Vec3::ZERO, 0.0);
        for i in 0..8 {
            let beside = Vec3::from([0, 1, 2].map(|a| (i >> a & 1) as f32 * 8.0 - 4.0));
            if let Some(number) = self.ground(place + beside) {
                (sum, count) = (sum + of(number), count + 1.0);
            }
        }
        let known = Known {
            by: (by * 4.0).round() / 4.0,
            look,
            colour: (count > 0.0).then(|| sum / count),
        };
        self.known[own] = Some(known);
        known
    }

    /// The ground at a place in voxels.
    fn ground(&self, at: Vec3) -> Option<u16> {
        let at = at.to_array().map(|v| v.floor() as i32);
        let number = self.state.grid.get(grid::corner(at, FINEST), FINEST)?;
        self.blocks
            .shown(number)
            .filter(|own| own.fine)
            .map(|_| number)
    }

    /// Of a side of a block that is there: what it is of, how its corners move, and where the
    /// surface looks and what colour it has at those of the side.
    pub fn side(
        &mut self,
        at: Corner,
        ring: [usize; 4],
        of: &mut dyn FnMut(u16) -> Vec3,
    ) -> Option<(u16, Moved, [Vec3; 4], [Vec3; 4])> {
        let place: Place = (TILE, at);
        let all: [Known; 8] = std::array::from_fn(|i| self.corner(corner_at(place, i), of));
        let (mut middle, mut out) = (Vec3::ZERO, Vec3::ZERO);
        for i in ring {
            middle += (Vec3::from(corner_at(place, i).map(|v| v as f32)) + all[i].by) / 4.0;
            out += all[i].look;
        }
        let under = self.ground(middle - out.normalize_or_zero() * 6.0);
        let any = || {
            let mut parts = (0..PARTS.pow(3)).map(|i| {
                let by = [i % PARTS, i / PARTS % PARTS, i / PARTS / PARTS];
                Vec3::from([0, 1, 2].map(|a| (at[a] + (by[a] << FINEST)) as f32))
            });
            parts.find_map(|at| self.ground(at))
        };
        let number = under.or_else(any).filter(|n| *n != EMPTY)?;
        let own = of(number);
        Some((
            number,
            all.map(|known| known.by),
            ring.map(|i| all[i].look),
            ring.map(|i| all[i].colour.map_or(Vec3::ZERO, |colour| colour - own)),
        ))
    }
}
