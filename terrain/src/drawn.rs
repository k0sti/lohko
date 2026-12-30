//! Land from a map: a small learned function makes hills, valleys and shores that follow what
//! somebody drew. It knows the map in cells of 512 m, and says for each cell of 256 m, then
//! 128, 64 and 32 m, how much higher or lower it is than the one that holds it. All levels use
//! the same 2,313 numbers, which were taught with Lohko's own land.
//!
//! A map can also have heights of its own in cells of 32 m, of real land or made elsewhere. Then the
//! function says nothing there ([`Map::with_own_heights`]).
//!
//! It only adds, multiplies and divides, so that every computer makes the same land. A cell
//! depends on its place, the seed and the map alone, not on where one began.

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, LazyLock, RwLock},
};

use crate::{
    landscape::{hash, noise, ramp},
    packed::{Reader, Whole, Writer, pack, unpack},
    plan::{Built, Drawn},
    real::Real,
    water::{Fresh, Lakes, REACH, Stream},
};

/// Metres across a cell of a [`Map`], and of the finest level that the function makes.
pub const CELL: i32 = 32;
/// The one of the map, of 512 m, and those that the function makes.
pub(crate) const LEVELS: usize = 5;
/// Over how many metres beyond its border a map goes over into what is around it, if nobody
/// says so.
const EDGE: u32 = 1024;
/// The same for a map with heights of its own, which may end high in mountains.
const OWN_EDGE: u32 = 8192;
/// Metres from the bank of a river to where its valley ends.
const VALLEY: f64 = 2000.0;
/// How wide the parts are that know which rivers are near.
const PART: i32 = 512;

/// Why the land is as it is at a place. Shares are from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cause {
    /// Metres over the sea. Only the mean over 512 m counts, but for [`Map::with_own_heights`].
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

    /// As they are written: all in their order here.
    pub fn numbers(self) -> [f32; Self::COUNT] {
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
pub(crate) struct Grid<T> {
    pub(crate) wide: i32,
    pub(crate) cells: Vec<T>,
}

impl<T> Grid<T> {
    fn none() -> Self {
        Self {
            wide: 1,
            cells: Vec::new(),
        }
    }

    /// What is nearest to a place, which may be outside.
    fn at(&self, x: i32, z: i32) -> &T {
        let deep = self.cells.len() as i32 / self.wide;
        &self.cells[(z.clamp(0, deep - 1) * self.wide + x.clamp(0, self.wide - 1)) as usize]
    }
}

impl<T: Copy> Grid<T> {
    /// What is nearest to a place, which may be outside.
    pub(crate) fn near(&self, x: i32, z: i32) -> T {
        *self.at(x, z)
    }
}

/// What a place on a map is like.
pub struct Place {
    /// How much the map says here: as much as [`Map::with_shares`] has, and less at its edge.
    pub share: f64,
    /// Metres over the sea.
    pub height: f64,
    /// Metres of climb for each metre.
    pub steep: f64,
    /// The land is no higher, for a river and its valley.
    pub most: f64,
    /// Lakes, and rivers that aren't of the sea.
    pub fresh: Option<Fresh>,
    pub cause: Cause,
    /// The map has heights of its own, and nothing smaller than they are.
    pub own: bool,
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

/// A river on a map. Without heights it lies at that of the sea, so in high land it has a deep
/// valley.
#[derive(Clone, Debug, Default)]
pub struct River {
    /// Half of its width, in metres.
    pub radius: i32,
    /// Places in metres from the corner of the world.
    pub line: Vec<[i32; 2]>,
    /// Metres of its water over the sea at each of them, never up along the line, or none at all. Only
    /// for a map with [`Map::with_own_heights`].
    pub heights: Vec<f32>,
}

/// A straight part of a river: both ends, and half of the width.
type Reach = ([[f64; 2]; 2], f64);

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
    rivers: Vec<River>,
    /// Those near each part of the map and of its edge.
    reaches: Grid<Vec<Reach>>,
    /// The same of those with heights.
    streams: Grid<Vec<Stream>>,
    lakes: Option<Lakes>,
    /// In metres.
    edge: u32,
    /// How much it says in each cell of [`CELL`]. All of it, if there are none.
    shares: Option<Grid<f32>>,
    /// The land is as high as the cells say, and not only in the mean.
    own: Option<Packed>,
    /// Nothing but sea is around it, and nature may have towns on it.
    alone: bool,
    /// Land as it is somewhere on Earth, instead of all of this.
    real: Option<Arc<Real>>,
}

/// The cells of a map in few bytes.
#[derive(Debug)]
struct Packed {
    /// Between the heights that there can be, in parts of a metre.
    step: i32,
    bytes: Vec<u8>,
}

/// Heights are kept in so many parts of a metre, and other numbers of a [`Cause`] in so many of 1.
const PARTS: [f32; 2] = [8.0, 256.0];
/// Metres over or under the sea.
const HIGHEST: f32 = 100_000.0;
/// Cells in a packed map: 64 km by 64 km.
const MOST_CELLS: usize = 1 << 22;

impl Packed {
    fn new(grid: &Grid<Cause>, step: i32) -> Option<Self> {
        let numbers = || grid.cells.iter().map(|c| c.numbers());
        let fits = numbers().all(|[height, rest @ ..]| {
            height.abs() <= HIGHEST && rest.iter().all(|v| v.abs() <= 100.0)
        });
        if !fits || grid.cells.len() > MOST_CELLS {
            return None;
        }
        let mut to = Writer::new();
        for k in 0..Cause::COUNT {
            let (parts, step) = Self::of(k, step);
            let cells = numbers().map(|n| (n[k] * parts).round() as i32).collect();
            let wide = grid.wide as usize;
            pack(&Whole { wide, cells }, step, &mut to);
        }
        let bytes = to.done();
        Some(Self { step, bytes })
    }

    fn cells(&self, wide: usize, deep: usize) -> Option<Vec<Cause>> {
        let mut from = Reader::new(&self.bytes);
        let mut all = vec![[0.0; Cause::COUNT]; wide * deep];
        for k in 0..Cause::COUNT {
            let (parts, step) = Self::of(k, self.step);
            let one = unpack(wide, deep, step, &mut from)?;
            for (numbers, v) in all.iter_mut().zip(one.cells) {
                numbers[k] = v as f32 / parts;
            }
        }
        from.ended()
            .then(|| all.into_iter().map(Cause::of).collect())
    }

    fn of(k: usize, step: i32) -> (f32, i32) {
        if k == 0 {
            (PARTS[0], step)
        } else {
            (PARTS[1], 1)
        }
    }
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
        Some(Self {
            corner: corner.map(|v| v / CELL),
            seed,
            strength,
            levels: all_levels(wide, cells),
            made: RwLock::default(),
            towns: Vec::new(),
            rivers: Vec::new(),
            reaches: Grid::none(),
            streams: Grid::none(),
            lakes: None,
            edge: EDGE,
            shares: None,
            own: None,
            alone: false,
            real: None,
        })
    }

    /// The land is as high as its cells say, each of them, and the learned function adds nothing:
    /// for real land, or land made elsewhere. Beyond its border it goes on as in a mirror, and goes
    /// over into what is around it within 8 km, or as [`Self::with_edge`] says after this. No height is off by more than `off` metres, and
    /// [`Self::write`] takes the fewer bytes the larger that is. `None` if a number is too large
    /// for land, or there are more than 4,194,304 cells.
    pub fn with_own_heights(self, off: f32) -> Option<Self> {
        let finest = &self.levels[LEVELS - 1];
        let step = (2.0 * PARTS[0] * off).clamp(1.0, 65_536.0) as i32;
        let own = Packed::new(finest, step)?;
        Some(self.with_packed(own)?.with_edge(OWN_EDGE))
    }

    /// With the cells that are in it, instead of those it had.
    fn with_packed(self, own: Packed) -> Option<Self> {
        let Grid { wide, cells } = &self.levels[LEVELS - 1];
        let wide = *wide as usize;
        let cells = own.cells(wide, cells.len() / wide)?;
        Some(Self {
            levels: all_levels(wide, cells),
            made: RwLock::default(),
            own: Some(own),
            ..self
        })
    }

    /// How much it says in each of its cells, from 0 to 1. Where that is 0 the land is as the seed
    /// has it, and between it is some of both. `None` if there aren't as many as cells.
    pub fn with_shares(self, shares: Vec<f32>) -> Option<Self> {
        let Grid { wide, cells } = &self.levels[LEVELS - 1];
        let fits = shares.len() == cells.len() && shares.iter().all(|v| (0.0..=1.0).contains(v));
        let shares = fits.then_some(Grid {
            wide: *wide,
            cells: shares,
        });
        Some(Self {
            shares: Some(shares?),
            ..self
        })
    }

    /// Does it have [`Self::with_shares`]?
    pub(crate) fn says_parts(&self) -> bool {
        self.shares.is_some()
    }

    /// The share of the cells at a place, going evenly from one to the next.
    fn said(&self, inside: [f64; 2]) -> f64 {
        let Some(shares) = &self.shares else {
            return 1.0;
        };
        let [(x, u), (z, v)] = inside.map(|v| whole(v / f64::from(CELL) - 0.5));
        let of = |i, j| f64::from(shares.near(x + i, z + j));
        let [near, far] = [0, 1].map(|j| of(0, j) * (1.0 - u) + of(1, j) * u);
        near * (1.0 - v) + far * v
    }

    /// With towns on it, instead of those it had.
    pub fn with_towns(self, towns: Vec<Town>) -> Self {
        Self { towns, ..self }
    }

    /// Beyond its border a map goes on as it is there (or as in a mirror, with heights of its own), and goes over into the land around it within
    /// so many metres, not in a straight line. At least 512.
    pub fn with_edge(self, metres: u32) -> Self {
        let rivers = self.rivers.clone();
        let edge = metres.clamp(512, 1 << 17);
        Self { edge, ..self }.with_rivers(rivers)
    }

    /// With nothing but sea around it, and with the towns that nature has there: for land that was
    /// made and not drawn.
    pub fn alone(self) -> Self {
        Self {
            alone: true,
            ..self
        }
    }

    fn alone_if(self, alone: bool) -> Self {
        Self { alone, ..self }
    }

    pub(crate) fn is_alone(&self) -> bool {
        self.alone
    }

    /// With rivers on it, instead of those it had.
    pub fn with_rivers(self, rivers: Vec<River>) -> Self {
        let (high, low): (Vec<_>, Vec<_>) = rivers.iter().partition(|r| !r.heights.is_empty());
        let all: Vec<Reach> = low
            .iter()
            .flat_map(|r| {
                let ends = r.line.windows(2);
                ends.map(|e| ([e[0], e[1]].map(|p| p.map(f64::from)), f64::from(r.radius)))
            })
            .collect();
        let streams: Vec<Stream> = high.into_iter().flat_map(Stream::of).collect();
        Self {
            reaches: self.by_part(&all, VALLEY, beside),
            streams: self.by_part(&streams, REACH, |s, at| s.far(at)),
            rivers,
            ..self
        }
    }

    /// With lakes, for a map with [`Self::with_own_heights`]: how high the water is in each of its
    /// cells, in metres over the sea, or None. The land in them is to be lower. `None` if there aren't as many
    /// as cells, or the map has no heights of its own.
    pub fn with_lakes(self, lakes: Vec<Option<f32>>) -> Option<Self> {
        let Grid { wide, cells } = &self.levels[LEVELS - 1];
        let known = |h: &f32| (0.0..=HIGHEST).contains(h);
        let fits = lakes.len() == cells.len() && lakes.iter().flatten().all(known);
        if !fits || self.own.is_none() {
            return None;
        }
        // As they are kept.
        let round = |h: f32| (h * PARTS[0]).round() / PARTS[0];
        let lakes = lakes.into_iter().map(|h| h.map(round)).collect();
        let lakes = Some(Lakes::new(*wide as usize, lakes));
        Some(Self { lakes, ..self })
    }

    /// Parts of rivers that may be the nearest to a place in each part of the map and its edge, if they are
    /// nearer than `most`.
    fn by_part<T: Copy>(
        &self,
        all: &[T],
        most: f64,
        beside: impl Fn(&T, [f64; 2]) -> f64,
    ) -> Grid<Vec<T>> {
        if all.is_empty() {
            return Grid::none();
        }
        let more = self.edge_parts();
        let [wide, deep] = self.sides().map(|v| v as i32 / PART + 2 * more);
        let half = f64::from(PART) / 2.0;
        // From the middle of a part to its corner.
        let corner = half * 1.42;
        let near = |i: i32, j: i32| {
            let at = [i, j];
            let at =
                [0, 1].map(|a| f64::from(self.corner[a] * CELL + (at[a] - more) * PART) + half);
            let far: Vec<f64> = all.iter().map(|r| beside(r, at)).collect();
            let least = far.iter().copied().fold(most, f64::min);
            let some = all.iter().zip(far);
            let some = some.filter(|(_, f)| f - corner <= least + corner);
            some.map(|(r, _)| *r).collect()
        };
        Grid {
            wide,
            cells: (0..deep)
                .flat_map(|j| (0..wide).map(move |i| [i, j]))
                .map(|[i, j]| near(i, j))
                .collect(),
        }
    }

    /// Those in the part with a place in metres.
    fn part_at<'a, T>(&self, parts: &'a Grid<Vec<T>>, at: [f64; 2]) -> &'a [T] {
        if parts.cells.is_empty() {
            return &[];
        }
        let [x, z] = [0, 1].map(|a| {
            let low = f64::from(self.corner[a] * CELL);
            whole((at[a] - low) / f64::from(PART)).0 + self.edge_parts()
        });
        parts.at(x, z)
    }

    fn edge_parts(&self) -> i32 {
        self.edge.div_ceil(PART as u32) as i32
    }

    /// How high the land can be for a river and its valley.
    fn most(&self, x: f64, z: f64, step: f64) -> f64 {
        /// Coarser samples would show a river as scattered ponds.
        const COARSE: f64 = 128.0;
        let reaches = self.part_at(&self.reaches, [x, z]);
        let more = |r: &Reach| (0.6 * step - r.1).max(0.0);
        let near = reaches.iter().map(|r| (beside(r, [x, z]) - more(r), r.1));
        let Some((far, half)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return f64::INFINITY;
        };
        if far >= VALLEY {
            return f64::INFINITY;
        }
        if far <= 0.0 {
            let deep = (2.0 + 0.15 * half).min(11.0);
            let t = (1.0 + far / half).max(0.0);
            let bed = -0.3 - deep * (1.0 - t * t);
            return if step > COARSE { 1.0 } else { bed };
        }
        let up = 0.1 * far + 0.4 * far * far / (far + 60.0);
        let most = up / (1.0 - far / VALLEY) - 0.3;
        if step > COARSE { most.max(1.0) } else { most }
    }

    /// One that is a real place, which has a format of its own.
    fn of_real(real: Real) -> Option<Self> {
        let nothing = vec![Cause::of([0.0; Cause::COUNT]); 256];
        Some(Self {
            corner: real.corner().map(|v| v / CELL),
            real: Some(real.into()),
            ..Self::new([0; 2], 16, nothing, 0, 0.0)?
        })
    }

    /// The place on Earth that it is, if it is one.
    pub fn real(&self) -> Option<&Arc<Real>> {
        self.real.as_ref()
    }

    /// Read what [`Self::write`] wrote.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(crate::real::MAGIC) {
            return Self::of_real(Real::read(bytes)?);
        }
        let magic = [MAGIC, SHARED, PACKED, WATERED]
            .into_iter()
            .find(|m| bytes.starts_with(m))?;
        let mut rest = &bytes[magic.len()..];
        let mut next = || {
            let (number, more) = rest.split_first_chunk()?;
            rest = more;
            Some(u32::from_le_bytes(*number))
        };
        let place = |v: u32| i32::try_from(v).ok();
        let corner = [place(next()?)?, place(next()?)?];
        let (wide, seed, strength) = (next()? as usize, next()?, f32::from_bits(next()?));
        let edge = next()?;
        let (alone, edge) = (edge & ALONE != 0, edge & !ALONE);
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
        let mut rivers = Vec::new();
        for _ in 0..next()? {
            let radius = place(next()?)?;
            let (mut line, mut heights) = (Vec::new(), Vec::new());
            for _ in 0..next()? {
                line.push([place(next()?)?, place(next()?)?]);
                if magic == WATERED {
                    let height = Some(next()?).filter(|h| *h != OF_SEA);
                    heights.extend(height.map(|h| h as f32 / PARTS[0]));
                }
            }
            let known = heights.is_empty()
                || heights.len() == line.len() && heights.iter().all(|h| *h <= HIGHEST);
            if !(1..=1000).contains(&radius) || line.len() < 2 || !known {
                return None;
            }
            rivers.push(River {
                radius,
                line,
                heights,
            });
        }
        let (map, shares);
        let mut lakes = None;
        if magic == PACKED || magic == WATERED {
            let (deep, step, long) = (next()? as usize, next()?, next()? as usize);
            let wet = if magic == WATERED {
                next()? as usize
            } else {
                0
            };
            let (land, more) = rest.split_at_checked(long)?;
            let (wet, more) = more.split_at_checked(wet)?;
            let count = wide.checked_mul(deep).filter(|c| *c <= MOST_CELLS)?;
            let step = place(step)?;
            if step == 0 && magic == WATERED {
                // Of someone who can't pack.
                let numbers = |bytes: &[u8]| {
                    let (all, rest) = bytes.as_chunks();
                    let all: Vec<f32> = all.iter().map(|n| f32::from_le_bytes(*n)).collect();
                    rest.is_empty().then_some(all)
                };
                let cells = numbers(land)?;
                let (cells, []) = cells.as_chunks() else {
                    return None;
                };
                let cells = cells.iter().map(|c| Cause::of(*c)).collect();
                let mut map = Self::new(corner, wide, cells, seed, f64::from(strength))?
                    .with_own_heights(0.1)?
                    .alone_if(alone)
                    .with_towns(towns)
                    .with_edge(edge)
                    .with_rivers(rivers);
                if !wet.is_empty() {
                    let lakes = numbers(wet)?.into_iter();
                    map = map.with_lakes(lakes.map(|h| (h > 0.0).then_some(h)).collect())?;
                }
                return if more.is_empty() {
                    Some(map)
                } else {
                    map.with_shares(numbers(more)?)
                };
            }
            if !(1..=65_536).contains(&step) {
                return None;
            }
            let plain = vec![Cause::default(); count];
            map =
                Self::new(corner, wide, plain, seed, f64::from(strength))?.with_packed(Packed {
                    step,
                    bytes: land.to_vec(),
                })?;
            let whole = |bytes: &[u8]| {
                let mut from = Reader::new(bytes);
                unpack(wide, deep, 1, &mut from).filter(|_| from.ended())
            };
            if !wet.is_empty() {
                let all = whole(wet)?.cells.into_iter();
                let height = |v: i32| (v > 0).then(|| (v - 1) as f32 / PARTS[0]);
                lakes = Some(all.map(height).collect());
            }
            shares = if more.is_empty() {
                None
            } else {
                let all = whole(more)?.cells;
                Some(all.iter().map(|v| *v as f32 / PARTS[1]).collect())
            };
        } else {
            let (numbers, []) = rest.as_chunks() else {
                return None;
            };
            let numbers = numbers.iter().map(|n| f32::from_le_bytes(*n));
            let mut rest: Vec<f32> = numbers.collect();
            // The shares come after the cells.
            let cells = rest.len() / (Cause::COUNT + 1) * Cause::COUNT;
            shares = (magic == SHARED).then(|| rest.split_off(cells));
            let (cells, []) = rest.as_chunks() else {
                return None;
            };
            let cells = cells.iter().map(|c| Cause::of(*c)).collect();
            map = Self::new(corner, wide, cells, seed, f64::from(strength))?;
        }
        let mut map = map
            .alone_if(alone)
            .with_towns(towns)
            .with_edge(edge)
            .with_rivers(rivers);
        if let Some(lakes) = lakes {
            map = map.with_lakes(lakes)?;
        }
        match shares {
            Some(shares) => map.with_shares(shares),
            None => Some(map),
        }
    }

    /// All in numbers of four bytes, the low one first: the corner in metres, the width, the seed,
    /// the strength and the edge, whose highest bit is set if nothing but sea is around it
    /// ([`Self::alone`]); how many towns there are, and for each its middle, its radius, and the
    /// low corner, cell, width and count of its plan with share and height of each cell; how
    /// many rivers, and for each its radius and its places; then the cells of the land, and in
    /// `lohko-land/3` the share of each.
    ///
    /// With heights of its own it is `lohko-land/4`. After the rivers come how many rows of cells
    /// there are, the step between heights in 1/8 m, and in how many bytes the cells are packed; then
    /// those bytes, and the shares packed likewise, if it has them (`packed.rs`).
    ///
    /// With fresh water, too, it is `lohko-land/5`. Each place of a river then has a third number: how high
    /// its water is, in 1/8 m, or 0xFFFFFFFF for a river of the sea. After the count of the packed
    /// bytes of the land comes that of the lakes, and those are between the land and the shares: 0 where no lake
    /// is, or 1 more than its height in 1/8 m.
    ///
    /// [`Self::read`] also takes `lohko-land/5` with nothing packed: the step is 0 then, and the cells are as in
    /// `lohko-land/2`, the lakes a number for each cell with their height or 0, and the shares likewise.
    pub fn write(&self) -> Vec<u8> {
        if let Some(real) = &self.real {
            return real.write();
        }
        let finest = &self.levels[LEVELS - 1];
        let [x, z] = self.corner.map(|v| (v * CELL) as u32);
        let strength = (self.strength as f32).to_bits();
        let count = self.towns.len() as u32;
        let mut numbers = vec![
            x,
            z,
            finest.wide as u32,
            self.seed,
            strength,
            self.edge | if self.alone { ALONE } else { 0 },
            count,
        ];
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
        numbers.push(self.rivers.len() as u32);
        let high = self.rivers.iter().any(|r| !r.heights.is_empty());
        let watered = self.own.is_some() && (high || self.lakes.is_some());
        for River {
            radius,
            line,
            heights,
        } in &self.rivers
        {
            numbers.extend([*radius as u32, line.len() as u32]);
            for (n, at) in line.iter().enumerate() {
                numbers.extend(at.map(|v| v as u32));
                if watered {
                    let height = heights.get(n).map(|h| (h * PARTS[0]).round() as u32);
                    numbers.push(height.unwrap_or(OF_SEA));
                }
            }
        }
        if let Some(Packed { step, bytes: land }) = &self.own {
            let deep = finest.cells.len() as u32 / finest.wide as u32;
            numbers.extend([deep, *step as u32, land.len() as u32]);
            let packed = |cells: Vec<i32>| {
                let wide = finest.wide as usize;
                let mut to = Writer::new();
                pack(&Whole { wide, cells }, 1, &mut to);
                to.done()
            };
            let lakes = self.lakes.as_ref().map_or(Vec::new(), |lakes| {
                let whole = |h: &Option<f32>| h.map_or(0, |h| 1 + (h * PARTS[0]).round() as i32);
                packed(lakes.cells.iter().map(whole).collect())
            });
            if watered {
                numbers.push(lakes.len() as u32);
            }
            let mut bytes = if watered { WATERED } else { PACKED }.to_vec();
            bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
            bytes.extend(land);
            bytes.extend(lakes);
            if let Some(Grid { cells, .. }) = &self.shares {
                let whole = cells.iter().map(|v| (v * PARTS[1]).round() as i32);
                bytes.extend(packed(whole.collect()));
            }
            return bytes;
        }
        let land = finest.cells.iter().flat_map(|c| c.numbers());
        numbers.extend(land.map(f32::to_bits));
        let shares = self.shares.iter().flat_map(|s| &s.cells);
        numbers.extend(shares.map(|v| v.to_bits()));
        let magic = if self.shares.is_some() { SHARED } else { MAGIC };
        let mut bytes = magic.to_vec();
        bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
        bytes
    }

    /// Its cells of [`CELL`], a row for each step to larger Z.
    pub fn cells(&self) -> &[Cause] {
        &self.levels[LEVELS - 1].cells
    }

    pub(crate) fn has_own_heights(&self) -> bool {
        self.own.is_some()
    }

    pub fn rivers(&self) -> &[River] {
        &self.rivers
    }

    /// Its low corner, in metres from that of the world.
    pub fn corner(&self) -> [i32; 2] {
        self.corner.map(|v| v * CELL)
    }

    /// Its middle, in metres.
    pub fn middle(&self) -> [f64; 2] {
        let sides = self.sides();
        [0, 1].map(|a| f64::from(self.corner[a] * CELL) + sides[a] / 2.0)
    }

    /// In metres.
    pub fn sides(&self) -> [f64; 2] {
        if let Some(real) = &self.real {
            return real.sizes();
        }
        let Grid { wide, cells } = &self.levels[LEVELS - 1];
        [*wide, cells.len() as i32 / wide].map(|v| f64::from(v * CELL))
    }

    /// Does it, or where it goes over into what is around it, come so near to a place, in metres?
    pub fn meets(&self, place: [i32; 2], reach: i32) -> bool {
        let sides = self.sides();
        let more = f64::from(reach) + f64::from(self.edge);
        (0..2).all(|a| {
            let inside = f64::from(place[a] - self.corner[a] * CELL);
            inside > -more && inside < sides[a] + more
        }) && self.says_near(place, reach)
    }

    /// Does any cell within `reach` of a place say something?
    fn says_near(&self, place: [i32; 2], reach: i32) -> bool {
        let Some(shares) = &self.shares else {
            return true;
        };
        let [xs, zs] = [0, 1].map(|a| {
            let at = place[a] - self.corner[a] * CELL;
            (at - reach).div_euclid(CELL) - 1..(at + reach).div_euclid(CELL) + 2
        });
        zs.into_iter()
            .any(|z| xs.clone().any(|x| shares.near(x, z) > 0.0))
    }

    /// What it says about a place in metres, for samples `step` metres apart. None outside.
    pub fn place(&self, x: f64, z: f64, step: f64) -> Option<Place> {
        let sides = self.sides();
        let from = [x, z];
        let inside = [0, 1].map(|a| from[a] - f64::from(self.corner[a] * CELL));
        let out = [0, 1].map(|a| (-inside[a]).max(inside[a] - sides[a]).max(0.0));
        let edge = f64::from(self.edge);
        let out = (out[0] * out[0] + out[1] * out[1]).sqrt() / edge;
        if out >= 1.0 {
            return None;
        }
        let said = self.said(inside);
        if said <= 0.0 {
            return None;
        }
        let share = if out > 0.0 {
            let wave = |by: f64, seed: u32| {
                noise(x * by / edge, z * by / edge, self.seed.wrapping_add(seed))
            };
            let far: f64 = 0.5 + 0.7 * wave(2.0, 7000) + 0.3 * wave(6.0, 7001);
            let far = far.clamp(0.0, 1.0);
            if self.own.is_some() {
                1.0 - ramp(out * (1.0 + 0.5 * far), 0.0, 1.0)
            } else {
                1.0 - ramp(out * (1.0 + 1.5 * far), 0.5, 1.0)
            }
        } else {
            1.0
        };
        let level = (1..LEVELS).rev().find(|l| cell_of(*l) >= step).unwrap_or(0);
        let (height, steep) = self.height(level, x, z);
        Some(Place {
            share: share * said,
            height,
            steep,
            most: self.most(x, z, step),
            fresh: self.fresh(inside, [x, z], (level, step)),
            cause: self.cause(inside, level),
            own: self.own.is_some(),
        })
    }

    /// Fresh water, which is only within the border.
    fn fresh(&self, inside: [f64; 2], at: [f64; 2], by: (usize, f64)) -> Option<Fresh> {
        let sides = self.sides();
        if self.lakes.is_none() && self.streams.cells.is_empty()
            || (0..2).any(|a| inside[a] < 0.0 || inside[a] > sides[a])
        {
            return None;
        }
        let streams = self.part_at(&self.streams, at);
        Some(Fresh::new(self.lakes.as_ref(), streams, (inside, at), by))
    }

    /// A cell of a level, which may be beyond the border.
    fn cell(&self, grid: &Grid<Cause>, x: i32, z: i32) -> Cause {
        if self.own.is_none() {
            return grid.near(x, z);
        }
        let mirrored = |v: i32, count: i32| {
            let v = v.rem_euclid(2 * count);
            v.min(2 * count - 1 - v)
        };
        let deep = grid.cells.len() as i32 / grid.wide;
        grid.near(mirrored(x, grid.wide), mirrored(z, deep))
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
            for (s, n) in sum.iter_mut().zip(self.cell(grid, x + i, z + j).numbers()) {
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
        let grid = &self.levels[level];
        let cause = |x: i32, z: i32| self.cell(grid, x - corner[0], z - corner[1]);
        if level == 0 || self.own.is_some() {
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

const MAGIC: &[u8] = b"lohko-land/2\n";
/// With how much the map says in each cell.
const SHARED: &[u8] = b"lohko-land/3\n";
/// With heights of its own.
const PACKED: &[u8] = b"lohko-land/4\n";
/// With heights of its own and fresh water.
const WATERED: &[u8] = b"lohko-land/5\n";
/// Set in the edge of a map that is [`Map::alone`]. No edge is so wide.
const ALONE: u32 = 1 << 31;
/// Instead of a height, for a river that is of the sea.
const OF_SEA: u32 = u32::MAX;

pub(crate) fn cell_of(level: usize) -> f64 {
    f64::from(CELL << (LEVELS - 1 - level))
}

/// Cells of 512 m to those of [`CELL`], which are given.
fn all_levels(wide: usize, cells: Vec<Cause>) -> [Grid<Cause>; LEVELS] {
    let wide = wide as i32;
    let mut levels = [(); LEVELS].map(|()| Grid {
        wide,
        cells: Vec::new(),
    });
    levels[LEVELS - 1].cells = cells;
    for level in (1..LEVELS).rev() {
        levels[level - 1] = halved(&levels[level]);
    }
    levels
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

/// Metres from the bank of a straight part of a river, less than 0 in it.
fn beside((ends, half): &Reach, at: [f64; 2]) -> f64 {
    let [ax, az] = ends[0];
    let [dx, dz] = [0, 1].map(|a| ends[1][a] - ends[0][a]);
    let [x, z] = [at[0] - ax, at[1] - az];
    let long = (dx * dx + dz * dz).max(1.0);
    let t = ((x * dx + z * dz) / long).clamp(0.0, 1.0);
    let [x, z] = [x - t * dx, z - t * dz];
    (x * x + z * z).sqrt() - half
}

/// The whole number at or under one, and what is left.
pub(crate) fn whole(v: f64) -> (i32, f64) {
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

    /// Browsers have done four at once since 2023, which gives the same bits. Those that don't can't
    /// open a page with it at all.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    fn sum(&self, heard: &[f32]) -> [f32; N] {
        let mut sum = self.more;
        for (v, parts) in heard.iter().zip(&self.parts) {
            // About half of what a layer hears from another.
            if *v == 0.0 {
                continue;
            }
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
