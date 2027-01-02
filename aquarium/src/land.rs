//! A tank from a seed, by procedure: rock and sand from chance at every level, and then the
//! rules, which let sand slide and life grow. This is what the world function is taught with.

use crate::{
    Cause, LEVELS, chance, hash,
    life::Gene,
    smooth,
    tank::{LIFE, ROCK, SAND, Tank, WATER},
};

/// How much the chance of each level counts. The first two are for `rough` and the rest for
/// `detail`.
const WEIGHTS: [f32; LEVELS] = [0.66, 0.48, 0.5, 0.36, 0.24];
/// How fast rock ends with height. Chance that changes faster than this makes caves.
const STEEP: f32 = 4.0;
/// Steps for which a tank with life is run before anyone is taught with it.
pub const AGE: u32 = 400;

/// How far a place is inside the rock. Over 0 is rock.
pub fn density(at: [f32; 3], lots: &[f32; LEVELS], cause: Cause) -> f32 {
    let mut d = (cause.floor - at[1]) * STEEP;
    for (n, (lot, weight)) in lots.iter().zip(WEIGHTS).enumerate() {
        d += lot * weight * if n < 2 { cause.rough } else { cause.detail };
    }
    d
}

/// The lots of all levels at a place.
pub fn lots(at: [f32; 3], seed: u32) -> [f32; LEVELS] {
    std::array::from_fn(|n| smooth(at, n as u32 + 1, seed))
}

/// Rock and sand as the seed gives them, before anything has moved, and food in still water.
pub fn bare(seed: u32, cause: Cause) -> Tank {
    let mut tank = Tank::new(1 << LEVELS, seed);
    let s = tank.side;
    tank.sun = (cause.sun * 255.0) as u8;
    tank.on.sand = cause.sand > 0.0;
    tank.on.life = cause.green > 0.0;
    tank.on.beasts = cause.beasts > 0.0;
    tank.rich = (1.0 + 5.0 * cause.rich + 0.5) as u16;
    let food = tank.rich;
    for i in 0..tank.what.len() {
        let [x, y, z] = tank.place(i);
        let at = [x, y, z].map(|v| (v as f32 + 0.5) / s as f32);
        let lots = lots(at, seed);
        let d = density(at, &lots, cause);
        let layer = cause.sand * (0.3 + 0.25 * lots[1]);
        tank.what[i] = if y == 0 || d > 0.0 {
            ROCK
        } else if d > -layer {
            SAND
        } else {
            tank.food[i] = food;
            WATER
        };
    }
    tank
}

/// The sand of a bare tank slides until it lies.
pub fn settle(tank: &mut Tank) {
    for _ in 0..4 * tank.side {
        tank.tick += 1;
        if tank.fall() == 0 {
            break;
        }
    }
    tank.tick = 0;
    tank.shine();
}

/// The first living cells: any genes at all, in one cell of water in 48.
pub fn sow(tank: &mut Tank) {
    for i in 0..tank.what.len() {
        let h = hash(i as u32, 9, tank.seed ^ 0x50_07);
        if tank.what[i] == WATER && h.is_multiple_of(48) {
            tank.what[i] = LIFE;
            tank.gene[i] = Gene::any(hash(h, 1, tank.seed), tank.on.beasts).0;
            tank.mass[i] = 16 + (chance(h) * 16.0) as u16;
        }
    }
}

/// A tank as the procedure makes it: land, sand that has settled, and life that has lived for
/// `age` steps.
pub fn grown(seed: u32, cause: Cause, age: u32) -> Tank {
    let mut tank = bare(seed, cause);
    if tank.on.sand {
        settle(&mut tank);
    } else {
        tank.shine();
    }
    if tank.on.life {
        sow(&mut tank);
        for _ in 0..age {
            tank.step();
        }
        tank.shine();
    }
    tank
}
