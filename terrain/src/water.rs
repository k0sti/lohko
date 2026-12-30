//! Fresh water on a map, at any height: lakes, and rivers that run down to them or to the sea.
//!
//! The ground makes room for it: in the bed it is always under the water, and on the banks always
//! over it. So the surface can be drawn wherever the ground is lower, and ends nowhere in the air.

use crate::{
    drawn::{Grid, LEVELS, River, cell_of, whole},
    landscape::{boulder, hash, mix, noise, ramp},
};

/// Metres from the bank to where a river no longer changes the land.
const BANK: f64 = 200.0;
/// Metres from the line of a river to where it no longer matters: it leaves the line a little.
pub(crate) const REACH: f64 = BANK + 40.0;
/// Coarser samples show no rivers but those of the sea.
const COARSE: f64 = 64.0;
/// Fresh water is higher than this over the sea, in metres. Lower down is the sea.
const LEAST: f64 = 0.1;
/// Metres that the ground is under the water at least, at the edge of a river.
const UNDER: f64 = 0.3;

/// The surface of the lakes of a map.
#[derive(Debug)]
pub(crate) struct Lakes {
    /// Metres over the sea in each cell of 32 m. None where no lake is.
    pub(crate) cells: Vec<Option<f32>>,
    /// How much of a cell is lake, and how high, for each level of the map.
    levels: [Grid<(f32, f32)>; LEVELS],
}

impl Lakes {
    pub(crate) fn new(wide: usize, cells: Vec<Option<f32>>) -> Self {
        let finest = cells.iter().map(|c| c.map_or((0.0, 0.0), |h| (1.0, h)));
        let mut levels = [(); LEVELS].map(|()| Grid {
            wide: wide as i32,
            cells: Vec::new(),
        });
        levels[LEVELS - 1].cells = finest.collect();
        for level in (1..LEVELS).rev() {
            let of = &levels[level];
            let (wide, deep) = (of.wide / 2, of.cells.len() as i32 / of.wide / 2);
            let cells = (0..deep).flat_map(|z| (0..wide).map(move |x| [x, z]));
            let cells = cells.map(|[x, z]| {
                let four = [[0, 0], [1, 0], [0, 1], [1, 1]];
                let four = four.map(|[i, j]| of.near(2 * x + i, 2 * z + j));
                let share = four.iter().map(|c| c.0).sum::<f32>() / 4.0;
                let most = four
                    .iter()
                    .fold((0.0, 0.0), |a, b| if b.0 > a.0 { *b } else { a });
                (share, most.1)
            });
            let cells = cells.collect();
            levels[level - 1] = Grid { wide, cells };
        }
        Self { cells, levels }
    }

    /// The nearest lake to a place in metres from the corner of the map: how high it is, and how far
    /// inside the place is, from -1 out of its reach over 0 at the shore to 1.
    fn near(&self, inside: [f64; 2], level: usize) -> Option<Shore> {
        let grid = &self.levels[level];
        let deep = grid.cells.len() as i32 / grid.wide;
        let [(x, u), (z, v)] = inside.map(|v| whole(v / cell_of(level) - 0.5));
        let (mut sum, mut most) = (0.0, (0.0, 0.0));
        for (j, down) in even(v).into_iter().enumerate() {
            for (i, across) in even(u).into_iter().enumerate() {
                let (x, z) = (x - 1 + i as i32, z - 1 + j as i32);
                if !(0..grid.wide).contains(&x) || !(0..deep).contains(&z) {
                    continue;
                }
                let (share, height) = grid.near(x, z);
                let part = across * down * f64::from(share);
                sum += part;
                if part > most.0 {
                    most = (part, f64::from(height));
                }
            }
        }
        (sum > 0.0).then_some(Shore {
            height: most.1,
            inside: 2.0 * sum - 1.0,
        })
    }
}

/// How much each of four in a row counts at `t` between the second and the third, for a line with no
/// bends that never leaves what it goes by.
fn even(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [
        s * s * s / 6.0,
        (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0,
        (3.0 * s * s * s - 6.0 * s * s + 4.0) / 6.0,
        t * t * t / 6.0,
    ]
}

/// A straight part of a river: both ends, how high its water is there, and half of the width.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stream {
    ends: [[f64; 2]; 2],
    heights: [f64; 2],
    /// Metres down for each metre along it.
    falls: [f64; 2],
    half: f64,
}

/// How a river lies beside a place.
struct Beside {
    /// Metres from its bank, less than 0 in it.
    far: f64,
    /// How high its line is, and how steep.
    height: f64,
    fall: f64,
}

impl Stream {
    /// The parts of a river that has heights.
    pub(crate) fn of(river: &River) -> impl Iterator<Item = Self> {
        // As they are kept.
        let height = |n: usize| (f64::from(river.heights[n]) * 8.0).round() / 8.0;
        let place = |n: usize| river.line[n].map(f64::from);
        let last = river.line.len().min(river.heights.len()).max(1) - 1;
        // Around each place on the line, so that it changes evenly.
        let fall = move |n: usize| {
            let (from, to) = (n.saturating_sub(1), (n + 1).min(last));
            let long: f64 = (from..to)
                .map(|n| {
                    let [[ax, az], [bx, bz]] = [place(n), place(n + 1)];
                    ((bx - ax) * (bx - ax) + (bz - az) * (bz - az)).sqrt()
                })
                .sum();
            (height(from) - height(to)).max(0.0) / long.max(1.0)
        };
        (0..last).map(move |n| Self {
            ends: [n, n + 1].map(place),
            heights: [n, n + 1].map(height),
            falls: [n, n + 1].map(fall),
            half: f64::from(river.radius),
        })
    }

    fn beside(&self, at: [f64; 2]) -> Beside {
        let [ax, az] = self.ends[0];
        let [dx, dz] = [0, 1].map(|a| self.ends[1][a] - self.ends[0][a]);
        let [x, z] = [at[0] - ax, at[1] - az];
        let t = ((x * dx + z * dz) / (dx * dx + dz * dz).max(1.0)).clamp(0.0, 1.0);
        let [x, z] = [x - t * dx, z - t * dz];
        Beside {
            far: (x * x + z * z).sqrt() - self.half,
            height: mix(self.heights[0], self.heights[1], t),
            fall: mix(self.falls[0], self.falls[1], t),
        }
    }

    /// How white the water is that a high fall lands in, 0 to 1: the higher it is, the further.
    fn foam(&self, at: [f64; 2]) -> f64 {
        let along = [0, 1].map(|a| self.ends[1][a] - self.ends[0][a]);
        let long = (along[0] * along[0] + along[1] * along[1]).sqrt().max(1.0);
        let drop = self.heights[0] - self.heights[1];
        let falls = ramp(drop / long, 0.8, 1.5) * ramp(drop, 2.0, 5.0);
        if falls == 0.0 {
            return 0.0;
        }
        let [x, z] = [0, 1].map(|a| at[a] - self.ends[1][a]);
        let on = (x * along[0] + z * along[1]) / long;
        let aside = (x * along[1] - z * along[0]).abs() / long - self.half;
        let reach = (2.0 + 0.3 * drop).min(12.0);
        // The steps in it may land before its end.
        falls
            * ramp(on, -0.8 * long - 3.0, -0.6 * long - 2.0)
            * (1.0 - ramp(on, 0.0, reach))
            * (1.0 - ramp(aside, 0.0, 3.0))
    }

    pub(crate) fn far(&self, at: [f64; 2]) -> f64 {
        self.beside(at).far
    }
}

/// Waves of chance around a place, about -1 to 1. Those too short for the samples are left out.
struct Chance {
    at: [f64; 2],
    step: f64,
}

impl Chance {
    fn wave(&self, long: f64, seed: u32) -> f64 {
        if long < 2.0 * self.step {
            return 0.0;
        }
        noise(self.at[0] / long, self.at[1] / long, seed)
    }

    /// The place on the map whose river is here. No bank is as straight as a line on a map.
    fn bent(&self) -> [f64; 2] {
        [0, 1].map(|a| {
            let seed = 700 + 10 * a as u32;
            let by = 13.0 * self.wave(95.0, seed)
                + 5.0 * self.wave(34.0, seed + 1)
                + 1.5 * self.wave(9.0, seed + 2);
            self.at[a] + by
        })
    }

    /// Boulders in a bed: how high they are here, in metres.
    fn rocks(&self) -> f64 {
        boulder(self.at, self.step, 4.0, 0.3, 730)
    }
}

/// Metres down from pool to pool.
const DOWN: f64 = 2.5;

/// The water of a river goes down in pools and falls: how high it is where its line is at `height`,
/// never higher, how much of a fall is here, 0 to 1, and how white it is where one has landed. The steeper the line, the shorter the pools.
fn stepped(height: f64, fall: f64) -> (f64, f64, f64) {
    /// Metres on which it is white after a fall.
    const REST: f64 = 3.0;
    // No two falls are as high as each other.
    let level = |n: f64| DOWN * (n + 0.6 * f64::from(hash(n as i32, 0, 740) >> 24 & 255) / 255.0);
    let mut n = (height / DOWN).floor();
    if height < level(n) {
        n -= 1.0;
    }
    let (low, high) = (level(n), level(n + 1.0));
    // Water steeper than this would hang in the air between cells.
    let part = (1.3 * fall).clamp(0.12, 0.9);
    let t = ((height - low) / (high - low) - (1.0 - part)) / part;
    // Evenly to and fro, or the banks would jump.
    let down = ramp(t, 0.0, 0.3) * (1.0 - ramp(t, 0.7, 1.0)) * ramp(fall, 0.004, 0.03);
    let on = -t * part * (high - low) / fall.max(1e-3);
    let foam = ramp(fall / part, 0.4, 0.75) * ramp(on, -0.5, 0.0) * (1.0 - ramp(on, 0.0, REST));
    (mix(low, high, t.clamp(0.0, 1.0)), down, foam)
}

/// A lake beside a place.
#[derive(Clone, Copy, Debug)]
struct Shore {
    height: f64,
    inside: f64,
}

/// The nearest river to a place.
#[derive(Clone, Copy, Debug)]
struct Bank {
    height: f64,
    /// How high the bank is by: that of the water at its edge, and farther away that of the line, so that the
    /// steps of the water don't go on across the land.
    side: f64,
    /// Metres from the bank, less than 0 in the river.
    far: f64,
    half: f64,
    /// How much of a fall is here.
    down: f64,
}

/// The fresh water at a place and beside it.
#[derive(Clone, Copy, Debug)]
pub struct Fresh {
    lake: Option<Shore>,
    river: Option<Bank>,
    /// The land is no higher, for the valleys of all rivers near.
    most: f64,
    /// How white the water is at the foot of a fall, 0 to 1.
    pub(crate) foam: f64,
    /// Between samples, in metres.
    step: f64,
    /// How high boulders are here, if this is in a bed.
    rocks: f64,
    /// Metres that the banks go up for each metre from the water.
    up: f64,
}

impl Fresh {
    /// `inside` is from the corner of the map, `at` from that of the world.
    pub(crate) fn new(
        lakes: Option<&Lakes>,
        streams: &[Stream],
        (inside, at): ([f64; 2], [f64; 2]),
        (level, step): (usize, f64),
    ) -> Self {
        let lake = lakes.and_then(|l| l.near(inside, level));
        let mut fresh = Self {
            lake,
            river: None,
            most: f64::INFINITY,
            foam: 0.0,
            step,
            rocks: 0.0,
            up: 0.1,
        };
        if step > COARSE || streams.is_empty() {
            return fresh;
        }
        let chance = Chance { at, step };
        let bent = chance.bent();
        let wider = 1.0 + 0.55 * chance.wave(61.0, 720) + 0.35 * chance.wave(19.0, 721);
        fresh.up = 0.24 * (1.0 + 0.8 * chance.wave(27.0, 722));
        // Of falls between two places of a line, and of the steps in it.
        let (mut large, mut small) = (0.0_f64, 0.0);
        for stream in streams {
            large = large.max(stream.foam(bent));
            let Beside { far, height, fall } = stream.beside(bent);
            // It opens towards the sea, and is narrow where it falls.
            // Samples that miss some of the pools would show teeth, so from afar the water is as its line.
            let pools = 1.0 - ramp(step * fall, 0.25 * DOWN, 0.5 * DOWN);
            // And a steep stream rushes down over stones more than it stands in pools, or it would be a staircase.
            let pools = pools * (1.0 - 0.7 * ramp(fall, 0.08, 0.25));
            // Near the sea it stands as high as that, so the last pool would end in a wall.
            let pools = pools * ramp(height, 2.0, 7.0);
            let (water, down, foam) = stepped(height, fall);
            let (water, down, foam) = (mix(height, water, pools), down * pools, foam * pools);
            let mouth = 1.0 + 1.5 * (1.0 - ramp(height, 0.0, 9.0));
            let half = (stream.half * wider * mouth * (1.2 - 0.4 * down)).max(1.0);
            let far = far + stream.half - half;
            // Samples would miss a narrow one.
            let more = (0.6 * step - half).max(0.0);
            let (far, half) = (far - more, half + more);
            if far >= BANK {
                continue;
            }
            let side = mix(water, height, ramp(far, 0.0, 9.0));
            let height = water;
            if far > 0.0 {
                let up = 0.1 * far + 0.4 * far * far / (far + 60.0);
                fresh.most = fresh.most.min(side - UNDER + up / (1.0 - far / BANK));
            }
            if fresh.river.is_none_or(|r| far < r.far) {
                fresh.river = Some(Bank {
                    height,
                    side,
                    far,
                    half,
                    down,
                });
                small = foam;
            }
        }
        fresh.foam = large.max(small);
        if fresh.river.is_some_and(|r| r.far < 1.0) {
            fresh.rocks = chance.rocks();
        }
        fresh
    }

    /// The height of the ground with room for the water, and how high the water is here, or would
    /// be if the ground were lower: both in metres over the sea.
    /// `rough` are bumps in metres for the sides of a valley.
    pub(crate) fn shape(&self, mut h: f64, rough: f64) -> (f64, Option<f64>) {
        /// Metres that the shore may be off for each part of the way to a lake.
        const LOOSE: f64 = 10.0;
        let mut water = None;
        let (mut inside, mut most, mut river) = (-1.0, self.most, self.river);
        if let Some(lake) = &self.lake {
            inside = lake.inside;
            let bed = h.min(lake.height + LOOSE * (0.2 - inside));
            h = mix(h, bed, ramp(inside, -0.3, 0.0));
            let dam = lake.height + (LOOSE * (-0.2 - inside)).min(0.3);
            let here = ramp(inside, -1.0, -0.6) * (1.0 - ramp(inside, 0.0, 0.3));
            h = mix(h, h.max(dam), here);
            // A river comes in and goes out as high as the lake is.
            if let Some(river) = &mut river {
                let high = mix(river.height, lake.height, ramp(inside, -1.0, -0.2));
                most += high - river.height;
                river.side += high - river.height;
                river.height = high;
            }
        }
        // Where the land is under the sea, so is the river.
        if let Some(river) = &mut river {
            let share = ramp(h, -0.5, 1.5);
            river.height = mix(river.height.min(0.0), river.height, share);
            river.side = mix(river.side.min(0.0), river.side, share);
        }
        if let Some(river) = &river {
            // Its bed ends as high as the sea, and goes on under it.
            let out = river.height - LEAST;
            // So wide its banks are over the water for sure.
            let wide = 8.0 + 2.0 * self.step;
            let far = river.far;
            if far <= 0.0 {
                let t = (1.0 + far / river.half).max(0.0);
                // Shallow where it falls, and a pool below.
                let deep = (0.6 + 0.18 * river.half).min(8.0) * (1.0 - 0.55 * river.down);
                let deep = deep * ramp(out.abs(), 0.0, 3.0);
                let bed = river.height - UNDER * ramp(out, 0.0, 1.0) - deep * (1.0 - t * t);
                h = if inside > -0.6 || out <= 0.0 {
                    h.min(bed)
                } else {
                    bed
                };
            } else {
                h = h.min(most + rough * ramp(far, wide, 6.0 * wide));
                let dam = river.side - UNDER + (self.up * far).min(0.7);
                // The sea needs no banks, and they would be a bar in it.
                let here = (1.0 - ramp(far, wide, 3.0 * wide)) * ramp(river.height, 0.0, LEAST);
                h = mix(h, h.max(dam), here * (1.0 - ramp(inside, -0.2, 0.2)));
            }
            // Boulders lie at its sides more than in the middle, and none in a lake or the sea.
            if far < 1.0 && inside < -0.6 && river.height > 1.0 {
                h += self.rocks * ramp(far, -1.2 * river.half, -0.2 * river.half);
            }
            if far < wide {
                water = Some(river.height);
            }
        }
        if let Some(lake) = &self.lake {
            // The valley of a river that leaves it is lower, and dry.
            let dry = inside < -0.2 && h < lake.height;
            if water.is_none() && inside > -0.6 && !dry {
                water = Some(lake.height);
            }
        }
        let water = water.filter(|w| *w > LEAST);
        // Under the sea would be the sea's own water.
        (if water.is_some() { h.max(0.05) } else { h }, water)
    }
}

/// What the bed and the banks of fresh water are made of. These are colours of the palette that all apps have,
/// `app/src/palette.toml`, and a test there compares them.
pub mod bed {
    pub const MUD: [u8; 3] = [0x5f, 0x4a, 0x38];
    pub const SAND: [u8; 3] = [0xdc, 0xc8, 0x8d];
    pub const GRAVEL: [u8; 3] = [0x8f, 0x8c, 0x86];
    pub const PEBBLES: [u8; 3] = [0xb1, 0xaf, 0xaa];
    pub const STONE: [u8; 3] = [0x8b, 0x8f, 0x96];
    pub const WET_STONE: [u8; 3] = [0x6b, 0x6e, 0x75];
    /// With their names there.
    pub const NAMES: [(&str, [u8; 3]); 6] = [
        ("mud-brown", MUD),
        ("sand-yellow", SAND),
        ("gravel-grey", GRAVEL),
        ("gravel-grey-light", PEBBLES),
        ("stone-grey", STONE),
        ("stone-grey-dark", WET_STONE),
    ];
}
