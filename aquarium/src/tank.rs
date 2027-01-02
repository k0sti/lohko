//! The tank: a cube of cells, each water, rock, sand or one living cell.

use crate::life::Gene;

pub const WATER: u8 = 0;
pub const ROCK: u8 = 1;
pub const SAND: u8 = 2;
pub const LIFE: u8 = 3;

/// The six cells beside a cell: east, west, up, down, south, north.
pub const SIDES: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
pub const UP: usize = 2;
pub const DOWN: usize = 3;

/// Which rules run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct On {
    pub sand: bool,
    pub life: bool,
    /// Buds may get a mouth or a gut that their parent did not have.
    pub beasts: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tank {
    /// Cells along a side.
    pub side: usize,
    pub seed: u32,
    /// Steps so far.
    pub tick: u32,
    /// Light over the water, up to 255.
    pub sun: u8,
    /// Food in each cell of water at first.
    pub rich: u16,
    pub on: On,
    /// Of each cell. X runs fastest, then Z, and Y is up: see [`Tank::index`].
    pub what: Vec<u8>,
    /// Of living cells.
    pub gene: Vec<u32>,
    /// How much a living cell is made of.
    pub mass: Vec<u16>,
    /// Food that is dissolved in a cell of water. Other cells keep what they can't pass on.
    pub food: Vec<u16>,
    /// What has died and not yet rotted.
    pub waste: Vec<u16>,
    /// Light that reaches the cell, up to 255.
    pub light: Vec<u8>,
    /// How many more cells that stay can hang on this one: see [`Tank::root`].
    pub held: Vec<u8>,
    /// The step in which a living cell last acted, so that none acts twice in one.
    pub(crate) acted: Vec<u32>,
}

impl Tank {
    pub fn new(side: usize, seed: u32) -> Self {
        assert!(side.is_power_of_two());
        let count = side * side * side;
        Self {
            side,
            seed,
            tick: 0,
            sun: 255,
            rich: 8,
            on: On {
                sand: true,
                life: true,
                beasts: true,
            },
            what: vec![WATER; count],
            gene: vec![0; count],
            mass: vec![0; count],
            food: vec![0; count],
            waste: vec![0; count],
            light: vec![0; count],
            held: vec![0; count],
            acted: vec![0; count],
        }
    }

    pub fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (y * self.side + z) * self.side + x
    }

    pub fn place(&self, index: usize) -> [usize; 3] {
        let s = self.side;
        [index % s, index / (s * s), index / s % s]
    }

    /// The cell on one of the [`SIDES`], if that is in the tank.
    pub fn beside(&self, index: usize, side: usize) -> Option<usize> {
        let s = self.side as i32;
        let at = self.place(index);
        let by = SIDES[side];
        let to = [0, 1, 2].map(|a| at[a] as i32 + by[a]);
        to.iter()
            .all(|v| (0..s).contains(v))
            .then(|| self.index(to.map(|v| v as usize)))
    }

    /// All that the tank is made of but rock and sand. No rule makes or loses any.
    pub fn matter(&self) -> u64 {
        let sum = |v: &[u16]| v.iter().map(|n| u64::from(*n)).sum::<u64>();
        sum(&self.mass) + sum(&self.food) + sum(&self.waste)
    }

    pub(crate) fn swap(&mut self, a: usize, b: usize) {
        self.what.swap(a, b);
        self.gene.swap(a, b);
        self.mass.swap(a, b);
        self.food.swap(a, b);
        self.waste.swap(a, b);
        self.acted.swap(a, b);
        self.held.swap(a, b);
    }

    pub fn count(&self) -> Count {
        let mut count = Count::default();
        let mut genes = std::collections::HashMap::<u32, u32>::new();
        let mut traits = [0u64; 8];
        for i in 0..self.what.len() {
            match self.what[i] {
                ROCK => count.rock += 1,
                SAND => count.sand += 1,
                LIFE => {
                    count.life += 1;
                    count.mass += u64::from(self.mass[i]);
                    let gene = Gene(self.gene[i]);
                    // Colour says nothing of how a cell lives.
                    *genes.entry(gene.0 & 0x0fff_ffff).or_default() += 1;
                    for (n, sum) in traits.iter_mut().enumerate() {
                        *sum += u64::from(gene.nibble(n));
                    }
                    count.ways[gene.way() as usize] += 1;
                }
                _ => {}
            }
            count.food += u64::from(self.food[i]);
            count.waste += u64::from(self.waste[i]);
        }
        count.kinds = genes.len() as u32;
        count.most = genes.values().copied().max().unwrap_or(0);
        count.traits = traits.map(|sum| sum as f32 / count.life.max(1) as f32);
        count
    }
}

/// What a tank holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub rock: u32,
    pub sand: u32,
    pub life: u32,
    /// Living cells by [`crate::life::Way`].
    pub ways: [u32; 4],
    /// Different genes among them.
    pub kinds: u32,
    /// Cells of the commonest.
    pub most: u32,
    pub mass: u64,
    pub food: u64,
    pub waste: u64,
    /// The mean of each part of the genes, 0 to 15.
    pub traits: [f32; 8],
}
