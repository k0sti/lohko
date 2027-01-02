//! The rules of a tank. Each is small and sees only a cell and the six beside it, or a column
//! for light. A step runs them in this order:
//!
//! 1. [`Tank::shine`]: light falls from the top. Water dims it a little, life by how green it is,
//!    and under rock and sand it is dark.
//! 2. [`Tank::mix`]: food spreads between cells of water that touch.
//! 3. [`Tank::sink`]: waste sinks, and rots into food.
//! 4. [`Tank::fall`]: sand falls, and slides off what is steep.
//! 5. [`Tank::root`]: a cell that stays in its place is held by rock, sand or a held cell beside
//!    it, up to 12 cells away. What nothing holds sinks.
//! 6. [`Tank::live`]: each living cell pays its upkeep, eats as its gene lets it, dies, moves, or
//!    buds. What does not hold on is also carried about by the water.
//!
//! What a cell eats, another can't. Light that a cell takes is not there for the one below. So
//! cells compete without a rule that says so.

use crate::{
    hash,
    life::Gene,
    tank::{DOWN, LIFE, SAND, Tank, UP, WATER},
};

/// Of the light, each cell of water takes one part in so many.
const DIM: u32 = 48;
/// One living cell in so many dies in a step of nothing in particular.
const AGE: u32 = 384;
/// A cell with light 255 and green 15 can build 255 * 15 / this in a step.
const SUN: u32 = 640;
/// How far from rock or sand a cell that stays can be.
const HELD: u8 = 12;

impl Tank {
    pub fn step(&mut self) {
        self.tick += 1;
        self.shine();
        self.mix();
        self.sink();
        if self.on.sand {
            self.fall();
        }
        if self.on.life {
            self.root();
            self.live();
        }
    }

    pub fn shine(&mut self) {
        let s = self.side;
        for column in 0..s * s {
            let mut light = u32::from(self.sun) << 8;
            for y in (0..s).rev() {
                let i = y * s * s + column;
                self.light[i] = (light >> 8) as u8;
                light -= match self.what[i] {
                    WATER => light / DIM,
                    LIFE => light * (1 + Gene(self.gene[i]).green()) / 24,
                    _ => light,
                };
            }
        }
    }

    pub fn mix(&mut self) {
        let s = self.side;
        let count = self.what.len();
        for (axis, stride) in [1, s * s, s].into_iter().enumerate() {
            // Back and forth, so that nothing is carried one way.
            let back = (self.tick as usize + axis) % 2 == 1;
            for n in 0..count {
                let i = if back { count - 1 - n } else { n };
                let along = [i % s, i / (s * s), i / s % s][axis];
                if along + 1 == s {
                    continue;
                }
                let j = i + stride;
                if self.what[i] != WATER || self.what[j] != WATER {
                    continue;
                }
                let moved = (i32::from(self.food[i]) - i32::from(self.food[j])) / 4;
                self.food[i] = (i32::from(self.food[i]) - moved) as u16;
                self.food[j] = (i32::from(self.food[j]) + moved) as u16;
            }
        }
    }

    pub fn sink(&mut self) {
        let layer = self.side * self.side;
        for i in 0..self.what.len() {
            if self.what[i] != WATER || self.waste[i] == 0 {
                continue;
            }
            let mut waste = self.waste[i];
            let r = hash(i as u32, self.tick, self.seed ^ 0x51) & 31;
            let rots = waste / 128 + u16::from(u32::from(waste % 128) > 4 * r);
            waste -= rots;
            self.food[i] += rots;
            // From the bottom up, so nothing falls through the tank in one step.
            if i >= layer && self.what[i - layer] == WATER {
                let falls = waste - waste / 4;
                self.waste[i - layer] += falls;
                waste -= falls;
            }
            self.waste[i] = waste;
        }
    }

    /// Returns how many grains moved.
    pub fn fall(&mut self) -> usize {
        let layer = self.side * self.side;
        let mut moved = 0;
        for i in layer..self.what.len() {
            if self.what[i] != SAND {
                continue;
            }
            let below = i - layer;
            if self.what[below] == WATER {
                self.swap(i, below);
                moved += 1;
                continue;
            }
            // A side that the step picks. It slides if there is room beside and under that.
            let side = [0, 1, 4, 5][(hash(i as u32, self.tick, self.seed ^ 0x5a) & 3) as usize];
            let Some(beside) = self.beside(i, side) else {
                continue;
            };
            if self.what[beside] == WATER && self.what[beside - layer] == WATER {
                self.swap(i, beside - layer);
                moved += 1;
            }
        }
        moved
    }

    pub fn root(&mut self) {
        for i in 0..self.what.len() {
            if self.what[i] != LIFE || !Gene(self.gene[i]).stays() {
                self.held[i] = 0;
                continue;
            }
            let mut most = 0;
            for side in 0..6 {
                let Some(j) = self.beside(i, side) else {
                    // The glass holds nothing, but the bottom does.
                    if side == DOWN {
                        most = HELD + 1;
                    }
                    continue;
                };
                most = most.max(match self.what[j] {
                    WATER => 0,
                    LIFE => self.held[j],
                    _ => HELD + 1,
                });
            }
            self.held[i] = most.saturating_sub(1);
        }
    }

    pub fn live(&mut self) {
        let count = self.what.len();
        // Another order in every step, and every cell once: the stride is odd.
        let start = hash(self.tick, 1, self.seed) as usize % count;
        let stride = [7919, 104_729, 15_485_863, 611_953][self.tick as usize % 4];
        for n in 0..count {
            let i = (start + n * stride) % count;
            if self.what[i] == LIFE && self.acted[i] != self.tick {
                self.acted[i] = self.tick;
                self.act(i);
            }
        }
    }

    fn act(&mut self, i: usize) {
        let gene = Gene(self.gene[i]);
        let h = hash(i as u32, self.tick, self.seed ^ 0x11fe);
        let around = [0, 1, 2, 3, 4, 5].map(|side| self.beside(i, side));
        let mut mass = u32::from(self.mass[i]);

        let upkeep = gene.upkeep();
        let pays = (upkeep / 16 + u32::from(upkeep % 16 > h & 15)).min(mass);
        mass -= pays;
        self.shed(i, &around, pays, false, h);

        if gene.green() > 0 {
            // A mouth is in the way of the light.
            let energy = u32::from(self.light[i]) * gene.green() * (16 - gene.mouth()) / 16;
            let mut wants = energy / SUN + u32::from(energy % SUN > (h >> 4) % SUN);
            for j in around.into_iter().flatten() {
                if self.what[j] == WATER && wants > 0 {
                    // A quarter of what is there, so thin water feeds slowly.
                    let takes = u32::from(self.food[j]).div_ceil(4).min(wants);
                    self.food[j] -= takes as u16;
                    mass += takes;
                    wants -= takes;
                }
            }
        }
        if gene.mouth() > 0 {
            for j in around.into_iter().flatten() {
                // Only what has less of a mouth, so equals leave each other alone.
                if self.what[j] != LIFE || Gene(self.gene[j]).mouth() >= gene.mouth() {
                    continue;
                }
                // What is green is less of a mouth. A small bite is a whole one now and then, so
                // that the least of a mouth is already worth something.
                let sixteenths = 2 * gene.mouth() * (16 - gene.green());
                let whole =
                    sixteenths / 16 + u32::from(sixteenths % 16 > (h >> 16 ^ j as u32) & 15);
                let bite = whole.saturating_sub(Gene(self.gene[j]).armour() / 2);
                let takes = bite.min(u32::from(self.mass[j]));
                self.mass[j] -= takes as u16;
                let lost = takes / 4;
                mass += takes - lost;
                self.waste[i] += lost as u16;
                if self.mass[j] == 0 {
                    self.die(j);
                }
            }
        }
        if gene.gut() > 0 {
            for j in around.into_iter().flatten() {
                if self.what[j] == WATER {
                    let takes = u32::from(self.waste[j]).min(2 * gene.gut());
                    self.waste[j] -= takes as u16;
                    mass += takes;
                }
            }
        }
        self.mass[i] = mass.min(60_000) as u16;
        self.food[i] += (mass - u32::from(self.mass[i])) as u16;

        if mass == 0 || (h >> 12).is_multiple_of(AGE) {
            self.die(i);
            return;
        }
        // What it could not pass on before goes out when there is water beside it.
        let (food, waste) = (self.food[i], self.waste[i]);
        if food > 0 || waste > 0 {
            self.food[i] = 0;
            self.waste[i] = 0;
            self.shed(i, &around, u32::from(food), false, h);
            self.shed(i, &around, u32::from(waste), true, h >> 3);
        }

        if mass >= gene.grown() {
            let way = self.way(gene, h >> 20);
            let to = (0..6)
                .filter_map(|n| around[(way + n) % 6])
                .find(|j| self.what[*j] == WATER);
            if let Some(j) = to {
                let half = (mass / 2) as u16;
                self.mass[i] -= half;
                self.what[j] = LIFE;
                self.mass[j] = half;
                self.gene[j] = gene.bud(hash(h, 5, self.seed), self.on.beasts).0;
                self.acted[j] = self.tick;
                self.held[j] = self.held[i].saturating_sub(1).max(1);
            }
            return;
        }
        if gene.stays() {
            // Nothing holds it: it sinks.
            if self.held[i] == 0
                && let Some(below) = around[DOWN]
                && self.what[below] == WATER
            {
                self.swap(i, below);
            }
        } else {
            // One step in four the water carries it anywhere. Else it swims as it likes, the more
            // often the less it holds, and when it does not swim it sinks.
            let way = if (h >> 27) & 3 == 0 {
                (h >> 29) as usize % 6
            } else if (h >> 24) & 7 >= gene.hold() {
                self.way(gene, h >> 20)
            } else {
                DOWN
            };
            if let Some(j) = around[way]
                && self.what[j] == WATER
            {
                self.swap(i, j);
            }
        }
    }

    /// A side to bud or swim to: up or down by `reach`, and else any of the four around.
    fn way(&self, gene: Gene, h: u32) -> usize {
        let roll = h & 15;
        let reach = gene.reach();
        if roll < reach / 2 {
            UP
        } else if roll >= 16 - (15 - reach) / 2 {
            DOWN
        } else {
            [0, 1, 4, 5][(h >> 4 & 3) as usize]
        }
    }

    /// Gives food or waste to the water beside a cell, or keeps it in the cell.
    fn shed(&mut self, i: usize, around: &[Option<usize>; 6], amount: u32, waste: bool, h: u32) {
        if amount == 0 {
            return;
        }
        let start = (h >> 8) as usize % 6;
        let to = (0..6)
            .filter_map(|n| around[(start + n) % 6])
            .find(|j| self.what[*j] == WATER);
        let j = to.unwrap_or(i);
        let store = if waste {
            &mut self.waste
        } else {
            &mut self.food
        };
        store[j] = (u32::from(store[j]) + amount).min(65_535) as u16;
    }

    fn die(&mut self, i: usize) {
        self.what[i] = WATER;
        self.waste[i] += self.mass[i];
        self.mass[i] = 0;
        self.gene[i] = 0;
    }
}
