//! A way that someone can walk: over a grid of half metres, up steps, over blocks by a jump, and
//! down where it isn't too deep.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

use lohko_app::{App, Layer};

pub type Three = [f64; 3];

/// Metres between two places of the grid.
pub const CELL: f64 = 0.5;
/// How high one gets by a step, and by a jump, and how deep one goes down.
const STEP: f64 = 0.4;
const JUMP: f64 = 1.2;
const DROP: f64 = 3.2;
const TALL: f64 = 1.75;
/// Half as wide as someone is.
const SIDE: f64 = 0.3;
/// The same for a van with some room beside it, and how much a place can be higher than the one before.
pub const WIDE: [f64; 2] = [1.8, 1.3];
const RAMP: f64 = 0.25;
/// In water deeper than this one would swim.
const WADE: f64 = 0.6;
/// Goals pull more than they should, so that a way is found fast and is a little longer.
const PULL: f64 = 1.4;

/// A place of the grid, and how high it is, in half metres.
type Key = (i32, i32, i32);

#[derive(Clone, Copy, Debug)]
pub struct Stop {
    pub at: Three,
    /// One has to jump to get there.
    pub jump: bool,
}

pub struct Way {
    pub stops: Vec<Stop>,
    /// Does it end where one wants to go, or only nearer to it?
    pub whole: bool,
}

pub struct Ground<'a> {
    app: &'a App,
    layers: Vec<Layer>,
    /// Half as wide as who goes there, and how high they get by a step. A vehicle doesn't jump.
    side: f64,
    step: f64,
    jumps: bool,
}

/// Places of the grid where something stood in the way that isn't made of blocks.
pub type Shut = HashSet<(i32, i32)>;

pub fn cell([x, _, z]: Three) -> (i32, i32) {
    ((x / CELL).round() as i32, (z / CELL).round() as i32)
}

impl<'a> Ground<'a> {
    pub fn new(app: &'a App) -> Self {
        let layers = app.layers();
        Self {
            app,
            layers,
            side: SIDE,
            step: STEP,
            jumps: true,
        }
    }

    /// The same for who drives something wide.
    pub fn wide(app: &'a App, side: f64) -> Self {
        Self {
            side,
            step: RAMP,
            jumps: false,
            ..Self::new(app)
        }
    }

    /// How far it is to the first block or ground that one can't walk through, and where that is.
    pub fn meet(&self, from: Three, along: Three, far: f64) -> Option<(f64, Three)> {
        let mut gone = 0.0;
        // Through grass and flowers.
        for _ in 0..8 {
            let at = |d: f64| std::array::from_fn(|i| from[i] + along[i] * d);
            let met = self.app.meet(&self.layers, at(gone), along, far - gone)?;
            gone += met.far;
            if self.is_solid(at(gone + 0.02)) || met.brick.is_none() {
                return Some((gone, at(gone)));
            }
            gone += 0.1;
            if gone >= far {
                break;
            }
        }
        None
    }

    fn is_solid(&self, at: Three) -> bool {
        self.app.solid(&self.layers, at)
    }

    /// Where the feet are of someone who comes to a place from a height, if there is room for them.
    pub fn floor(&self, [x, y, z]: Three) -> Option<f64> {
        // From as high as one could jump, or under a low roof from the knees.
        let from = [JUMP + 0.1, STEP + 0.1]
            .into_iter()
            .find(|up| !self.is_solid([x, y + up, z]))?;
        let (far, at) = self.meet([x, y + from, z], [0.0, -1.0, 0.0], from + DROP)?;
        let floor = at[1];
        let mut land = self.layers.iter().filter(|l| l.land);
        let deep = |l: &Layer| {
            let water = self.app.water(l.id, [x, z]);
            water.is_some_and(|top| floor < top - WADE)
        };
        if far < 0.02 || land.any(deep) {
            return None;
        }
        let s = self.side;
        let sides = [[s, s], [s, -s], [-s, s], [-s, -s]];
        // Between the corners of something wide a post could stand.
        let mids = [[s, 0.0], [-s, 0.0], [0.0, s], [0.0, -s]];
        // Wheels don't step over what feet do. The ground may rise a little to the sides.
        let low = if self.jumps { STEP + 0.05 } else { RAMP + 0.12 };
        let free = |[a, b]: [f64; 2]| {
            [low, 1.0, TALL - 0.05]
                .iter()
                .all(|up| !self.is_solid([x + a, floor + up, z + b]))
        };
        let is_free = free([0.0, 0.0])
            && sides.into_iter().all(free)
            && (self.jumps || mids.into_iter().all(free));
        // A log or a stone could lie between them, and a vehicle would stand on it.
        let level = || {
            let n = (s / CELL) as i32;
            (-n..=n).all(|i| {
                (-n..=n).all(|j| {
                    let [a, b] = [i, j].map(|v| f64::from(v) * CELL);
                    a.hypot(b) > s || !self.is_solid([x + a, floor + low, z + b])
                })
            })
        };
        (is_free && (self.jumps || level())).then_some(floor)
    }

    /// Where the ground is under someone who jumps, or stands on something that isn't of blocks.
    pub fn below(&self, [x, y, z]: Three) -> Three {
        let met = self.meet([x, y + STEP, z], [0.0, -1.0, 0.0], 8.0);
        met.map_or([x, y, z], |(_, at)| [x, at[1].min(y), z])
    }

    /// The way from one place to within `near` metres of another. `most` places are looked at.
    pub fn way(&self, from: Three, to: Three, near: f64, shut: &Shut, most: usize) -> Way {
        struct Seen {
            at: Three,
            cost: f64,
            from: Option<Key>,
            jump: bool,
            done: bool,
        }
        let key = |[x, y, z]: Three| {
            let (i, j) = cell([x, y, z]);
            (i, j, (y / CELL).round() as i32)
        };
        let left = |at: Three| {
            let up = (at[1] - to[1]).abs();
            // A storey higher is not there yet.
            (at[0] - to[0]).hypot(at[2] - to[2]) + (up - 1.5).max(0.0)
        };
        // In thousandths, as a heap needs whole numbers.
        let rank = |cost: f64, at: Three| Reverse(((cost + left(at) * PULL) * 1000.0) as i64);
        let start = key(from);
        let mut all: HashMap<Key, Seen> = HashMap::new();
        let mut open = BinaryHeap::from([(rank(0.0, from), start)]);
        all.insert(
            start,
            Seen {
                at: from,
                cost: 0.0,
                from: None,
                jump: false,
                done: false,
            },
        );
        let mut best = (left(from), start);
        let mut whole = left(from) <= near;
        let mut floors: HashMap<Key, Option<f64>> = HashMap::new();
        let mut count = 0;
        while let Some((_, now)) = open.pop().filter(|_| !whole) {
            let seen = all.get_mut(&now).expect("it was put there");
            if std::mem::replace(&mut seen.done, true) {
                continue;
            }
            let (at, cost) = (seen.at, seen.cost);
            if left(at) < best.0 {
                best = (left(at), now);
            }
            if left(at) <= near {
                (best, whole) = ((left(at), now), true);
                break;
            }
            count += 1;
            if count > most {
                break;
            }
            for dx in -1..=1_i32 {
                for dz in -1..=1_i32 {
                    if (dx, dz) == (0, 0) {
                        continue;
                    }
                    let straight = dx == 0 || dz == 0;
                    let mut reach = |by: i32| {
                        let (i, j) = (now.0 + dx * by, now.1 + dz * by);
                        if shut.contains(&(i, j)) {
                            return None;
                        }
                        let (x, z) = (f64::from(i) * CELL, f64::from(j) * CELL);
                        let floor = *floors
                            .entry((i, j, now.2))
                            .or_insert_with(|| self.floor([x, at[1], z]));
                        floor.map(|y| [x, y, z])
                    };
                    // Beside a block that is one higher there is no room, so a jump goes two on.
                    let next = match reach(1) {
                        Some(to) if to[1] - at[1] <= self.step => Some((to, false)),
                        _ if straight && self.jumps => reach(2)
                            .filter(|to| (STEP..=JUMP).contains(&(to[1] - at[1])))
                            .map(|to| (to, true)),
                        _ => None,
                    };
                    let Some((to, jump)) = next else { continue };
                    let far = (to[0] - at[0]).hypot(to[2] - at[2]);
                    let up = (to[1] - at[1]).abs();
                    // The edge of a square stops a van and throws off its loads. Feet don't mind it.
                    let edge = if self.jumps {
                        0.0
                    } else {
                        (up - 0.05).max(0.0) * 60.0
                    };
                    let cost = cost + far + up * 0.3 + edge + if jump { 1.0 } else { 0.0 };
                    let key = key(to);
                    if all.get(&key).is_some_and(|s| s.done || s.cost <= cost) {
                        continue;
                    }
                    let seen = Seen {
                        at: to,
                        cost,
                        from: Some(now),
                        jump,
                        done: false,
                    };
                    all.insert(key, seen);
                    open.push((rank(cost, to), key));
                }
            }
        }
        let mut stops = Vec::new();
        let mut at = Some(best.1);
        while let Some(seen) = at.and_then(|k| all.get(&k)) {
            stops.push(Stop {
                at: seen.at,
                jump: seen.jump,
            });
            at = seen.from;
        }
        stops.reverse();
        // One stands there already.
        stops.remove(0);
        Way { stops, whole }
    }
}
