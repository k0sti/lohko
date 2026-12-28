//! Land from a map: a small learned function makes hills, valleys and shores that follow what
//! somebody drew. It knows the map in cells of 512 m, and says for each cell of 256 m, then
//! 128, 64 and 32 m, how much higher or lower it is than the one that holds it. All levels use
//! the same 2,313 numbers, which were taught with Lohko's own land.
//!
//! It only adds, multiplies and divides, so that every computer makes the same land. A cell
//! depends on its place, the seed and the map alone, not on where one began.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, LazyLock, RwLock},
};

use crate::{
    landscape::{hash, ramp},
    plan::{Built, Drawn},
};

/// Metres across a cell of a [`Map`], and of the finest level that the function makes.
pub const CELL: i32 = 32;
/// The one of the map, of 512 m, and those that the function makes.
const LEVELS: usize = 5;
/// Over how many metres the land of a map goes over into what is around it.
const EDGE: f64 = 1024.0;

/// Why the land is as it is at a place. Shares are from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cause {
    /// Metres over the sea. Only the mean over 512 m counts.
    pub height: f32,
    /// At sea level, as [`crate::landscape::Climate`] has it: 0.61 is 18 degrees, and 1 is
    /// 48.75 degrees.
    pub temperature: f32,
    /// As the climate has it: 0.39 is 500 mm of rain in a year, and 0.13 more is twice as much.
    pub moisture: f32,
    pub water: f32,
    pub sand: f32,
    pub red_rock: f32,
    pub swamp: f32,
    pub volcano: f32,
}

impl Cause {
    const COUNT: usize = 8;

    fn numbers(self) -> [f32; Self::COUNT] {
        [
            self.height,
            self.temperature,
            self.moisture,
            self.water,
            self.sand,
            self.red_rock,
            self.swamp,
            self.volcano,
        ]
    }

    fn of(
        [
            height,
            temperature,
            moisture,
            water,
            sand,
            red_rock,
            swamp,
            volcano,
        ]: [f32; 8],
    ) -> Self {
        Self {
            height,
            temperature,
            moisture,
            water,
            sand,
            red_rock,
            swamp,
            volcano,
        }
    }
}

/// A grid of cells, a row for each step to larger Z.
#[derive(Debug)]
struct Grid<T> {
    wide: i32,
    cells: Vec<T>,
}

impl<T: Copy> Grid<T> {
    /// What is nearest to a place, which may be outside.
    fn near(&self, x: i32, z: i32) -> T {
        let deep = self.cells.len() as i32 / self.wide;
        self.cells[(z.clamp(0, deep - 1) * self.wide + x.clamp(0, self.wide - 1)) as usize]
    }
}

/// What a place on a map is like.
pub struct Place {
    /// How much the map says here: all of it, but for its edge.
    pub share: f64,
    /// Metres over the sea.
    pub height: f64,
    /// Metres of climb for each metre.
    pub steep: f64,
    pub cause: Cause,
}

/// A town on a map.
#[derive(Clone, Debug)]
pub struct Town {
    /// In metres from the corner of the world.
    pub middle: [i32; 2],
    /// In metres.
    pub radius: i32,
    pub plan: Drawn,
}

type Tiles = HashMap<(usize, [i32; 2]), Arc<Heights>>;

#[derive(Debug)]
pub struct Map {
    /// Its low corner, in cells of [`CELL`] from the corner of the world.
    corner: [i32; 2],
    seed: u32,
    strength: f64,
    /// From cells of 512 m to those of [`CELL`].
    levels: [Grid<Cause>; LEVELS],
    /// Heights that were made, by level and tile.
    made: RwLock<Tiles>,
    pub(crate) towns: Vec<Town>,
}

/// Cells along a tile of heights that are kept.
const TILE: i32 = 64;
/// About 40 MB.
const MOST_TILES: usize = 2048;

impl Map {
    /// `corner` is in metres and `wide` in cells. `None` if a side isn't a whole number of
    /// 512 m, or something isn't a number.
    ///
    /// `strength` is how much of what the function says is used. At 0 the land is only the
    /// map's heights, made smooth.
    pub fn new(
        corner: [i32; 2],
        wide: usize,
        cells: Vec<Cause>,
        seed: u32,
        strength: f64,
    ) -> Option<Self> {
        let whole = 1usize << (LEVELS - 1);
        let deep = cells.len().checked_div(wide)?;
        let sides = [wide, deep];
        let fits = sides
            .iter()
            .all(|v| *v > 0 && v % whole == 0 && *v <= 1 << 16)
            && wide * deep == cells.len()
            && corner.iter().all(|v| *v >= 0 && v % 512 == 0)
            && cells
                .iter()
                .all(|c| c.numbers().iter().all(|v| v.is_finite()))
            && (0.0..=1.0).contains(&strength);
        if !fits {
            return None;
        }
        let mut grid = Grid {
            wide: wide as i32,
            cells,
        };
        let mut levels = Vec::new();
        for _ in 1..LEVELS {
            let next = halved(&grid);
            levels.push(std::mem::replace(&mut grid, next));
        }
        levels.push(grid);
        levels.reverse();
        Some(Self {
            corner: corner.map(|v| v / CELL),
            seed,
            strength,
            levels: levels.try_into().ok()?,
            made: RwLock::default(),
            towns: Vec::new(),
        })
    }

    /// With towns on it, instead of those it had.
    pub fn with_towns(self, towns: Vec<Town>) -> Self {
        Self { towns, ..self }
    }

    /// Read what [`Self::write`] wrote.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (numbers, []) = bytes.strip_prefix(MAGIC)?.as_chunks() else {
            return None;
        };
        let mut numbers = numbers.iter().map(|n| u32::from_le_bytes(*n));
        let mut next = || numbers.next();
        let place = |v: u32| i32::try_from(v).ok();
        let corner = [place(next()?)?, place(next()?)?];
        let (wide, seed, strength) = (next()? as usize, next()?, f32::from_bits(next()?));
        let mut towns = Vec::new();
        for _ in 0..next()? {
            let middle = [place(next()?)?, place(next()?)?];
            let radius = place(next()?)?;
            let low = [place(next()?)?, place(next()?)?];
            let (cell, across) = (place(next()?)?, next()? as usize);
            let mut cells = Vec::new();
            for _ in 0..next()? {
                let [share, high] = [f32::from_bits(next()?), f32::from_bits(next()?)];
                cells.push(Built { share, high });
            }
            let plan = Drawn::new(low, cell, across, cells)?;
            towns.push(Town {
                middle,
                radius,
                plan,
            });
        }
        let rest: Vec<f32> = numbers.map(f32::from_bits).collect();
        let (cells, []) = rest.as_chunks() else {
            return None;
        };
        let cells = cells.iter().map(|c| Cause::of(*c)).collect();
        let map = Self::new(corner, wide, cells, seed, f64::from(strength))?;
        Some(map.with_towns(towns))
    }

    /// All in numbers of four bytes, the low one first: the corner in metres, the width, the seed
    /// and the strength; how many towns there are, and for each its middle, its radius, and the
    /// low corner, cell, width and count of its plan with share and height of each cell; then
    /// the cells of the land.
    pub fn write(&self) -> Vec<u8> {
        let finest = &self.levels[LEVELS - 1];
        let [x, z] = self.corner.map(|v| (v * CELL) as u32);
        let strength = (self.strength as f32).to_bits();
        let count = self.towns.len() as u32;
        let mut numbers = vec![x, z, finest.wide as u32, self.seed, strength, count];
        for Town {
            middle,
            radius,
            plan,
        } in &self.towns
        {
            let [x, z] = plan.low;
            numbers.extend([middle[0], middle[1], *radius, x, z, plan.cell].map(|v| v as u32));
            numbers.extend([plan.across, plan.cells.len()].map(|v| v as u32));
            let cells = plan.cells.iter().flat_map(|b| [b.share, b.high]);
            numbers.extend(cells.map(f32::to_bits));
        }
        let land = finest.cells.iter().flat_map(|c| c.numbers());
        numbers.extend(land.map(f32::to_bits));
        let mut bytes = MAGIC.to_vec();
        bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
        bytes
    }

    /// Its middle, in metres.
    pub fn middle(&self) -> [f64; 2] {
        let sides = self.sides();
        [0, 1].map(|a| f64::from(self.corner[a] * CELL) + sides[a] / 2.0)
    }

    /// In metres.
    pub fn sides(&self) -> [f64; 2] {
        let Grid { wide, cells } = &self.levels[LEVELS - 1];
        [*wide, cells.len() as i32 / wide].map(|v| f64::from(v * CELL))
    }

    /// What it says about a place in metres, for samples `step` metres apart. None outside.
    pub fn place(&self, x: f64, z: f64, step: f64) -> Option<Place> {
        let sides = self.sides();
        let from = [x, z];
        let inside = [0, 1].map(|a| from[a] - f64::from(self.corner[a] * CELL));
        let edge = (0..2).map(|a| inside[a].min(sides[a] - inside[a]));
        let edge = edge.fold(f64::MAX, f64::min);
        if edge <= 0.0 {
            return None;
        }
        let level = (1..LEVELS).rev().find(|l| cell_of(*l) >= step).unwrap_or(0);
        let (height, steep) = self.height(level, x, z);
        Some(Place {
            share: ramp(edge, 0.0, EDGE),
            height,
            steep,
            cause: self.cause(inside, level),
        })
    }

    /// Going evenly from cell to cell.
    fn cause(&self, inside: [f64; 2], level: usize) -> Cause {
        let grid = &self.levels[level];
        let [(x, u), (z, v)] = inside.map(|v| whole(v / cell_of(level) - 0.5));
        let corners = [[0, 0], [1, 0], [0, 1], [1, 1]];
        let mut sum = [0.0; Cause::COUNT];
        for [i, j] in corners {
            let part = |t: f64, k: i32| if k == 0 { 1.0 - t } else { t };
            let weight = (part(u, i) * part(v, j)) as f32;
            for (s, n) in sum.iter_mut().zip(grid.near(x + i, z + j).numbers()) {
                *s += weight * n;
            }
        }
        Cause::of(sum)
    }

    /// The height at a place in metres, and how steep it is there.
    fn height(&self, level: usize, x: f64, z: f64) -> (f64, f64) {
        let cell = cell_of(level);
        let [(x, u), (z, v)] = [x, z].map(|v| whole(v / cell - 0.5));
        let tile = self.tile(level, [x, z].map(|v| v.div_euclid(TILE)));
        let (across, down) = (smooth(u), smooth(v));
        let row = |j: i32| -> f64 {
            let parts =
                (0..4).map(|i| across[i as usize] * f64::from(tile.at(x - 1 + i, z - 1 + j)));
            parts.sum()
        };
        let height = (0..4).map(|j| down[j as usize] * row(j)).sum();
        let of = |i: i32, j: i32| f64::from(tile.at(x + i, z + j));
        let [dx, dz] = [
            (of(1, 0) - of(0, 0) + of(1, 1) - of(0, 1)) / (2.0 * cell),
            (of(0, 1) - of(0, 0) + of(1, 1) - of(1, 0)) / (2.0 * cell),
        ];
        (height, (dx * dx + dz * dz).sqrt())
    }

    fn tile(&self, level: usize, at: [i32; 2]) -> Arc<Heights> {
        let key = (level, at);
        let known = self
            .made
            .read()
            .ok()
            .and_then(|made| made.get(&key).cloned());
        known.unwrap_or_else(|| {
            // With what a place between the last cells needs.
            let [xs, zs] = at.map(|v| v * TILE - 1..(v + 1) * TILE + 2);
            let tile = Arc::new(self.make(level, xs, zs).0);
            if let Ok(mut made) = self.made.write() {
                if made.len() >= MOST_TILES {
                    made.clear();
                }
                made.insert(key, tile.clone());
            }
            tile
        })
    }

    /// Heights of these cells of a level, and what the function wants to remember of them.
    fn make(&self, level: usize, xs: Range<i32>, zs: Range<i32>) -> (Heights, Vec<[f32; STATE]>) {
        let corner = self.corner.map(|v| v >> (LEVELS - 1 - level));
        let cause = |x: i32, z: i32| self.levels[level].near(x - corner[0], z - corner[1]);
        if level == 0 {
            let cells = zs
                .clone()
                .flat_map(|z| xs.clone().map(move |x| cause(x, z).height));
            let heights = Heights::new(&xs, &zs, cells.collect());
            let states = vec![[0.0; STATE]; heights.cells.len()];
            return (heights, states);
        }
        // Slopes need one more on each side, and so many of the level above.
        let [wide_xs, wide_zs] = [&xs, &zs].map(|r| r.start - 1..r.end + 1);
        let above = |r: &Range<i32>| (r.start - 1).div_euclid(2) - 1..(r.end - 2).div_euclid(2) + 3;
        let (coarse, coarse_states) = self.make(level - 1, above(&wide_xs), above(&wide_zs));
        let rough = finer(&wide_xs, &wide_zs, 2, |x, z| coarse.at(x, z));
        let chance = Chance::new(self.seed, level, &xs, &zs);

        let cell = cell_of(level) as f32;
        let net = &*NET;
        let count = xs.len() * zs.len();
        let (mut heights, mut states) = (Vec::with_capacity(count), Vec::with_capacity(count));
        for z in zs.clone() {
            for x in xs.clone() {
                let h = rough.at(x, z);
                let [right, left] = [1, -1].map(|i| rough.at(x + i, z));
                let [down, up] = [1, -1].map(|j| rough.at(x, z + j));
                let Cause {
                    temperature,
                    moisture,
                    water,
                    sand,
                    red_rock,
                    swamp,
                    volcano,
                    ..
                } = cause(x, z);
                let mut heard = [0.0; HEARD];
                heard[..STATE].copy_from_slice(&between(&coarse, &coarse_states, x, z));
                heard[STATE..STATE + 12].copy_from_slice(&[
                    bend(h / 100.0),
                    bend(h / 1000.0),
                    bend((right - h) / cell),
                    bend((down - h) / cell),
                    bend(4.0 * ((up + down + left + right) / 4.0 - h) / cell),
                    2.0 * temperature - 1.0,
                    2.0 * moisture - 1.0,
                    water,
                    sand,
                    red_rock,
                    swamp,
                    volcano,
                ]);
                heard[STATE + 12 + level - 1] = 1.0;
                heard[STATE + 16..].copy_from_slice(&chance.at(x, z));
                let said = net.say(&heard);
                heights.push(h + self.strength as f32 * cell * said[0]);
                states.push(std::array::from_fn(|k| bend(said[k + 1])));
            }
        }
        (Heights::new(&xs, &zs, heights), states)
    }
}

const MAGIC: &[u8] = b"lohko-land/1\n";

fn cell_of(level: usize) -> f64 {
    f64::from(CELL << (LEVELS - 1 - level))
}

fn halved(grid: &Grid<Cause>) -> Grid<Cause> {
    let (wide, deep) = (grid.wide / 2, grid.cells.len() as i32 / grid.wide / 2);
    let mean = |x: i32, z: i32| {
        let four = [[0, 0], [1, 0], [0, 1], [1, 1]];
        let four = four.map(|[i, j]| grid.near(2 * x + i, 2 * z + j).numbers());
        Cause::of(std::array::from_fn(|k| {
            four.iter().map(|c| c[k]).sum::<f32>() / 4.0
        }))
    };
    let cells = (0..deep).flat_map(|z| (0..wide).map(move |x| [x, z]));
    let cells = cells.map(|[x, z]| mean(x, z)).collect();
    Grid { wide, cells }
}

/// The whole number at or under one, and what is left.
fn whole(v: f64) -> (i32, f64) {
    let under = v as i32 - i32::from(v < f64::from(v as i32));
    (under, v - f64::from(under))
}

/// Numbers of the cells in a rectangle.
#[derive(Debug)]
struct Heights {
    from: [i32; 2],
    wide: i32,
    cells: Vec<f32>,
}

impl Heights {
    fn new(xs: &Range<i32>, zs: &Range<i32>, cells: Vec<f32>) -> Self {
        Self {
            from: [xs.start, zs.start],
            wide: xs.len() as i32,
            cells,
        }
    }

    fn index(&self, x: i32, z: i32) -> usize {
        debug_assert!((0..self.wide).contains(&(x - self.from[0])));
        ((z - self.from[1]) * self.wide + x - self.from[0]) as usize
    }

    fn at(&self, x: i32, z: i32) -> f32 {
        self.cells[self.index(x, z)]
    }
}

/// How much each of four in a row counts at `t` between the second and the third.
fn smooth(t: f64) -> [f64; 4] {
    let far = |d: f64| ((-0.5 * d + 2.5) * d - 4.0) * d + 2.0;
    let near = |d: f64| (1.5 * d - 2.5) * d * d + 1.0;
    [far(1.0 + t), near(t), near(1.0 - t), far(2.0 - t)]
}

/// Which cell comes before a finer one, `by` of which are along it, and how far it is from there.
fn before(v: i32, by: i32) -> (i32, f64) {
    let parts = 2 * v + 1 - by;
    let first = parts.div_euclid(2 * by);
    (
        first,
        f64::from(parts.rem_euclid(2 * by)) / f64::from(2 * by),
    )
}

/// Cells `by` times as fine, going evenly from one to the next.
fn finer(xs: &Range<i32>, zs: &Range<i32>, by: i32, from: impl Fn(i32, i32) -> f32) -> Heights {
    finer_by(xs, zs, [by, by], from)
}

fn finer_by(
    xs: &Range<i32>,
    zs: &Range<i32>,
    [by_x, by_z]: [i32; 2],
    from: impl Fn(i32, i32) -> f32,
) -> Heights {
    let around = |r: &Range<i32>, by| before(r.start, by).0 - 1..before(r.end - 1, by).0 + 3;
    let rows = around(zs, by_z);
    // First along X, then along Z.
    let mut half = Vec::with_capacity(rows.len() * xs.len());
    for z in rows.clone() {
        for x in xs.clone() {
            let (first, t) = before(x, by_x);
            let parts = smooth(t).map(|v| v as f32);
            half.push((0..4).fold(0.0, |s, k| s + parts[k as usize] * from(first - 1 + k, z)));
        }
    }
    let half = Heights::new(xs, &rows, half);
    let mut cells = Vec::with_capacity(xs.len() * zs.len());
    for z in zs.clone() {
        let (first, t) = before(z, by_z);
        let parts = smooth(t).map(|v| v as f32);
        for x in xs.clone() {
            let four = (0..4).fold(0.0, |s, k| {
                s + parts[k as usize] * half.at(x, first - 1 + k)
            });
            cells.push(four);
        }
    }
    Heights::new(xs, zs, cells)
}

/// What cells of the level above remember, at the middle of a finer one.
fn between(of: &Heights, states: &[[f32; STATE]], x: i32, z: i32) -> [f32; STATE] {
    let [(x, u), (z, v)] = [x, z].map(|v| before(v, 2));
    let [u, v] = [u, v].map(|v| v as f32);
    let [a, b, c, d] =
        [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| &states[of.index(x + i, z + j)]);
    std::array::from_fn(|k| {
        (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v
    })
}

/// Five numbers of chance for each cell: two of its own, two that go evenly from one cell of the
/// level above to the next, and one that goes in long waves along Z.
struct Chance {
    seed: u32,
    even: [Heights; 2],
    long: Heights,
}

impl Chance {
    fn new(seed: u32, level: usize, xs: &Range<i32>, zs: &Range<i32>) -> Self {
        let seed = seed.wrapping_add(5000 + 100 * level as u32);
        let even = [2, 3].map(|k| finer(xs, zs, 2, |x, z| lot(x, z, seed.wrapping_add(10 * k))));
        let long = finer_by(xs, zs, [2, 8], |x, z| lot(x, z, seed.wrapping_add(40)));
        Self { seed, even, long }
    }

    fn at(&self, x: i32, z: i32) -> [f32; 5] {
        let [a, b] = [&self.even[0], &self.even[1]].map(|e| 1.5 * e.at(x, z));
        let own = [0, 10].map(|k| lot(x, z, self.seed.wrapping_add(k)));
        [own[0], own[1], a, b, 1.5 * self.long.at(x, z)]
    }
}

/// Nearly on a bell curve that is 1 wide.
fn lot(x: i32, z: i32, seed: u32) -> f32 {
    let four = (0..2).flat_map(|k| {
        let h = hash(x, z, seed.wrapping_add(k));
        [h >> 16, h & 0xffff]
    });
    let sum: u32 = four.sum();
    (sum as f32 / 65_536.0 - 2.0) * 1.75
}

/// From -1 to 1, and nearly the same as a small number.
fn bend(v: f32) -> f32 {
    v / (1.0 + v.abs())
}

/// Numbers that a cell remembers for those inside it.
const STATE: usize = 8;
const HEARD: usize = STATE + 21;
const HIDDEN: usize = 32;
const SAID: usize = 1 + STATE;

/// The learned numbers: what one layer gives to the next, and what is added there.
struct Net {
    first: Layer<HIDDEN>,
    second: Layer<HIDDEN>,
    last: Layer<SAID>,
}

struct Layer<const N: usize> {
    parts: Vec<[f32; N]>,
    more: [f32; N],
}

impl<const N: usize> Layer<N> {
    fn read(count: usize, from: &mut impl Iterator<Item = f32>) -> Self {
        let mut row = || std::array::from_fn(|_| from.next().expect("the file has them all"));
        Self {
            parts: (0..count).map(|_| row()).collect(),
            more: row(),
        }
    }

    fn sum(&self, heard: &[f32]) -> [f32; N] {
        let mut sum = self.more;
        for (v, parts) in heard.iter().zip(&self.parts) {
            for (s, part) in sum.iter_mut().zip(parts) {
                *s += v * part;
            }
        }
        sum
    }
}

static NET: LazyLock<Net> = LazyLock::new(|| {
    // From the research of 28 Dec 2026, there called `exact-long`. A new one is another land.
    let bytes = include_bytes!("drawn/land.bin");
    assert_eq!(bytes.len(), 4 * 2313);
    let numbers = bytes.as_chunks().0.iter();
    let mut numbers = numbers.map(|b| f32::from_le_bytes(*b));
    Net {
        first: Layer::read(HEARD, &mut numbers),
        second: Layer::read(HIDDEN, &mut numbers),
        last: Layer::read(HIDDEN, &mut numbers),
    }
});

impl Net {
    fn say(&self, heard: &[f32; HEARD]) -> [f32; SAID] {
        let first = self.first.sum(heard).map(|v| v.max(0.0));
        let second = self.second.sum(&first).map(|v| v.max(0.0));
        self.last.sum(&second)
    }
}
