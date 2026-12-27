//! What is around a place in ground that is `fine`: how much of it is full, and to where that becomes
//! less. So light, and what is drawn far away, follow the ground and not its steps.

use glam::Vec3;

use crate::{
    bends::{FINEST, smooth},
    blocks::Blocks,
    cells::State,
    grid::Corner,
};

/// So far around it is known, in the smallest cells: 2 metres.
const FAR: i32 = 8;
/// Cells across a place, for what is within a metre of it.
const NEAR: usize = 8;
/// Cells of twice the size across it, for what is within two. One more, as it may be in the middle
/// of one of them.
const WIDE: usize = 9;

/// How much each cell in a row counts for how much there is, and for where that is.
type Weights<const N: usize> = [[f32; N]; 2];

/// Of cells that begin at `first` and are `step` wide, where -1 to 1 is all that counts.
fn weights<const N: usize>(first: f32, step: f32) -> Weights<N> {
    let at = |i: usize| first + (i as f32 + 0.5) * step;
    let turn = |i: usize| at(i).clamp(-1.0, 1.0) * std::f32::consts::PI;
    [
        std::array::from_fn(|i| (1.0 + turn(i).cos()) * step / 2.0),
        std::array::from_fn(|i| turn(i).sin()),
    ]
}

/// A cube of cells.
struct Cube {
    side: usize,
    cells: Vec<f32>,
}

impl Cube {
    fn sum<const N: usize>(&self, at: [usize; 3], by: [&Weights<N>; 3]) -> (f32, Vec3) {
        let (mut all, mut to) = (0.0, Vec3::ZERO);
        for z in 0..N {
            let (mut sum, mut flat) = (0.0, Vec3::ZERO);
            for y in 0..N {
                let from = ((at[2] + z) * self.side + at[1] + y) * self.side + at[0];
                let row: &[f32; N] = self.cells[from..from + N].try_into().expect("N of them");
                let (mut own, mut x) = ([0.0f32; 4], [0.0f32; 4]);
                for i in 0..N {
                    own[i % 4] += row[i] * by[0][0][i];
                    x[i % 4] += row[i] * by[0][1][i];
                }
                let [own, x] = [own, x].map(|v| v.iter().sum::<f32>());
                sum += own * by[1][0][y];
                flat += Vec3::new(x * by[1][0][y], own * by[1][1][y], own * by[1][0][y]);
            }
            all += sum * by[2][0][z];
            to += flat * Vec3::new(by[2][0][z], by[2][0][z], by[2][1][z]);
        }
        (all, -to)
    }
}

pub(crate) struct Around {
    /// In the smallest cells.
    low: Corner,
    /// 1 for ground, 0 for nothing, and between them for what is something else: it changes nothing
    /// in how ground beside it looks.
    fine: Cube,
    /// The same in cells of twice the size.
    half: Cube,
    near: Weights<NEAR>,
    /// For places between two of the larger cells, and in the middle of one.
    wide: [Weights<WIDE>; 2],
}

impl Around {
    /// For places in a box in voxels, and up to `more` of the smallest cells beside it. None if there
    /// is no such ground.
    pub fn new(
        state: &State,
        blocks: &Blocks,
        (low, wide): (Corner, i32),
        more: i32,
    ) -> Option<Self> {
        let more = more + FAR;
        let low = low.map(|v| ((v >> FINEST) - more) & !1);
        // The last place in the middle of a larger cell looks at one more.
        let side = (((wide >> FINEST) + 2 * more + 3) & !1) as usize;
        let mut cells = vec![0.0f32; side.pow(3)];
        let mut any = false;
        let bounds = [low, low.map(|v| v + side as i32)].map(|c| c.map(|v| v << FINEST));
        state.grid.each(bounds, FINEST, &mut |at, size, number| {
            let is = match blocks.shown(number) {
                // What stands on the ground and is no wall is as nothing.
                None => return,
                Some(own) if own.waves || own.pillar => return,
                Some(own) if own.fine => 1.0,
                Some(_) => 0.5,
            };
            any |= is == 1.0;
            let [a, b]: [[usize; 3]; 2] = [0, 1 << size].map(|by| {
                std::array::from_fn(|a| {
                    (((at[a] + by) >> FINEST) - low[a]).clamp(0, side as i32) as usize
                })
            });
            for z in a[2]..b[2] {
                for y in a[1]..b[1] {
                    let row = (z * side + y) * side;
                    cells[row + a[0]..row + b[0]].fill(is);
                }
            }
        });
        if !any {
            return None;
        }
        let less = side / 2;
        let mut larger = vec![0.0f32; less.pow(3)];
        for (i, row) in cells.chunks_exact(side).enumerate() {
            let to = (i / side / 2 * less + i % side / 2) * less;
            for (to, pair) in larger[to..to + less].iter_mut().zip(row.as_chunks::<2>().0) {
                *to += (pair[0] + pair[1]) / 8.0;
            }
        }
        let step = 2.0 / FAR as f32;
        Some(Self {
            low,
            fine: Cube { side, cells },
            half: Cube {
                side: less,
                cells: larger,
            },
            near: weights(-1.0, 2.0 / NEAR as f32),
            wide: [weights(-1.0, step), weights(-1.0 - step / 2.0, step)],
        })
    }

    /// How much of a cell is ground, in the smallest ones in a row from a place in voxels.
    pub fn row(&self, at: Corner, long: usize) -> &[f32] {
        let [x, y, z]: [usize; 3] =
            std::array::from_fn(|a| ((at[a] >> FINEST) - self.low[a]) as usize);
        let from = (z * self.fine.side + y) * self.fine.side + x;
        &self.fine.cells[from..from + long]
    }

    /// How much is full within a metre of a corner of the smallest cells, and to where it becomes
    /// less.
    pub fn near(&self, at: Corner) -> (f32, Vec3) {
        let from = std::array::from_fn(|a| ((at[a] >> FINEST) - self.low[a]) as usize - NEAR / 2);
        let (full, to) = self.fine.sum(from, [&self.near; 3]);
        (full, to.normalize_or_zero())
    }

    /// Where it becomes less within two metres, if that is nearly the same way as is given. Where it
    /// is not there is an edge, and that stays.
    pub fn wide(&self, at: Corner, look: Vec3) -> Vec3 {
        let place: [i32; 3] = std::array::from_fn(|a| (at[a] >> FINEST) - self.low[a] - FAR);
        let by = place.map(|v| &self.wide[(v & 1) as usize]);
        let (_, to) = self.half.sum(place.map(|v| (v >> 1) as usize), by);
        let to = to.normalize_or_zero();
        look.lerp(to, smooth(0.8, 0.94, to.dot(look)))
            .normalize_or_zero()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_what_is_around_a_flat_surface_is_full() {
        for (first, by) in [
            (weights::<9>(-1.0, 0.25), 0.0),
            (weights(-1.125, 0.25), 0.5),
        ] {
            // A floor under the middle, which may be in the middle of a cell.
            let full = |i: usize| (4.0 + by - i as f32).clamp(0.0, 1.0);
            let sum = |k: usize| (0..9).map(|i| first[k][i] * full(i)).sum::<f32>();
            let all: f32 = first[0].iter().sum();
            assert!((all - 1.0).abs() < 1e-3 && (sum(0) - 0.5).abs() < 1e-3);
            assert!(sum(1) < -1.0 && first[1].iter().sum::<f32>().abs() < 1e-3);
        }
    }
}
