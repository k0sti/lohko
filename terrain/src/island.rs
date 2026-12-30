//! One island that has every kind of land, made from a number. It is a [`Map`] that nobody drew: the
//! north is cold and the south hot, one side is wet and the other dry, and between them are
//! mountains, a volcano, red rock and a swamp. Around it is only sea. Coasts and borders wind by
//! noise, so that each number gives another island.
//!
//! As the rest of the land it only adds, multiplies, divides and takes roots, so that every computer
//! makes the same one.

use crate::{
    drawn::{CELL, Cause, Map, River},
    landscape::{hash, noise, ramp},
};

/// How far its coast can be from its middle, in metres. It winds around that by about a quarter.
pub const RADIUS: [i32; 2] = [2000, 12_000];

/// Where it goes from one number to the next, as pairs of a place and a number.
fn along(at: f64, knots: &[[f64; 2]]) -> f64 {
    let mut value = knots[0][1];
    for pair in knots.windows(2) {
        let [[from, _], [to, next]] = [pair[0], pair[1]];
        value += (next - value) * ramp(at, from, to);
    }
    value
}

/// From the coldest to the hottest: ice, needle trees, a mild land, and heat.
const WARM: [[f64; 2]; 8] = [
    [-1.0, 0.12],
    [-0.62, 0.16],
    [-0.5, 0.35],
    [-0.3, 0.36],
    [-0.16, 0.5],
    [0.14, 0.52],
    [0.28, 0.72],
    [1.0, 0.78],
];
/// From the driest to the wettest.
const WET: [[f64; 2]; 6] = [
    [-1.0, 0.24],
    [-0.28, 0.3],
    [-0.12, 0.45],
    [0.14, 0.46],
    [0.28, 0.62],
    [1.0, 0.66],
];

struct Island {
    seed: u32,
    /// In metres.
    radius: f64,
    /// The wet side is in the east, or in the west with -1.
    side: f64,
    /// By this the cold is not right in the north: the sine and cosine of the angle.
    turned: [f64; 2],
}

impl Island {
    fn noise(&self, x: f64, z: f64, what: u32) -> f64 {
        noise(x, z, self.seed.wrapping_add(8000 + what))
    }

    /// -1 to 1, by chance.
    fn chance(&self, what: u32) -> f64 {
        let h = hash(what as i32, 5, self.seed.wrapping_add(8200));
        f64::from(h >> 12 & 0xffff) / 32_767.5 - 1.0
    }

    /// Where a place is from dry to wet and from cold to hot.
    fn climate(&self, [x, z]: [f64; 2]) -> [f64; 2] {
        let [s, c] = self.turned;
        [(x * c + z * s) * self.side, z * c - x * s]
    }

    /// The other way around.
    fn place(&self, [u, v]: [f64; 2]) -> [f64; 2] {
        let ([s, c], u) = (self.turned, u * self.side);
        [u * c - v * s, v * c + u * s]
    }

    /// The middle of a region, a little elsewhere on each island.
    fn about(&self, [u, v]: [f64; 2], what: u32) -> [f64; 2] {
        [
            u + 0.09 * self.chance(what),
            v + 0.07 * self.chance(what + 1),
        ]
    }

    /// How far a place is from the coast, on land above 0. Here and below places are from the
    /// middle, and all is in parts of the radius.
    fn inland(&self, [x, z]: [f64; 2]) -> f64 {
        let far = (x * x + z * z).sqrt();
        let [i, j] = [x, z].map(|v| v / far.max(0.01));
        // Large bays and capes follow from the direction, and small ones from the place.
        let coast = 0.95
            + 0.24 * self.noise(1.3 * i + 40.5, 1.3 * j + 40.5, 0)
            + 0.12 * self.noise(3.1 * i + 40.5, 3.1 * j + 40.5, 1)
            + 0.10 * self.noise(5.0 * x, 5.0 * z, 2)
            + 0.04 * self.noise(16.0 * x, 16.0 * z, 3);
        coast - far
    }

    /// 1 around a place, and 0 from `radius` on.
    fn patch(&self, [x, z]: [f64; 2], middle: [f64; 2], radius: f64) -> f64 {
        let (dx, dz) = (x - middle[0], z - middle[1]);
        1.0 - ramp((dx * dx + dz * dz).sqrt() / radius, 0.75, 1.0)
    }

    fn cause(&self, at: [f64; 2]) -> Cause {
        let [x, z] = at;
        let inland = self.inland(at);
        // `u` goes from dry to wet and `v` from cold to hot, both a little off their straight way.
        let off = |what: u32| {
            0.21 * self.noise(2.3 * x, 2.3 * z, what)
                + 0.05 * self.noise(8.0 * x, 8.0 * z, what + 1)
        };
        let [u, v] = self.climate(at);
        let own = [u + off(10), v + off(12)];
        let [u, v] = own;

        let swamp = self.patch(own, self.about([0.5, 0.04], 1), 0.24);
        let red = self.patch(own, self.about([-0.5, 0.22], 3), 0.25);
        let peak = self.about([-0.5, -0.17], 5);
        let volcano = self.patch(own, peak, 0.2);
        let sand = self.patch(own, [-0.42, 0.62], 0.42) * (1.0 - red);
        // From side to side, not as far as the coasts.
        let ridge = (1.0 - ramp((v + 0.2 + 0.2 * u).abs(), 0.03, 0.2))
            * (1.0 - ramp((u + 0.02).abs(), 0.22, 0.5));

        let temperature = along(v, &WARM);
        let temperature = temperature + (0.55 - temperature) * swamp * 0.8;
        // The sea is frozen only by the cold coast.
        let temperature = temperature + (0.5 - temperature) * ramp(-inland, 0.06, 0.25);
        // Needle trees and ice need no dry side.
        let cold = 1.0 - ramp(temperature, 0.38, 0.48);
        let moisture = along(u, &WET);
        let moisture = moisture + (0.62 - moisture) * cold;
        let hot = ramp(temperature, 0.56, 0.66);
        let red = red * (1.0 - cold);

        let height = if inland <= 0.0 {
            -6.0 - 90.0 * ramp(-inland, 0.0, 0.2)
        } else {
            let hills = 0.5 + 0.5 * self.noise(6.0 * x, 6.0 * z, 20);
            let peaks = 1.0 - self.noise(7.0 * x, 7.0 * z, 21).abs();
            let level = 5.0 + 14.0 * ramp(inland, 0.0, 0.2);
            let level = level
                + 34.0 * hills * ramp(inland, 0.08, 0.35)
                + 50.0 * red * ramp(inland, 0.0, 0.15)
                + ridge * (180.0 + 420.0 * peaks) * ramp(inland, 0.05, 0.4);
            let (dx, dz) = (u - peak[0], v - peak[1]);
            let cone = (1.0 - (dx * dx + dz * dz).sqrt() / 0.22).max(0.0);
            let level = level + 520.0 * cone * cone.sqrt() * ramp(inland, 0.0, 0.25);
            level + (4.0 - level) * swamp
        };
        Cause {
            height: height as f32,
            temperature: temperature as f32,
            moisture: moisture as f32,
            water: if inland <= 0.0 { 1.0 } else { 0.0 },
            sand: (sand * hot) as f32,
            red_rock: red as f32,
            swamp: (swamp * ramp(inland, 0.0, 0.06)) as f32,
            volcano: volcano as f32,
        }
    }

    /// From the foot of the mountains to the sea. `None` if it doesn't get there.
    fn river(&self, from: [f64; 2], to: [f64; 2], what: u32) -> Option<Vec<[f64; 2]>> {
        const STEP: f64 = 0.03;
        let far = (to[0] * to[0] + to[1] * to[1]).sqrt();
        let to = to.map(|v| v / far);
        let mut line = Vec::new();
        for n in 0..60 {
            let on = f64::from(n) * STEP;
            let wind = 0.16 * self.noise(2.6 * on, 0.5, what) * ramp(on, 0.0, 0.3);
            let at = self.place([
                from[0] + on * to[0] - wind * to[1],
                from[1] + on * to[1] + wind * to[0],
            ]);
            line.push(at);
            if self.inland(at) < -0.04 {
                return Some(line);
            }
        }
        None
    }
}

/// An island for a seed. `middle` is in metres from the corner of the world, and so is the radius,
/// which is kept within [`RADIUS`].
///
/// None if it does not fit into the world there.
pub fn island(seed: u32, middle: [i32; 2], radius: i32) -> Option<Map> {
    let radius = radius.clamp(RADIUS[0], RADIUS[1]);
    let mut own = Island {
        seed,
        radius: f64::from(radius),
        side: 1.0,
        turned: [0.0, 1.0],
    };
    if own.chance(20) < 0.0 {
        own.side = -1.0;
    }
    // By up to 37 degrees: with half of the tangent, no sine is needed.
    let half_angle = own.chance(21) / 3.0;
    let whole = 1.0 + half_angle * half_angle;
    own.turned = [
        2.0 * half_angle / whole,
        (1.0 - half_angle * half_angle) / whole,
    ];
    // Its coast is nowhere farther out than this, and there is sea around it.
    let half = (radius + radius / 2) / 512 + 1;
    let corner = middle.map(|v| (v.div_euclid(512) - half) * 512);
    let wide = 2 * half * 512 / CELL;
    let place = |at: [i32; 2]| {
        [0, 1].map(|a| f64::from(corner[a] + at[a] * CELL + CELL / 2 - middle[a]) / own.radius)
    };
    let cells = (0..wide).flat_map(|z| (0..wide).map(move |x| [x, z]));
    let cells = cells.map(|at| own.cause(place(at))).collect();
    let rivers = [
        ([0.2, -0.02], [0.9, 0.42], 30),
        ([0.0, 0.1], [0.12, 1.0], 31),
        ([0.3, -0.44], [0.6, -0.8], 32),
    ];
    let rivers = rivers.into_iter().filter_map(|(from, to, what)| {
        let line = own.river(from, to, what)?;
        let place = |at: [f64; 2]| [0, 1].map(|a| middle[a] + (at[a] * own.radius) as i32);
        Some(River {
            radius: 13 + (hash(what as i32, 3, seed) % 9) as i32,
            line: line.into_iter().map(place).collect(),
            ..River::default()
        })
    });
    let map = Map::new(corner, wide as usize, cells, seed, 0.6)?;
    Some(map.with_rivers(rivers.collect()).alone())
}
