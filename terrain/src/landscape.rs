//! The shape and climate of the huge terrain as functions of position. Only
//! operations that are exact in every runtime are used (no trigonometry or
//! powers), so native and wasm agree on every bit.

use std::{
    cell::{Cell, OnceCell},
    collections::HashMap,
    sync::{Arc, RwLock},
};

use crate::{
    city::{self, City, Cover, Kind},
    drawn::{Cause, Map, Place, Town},
    inlay::Inlay,
    params::{BANDS, Biome, Param, Params, TRAITS, Trait, band},
    plan::{self, Drawn, Peopled, Plan, Round},
    props::{self, Props},
    real::Real,
    spots::Spot,
    terrain::SEA_METRES,
};

/// Metres of climb that cool as much as going from the hottest to the coldest
/// place at sea level.
pub(crate) const LAPSE: f32 = 7500.0;
/// At most one volcano per square of this size.
const VOLCANO_SPACING: f64 = 196_608.0;
const VOLCANO_RADIUS: f64 = 13_000.0;
/// Within so many metres around towns and clearings the ground goes over from smooth to rough.
const CALM: [f64; 2] = [40.0, 160.0];

/// The world is scaled around this place, where the demo starts.
pub const START: [f64; 2] = [2_055_000.0, 2_300_000.0];

/// A region where no tree or building stands, and into which none reaches. In metres from the corner of the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearing {
    pub middle: [f64; 2],
    /// Half of its width and depth, or how far it reaches all around if it is round.
    pub half: [f64; 2],
    pub round: bool,
}

impl Clearing {
    /// Does something that reaches so far around a place come into it?
    pub fn meets(&self, [x, z]: [f64; 2], reach: f64) -> bool {
        let off = [x - self.middle[0], z - self.middle[1]].map(f64::abs);
        if self.round {
            return off[0].hypot(off[1]) < self.half[0] + reach;
        }
        let [x, z] = [0, 1].map(|a| (off[a] - self.half[a]).max(0.0));
        x.hypot(z) < reach
    }

    /// How many metres it is to a place outside of it, 0 inside.
    fn away(&self, [x, z]: [f64; 2]) -> f64 {
        let off = [x - self.middle[0], z - self.middle[1]].map(f64::abs);
        if self.round {
            return (off[0].hypot(off[1]) - self.half[0]).max(0.0);
        }
        let [x, z] = [0, 1].map(|a| (off[a] - self.half[a]).max(0.0));
        x.hypot(z)
    }

    /// Does a box come into it, with this middle and half of its width and depth?
    pub fn meets_box(&self, middle: [f64; 2], half: [f64; 2]) -> bool {
        let off = [0, 1].map(|a| ((middle[a] - self.middle[a]).abs() - half[a]).max(0.0));
        if self.round {
            return off[0].hypot(off[1]) < self.half[0];
        }
        off[0] < self.half[0] && off[1] < self.half[1]
    }
}

pub struct Terrain {
    seed: u32,
    params: Params,
    /// Where no biome differs.
    usual: Blend,
    biomes: [Blend; Biome::ALL.len()],
    /// Do any?
    differ: bool,
    pub inlay: Option<Arc<dyn Inlay>>,
    /// Those that were looked for, by their square.
    cities: RwLock<Settled>,
    /// What holds up rocks that would float.
    props: Props,
    /// The plans of towns that have their own.
    drawn: Vec<Drawn>,
    pub clearings: Vec<Clearing>,
    /// Cities that someone has put there, where the seed has none.
    pub towns: Vec<City>,
    /// Where somebody drew what the land is like.
    map: Option<Arc<Map>>,
}

/// What was found in squares of a grid, if anything.
type Settled = HashMap<(Settling, [i32; 2]), Option<City>>;

/// What stands in the squares of a grid: cities in large ones and villages in small ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Settling {
    City,
    Village,
}

/// Settings where biomes meet.
#[derive(Clone, Copy)]
struct Blend {
    /// Of the bars of the spectrum.
    strengths: [f64; BANDS],
    traits: [f64; TRAITS.len()],
}

impl Blend {
    fn strength(&self, wave: f64) -> f64 {
        self.strengths[band(wave)]
    }
}

/// Where to take the noise that shapes the ground.
#[derive(Clone, Copy)]
enum Level<'a> {
    /// Without regard to height.
    Flat,
    /// This high over the sea, as wide as the noise.
    At(f64, &'a Memory),
    /// The same with waves shorter than some as low or as high as they can be. The
    /// ground is between the two.
    Lowest(f64, f64, &'a Memory),
    Highest(f64, f64, &'a Memory),
}

/// Hardly any noise is farther from 0.
const MOST: f64 = 1.1;

impl Level<'_> {
    fn noise(self, x: f64, z: f64, [wave_x, wave_z]: [f64; 2], seed: u32) -> f64 {
        match self {
            Self::Flat => noise(x / wave_x, z / wave_z, seed),
            Self::Lowest(_, from, _) if wave_x < from => -MOST,
            Self::Highest(_, from, _) if wave_x < from => MOST,
            Self::At(y, memory) | Self::Lowest(y, _, memory) | Self::Highest(y, _, memory) => {
                memory.noise([x, y, z], [wave_x, wave_z], seed)
            }
        }
    }

    /// 1 where the noise crosses zero, falling to 0.
    fn crest(self, x: f64, z: f64, waves: [f64; 2], seed: u32) -> f64 {
        match self {
            Self::Lowest(_, from, _) if waves[0] < from => 0.0,
            Self::Highest(_, from, _) if waves[0] < from => 1.0,
            _ => {
                let r = 1.0 - self.noise(x, z, waves, seed).abs().min(1.0);
                r * r
            }
        }
    }
}

/// Noise on one vertical line. Between two layers of its grid it depends on height
/// alone, so what the corners give is kept.
struct Memory(Vec<Cell<Between>>);

#[derive(Clone, Copy)]
struct Between {
    seed: u32,
    wave: f64,
    layer: i32,
    /// Of the layers under and over: noise in the layer, and change going up.
    layers: [(f64, f64); 2],
}

impl Memory {
    const SLOTS: usize = 64;

    fn new() -> Self {
        let none = Between {
            seed: 0,
            wave: 0.0,
            layer: 0,
            layers: [(0.0, 0.0); 2],
        };
        Self(vec![Cell::new(none); Self::SLOTS])
    }

    /// Noise that is the same as [`noise`] where y is 0.
    fn noise(&self, [x, y, z]: [f64; 3], [wave_x, wave_z]: [f64; 2], seed: u32) -> f64 {
        let y = y / wave_x;
        let below = floor(y);
        let layer = below as i32;
        let slot = &self.0[(seed as usize * 23 + band(wave_x)) % Self::SLOTS];
        let mut kept = slot.get();
        if (kept.seed, kept.wave, kept.layer) != (seed, wave_x, layer) {
            let of = |up: i32| layer_noise(x / wave_x, z / wave_z, seed, (layer + up) as u32);
            kept = Between {
                seed,
                wave: wave_x,
                layer,
                layers: [of(0), of(1)],
            };
            slot.set(kept);
        }
        let v = y - below;
        let t = v * v * v * (v * (v * 6.0 - 15.0) + 10.0);
        let [(a, up_a), (b, up_b)] = kept.layers;
        let (a, b) = (a + up_a * v, b + up_b * (v - 1.0));
        a + (b - a) * t
    }
}

/// What shapes the ground at a place, but does not change going up.
struct Site {
    /// In the usual size of the world, as the step.
    x: f64,
    z: f64,
    step: f64,
    blend: Blend,
    base: f64,
    crater: f64,
    calm: f64,
    river: f64,
    valley: f64,
    mesa: f64,
    dunes: f64,
    /// Heights of hills and mountains.
    hills: f64,
    range: f64,
    boggy: f64,
    /// How much of the ground is that of a city, and how high that is, in metres over the sea.
    town: Option<(f64, f64)>,
    drawn: Option<Place>,
    /// How rough a map with heights of its own is there, 0 to 1: see [`Terrain::wildness`].
    wild: f64,
    climate: Climate,
    kept: Kept,
}

/// What was worked out for a site already. All of it stays the same going up.
#[derive(Default)]
struct Kept {
    /// See [`Terrain::land`], if that has no overhangs.
    land: OnceCell<(f64, f64)>,
    /// See [`Terrain::shares`].
    shares: OnceCell<[f64; 2]>,
    /// See [`Terrain::boulders`].
    boulders: OnceCell<f64>,
}

/// The ground on a vertical line: how far it is into the ground, in steps, at some
/// numbers of steps from the bottom of the world, from the top down. Straight between
/// them; above is air and below is ground.
pub struct Profile(Vec<(i32, f32)>);

impl Profile {
    /// Steps into the ground, below 0 in the air.
    pub fn depth(&self, at: i32) -> f32 {
        let points = &self.0;
        let next = points.partition_point(|p| p.0 >= at);
        let beyond = |(k, depth): (i32, f32)| depth + (k - at) as f32;
        if next == 0 {
            return beyond(points[0]);
        }
        let (k0, d0) = points[next - 1];
        match points.get(next) {
            Some(&(k1, d1)) => d0 + (d1 - d0) * ((k0 - at) as f32 / (k0 - k1) as f32),
            None => beyond((k0, d0)),
        }
    }

    /// The same with ground wherever it is lower than so many steps.
    fn or_under(self, high: f64) -> Self {
        let near = high.floor() as i32;
        let mut at: Vec<i32> = self.0.iter().map(|p| p.0).collect();
        at.extend(near - 4..=near + 5);
        at.sort_unstable_by(|a, b| b.cmp(a));
        at.dedup();
        let deep = |k: i32| self.depth(k).max((high - f64::from(k)) as f32);
        Self(at.into_iter().map(|k| (k, deep(k))).collect())
    }

    /// The same without ground over air that has fewer steps.
    fn without_slivers(self, least: f64) -> Self {
        self.without_runs(|low, high| high - low < least)
    }

    /// The same without ground over air that is all between two heights.
    fn without(self, from: f64, to: f64) -> Self {
        self.without_runs(|low, high| low >= from && high <= to)
    }

    fn without_runs(mut self, out: impl Fn(f64, f64) -> bool) -> Self {
        let surfaces: Vec<f64> = self.surfaces().collect();
        for w in surfaces
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|w| out(w[1], w[0]))
        {
            for (k, depth) in &mut self.0 {
                if (w[1]..=w[0]).contains(&f64::from(*k)) {
                    *depth = depth.min(-0.01);
                }
            }
        }
        self
    }

    /// Where ground and air meet, in steps from the bottom of the world, from the
    /// top down. The first is a top, the next a ceiling and so on.
    pub fn surfaces(&self) -> impl Iterator<Item = f64> + '_ {
        let (first, last) = (self.0[0], self.0[self.0.len() - 1]);
        let over = (first.1 > 0.0).then_some(first.0 as f64 + first.1 as f64);
        let under = (last.1 <= 0.0).then_some(last.0 as f64 + last.1 as f64);
        let between = self.0.windows(2).filter_map(|w| {
            let [(k0, d0), (k1, d1)] = [w[0], w[1]];
            ((d0 > 0.0) != (d1 > 0.0))
                .then(|| k0 as f64 - (k0 - k1) as f64 * (d0 / (d0 - d1)) as f64)
        });
        over.into_iter().chain(between).chain(under)
    }
}

/// Steps that change the height, one after another: see [`Terrain::cut`].
pub const HEIGHTS: usize = 9;

/// The generator taken apart at one place.
pub struct Cut {
    /// How far the place is bent, in metres.
    pub bend: f64,
    pub temperature: f64,
    pub moisture: f64,
    pub biome: Biome,
    /// Over the sea in metres after land, hills, mountains, dunes, plateaus, rivers,
    /// pools, volcanoes and the height of everything.
    pub heights: [f64; HEIGHTS],
    /// How much each of them acts here, 0 to 1.
    pub shares: [f64; HEIGHTS],
    /// Where ground and air meet, over the sea in metres, from the top down.
    pub surfaces: Vec<f64>,
}

/// Shares of the biomes at a place, together 1.
type Shares = [f64; Biome::ALL.len()];

/// A biome that takes its share of what others have.
fn taken(shares: &mut Shares, biome: Biome, share: f64) {
    shares.iter_mut().for_each(|s| *s *= 1.0 - share);
    shares[biome as usize] = share;
}

/// By temperature and moisture without rivers. `red` and `swamp` are the shares
/// that red rock, and then swamps, take first.
fn shares(temperature: f64, moisture: f64, red: f64, swamp: f64) -> Shares {
    let mut shares = [0.0; Biome::ALL.len()];
    let mut rest = 1.0;
    let mut take = |biome: Biome, share: f64| {
        shares[biome as usize] = rest * share;
        rest *= 1.0 - share;
    };
    let hot = ramp(temperature, 0.56, 0.66);
    let wet = ramp(moisture, 0.42, 0.54);
    take(Biome::RedRock, red);
    take(Biome::Desert, hot * (1.0 - ramp(moisture, 0.34, 0.44)));
    take(Biome::Swamp, swamp);
    take(Biome::Tundra, 1.0 - ramp(temperature, 0.22, 0.32));
    take(Biome::Jungle, hot * wet);
    take(Biome::Savanna, hot);
    take(Biome::Steppe, 1.0 - wet);
    take(Biome::Taiga, 1.0 - ramp(temperature, 0.38, 0.48));
    take(Biome::Forest, 1.0);
    shares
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
    /// How high fresh water is here in metres over the sea, or would be if the ground were lower, in
    /// a lake or river and right beside it.
    pub fresh: Option<f32>,
    /// How white its water is at the foot of a fall, 0 to 1.
    pub foam: f32,
    /// How much a boulder adds to the ground here, in metres. None where boulders aren't part of the
    /// ground but lie on it, as [`crate::plants`] has them.
    pub boulder: Option<f32>,
    /// How high dirt is here that holds up a rock, in metres over the sea.
    pub prop: Option<f32>,
    /// The one with the largest share.
    pub biome: Biome,
    /// Times the usual number of trees, of bushes and of grass.
    pub plants: [f32; 3],
    /// What a city covers the ground with.
    pub cover: Cover,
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

/// How high a boulder is at a place, in metres. Each square of `cell` metres has one with a chance of `share`,
/// whole within it, up to half as wide as the square. Samples too far apart for it show none.
pub(crate) fn boulder([x, z]: [f64; 2], step: f64, cell: f64, share: f64, seed: u32) -> f64 {
    let [i, j] = [x, z].map(|v| (v / cell).floor());
    let h = hash(i as i32, j as i32, seed);
    let part = |h: u32, bits: u32| f64::from(h >> bits & 255) / 255.0;
    if part(h, 0) >= share {
        return 0.0;
    }
    let wide = cell * (0.13 + 0.17 * part(h, 8) * part(h, 8));
    if 2.0 * step > wide {
        return 0.0;
    }
    let more = hash(i as i32, j as i32, seed.wrapping_add(1));
    let middle = |c: f64, bits| c * cell + 1.3 * wide + (cell - 2.6 * wide) * part(h, bits);
    let [dx, dz] = [x - middle(i, 16), z - middle(j, 24)];
    // Longer one way than the other, with some corners.
    let (a, b) = (part(more, 0) - 0.5, part(more, 8) - 0.5);
    let bumps = 0.5 * noise(x / wide * 1.1, z / wide * 1.1, seed.wrapping_add(2));
    let t = (dx * dx * (1.0 + a) + dz * dz * (1.0 - a) + 2.0 * b * dx * dz) / (wide * wide);
    let t = t * (1.0 + bumps) * 1.2;
    // Flat on top, and round at its sides.
    wide * (0.25 + 0.3 * part(more, 16)) * (1.0 - t * t).max(0.0).sqrt()
}

/// Smooth step from 0 at `from` to 1 at `to`.
pub fn ramp(v: f64, from: f64, to: f64) -> f64 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn ramp32(v: f32, from: f32, to: f32) -> f32 {
    ramp(v as f64, from as f64, to as f64) as f32
}

pub(crate) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// In steps of 45 m, each nearly level up to a steep edge.
fn terraced(h: f64) -> f64 {
    let layer = h / 45.0;
    let whole = floor(layer);
    let t = layer - whole;
    (whole + 0.2 * t + 0.8 * ramp(t, 0.78, 1.0)) * 45.0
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
/// On maps, what is too small for their cells.
const BUMPS: Waves = waves(76, 48.0, 1.0, 0.48);
/// And on those with their own heights.
const HUMMOCKS: Waves = waves(700, 40.0, 0.5, 0.62);
/// Between those and the cells of the map.
const KNOLLS: Waves = waves(790, 192.0, 64.0, 0.6);
/// How high they are beside hummocks.
const KNOLL: f64 = 2.0;
const OUTCROPS: Waves = waves(710, 28.0, 0.8, 0.55);

/// How high the bumps on a map are, in metres: as those of Lohko's hills are in the same waves, and higher on
/// slopes.
fn rough(steep: f64) -> f64 {
    /// 0.48, six times.
    const SIXTH: f64 = 0.012_230_590_464;
    (25.0 + 190.0 * ramp(steep, 0.05, 0.6)) * SIXTH
}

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
            usual: Blend {
                strengths: std::array::from_fn(|b| params.strength(b)),
                traits: TRAITS.each_ref().map(|t| match t.param {
                    Trait::Vertical => params[Param::Vertical],
                    _ => t.default,
                }),
            },
            biomes: Biome::ALL.map(|biome| Blend {
                strengths: std::array::from_fn(|b| params.strength_in(biome, b)),
                traits: TRAITS.each_ref().map(|t| match t.param {
                    Trait::Vertical => params.vertical(biome),
                    _ => params.biome(biome, t.param),
                }),
            }),
            differ: params.has_biomes(),
            inlay: None,
            cities: RwLock::default(),
            props: Props::default(),
            drawn: Vec::new(),
            clearings: Vec::new(),
            towns: Vec::new(),
            map: None,
        }
    }

    fn blend(&self, shares: &Shares) -> Blend {
        let mut blend = self.usual;
        if self.differ {
            for (biome, share) in self.biomes.iter().zip(shares) {
                if *share > 0.0 {
                    // Adding differences keeps what is the same everywhere exact.
                    let parts = [
                        (
                            &mut blend.strengths[..],
                            &biome.strengths[..],
                            &self.usual.strengths[..],
                        ),
                        (
                            &mut blend.traits[..],
                            &biome.traits[..],
                            &self.usual.traits[..],
                        ),
                    ];
                    for (into, own, usual) in parts {
                        for ((v, own), usual) in into.iter_mut().zip(own).zip(usual) {
                            *v += share * (own - usual);
                        }
                    }
                }
            }
        }
        blend
    }

    /// The nearest land found that is mostly this biome, looking in wider and wider
    /// squares around a place.
    pub fn find(&self, biome: Biome, [x, z]: [f64; 2]) -> Option<[f64; 2]> {
        if biome == Biome::City {
            return self.nearest_city([x, z]).map(|c| c.middle.map(f64::from));
        }
        let apart = 6000.0 * self.params.size();
        let inside = 0.0..2.0 * SEA_METRES;
        for ring in 0..400i32 {
            for along in -ring..=ring {
                for [i, j] in [
                    [along, -ring],
                    [ring, along],
                    [-along, ring],
                    [-ring, -along],
                ] {
                    let at = [x + i as f64 * apart, z + j as f64 * apart];
                    if !at.iter().all(|v| inside.contains(v)) {
                        continue;
                    }
                    let (_, climate) = self.ground(at[0], at[1], 32.0);
                    if climate.biome == biome && climate.above > 1.0 && !climate.lava {
                        return Some(at);
                    }
                }
            }
        }
        None
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Let the land follow a map where it has one. To be done before anything is made of the
    /// land. A world with overhangs doesn't hear it.
    ///
    /// Gives the towns of the map that found a place, see [`Self::draw_city`].
    pub fn draw(&mut self, map: Arc<Map>) -> Vec<City> {
        self.map = (!self.params.is_deep()).then(|| Arc::clone(&map));
        self.cities = RwLock::default();
        self.props = Props::default();
        let stand = |t: &Town| self.draw_city(t.middle, t.radius, t.plan.clone());
        map.towns.iter().filter_map(stand).collect()
    }

    /// The place on Earth that all of the land is, if it is one.
    pub(crate) fn real(&self) -> Option<&Arc<Real>> {
        self.map.as_ref()?.real()
    }

    /// Does the seed put cities and villages there?
    fn has_towns(&self) -> bool {
        !self.params.is_deep() && self.real().is_none()
    }

    pub fn map(&self) -> Option<&Map> {
        self.map.as_deref()
    }

    /// The city at a place or right beside it, in metres.
    pub fn city(&self, x: f64, z: f64) -> Option<City> {
        if !self.has_towns() {
            return None;
        }
        let there = |c: &City| c.share(x, z) > 0.0;
        if let Some(town) = self.towns.iter().find(|c| there(c)) {
            return Some(*town);
        }
        self.of_seed([x, z]).find(there)
    }

    /// The city and the village that the seed has in the squares of a place, if any.
    fn of_seed(&self, at: [f64; 2]) -> impl Iterator<Item = City> + '_ {
        let square = move |of: i32| at.map(|v| (v / f64::from(of)).floor() as i32);
        // A city is found without looking for villages.
        let kinds = if self.has_towns() { 2 } else { 0 };
        (0..kinds).filter_map(move |kind| match kind {
            0 => self.city_of(square(city::SPACING)),
            _ => self.village_of(square(city::VILLAGE_SPACING)),
        })
    }

    /// Those that reach into a square, from its low corner to its high one, in metres. None if it
    /// is so large that a city can't be seen in it.
    pub fn cities(&self, low: [f64; 2], high: [f64; 2]) -> Vec<City> {
        let spacing = f64::from(city::SPACING);
        if !self.has_towns() || high[0] - low[0] > 2.0 * spacing {
            return Vec::new();
        }
        let squares = |spacing: f64| {
            let [xs, zs] = [0, 1].map(|a| {
                let of = |v: f64| (v / spacing).floor() as i32;
                of(low[a])..=of(high[a])
            });
            xs.flat_map(move |x| zs.clone().map(move |z| [x, z]))
        };
        // In larger squares a village can't be seen.
        let near = high[0] - low[0] <= 4100.0;
        let villages = near.then(|| squares(f64::from(city::VILLAGE_SPACING)));
        let reaches = |c: &City| {
            let radius = f64::from(c.radius + c.slope);
            (0..2).all(|a| {
                let middle = f64::from(c.middle[a]);
                middle + radius > low[a] && middle - radius < high[a]
            })
        };
        squares(spacing)
            .filter_map(|s| self.city_of(s))
            .chain(
                villages
                    .into_iter()
                    .flatten()
                    .filter_map(|s| self.village_of(s)),
            )
            .chain(self.towns.iter().copied())
            .filter(reaches)
            .collect()
    }

    /// Where things can stand in the towns within a square, from its low corner to its high one, in
    /// metres. Each has a name that stays the same as long as the town does.
    pub fn spots(&self, low: [f64; 2], high: [f64; 2]) -> Vec<(String, Spot)> {
        let mut all = Vec::new();
        for city in self.cities(low, high) {
            let found = city::spots(&city, self.plan(&city), &self.clearings, low, high);
            let [cx, cz] = city.middle;
            let named =
                |([x, z, n], spot): ([i32; 3], Spot)| (format!("{cx}.{cz}.{x}.{z}.{n}"), spot);
            all.extend(found.into_iter().map(named));
        }
        all
    }

    /// What a city is built by.
    pub fn plan(&self, city: &City) -> &dyn Plan {
        let drawn = city.drawn.and_then(|n| self.drawn.get(usize::from(n)));
        match drawn {
            Some(plan) => plan,
            None if city.people > 0 => &Peopled,
            None => &Round,
        }
    }

    /// Let a city stand around a place, in metres, built as a plan says. The ground is made
    /// level for it, however rough it is.
    ///
    /// None if another town is in its way, if the middle is under water, or if it is too small or
    /// too large. To be done before anything is made of the land.
    pub fn draw_city(&mut self, middle: [i32; 2], radius: i32, plan: Drawn) -> Option<City> {
        let sized = (2 * city::PITCH[0]..=city::LARGEST).contains(&radius);
        let taken = self.towns.iter().any(|t| {
            let [x, z] = [0, 1].map(|a| f64::from(middle[a] - t.middle[a]));
            x.hypot(z) <= f64::from(radius + city::SLOPE + t.radius + t.slope)
        });
        if self.params.is_deep() || taken || !sized {
            return None;
        }
        let ground = |i: i32, j: i32| {
            let [x, z] = [(0, i), (1, j)].map(|(a, k)| f64::from(middle[a] + k * radius / 3));
            self.rise(&self.site_of(x, z, 32.0, None), Level::Flat).0
        };
        if ground(0, 0) <= 0.0 {
            return None;
        }
        let places = (-3..=3).flat_map(|i| (-3..=3).map(move |j| (i, j)));
        // Shores count as if the water ended there.
        let heights: Vec<f64> = places
            .filter(|(i, j)| i * i + j * j <= 10)
            .map(|(i, j)| ground(i, j).max(0.0))
            .collect();
        let mean = heights.iter().sum::<f64>() / heights.len() as f64;
        let city = City {
            middle,
            level: (mean as i32).max(4),
            radius,
            slope: city::SLOPE,
            seed: hash(middle[0], middle[1], self.seed.wrapping_add(404)) >> 8,
            people: 0,
            drawn: Some(u16::try_from(self.drawn.len()).ok()?),
        };
        self.drawn.push(plan);
        self.towns.push(city);
        self.cities = RwLock::default();
        Some(city)
    }

    /// The city of a square of [`city::SPACING`], if it has one.
    fn city_of(&self, square: [i32; 2]) -> Option<City> {
        self.settled(Settling::City, square)
    }

    /// The village of a square of [`city::VILLAGE_SPACING`], if it has one.
    fn village_of(&self, square: [i32; 2]) -> Option<City> {
        self.settled(Settling::Village, square)
    }

    fn settled(&self, size: Settling, square: [i32; 2]) -> Option<City> {
        if self.params[Param::Cities] <= 0.0 {
            return None;
        }
        let key = (size, square);
        let known = || self.cities.read().ok()?.get(&key).copied();
        known().unwrap_or_else(|| {
            // There is no room for it beside another.
            let away = |c: &City, t: &City| {
                let [x, z] = [0, 1].map(|a| f64::from(c.middle[a] - t.middle[a]));
                x.hypot(z) > f64::from(c.radius + c.slope + t.radius + t.slope)
            };
            let apart = |c: &City| self.towns.iter().all(|t| away(c, t));
            // Nor on a map that says itself where towns are.
            let free = |c: &City| {
                let reach = c.radius + c.slope;
                let map = self.map.as_ref();
                map.is_none_or(|m| m.is_alone() || !m.meets(c.middle, reach))
            };
            let found = self.settle(size, square).filter(apart).filter(free);
            let found = found.filter(|c| {
                let large = [0, 1].map(|a| c.middle[a].div_euclid(city::SPACING));
                let beside = || self.city_of(large).is_none_or(|l| away(c, &l));
                size == Settling::City || beside()
            });
            if let Ok(mut cities) = self.cities.write() {
                cities.insert(key, found);
            }
            found
        })
    }

    /// How many people want to live in a part of the world, 0 to 1, whatever its land is like.
    fn wanted(&self, [x, z]: [f64; 2]) -> f64 {
        let more = (self.params[Param::Cities] - 50.0) / 50.0;
        let part = |wave: f64, seed: u32| noise(x / wave, z / wave, self.seed.wrapping_add(seed));
        (0.55 + 0.75 * part(37_000.0, 410) + 0.4 * part(9_000.0, 411) + 0.5 * more).clamp(0.0, 1.0)
    }

    /// How many of them come, by what the ground is like: few to the cold, to dunes and up
    /// into the mountains.
    fn comes(height: f64, climate: &Climate) -> f64 {
        ramp(f64::from(climate.warmth()), 0.1, 0.3)
            * (1.0 - 0.7 * f64::from(climate.dunes))
            * (1.0 - 0.5 * f64::from(climate.swamp))
            * (1.0 - 0.9 * ramp(height, 200.0, 900.0))
    }

    /// How many people live at a place, 0 to 1: up to a tenth in the open country, and in towns
    /// what [`crate::plan::Peopled`] builds by.
    pub fn people(&self, x: f64, z: f64) -> f64 {
        if self.real().is_some() {
            return 0.0;
        }
        let (above, climate) = self.ground(x, z, 32.0);
        let height = above - SEA_METRES;
        if height <= 0.0 || self.params[Param::Cities] <= 0.0 {
            return 0.0;
        }
        let country = 0.1 * self.wanted([x, z]) * Self::comes(height, &climate);
        let Some(city) = self.city(x, z) else {
            return country;
        };
        let at = [0, 1].map(|a| [x, z][a] - f64::from(city.middle[a]));
        let kind = |k: Kind| match k {
            Kind::Towers | Kind::Square => 0.8,
            Kind::Rows => 0.5,
            Kind::Houses | Kind::Park => 0.25,
        };
        if city.people > 0 && city.drawn.is_none() {
            return country.max(plan::crowd(&city, at));
        }
        city.kind_at(self.plan(&city), at).map_or(country, kind)
    }

    /// Look for room for a city or village in a square: land that is not far from level.
    fn settle(&self, size: Settling, square: [i32; 2]) -> Option<City> {
        let (tries, spacing, [least, largest]) = match size {
            Settling::City => (12, city::SPACING, [300, city::LARGEST]),
            Settling::Village => (10, city::VILLAGE_SPACING, city::VILLAGES),
        };
        let slope = |radius: i32| match size {
            Settling::City => city::SLOPE,
            Settling::Village => 30 + radius / 2,
        };
        let edge = largest + slope(largest) + 30;
        let own = size as u32 * 20;
        let chance = f64::from(hash(square[0], square[1], self.seed.wrapping_add(400 + own)) % 100);
        (0..tries).find_map(|n| {
            let part = |what: u32| {
                let seed = self.seed.wrapping_add(401 + own + what);
                hash(square[0].wrapping_add(n * 7919), square[1], seed) >> 8
            };
            // Large cells are to begin where the city does.
            let middle = [0, 1].map(|a| {
                let room = (spacing - 2 * edge) as u32;
                (square[a] * spacing + edge + (part(a as u32) % room) as i32) / 64 * 64
            });
            let wanted = self.wanted(middle.map(f64::from));
            // Most squares end here, before anything is known of their land.
            let there = match size {
                Settling::City => wanted > 0.45 && chance < 30.0 + 90.0 * (wanted - 0.45),
                Settling::Village => wanted > 0.1 && chance < 20.0 + 110.0 * wanted,
            };
            if !there {
                return None;
            }
            let ground = |i: f64, j: f64| {
                let [x, z] = [(0, i), (1, j)].map(|(a, k)| f64::from(middle[a]) + k);
                self.rise(&self.site_of(x, z, 32.0, None), Level::Flat)
            };
            let (height, climate) = ground(0.0, 0.0);
            if height <= 2.0 || climate.volcano >= 0.2 {
                return None;
            }
            // Large and small ones are beside each other, as in every land.
            let luck = f64::from(part(2) % 1000) / 1000.0;
            let people = wanted * Self::comes(height, &climate);
            let people = match size {
                Settling::City => people * (0.75 + 0.35 * luck),
                Settling::Village => people * (0.12 + 0.6 * luck * luck),
            };
            let people = (people * 100.0).clamp(0.0, 100.0) as u8;
            // Where few come, a place for a city stays empty; villages have their own.
            let (from, to) = match size {
                Settling::City => (35, 100),
                Settling::Village => (3, 50),
            };
            if people < from {
                return None;
            }
            let share = f64::from(people - from) / f64::from(to - from);
            // Smaller ones fit where a large one did not.
            let less = 1.0 - 0.6 * f64::from(n) / f64::from(tries);
            let radius = least + (f64::from(largest - least) * (share * less).min(1.0)) as i32;
            // Metres that the ground may be off the level of the city.
            let rough = (0.05 * f64::from(radius)).clamp(13.0, 45.0);
            let places = (-3..=3).flat_map(|i| (-3..=3).map(move |j| (i, j)));
            let places = places.filter(|(i, j)| i * i + j * j <= 10);
            let mut heights = Vec::with_capacity(32);
            let (mut lowest, mut highest) = (f64::MAX, f64::MIN);
            for (i, j) in places {
                let at = |k: i32| f64::from(k * radius / 3);
                let (height, climate) = ground(at(i), at(j));
                (lowest, highest) = (lowest.min(height), highest.max(height));
                if height <= 2.0 || climate.volcano >= 0.2 || highest - lowest >= 2.0 * rough {
                    return None;
                }
                heights.push(height);
            }
            let mean = heights.iter().sum::<f64>() / heights.len() as f64;
            let fits = highest - mean < rough && mean - lowest < rough;
            fits.then(|| City {
                middle,
                level: (mean as i32).max(4),
                radius,
                slope: slope(radius),
                seed: part(3),
                people,
                drawn: None,
            })
        })
    }

    /// The city whose middle is nearest to a place, more or less.
    pub fn nearest_city(&self, place: [f64; 2]) -> Option<City> {
        if !self.has_towns() {
            return None;
        }
        let spacing = f64::from(city::SPACING);
        let own = place.map(|v| (v / spacing).floor() as i32);
        let last = (2.0 * SEA_METRES / spacing) as i32;
        let far = |c: &City| {
            let [dx, dz] = [0, 1].map(|a| f64::from(c.middle[a]) - place[a]);
            dx * dx + dz * dz
        };
        let nearest = |a: &&City, b: &&City| far(a).total_cmp(&far(b));
        let mut best = self.towns.iter().min_by(nearest).copied();
        for ring in 0..64 {
            // One in the next ring can be nearer than one in the corner of this.
            let sure = f64::from(ring - 1) * spacing;
            if best.is_some_and(|b| ring > 0 && far(&b) <= sure * sure) {
                break;
            }
            for i in -ring..=ring {
                for j in -ring..=ring {
                    let square = [own[0] + i, own[1] + j];
                    let is_new = i.abs() == ring || j.abs() == ring;
                    if !is_new || square.iter().any(|v| !(0..last).contains(v)) {
                        continue;
                    }
                    let found = self.city_of(square);
                    let nearer = |c: &City| best.as_ref().is_none_or(|b| far(c) < far(b));
                    best = found.filter(nearer).or(best);
                }
            }
        }
        best
    }

    /// Ground height in metres, under any water.
    pub fn height(&self, x: f64, z: f64, step: f64) -> f64 {
        self.ground(x, z, step).0
    }

    /// Waves that decide where things are.
    fn sum(&self, w: &Waves, x: f64, z: f64, step: f64) -> f64 {
        self.sum_with(w, step, |wave, amp, seed| {
            1.0 * (amp * noise(x / wave, z / wave, seed))
        })
    }

    /// Waves that raise and lower the ground, as strong as the spectrum says.
    fn relief(&self, w: &Waves, site: &Site, blend: &Blend, level: Level) -> f64 {
        self.sum_with(w, site.step, |wave, amp, seed| {
            let noise = level.noise(site.x, site.z, [wave; 2], seed);
            blend.strength(wave) * (amp * noise)
        })
    }

    /// Adds what `part` gives for each wave, its height and seed.
    fn sum_with(&self, w: &Waves, step: f64, part: impl Fn(f64, f64, u32) -> f64) -> f64 {
        let (mut sum, mut wave, mut amp) = (0.0, w.wave, 1.0);
        let mut seed = self.seed.wrapping_add(w.seed);
        while wave >= w.last && wave >= 2.0 * step {
            sum += part(wave, amp, seed);
            (wave, amp, seed) = (wave / 2.0, amp * w.gain, seed.wrapping_add(1));
        }
        sum
    }

    /// Height in metres, and climate. Waves too short for samples `step` metres
    /// apart are left out.
    pub fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate) {
        if let Some(real) = self.real() {
            return real.ground(x, z, step);
        }
        if self.bulges(step) {
            let (profile, climate) = self.profile(x, z, step);
            return (profile.surfaces().next().unwrap_or(0.0) * step, climate);
        }
        let site = self.site(x, z, step);
        let (mut height, mut climate) = self.rise(&site, Level::Flat);
        if let Some(inlay) = &self.inlay {
            height = inlay.ground([x, z], height, &mut climate);
            climate.above = height as f32;
        }
        (SEA_METRES + height, climate)
    }

    /// The ground on a vertical line with samples `step` metres apart, and the climate
    /// at its top.
    pub fn profile(&self, x: f64, z: f64, step: f64) -> (Profile, Climate) {
        self.profile_with(x, z, step, self.bulges(step))
    }

    /// With dirt under rocks that would float, or without it.
    fn profile_with(&self, x: f64, z: f64, step: f64, props: bool) -> (Profile, Climate) {
        /// Metres. Thinner ground over air is left out: it would be crumbs, or the edge of a ledge.
        const SLIVER: f64 = 0.4;
        let site = self.site(x, z, step);
        let vertical = if self.params.is_deep() {
            site.blend.traits[Trait::Vertical as usize]
        } else if site.drawn.as_ref().is_some_and(|p| p.own && p.share > 0.0) {
            // Calm places are flat, and what is around them goes over into that.
            self.params[Param::Bulge] * site.wild
        } else {
            0.0
        };
        if vertical <= 0.0 {
            let (height, climate) = self.rise(&site, Level::Flat);
            let steps = (SEA_METRES + height) / step;
            let whole = steps.floor();
            return (
                Profile(vec![(whole as i32, (steps - whole) as f32)]),
                climate,
            );
        }
        let up = vertical / self.params.size();
        let memory = Memory::new();
        // Waves to begin with, and the share of a distance that is most likely free of
        // ground, or full of it, by what these waves change on the way. A thin arch
        // may be missed, but by every chunk alike.
        let from = if self.params.is_deep() {
            [f64::MAX, 4096.0, 1024.0, 256.0, 64.0, 16.0, 0.0]
        } else {
            [f64::MAX, 128.0, 64.0, 32.0, 16.0, 6.0, 0.0]
        };
        let sure = from.map(|from| 1.0 / (1.0 + up * self.lean(&site, from)));
        let [low, high] = [
            Level::Lowest(0.0, f64::MAX, &memory),
            Level::Highest(0.0, f64::MAX, &memory),
        ]
        .map(|l| self.rise(&site, l).0);
        let mut k = ((SEA_METRES + high) / step).floor() as i32 + 1;
        let bottom = ((SEA_METRES + low) / step).floor() as i32;
        let mut points: Vec<(i32, f32)> = Vec::new();
        let mut detail = 1;
        loop {
            let y = k as f64 * step - SEA_METRES;
            let into = |level| (self.rise(&site, level).0 - y) / step;
            // Far from the surface, long waves tell enough.
            let depth = loop {
                if detail == from.len() - 1 {
                    break into(Level::At(y * up, &memory));
                }
                let lowest = into(Level::Lowest(y * up, from[detail], &memory));
                if lowest * sure[detail] >= 4.0 {
                    break lowest;
                }
                if lowest < 0.0 {
                    let highest = into(Level::Highest(y * up, from[detail], &memory));
                    if highest * sure[detail] <= -4.0 {
                        break highest;
                    }
                }
                detail += 1;
            };
            points.push((k, depth as f32));
            if k <= bottom {
                break;
            }
            k = (k - ((depth.abs() * sure[detail]) as i32).max(1)).max(bottom);
            // Fewer may do again.
            if depth.abs() > 4.0 {
                detail = (detail - 1).max(1);
            }
        }
        // Only what is near a surface matters.
        let sure = |p: &(i32, f32), up: bool| p.1.abs() > 4.0 && (p.1 > 0.0) == up;
        let last = points.len() - 1;
        let kept = |i: usize| {
            i == 0 || i == last || {
                let up = points[i].1 > 0.0;
                !points[i - 1..=i + 1].iter().all(|p| sure(p, up))
            }
        };
        let points: Vec<_> = (0..=last).filter(|&i| kept(i)).map(|i| points[i]).collect();
        let mut profile = Profile(points);
        if !self.params.is_deep() {
            profile = profile.without_slivers(SLIVER / step);
        }
        let mut prop = None;
        if props && step <= props::STEP {
            let column = |[x, z]: [f64; 2]| {
                let (profile, _) = self.profile_with(x, z, props::STEP, false);
                profile.surfaces().map(|s| s * props::STEP).collect()
            };
            // The lowest surface is the ground that everything stands on.
            let ground = profile.surfaces().last().unwrap_or(0.0) * step;
            let mend = self.props.mend([x, z], ground, &column);
            for [low, high] in mend.without {
                profile = profile.without(low / step, high / step);
            }
            prop = mend.dirt;
            if let Some(high) = prop {
                profile = profile.or_under(high / step);
            }
        }
        let top = profile.surfaces().next().unwrap_or(0.0) * step - SEA_METRES;
        let (_, mut climate) = self.rise(&site, Level::At(top * up, &memory));
        climate.above = top as f32;
        climate.prop = prop.map(|h| (h - SEA_METRES) as f32);
        (profile, climate)
    }

    /// All steps of [`Self::profile`] at one place, at the height of its highest ground.
    pub fn cut(&self, x: f64, z: f64, step: f64) -> Cut {
        let site = self.site(x, z, step);
        let (profile, climate) = self.profile(x, z, step);
        let surfaces: Vec<f64> = profile.surfaces().map(|s| s * step - SEA_METRES).collect();
        let up = site.blend.traits[Trait::Vertical as usize].max(0.0) / self.params.size();
        let memory = Memory::new();
        let level = if up > 0.0 {
            Level::At(surfaces[0] * up, &memory)
        } else {
            Level::Flat
        };
        let mut heights = [0.0; HEIGHTS];
        let [level, bumpy] = self.levels(level);
        let land = self.land(&site, level, |n, h| heights[n] = h);
        heights[HEIGHTS - 1] = self.finish(&site, land, bumpy).0;
        let size = self.params.size();
        let [dx, dz] = [&WARP_X, &WARP_Z].map(|w| self.sum(w, site.x, site.z, site.step));
        Cut {
            bend: 24_000.0 * size * (dx * dx + dz * dz).sqrt(),
            temperature: climate.temperature as f64,
            moisture: climate.moisture as f64,
            biome: climate.biome,
            heights,
            shares: [
                1.0,
                site.hills / 215.0,
                site.range,
                site.dunes,
                site.mesa,
                site.valley,
                climate.swamp as f64,
                climate.volcano as f64,
                1.0,
            ],
            surfaces,
        }
    }

    /// The first ground at or under a place in metres, or over it if that is inside
    /// the ground.
    pub fn floor(&self, x: f64, y: f64, z: f64) -> f64 {
        const STEP: f64 = 1.0;
        if !self.params.is_deep() && !self.bulges(STEP) {
            return self.height(x, z, STEP);
        }
        let (profile, _) = self.profile(x, z, STEP);
        let surfaces: Vec<f64> = profile.surfaces().collect();
        // Tops of ground, each with the ceiling over it.
        let mut floor = surfaces[0];
        for (i, top) in surfaces.iter().enumerate().skip(2).step_by(2) {
            if y / STEP < surfaces[i - 1] {
                floor = *top;
            }
        }
        floor * STEP
    }

    /// About how much the height changes per metre going up, at most places, by waves of at least
    /// `from`, for a noise as wide as high.
    fn lean(&self, site: &Site, from: f64) -> f64 {
        if !self.params.is_deep() {
            return self.lean_of_bumps(site, from);
        }
        let step = site.step.max(from / 2.0);
        let square = |v: f64| v * v;
        let of = |w: &Waves, height: f64| {
            self.sum_with(w, step, |wave, amp, _| {
                square(site.blend.strength(wave) * amp * height / wave)
            })
        };
        let rock = self.params.scale(Param::RedRockSize);
        let mut squares = of(&HILLS, site.hills)
            + of(
                &MESAS.wider(rock),
                site.mesa * 420.0 * self.params[Param::RedRock] * 3.3,
            );
        let (mut wave, mut amp) = (16_384.0, 3600.0);
        while wave >= 2.0 * step && wave >= 8.0 {
            squares += square(2.0 * site.blend.strength(wave) * amp * site.range / wave);
            (wave, amp) = (wave / 2.0, amp * 0.5);
        }
        if from <= 620.0 {
            squares += square(site.dunes * site.blend.strength(620.0) * 120.0 / 620.0);
        }
        // Terraces are steeper than what they are made of.
        squares.sqrt() * self.params.height() * (1.0 + 2.0 * site.mesa)
    }

    /// The same for the bumps on a map with its own heights.
    fn lean_of_bumps(&self, site: &Site, from: f64) -> f64 {
        let Some(place) = &site.drawn else {
            return 0.0;
        };
        let step = site.step.max(from / 2.0);
        let of = |w: &Waves, height: f64| {
            self.sum_with(w, step, |wave, amp, _| {
                let one = site.blend.strength(wave) * amp * height / wave;
                one * one
            })
        };
        let much = self.params[Param::Rough] * site.wild;
        let [hummocks, outcrops] = self.shares(site, place.height, place.steep);
        let squares = of(&BUMPS, rough(place.steep))
            + of(&HUMMOCKS, much * hummocks)
            + of(&KNOLLS, KNOLL * much * hummocks)
            // Crests are twice as steep as what they are made of.
            + of(&OUTCROPS, 2.0 * much * outcrops);
        squares.sqrt() * (1.0 + 2.0 * f64::from(place.cause.red_rock))
    }

    /// May the ground be over air on a map with its own heights, for samples so far apart?
    pub(crate) fn bulges(&self, step: f64) -> bool {
        // Larger cells hardly show it.
        const FINE: f64 = 1.0;
        self.params[Param::Bulge] > 0.0
            && self.params[Param::Rough] > 0.0
            && step <= FINE
            && self.inlay.is_none()
            && !self.params.is_deep()
            && self.map.as_ref().is_some_and(|m| m.has_own_heights())
    }

    fn site(&self, x: f64, z: f64, step: f64) -> Site {
        // A picture of all the world would look for a site in each of its squares.
        const LOST: f64 = 512.0;
        let city = (step < LOST).then(|| self.city(x, z)).flatten();
        let mut site = self.site_of(x, z, step, city);
        if step < LOST && site.drawn.as_ref().is_some_and(|p| p.own) {
            site.wild = self.wildness([x, z]);
        }
        site
    }

    /// How rough the ground may be: not in clearings and where people of a town go, and beyond them more
    /// and more, 0 to 1.
    fn wildness(&self, at: [f64; 2]) -> f64 {
        let clear = self.clearings.iter().map(|c| c.away(at));
        let town = self.towns.iter().copied().chain(self.of_seed(at)).map(|c| {
            let [x, z] = [0, 1].map(|a| at[a] - f64::from(c.middle[a]));
            x.hypot(z) - f64::from(c.radius + c.slope)
        });
        ramp(
            clear.chain(town).fold(f64::INFINITY, f64::min),
            CALM[0],
            CALM[1],
        )
    }

    fn site_of(&self, x: f64, z: f64, step: f64, city: Option<City>) -> Site {
        let town = city.map(|c| {
            let share = c.share(x, z);
            // What is between samples counts as what is in the middle.
            let half = step / 2.0;
            let cover = if share < 1.0 {
                Cover::Wild
            } else {
                c.cover(self.plan(&c), x + half, z + half, step)
            };
            let kerb = match c.cover(self.plan(&c), x, z, step.max(1.0)) {
                Cover::Paving | Cover::Yard | Cover::Park if share == 1.0 && step < 4.0 => {
                    city::KERB
                }
                _ => 0.0,
            };
            (share, f64::from(c.level) + kerb, cover)
        });
        let drawn = self.map.as_ref().and_then(|m| m.place(x, z, step));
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

        // What the map says, as far as it does.
        let hear = |own: f64, said: fn(&Cause) -> f32| match &drawn {
            Some(d) => mix(own, f64::from(said(&d.cause)), d.share),
            None => own,
        };
        let temperature =
            0.56 + 0.95 * self.sum(&TEMPERATURE, wx, wz, step) + set[Param::Temperature];
        let temperature = hear(temperature, |c| c.temperature);
        let moisture = 0.5 + 0.95 * self.sum(&MOISTURE, wx, wz, step) + set[Param::Moisture];
        let mut moisture = hear(moisture, |c| c.moisture);
        let rock = set.scale(Param::RedRockSize);
        let red = ramp(single(230, 98_304.0 * rock, 98_304.0 * rock), 0.0, 0.2)
            * ramp(temperature, 0.5, 0.58)
            * (1.0 - ramp(moisture, 0.42, 0.52));
        // Around an island is only sea, and red rock would stand out of it.
        let alone = self.map.as_ref().is_some_and(|m| m.is_alone());
        let red = if alone { 0.0 } else { red };
        let red = hear(red, |c| c.red_rock);
        let boggy = ramp(moisture, 0.62, 0.7) * ramp(temperature, 0.42, 0.5);
        // Rivers add to it below, but not to what decides the biome.
        let climate_moisture = moisture;
        let shares = |red: f64, swamp: f64| {
            let mut shares = shares(temperature, climate_moisture, red, swamp);
            if let Some((share, ..)) = town {
                taken(&mut shares, Biome::City, share);
            }
            shares
        };
        let blend = self.blend(&shares(red, 0.0));
        let continent = self.sum_with(&CONTINENTS, step, |wave, amp, seed| {
            blend.strength(wave) * (amp * noise(wx / wave, wz / wave, seed))
        });
        let natural = profile(continent + 0.12 + set[Param::Land]);
        // So deep that no hill of the ground comes out of the sea.
        let natural = if alone { natural.min(-200.0) } else { natural };
        let base = drawn
            .as_ref()
            .map_or(natural, |d| mix(natural, d.height, d.share));
        // Swamps are only on low land.
        let low = boggy * (1.0 - ramp(base, 12.0, 60.0)) * ramp(base, -10.0, 0.0);
        let low = hear(low, |c| c.swamp);
        // Where a map says only a part, nature's own hills are as high as without it. The edges of maps
        // that say all have it otherwise, and stay as they are for the worlds that stand on them.
        let parts = self.map.as_ref().is_some_and(|m| m.says_parts());
        let base = if parts { natural } else { base };
        let shares = shares(red, low);
        let blend = if low > 0.0 {
            self.blend(&shares)
        } else {
            blend
        };
        let (volcano, crater) = if alone {
            (1.0, 0.0)
        } else {
            self.volcano(x, z)
        };
        let calm = ramp(volcano, 0.04, 0.5);

        // Rivers run where a noise crosses zero, in wide valleys.
        let wide = set.scale(Param::RiverSize);
        let river = self.sum(&RIVERS.wider(wide), wx, wz, step).abs() * 98_304.0 * 0.45;
        let valley = (1.0 - ramp(river, 250.0, 4200.0))
            * ramp(base, -30.0, 5.0)
            * calm
            * set[Param::Rivers].min(1.0);
        let dry = ramp(temperature, 0.56, 0.66) * (1.0 - ramp(moisture, 0.34, 0.44));
        let mesa = red * set[Param::RedRock].min(1.0);
        let dunes = dry * (1.0 - mesa) * (1.0 - ramp(valley, 0.3, 0.8));
        let dunes = hear(dunes, |c| c.sand);
        let own = drawn.as_ref().map_or(1.0, |d| 1.0 - d.share);
        moisture += 0.3 * valley * valley * own;

        let rough = ramp(self.sum(&ROUGHNESS, x, z, step), -0.25, 0.35);
        let coast = 0.15 + 0.85 * ramp(base, -150.0, 200.0);
        let hills = (25.0 + 190.0 * rough) * coast * (1.0 - 0.8 * dunes) * calm;
        let range = ramp(self.sum(&RANGES, wx, wz, step), 0.02, 0.5)
            * ramp(base, -100.0, 250.0)
            * (1.0 - 0.9 * dunes)
            * (1.0 - 0.6 * mesa)
            * calm;
        let mut climate = Climate {
            above: 0.0,
            temperature: temperature as f32,
            moisture: moisture as f32,
            groves: self.sum(&GROVES, x, z, step) as f32,
            dunes: dunes as f32,
            mesa: mesa as f32,
            swamp: 0.0,
            volcano: hear(1.0 - ramp(volcano, 0.35, 0.8), |c| c.volcano) as f32,
            lava: volcano < 0.045 && own == 1.0,
            fresh: None,
            foam: 0.0,
            boulder: None,
            prop: None,
            biome: largest(&shares),
            plants: [Trait::Trees, Trait::Bushes, Trait::Grass]
                .map(|t| blend.traits[t as usize] as f32),
            cover: Cover::Wild,
        };
        if let Some((_, _, cover)) = town {
            climate.cover = cover;
            let some = match cover {
                Cover::Wild => [1.0; 3],
                Cover::Road | Cover::Line | Cover::Track | Cover::Paving => [0.0; 3],
                Cover::Verge => [0.0, 0.1, 1.0],
                Cover::Yard => [0.0, 0.0, 1.0],
                Cover::Park => [0.3, 0.4, 1.0],
                // A real place says so itself.
                Cover::Real(_) => [1.0; 3],
            };
            climate.plants = [0, 1, 2].map(|k| climate.plants[k] * some[k]);
            if !matches!(cover, Cover::Wild | Cover::Verge) {
                // It is neither sand nor rock, and parks are watered.
                (climate.dunes, climate.mesa) = (0.0, 0.0);
            }
            if cover == Cover::Park {
                (climate.groves, climate.moisture) = (0.8, climate.moisture.max(0.5));
            }
        }
        Site {
            x,
            z,
            step,
            blend,
            base,
            crater,
            calm,
            river,
            valley,
            mesa,
            dunes,
            hills,
            range,
            boggy: ramp(moisture, 0.62, 0.7) * ramp(temperature, 0.42, 0.5),
            town: town.map(|(share, level, _)| (share, level)),
            drawn,
            wild: 1.0,
            climate,
            kept: Kept::default(),
        }
    }

    /// Height over the sea in metres, and climate, with the noise from some level.
    fn rise(&self, site: &Site, level: Level) -> (f64, Climate) {
        let [level, bumpy] = self.levels(level);
        let land = || self.land(site, level, |_, _| ());
        let land = if self.params.is_deep() {
            land()
        } else {
            *site.kept.land.get_or_init(land)
        };
        self.finish(site, land, bumpy)
    }

    /// For the land of the seed, and for the bumps on that of a map: only one of them changes going up.
    fn levels<'a>(&self, level: Level<'a>) -> [Level<'a>; 2] {
        if self.params.is_deep() {
            [level, Level::Flat]
        } else {
            [Level::Flat, level]
        }
    }

    /// The land of the seed, without what is drawn or built on it: its height, and how much of it is swamp.
    /// Tells the height after each step: see [`Cut::heights`].
    #[inline(always)]
    fn land(&self, site: &Site, level: Level, mut tell: impl FnMut(usize, f64)) -> (f64, f64) {
        let set = &self.params;
        let &Site {
            x,
            z,
            step,
            ref blend,
            base,
            calm,
            river,
            valley,
            mesa,
            dunes,
            range,
            ..
        } = site;
        let relief = blend.traits[Trait::Relief as usize];
        let hills =
            site.hills * self.relief(&HILLS, site, blend, level) * set[Param::Hills] * relief;
        let peaks = if range > 0.0 {
            range * self.ridges(site, level) * set[Param::Mountains] * relief
        } else {
            0.0
        };
        tell(0, base);
        tell(1, base + hills);
        let mut h = base + hills + peaks;
        tell(2, h);

        if dunes > 0.0 {
            // Long crests across the wind.
            let crest = |seed, wave_x: f64, wave_z: f64| {
                let height = if wave_x < 2.0 * step {
                    0.55
                } else {
                    let seed = self.seed.wrapping_add(seed);
                    level.crest(x, z, [wave_x, wave_z], seed)
                };
                blend.strength(wave_x) * height
            };
            h += set[Param::Dunes]
                * dunes
                * (60.0 * crest(260, 620.0, 1700.0) + 14.0 * crest(261, 140.0, 330.0));
        }
        tell(3, h);
        if mesa > 0.0 {
            let rock = set.scale(Param::RedRockSize);
            let plateau = 420.0
                * set[Param::RedRock]
                * ramp(
                    self.relief(&MESAS.wider(rock), site, blend, level),
                    -0.1,
                    0.35,
                );
            h = mix(h, terraced(h + plateau), mesa);
        }
        tell(4, h);
        if valley > 0.0 {
            let floor = 2.5 + 0.8 * (base - 150.0).max(0.0) + 0.12 * hills + 0.5 * peaks;
            h = mix(h, h.min(floor), valley);
            // Coarser samples would show the river as scattered ponds.
            if step < 120.0 {
                h -= 11.0 * set[Param::Rivers] * (1.0 - ramp(river, 70.0, 230.0)) * calm;
            }
        }
        tell(5, h);
        let swamp =
            site.boggy * (1.0 - ramp(h, 12.0, 60.0)) * ramp(h, -10.0, 0.0) * set[Param::Swamps];
        if swamp > 0.0 {
            let pool = set.scale(Param::SwampSize);
            let own = &self.biomes[Biome::Swamp as usize];
            h = mix(
                h,
                0.7 + 2.6 * self.relief(&POOLS.wider(pool), site, own, level),
                swamp,
            );
        }
        tell(6, h);
        tell(7, h + site.crater);
        ((h + site.crater) * set.height(), swamp)
    }

    /// The height with what is drawn and built on the land, and the climate there.
    #[inline(always)]
    fn finish(&self, site: &Site, land: (f64, f64), bumpy: Level) -> (f64, Climate) {
        let (mut h, mut swamp) = land;
        let (mut fresh, mut foam) = (None, 0.0);
        let mut boulder = None;
        if let Some(place) = &site.drawn {
            foam = place.fresh.as_ref().map_or(0.0, |f| f.foam);
            let (own, water) = self.follow(site, place, bumpy);
            h = mix(h, own, place.share);
            // Where the map and nature share the land, nobody makes room for it.
            fresh = water.filter(|_| place.share == 1.0);
            swamp = mix(swamp, f64::from(place.cause.swamp), place.share);
        }
        if let Some((share, level)) = site.town {
            h = mix(h, level, share);
            swamp *= 1.0 - share;
            fresh = fresh.filter(|_| share == 0.0);
        }
        let stony = self.params[Param::Boulders] > 0.0;
        if let Some(place) = site.drawn.as_ref().filter(|p| p.own && stony) {
            let dry = fresh.is_none_or(|w| h > w + 0.6) && h > 0.5 && site.town.is_none();
            let high = if dry {
                *site
                    .kept
                    .boulders
                    .get_or_init(|| self.boulders(site, place))
            } else {
                0.0
            };
            h += high * place.share;
            boulder = Some((high * place.share) as f32);
        }

        let climate = Climate {
            above: h as f32,
            swamp: swamp as f32,
            fresh: fresh.map(|v| v as f32),
            foam: fresh.map_or(0.0, |_| foam as f32),
            boulder,
            ..site.climate
        };
        (h, climate)
    }

    /// The height that a map gives a place, with what is too small for it: bumps, and the
    /// steps of red rock. Then how high fresh water is.
    fn follow(
        &self,
        site: &Site,
        Place {
            height,
            steep,
            most,
            fresh,
            cause,
            own,
            ..
        }: &Place,
        level: Level,
    ) -> (f64, Option<f64>) {
        let rough = rough(*steep);
        let smooth = 1.0 - 0.8 * f64::from(cause.sand.max(cause.swamp));
        let bumps = self.relief(&BUMPS, site, &site.blend, level);
        let bumps = rough * bumps
            + if *own && self.params[Param::Rough] * site.wild > 0.0 {
                self.params[Param::Rough] * site.wild * self.grit(site, *height, *steep, level)
            } else {
                0.0
            };
        let h = height + smooth * bumps * ramp(height.abs(), 0.0, 3.0);
        let mesa = f64::from(cause.red_rock);
        let h = if mesa > 0.0 {
            mix(h, terraced(h), mesa)
        } else {
            h
        };
        let water = |h: f64| fresh.as_ref().map_or((h, None), |f| f.shape(h, bumps));
        if *most == f64::INFINITY {
            return water(h);
        }
        // The sides of its valley are rough too, and go over into the land.
        let most = most + 0.5 * bumps * ramp(*most, 1.0, 40.0);
        let round = (0.5 * most).clamp(0.0, 60.0);
        let near = (round - (h - most).abs()).max(0.0);
        let less = if round > 0.0 {
            near * near / (4.0 * round)
        } else {
            0.0
        };
        water(h.min(most) - less)
    }

    /// Rough ground, down to the smallest cells, in metres: hummocks in some places and hardly any in
    /// others, and outcrops with sharp edges where it is steep or high. Beaches are smooth.
    fn grit(&self, site: &Site, height: f64, steep: f64, level: Level) -> f64 {
        let hummocks = self.relief(&HUMMOCKS, site, &site.blend, level);
        let outcrops = self.sum_with(&OUTCROPS, site.step, |wave, amp, seed| {
            // As much over 0 as under it.
            let crest = level.crest(site.x, site.z, [wave; 2], seed);
            site.blend.strength(wave) * (amp * (crest - 0.6))
        });
        let knolls = KNOLL * self.relief(&KNOLLS, site, &site.blend, level);
        let [much, rocks] = self.shares(site, height, steep);
        much * (hummocks + knolls) + rocks * outcrops
    }

    /// How high hummocks and outcrops are at a place, in metres.
    fn shares(&self, site: &Site, height: f64, steep: f64) -> [f64; 2] {
        const PATCHES: Waves = waves(94, 420.0, 100.0, 0.6);
        if let Some(kept) = site.kept.shares.get() {
            return *kept;
        }
        let patch = ramp(self.sum(&PATCHES, site.x, site.z, 0.0), -0.35, 0.6);
        let land = mix(0.25, 1.0, ramp(height, 1.0, 14.0));
        let rock = (ramp(steep, 0.2, 0.6) + ramp(height, 500.0, 1100.0)).min(1.0);
        let rocks = mix(0.35 * patch * patch, 1.0, rock);
        let shares = [land * (0.9 + 1.6 * patch + 1.2 * rock), land * 2.8 * rocks];
        *site.kept.shares.get_or_init(|| shares)
    }

    /// Boulders that lie half in the ground, in metres: many on steep and high ground and under it, few
    /// on meadows.
    fn boulders(&self, site: &Site, place: &Place) -> f64 {
        const PATCHES: Waves = waves(720, 90.0, 40.0, 0.6);
        let patch = ramp(self.sum(&PATCHES, site.x, site.z, 0.0), -0.2, 0.6);
        // The slope is that of 32 m, so it is steep at the foot of a cliff too.
        let rock = ramp(place.steep, 0.15, 0.6).max(0.8 * ramp(place.height, 400.0, 1000.0));
        let bare = 1.0 - 0.9 * f64::from(place.cause.sand.max(place.cause.swamp));
        let bare = bare * self.params[Param::Boulders] * site.wild;
        let share = bare * (0.02 + 0.06 * patch + 0.35 * rock * (0.3 + 0.7 * patch));
        let at = [site.x, site.z];
        let seed = self.seed.wrapping_add(730);
        let small = boulder(at, site.step, 5.0, share, seed);
        small.max(boulder(
            at,
            site.step,
            17.0,
            0.6 * share,
            seed.wrapping_add(10),
        ))
    }

    /// Sharp crests where the noise crosses zero; valleys stay smoother.
    fn ridges(&self, site: &Site, level: Level) -> f64 {
        let (mut sum, mut wave, mut amp, mut weight) = (0.0, 16_384.0, 3600.0, 1.0);
        for octave in 80..92 {
            let ridge = if wave >= 2.0 * site.step {
                level.crest(site.x, site.z, [wave; 2], self.seed.wrapping_add(octave))
            } else {
                0.5
            };
            sum += site.blend.strength(wave) * (amp * weight * ridge);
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

fn largest(shares: &Shares) -> Biome {
    let mut largest = Biome::default();
    for biome in Biome::ALL {
        if shares[biome as usize] > shares[largest as usize] {
            largest = biome;
        }
    }
    largest
}

pub fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (z as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// `f64::floor`, which is a slow call where the processor may lack it. For numbers
/// that fit an `i32`.
fn floor(v: f64) -> f64 {
    let whole = v as i32 as f64;
    if whole > v { whole - 1.0 } else { whole }
}

/// Gradient noise, about -1 to 1.
pub(crate) fn noise(x: f64, z: f64, seed: u32) -> f64 {
    layer_noise(x, z, seed, 0).0
}

/// Noise in a layer of a grid in three dimensions, and how it changes going up.
fn layer_noise(x: f64, z: f64, seed: u32, layer: u32) -> (f64, f64) {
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
    let (fx, fz) = (floor(x), floor(z));
    let (xi, zi) = (fx as i32, fz as i32);
    let (u, v) = (x - fx, z - fz);
    let corner = |dx: i32, dz: i32| {
        // Waves of one kind have seeds in a row; layers are far from them.
        let h = hash(
            xi + dx,
            zi + dz,
            seed.wrapping_add(layer.wrapping_mul(7919)),
        );
        let (gx, gz) = GRADIENTS[(h >> 29) as usize];
        // Up or down, by another bit.
        let up = if h >> 28 & 1 == 1 { 0.7 } else { -0.7 };
        (gx * (u - dx as f64) + gz * (v - dz as f64), up)
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (s, t) = (fade(u), fade(v));
    let [a, b, c, d] = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
    let blend = |a: f64, b: f64, c: f64, d: f64| 1.4 * mix(mix(a, b, s), mix(c, d, s), t);
    (blend(a.0, b.0, c.0, d.0), blend(a.1, b.1, c.1, d.1))
}
