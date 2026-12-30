//! Blocks with `round`, as those of the ground can be: where nothing is around them, their corners
//! go towards what is there, so that hills and holes are smooth. A corner is in one place for all
//! blocks that share it, so nothing opens between them. Beside any other block it stays, so that
//! walls and floors are straight.

use glam::{DVec2, DVec3, Vec3};
use lohko_models::detail::PILLAR;

use crate::{
    blocks::Blocks,
    cells::{Place, State},
    grid::{Corner, EMPTY},
    picture::TILE,
    quick::Quickly,
};

/// How far the corners of a block are moved, by its width: along x first, then y, then z.
pub(crate) type Moved = [Vec3; 8];

/// What is around a corner.
#[derive(Clone, Copy, Default)]
struct Known {
    /// How far it moves.
    by: Vec3,
    /// To where there is less, and farther the more there is on the other side. None if something
    /// that is not smooth is around it.
    out: Option<Vec3>,
    /// The blocks whose sides meet there, 0 for the others.
    seen: [u16; 8],
}

/// What a cell is for its corners.
#[derive(Clone, Copy)]
enum Cell {
    Empty,
    /// Of a pillar, it has no number.
    Smooth(u16, f32),
    /// No corner of it moves.
    Straight,
}

/// What is known of a cell, and of the corner of it that is lowest.
#[derive(Clone, Copy, Default)]
struct Slot {
    cell: Option<Cell>,
    corner: Option<Known>,
    look: Option<Vec3>,
}

/// Cells of [`TILE`] around a chunk.
struct Cells {
    low: Corner,
    side: i32,
    all: Vec<Slot>,
}

impl Cells {
    fn slot(&mut self, (level, at): Place) -> Option<&mut Slot> {
        let [x, y, z]: Corner = std::array::from_fn(|a| (at[a] >> TILE) - self.low[a]);
        let is_in = |v: i32| (0..self.side).contains(&v);
        let found = level == TILE && is_in(x) && is_in(y) && is_in(z);
        found.then(|| &mut self.all[((z * self.side + y) * self.side + x) as usize])
    }
}

/// A place, for maps.
type Key = [u64; 2];

fn key((level, [x, y, z]): Place) -> Key {
    let [x, y, z] = [x, y, z].map(|v| u64::from(v as u32));
    [x | y << 32, z | u64::from(level) << 32]
}

/// Works out the corners of the blocks of a node, each one once.
pub(crate) struct Bends<'a> {
    state: &'a State,
    blocks: &'a Blocks,
    known: Quickly<Key, Slot>,
    near: Option<Cells>,
}

impl<'a> Bends<'a> {
    pub fn new(state: &'a State, blocks: &'a Blocks) -> Self {
        Self {
            state,
            blocks,
            known: Quickly::default(),
            near: None,
        }
    }

    /// Of the block of a number at a place. None if it is as straight as any other.
    pub fn of(&mut self, number: u16, (level, at): Place) -> Option<Moved> {
        if self.blocks.shown(number)?.round <= 0.0 {
            return None;
        }
        let all: Moved =
            std::array::from_fn(|i| self.corner((level, corner_at((level, at), i))).by);
        all.iter().any(|by| *by != Vec3::ZERO).then_some(all)
    }

    /// The same, for all that is in a chunk: what is around it is looked up only once.
    pub fn of_chunk(state: &'a State, blocks: &'a Blocks, chunk: Corner, wide: i32) -> Self {
        let side = (wide >> TILE) + 4;
        let near = Cells {
            low: chunk.map(|v| (v >> TILE) - 2),
            side,
            all: vec![Slot::default(); (side * side * side) as usize],
        };
        Self {
            near: Some(near),
            ..Self::new(state, blocks)
        }
    }

    /// Where the surface looks at a corner, as light sees it. That is worked out from farther
    /// around than its place is, or each step of a hill would be seen in its light. Zero where
    /// each side looks its own way.
    pub fn looks(&mut self, (level, at): Place) -> Vec3 {
        if let Some(known) = self.slot((level, at)).look {
            return known;
        }
        let own = self.corner((level, at)).out.unwrap_or_default();
        let all = match own == Vec3::ZERO {
            true => own,
            false => self.wide_look((level, at), own),
        };
        self.slot((level, at)).look = Some(all);
        all
    }

    /// From the four cells along each axis that are nearest to a corner.
    fn wide_look(&mut self, (level, at): Place, own: Vec3) -> Vec3 {
        const ALONG: [f32; 4] = [-1.0, -1.0, 1.0, 1.0];
        const ACROSS: [f32; 4] = [1.0, 3.0, 3.0, 1.0];
        let mut to = Vec3::ZERO;
        for i in 0..64 {
            let by = [i & 3, i >> 2 & 3, i >> 4];
            let place =
                |by: [usize; 3]| std::array::from_fn(|a| at[a] + ((by[a] as i32 - 2) << level));
            let mut cell = self.cell((level, place(by)));
            // Ground goes on under what stands on it or beside it as it is before that.
            if matches!(cell, Cell::Straight) {
                cell = self.cell((level, place(by.map(|v| v.clamp(1, 2)))));
            }
            if !matches!(cell, Cell::Empty) {
                let [x, y, z] = by;
                to.x += ALONG[x] * ACROSS[y] * ACROSS[z];
                to.y += ACROSS[x] * ALONG[y] * ACROSS[z];
                to.z += ACROSS[x] * ACROSS[y] * ALONG[z];
            }
        }
        // What is farther may be the other side of something thin.
        let own = own.normalize();
        let all = (-to).normalize_or_zero();
        if all.dot(own) > 0.1 { all } else { own }
    }

    /// The colour of a surface at a corner: that of all smooth blocks whose sides meet there. None
    /// if they are of one colour, or if something else is there too.
    pub fn colour(&mut self, place: Place, of: &mut dyn FnMut(u16) -> Vec3) -> Option<Vec3> {
        let known = self.corner(place);
        known.out?;
        let mut all = known.seen.into_iter().filter(|n| *n != EMPTY).map(of);
        let first = all.next()?;
        let (mut sum, mut count, mut same) = (first, 1.0, true);
        for one in all {
            (sum, count, same) = (sum + one, count + 1.0, same && one == first);
        }
        (!same).then(|| sum / count)
    }

    fn cell(&mut self, place: Place) -> Cell {
        let near = self.near.as_mut().and_then(|near| near.slot(place));
        let new = || cell(self.state, self.blocks, place);
        near.map_or_else(new, |slot| *slot.cell.get_or_insert_with(new))
    }

    fn corner(&mut self, place: Place) -> Known {
        if let Some(known) = self.slot(place).corner {
            return known;
        }
        let known = self.new_corner(place);
        self.slot(place).corner = Some(known);
        known
    }

    fn slot(&mut self, place: Place) -> &mut Slot {
        match self.near.as_mut().and_then(|near| near.slot(place)) {
            Some(slot) => slot,
            None => self.known.entry(key(place)).or_default(),
        }
    }

    fn new_corner(&mut self, (level, at): Place) -> Known {
        let (mut to, mut count, mut round) = (Vec3::ZERO, 0, 1.0f32);
        let (mut full, mut smooth) = ([false; 8], [EMPTY; 8]);
        for i in 0..8 {
            let side = [0, 1, 2].map(|a| i >> a & 1);
            let beside: Corner = std::array::from_fn(|a| at[a] + ((side[a] - 1) << level));
            match self.cell((level, beside)) {
                Cell::Empty => continue,
                Cell::Straight => return Known::default(),
                Cell::Smooth(number, own) => {
                    full[i as usize] = true;
                    smooth[i as usize] = number;
                    round = round.min(own);
                }
            }
            to += Vec3::from(side.map(|v: i32| (v * 2 - 1) as f32));
            count += 1;
        }
        let open = |i: usize| [1, 2, 4].iter().any(|by| !full[i ^ by]);
        Known {
            // Half of what is around it is ground where that is flat, and there it stays.
            by: to.normalize_or_zero() * (4 - count) as f32 / 4.0 * round,
            out: Some(-to),
            seen: std::array::from_fn(|i| if open(i) { smooth[i] } else { EMPTY }),
        }
    }
}

fn cell(state: &State, blocks: &Blocks, (level, at): Place) -> Cell {
    let number = state.seen(blocks, at, level);
    if number == EMPTY {
        return Cell::Empty;
    }
    match blocks.shown(number) {
        // Ground goes on under water, and up to the trunk of a tree.
        Some(own) if own.waves => Cell::Empty,
        // What is of another size could not follow.
        Some(own) if own.level != level => Cell::Straight,
        Some(own) if own.pillar => Cell::Smooth(EMPTY, 1.0),
        Some(own) if own.round > 0.0 => Cell::Smooth(number, own.round),
        _ => Cell::Straight,
    }
}

/// Where a corner of a block is before it moves.
pub(crate) fn corner_at((level, at): Place, i: usize) -> Corner {
    std::array::from_fn(|a| at[a] + (((i >> a & 1) as i32) << level))
}

/// Where the corners of a block are, in voxels.
pub(crate) fn corners((level, at): Place, moved: &Moved) -> [DVec3; 8] {
    let wide = f64::from(1u32 << level);
    std::array::from_fn(|i| {
        let corner = DVec3::from([0, 1, 2].map(|a| f64::from(i as u32 >> a & 1)));
        DVec3::from(at.map(f64::from)) + (corner + moved[i].as_dvec3()) * wide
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

/// The same of a pillar that stands in a cell. Its sides are those of the cell that they look at.
pub(crate) fn meet_pillar(
    (level, at): Place,
    (start, way): (DVec3, DVec3),
) -> Option<(f64, Option<usize>)> {
    let wide = f64::from(1u32 << level);
    let middle = DVec3::from(at.map(f64::from)) + DVec3::new(0.5, 0.0, 0.5) * wide;
    let reach = f64::from(PILLAR) * wide / 2.0;
    let from = start - middle;
    let (mut enters, mut leaves) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut side = None;
    // Between its ends.
    if way.y.abs() > 1e-12 {
        let [a, b] = [-from.y / way.y, (wide - from.y) / way.y];
        (enters, leaves) = (a.min(b), a.max(b));
        side = Some(if way.y > 0.0 { 2 } else { 3 });
    } else if !(0.0..=wide).contains(&from.y) {
        return None;
    }
    // And within the circle.
    let (flat, off) = (DVec2::new(way.x, way.z), DVec2::new(from.x, from.z));
    let (a, b) = (flat.length_squared(), off.dot(flat));
    let c = off.length_squared() - reach * reach;
    if a < 1e-12 {
        if c > 0.0 {
            return None;
        }
    } else {
        let root = b * b - a * c;
        if root <= 0.0 {
            return None;
        }
        let [first, last] = [-1.0, 1.0].map(|sign| (-b + sign * root.sqrt()) / a);
        if first > enters {
            enters = first;
            let out = off + flat * first;
            side = Some(match out.x.abs() > out.y.abs() {
                true => usize::from(out.x > 0.0),
                false => 4 + usize::from(out.y > 0.0),
            });
        }
        leaves = leaves.min(last);
    }
    if enters >= leaves || leaves < 0.0 {
        return None;
    }
    // One that begins inside comes in through no side.
    Some(if enters < 0.0 {
        (0.0, None)
    } else {
        (enters, side)
    })
}

/// The sides of a pillar that stands in a cell, as a body meets them. Those at its ends are only
/// there if they are asked for: the lower and the upper one.
pub(crate) fn pillar((level, at): Place, ends: [bool; 2]) -> Vec<[DVec3; 3]> {
    const SIDES: usize = 12;
    let wide = f64::from(1u32 << level);
    let middle = DVec3::from(at.map(f64::from)) + DVec3::new(0.5, 0.0, 0.5) * wide;
    let reach = f64::from(PILLAR) * wide / 2.0;
    let edge = |i: usize| {
        let turn = (i % SIDES) as f64 / SIDES as f64 * std::f64::consts::TAU;
        middle + DVec3::new(turn.cos(), 0.0, turn.sin()) * reach
    };
    let up = DVec3::Y * wide;
    let mut all = Vec::new();
    for i in 0..SIDES {
        let (a, b) = (edge(i), edge(i + 1));
        all.extend([[a, a + up, b + up], [a, b + up, b]]);
        if ends[0] {
            all.push([middle, a, b]);
        }
        if ends[1] {
            all.push([middle + up, b + up, a + up]);
        }
    }
    all
}

/// Which share of its way a ray has gone when it comes into a block, and through which side. That
/// is none if it begins inside.
pub(crate) fn meet(
    corners: &[DVec3; 8],
    (start, way): (DVec3, DVec3),
) -> Option<(f64, Option<usize>)> {
    let own = corners.map(|corner| corner - start);
    let along = own.map(|corner| corner.dot(way) / way.length_squared());
    // On which side of an edge the ray goes by. The other way round it is exactly the opposite, so
    // no ray slips through between two triangles, also where it goes just along their edge.
    let past = |a: usize, b: usize| own[a].cross(own[b]).dot(way);
    let (mut enters, mut leaves) = (None::<(f64, usize)>, f64::INFINITY);
    for side in 0..6 {
        let [a, b, c, d] = ring(side);
        for [a, b, c] in [[a, b, c], [a, c, d]] {
            let by = [past(b, c), past(c, a), past(a, b)];
            let goes: f64 = by.iter().sum();
            let within = by.iter().all(|v| *v >= 0.0) || by.iter().all(|v| *v <= 0.0);
            if !within || goes == 0.0 {
                continue;
            }
            let there = (by[0] * along[a] + by[1] * along[b] + by[2] * along[c]) / goes;
            if there < 0.0 {
                continue;
            }
            if goes > 0.0 {
                leaves = leaves.min(there);
            } else if enters.is_none_or(|(first, _)| there < first) {
                enters = Some((there, side));
            }
        }
    }
    // One that only touches an edge comes in and leaves there at once.
    let touch = 1e-6 / way.length();
    match enters {
        Some((there, side)) if there <= leaves + touch => Some((there, Some(side))),
        // The first that it met was the way out.
        _ => leaves.is_finite().then_some((0.0, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pillar_is_met_where_it_is() {
        let at = (5, [32, 0, -32]);
        let middle = DVec3::new(48.0, 16.0, -16.0);
        let reach = 16.0 * f64::from(PILLAR);
        let ray = |from: DVec3, way: DVec3| meet_pillar(at, (middle + from, way));
        let (there, side) = ray(DVec3::X * 32.0, DVec3::X * -64.0).unwrap();
        assert!((there - (32.0 - reach) / 64.0).abs() < 1e-9 && side == Some(1));
        assert_eq!(ray(DVec3::Y * 48.0, DVec3::Y * -64.0), Some((0.5, Some(3))));
        assert_eq!(ray(DVec3::ZERO, DVec3::X), Some((0.0, None)));
        // Past its edge, in the corner of its cell, and away from it.
        assert_eq!(ray(DVec3::new(15.0, 0.0, 40.0), DVec3::Z * -80.0), None);
        assert_eq!(ray(DVec3::new(14.0, 40.0, 14.0), DVec3::Y * -80.0), None);
        assert_eq!(ray(DVec3::X * 32.0, DVec3::X * 64.0), None);
        // What bodies meet looks outward everywhere.
        for [a, b, c] in pillar(at, [true; 2]) {
            let out = (a + b + c) / 3.0 - middle;
            assert!((b - a).cross(c - a).dot(out) > 0.0, "{out}");
        }
    }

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
