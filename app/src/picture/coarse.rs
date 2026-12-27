//! Ground that is `fine`, as it is drawn where nobody is near: in whole blocks, with their corners
//! where the surface is. So it is as smooth as what is near, with a few sides instead of many.

use glam::Vec3;

use crate::{
    bends::{FINEST, Moved, corner_at, smooth},
    blocks::Blocks,
    cells::{Place, State},
    grid::{self, Corner, EMPTY},
    picture::TILE,
    quick::Quickly,
};

/// Smallest cells along a block.
const PARTS: i32 = 1 << (TILE - FINEST);
/// How far around a corner the surface is looked for, and how far around light comes from, both in
/// the smallest cells.
const REACHES: [i32; 2] = [4, 8];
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

pub(super) struct Coarse<'a> {
    state: &'a State,
    blocks: &'a Blocks,
    /// The smallest cells around a chunk: 1 for ground, 0 for nothing, and between them for what
    /// is something else.
    low: Corner,
    side: i32,
    full: Vec<f32>,
    known: Quickly<[u64; 2], Known>,
}

impl<'a> Coarse<'a> {
    /// None if there is no such ground.
    pub fn new(state: &'a State, blocks: &'a Blocks, chunk: Corner, wide: i32) -> Option<Self> {
        let more = REACHES[1];
        let low = chunk.map(|v| (v >> FINEST) - more);
        let side = (wide >> FINEST) + 2 * more;
        let mut full = vec![0.0; (side * side * side) as usize];
        let mut any = false;
        let bounds = [low, low.map(|v| v + side)].map(|c| c.map(|v| v << FINEST));
        state.grid.each(bounds, FINEST, &mut |at, size, number| {
            let is = match blocks.shown(number) {
                None => return,
                Some(own) if own.waves || own.pillar => return,
                Some(own) if own.fine => 1.0,
                Some(_) => 0.5,
            };
            any |= is == 1.0;
            let [a, b] = [0, 1 << size].map(|by| {
                let to = |a: usize| (((at[a] + by) >> FINEST) - low[a]).clamp(0, side) as usize;
                [to(0), to(1), to(2)]
            });
            let side = side as usize;
            for z in a[2]..b[2] {
                for y in a[1]..b[1] {
                    let row = (z * side + y) * side;
                    full[row + a[0]..row + b[0]].fill(is);
                }
            }
        });
        any.then(|| Self {
            state,
            blocks,
            low,
            side,
            full,
            known: Quickly::default(),
        })
    }

    fn row(&self, [x, y, z]: Corner, long: i32) -> &[f32] {
        let [x, y, z] = [x - self.low[0], y - self.low[1], z - self.low[2]];
        let from = ((z * self.side + y) * self.side + x) as usize;
        &self.full[from..from + long as usize]
    }

    /// Is a block drawn there? It is if half of it or more is ground. A block farther than one from
    /// the chunk isn't known.
    pub fn is_there(&self, at: Corner) -> bool {
        let at = at.map(|v| v >> FINEST);
        let rows = (0..PARTS * PARTS).map(|i| [at[0], at[1] + i % PARTS, at[2] + i / PARTS]);
        let ground = rows
            .flat_map(|row| self.row(row, PARTS))
            .filter(|v| **v == 1.0);
        ground.count() as i32 * 2 >= PARTS.pow(3)
    }

    /// Is any of a block ground?
    pub fn is_ground(&self, at: Corner) -> bool {
        let at = at.map(|v| v >> FINEST);
        let mut rows = (0..PARTS * PARTS).map(|i| [at[0], at[1] + i % PARTS, at[2] + i / PARTS]);
        rows.any(|row| self.row(row, PARTS).contains(&1.0))
    }

    /// How much of what is around a corner is full, and to where that becomes less.
    fn around(&self, at: Corner, reach: i32) -> (f32, Vec3) {
        let at = at.map(|v| (v >> FINEST) - reach);
        let turn = |i: i32| (i as f32 + 0.5 - reach as f32) / reach as f32 * std::f32::consts::PI;
        let across = |i: i32| 1.0 + turn(i).cos();
        let along = |i: i32| turn(i).sin();
        let (mut all, mut to) = (0.0, Vec3::ZERO);
        for z in 0..2 * reach {
            let mut flat = Vec3::ZERO;
            let mut sum = 0.0;
            for y in 0..2 * reach {
                let row = self.row([at[0], at[1] + y, at[2] + z], 2 * reach);
                let (mut own, mut x) = (0.0, 0.0);
                for (i, v) in row.iter().enumerate() {
                    own += v * across(i as i32);
                    x += v * along(i as i32);
                }
                sum += own * across(y);
                flat += Vec3::new(x * across(y), own * along(y), own * across(y));
            }
            all += sum * across(z);
            to += flat * Vec3::new(across(z), across(z), along(z));
        }
        (all / (2.0 * reach as f32).powi(3), -to)
    }

    fn corner(&mut self, at: Corner, of: &mut dyn FnMut(u16) -> Vec3) -> Known {
        let [x, y, z] = at.map(|v| u64::from(v as u32));
        let key = [x | y << 32, z];
        if let Some(known) = self.known.get(&key) {
            return *known;
        }
        let (full, to) = self.around(at, REACHES[0]);
        let out = to.normalize_or_zero();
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
        let reach = (REACHES[0] << FINEST) as f32;
        let by = out * (near * reach).clamp(-FARTHEST, FARTHEST);
        let mut look = out;
        if look != Vec3::ZERO {
            let wide = self.around(at, REACHES[1]).1.normalize_or_zero();
            let share = smooth(0.8, 0.94, wide.dot(look));
            look = look.lerp(wide, share).normalize_or_zero();
        }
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
        self.known.insert(key, known);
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
