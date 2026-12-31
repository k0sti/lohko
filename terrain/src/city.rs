//! Cities of the huge world. A city stands on ground that is made level for it, around a
//! square with a clock tower: towers in the middle, rows of houses around them, and
//! small houses with gardens at the edge. All of it follows from the seed and the place, one
//! block at a time, so nothing needs to know the whole city.
//!
//! A building is a few boxes and roofs, as [`Part`]s. [`Quarter`] has what stands in a
//! column of chunks, and puts it into their cells as trees are: see [`Wood`].

use std::{collections::HashMap, rc::Rc};

use lohko_render::chunk::MARGIN;

use crate::{
    landscape::{Clearing, hash},
    materials::{GLASS, IRON, LEAVES, MASONRY, ROOFING},
    plan::{Plan, Use},
    plants::cells::Wood,
    spots::{self, By, Spot, Where},
    terrain::{CHUNK_CELLS, METRE, SEA},
};

/// At most one city per square of this size, in metres.
pub const SPACING: i32 = 8192;
/// So many metres it takes beside the cities that the seed has.
pub const SLOPE: i32 = 220;
/// No radius is larger.
pub const LARGEST: i32 = 950;
/// A smaller one has no room for blocks around its square.
pub const SMALLEST: i32 = 200;
/// Villages, and houses alone, have squares of their own. At most one is in each.
pub const VILLAGE_SPACING: i32 = 2048;
/// In metres.
pub const VILLAGES: [i32; 2] = [75, 300];
/// With fewer people in the middle there is no square with a tower.
const SQUARE: u8 = 34;
/// Metres between the middles of streets, along x and z.
pub(crate) const PITCH: [i32; 2] = [88, 72];
/// They are off by at most so much.
const OFF: i32 = 7;
/// Every so many streets there is a wide one.
const WIDE: i32 = 4;
/// No street is wider, with its pavements, in metres.
pub(crate) const STREET: i32 = 20;
/// Pavements and yards are so much higher than the road, in metres.
pub const KERB: f64 = 0.15;
/// From the middle of a track to its side, in metres, and how far it winds.
const TRACK: f64 = 1.7;
const WINDS: f64 = 1.6;
/// Nothing in a city is higher, in finest cells.
const TALLEST: i32 = 260 * METRE;

/// Of cells this large, in finest cells, a whole column looks alike.
const COARSE: i32 = 4 * METRE;
/// Nothing grows nearer to a wall, in finest cells.
const BESIDE: i32 = METRE / 8;
/// From these on nothing of a city can be seen.
const LOST: i32 = 128 * METRE;

/// Rows of houses are so deep, and their yard begins a little behind them, in metres.
const DEEP: i32 = 12;
const YARD: f64 = 13.0;

pub(crate) const FLOOR: i32 = 3 * METRE;
pub(crate) const SHOP: i32 = 4 * METRE;
pub(crate) const BAY: i32 = 3 * METRE;

/// Cells up to this size show the rooms of houses, in finest cells.
pub(crate) const ROOMS_SEEN: i32 = 2;
/// The outer walls of a house with rooms.
pub(crate) const THICK: i32 = 4;
/// Where stairs begin along the back wall, and how far they reach from it.
pub(crate) const STAIRS: [i32; 2] = [8, 14];
/// Minimum vertical clearance below the ceiling, in finest cells.
const HEAD: i32 = 18;

/// Where a city is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct City {
    /// In metres from the corner of the world.
    pub middle: [i32; 2],
    /// Of its streets, in metres over the sea.
    pub level: i32,
    /// In metres.
    pub radius: i32,
    /// The ground beside it goes over to its level within so many metres.
    pub slope: i32,
    pub seed: u32,
    /// How many people live in its middle, 1 to 100. What is built follows from it: see
    /// [`crate::plan::Peopled`]. With 0 it is a round city, with towers however small it is.
    pub people: u8,
    /// Which of the terrain's drawn plans it follows, if any.
    pub drawn: Option<u16>,
}

/// What the ground is covered with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    /// What nature gives.
    #[default]
    Wild,
    Road,
    /// White paint on a road.
    Line,
    /// Earth that carts and feet keep bare, in a village.
    Track,
    /// What nature gives beside a track, kept low.
    Verge,
    Paving,
    /// Grass between houses.
    Yard,
    Park,
    /// What was seen there: see [`crate::real`].
    Real(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// With the clock tower, in the middle.
    Square,
    Park,
    Towers,
    Rows,
    Houses,
}

type Rect = [[i32; 2]; 2];

impl City {
    fn hash(&self, a: i32, b: i32, what: u32) -> u32 {
        hash(a, b, self.seed.wrapping_add(what.wrapping_mul(131)))
    }

    /// Is it so small that it has tracks instead of streets, and no square?
    pub fn is_village(&self) -> bool {
        (1..SQUARE).contains(&self.people)
    }

    /// How much of the ground at a place is level, 0 to 1 at the city.
    pub fn share(&self, x: f64, z: f64) -> f64 {
        let [dx, dz] = [x - f64::from(self.middle[0]), z - f64::from(self.middle[1])];
        let far = dx * dx + dz * dz;
        let radius = f64::from(self.radius);
        let end = radius + f64::from(self.slope);
        if far >= end * end {
            return 0.0;
        }
        1.0 - crate::landscape::ramp(far.sqrt(), radius, end)
    }

    /// The middle of a street, in metres from the middle of the city.
    fn street(&self, axis: usize, k: i32) -> i32 {
        let off = self.hash(k, axis as i32, 1) % (2 * OFF as u32 + 1);
        k * PITCH[axis] + off as i32 - OFF - PITCH[axis] / 2
    }

    /// From the middle of a street to the end of the road, and of the pavement.
    fn widths(k: i32) -> [i32; 2] {
        if k.rem_euclid(WIDE) == 0 {
            [6, 10]
        } else {
            [4, 6]
        }
    }

    /// The block, or the street before it, that something is at along an axis.
    fn block(&self, axis: usize, at: f64) -> i32 {
        let near = (at / f64::from(PITCH[axis])).floor() as i32;
        let past = |k: i32| f64::from(self.street(axis, k)) <= at;
        (near - 1..=near + 2)
            .rev()
            .find(|k| past(*k))
            .unwrap_or(near - 1)
    }

    /// A block without its streets, in metres from the middle of the city.
    fn rect(&self, at: [i32; 2]) -> Rect {
        let side = |axis: usize| {
            let k = at[axis];
            [
                self.street(axis, k) + Self::widths(k)[1],
                self.street(axis, k + 1) - Self::widths(k + 1)[1],
            ]
        };
        [side(0), side(1)]
    }

    /// Decides by chance what a block has.
    pub(crate) fn chance(&self, block: [i32; 2]) -> u32 {
        self.hash(block[0], block[1], 2)
    }

    /// How far a block is from the middle, in metres.
    pub(crate) fn away(&self, block: [i32; 2]) -> f64 {
        let [x, z] = [0, 1].map(|a| f64::from(block[a] * PITCH[a]));
        (x * x + z * z).sqrt()
    }

    /// The middle of a block, in metres from the middle of the city.
    pub(crate) fn offset(&self, block: [i32; 2]) -> [i32; 2] {
        [0, 1].map(|a| block[a] * PITCH[a])
    }

    /// The same from the corner of the world.
    pub fn place(&self, block: [i32; 2]) -> [i32; 2] {
        let off = self.offset(block);
        [0, 1].map(|a| self.middle[a] + off[a])
    }

    /// Is all of a block on the level ground?
    pub(crate) fn reaches(&self, block: [i32; 2]) -> bool {
        self.has_room(block, 0)
    }

    /// The same with so many metres around it.
    pub(crate) fn has_room(&self, block: [i32; 2], around: i32) -> bool {
        let [x, z] = self
            .rect(block)
            .map(|[from, to]| from.abs().max(to.abs()) + around);
        x * x + z * z <= self.radius * self.radius
    }

    /// What a block has, if it is one of the city.
    fn on(&self, plan: &dyn Plan, block: [i32; 2]) -> Option<Use> {
        let built = plan.built(self, block)?;
        // The square is there whatever the plan has in the middle, but not in a village.
        let kind = if block == [0, 0] && !self.is_village() {
            Kind::Square
        } else {
            built.kind
        };
        Some(Use { kind, ..built })
    }

    fn kind(&self, plan: &dyn Plan, block: [i32; 2]) -> Option<Kind> {
        self.on(plan, block).map(|b| b.kind)
    }

    /// What the block at a place has, in metres from the middle of the city.
    pub(crate) fn kind_at(&self, plan: &dyn Plan, at: [f64; 2]) -> Option<Kind> {
        self.kind(plan, [self.block(0, at[0]), self.block(1, at[1])])
    }

    /// What covers the ground at a place in metres, seen by samples that are `step` apart.
    pub fn cover(&self, plan: &dyn Plan, x: f64, z: f64, step: f64) -> Cover {
        let at = [x - f64::from(self.middle[0]), z - f64::from(self.middle[1])];
        let own = [self.block(0, at[0]), self.block(1, at[1])];
        // For each axis: the nearer street, how far its middle is, and how far its pavement
        // ends beyond the place.
        let streets = [0, 1].map(|a| {
            let [k, next] = [own[a], own[a] + 1];
            let [from, to] = [k, next].map(|k| at[a] - f64::from(self.street(a, k)));
            let (k, off) = if from <= -to { (k, from) } else { (next, to) };
            (k, off, f64::from(Self::widths(k)[1]) - off.abs())
        });
        let on = streets.map(|s| s.2 > 0.0);
        if on == [false; 2] {
            let rect = || self.rect(own).map(|side| side.map(f64::from));
            return match self.kind(plan, own) {
                None => Cover::Wild,
                Some(Kind::Square | Kind::Towers) => Cover::Paving,
                Some(Kind::Rows) => {
                    let inside = |a: usize| {
                        let [from, to] = rect()[a];
                        (from + YARD..to - YARD).contains(&at[a])
                    };
                    if inside(0) && inside(1) {
                        Cover::Yard
                    } else {
                        Cover::Paving
                    }
                }
                Some(Kind::Houses) => Cover::Yard,
                Some(Kind::Park) => {
                    let path = (0..2).any(|a| {
                        let [from, to] = rect()[a];
                        (at[a] - (from + to) / 2.0).abs() < 1.5
                    });
                    if path && step < 2.0 && self.is_village() {
                        Cover::Track
                    } else if path && step < 2.0 {
                        Cover::Paving
                    } else {
                        Cover::Park
                    }
                }
            };
        }
        // A street is there if a block is beside it.
        let beside = |a: usize| {
            let k = streets[a].0;
            if on[a] { [k - 1, k] } else { [own[a]; 2] }
        };
        let some = beside(0).iter().any(|i| {
            let there = |j: &i32| self.kind(plan, [*i, *j]).is_some();
            beside(1).iter().any(there)
        });
        if !some {
            return Cover::Wild;
        }
        if self.is_village() {
            let tracks = [0, 1].map(|a| on[a] && self.is_track(a, streets[a], at[1 - a], step));
            return if tracks == [false; 2] {
                Cover::Verge
            } else {
                Cover::Track
            };
        }
        if step >= 4.0 {
            return Cover::Road;
        }
        let road =
            |a: usize| on[a] && streets[a].1.abs() < f64::from(Self::widths(streets[a].0)[0]);
        if !road(0) && !road(1) {
            return Cover::Paving;
        }
        if step < 0.6 && on != [true; 2] {
            let a = usize::from(on[1]);
            let (off, along) = (streets[a].1, at[1 - a]);
            // How far it is to the pavement of the street across.
            let away = -streets[1 - a].2;
            let part = |v: f64, of: f64| v - (v / of).floor() * of;
            let crossing = (0.5..3.5).contains(&away) && part(off, 1.0) < 0.5;
            let dash = away > 5.0 && (0.0..0.25).contains(&off) && part(along, 6.0) < 3.0;
            if crossing || dash {
                return Cover::Line;
            }
        }
        Cover::Road
    }

    /// Is a place on the track of a street? `off` is how far it is from the middle of the street,
    /// and `along` where it is on it.
    fn is_track(&self, axis: usize, (k, off, _): (i32, f64, f64), along: f64, step: f64) -> bool {
        let seed = self.hash(k, axis as i32, 3);
        let winds =
            |wave: f64, n: u32| crate::landscape::noise(along / wave, 0.5, seed.wrapping_add(n));
        let off = (off - WINDS * winds(23.0, 0)).abs();
        if off >= (TRACK + 0.4 * winds(5.0, 1)).max(step / 2.0) {
            return false;
        }
        // Between the wheels some grass is left.
        step >= 0.6 || off > 0.35 || winds(7.0, 2) < 0.0
    }

    /// Trees beside the streets around a block, in metres from the middle of the city.
    fn trees(&self, plan: &dyn Plan, at: [i32; 2]) -> Vec<[i32; 2]> {
        let Some(kind) = self.kind(plan, at) else {
            return Vec::new();
        };
        let mut trees = Vec::new();
        let rect = self.rect(at);
        for axis in 0..2 {
            for side in 0..2 {
                let k = at[1 - axis] + side as i32;
                // Only wide pavements have room for them.
                if k.rem_euclid(WIDE) != 0 || self.is_village() {
                    continue;
                }
                let across = rect[1 - axis][side] + if side == 0 { -3 } else { 3 };
                let [from, to] = rect[axis];
                for along in (from + 5..to - 4).step_by(11) {
                    let mut tree = [along; 2];
                    tree[1 - axis] = across;
                    trees.push(tree);
                }
            }
        }
        if kind == Kind::Square {
            let [[x0, x1], [z0, z1]] = rect;
            let rows = [x0 + 8, x1 - 8].into_iter();
            trees.extend(rows.flat_map(|x| (z0 + 8..z1 - 7).step_by(9).map(move |z| [x, z])));
        }
        trees
    }

    /// All that stands on a block and the pavements around it.
    fn build(&self, plan: &dyn Plan, at: [i32; 2], clearings: &[Clearing]) -> Vec<Part> {
        self.site(plan, at, clearings).0
    }

    /// The same, and where things can stand among it.
    fn site(
        &self,
        plan: &dyn Plan,
        at: [i32; 2],
        clearings: &[Clearing],
    ) -> (Vec<Part>, Vec<Spot>) {
        let Some(own) = self.on(plan, at) else {
            return Default::default();
        };
        let mut site = Site {
            random: Random(self.hash(at[0], at[1], 3) | 1),
            parts: Vec::new(),
            spots: Vec::new(),
            middle: self.middle.map(f64::from),
            clearings,
        };
        let rect = self.rect(at);
        match own.kind {
            Kind::Square => site.square(rect),
            Kind::Park => site.park(rect),
            Kind::Towers => site.towers(rect, own.floors),
            Kind::Rows => site.rows(rect, own.rows),
            Kind::Houses => site.houses(rect, own.share),
        }
        site.lamps(rect, if self.is_village() { 44 } else { 22 });
        (site.parts, site.spots)
    }
}

struct Random(u32);

impl Random {
    /// `n` is at most 65536, so that a browser, with its 32 bits, gets the same.
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        ((hash(self.0 as i32, 0, 1) >> 16) as usize * n) >> 16
    }

    /// Both ends can come. Without room between them it is the first.
    fn within(&mut self, from: i32, to: i32) -> i32 {
        from + self.below((to - from + 1).max(1) as usize) as i32
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

type Color = [u8; 3];

const PLASTER: [Color; 8] = [
    [226, 204, 160],
    [214, 170, 128],
    [222, 212, 196],
    [196, 124, 96],
    [178, 190, 170],
    [170, 184, 196],
    [232, 190, 116],
    [206, 158, 148],
];
const BRICKS: [Color; 3] = [[150, 84, 66], [128, 74, 60], [170, 112, 82]];
const STONES: [Color; 4] = [
    [196, 188, 174],
    [168, 164, 160],
    [210, 200, 180],
    [140, 132, 128],
];
const FRAMES: [Color; 4] = [
    [206, 212, 216],
    [92, 100, 110],
    [60, 66, 76],
    [150, 162, 170],
];
// Only these two glass finishes are translucent in the terrain mesh.
pub(crate) const CLEAR: Color = [164, 206, 226];
pub(crate) const LIT: Color = [255, 206, 121];
const PANES: [Color; 4] = [
    [70, 104, 128],
    [92, 132, 148],
    [58, 82, 112],
    [104, 140, 160],
];
const WOODEN: [Color; 6] = [
    [170, 60, 48],
    [232, 226, 210],
    [226, 186, 96],
    [120, 144, 128],
    [104, 130, 156],
    [196, 160, 128],
];
const ROOFS: [Color; 4] = [[146, 74, 56], [92, 88, 92], [112, 72, 60], [74, 78, 84]];
const SIGNS: [Color; 6] = [
    [176, 52, 48],
    [40, 92, 84],
    [44, 66, 112],
    [214, 158, 52],
    [70, 62, 60],
    [120, 60, 92],
];
const DOORS: [Color; 4] = [[92, 60, 42], [52, 72, 64], [120, 44, 40], [58, 62, 72]];
const GRAVEL: Color = [116, 114, 112];
const WHITE: Color = [226, 222, 212];
const DARK: Color = [54, 58, 62];
const HEDGE: Color = [70, 116, 58];
const BOARDS: Color = [158, 118, 82];

/// What projects over the entrance on the first upper floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    Plain,
    Balcony,
    Bay,
}

/// How a wall looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// Windows in a wall.
    Holes,
    /// The same, but high, between piers.
    Piers,
    /// All glass, with thin frames.
    Curtain,
}

#[derive(Clone, Copy, Debug)]
struct Wall {
    front: Front,
    style: Style,
    color: Color,
    pane: Color,
    /// The lowest floor has shops, under signs of this colour.
    shop: Option<Color>,
    /// On which side a door is: -x, +x, -z or +z.
    door: Option<(usize, Color)>,
    /// With a flat roof behind a low wall.
    flat: bool,
    /// One can go in: see [`Part::room`].
    rooms: bool,
}

#[derive(Clone, Copy, Debug)]
enum Look {
    Wall(Wall),
    Plain(u16, Color),
    Chimney(Color),
    /// A roof with its ridge along this axis.
    Gable(usize, Color),
    /// One that rises from all four sides.
    Hip(Color),
    /// A steep lower slope and a shallow crown.
    Mansard(Color),
    /// A glazed projection facing the street.
    Bay(usize, Color),
    /// A face of a clock on each side.
    Clock(Color),
}

/// A box, or what is cut out of one. In finest cells from the middle of the city and its
/// level.
#[derive(Clone, Copy, Debug)]
struct Part {
    low: [i32; 3],
    high: [i32; 3],
    look: Look,
}

/// What people see at a point.
type Seen = (u16, Color);

impl Part {
    /// What is at a point of a cell, given in halves of finest cells, as cells that are `step`
    /// wide show it.
    fn at(&self, twice: [i32; 3], step: i32) -> Option<Seen> {
        if (0..3).any(|a| twice[a] < 2 * self.low[a] || twice[a] >= 2 * self.high[a]) {
            return None;
        }
        let p = twice.map(|v| v.div_euclid(2));
        let long = |a: usize| self.high[a] - self.low[a];
        // Under a slope that begins at both ends of an axis, and is as high as the part after
        // `run` finest cells.
        let under = |a: usize, run: i32| {
            let from_end = (twice[a] - 2 * self.low[a]).min(2 * self.high[a] - twice[a]);
            (twice[1] - 2 * self.low[1]) * run < from_end * long(1)
        };
        match self.look {
            Look::Chimney(color) => Some((MASONRY, color)),
            Look::Plain(material, color) => Some((material, color)),
            Look::Gable(axis, color) => {
                under(2 - axis, long(2 - axis) / 2).then_some((ROOFING, color))
            }
            Look::Hip(color) => {
                let run = long(0).min(long(2)) / 2;
                (under(0, run) && under(2, run)).then_some((ROOFING, color))
            }
            Look::Mansard(color) => {
                let (_, depth, _) = self.side(p);
                let rise = (depth * 2 + 1).min(long(1) - (long(1) - depth).max(0) / 3);
                (p[1] - self.low[1] < rise).then_some((ROOFING, color))
            }
            Look::Bay(side, color) => {
                let (face, deep, along) = self.side(p);
                let y = p[1] - self.low[1];
                if !(6..20).contains(&y) {
                    return Some((MASONRY, color));
                }
                if face == (side ^ 1) || deep >= step {
                    return None;
                }
                if along % 8 == 0 || y == 18 {
                    return Some((MASONRY, WHITE));
                }
                Some((GLASS, if step <= ROOMS_SEEN { CLEAR } else { PANES[0] }))
            }
            Look::Clock(color) => Some((MASONRY, self.clock(p, color))),
            Look::Wall(wall) => self.wall(&wall, p, step),
        }
    }

    /// The side that is nearest to a place, how deep behind it the place is, and where along
    /// it.
    fn side(&self, p: [i32; 3]) -> (usize, i32, i32) {
        let ends = [
            p[0] - self.low[0],
            self.high[0] - 1 - p[0],
            p[2] - self.low[2],
            self.high[2] - 1 - p[2],
        ];
        let side = (0..4).min_by_key(|s| ends[*s]).unwrap_or(0);
        let along = if side < 2 { 2 } else { 0 };
        (side, ends[side], p[along] - self.low[along])
    }

    /// What is behind the face of a house with rooms: floors, stairs and a wall between two rooms.
    /// The stairs go up along the back, each flight over the one below.
    fn room(&self, wall: &Wall, p: [i32; 3]) -> Option<Seen> {
        let door = wall.door.map_or(2, |d| d.0);
        let (depth, along) = if door < 2 { (0, 2) } else { (2, 0) };
        // From the wall at the back, and along it.
        let back = if door.is_multiple_of(2) {
            self.high[depth] - 1 - p[depth]
        } else {
            p[depth] - self.low[depth]
        };
        let at = p[along] - self.low[along];
        let up = p[1] - self.low[1];
        let base = if wall.shop.is_some() { SHOP } else { 0 };
        // The height of this storey and of the one below, and how far over its floor this is.
        let (tall, below, over) = match up - base {
            v if v < 0 => (SHOP, 0, up),
            v if v < FLOOR => (FLOOR, base, v),
            v => (FLOOR, FLOOR, v % FLOOR),
        };
        let long = self.high[along] - self.low[along];
        let run = at - STAIRS[0];
        let on_stairs = (THICK..STAIRS[1]).contains(&back) && run >= 0;
        if on_stairs {
            // Reserve a metre of landing. Use the same slope on every storey
            // so the flight above never comes down on the one below.
            let longest = if base == 0 { FLOOR } else { SHOP + 2 };
            let room = long - THICK - STAIRS[0] - METRE;
            let rise = if room >= longest * 2 { 1 } else { 2 };
            let climbed = (run / 2 + 1) * rise;
            let last = up - over + tall + FLOOR > self.high[1] - self.low[1];
            // Shops start on the ground. Other flights start on two cells of boards.
            let tread = climbed + if tall == SHOP { 0 } else { 2 };
            if !last && tread <= tall + 2 && (tread - 5..tread).contains(&over) {
                return Some((MASONRY, BOARDS));
            }
            if below != 0 && over < 2 {
                // Continue the last treads through the floor, right to its top.
                let top = climbed + if below == SHOP { 0 } else { 2 };
                if top > below - HEAD && top <= below + 2 {
                    return (over < top - below).then_some((MASONRY, BOARDS));
                }
            }
        }
        if over < 2 && up >= base {
            return Some((MASONRY, BOARDS));
        }
        // Beside the door, with a way through.
        let bays = long / BAY;
        let between = (long - bays * BAY) / 2 + bays / 2 * BAY;
        let way = (STAIRS[1] + 2..STAIRS[1] + 14).contains(&back) && over < 19;
        let is_wall = (between..between + 2).contains(&at) && back >= STAIRS[1] + 2 && !way;
        is_wall.then_some((MASONRY, WHITE))
    }

    fn wall(&self, wall: &Wall, p: [i32; 3], step: i32) -> Option<Seen> {
        let (up, high) = (p[1] - self.low[1], self.high[1] - self.low[1]);
        let (side, deep, along) = self.side(p);
        // From afar nobody sees that a house has rooms.
        let rooms = wall.rooms && step <= ROOMS_SEEN;
        // All of a large cell looks as the face of the wall does.
        let thick = if rooms { THICK } else { step.max(3) };
        if wall.flat && up >= high - 7 {
            if deep >= thick {
                return (up < high - 6).then_some((ROOFING, GRAVEL));
            }
            return Some((MASONRY, wall.color));
        }
        let solid = Some((MASONRY, wall.color));
        if deep >= thick {
            return if rooms { self.room(wall, p) } else { solid };
        }
        let axis = if side < 2 { 2 } else { 0 };
        let long = self.high[axis] - self.low[axis];
        // Keep masonry across the chamfer even beside a wide shop window.
        if wall.front == Front::Bay {
            let corner = along.min(long - 1 - along) + deep;
            if corner < 8 {
                return (corner >= 5).then_some((MASONRY, wall.color));
            }
        }
        let bays = long / BAY;
        let along = along - (long - bays * BAY) / 2;
        let (bay, across) = (along.div_euclid(BAY), along.rem_euclid(BAY));
        let base = if wall.shop.is_some() { SHOP } else { 0 };
        let (storey, over) = match up - base {
            v if v < 0 => (-1, up),
            v => (v / FLOOR, v % FLOOR),
        };
        let inside = (0..bays).contains(&bay);
        // What is not in the wall's face, if cells are small enough to show it.
        // Leave the street entrance open even under a shop sign.
        let set_back = |color: Color, material: u16| {
            (!rooms && (deep > 0 || step > 2)).then_some((material, color))
        };
        if let Some((of, color)) = wall.door
            && of == side
            && bay == bays / 2
            && (6..18).contains(&across)
            && up < 18
        {
            return set_back(color, MASONRY);
        }
        let shop = storey == -1;
        if !inside || (!shop && up - over + FLOOR > high) {
            return solid;
        }
        if let Some(sign) = wall.shop
            && shop
            && (25..30).contains(&over)
        {
            return Some((MASONRY, sign));
        }
        if wall.rooms {
            if up < 4 {
                return Some((MASONRY, STONES[1]));
            }
            let upper = if wall.shop.is_some() { SHOP } else { FLOOR };
            if rooms
                && wall.front != Front::Plain
                && wall.door.is_some_and(|d| d.0 == side)
                && bay == bays / 2
                && (upper + 2..upper + 20).contains(&up)
            {
                if wall.front == Front::Bay && (4..20).contains(&across) {
                    return (over < 6).then_some((MASONRY, STONES[2]));
                }
                // A fixed sidelight beside the open half of the balcony door.
                if wall.front == Front::Balcony && (4..21).contains(&across) {
                    if across < 15 || deep != 1 {
                        return None;
                    }
                    return Some(if across == 15 || across == 20 {
                        (MASONRY, WHITE)
                    } else {
                        (GLASS, CLEAR)
                    });
                }
            }
            // The joinery repeats across the house. Curtains and light vary by room.
            let six = wall.pane[0] < 90;
            let (edge, sill, head) = if shop {
                (2, 4, 24)
            } else if wall.style == Style::Piers {
                (5, 4, 22)
            } else if six {
                (5, 6, 21)
            } else {
                (6, 7, 19)
            };
            let jamb = across.min(BAY - 1 - across) - edge;
            if jamb < 0 || !(sill..head).contains(&over) {
                return solid;
            }
            if rooms {
                if over == sill {
                    return Some((MASONRY, STONES[2]));
                }
                // At a quarter metre retain one full sample on either face orientation.
                if deep >= step.max(2) || (step == 1 && deep == 0) {
                    return None;
                }
                // Keep bars a sample wide. Otherwise the glass wins ties in
                // Part::cell and a six-pane window becomes a single pane.
                let at_bar = |y| over / step == y / step;
                let bar = !shop && six && (at_bar(sill + 5) || at_bar(sill + 10));
                if jamb < step || across / step == BAY / 2 / step || at_bar(head - 1) || bar {
                    return Some((MASONRY, if wall.color[0] > 210 { DARK } else { WHITE }));
                }
            }
            if !rooms {
                return Some((GLASS, wall.pane));
            }
            let room = hash(
                bay + 64 * side as i32,
                storey,
                self.low[0] as u32 ^ self.low[2] as u32,
            ) >> 29;
            if !shop && room == 1 && jamb <= 2 {
                return Some((MASONRY, [196, 148, 122]));
            }
            let glass = if room == 0 { LIT } else { CLEAR };
            return Some((GLASS, glass));
        }
        if shop {
            return if (4..24).contains(&over) && (2..22).contains(&across) {
                set_back(wall.pane, GLASS)
            } else {
                solid
            };
        }
        // Behind some of them are curtains.
        let pane = match hash(bay + 64 * side as i32, storey, self.low[0] as u32) >> 29 {
            0 => wall.pane.map(|c| c / 2 + 96),
            1 => wall.pane.map(|c| c / 4 * 3),
            _ => wall.pane,
        };
        match wall.style {
            Style::Curtain if over < 4 || across < 2 => solid,
            Style::Curtain => Some((GLASS, pane)),
            Style::Piers if (4..22).contains(&over) && (5..19).contains(&across) => {
                set_back(pane, GLASS)
            }
            Style::Holes if (7..18).contains(&over) && (7..17).contains(&across) => {
                set_back(pane, GLASS)
            }
            _ => solid,
        }
    }

    fn clock(&self, p: [i32; 3], color: Color) -> Color {
        let (side, _, along) = self.side(p);
        let axis = if side < 2 { 2 } else { 0 };
        let x = 2 * along + 1 - (self.high[axis] - self.low[axis]);
        let y = 2 * p[1] + 1 - (self.high[1] + self.low[1]);
        let far = x * x + y * y;
        let radius = self.high[1] - self.low[1] - 6;
        match () {
            _ if far > radius * radius => color,
            _ if far > (radius - 5) * (radius - 5) => DARK,
            // It is ten past ten, or so.
            _ if x.abs() < 3 && (0..radius - 10).contains(&y) => DARK,
            _ if y.abs() < 3 && (0..radius - 16).contains(&x) => DARK,
            _ => WHITE,
        }
    }
}

/// A block that is being built on. Places are in metres, and heights in finest cells.
struct Site<'a> {
    random: Random,
    parts: Vec<Part>,
    spots: Vec<Spot>,
    middle: [f64; 2],
    clearings: &'a [Clearing],
}

fn wide([[x0, x1], [z0, z1]]: Rect) -> [i32; 2] {
    [x1 - x0, z1 - z0]
}

fn inset(rect: Rect, by: i32) -> Rect {
    rect.map(|[from, to]| [from + by, to - by])
}

/// A rectangle in finest cells measured along the front from the door centre
/// and out from the wall. Even bay counts put the door off centre.
fn frontage(rect: Rect, side: usize) -> impl Fn(i32, i32, i32, i32) -> Rect {
    let depth = side / 2;
    let along = 1 - depth;
    let length = wide(rect)[along] * METRE;
    let middle =
        rect[along][0] * METRE + length / 2 + if (length / BAY) % 2 == 0 { BAY / 2 } else { 0 };
    let face = rect[depth][side % 2] * METRE;
    move |a, b, near, far| {
        let mut out = [[0; 2]; 2];
        out[along] = [middle + a, middle + b];
        out[depth] = if side.is_multiple_of(2) {
            [face - far, face - near]
        } else {
            [face + near, face + far]
        };
        out
    }
}

impl Site<'_> {
    /// Is all of a lot free to build on? It is not where a clearing is.
    fn is_free(&self, rect: Rect) -> bool {
        let [x, z] = [0, 1].map(|a| {
            let [from, to] = rect[a].map(f64::from);
            (self.middle[a] + (from + to) / 2.0, (to - from) / 2.0)
        });
        !self
            .clearings
            .iter()
            .any(|c| c.meets_box([x.0, z.0], [x.1, z.1]))
    }

    fn put(&mut self, rect: Rect, [from, to]: [i32; 2], look: Look) {
        let [[x0, x1], [z0, z1]] = rect.map(|side| side.map(|v| v * METRE));
        self.put_fine([[x0, x1], [z0, z1]], [from, to], look);
    }

    /// The same with places in finest cells.
    fn put_fine(&mut self, [[x0, x1], [z0, z1]]: Rect, [from, to]: [i32; 2], look: Look) {
        self.parts.push(Part {
            low: [x0, from, z0],
            high: [x1, to, z1],
            look,
        });
    }

    /// A free place on the ground, around a point in metres.
    fn spot(&mut self, kind: Where, by: By, [x, z]: [f64; 2], turn: i32, size: [f64; 3]) {
        let half = [size[0], size[2]].map(|v| v / 2.0);
        let half = if turn % 180 == 0 {
            half
        } else {
            [half[1], half[0]]
        };
        let at = [self.middle[0] + x, self.middle[1] + z];
        if self.clearings.iter().any(|c| c.meets_box(at, half)) {
            return;
        }
        self.spots.push(Spot {
            kind,
            by,
            at: [x, KERB, z],
            turn,
            size,
            storey: 0,
            room: None,
        });
    }

    /// Those in a house that was just built.
    fn furnish(&mut self, rect: Rect, top: i32, wall: &Wall) {
        let [[x0, x1], [z0, z1]] = rect.map(|side| side.map(|v| v * METRE));
        let door = wall.door.map_or(2, |d| d.0);
        let has_shop = wall.shop.is_some();
        let first = self.spots.iter().filter_map(|s| s.room).max();
        let first = first.map_or(0, |n| n + 1);
        let found = spots::rooms(first, [x0, 0, z0], [x1, top, z1], door, has_shop, wall.flat);
        self.spots.extend(found);
    }

    fn square(&mut self, rect: Rect) {
        let [x, z] = rect.map(|[from, to]| (from + to) / 2);
        let around = |by: i32| [[x - by, x + by], [z - by, z + by]];
        let stone = STONES[2];
        let wall = Wall {
            style: Style::Piers,
            color: stone,
            pane: PANES[2],
            shop: None,
            door: Some((3, DOORS[0])),
            flat: false,
            rooms: false,
            front: Front::Plain,
        };
        let m = METRE;
        self.put(around(7), [0, m / 2], Look::Plain(MASONRY, STONES[1]));
        self.put(around(5), [0, 6 * m], Look::Wall(wall));
        let tower = Wall { door: None, ..wall };
        self.put(around(4), [6 * m, 30 * m], Look::Wall(tower));
        self.put(around(5), [30 * m, 31 * m], Look::Plain(MASONRY, STONES[0]));
        self.put(around(4), [31 * m, 38 * m], Look::Clock(stone));
        self.put(around(5), [38 * m, 39 * m], Look::Plain(MASONRY, STONES[0]));
        self.put(around(4), [39 * m, 50 * m], Look::Hip([84, 132, 118]));
        // Between the tower and the trees, looking at the tower.
        for (dz, turn) in [(-15, 180), (15, 0)] {
            for dx in [-10, 0, 10] {
                let at = [x + dx, z + dz].map(f64::from);
                self.spot(Where::Square, By::Open, at, turn, [4.0, 6.0, 4.0]);
            }
        }
        // Fountains on both sides of it.
        for side in [-1, 1] {
            let x = x + 18 * side;
            let basin = |by: i32| [[x - by, x + by], [z - by, z + by]];
            let rim = Look::Plain(MASONRY, STONES[0]);
            self.put(basin(3), [0, 4], Look::Plain(GLASS, [96, 150, 178]));
            for end in [-4, 3] {
                self.put([[x + end, x + end + 1], [z - 4, z + 4]], [0, 6], rim);
                self.put([[x - 3, x + 3], [z + end, z + end + 1]], [0, 6], rim);
            }
            self.put(basin(1), [0, 14], rim);
        }
    }

    fn park(&mut self, rect: Rect) {
        let [x, z] = rect.map(|[from, to]| (from + to) / 2);
        // On the grass between the paths.
        for (k, turn) in [(0, 180), (1, 180), (2, 0), (3, 0)] {
            let at = [0, 1].map(|a| {
                let [from, to] = rect[a].map(f64::from);
                let half = if k >> a & 1 == 0 { 0.25 } else { 0.75 };
                from + (to - from) * half
            });
            self.spot(Where::Park, By::Open, at, turn, [8.0, 6.0, 8.0]);
        }
        // Benches beside the paths.
        for (along, side) in [(-14, -1), (-14, 1), (14, -1), (14, 1)] {
            let x = (x + along) * METRE;
            let z = (z * METRE) + side * 18;
            let seat = [[x - 8, x + 8], [z - 2, z + 2]];
            self.put_fine(seat, [2, 4], Look::Plain(MASONRY, DOORS[0]));
            for end in [-4, 6] {
                let leg = [[x + end - 2, x + end], [z - 2, z + 2]];
                self.put_fine(leg, [0, 2], Look::Plain(IRON, DARK));
            }
        }
    }

    /// Lots of at least `least` metres, by cutting a side as evenly as chance has it. Few are
    /// wider than `most`: those that would leave less than `least` when cut.
    fn cut(&mut self, [from, to]: [i32; 2], least: i32, most: i32) -> Vec<[i32; 2]> {
        let mut lots = Vec::new();
        let mut at = from;
        while to - at > most && to - at >= 2 * least {
            let next = (at + self.random.within(least, most)).min(to - least);
            lots.push([at, next]);
            at = next;
        }
        lots.push([at, to]);
        lots
    }

    fn towers(&mut self, rect: Rect, floors: i32) {
        let halves = |r: &mut Random, [from, to]: [i32; 2]| {
            let middle = (from + to) / 2 + r.within(-4, 4);
            if r.below(3) == 0 {
                vec![[from + 2, to - 2]]
            } else {
                vec![[from + 2, middle - 2], [middle + 2, to - 2]]
            }
        };
        let xs = halves(&mut self.random, rect[0]);
        let zs = halves(&mut self.random, rect[1]);
        for x in &xs {
            for z in &zs {
                self.tower([*x, *z], floors);
            }
        }
    }

    /// Floors of a foot that fills the lot, and up to three pieces on it, each narrower.
    fn tower(&mut self, lot: Rect, most: i32) {
        if !self.is_free(lot) {
            return;
        }
        let r = &mut self.random;
        let floors = r.within((most / 2).max(5), most.max(6));
        let style = r.one(&[Style::Curtain, Style::Curtain, Style::Piers]);
        let color = match style {
            Style::Curtain => r.one(&FRAMES),
            _ => r.one(&STONES),
        };
        let wall = Wall {
            style,
            color,
            pane: r.one(&PANES),
            shop: None,
            door: None,
            flat: true,
            rooms: false,
            front: Front::Plain,
        };
        let foot = r.within(1, 3) * FLOOR + SHOP;
        let sign = r.one(&SIGNS);
        let door = (r.below(4), DARK);
        let bottom = Wall {
            shop: Some(sign),
            door: Some(door),
            ..wall
        };
        self.put(lot, [0, foot + METRE], Look::Wall(bottom));
        let (mut rect, mut from) = (inset(lot, 2), foot);
        let pieces = self.random.within(1, 3);
        let mut left = floors;
        for piece in 0..pieces {
            // A narrow one is only lower.
            if wide(rect).into_iter().min() < Some(9) {
                break;
            }
            let own = if piece == pieces - 1 {
                left
            } else {
                (left * self.random.within(40, 70) / 100).max(1)
            };
            left -= own;
            let to = from + own * FLOOR;
            self.put(rect, [from, to + METRE], Look::Wall(wall));
            from = to;
            rect = inset(rect, self.random.within(2, 4));
        }
        // What lifts need, and at times a mast.
        if wide(rect).into_iter().min() >= Some(4) {
            let plain = Look::Plain(MASONRY, wall.color.map(|c| c / 5 * 4));
            self.put(rect, [from, from + FLOOR + METRE], plain);
            if floors > 26 {
                let [x, z] = rect.map(|[a, b]| (a + b) / 2 * METRE);
                let mast = [[x - 2, x + 2], [z - 2, z + 2]];
                let top = from + (8 + floors / 3) * METRE;
                self.put_fine(mast, [from, top], Look::Plain(IRON, WHITE));
            }
        }
    }

    /// Houses wall to wall along the streets, around a yard.
    fn rows(&mut self, rect: Rect, floors: [i32; 2]) {
        let [x, z] = rect;
        // The rows along x have the corners.
        for (side, z) in [(2, [z[0], z[0] + DEEP]), (3, [z[1] - DEEP, z[1]])] {
            for x in self.cut(x, 12, 21) {
                self.row_house([x, z], side, floors);
            }
        }
        let between = [z[0] + DEEP, z[1] - DEEP];
        for (side, x) in [(0, [x[0], x[0] + DEEP]), (1, [x[1] - DEEP, x[1]])] {
            // A way into the yard is left open.
            let mut lots = self.cut(between, 11, 18);
            if side == 0 && lots.len() > 1 {
                lots[0][1] -= 4;
            }
            for z in lots {
                self.row_house([x, z], side, floors);
            }
        }
        // In the yard that they share.
        let yard = inset(rect, DEEP + 2);
        for (side, turn) in [(0, 270), (1, 90)] {
            let x = f64::from(yard[0][side]) + if side == 0 { 3.0 } else { -3.0 };
            let z = f64::from(yard[1][0] + yard[1][1]) / 2.0;
            // Beside the way in.
            self.spot(Where::Garden, By::Open, [x, z], turn, [5.0, 5.0, 5.0]);
        }
    }

    fn row_house(&mut self, rect: Rect, side: usize, [least, most]: [i32; 2]) {
        if !self.is_free(rect) {
            return;
        }
        let r = &mut self.random;
        let color = if r.below(3) == 0 {
            r.one(&BRICKS)
        } else {
            r.one(&PLASTER)
        };
        let flat = r.below(3) == 0;
        // Keep the block's random sequence intact so the next plot stays put.
        let detail = hash(rect[0][0], rect[1][0], r.0);
        let shop = (r.below(5) < 3).then(|| r.one(&SIGNS));
        let wall = Wall {
            style: r.one(&[Style::Holes, Style::Holes, Style::Holes, Style::Piers]),
            color,
            pane: r.one(&PANES),
            shop,
            door: Some((side, r.one(&DOORS))),
            flat,
            rooms: true,
            front: Front::Plain,
        };
        let base = if shop.is_some() { SHOP } else { 0 };
        let top = base + r.within(least, most) * FLOOR;
        let roof = r.one(&ROOFS);
        let mut wall = wall;
        let upper = if shop.is_some() { SHOP } else { FLOOR };
        let front = frontage(rect, side);
        if top >= upper + FLOOR && self.is_free(inset(rect, -2)) {
            if detail & 1 == 0 {
                wall.front = Front::Balcony;
                self.put_fine(
                    front(-14, 14, 0, 12),
                    [upper, upper + 2],
                    Look::Plain(MASONRY, STONES[2]),
                );
                for rail in [
                    front(-14, 14, 11, 12),
                    front(-14, -13, 0, 11),
                    front(13, 14, 0, 11),
                ] {
                    self.put_fine(rail, [upper + 2, upper + 10], Look::Plain(IRON, DARK));
                }
            } else {
                wall.front = Front::Bay;
                self.put_fine(
                    front(-12, 12, 0, 8),
                    [upper, upper + 22],
                    Look::Bay(side, color),
                );
            }
        }
        if flat {
            self.put(rect, [0, top + METRE], Look::Wall(wall));
            self.furnish(rect, top + METRE, &wall);
            return;
        }
        self.put(rect, [0, top], Look::Wall(wall));
        self.furnish(rect, top, &wall);
        let trim = WHITE.map(|c| c - 20);
        let ridge = if side < 2 { 2 } else { 0 };
        // Eaves over the street and the yard.
        let mut wide = rect.map(|s| s.map(|v| v * METRE));
        let across = 1 - ridge / 2;
        wide[across] = [wide[across][0] - 3, wide[across][1] + 3];
        self.put_fine(wide, [top, top + 2], Look::Plain(MASONRY, trim));
        // Slopes of 45 degrees go evenly through cells.
        let high = (wide[across][1] - wide[across][0]) / 2;
        let slope = match (detail >> 1) % 4 {
            0 => Look::Mansard(roof),
            1 => Look::Hip(roof),
            _ => Look::Gable(ridge, roof),
        };
        self.put_fine(wide, [top + 2, top + 2 + high], slope);
        if matches!(slope, Look::Gable(..)) && detail & 8 != 0 {
            let dormer = front(-12, 12, -26, -1);
            let cheek = Wall {
                front: Front::Plain,
                style: Style::Holes,
                door: None,
                shop: None,
                rooms: false,
                ..wall
            };
            self.put_fine(dormer, [top + 2, top + 26], Look::Wall(cheek));
            self.put_fine(dormer, [top + 26, top + 36], Look::Gable(2 - ridge, roof));
        }
        self.chimney(rect, top, high + METRE);
    }

    fn chimney(&mut self, rect: Rect, top: i32, high: i32) {
        let [x, z] = [0, 1].map(|a| {
            let [from, to] = rect[a];
            self.random.within(from + 2, to - 3)
        });
        let color = self.random.one(&BRICKS);
        self.put(
            [[x, x + 1], [z, z + 1]],
            [top, top + high],
            Look::Chimney(color),
        );
    }

    /// Small houses, each in its garden, in two rows back to back.
    fn houses(&mut self, rect: Rect, share: u32) {
        let [_, [z0, z1]] = rect;
        let middle = (z0 + z1) / 2;
        for x in self.cut(rect[0], 17, 24) {
            for (side, z) in [(2, [z0, middle]), (3, [middle, z1])] {
                if share >= 100 || self.random.below(100) < share as usize {
                    self.house([x, z], side);
                }
            }
        }
    }

    fn house(&mut self, lot: Rect, side: usize) {
        if !self.is_free(lot) {
            return;
        }
        let r = &mut self.random;
        let [long, deep] = [r.within(9, 12), r.within(8, 10)];
        let [x0, x1] = lot[0];
        let x = r.within(x0 + 2, x1 - 2 - long);
        let front = r.within(4, 7);
        let z = if side == 2 {
            lot[1][0] + front
        } else {
            lot[1][1] - front - deep
        };
        let rect = [[x, x + long], [z, z + deep]];
        let wall = Wall {
            style: Style::Holes,
            color: r.one(&WOODEN),
            pane: r.one(&PANES),
            shop: None,
            door: Some((side, r.one(&DOORS))),
            flat: false,
            rooms: true,
            front: Front::Plain,
        };
        let top = r.within(1, 2) * FLOOR;
        let roof = r.one(&ROOFS);
        let hip = r.below(4) == 0;
        self.put(rect, [0, 2], Look::Plain(MASONRY, STONES[1]));
        self.put(rect, [0, top], Look::Wall(wall));
        self.furnish(rect, top, &wall);
        let eaves = rect.map(|[a, b]| [a * METRE - 4, b * METRE + 4]);
        let high = (eaves[1][1] - eaves[1][0]) / 2;
        let look = if hip {
            Look::Hip(roof)
        } else {
            Look::Gable(0, roof)
        };
        self.put_fine(eaves, [top, top + high], look);
        self.chimney(rect, top, high + METRE);
        // The porch is inside the garden, clear of the path from the gate.
        let front = frontage(rect, side);
        let trim = if wall.color[0] > 210 { DARK } else { WHITE };
        for a in [-12, 10] {
            self.put_fine(front(a, a + 2, 10, 12), [0, 20], Look::Plain(MASONRY, trim));
        }
        self.put_fine(front(-14, 14, 0, 14), [20, 22], Look::Plain(ROOFING, roof));
        self.hedges(lot, side, x + long / 2);
        // Behind the house: at its wall, and in the garden.
        let (behind, end, out) = if side == 2 {
            (rect[1][1], lot[1][1], 1.0)
        } else {
            (rect[1][0], lot[1][0], -1.0)
        };
        let turn = spots::turn_to(side ^ 1);
        let room = f64::from((end - behind).abs());
        let at = [
            f64::from(x) + f64::from(long) / 2.0,
            f64::from(behind) + 0.8 * out,
        ];
        self.spot(Where::Garden, By::Wall, at, turn, [4.0, 2.0, 1.2]);
        for x in [f64::from(x0) + 5.0, f64::from(x1) - 4.0] {
            let deep = (room - 4.0).min(5.0);
            if deep >= 2.0 {
                let at = [x, f64::from(end) - (0.7 + deep / 2.0) * out];
                self.spot(
                    Where::Garden,
                    By::Open,
                    at,
                    (turn + 180) % 360,
                    [5.0, 5.0, deep],
                );
            }
        }
    }

    /// Around three sides of a garden, and in front of it but for a gate.
    fn hedges(&mut self, lot: Rect, side: usize, gate: i32) {
        let [[x0, x1], [z0, z1]] = lot.map(|s| s.map(|v| v * METRE));
        let hedge = Look::Plain(LEAVES, HEDGE);
        const HIGH: i32 = 8;
        let front = if side == 2 {
            [z0, z0 + 4]
        } else {
            [z1 - 4, z1]
        };
        let gate = gate * METRE;
        self.put_fine([[x0, gate - 8], front], [0, HIGH], hedge);
        self.put_fine([[gate + 8, x1], front], [0, HIGH], hedge);
        self.put_fine([[x0, x0 + 4], [z0, z1]], [0, HIGH], hedge);
    }

    /// Along the pavements, one every so many metres.
    fn lamps(&mut self, rect: Rect, every: i32) {
        // One metre from the block, where the narrowest pavement is wide enough.
        for axis in 0..2 {
            for (side, across) in [rect[1 - axis][0] - 1, rect[1 - axis][1] + 1]
                .into_iter()
                .enumerate()
            {
                for along in (rect[axis][0] + 10..rect[axis][1] - 4).step_by(22) {
                    let mut place = [along; 2];
                    place[1 - axis] = across;
                    let is_next = (along - rect[axis][0] - 10) % every == 0;
                    if is_next && self.is_free(place.map(|v| [v, v + 1])) {
                        self.lamp(place.map(|v| v * METRE));
                    }
                    // Halfway to the next, looking over the street.
                    if along + 11 < rect[axis][1] - 2 {
                        let mut at = place.map(|v| f64::from(v) + 0.5);
                        at[axis] += 11.0;
                        let turn = spots::turn_to(2 * (1 - axis) + side);
                        self.spot(Where::Street, By::Open, at, turn, [1.8, 2.5, 1.0]);
                    }
                }
            }
        }
    }

    fn lamp(&mut self, [x, z]: [i32; 2]) {
        // A pole fills whole cells of a quarter of a metre, or it would hardly be seen.
        let around = |by: i32| [[x - by, x + 2 + by], [z - by, z + 2 + by]];
        self.put_fine(around(0), [0, 34], Look::Plain(IRON, DARK));
        self.put_fine(around(2), [34, 38], Look::Plain(GLASS, [250, 232, 180]));
        self.put_fine(around(2), [38, 40], Look::Plain(IRON, DARK));
    }
}

/// What was built so far.
#[derive(Default)]
pub struct Builder {
    blocks: HashMap<(City, [i32; 2]), Rc<Vec<Part>>>,
}

const KEPT: usize = 4096;

impl Builder {
    fn block(
        &mut self,
        city: &City,
        plan: &dyn Plan,
        at: [i32; 2],
        clearings: &[Clearing],
    ) -> Rc<Vec<Part>> {
        if self.blocks.len() >= KEPT {
            self.blocks.clear();
        }
        let made = self.blocks.entry((*city, at));
        made.or_insert_with(|| Rc::new(city.build(plan, at, clearings)))
            .clone()
    }
}

/// What stands in a column of chunks.
pub struct Quarter {
    /// Where the city's middle is at its level, in finest cells.
    origin: [i32; 3],
    parts: Vec<Part>,
    /// Of coarse cells: how high each column is, from the level, and its colour. Row by row
    /// along x, with the margin.
    columns: Vec<(i32, Color)>,
    top: i32,
}

/// Cells along a chunk with its margin.
const ROW: i32 = CHUNK_CELLS as i32 + 2 * MARGIN;

impl Quarter {
    /// At the mouth of each chimney, in finest cells.
    pub(crate) fn chimneys(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.parts.iter().filter_map(|p| {
            let Look::Chimney(_) = p.look else {
                return None;
            };
            let middle = |a: usize| (p.low[a] + p.high[a]) / 2;
            let at = [middle(0), p.high[1], middle(2)];
            Some(std::array::from_fn(|a| self.origin[a] + at[a]))
        })
    }

    /// Under a square with this corner, in finest cells, as cells that are `step` wide show
    /// it. None if there is nothing.
    pub fn new(
        builder: &mut Builder,
        city: &City,
        plan: &dyn Plan,
        clearings: &[Clearing],
        corner: [i32; 2],
        step: i32,
    ) -> Option<Self> {
        if step >= LOST {
            return None;
        }
        let origin = [
            city.middle[0] * METRE,
            SEA + city.level * METRE,
            city.middle[1] * METRE,
        ];
        let low = [corner[0] - origin[0], corner[1] - origin[2]].map(|v| v - MARGIN * step);
        let high = low.map(|v| v + ROW * step);
        let radius = city.radius * METRE;
        if (0..2).any(|a| high[a] < -radius || low[a] > radius) {
            return None;
        }
        // Eaves and lamps reach out of their block, but not over a street.
        let blocks = [0, 1].map(|a| {
            let of = |v: i32| f64::from(v.clamp(-radius, radius)) / f64::from(METRE);
            city.block(a, of(low[a]) - 12.0)..=city.block(a, of(high[a]) + 12.0)
        });
        let mut parts = Vec::new();
        for z in blocks[1].clone() {
            for x in blocks[0].clone() {
                let block = builder.block(city, plan, [x, z], clearings);
                let near =
                    |p: &&Part| (0..2).all(|a| p.low[2 * a] < high[a] && p.high[2 * a] > low[a]);
                parts.extend(block.iter().filter(near).copied());
            }
        }
        if parts.is_empty() {
            return None;
        }
        let top = parts.iter().map(|p| p.high[1]).max().unwrap_or(0);
        let mut quarter = Self {
            origin,
            parts,
            columns: Vec::new(),
            top: origin[1] + top,
        };
        if step >= COARSE {
            quarter.columns = quarter.heights(low, step);
            quarter.parts.clear();
        }
        Some(quarter)
    }

    /// Nothing is higher, in finest cells.
    pub fn top(&self) -> i32 {
        self.top
    }

    /// Whether something stands on the ground there, or so near that a tuft would reach into it.
    /// In finest cells. Coarse cells are full, and hide what is in them.
    pub fn covers(&self, at: [i32; 2]) -> bool {
        let at = [at[0] - self.origin[0], at[1] - self.origin[2]];
        self.parts.iter().filter(|p| p.low[1] == 0).any(|p| {
            (0..2).all(|a| at[a] >= p.low[2 * a] - BESIDE && at[a] < p.high[2 * a] + BESIDE)
        })
    }

    /// How high columns of coarse cells are: as high as a third of their ground is built on.
    fn heights(&self, low: [i32; 2], step: i32) -> Vec<(i32, Color)> {
        const SIDE: i32 = 4;
        const COUNT: usize = (SIDE * SIDE) as usize;
        let points = ROW * SIDE;
        let apart = step / SIDE;
        let mut found = vec![(0, [0; 3]); (points * points) as usize];
        for part in &self.parts {
            // Thin things are not seen.
            let thin = |a: usize| part.high[a] - part.low[a] < 2 * METRE;
            if thin(0) || thin(2) {
                continue;
            }
            let color = part.afar();
            // Half of a roof is air.
            let top = match part.look {
                Look::Gable(..) | Look::Hip(_) | Look::Mansard(_) => {
                    (part.low[1] + part.high[1]) / 2
                }
                _ => part.high[1],
            };
            let range = |a: usize| {
                let of = |v: i32| (v - low[a] - apart / 2 + apart - 1).div_euclid(apart);
                of(part.low[2 * a]).max(0)..of(part.high[2 * a]).min(points)
            };
            for z in range(1) {
                for x in range(0) {
                    let point = &mut found[(z * points + x) as usize];
                    if top > point.0 {
                        *point = (top, color);
                    }
                }
            }
        }
        let column = |n: i32| {
            let [x, z] = [n % ROW, n / ROW].map(|v| v * SIDE);
            let mut own: [(i32, Color); COUNT] = std::array::from_fn(|i| {
                let i = i as i32;
                found[((z + i / SIDE) * points + x + i % SIDE) as usize]
            });
            own.sort_unstable_by_key(|p| std::cmp::Reverse(p.0));
            let high = own[COUNT / 3];
            let there = own.iter().filter(|p| p.0 >= high.0);
            let count = there.clone().count() as u32;
            let mean =
                |a: usize| (there.clone().map(|p| u32::from(p.1[a])).sum::<u32>() / count) as u8;
            (high.0, [mean(0), mean(1), mean(2)])
        };
        (0..ROW * ROW).map(column).collect()
    }

    /// Put it into the cells of the chunk with this corner. Nobody walks through leaves, unless
    /// they are left out.
    pub fn fill(&self, wood: &mut Option<Wood>, corner: [i32; 3], step: i32, leaves: bool) {
        let low = [0, 1, 2].map(|a| corner[a] - self.origin[a]);
        let end = CHUNK_CELLS as i32 + MARGIN;
        if low[1] - MARGIN * step >= self.top - self.origin[1] || low[1] + end * step <= 0 {
            return;
        }
        if !self.columns.is_empty() {
            self.fill_columns(wood, low[1], step);
            return;
        }
        for part in &self.parts {
            if !leaves && matches!(part.look, Look::Plain(LEAVES, _)) {
                continue;
            }
            let from = [0, 1, 2].map(|a| (part.low[a] - low[a]).div_euclid(step).max(-MARGIN));
            let to =
                [0, 1, 2].map(|a| (part.high[a] - low[a] + step - 1).div_euclid(step).min(end));
            for y in from[1]..to[1] {
                for z in from[2]..to[2] {
                    for x in from[0]..to[0] {
                        let cell = [x, y, z];
                        if let Some((mask, seen)) = part.cell(cell.map(|v| v * step), low, step) {
                            let wood = wood.get_or_insert_with(Wood::empty);
                            wood.add(cell, mask, seen);
                        }
                    }
                }
            }
        }
    }

    fn fill_columns(&self, wood: &mut Option<Wood>, low: i32, step: i32) {
        for (n, (high, color)) in self.columns.iter().enumerate() {
            if *high < step / 2 {
                continue;
            }
            let [x, z] = [n as i32 % ROW, n as i32 / ROW].map(|v| v - MARGIN);
            let first = (-low).div_euclid(step).max(-MARGIN);
            for y in first..CHUNK_CELLS as i32 + MARGIN {
                let full = high - low - y * step;
                let mask = match () {
                    _ if full * 4 >= step * 3 => 255,
                    _ if full * 4 >= step => 0b0011_0011,
                    _ => break,
                };
                let wood = wood.get_or_insert_with(Wood::empty);
                wood.add([x, y, z], mask, (MASONRY, *color));
            }
        }
    }
}

impl Part {
    /// All of it in one colour.
    fn afar(&self) -> Color {
        match self.look {
            Look::Plain(_, color)
            | Look::Chimney(color)
            | Look::Gable(_, color)
            | Look::Mansard(color)
            | Look::Bay(_, color)
            | Look::Hip(color)
            | Look::Clock(color) => color,
            Look::Wall(wall) => {
                let glass = if wall.style == Style::Holes { 3 } else { 6 };
                let mix = |wall: u8, pane: u8| {
                    ((u32::from(wall) * (10 - glass) + u32::from(pane) * glass) / 10) as u8
                };
                std::array::from_fn(|a| mix(wall.color[a], wall.pane[a]))
            }
        }
    }

    /// Which eighths of a cell are full, and of what. `at` is where it is from `low`.
    fn cell(&self, at: [i32; 3], low: [i32; 3], step: i32) -> Option<(u8, Seen)> {
        let from = [0, 1, 2].map(|a| low[a] + at[a]);
        // All eight samples fall in the same finest cell. Roof slopes alone
        // use the half-cell coordinates themselves.
        if step == 1 && !matches!(self.look, Look::Gable(..) | Look::Hip(..)) {
            return self.at(from.map(|v| 2 * v), step).map(|seen| (255, seen));
        }
        // Deep inside, all is alike, and nobody sees it.
        let buried =
            (0..3).all(|a| from[a] - self.low[a] >= 8 && self.high[a] - from[a] - step >= 8);
        if buried
            && let Look::Wall(wall) = self.look
            && !(wall.rooms && step <= ROOMS_SEEN)
        {
            return Some((255, (MASONRY, wall.color)));
        }

        let mut mask = 0;
        let mut looks = [None; 8];
        for (i, look) in looks.iter_mut().enumerate() {
            // In halves of finest cells: the middle of an eighth.
            let twice = [0, 1, 2].map(|a| {
                2 * from[a]
                    + if i >> a & 1 == 1 {
                        3 * step / 2
                    } else {
                        step / 2
                    }
            });
            *look = self.at(twice, step);
            mask |= u8::from(look.is_some()) << i;
        }
        // What most of them are.
        let count = |seen: &Seen| looks.iter().flatten().filter(|s| *s == seen).count();
        let (material, color) = *looks.iter().flatten().max_by_key(|s| count(s))?;
        if step < METRE {
            return Some((mask, (material, color)));
        }
        // Windows are hardly larger than such a cell: it has a colour between.
        let mean = |a: usize| {
            let sum: u32 = looks.iter().flatten().map(|s| u32::from(s.1[a])).sum();
            (sum / mask.count_ones()) as u8
        };
        Some((mask, (material, [mean(0), mean(1), mean(2)])))
    }
}

/// Trees beside streets that reach into a square, in metres from the corner of the world.
pub fn trees(city: &City, plan: &dyn Plan, low: [f64; 2], high: [f64; 2]) -> Vec<[i32; 2]> {
    const REACH: f64 = 12.0;
    let radius = f64::from(city.radius);
    let own =
        [0, 1].map(|a| [low[a] - REACH, high[a] + REACH].map(|v| v - f64::from(city.middle[a])));
    if own.iter().any(|[from, to]| *to < -radius || *from > radius) {
        return Vec::new();
    }
    let blocks = [0, 1].map(|a| {
        let [from, to] = own[a].map(|v| v.clamp(-radius, radius));
        city.block(a, from - 12.0)..=city.block(a, to + 12.0)
    });
    let mut all = Vec::new();
    for z in blocks[1].clone() {
        for x in blocks[0].clone() {
            let near =
                |t: &[i32; 2]| (0..2).all(|a| (own[a][0]..own[a][1]).contains(&f64::from(t[a])));
            let found = city.trees(plan, [x, z]).into_iter().filter(near);
            all.extend(found.map(|t| [t[0] + city.middle[0], t[1] + city.middle[1]]));
        }
    }
    all
}

/// Where things can stand on the blocks of a city that reach into a square, in metres from the
/// corner of the world. With each is the number of its block along x and z, and its own number there.
pub fn spots(
    city: &City,
    plan: &dyn Plan,
    clearings: &[Clearing],
    low: [f64; 2],
    high: [f64; 2],
) -> Vec<([i32; 3], Spot)> {
    let radius = f64::from(city.radius);
    let own = [0, 1].map(|a| [low[a], high[a]].map(|v| v - f64::from(city.middle[a])));
    if own.iter().any(|[from, to]| *to < -radius || *from > radius) {
        return Vec::new();
    }
    let blocks = [0, 1].map(|a| {
        let [from, to] = own[a].map(|v| v.clamp(-radius, radius));
        city.block(a, from - 12.0)..=city.block(a, to + 12.0)
    });
    let mut all = Vec::new();
    for z in blocks[1].clone() {
        for x in blocks[0].clone() {
            let found = city.site(plan, [x, z], clearings).1;
            for (n, mut spot) in found.into_iter().enumerate() {
                let is_near = |a: usize| (own[a][0]..own[a][1]).contains(&spot.at[2 * a]);
                if is_near(0) && is_near(1) {
                    spot.at[0] += f64::from(city.middle[0]);
                    spot.at[1] += f64::from(city.level);
                    spot.at[2] += f64::from(city.middle[1]);
                    all.push(([x, z, n as i32], spot));
                }
            }
        }
    }
    all
}

/// The highest that something in a city can be, in finest cells.
pub fn highest(city: &City) -> i32 {
    let own = match city.people {
        1..SQUARE => 30 * METRE,
        SQUARE..58 => 60 * METRE,
        _ => TALLEST,
    };
    SEA + city.level * METRE + own
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Built, Drawn, Round};

    const CITY: City = City {
        middle: [2_000_000, 2_100_000],
        level: 20,
        radius: LARGEST,
        slope: SLOPE,
        seed: 7,
        people: 0,
        drawn: None,
    };

    #[test]
    fn one_recessed_pane_and_an_open_door_on_every_front() {
        for side in 0..4 {
            for shop in [None, Some(DARK)] {
                let wall = Wall {
                    style: Style::Holes,
                    color: WHITE,
                    pane: PANES[0],
                    shop,
                    door: Some((side, DARK)),
                    flat: false,
                    rooms: true,
                    front: Front::Plain,
                };
                let part = Part {
                    low: [0; 3],
                    high: [72, 72, 72],
                    look: Look::Wall(wall),
                };
                let sample = |along, y, d| {
                    let at = if side % 2 == 0 { d } else { 71 - d };
                    let p = if side < 2 {
                        [at, y, along]
                    } else {
                        [along, y, at]
                    };
                    part.wall(&wall, p, 1).map(|s| s.0)
                };
                assert_eq!(
                    [0, 1, 2, 3].map(|d| sample(9, 13, d)),
                    [None, Some(GLASS), None, None]
                );
                // At the usual quarter-metre resolution both the glass and
                // the central frame must survive the eight-sample vote.
                let material = |along, y| {
                    let at = if side % 2 == 0 { 0 } else { 70 };
                    let p = if side < 2 {
                        [at, y, along]
                    } else {
                        [along, y, at]
                    };
                    part.cell(p, [0; 3], 2).map(|(_, seen)| seen.0)
                };
                assert_eq!(material(12, 12), Some(MASONRY));
                assert_eq!(material(10, 12), Some(GLASS));
                if shop.is_none() {
                    assert_eq!(material(10, 10), Some(MASONRY));
                    assert_eq!(material(10, 16), Some(MASONRY));
                }
                for d in 0..THICK {
                    assert_eq!(sample(36, 12, d), None);
                    assert_eq!(
                        sample(9, if shop.is_some() { 4 } else { 6 }, d),
                        Some(MASONRY)
                    );
                }
            }
        }
    }

    #[test]
    fn projections_follow_the_door_on_even_and_odd_fronts() {
        for side in 0..4 {
            for length in [12, 15, 16] {
                let mut rect = [[-20, -8]; 2];
                rect[1 - side / 2][1] = -20 + length;
                let front = frontage(rect, side);
                let deck = front(-14, 14, 0, 12);
                let axis = side / 2;
                assert_eq!(deck[axis][1 - side % 2], rect[axis][side % 2] * METRE);
                let centre = (deck[1 - axis][0] + deck[1 - axis][1]) / 2;
                let long = length * METRE;
                assert_eq!(
                    centre + 20 * METRE,
                    (long % BAY) / 2 + (long / BAY / 2) * BAY + BAY / 2
                );
            }
        }
    }

    #[test]
    fn stairs_reach_the_landing_with_headroom_under_the_next_flight() {
        for (long, shop, rise) in [(72, false, 1), (96, true, 1), (72, true, 2), (56, false, 2)] {
            let wall = Wall {
                front: Front::Plain,
                style: Style::Holes,
                color: WHITE,
                pane: PANES[1],
                shop: shop.then_some(DARK),
                door: Some((2, DARK)),
                flat: false,
                rooms: true,
            };
            let first = if shop { SHOP } else { FLOOR };
            let part = Part {
                low: [0; 3],
                high: [long, first + 2 * FLOOR, 80],
                look: Look::Wall(wall),
            };
            for (foot, landing) in [
                (if shop { 0 } else { 2 }, first + 2),
                (first + 2, first + FLOOR + 2),
            ] {
                let length = (landing - foot) * 2 / rise;
                for run in 0..length + METRE {
                    let top = landing.min(foot + (run / 2 + 1) * rise);
                    let x = STAIRS[0] + run;
                    assert!(x < long - THICK);
                    let solid = |y| part.room(&wall, [x, y, 72]).is_some();
                    assert!(solid(top - 1));
                    assert!(!(top..top + HEAD).any(solid), "{long} {shop} {foot} {run}");
                }
            }
        }
    }

    fn blocks() -> impl Iterator<Item = [i32; 2]> {
        (-14..14).flat_map(|z| (-14..14).map(move |x| [x, z]))
    }

    #[test]
    fn a_city_has_all_kinds_of_blocks_and_ends_within_its_radius() {
        let kinds: Vec<_> = blocks().filter_map(|b| CITY.kind(&Round, b)).collect();
        for kind in [
            Kind::Square,
            Kind::Park,
            Kind::Towers,
            Kind::Rows,
            Kind::Houses,
        ] {
            assert!(kinds.contains(&kind), "no {kind:?}");
        }
        for block in blocks().filter(|b| CITY.kind(&Round, *b).is_some()) {
            let [x, z] = CITY.rect(block);
            for [x, z] in [[x[0], z[0]], [x[1], z[0]], [x[0], z[1]], [x[1], z[1]]] {
                assert!(x * x + z * z <= CITY.radius * CITY.radius, "{block:?}");
            }
        }
    }

    #[test]
    fn more_people_bring_larger_buildings() {
        let count = |people: u8, radius: i32| {
            let city = City {
                people,
                radius,
                ..CITY
            };
            let kinds: Vec<_> = blocks()
                .filter_map(|b| city.kind(&crate::plan::Peopled, b))
                .collect();
            let of = |kind: Kind| kinds.iter().filter(|k| **k == kind).count();
            let highest = blocks()
                .flat_map(|b| city.build(&crate::plan::Peopled, b, &[]))
                .map(|p| p.high[1])
                .max();
            let own = highest.unwrap_or(0) + SEA + city.level * METRE;
            assert!(own <= super::highest(&city), "{people}: {own}");
            [Kind::Square, Kind::Houses, Kind::Rows, Kind::Towers].map(of)
        };
        // A few houses, a village, a town and a city.
        assert_eq!(count(4, 75), [0, 1, 0, 0]);
        let [square, houses, rows, towers] = count(25, 180);
        assert!(square == 0 && houses > 2 && rows == 0 && towers == 0);
        let [square, houses, rows, towers] = count(50, 300);
        assert!(square == 1 && houses > 2 && rows > 2 && towers == 0);
        let [square, houses, rows, towers] = count(100, LARGEST);
        assert!(square == 1 && houses > 20 && rows > 20 && towers > 20);
    }

    #[test]
    fn what_is_built_stands_on_its_block_and_off_the_roads() {
        for block in blocks() {
            let rect = CITY.rect(block).map(|s| s.map(|v| v * METRE));
            for part in CITY.build(&Round, block, &[]) {
                assert!((0..3).all(|a| part.low[a] < part.high[a]), "{part:?}");
                assert!(part.low[1] >= 0 && part.high[1] <= TALLEST, "{part:?}");
                // Lamps and eaves reach over the pavement.
                for a in 0..2 {
                    let (low, high) = (part.low[2 * a], part.high[2 * a]);
                    let room = 2 * METRE;
                    assert!(
                        low >= rect[a][0] - room && high <= rect[a][1] + room,
                        "{part:?}"
                    );
                }
            }
            for [x, z] in CITY.trees(&Round, block) {
                let at = [0, 1].map(|a| f64::from(CITY.middle[a]) + f64::from([x, z][a]));
                assert_eq!(CITY.cover(&Round, at[0], at[1], 0.25), Cover::Paving);
            }
        }
    }

    /// Whoever changes how cities are made on purpose may set the sums anew.
    #[test]
    fn cities_from_the_seed_stay_as_they_are() {
        let sums = [(LARGEST, 7), (640, 3_000_000), (400, 99)].map(|(radius, seed)| {
            let city = City {
                radius,
                seed,
                ..CITY
            };
            let mut sum = 0xCBF2_9CE4_8422_2325_u64;
            let mut add = |what: String| {
                for byte in what.bytes() {
                    sum = (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
                }
            };
            let mut chimneys = 0;
            for block in blocks() {
                let mut parts = city.build(&Round, block, &[]);
                // Keep comparing the same masonry, including its colour and
                // position, now that the picture can identify chimneys.
                for part in &mut parts {
                    if let Look::Chimney(color) = part.look {
                        chimneys += 1;
                        part.look = Look::Plain(MASONRY, color);
                    }
                }
                add(format!("{parts:?}{:?}", city.trees(&Round, block)));
            }
            assert!(chimneys > 0);
            for (i, j) in (-150..150).flat_map(|i| (-150..150).map(move |j| (i, j))) {
                let [x, z] = [(0, i), (1, j)].map(|(a, k)| f64::from(CITY.middle[a] + k * 7));
                add([0.25, 2.0, 4.0]
                    .map(|s| format!("{:?}", city.cover(&Round, x, z, s)))
                    .concat());
            }
            sum
        });
        assert_eq!(
            sums,
            [
                13_743_551_075_054_250_856,
                11_361_436_380_839_445_399,
                666_782_459_775_263_286
            ]
        );
    }

    #[test]
    fn a_drawn_city_is_built_where_and_as_high_as_its_map_says() {
        // Towers in the west, houses in the east, and nothing in the north.
        let cells = (0..64 * 64).map(|n| match (n % 64, n / 64) {
            (_, z) if z < 28 => Built::default(),
            (x, _) if x < 24 => Built {
                share: 1.0,
                high: 90.0,
            },
            _ => Built {
                share: 0.5,
                high: 8.0,
            },
        });
        let low = CITY.middle.map(|m| m - 1024);
        let plan = Drawn::new(low, 32, 64, cells.collect()).unwrap();
        let (mut towers, mut houses) = (0, 0);
        for block in blocks() {
            let [x, z] = [0, 1].map(|a| block[a] * PITCH[a]);
            match CITY.kind(&plan, block) {
                None => assert!(z < -128 || !CITY.reaches(block), "{block:?} is empty"),
                Some(kind) => {
                    assert!(z >= -128 && CITY.reaches(block), "{block:?} is built");
                    match kind {
                        Kind::Towers => assert!(x < -256),
                        Kind::Houses => assert!(x >= -256),
                        Kind::Rows => panic!("no rows were drawn"),
                        Kind::Square | Kind::Park => {}
                    }
                    towers += i32::from(kind == Kind::Towers);
                    houses += i32::from(kind == Kind::Houses);
                }
            }
            let parts = CITY.build(&plan, block, &[]);
            assert!(parts.iter().all(|p| p.high[1] <= TALLEST));
        }
        assert!(towers > 20 && houses > 50, "{towers} and {houses}");
        assert!(Drawn::new(low, 32, 64, vec![Built::default(); 65]).is_none());
    }

    #[test]
    fn lots_are_as_wide_as_asked_and_fill_the_side() {
        for seed in 0..500 {
            let mut site = Site {
                middle: [0.0; 2],
                clearings: &[],
                random: Random(seed),
                parts: Vec::new(),
                spots: Vec::new(),
            };
            let to = 30 + seed as i32 % 90;
            let lots = site.cut([0, to], 17, 24);
            assert!(lots.iter().all(|l| l[1] - l[0] >= 17), "{lots:?}");
            assert!(lots.windows(2).all(|w| w[0][1] == w[1][0]));
            assert_eq!((lots[0][0], lots[lots.len() - 1][1]), (0, to));
        }
    }

    #[test]
    fn every_place_is_in_the_block_that_it_is_found_in() {
        for axis in 0..2 {
            for n in -4000..4000 {
                let at = f64::from(n) / 4.0;
                let k = CITY.block(axis, at);
                let ends = [k, k + 1].map(|k| f64::from(CITY.street(axis, k)));
                assert!((ends[0]..ends[1]).contains(&at), "{at}: {ends:?}");
            }
        }
    }
}
