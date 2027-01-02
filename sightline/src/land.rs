//! Land without an end, in the manner of the gorge: rivers between cliffs, woods, mountains with
//! snow, and caves. Each cell follows from its place alone, so tiles can be made in any order,
//! anywhere, and again.

use crate::world::{HEIGHT, Key, Tile, WIDE};

pub const SEA: i32 = 19;
const ROCK: u8 = 1;
const GRASS: u8 = 4;
const SAND: u8 = 6;
const WATER: u8 = 7;
const WOOD: u8 = 8;
const SNOW: u8 = 12;
const CRYSTAL: u8 = 13;
const EARTH: u8 = 14;

pub struct Land {
    pub seed: u32,
}

/// What is the same for all cells of a column.
#[derive(Clone, Copy, Default)]
pub struct Column {
    pub top: i32,
    snow: bool,
    grass: u8,
    earth: bool,
    bend: f32,
    chance: f32,
}

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x1656_67b1) ^ (y as u32).wrapping_mul(0x27d4_eb2f) ^ seed.wrapping_mul(0x9e37_79b9);
    n = (n ^ n >> 15).wrapping_mul(0x85eb_ca77);
    n = (n ^ n >> 13).wrapping_mul(0xc2b2_ae3d);
    n ^ n >> 16
}

fn part(n: u32) -> f32 {
    n as f32 * (1. / 4294967296.)
}

fn mix(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}

fn ease(a: f32, b: f32, v: f32) -> f32 {
    let v = ((v - a) / (b - a)).clamp(0., 1.);
    v * v * (3. - 2. * v)
}

/// The cell of a grid `scale` wide, and how far in it.
fn cell(x: i32, scale: f32) -> (i32, f32) {
    // Exact far away too.
    let v = x as f64 / scale as f64;
    let i = v.floor();
    (i as i32, (v - i) as f32)
}

impl Land {
    /// Between -0.5 and 0.5.
    fn noise(&self, x: i32, z: i32, scale: f32) -> f32 {
        let ((i, a), (j, b)) = (cell(x, scale), cell(z, scale));
        let seed = self.seed ^ scale.to_bits();
        let at = |i, j| part(hash(i, j, seed));
        let (a, b) = (a * a * (3. - 2. * a), b * b * (3. - 2. * b));
        mix(mix(at(i, j), at(i + 1, j), a), mix(at(i, j + 1), at(i + 1, j + 1), a), b) - 0.5
    }

    fn deep(&self, x: i32, y: i32, z: i32, scale: f32, which: u32) -> f32 {
        let ((i, a), (k, b), (j, c)) = (cell(x, scale), cell(y, scale * 0.55), cell(z, scale));
        let at = |i, k: i32, j| part(hash(i, j, self.seed ^ which.wrapping_add(k as u32 * 7919)));
        let [a, b, c] = [a, b, c].map(|v| v * v * (3. - 2. * v));
        let layer = |k| mix(mix(at(i, k, j), at(i + 1, k, j), a), mix(at(i, k, j + 1), at(i + 1, k, j + 1), a), c);
        mix(layer(k), layer(k + 1), b) - 0.5
    }

    /// Coarse levels leave out what is smaller than their cells.
    pub fn column(&self, x: i32, z: i32, level: u8) -> Column {
        let n = |scale| self.noise(x, z, scale);
        let grain = if level < 2 { n(3.1) * 3.5 + if level == 0 { n(1.3) * 1.6 } else { 0. } } else { 0. };
        let rough = n(12.) * 12. + if level < 3 { n(6.) * 6. } else { 0. } + grain;
        // Rivers are where two hills of a noise meet, so they never end.
        let river = (n(330.) * 0.66 + n(120.) * 0.26 + n(41.) * 0.08).abs() * 330.;
        let bank = river - 8. + n(9.) * 6.;
        let sides = ((river + rough * 0.8 - 24.) / 26.).clamp(0., 1.);
        let mountains = ease(0.04, 0.24, n(710.) * 0.75 + n(260.) * 0.25) * ((river - 24.) / 90.).clamp(0., 1.);
        let height = 19. + bank.clamp(-5., 18.) * 0.5 + grain * 0.5
            + sides * (15. + n(31.) * 20. + n(150.) * 26. + rough)
            + mountains * (38. + n(64.) * 34. + n(22.) * 34. + rough);
        let top = (height as i32).clamp(8, 112);
        let moss = n(7.3) + 0.5;
        let grass = if top <= SEA + 2 {
            SAND
        } else if moss > 0.19 || sides < 0.5 {
            GRASS + (moss > 0.63) as u8
        } else {
            0
        };
        Column {
            top,
            snow: height > 72. + rough * 0.6,
            grass,
            earth: top > SEA + 2 && moss > 0.32,
            bend: 5. * n(20.) + n(4.) * 1.8,
            chance: part(hash(x, z, self.seed ^ 77)),
        }
    }

    pub fn ground(&self, c: &Column, y: i32) -> u8 {
        if y > c.top {
            return if y <= SEA { WATER } else { ROCK };
        }
        if y == c.top {
            if c.snow {
                return SNOW;
            }
            if c.grass != 0 {
                return c.grass;
            }
        }
        if y >= c.top - 2 && c.earth && !c.snow {
            return EARTH;
        }
        match (y as f32 + c.bend) as i32 % 14 {
            0 | 1 => 3,
            2..7 => 2,
            _ => ROCK,
        }
    }

    /// Bits of air in the ground, for a column between four of a lattice.
    fn caves(near: [&[[f32; 2]; 34]; 4], a: f32, b: f32, level: u8) -> u128 {
        let mut out = 0;
        let between = |k: usize| -> [f32; 2] {
            std::array::from_fn(|n| mix(mix(near[0][k][n], near[1][k][n], a), mix(near[2][k][n], near[3][k][n], a), b))
        };
        let mut low = between(0);
        for k in 0..32 {
            let high = between(k + 1);
            // The smallest it can be here. Most of the ground is far from any cave.
            if (0..2).all(|n| low[n].abs().min(high[n].abs()) < 0.09 || low[n] * high[n] < 0.) {
                for i in 0..4 >> level {
                    let y = ((i << level) + ((1 << level) >> 1)) as f32;
                    let [p, q] = [0, 1].map(|n| mix(low[n], high[n], y / 4.));
                    if p * p + q * q < 0.0052 {
                        out |= 1 << (((k as i32 * 4) >> level) + i);
                    }
                }
            }
            low = high;
        }
        out
    }

    pub fn tile(&self, key: Key) -> Tile {
        let (level, tx, tz) = key;
        let (size, half) = (1 << level, (1 << level) >> 1);
        let corner = (tx * 64, tz * 64);
        let place = |i: usize, corner: i32| ((corner + i as i32 - 1) * size) + half;
        let tall = HEIGHT >> level;
        let below = |y: i32| -> u128 {
            // Cells with their middle no higher than y.
            let n = ((y - half).div_euclid(size) + 1).clamp(0, tall);
            if n == 128 { !0 } else { (1 << n) - 1 }
        };
        let mut all = vec![Column::default(); WIDE * WIDE];
        let mut bits = vec![0u128; WIDE * WIDE];
        // Caves are worked out every fourth finest cell. Far away, they can't be seen.
        let hollow = level < 2;
        let (fx, fz) = ((corner.0 * size - size).div_euclid(4), (corner.1 * size - size).div_euclid(4));
        let many = (WIDE as i32 * size / 4 + 3) as usize;
        let lattice: Vec<[[f32; 2]; 34]> = if hollow {
            (0..many * many)
                .map(|i| {
                    let (x, z) = ((fx + (i % many) as i32) * 4, (fz + (i / many) as i32) * 4);
                    std::array::from_fn(|k| [61., 47.].map(|s| self.deep(x, k as i32 * 4, z, s, s as u32)))
                })
                .collect()
        } else {
            vec![]
        };
        // What is not ground: plants and crystals, by column and height.
        let mut more: Vec<(u32, u8)> = Vec::new();
        for i in 0..WIDE * WIDE {
            let (x, z) = (place(i % WIDE, corner.0), place(i / WIDE, corner.1));
            let c = self.column(x, z, level);
            let mut solid = below(c.top);
            if hollow {
                let (lx, lz) = (x - fx * 4, z - fz * 4);
                let at = (lx as usize >> 2) + many * (lz as usize >> 2);
                let near = [at, at + 1, at + many, at + many + 1].map(|i| &lattice[i]);
                let caves = Self::caves(near, (lx & 3) as f32 / 4., (lz & 3) as f32 / 4., level) & !below(11);
                // Under a river, the ground holds.
                if c.top > SEA + 3 {
                    solid &= !caves;
                }
                if level == 0 && c.chance > 0.985 {
                    let floors = solid << 1 & caves & !below(SEA);
                    if floors != 0 {
                        let y = floors.trailing_zeros();
                        for y in y..(y + 1 + (c.chance * 4096.) as u32 % 5).min(128) {
                            if solid >> y & 1 == 0 {
                                solid |= 1 << y;
                                more.push((i as u32 | y << 16, CRYSTAL));
                            }
                        }
                    }
                }
            }
            solid |= below(SEA);
            if level == 0 && c.chance > 0.91 && c.chance < 0.97 && matches!(c.grass, 4 | 5) && !c.snow && solid >> c.top & 1 == 1 {
                solid |= 1 << (c.top + 1);
                more.push((i as u32 | (c.top as u32 + 1) << 16, if c.chance > 0.965 { 15 } else { 5 }));
            }
            (all[i], bits[i]) = (c, solid);
        }
        self.trees(key, &mut bits, &mut more);
        more.sort_unstable_by_key(|m| m.0);
        Tile::new(key, &bits, |x, y, z| {
            let i = x + 1 + WIDE * (z + 1);
            if let Ok(at) = more.binary_search_by_key(&(i as u32 | (y as u32) << 16), |m| m.0) {
                return more[at].1;
            }
            let y = y * size + half;
            let c = &all[i];
            // The uppermost of a coarse column stands for the surface.
            self.ground(c, if y <= c.top && y + size > c.top { c.top } else { y })
        })
    }

    /// One tree may grow in each 7 x 7 columns. It is worked out from its root wherever a part of it is.
    fn trees(&self, key: Key, bits: &mut [u128], more: &mut Vec<(u32, u8)>) {
        let (level, tx, tz) = key;
        let (size, half) = (1i32 << level, (1i32 << level) >> 1);
        let corner = ((tx * 64 - 1) * size, (tz * 64 - 1) * size);
        let wide = WIDE as i32 * size;
        let from = ((corner.0 - 5).div_euclid(7), (corner.1 - 5).div_euclid(7));
        let to = ((corner.0 + wide + 5).div_euclid(7), (corner.1 + wide + 5).div_euclid(7));
        for bz in from.1..=to.1 {
            for bx in from.0..=to.0 {
                let h = hash(bx, bz, self.seed ^ 991);
                let (x, z) = (bx * 7 + (h % 7) as i32, bz * 7 + (h >> 8) as i32 % 7);
                if part(h.wrapping_mul(0x9e37_79b9)) > 0.62 + self.noise(x, z, 57.) * 1.1 {
                    continue;
                }
                let c = self.column(x, z, 0);
                if !matches!(c.grass, 4 | 5) || c.snow || c.top > 84 {
                    continue;
                }
                let (height, leaves) = match h >> 16 & 15 {
                    0 => (12, 11),
                    1..7 => (15, 10),
                    _ => (10 + (h >> 20 & 3) as i32, 9),
                };
                let first = |v: i32, corner: i32| (v - corner).div_euclid(size);
                let root = (first(x, corner.0), first(z, corner.1));
                let around = 4 / size + (level > 0) as i32;
                for iz in (root.1 - around).max(0)..=(root.1 + around).min(WIDE as i32 - 1) {
                    for ix in (root.0 - around).max(0)..=(root.0 + around).min(WIDE as i32 - 1) {
                        // The cell of the root is always part of it, or far trees would be lost.
                        let (mut dx, mut dz) = (corner.0 + ix * size + half - x, corner.1 + iz * size + half - z);
                        if level > 0 && (ix, iz) == root {
                            (dx, dz) = (0, 0);
                        }
                        let r = ((dx * dx + dz * dz) as f32).sqrt();
                        if r > 5. {
                            continue;
                        }
                        let i = (ix + iz * WIDE as i32) as usize;
                        for y in (c.top + 1 - half).div_euclid(size).max(0)..=(c.top + height).div_euclid(size).min((HEIGHT >> level) - 1) {
                            let up = y * size + half - c.top;
                            let skirt = if (height - up).rem_euclid(4) == 3 && level == 0 { 0.58 } else { 1. };
                            let width = ((height - up) as f32 * 0.26 + 0.55) * skirt;
                            let trunk = r == 0. && up < height - 2 && level == 0;
                            let crown = up >= 3 && up <= height && (r < width + part(hash(x + dx + up * 31, z + dz, 5)) * 0.74 || r == 0.);
                            if (trunk || crown) && bits[i] >> y & 1 == 0 {
                                bits[i] |= 1 << y;
                                more.push((i as u32 | (y as u32) << 16, if trunk { WOOD } else { leaves }));
                            }
                        }
                    }
                }
            }
        }
    }
}
