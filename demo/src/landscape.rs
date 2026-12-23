//! The shape and climate of the huge terrain as functions of position. Only
//! operations that are exact in every runtime are used (no trigonometry or
//! powers), so native and wasm agree on every bit.

use crate::{
    params::{BANDS, Param, Params, band},
    terrain::SEA_METRES,
};

/// Metres of climb that cool as much as going from the hottest to the coldest
/// place at sea level.
const LAPSE: f32 = 7500.0;
/// At most one volcano per square of this size.
const VOLCANO_SPACING: f64 = 196_608.0;
const VOLCANO_RADIUS: f64 = 13_000.0;

/// The world is scaled around this place, where the demo starts.
pub const START: [f64; 2] = [2_055_000.0, 2_300_000.0];

pub struct Terrain {
    seed: u32,
    params: Params,
    /// Of the bars of the spectrum.
    strengths: [f64; BANDS],
}

/// What grows and lies on the ground. Everything is 0 to 1 unless noted.
#[derive(Clone, Copy, Debug, Default)]
pub struct Climate {
    /// Ground over the sea in metres, before water covers it.
    pub above: f32,
    /// At sea level; see [`Climate::warmth`].
    pub temperature: f32,
    pub moisture: f32,
    /// About -1 to 1, varying over a kilometre: groves and clearings.
    pub groves: f32,
    pub dunes: f32,
    /// Terraced red rock.
    pub mesa: f32,
    pub swamp: f32,
    pub volcano: f32,
    pub lava: bool,
}

impl Climate {
    /// Temperature at the ground's height.
    pub fn warmth(&self) -> f32 {
        self.temperature - self.above.max(0.0) / LAPSE
    }

    /// Share of broadleaf trees in autumn colours.
    pub fn autumn(&self) -> f32 {
        let warmth = self.warmth();
        ramp32(warmth, 0.4, 0.44) * (1.0 - ramp32(warmth, 0.5, 0.54))
    }

    /// Share of the ground under trees.
    pub fn forest(&self) -> f32 {
        let wet = ramp32(self.moisture + 0.3 * self.groves, 0.42, 0.62);
        let open = 1.0 - self.dunes.max(self.mesa * 0.9).max(self.volcano);
        open * ramp32(self.warmth(), 0.22, 0.32) * wet.max(0.4 * self.swamp)
    }
}

/// Smooth step from 0 at `from` to 1 at `to`.
pub fn ramp(v: f64, from: f64, to: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn ramp32(v: f32, from: f32, to: f32) -> f32 {
    ramp(v as f64, from as f64, to as f64) as f32
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Octaves of noise from `wave` metres down to `last`, each `gain` as high as
/// the one before.
struct Waves {
    seed: u32,
    wave: f64,
    last: f64,
    gain: f64,
}

impl Waves {
    /// The same, `by` times as wide.
    fn wider(&self, by: f64) -> Self {
        waves(self.seed, self.wave * by, self.last * by, self.gain)
    }
}

const fn waves(seed: u32, wave: f64, last: f64, gain: f64) -> Waves {
    Waves {
        seed,
        wave,
        last,
        gain,
    }
}

const WARP_X: Waves = waves(100, 98_304.0, 24_000.0, 0.5);
const WARP_Z: Waves = waves(110, 98_304.0, 24_000.0, 0.5);
const CONTINENTS: Waves = waves(0, 524_288.0, 4096.0, 0.5);
const TEMPERATURE: Waves = waves(200, 655_360.0, 81_920.0, 0.45);
const MOISTURE: Waves = waves(210, 458_752.0, 57_000.0, 0.45);
const ROUGHNESS: Waves = waves(20, 163_840.0, 20_480.0, 0.5);
const RANGES: Waves = waves(40, 81_920.0, 20_480.0, 0.4);
const RIVERS: Waves = waves(50, 98_304.0, 3072.0, 0.5);
const HILLS: Waves = waves(70, 3072.0, 1.0, 0.48);
const MESAS: Waves = waves(240, 9000.0, 281.0, 0.5);
const POOLS: Waves = waves(250, 160.0, 20.0, 0.5);
const GROVES: Waves = waves(220, 1400.0, 350.0, 0.5);

/// Height of the land, in metres, by the continent noise.
const PROFILE: [(f64, f64); 7] = [
    (-1.0, -5000.0),
    (0.0, -8.0),
    (0.03, 14.0),
    (0.18, 130.0),
    (0.4, 420.0),
    (0.65, 1100.0),
    (1.2, 1700.0),
];

fn profile(c: f64) -> f64 {
    let i = (1..PROFILE.len() - 1)
        .find(|&i| c < PROFILE[i].0)
        .unwrap_or(PROFILE.len() - 1);
    let ((c0, h0), (c1, h1)) = (PROFILE[i - 1], PROFILE[i]);
    mix(h0, h1, ((c - c0) / (c1 - c0)).clamp(0.0, 1.0))
}

impl Terrain {
    pub fn new(params: &Params) -> Self {
        Self {
            seed: params.whole(Param::Seed) as u32,
            params: *params,
            strengths: std::array::from_fn(|b| params.strength(b)),
        }
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Ground height in metres, under any water.
    pub fn height(&self, x: f64, z: f64, step: f64) -> f64 {
        self.ground(x, z, step).0
    }

    /// Waves that decide where things are.
    fn sum(&self, w: &Waves, x: f64, z: f64, step: f64) -> f64 {
        self.add(w, [x, z], step, |_| 1.0)
    }

    /// Waves that raise and lower the ground, as strong as the spectrum says.
    fn relief(&self, w: &Waves, x: f64, z: f64, step: f64) -> f64 {
        self.add(w, [x, z], step, |wave| self.strength(wave))
    }

    fn strength(&self, wave: f64) -> f64 {
        self.strengths[band(wave)]
    }

    fn add(&self, w: &Waves, [x, z]: [f64; 2], step: f64, strength: impl Fn(f64) -> f64) -> f64 {
        let (mut sum, mut wave, mut amp) = (0.0, w.wave, 1.0);
        let mut seed = self.seed.wrapping_add(w.seed);
        while wave >= w.last && wave >= 2.0 * step {
            sum += strength(wave) * (amp * noise(x / wave, z / wave, seed));
            (wave, amp, seed) = (wave / 2.0, amp * w.gain, seed.wrapping_add(1));
        }
        sum
    }

    /// Height in metres, and climate. Waves too short for samples `step` metres
    /// apart are left out.
    pub fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate) {
        let set = &self.params;
        let size = set.size();
        let [x, z] = [(x, START[0]), (z, START[1])].map(|(v, c)| c + (v - c) / size);
        let step = step / size;
        // Bending the large features hides that they come from a grid.
        let wx = x + 24_000.0 * self.sum(&WARP_X, x, z, step);
        let wz = z + 24_000.0 * self.sum(&WARP_Z, x, z, step);
        let single = |seed: u32, wave_x: f64, wave_z: f64| {
            noise(x / wave_x, z / wave_z, self.seed.wrapping_add(seed))
        };

        let base = profile(self.relief(&CONTINENTS, wx, wz, step) + 0.12 + set[Param::Land]);
        let temperature =
            0.56 + 0.95 * self.sum(&TEMPERATURE, wx, wz, step) + set[Param::Temperature];
        let mut moisture = 0.5 + 0.95 * self.sum(&MOISTURE, wx, wz, step) + set[Param::Moisture];
        let (volcano, crater) = self.volcano(x, z);
        let calm = ramp(volcano, 0.04, 0.5);

        // Rivers run where a noise crosses zero, in wide valleys.
        let wide = set.scale(Param::RiverSize);
        let river = self.sum(&RIVERS.wider(wide), wx, wz, step).abs() * 98_304.0 * 0.45;
        let valley = (1.0 - ramp(river, 250.0, 4200.0))
            * ramp(base, -30.0, 5.0)
            * calm
            * set[Param::Rivers].min(1.0);
        let dry = ramp(temperature, 0.56, 0.66) * (1.0 - ramp(moisture, 0.34, 0.44));
        let rock = set.scale(Param::RedRockSize);
        let mesa = ramp(single(230, 98_304.0 * rock, 98_304.0 * rock), 0.0, 0.2)
            * ramp(temperature, 0.5, 0.58)
            * (1.0 - ramp(moisture, 0.42, 0.52))
            * set[Param::RedRock].min(1.0);
        let dunes = dry * (1.0 - mesa) * (1.0 - ramp(valley, 0.3, 0.8));
        moisture += 0.3 * valley * valley;

        let rough = ramp(self.sum(&ROUGHNESS, x, z, step), -0.25, 0.35);
        let coast = 0.15 + 0.85 * ramp(base, -150.0, 200.0);
        let hills = (25.0 + 190.0 * rough)
            * coast
            * (1.0 - 0.8 * dunes)
            * calm
            * self.relief(&HILLS, x, z, step)
            * set[Param::Hills];
        let range = ramp(self.sum(&RANGES, wx, wz, step), 0.02, 0.5)
            * ramp(base, -100.0, 250.0)
            * (1.0 - 0.9 * dunes)
            * (1.0 - 0.6 * mesa)
            * calm;
        let peaks = if range > 0.0 {
            range * self.ridges(x, z, step) * set[Param::Mountains]
        } else {
            0.0
        };
        let mut h = base + hills + peaks;

        if dunes > 0.0 {
            // Long crests across the wind.
            let crest = |seed, wave_x: f64, wave_z: f64| {
                let height = if wave_x < 2.0 * step {
                    0.55
                } else {
                    let r = 1.0 - single(seed, wave_x, wave_z).abs();
                    r * r
                };
                self.strength(wave_x) * height
            };
            h += dunes * (60.0 * crest(260, 620.0, 1700.0) + 14.0 * crest(261, 140.0, 330.0));
        }
        if mesa > 0.0 {
            let plateau = 420.0
                * set[Param::RedRock]
                * ramp(self.relief(&MESAS.wider(rock), x, z, step), -0.1, 0.35);
            let layer = (h + plateau) / 45.0;
            let t = layer - layer.floor();
            let terraced = (layer.floor() + 0.2 * t + 0.8 * ramp(t, 0.78, 1.0)) * 45.0;
            h = mix(h, terraced, mesa);
        }
        if valley > 0.0 {
            let floor = 2.5 + 0.8 * (base - 150.0).max(0.0) + 0.12 * hills + 0.5 * peaks;
            h = mix(h, h.min(floor), valley);
            // Coarser samples would show the river as scattered ponds.
            if step < 120.0 {
                h -= 11.0 * set[Param::Rivers] * (1.0 - ramp(river, 70.0, 230.0)) * calm;
            }
        }
        let swamp = ramp(moisture, 0.62, 0.7)
            * ramp(temperature, 0.42, 0.5)
            * (1.0 - ramp(h, 12.0, 60.0))
            * ramp(h, -10.0, 0.0)
            * set[Param::Swamps];
        if swamp > 0.0 {
            let pool = set.scale(Param::SwampSize);
            h = mix(
                h,
                0.7 + 2.6 * self.relief(&POOLS.wider(pool), x, z, step),
                swamp,
            );
        }
        h = (h + crater) * set.height();

        let climate = Climate {
            above: h as f32,
            temperature: temperature as f32,
            moisture: moisture as f32,
            groves: self.sum(&GROVES, x, z, step) as f32,
            dunes: dunes as f32,
            mesa: mesa as f32,
            swamp: swamp as f32,
            volcano: (1.0 - ramp(volcano, 0.35, 0.8)) as f32,
            lava: volcano < 0.045,
        };
        (SEA_METRES + h, climate)
    }

    /// Sharp crests where the noise crosses zero; valleys stay smoother.
    fn ridges(&self, x: f64, z: f64, step: f64) -> f64 {
        let (mut sum, mut wave, mut amp, mut weight) = (0.0, 16_384.0, 3600.0, 1.0);
        for octave in 80..92 {
            let ridge = if wave >= 2.0 * step {
                let r = 1.0 - noise(x / wave, z / wave, self.seed.wrapping_add(octave)).abs();
                r * r
            } else {
                0.5
            };
            sum += self.strength(wave) * (amp * weight * ridge);
            weight *= ridge;
            (wave, amp) = (wave / 2.0, amp * 0.5);
        }
        sum
    }

    /// Distance to the nearest volcano over its radius, at most 1, and what it
    /// adds to the height.
    fn volcano(&self, x: f64, z: f64) -> (f64, f64) {
        let [cx, cz] = [x, z].map(|v| (v / VOLCANO_SPACING).floor());
        let h = hash(cx as i32, cz as i32, self.seed.wrapping_add(300));
        let scale = self.params.scale(Param::VolcanoSize);
        let height = self.params[Param::VolcanoHeight] * scale;
        if h % 100 >= self.params.whole(Param::Volcanoes) as u32 || height == 0.0 {
            return (1.0, 0.0);
        }
        let middle =
            |c: f64, bits: u32| (c + 0.2 + 0.6 * (bits & 255) as f64 / 255.0) * VOLCANO_SPACING;
        let (dx, dz) = (x - middle(cx, h >> 8), z - middle(cz, h >> 16));
        let t = (dx * dx + dz * dz).sqrt() / (VOLCANO_RADIUS * scale);
        if t >= 1.0 {
            return (1.0, 0.0);
        }
        let slope = 3400.0 * (1.0 - t) * (1.0 - t);
        // A lava lake lies in the crater, inside the rim.
        let rim = 3400.0 * 0.91 * 0.91;
        (
            t,
            height
                * if t < 0.09 {
                    rim - 480.0 * (1.0 - ramp(t, 0.045, 0.09))
                } else {
                    slope
                },
        )
    }
}

pub fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (z as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Gradient noise, about -1 to 1.
fn noise(x: f64, z: f64, seed: u32) -> f64 {
    const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
    const GRADIENTS: [(f64, f64); 8] = [
        (1., 0.),
        (D, D),
        (0., 1.),
        (-D, D),
        (-1., 0.),
        (-D, -D),
        (0., -1.),
        (D, -D),
    ];
    // Noise is 0 at grid points. Moving each wave's grid keeps them from meeting
    // in one place, where they would form spikes.
    let shift = (seed % 61) as f64 * 0.618_033_988_75;
    let (x, z) = (x + shift, z + shift * 0.7);
    let (fx, fz) = (x.floor(), z.floor());
    let (xi, zi) = (fx as i32, fz as i32);
    let (u, v) = (x - fx, z - fz);
    let corner = |dx: i32, dz: i32| {
        let (gx, gz) = GRADIENTS[(hash(xi + dx, zi + dz, seed) >> 29) as usize];
        gx * (u - dx as f64) + gz * (v - dz as f64)
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let (s, t) = (fade(u), fade(v));
    1.4 * lerp(
        lerp(corner(0, 0), corner(1, 0), s),
        lerp(corner(0, 1), corner(1, 1), s),
        t,
    )
}
