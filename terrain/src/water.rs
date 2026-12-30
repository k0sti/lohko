//! Fresh water on a map, at any height: lakes, and rivers that run down to them or to the sea.
//!
//! The ground makes room for it: in the bed it is always under the water, and on the banks always
//! over it. So the surface can be drawn wherever the ground is lower, and ends nowhere in the air.

use crate::{
    drawn::{Grid, LEVELS, River, cell_of, whole},
    landscape::{mix, ramp},
};

/// Metres from the bank to where a river no longer changes the land.
pub(crate) const BANK: f64 = 200.0;
/// Coarser samples show no rivers but those of the sea.
const COARSE: f64 = 64.0;
/// Fresh water is higher than this over the sea, in metres. Lower down is the sea.
const LEAST: f64 = 0.3;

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
    half: f64,
}

impl Stream {
    /// The parts of a river that has heights.
    pub(crate) fn of(river: &River) -> impl Iterator<Item = Self> {
        let ends = river.line.windows(2).zip(river.heights.windows(2));
        ends.map(|(ends, heights)| Self {
            ends: [ends[0], ends[1]].map(|p| p.map(f64::from)),
            // As they are kept.
            heights: [heights[0], heights[1]].map(|h| (f64::from(h) * 8.0).round() / 8.0),
            half: f64::from(river.radius),
        })
    }

    /// Metres from its bank, less than 0 in it, and how high its water is there.
    fn beside(&self, at: [f64; 2]) -> (f64, f64) {
        let [ax, az] = self.ends[0];
        let [dx, dz] = [0, 1].map(|a| self.ends[1][a] - self.ends[0][a]);
        let [x, z] = [at[0] - ax, at[1] - az];
        let t = ((x * dx + z * dz) / (dx * dx + dz * dz).max(1.0)).clamp(0.0, 1.0);
        let [x, z] = [x - t * dx, z - t * dz];
        let far = (x * x + z * z).sqrt() - self.half;
        (far, mix(self.heights[0], self.heights[1], t))
    }

    /// How white the water is that a fall lands in, 0 to 1: the higher and steeper it is, the further.
    fn foam(&self, at: [f64; 2]) -> f64 {
        let along = [0, 1].map(|a| self.ends[1][a] - self.ends[0][a]);
        let long = (along[0] * along[0] + along[1] * along[1]).sqrt().max(1.0);
        let drop = self.heights[0] - self.heights[1];
        let falls = ramp(drop / long, 0.6, 1.2) * ramp(drop, 1.0, 4.0);
        if falls == 0.0 {
            return 0.0;
        }
        let [x, z] = [0, 1].map(|a| at[a] - self.ends[1][a]);
        let on = (x * along[0] + z * along[1]) / long;
        let aside = (x * along[1] - z * along[0]).abs() / long - self.half;
        let reach = (2.0 + 0.3 * drop).min(12.0);
        falls * ramp(on, -2.0, 0.0) * (1.0 - ramp(on, 0.0, reach)) * (1.0 - ramp(aside, 0.0, 3.0))
    }

    pub(crate) fn far(&self, at: [f64; 2]) -> f64 {
        self.beside(at).0
    }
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
    /// Metres from the bank, less than 0 in the river.
    far: f64,
    half: f64,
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
        };
        if step > COARSE {
            return fresh;
        }
        for stream in streams {
            let (far, height) = stream.beside(at);
            fresh.foam = fresh.foam.max(stream.foam(at));
            // Samples would miss a narrow one.
            let more = (0.6 * step - stream.half).max(0.0);
            let (far, half) = (far - more, stream.half + more);
            if far >= BANK {
                continue;
            }
            if far > 0.0 {
                let up = 0.1 * far + 0.4 * far * far / (far + 60.0);
                fresh.most = fresh.most.min(height - LEAST + up / (1.0 - far / BANK));
            }
            if fresh.river.is_none_or(|r| far < r.far) {
                fresh.river = Some(Bank { height, far, half });
            }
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
                river.height = high;
            }
        }
        if let Some(river) = &river {
            // So wide its banks are over the water for sure.
            let wide = 8.0 + 2.0 * self.step;
            let far = river.far;
            if far <= 0.0 {
                let t = (1.0 + far / river.half).max(0.0);
                let deep = (0.5 + 0.15 * river.half).min(8.0);
                let bed = river.height - LEAST - deep * (1.0 - t * t);
                h = if inside > -0.6 { h.min(bed) } else { bed };
            } else {
                h = h.min(most + rough * ramp(far, wide, 6.0 * wide));
                let dam = river.height - LEAST + (0.1 * far).min(0.7);
                let here = 1.0 - ramp(far, wide, 3.0 * wide);
                h = mix(h, h.max(dam), here * (1.0 - ramp(inside, -0.2, 0.2)));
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
