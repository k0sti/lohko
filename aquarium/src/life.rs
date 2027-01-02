//! What a living cell inherits: eight numbers from 0 to 15, in 32 bits.
//!
//! Nothing here is a species. A cell with much `green` and much `hold` is part of a mat on a
//! rock, one with a `mouth` and little `hold` swims and grazes. All that is between them can be
//! born too, and whatever finds enough to eat stays.

use crate::{chance, hash};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Gene(pub u32);

/// How a cell mostly gets what it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Light and food, and it stays where it is.
    Mat,
    /// Light and food, adrift.
    Drift,
    /// Other life.
    Grazer,
    /// What has died.
    Rotter,
}

impl Way {
    pub const NAMES: [&str; 4] = ["mats", "drift", "grazers", "rotters"];
}

pub const GREEN: usize = 0;
pub const MOUTH: usize = 1;
pub const GUT: usize = 2;
pub const HOLD: usize = 3;
pub const REACH: usize = 4;
pub const SIZE: usize = 5;
pub const ARMOUR: usize = 6;
pub const HUE: usize = 7;

pub const NAMES: [&str; 8] = [
    "green", "mouth", "gut", "hold", "reach", "size", "armour", "hue",
];

impl Gene {
    pub fn of(traits: [u32; 8]) -> Self {
        Self((0..8).map(|n| traits[n].min(15) << (4 * n)).sum())
    }

    pub fn nibble(self, n: usize) -> u32 {
        self.0 >> (4 * n) & 15
    }

    /// How much of the light it takes, and so how dark it is below.
    pub fn green(self) -> u32 {
        self.nibble(GREEN)
    }

    /// How much it bites off the living cells beside it that are not as itself.
    pub fn mouth(self) -> u32 {
        self.nibble(MOUTH)
    }

    /// How much waste it takes from the water beside it.
    pub fn gut(self) -> u32 {
        self.nibble(GUT)
    }

    /// From 8 on it stays where it is, if something holds it. Below, the less the more it swims,
    /// and when it does not swim it sinks.
    pub fn hold(self) -> u32 {
        self.nibble(HOLD)
    }

    pub fn stays(self) -> bool {
        self.hold() >= 8
    }

    /// Where it buds and swims: 0 is down, 15 is up.
    pub fn reach(self) -> u32 {
        self.nibble(REACH)
    }

    /// How much it is made of before it buds.
    pub fn grown(self) -> u32 {
        24 + 8 * self.nibble(SIZE)
    }

    /// Takes that much off a bite.
    pub fn armour(self) -> u32 {
        self.nibble(ARMOUR)
    }

    /// What it loses in a step only to stay alive, in 16ths. Every ability costs, so one that can
    /// do all does nothing cheaply.
    pub fn upkeep(self) -> u32 {
        let swims = if self.stays() { 0 } else { 8 - self.hold() };
        1 + self.green() + 2 * self.mouth() + self.gut().div_ceil(2) + self.armour() + swims
    }

    pub fn way(self) -> Way {
        let (green, mouth, gut) = (self.green(), self.mouth(), self.gut());
        if mouth > green && mouth >= gut {
            Way::Grazer
        } else if gut > green {
            Way::Rotter
        } else if self.stays() {
            Way::Mat
        } else {
            Way::Drift
        }
    }

    /// As its parent, or with one number one more or less. Without `beasts` nothing gets a mouth
    /// or a gut.
    pub fn bud(self, h: u32, beasts: bool) -> Self {
        if h & 7 != 0 {
            return self;
        }
        let n = (h >> 3 & 7) as usize;
        if !beasts && (n == MOUTH || n == GUT) {
            return self;
        }
        let old = self.nibble(n);
        let new = if h >> 6 & 1 == 1 {
            (old + 1).min(15)
        } else {
            old.saturating_sub(1)
        };
        Self(self.0 & !(15 << (4 * n)) | new << (4 * n))
    }

    /// Anything at all, for the first cells of a tank. Most of them die.
    pub fn any(h: u32, beasts: bool) -> Self {
        let mut traits = [0; 8];
        for (n, t) in traits.iter_mut().enumerate() {
            *t = (chance(hash(n as u32, 3, h)) * 16.0) as u32;
        }
        // Half of them only take light, so that there is something to eat.
        if !beasts || h & 1 == 0 {
            traits[MOUTH] = 0;
            traits[GUT] = 0;
            traits[GREEN] = traits[GREEN].max(4);
        }
        Self::of(traits)
    }

    /// For pictures: green for light, red for a mouth, and brown for a gut.
    pub fn colour(self) -> [u8; 3] {
        let (g, m, u) = (
            self.green() as f32 / 15.0,
            self.mouth() as f32 / 15.0,
            self.gut() as f32 / 15.0,
        );
        let hue = self.nibble(HUE) as f32 / 15.0 - 0.5;
        let all = (g + m + u).max(0.01);
        let mix = |green: f32, mouth: f32, gut: f32| (g * green + m * mouth + u * gut) / all;
        let lift = if self.stays() { 0.0 } else { 40.0 };
        let r = mix(60.0, 235.0, 170.0) + 50.0 * hue + lift;
        let gr = mix(190.0, 70.0, 120.0) + 20.0 * hue + lift;
        let b = mix(70.0, 90.0, 40.0) - 40.0 * hue + lift;
        [r, gr, b].map(|v| v.clamp(0.0, 255.0) as u8)
    }
}
