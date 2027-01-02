//! An aquarium: a cube of water with rock, sand and small life in it, and a function that learns
//! to make such cubes.
//!
//! There are two ways to a tank, and the second is taught by the first.
//!
//! * [`land`] and [`rules`] are the procedure. A seed gives rock and sand, and then rules run:
//!   light falls, food spreads in the water, sand slides, and living cells eat, bud and die. No
//!   rule says what a reef or a bloom is. They come of cells that take light and food from each
//!   other.
//! * [`function`] is the world function. It makes the same cube from the top down: one cell, its
//!   eight parts, theirs, and so on. Each cell hears only the cells over it in that order, and
//!   chance. [`teach`] gives it tanks that the procedure made, simple ones first.
//!
//! Every tank has the same matter from its first step to its last: see [`tank::Tank::matter`].
//!
//! The rules use whole numbers, and the function adds, multiplies and divides. So every computer
//! makes the same tank.

pub mod function;
pub mod land;
pub mod life;
pub mod picture;
pub mod rules;
pub mod tank;
#[cfg(not(target_arch = "wasm32"))]
pub mod teach;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// How often a tank is halved down to its cells: they are 32 along each side.
pub const LEVELS: usize = 5;

/// As [`lohko_terrain::landscape::hash`], which the land uses.
pub fn hash(a: u32, b: u32, seed: u32) -> u32 {
    let mut h =
        a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// From 0 up to 1.
pub fn chance(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// A number from -1 to 1 that belongs to a cell of a level.
pub fn lot(at: [i32; 3], level: u32, seed: u32) -> f32 {
    let h = hash(
        at[0] as u32 ^ (at[1] as u32).rotate_left(11),
        at[2] as u32,
        seed.wrapping_add(7919 * level),
    );
    2.0 * chance(h) - 1.0
}

/// The lots of a level, going evenly from the middle of one cell to the next. `at` is a place in
/// the tank, whose sides are 1 long.
pub fn smooth(at: [f32; 3], level: u32, seed: u32) -> f32 {
    let cells = (1u32 << level) as f32;
    let mut low = [0; 3];
    let mut t = [0.0; 3];
    for a in 0..3 {
        let u = at[a] * cells - 0.5;
        let whole = u as i32 - i32::from(u < 0.0);
        low[a] = whole;
        t[a] = u - whole as f32;
    }
    let mut sum = 0.0;
    for corner in 0..8 {
        let mut share = 1.0;
        let mut cell = low;
        for a in 0..3 {
            if corner >> a & 1 == 1 {
                cell[a] += 1;
                share *= t[a];
            } else {
                share *= 1.0 - t[a];
            }
        }
        if share > 0.0 {
            sum += share * lot(cell, level, seed);
        }
    }
    sum
}

/// Why a tank is as it is. All are from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cause {
    /// How high the ground is in the tank.
    pub floor: f32,
    /// How much it rises and falls in the large.
    pub rough: f32,
    /// How much in the small. With much of it rock hangs over water: arches, caves, and stones
    /// that float.
    pub detail: f32,
    pub sand: f32,
    /// How bright the light over the water is.
    pub sun: f32,
    /// How much food the water has.
    pub rich: f32,
    /// Is there life that lives on light?
    pub green: f32,
    /// May life eat other life, and what has died?
    pub beasts: f32,
}

impl Cause {
    pub const COUNT: usize = 8;
    pub const NAMES: [&str; Self::COUNT] = [
        "floor", "rough", "detail", "sand", "sun", "rich", "green", "beasts",
    ];

    pub fn numbers(self) -> [f32; Self::COUNT] {
        [
            self.floor,
            self.rough,
            self.detail,
            self.sand,
            self.sun,
            self.rich,
            self.green,
            self.beasts,
        ]
    }

    pub fn of([floor, rough, detail, sand, sun, rich, green, beasts]: [f32; Self::COUNT]) -> Self {
        Self {
            floor,
            rough,
            detail,
            sand,
            sun,
            rich,
            green,
            beasts,
        }
    }

    pub fn set(&mut self, name: &str, value: f32) -> bool {
        let mut numbers = self.numbers();
        let Some(n) = Self::NAMES.iter().position(|k| *k == name) else {
            return false;
        };
        numbers[n] = value.clamp(0.0, 1.0);
        *self = Self::of(numbers);
        true
    }

    /// What a seed gives at a stage: see [`Stage`].
    pub fn drawn(seed: u32, stage: Stage) -> Self {
        let pick = |n: u32, from: f32, to: f32| from + (to - from) * chance(hash(n, 77, seed));
        let at = stage as usize;
        Self {
            floor: pick(0, 0.2, 0.5),
            rough: pick(1, 0.15, 0.6),
            detail: if at >= 1 { pick(2, 0.15, 1.0) } else { 0.0 },
            sand: if at >= 2 { pick(4, 0.2, 1.0) } else { 0.0 },
            sun: pick(5, 0.4, 1.0),
            rich: pick(6, 0.2, 1.0),
            green: if at >= 3 { 1.0 } else { 0.0 },
            beasts: if at >= 4 { 1.0 } else { 0.0 },
        }
    }
}

/// How much there is to a tank. Each stage has all of the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// A smooth floor of rock under still water.
    Floor,
    /// Rough rock, with arches and caves.
    Rock,
    /// Sand that has slid to where it can lie.
    Sand,
    /// Life that takes light and food, and shades what is under it.
    Green,
    /// Life that also eats other life and what has died.
    Beasts,
}

impl Stage {
    pub const ALL: [Self; 5] = [
        Self::Floor,
        Self::Rock,
        Self::Sand,
        Self::Green,
        Self::Beasts,
    ];
    pub const NAMES: [&str; 5] = ["floor", "rock", "sand", "green", "beasts"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn named(name: &str) -> Option<Self> {
        Some(Self::ALL[Self::NAMES.iter().position(|n| *n == name)?])
    }

    /// Down to which level the function is taught at this stage.
    pub fn depth(self) -> usize {
        [3, 4, 5, 5, 5][self as usize]
    }
}
