//! Blocks with `round`, as those of the ground can be: where nothing is around them, their corners
//! go towards what is there, so that hills and holes are smooth. A corner is in one place for all
//! blocks that share it, so nothing opens between them. Beside any other block it stays, so that
//! walls and floors are straight.
//!
//! Those that are `fine` too are smooth in all sizes, and beside each other. What they fill is cut
//! into cells as large as they can be: one where what is around it is as coarse as itself. A corner
//! of smaller ones on the edge of such a cell stays on that edge, wherever it goes.

use glam::{DVec2, DVec3, Vec3};
use lohko_models::detail::PILLAR;

use crate::{
    blocks::Blocks,
    cells::{Place, State},
    grid::{self, AIR, Corner, EMPTY},
    picture::TILE,
    quick::Quickly,
};

/// How far the corners of a cell are moved, in voxels: along x first, then y, then z.
pub(crate) type Moved = [Vec3; 8];

/// The smallest cells of what is `fine`.
pub(crate) const FINEST: u8 = 3;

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
#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Empty,
    /// Of a pillar, it has no number.
    Smooth(u16, f32),
    /// No corner of it moves.
    Straight,
    /// There are several things in it.
    Mixed,
}

/// Cells of which sizes there are.
#[derive(Clone, Copy, PartialEq)]
enum Sizes {
    /// Blocks of one size are smooth among themselves.
    One,
    /// What is `fine` is.
    All,
}

/// What is known of a cell, and of the corner of it that is lowest.
#[derive(Clone, Copy, Default)]
struct Slot {
    cell: Option<Cell>,
    corner: Option<Known>,
    look: Option<Vec3>,
    whole: Option<bool>,
}

/// Cells of a level around a chunk.
struct Cells {
    level: u8,
    low: Corner,
    side: i32,
    all: Vec<Slot>,
}

impl Cells {
    fn new((low, high): (Corner, Corner), level: u8) -> Self {
        let side = ((high[0] - low[0]) >> level) + 6;
        Self {
            level,
            low: low.map(|v| (v >> level) - 3),
            side,
            all: Vec::new(),
        }
    }

    fn slot(&mut self, at: Corner) -> Option<&mut Slot> {
        let [x, y, z]: Corner = std::array::from_fn(|a| (at[a] >> self.level) - self.low[a]);
        let is_in = |v: i32| (0..self.side).contains(&v);
        if !(is_in(x) && is_in(y) && is_in(z)) {
            return None;
        }
        if self.all.is_empty() {
            self.all = vec![Slot::default(); (self.side * self.side * self.side) as usize];
        }
        Some(&mut self.all[((z * self.side + y) * self.side + x) as usize])
    }
}

/// Where a corner of what is `fine` belongs.
#[derive(Clone, Copy)]
enum Hangs {
    /// It is one of cells of this level.
    At(u8),
    /// It is on the edge of a larger cell, and this far along its axes.
    On(Place, Vec3),
}

/// A corner of what is `fine`.
#[derive(Clone, Copy, Default)]
struct Point {
    hangs: Option<Hangs>,
    by: Option<Vec3>,
    look: Option<Vec3>,
    colour: Option<Option<Vec3>>,
}

/// How far around light comes from on ground of small cells, in the smallest cells. Slopes go up by
/// one of them at a time, and each step would be seen if it were less.
const REACHES: [usize; 2] = [4, 8];
/// So far out of its chunk is a corner that is asked for.
const OUTSIDE: i32 = 2;

/// Where the surface looks around each place in a chunk, from [`REACHES`] around it.
struct Wide {
    low: Corner,
    side: usize,
    looks: [Vec<Vec3>; 2],
    /// How much around it is not known, as something straight is there.
    odd: [Vec<f32>; 2],
}

impl Wide {
    fn new(state: &State, blocks: &Blocks, (low, high): (Corner, Corner)) -> Self {
        let far = REACHES[1] as i32;
        let low = low.map(|v| (v >> FINEST) - OUTSIDE);
        let side = ((high[0] >> FINEST) + OUTSIDE - low[0]) as usize + 1;
        let (from, all) = (low.map(|v| v - far), side - 1 + 2 * REACHES[1]);
        let (mut full, mut odd) = (vec![0.0f32; all.pow(3)], Vec::new());
        let ends = [from, from.map(|v| v + all as i32)];
        let bounds = ends.map(|c| c.map(|v| v << FINEST));
        state.grid.each(bounds, FINEST, &mut |at, size, number| {
            let is_ground = match blocks.shown(number) {
                // What stands on the ground and is no wall changes nothing in how it looks.
                None => return,
                Some(own) if own.waves || own.pillar => return,
                Some(own) => own.fine,
            };
            if !is_ground && odd.is_empty() {
                odd = vec![0.0; full.len()];
            }
            let to = if is_ground { &mut full } else { &mut odd };
            let [a, b]: [[usize; 3]; 2] = [0, 1 << size].map(|by| {
                std::array::from_fn(|a| {
                    (((at[a] + by) >> FINEST) - from[a]).clamp(0, all as i32) as usize
                })
            });
            for z in a[2]..b[2] {
                for y in a[1]..b[1] {
                    let row = (z * all + y) * all;
                    to[row + a[0]..row + b[0]].fill(1.0);
                }
            }
        });
        // It is smoothed along one axis after the other. Each time, the next one comes first.
        let along = |cells: &[f32], wide: usize, kernel: &[f32]| {
            let rows = cells.len() / wide;
            let mut out = vec![0.0f32; rows * side];
            let skip = REACHES[1] - kernel.len() / 2;
            for (i, row) in cells.chunks_exact(wide).enumerate() {
                for k in 0..side {
                    let part = &row[k + skip..][..kernel.len()];
                    out[k * rows + i] = part.iter().zip(kernel).map(|(a, b)| a * b).sum();
                }
            }
            out
        };
        let kernels = REACHES.map(|reach| {
            let turn =
                |i: usize| (i as f32 + 0.5 - reach as f32) / reach as f32 * std::f32::consts::PI;
            let across: Vec<f32> = (0..2 * reach).map(|i| 1.0 + turn(i).cos()).collect();
            let slope: Vec<f32> = (0..2 * reach).map(|i| -turn(i).sin()).collect();
            (across, slope)
        });
        let looks = kernels.each_ref().map(|(across, slope)| {
            let [flat, x] = [across, slope].map(|k| along(&full, all, k));
            let [even, y] = [across, slope].map(|k| along(&flat, all, k));
            let x = along(&along(&x, all, across), all, across);
            let y = along(&y, all, across);
            let z = along(&even, all, slope);
            let all = x.iter().zip(&y).zip(&z);
            all.map(|((x, y), z)| Vec3::new(*x, *y, *z).normalize_or_zero())
                .collect()
        });
        let odd = kernels.map(|(across, _)| {
            if odd.is_empty() {
                return Vec::new();
            }
            let most = (across.len() as f32).powi(3);
            let some = along(&odd, all, &across);
            let some = along(&along(&some, all, &across), all, &across);
            some.iter().map(|v| v / most).collect()
        });
        Self {
            low,
            side,
            looks,
            odd,
        }
    }

    /// Goes from a look to those from farther around, for as long as they are nearly the same.
    /// Where they are not there is an edge, and that stays.
    fn even(&self, at: Corner, near: Vec3) -> Vec3 {
        let [x, y, z]: [usize; 3] =
            std::array::from_fn(|a| ((at[a] >> FINEST) - self.low[a]) as usize);
        if [x, y, z].iter().any(|v| *v >= self.side) {
            return near;
        }
        let i = (z * self.side + y) * self.side + x;
        let mut look = near;
        for (looks, odd) in self.looks.iter().zip(&self.odd) {
            let mut share = smooth(0.8, 0.94, looks[i].dot(look));
            share *= 1.0 - odd.get(i).map_or(0.0, |v| smooth(0.0, 0.2, *v));
            look = look.lerp(looks[i], share).normalize_or_zero();
        }
        look
    }
}

/// A place, for maps.
type Key = [u64; 2];

fn key((level, [x, y, z]): Place, sizes: Sizes) -> Key {
    let [x, y, z] = [x, y, z].map(|v| u64::from(v as u32));
    let level = u64::from(level) | u64::from(sizes == Sizes::All) << 8;
    [x | y << 32, z | level << 32]
}

/// Works out the corners of the blocks of a node, each one once.
pub(crate) struct Bends<'a> {
    state: &'a State,
    blocks: &'a Blocks,
    known: Quickly<Key, Slot>,
    points: Quickly<Key, Point>,
    near: Vec<(Sizes, Cells)>,
    /// Of what is `fine`, once it is asked for.
    wide: Option<Wide>,
    ends: Option<(Corner, Corner)>,
}

impl<'a> Bends<'a> {
    pub fn new(state: &'a State, blocks: &'a Blocks) -> Self {
        Self {
            state,
            blocks,
            known: Quickly::default(),
            points: Quickly::default(),
            near: Vec::new(),
            wide: None,
            ends: None,
        }
    }

    /// The same, for all that is in a chunk: what is around it is looked up only once.
    pub fn of_chunk(state: &'a State, blocks: &'a Blocks, chunk: Corner, wide: i32) -> Self {
        let ends = (chunk, chunk.map(|v| v + wide));
        let mut near = vec![(Sizes::One, Cells::new(ends, TILE))];
        if blocks.fine {
            near.extend((FINEST..=TILE).map(|level| (Sizes::All, Cells::new(ends, level))));
        }
        Self {
            near,
            ends: Some(ends),
            ..Self::new(state, blocks)
        }
    }

    fn sizes(&self, number: u16) -> Sizes {
        match self.blocks.shown(number).is_some_and(|s| s.fine) {
            true => Sizes::All,
            false => Sizes::One,
        }
    }

    /// Cuts a cell of something `fine` into those that its sides are drawn in, and are solid in.
    /// If a side is given, only those that touch it.
    pub fn cut(&mut self, place: Place, side: Option<usize>, f: &mut dyn FnMut(&mut Self, Place)) {
        if place.0 <= FINEST || self.whole(place) {
            return f(self, place);
        }
        let level = place.0 - 1;
        for i in 0..8 {
            if side.is_none_or(|side| i >> (side / 2) & 1 == side % 2) {
                self.cut((level, grid::octant(place.1, level, i)), side, f);
            }
        }
    }

    /// How the corners of a cell of a block move, as [`Self::cut`] gives them. None if it is as
    /// straight as any other.
    pub fn of(&mut self, number: u16, place: Place) -> Option<Moved> {
        if self.blocks.shown(number)?.round <= 0.0 {
            return None;
        }
        let all: Moved = std::array::from_fn(|i| self.by(number, (place.0, corner_at(place, i))));
        all.iter().any(|by| *by != Vec3::ZERO).then_some(all)
    }

    /// How far a corner of a block moves.
    fn by(&mut self, number: u16, place: Place) -> Vec3 {
        match self.sizes(number) {
            Sizes::One => self.corner(place, Sizes::One).by,
            Sizes::All => self.point_by(place.1),
        }
    }

    fn point_by(&mut self, at: Corner) -> Vec3 {
        if let Some(by) = self.point(at).by {
            return by;
        }
        let by = match self.hangs(at) {
            Hangs::At(level) => self.corner((level, at), Sizes::All).by,
            Hangs::On(cell, along) => between(along, |i| self.point_by(corner_at(cell, i))),
        };
        self.point(at).by = Some(by);
        by
    }

    /// Where the surface looks at a corner of a block, as light sees it. That is worked out from
    /// farther around than its place is, or each step of a hill would be seen in its light. Zero
    /// where each side looks its own way.
    pub fn looks(&mut self, number: u16, place: Place) -> Vec3 {
        match self.sizes(number) {
            Sizes::One => self.look(place, Sizes::One),
            Sizes::All => self.point_look(place.1),
        }
    }

    fn point_look(&mut self, at: Corner) -> Vec3 {
        if let Some(look) = self.point(at).look {
            return look;
        }
        let look = match self.hangs(at) {
            Hangs::At(level) => {
                let near = self.look((level, at), Sizes::All);
                match self.ends {
                    // Of large cells it is from as far around already.
                    Some(ends) if level < TILE && near != Vec3::ZERO => {
                        let new = || Wide::new(self.state, self.blocks, ends);
                        self.wide.get_or_insert_with(new).even(at, near)
                    }
                    _ => near,
                }
            }
            Hangs::On(cell, along) => {
                between(along, |i| self.point_look(corner_at(cell, i))).normalize_or_zero()
            }
        };
        self.point(at).look = Some(look);
        look
    }

    /// The colour of a surface at a corner of a block: that of all smooth blocks whose sides meet
    /// there. None if something else is there too.
    pub fn colour(
        &mut self,
        number: u16,
        place: Place,
        of: &mut dyn FnMut(u16) -> Vec3,
    ) -> Option<Vec3> {
        match self.sizes(number) {
            Sizes::One => mean(&self.corner(place, Sizes::One), of),
            Sizes::All => self.point_colour(place.1, of),
        }
    }

    fn point_colour(&mut self, at: Corner, of: &mut dyn FnMut(u16) -> Vec3) -> Option<Vec3> {
        if let Some(colour) = self.point(at).colour {
            return colour;
        }
        let colour = match self.hangs(at) {
            Hangs::At(level) => mean(&self.corner((level, at), Sizes::All), of),
            Hangs::On(cell, along) => {
                let mut all = Some(Vec3::ZERO);
                let sum = between(along, |i| {
                    let own = self.point_colour(corner_at(cell, i), of);
                    if own.is_none() {
                        all = None;
                    }
                    own.unwrap_or_default()
                });
                all.map(|_| sum)
            }
        };
        self.point(at).colour = Some(colour);
        colour
    }

    fn point(&mut self, at: Corner) -> &mut Point {
        self.points.entry(key((0, at), Sizes::All)).or_default()
    }

    /// The largest cells at a corner say where it goes.
    fn hangs(&mut self, at: Corner) -> Hangs {
        if let Some(hangs) = self.point(at).hangs {
            return hangs;
        }
        let mut found = Hangs::At(FINEST);
        'all: for level in (FINEST + 1..=TILE).rev() {
            for i in 0..8 {
                let beside: Corner = std::array::from_fn(|a| at[a] - (i >> a & 1));
                let cell = (level, grid::corner(beside, level));
                let is_solid = matches!(self.cell(cell, Sizes::All), Cell::Smooth(1.., _));
                if !is_solid || !self.whole(cell) {
                    continue;
                }
                let along: Corner = std::array::from_fn(|a| at[a] - cell.1[a]);
                let wide = 1 << level;
                found = match along.iter().all(|v| v % wide == 0) {
                    true => Hangs::At(level),
                    false => {
                        let along = Vec3::from(along.map(|v| v as f32)) / wide as f32;
                        Hangs::On(cell, along)
                    }
                };
                break 'all;
            }
        }
        self.point(at).hangs = Some(found);
        found
    }

    /// Is all around a cell of one kind in cells as large as it is?
    fn whole(&mut self, place: Place) -> bool {
        if let Some(whole) = self.slot(place, Sizes::All).whole {
            return whole;
        }
        let (level, at) = place;
        let whole = (0..27).all(|i| {
            let by = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1];
            let beside = std::array::from_fn(|a| at[a] + (by[a] << level));
            self.cell((level, beside), Sizes::All) != Cell::Mixed
        });
        self.slot(place, Sizes::All).whole = Some(whole);
        whole
    }

    fn look(&mut self, place: Place, sizes: Sizes) -> Vec3 {
        if let Some(known) = self.slot(place, sizes).look {
            return known;
        }
        let own = self.corner(place, sizes).out.unwrap_or_default();
        let all = match own == Vec3::ZERO {
            true => own,
            false => self.wide_look(place, sizes, own),
        };
        self.slot(place, sizes).look = Some(all);
        all
    }

    /// From the four cells along each axis that are nearest to a corner.
    fn wide_look(&mut self, (level, at): Place, sizes: Sizes, own: Vec3) -> Vec3 {
        const ALONG: [f32; 4] = [-1.0, -1.0, 1.0, 1.0];
        const ACROSS: [f32; 4] = [1.0, 3.0, 3.0, 1.0];
        let mut to = Vec3::ZERO;
        for i in 0..64 {
            let by = [i & 3, i >> 2 & 3, i >> 4];
            let place = |by: [usize; 3]| {
                let at = std::array::from_fn(|a| at[a] + ((by[a] as i32 - 2) << level));
                (level, at)
            };
            let mut cell = self.cell(place(by), sizes);
            // Ground goes on under what stands on it or beside it as it is before that.
            if matches!(cell, Cell::Straight | Cell::Mixed) {
                cell = self.cell(place(by.map(|v| v.clamp(1, 2))), sizes);
            }
            if cell != Cell::Empty {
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

    fn slot(&mut self, place: Place, sizes: Sizes) -> &mut Slot {
        let near = self
            .near
            .iter_mut()
            .find(|(own, cells)| (*own, cells.level) == (sizes, place.0));
        match near.and_then(|(_, cells)| cells.slot(place.1)) {
            Some(slot) => slot,
            None => self.known.entry(key(place, sizes)).or_default(),
        }
    }

    fn cell(&mut self, place: Place, sizes: Sizes) -> Cell {
        if let Some(cell) = self.slot(place, sizes).cell {
            return cell;
        }
        let cell = match sizes {
            Sizes::One => cell(self.state, self.blocks, place),
            Sizes::All => fine_cell(self.state, self.blocks, place),
        };
        self.slot(place, sizes).cell = Some(cell);
        cell
    }

    fn corner(&mut self, place: Place, sizes: Sizes) -> Known {
        if let Some(known) = self.slot(place, sizes).corner {
            return known;
        }
        let known = self.new_corner(place, sizes);
        self.slot(place, sizes).corner = Some(known);
        known
    }

    fn new_corner(&mut self, (level, at): Place, sizes: Sizes) -> Known {
        let (mut to, mut count, mut round) = (Vec3::ZERO, 0, 1.0f32);
        let (mut full, mut smooth) = ([false; 8], [EMPTY; 8]);
        for i in 0..8 {
            let side = [0, 1, 2].map(|a| i >> a & 1);
            let beside: Corner = std::array::from_fn(|a| at[a] + ((side[a] - 1) << level));
            match self.cell((level, beside), sizes) {
                Cell::Empty => continue,
                Cell::Straight | Cell::Mixed => return Known::default(),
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
        // Half of what is around it is ground where that is flat, and there it stays.
        let by = to.normalize_or_zero() * (4 - count) as f32 / 4.0 * round;
        // What is half or a quarter of the way between two of these is still in the steps that the
        // renderer knows.
        let steps = match sizes {
            Sizes::One => 4.0,
            Sizes::All => 4.0 / (1u32 << (level - FINEST)) as f32,
        };
        Known {
            by: (by * (1u32 << level) as f32 * steps).round() / steps,
            out: Some(-to),
            seen: std::array::from_fn(|i| if open(i) { smooth[i] } else { EMPTY }),
        }
    }
}

/// From 0 to 1 between two values, without an edge.
pub(crate) fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let v = ((v - from) / (to - from)).clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// The colour that all together have.
fn mean(known: &Known, of: &mut dyn FnMut(u16) -> Vec3) -> Option<Vec3> {
    known.out?;
    let mut all = known.seen.into_iter().filter(|n| *n != EMPTY).map(of);
    let first = all.next()?;
    let (mut sum, mut count, mut same) = (first, 1.0, true);
    for one in all {
        (sum, count, same) = (sum + one, count + 1.0, same && one == first);
    }
    Some(if same { first } else { sum / count })
}

/// What is at a place in a cell, from what is at its corners.
fn between(along: Vec3, mut of: impl FnMut(usize) -> Vec3) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for i in 0..8 {
        let share: f32 = (0..3)
            .map(|a| {
                if i >> a & 1 == 1 {
                    along[a]
                } else {
                    1.0 - along[a]
                }
            })
            .product();
        if share > 0.0 {
            sum += of(i) * share;
        }
    }
    sum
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
        Some(own) if own.level != level || own.fine => Cell::Straight,
        Some(own) if own.pillar => Cell::Smooth(EMPTY, 1.0),
        Some(own) if own.round > 0.0 => Cell::Smooth(number, own.round),
        _ => Cell::Straight,
    }
}

/// The same for what is `fine`. It counts how much is of one kind, not in which blocks.
fn fine_cell(state: &State, blocks: &Blocks, (level, at): Place) -> Cell {
    if at.iter().any(|v| !(-grid::FAR..grid::FAR).contains(v)) {
        return Cell::Straight;
    }
    let is_open = |n: u16| matches!(n, EMPTY | AIR) || blocks.shown(n).is_some_and(|own| own.waves);
    let Some(number) = state.grid.get(at, level) else {
        return match state.grid.all(at, level, &is_open) {
            true => Cell::Empty,
            false if level <= FINEST => Cell::Straight,
            false => Cell::Mixed,
        };
    };
    if is_open(number) {
        return Cell::Empty;
    }
    match blocks.shown(number) {
        Some(own) if own.pillar => Cell::Smooth(EMPTY, 1.0),
        Some(own) if own.round > 0.0 && own.fine => Cell::Smooth(number, own.round),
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
        DVec3::from(at.map(f64::from)) + corner * wide + moved[i].as_dvec3()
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
            // One along an edge meets both sides there, and comes in before it goes out.
            let off = -1e-9 * out.length_squared();
            let within = |p: DVec3, q: DVec3| (q - p).cross(at - p).dot(out) >= off;
            let is_first = first.is_none_or(|(t, side)| match side.is_none() && goes < 0.0 {
                true => there < t + 1e-9,
                false => there < t - 1e-9,
            });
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
        // Through its edges it comes in from outside, wherever it goes.
        for i in 0..100 {
            let along = f64::from(i) / 100.0;
            let edge = DVec3::new(32.0, 32.0, along * 32.0 - 32.0);
            let way = DVec3::new(0.9, -0.3 - along, 0.3);
            let (there, side) = meet(&straight, (edge - way * 7.0, way * 10.0)).unwrap();
            assert!((there - 0.7).abs() < 1e-6 && side.is_some(), "{i}: {there}");
        }
    }
}
