//! Blocks with `round`, as those of the ground can be: where nothing is around them, their corners
//! go towards what is there, so that hills and holes are smooth. A corner is in one place for all
//! blocks that share it, so nothing opens between them. Beside any other block it stays, so that
//! walls and floors are straight.

use std::collections::HashMap;

use glam::{DVec3, Vec3};

use crate::{
    blocks::Blocks,
    cells::{Place, State},
    grid::{Corner, EMPTY},
};

/// How far the corners of a block are moved, by its width, and where the surface looks there: along
/// x first, then y, then z.
pub(crate) type Moved = [(Vec3, Vec3); 8];

/// Works out the corners of the blocks of a node, each one once.
pub(crate) struct Bends<'a> {
    state: &'a State,
    blocks: &'a Blocks,
    known: HashMap<Place, (Vec3, Vec3)>,
}

impl<'a> Bends<'a> {
    pub fn new(state: &'a State, blocks: &'a Blocks) -> Self {
        Self {
            state,
            blocks,
            known: HashMap::new(),
        }
    }

    /// Of the block of a number at a place. None if it is as straight as any other.
    pub fn of(&mut self, number: u16, (level, at): Place) -> Option<Moved> {
        let shown = self.blocks.shown(number)?;
        if shown.round <= 0.0 {
            return None;
        }
        let all: Moved = std::array::from_fn(|i| {
            let corner = [0, 1, 2].map(|a| at[a] + (((i >> a & 1) as i32) << level));
            self.corner((level, corner))
        });
        all.iter().any(|(by, _)| *by != Vec3::ZERO).then_some(all)
    }

    fn corner(&mut self, place: Place) -> (Vec3, Vec3) {
        let (state, blocks) = (self.state, self.blocks);
        *self
            .known
            .entry(place)
            .or_insert_with(|| corner(state, blocks, place))
    }
}

fn corner(state: &State, blocks: &Blocks, (level, at): Place) -> (Vec3, Vec3) {
    let (mut to, mut count, mut round) = (Vec3::ZERO, 0, 1.0f32);
    for i in 0..8 {
        let side = [0, 1, 2].map(|a| i >> a & 1);
        let beside: Corner = std::array::from_fn(|a| at[a] + ((side[a] - 1) << level));
        let number = state.seen(blocks, beside, level);
        if number == EMPTY {
            continue;
        }
        // What is of another size could not follow.
        let own = blocks.shown(number);
        let Some(own) = own.filter(|s| s.round > 0.0 && s.level == level) else {
            return (Vec3::ZERO, Vec3::ZERO);
        };
        round = round.min(own.round);
        to += Vec3::from(side.map(|v: i32| (v * 2 - 1) as f32));
        count += 1;
    }
    // Half of what is around it is ground where that is flat, and there it stays.
    let to = to.normalize_or_zero();
    (to * (4 - count) as f32 / 4.0 * round, -to)
}

/// Where the corners of a block are, in voxels.
pub(crate) fn corners((level, at): Place, moved: &Moved) -> [DVec3; 8] {
    let wide = f64::from(1u32 << level);
    std::array::from_fn(|i| {
        let corner = DVec3::from([0, 1, 2].map(|a| f64::from(i as u32 >> a & 1)));
        DVec3::from(at.map(f64::from)) + (corner + moved[i].0.as_dvec3()) * wide
    })
}

/// The corners of a side, around it as seen from outside. Sides are in the order of the pieces of
/// a block.
pub(crate) fn ring(side: usize) -> [usize; 4] {
    let (axis, up) = (side / 2, side % 2);
    let [b, c] = [1, 2].map(|i| 1 << ((axis + i) % 3));
    let on = up << axis;
    match up {
        1 => [on, on | b, on | b | c, on | c],
        _ => [on, on | c, on | b | c, on | b],
    }
}

/// Both triangles of a side.
pub(crate) fn triangles(corners: &[DVec3; 8], side: usize) -> [[DVec3; 3]; 2] {
    let [a, b, c, d] = ring(side).map(|i| corners[i]);
    [[a, b, c], [a, c, d]]
}

/// Which share of its way a ray has gone when it comes into a block, and through which side. That
/// is none if it begins inside.
pub(crate) fn meet(
    corners: &[DVec3; 8],
    (start, way): (DVec3, DVec3),
) -> Option<(f64, Option<usize>)> {
    let mut first: Option<(f64, Option<usize>)> = None;
    for side in 0..6 {
        for [a, b, c] in triangles(corners, side) {
            let out = (b - a).cross(c - a);
            let goes = way.dot(out);
            if goes.abs() < 1e-12 {
                continue;
            }
            let there = (a - start).dot(out) / goes;
            let at = start + way * there;
            let within = |p: DVec3, q: DVec3| (q - p).cross(at - p).dot(out) >= -1e-9;
            let is_first = first.is_none_or(|(t, _)| there < t);
            if there >= 0.0 && is_first && within(a, b) && within(b, c) && within(c, a) {
                first = Some((there, (goes < 0.0).then_some(side)));
            }
        }
    }
    // The first that it met was the way out.
    first.map(|(there, side)| (if side.is_some() { there } else { 0.0 }, side))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_look_out_and_rays_find_them() {
        let straight = corners((5, [32, 0, -32]), &Moved::default());
        let middle = DVec3::new(48.0, 16.0, -16.0);
        for side in 0..6 {
            let mut out = DVec3::ZERO;
            out[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
            for [a, b, c] in triangles(&straight, side) {
                assert!((b - a).cross(c - a).normalize().dot(out) > 0.999, "{side}");
            }
            let off = DVec3::new(1.0, 2.0, 3.0);
            let ray = (middle + out * 32.0 + off * (1.0 - out.abs()), out * -64.0);
            assert_eq!(meet(&straight, ray), Some((0.25, Some(side))));
        }
        assert_eq!(
            meet(&straight, (middle, DVec3::X * 100.0)),
            Some((0.0, None))
        );
        assert_eq!(meet(&straight, (middle + 40.0, DVec3::X * 100.0)), None);
    }
}
