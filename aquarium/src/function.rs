//! The world function: a tank from the top down.
//!
//! The whole tank is one cell. It has eight parts, each of those eight again, and after five
//! levels the parts are the cells of the tank. One small learned function makes every cell of
//! every level. A cell hears
//!
//! * what the cells of the level above remember, mixed evenly between the eight of them that are
//!   nearest: [`STATE`] numbers,
//! * the same one cell higher, so that it knows what is over it and takes its light,
//! * which part of its parent it is, how high in the tank, and its level,
//! * the chance of its own level and of every level above, as it is at its middle, each as loud
//!   as the cause makes it,
//! * and the [`Cause`] of the tank.
//!
//! It says what it will remember for its parts, and what it holds: [`SAID`] shares and amounts,
//! as the mean over all cells inside it. So every level is a whole picture of the tank, only
//! coarser, and a cell can be made without the rest of its level: see [`Lone`].
//!
//! The same [`NUMBERS`] numbers serve all levels. They are taught by [`crate::teach`]. The
//! function only adds, multiplies and divides, as [`lohko_terrain::drawn`] does for the land.

use std::collections::HashMap;

use crate::{
    Cause, LEVELS, chance, hash,
    life::{Gene, HOLD, HUE},
    lot,
    picture::{Picture, Seen, picture},
    smooth,
    tank::{LIFE, ROCK, SAND, Tank, WATER},
};

/// Numbers that a cell remembers for those inside it.
pub const STATE: usize = 12;
/// What a cell says of itself: shares of rock, sand and life, seven parts of the genes of that
/// life, how much of it stays in its place, its mass, food, waste, and light. The hue of a gene
/// does nothing, so nothing can be known of it, and it is not said.
pub const SAID: usize = 15;
pub const HEARD: usize = 2 * STATE + 3 + 1 + LEVELS + LEVELS + 2 + Cause::COUNT;
pub const HIDDEN: usize = 48;
pub const OUT: usize = STATE + SAID;
/// All that is learned.
pub const NUMBERS: usize = LOUD + LEVELS * (Cause::COUNT + 1);

pub const SAYS: [&str; SAID] = [
    "rock", "sand", "life", "green", "mouth", "gut", "hold", "reach", "size", "armour", "stays",
    "mass", "food", "waste", "light",
];
pub const SAID_ROCK: usize = 0;
pub const SAID_SAND: usize = 1;
pub const SAID_LIFE: usize = 2;
pub const SAID_TRAITS: usize = 3;
pub const SAID_STAYS: usize = 10;
pub const SAID_MASS: usize = 11;
pub const SAID_FOOD: usize = 12;
pub const SAID_WASTE: usize = 13;
pub const SAID_LIGHT: usize = 14;
/// What a whole share of mass and of waste is, in the numbers of a [`Tank`]. Food is a share of
/// twice what the water had at first, and light of what is over the water: so the function need
/// not know how rich or bright a tank is to say where its food and light are.
pub const MASS: f32 = 64.0;
pub const WASTE: f32 = 32.0;

/// From -1 to 1, and nearly the same as a small number.
pub fn bend(v: f32) -> f32 {
    v / (1.0 + v.abs())
}

pub struct Net {
    pub numbers: Vec<f32>,
}

/// What the layers gave for one cell.
pub struct Acts {
    pub first: [f32; HIDDEN],
    pub second: [f32; HIDDEN],
    pub out: [f32; OUT],
}

impl Default for Acts {
    fn default() -> Self {
        Self {
            first: [0.0; HIDDEN],
            second: [0.0; HIDDEN],
            out: [0.0; OUT],
        }
    }
}

/// Where the layers begin among the numbers.
pub(crate) const SECOND: usize = (HEARD + 1) * HIDDEN;
pub(crate) const LAST: usize = SECOND + (HIDDEN + 1) * HIDDEN;
/// How loud the chance of each level is: for each a share of every number of the cause, and one
/// more that is always there.
pub(crate) const LOUD: usize = LAST + (HIDDEN + 1) * OUT;
/// Where the chance is among what a cell hears.
pub(crate) const LOTS: usize = 2 * STATE + 3 + 1 + LEVELS;

fn layer<const N: usize>(numbers: &[f32], heard: &[f32], sum: &mut [f32; N]) {
    let (parts, more) = numbers.split_at(heard.len() * N);
    sum.copy_from_slice(&more[..N]);
    for (v, parts) in heard.iter().zip(parts.as_chunks::<N>().0) {
        if *v == 0.0 {
            continue;
        }
        for (s, part) in sum.iter_mut().zip(parts) {
            *s += v * part;
        }
    }
}

impl Net {
    /// The one that was taught: see the README for how.
    pub fn taught() -> Self {
        Self::read(include_bytes!("function/world.bin")).expect("the file has them all")
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        (bytes.len() == 4 * NUMBERS).then(|| Self {
            numbers: bytes
                .as_chunks()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect(),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// One that knows nothing yet.
    pub fn new(seed: u32) -> Self {
        let mut numbers = vec![0.0; NUMBERS];
        let mut fill = |from: usize, heard: usize, out: usize, scale: f32| {
            let wide = scale * (6.0 / heard as f32).sqrt();
            for n in 0..heard * out {
                numbers[from + n] = wide * (2.0 * chance(hash((from + n) as u32, 1, seed)) - 1.0);
            }
        };
        fill(0, HEARD, HIDDEN, 1.0);
        fill(SECOND, HIDDEN, HIDDEN, 1.0);
        fill(LAST, HIDDEN, OUT, 0.3);
        for level in 0..LEVELS {
            numbers[LOUD + level * (Cause::COUNT + 1) + Cause::COUNT] = 1.0;
        }
        Self { numbers }
    }

    pub fn say(&self, heard: &[f32; HEARD], acts: &mut Acts) {
        layer(&self.numbers[..SECOND], heard, &mut acts.first);
        acts.first = acts.first.map(|v| v.max(0.0));
        layer(&self.numbers[SECOND..LAST], &acts.first, &mut acts.second);
        acts.second = acts.second.map(|v| v.max(0.0));
        layer(&self.numbers[LAST..LOUD], &acts.second, &mut acts.out);
    }

    /// How loud the chance of each level is in a tank.
    pub fn loud(&self, cause: &Cause) -> [f32; LEVELS] {
        let cause = cause.numbers();
        std::array::from_fn(|level| {
            let row = &self.numbers[LOUD + level * (Cause::COUNT + 1)..][..Cause::COUNT + 1];
            row[Cause::COUNT]
                + row
                    .iter()
                    .zip(cause)
                    .map(|(share, c)| share * c)
                    .sum::<f32>()
        })
    }
}

/// All cells of one level.
pub struct Level {
    pub side: usize,
    /// [`STATE`] numbers for each cell, in the order of [`Tank::index`].
    pub state: Vec<f32>,
    /// [`SAID`] numbers for each.
    pub said: Vec<f32>,
}

impl Level {
    /// The whole tank as one cell, which has nothing to remember.
    pub fn root() -> Self {
        Self {
            side: 1,
            state: vec![0.0; STATE],
            said: vec![0.0; SAID],
        }
    }

    pub fn said(&self, i: usize) -> &[f32] {
        &self.said[i * SAID..(i + 1) * SAID]
    }

    /// As the tank would look if its cells were this large.
    pub fn picture(&self, wide: usize, turn: u32) -> Picture {
        picture(
            self.side,
            wide,
            turn,
            |i| seen(self.said(i)),
            |i| (self.said(i)[SAID_LIGHT].clamp(0.0, 1.0) * 255.0) as u8,
        )
    }
}

pub(crate) fn seen(said: &[f32]) -> Seen {
    let (rock, sand, life) = (
        said[SAID_ROCK],
        said[SAID_SAND],
        said[SAID_LIFE].clamp(0.0, 1.0),
    );
    if rock + sand >= 0.5 {
        let colour = if rock >= sand {
            [112, 108, 116]
        } else {
            [214, 190, 138]
        };
        return Seen { colour, stops: 1.0 };
    }
    // Life shows as a haze of its colour, the thicker the more of the cell it fills. Too little
    // to tell what it is does not show.
    Seen {
        colour: gene(said, 0.5, 8).colour(),
        stops: if life < 0.03 {
            0.0
        } else {
            (2.5 * life).min(0.95)
        },
    }
}

/// The gene of the life in a cell: the means that the cell says, but for two parts. Whether it
/// stays is drawn by the share that does, since a cell that half holds on is neither a mat nor a
/// drifter. And the hue is any.
fn gene(said: &[f32], lot: f32, hue: u32) -> Gene {
    let life = said[SAID_LIFE].clamp(0.01, 1.0);
    let mut traits = [0; 8];
    for (n, t) in traits.iter_mut().enumerate().take(7) {
        *t = (said[SAID_TRAITS + n] / life * 15.0 + 0.5).clamp(0.0, 15.0) as u32;
    }
    traits[HOLD] = if lot < said[SAID_STAYS] / life {
        traits[HOLD].max(8)
    } else {
        traits[HOLD].min(7)
    };
    traits[HUE] = hue;
    Gene::of(traits)
}

/// The cells of the level above that a cell hears, and how much of each. With `lift` it is the
/// same one cell higher, where there may be none.
pub(crate) fn nearest(at: [usize; 3], above: usize, lift: usize) -> [(Option<usize>, f32); 8] {
    let mut low = [(0, 0.0); 3];
    for a in 0..3 {
        let half = (at[a] / 2) as i32;
        low[a] = if at[a].is_multiple_of(2) {
            (half - 1, 0.25)
        } else {
            (half, 0.75)
        };
    }
    std::array::from_fn(|corner| {
        let mut share = 1.0;
        let mut cell = [0; 3];
        for a in 0..3 {
            let far = corner >> a & 1;
            share *= if far == 1 { 1.0 - low[a].1 } else { low[a].1 };
            cell[a] = low[a].0 + far as i32;
        }
        cell[1] += lift as i32;
        if cell[1] >= above as i32 {
            return (None, share);
        }
        let [x, y, z] = cell.map(|v| v.clamp(0, above as i32 - 1) as usize);
        (Some((y * above + z) * above + x), share)
    })
}

/// All that a cell of a level hears. `above` is the state of the level over it, and `loud` is
/// [`Net::loud`]. The chance is also returned as it is before it is made loud.
pub fn hear(
    seed: u32,
    cause: &Cause,
    loud: &[f32; LEVELS],
    level: usize,
    at: [usize; 3],
    above: &Level,
) -> ([f32; HEARD], [f32; LEVELS]) {
    let mut heard = [0.0; HEARD];
    let mut lots = [0.0; LEVELS];
    for lift in 0..2 {
        for (cell, share) in nearest(at, above.side, lift) {
            let Some(cell) = cell else { continue };
            let state = &above.state[cell * STATE..(cell + 1) * STATE];
            for (h, s) in heard[lift * STATE..(lift + 1) * STATE]
                .iter_mut()
                .zip(state)
            {
                *h += share * s;
            }
        }
    }
    let mut n = 2 * STATE;
    for a in at {
        heard[n] = if a % 2 == 1 { 1.0 } else { -1.0 };
        n += 1;
    }
    let side = (1u32 << level) as f32;
    let middle = at.map(|v| (v as f32 + 0.5) / side);
    heard[n] = middle[1];
    heard[n + level] = 1.0;
    n = LOTS;
    for l in 1..=level {
        lots[l - 1] = smooth(middle, l as u32, seed);
        heard[n + l - 1] = lots[l - 1] * loud[l - 1];
    }
    n += LEVELS;
    let cell = at.map(|v| v as i32);
    heard[n] = lot(cell, 100 + level as u32, seed);
    heard[n + 1] = lot(cell, 200 + level as u32, seed);
    heard[n + 2..].copy_from_slice(&cause.numbers());
    (heard, lots)
}

/// A tank as the function makes it.
pub struct World<'a> {
    pub net: &'a Net,
    pub seed: u32,
    pub cause: Cause,
}

impl World<'_> {
    /// One level from the one above it.
    pub fn finer(&self, level: usize, above: &Level) -> Level {
        let side = 1 << level;
        let count = side * side * side;
        let mut made = Level {
            side,
            state: vec![0.0; count * STATE],
            said: vec![0.0; count * SAID],
        };
        let mut acts = Acts::default();
        let loud = self.net.loud(&self.cause);
        for i in 0..count {
            let at = [i % side, i / (side * side), i / side % side];
            self.net.say(
                &hear(self.seed, &self.cause, &loud, level, at, above).0,
                &mut acts,
            );
            for (s, v) in made.state[i * STATE..(i + 1) * STATE]
                .iter_mut()
                .zip(&acts.out)
            {
                *s = bend(*v);
            }
            made.said[i * SAID..(i + 1) * SAID].copy_from_slice(&acts.out[STATE..]);
        }
        made
    }

    /// The root and every level down to `depth`.
    pub fn levels(&self, depth: usize) -> Vec<Level> {
        let mut levels = vec![Level::root()];
        for level in 1..=depth {
            levels.push(self.finer(level, &levels[level - 1]));
        }
        levels
    }

    /// A tank that the rules can run on with: what each cell of the finest level says, made into
    /// one thing. Rock and sand are where they are likelier than not. Life is sown by its share.
    pub fn tank(&self) -> Tank {
        let levels = self.levels(LEVELS);
        self.tank_of(&levels[LEVELS])
    }

    pub fn tank_of(&self, level: &Level) -> Tank {
        let mut tank = Tank::new(level.side, self.seed);
        let cause = self.cause;
        tank.sun = (cause.sun * 255.0) as u8;
        tank.rich = (1.0 + 5.0 * cause.rich + 0.5) as u16;
        tank.on.sand = cause.sand > 0.0;
        tank.on.life = cause.green > 0.0;
        tank.on.beasts = cause.beasts > 0.0;
        let rich = 2.0 * f32::from(tank.rich);
        for i in 0..tank.what.len() {
            let said = level.said(i);
            let [x, y, _] = tank.place(i);
            let (rock, sand, life) = (
                said[SAID_ROCK],
                said[SAID_SAND],
                said[SAID_LIFE].clamp(0.0, 1.0),
            );
            if y == 0 || rock + sand >= 0.5 {
                tank.what[i] = if y == 0 || rock >= sand { ROCK } else { SAND };
                continue;
            }
            let wet = (1.0 - rock.max(0.0) - sand.max(0.0)).max(0.25);
            if tank.on.life && chance(hash(i as u32, x as u32, self.seed ^ 0x11f3)) < life / wet {
                let h = hash(i as u32, 7, self.seed ^ 0x6e);
                let mut gene = gene(said, chance(h), h >> 28);
                if !tank.on.beasts {
                    gene = Gene(gene.0 & !0xff0);
                }
                tank.what[i] = LIFE;
                tank.gene[i] = gene.0;
                tank.mass[i] = (said[SAID_MASS] / life.max(0.01) * MASS).clamp(8.0, 250.0) as u16;
                continue;
            }
            tank.what[i] = WATER;
            tank.food[i] = (said[SAID_FOOD] / wet * rich + 0.5).clamp(0.0, 400.0) as u16;
            tank.waste[i] = (said[SAID_WASTE] / wet * WASTE + 0.5).clamp(0.0, 400.0) as u16;
        }
        tank.shine();
        tank
    }
}

/// Cells made one by one: only those that the asked ones hear, at each level. So one corner of
/// a tank, or one cell of it, costs a few hundred cells and not the whole of every level.
pub struct Lone<'a> {
    world: World<'a>,
    made: HashMap<(usize, [usize; 3]), [f32; OUT]>,
}

impl<'a> Lone<'a> {
    pub fn new(world: World<'a>) -> Self {
        Self {
            world,
            made: HashMap::new(),
        }
    }

    /// How many cells were made so far.
    pub fn made(&self) -> usize {
        self.made.len()
    }

    /// What a cell says: [`SAID`] numbers.
    pub fn said(&mut self, level: usize, at: [usize; 3]) -> [f32; SAID] {
        let out = self.out(level, at);
        std::array::from_fn(|n| out[STATE + n])
    }

    fn out(&mut self, level: usize, at: [usize; 3]) -> [f32; OUT] {
        if level == 0 {
            return [0.0; OUT];
        }
        if let Some(out) = self.made.get(&(level, at)) {
            return *out;
        }
        // A level of only the cells that this one hears.
        let side = 1 << (level - 1);
        let mut above = Level {
            side,
            state: vec![0.0; side * side * side * STATE],
            said: Vec::new(),
        };
        for lift in 0..2 {
            for (cell, _) in nearest(at, side, lift) {
                let Some(cell) = cell else { continue };
                let place = [cell % side, cell / (side * side), cell / side % side];
                let out = self.out(level - 1, place);
                for n in 0..STATE {
                    above.state[cell * STATE + n] = bend(out[n]);
                }
            }
        }
        let mut acts = Acts::default();
        let world = &self.world;
        let loud = world.net.loud(&world.cause);
        world.net.say(
            &hear(world.seed, &world.cause, &loud, level, at, &above).0,
            &mut acts,
        );
        self.made.insert((level, at), acts.out);
        acts.out
    }
}

/// What the cells of a tank are, as the function says it: [`SAID`] numbers for each.
pub fn truth(tank: &Tank) -> Vec<f32> {
    let mut said = vec![0.0; tank.what.len() * SAID];
    let (rich, sun) = (
        2.0 * f32::from(tank.rich.max(1)),
        f32::from(tank.sun.max(1)),
    );
    for (i, said) in said.as_chunks_mut::<SAID>().0.iter_mut().enumerate() {
        match tank.what[i] {
            ROCK => said[SAID_ROCK] = 1.0,
            SAND => said[SAID_SAND] = 1.0,
            LIFE => {
                said[SAID_LIFE] = 1.0;
                let gene = Gene(tank.gene[i]);
                for n in 0..7 {
                    said[SAID_TRAITS + n] = gene.nibble(n) as f32 / 15.0;
                }
                said[SAID_STAYS] = f32::from(u8::from(gene.stays()));
                said[SAID_MASS] = f32::from(tank.mass[i]) / MASS;
            }
            WATER => {}
            _ => unreachable!(),
        }
        said[SAID_FOOD] = (f32::from(tank.food[i]) / rich).min(4.0);
        said[SAID_WASTE] = (f32::from(tank.waste[i]) / WASTE).min(4.0);
        said[SAID_LIGHT] = f32::from(tank.light[i]) / sun;
    }
    said
}

/// The same for cells twice as large: the mean of the eight in each.
pub fn coarser(side: usize, said: &[f32]) -> Vec<f32> {
    let half = side / 2;
    let mut mean = vec![0.0; half * half * half * SAID];
    for i in 0..side * side * side {
        let [x, y, z] = [i % side, i / (side * side), i / side % side];
        let to = ((y / 2 * half + z / 2) * half + x / 2) * SAID;
        for n in 0..SAID {
            mean[to + n] += 0.125 * said[i * SAID + n];
        }
    }
    mean
}

/// A tank at every level, from the root down: what the function is to say.
pub fn truths(tank: &Tank) -> Vec<Vec<f32>> {
    let mut levels = vec![truth(tank)];
    let mut side = tank.side;
    while side > 1 {
        levels.push(coarser(side, levels.last().unwrap()));
        side /= 2;
    }
    levels.reverse();
    levels
}
