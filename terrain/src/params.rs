//! What can be changed about the huge terrain while it runs. The native panel,
//! the web page and `--set` all come from the table here.

use std::ops::Index;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    /// Of the noise; the ground is one height per place at 0.
    Vertical,
    Subdivisions,
    Seed,
    Size,
    Shift,
    Height,
    Mountains,
    Hills,
    Land,
    Temperature,
    Moisture,
    Volcanoes,
    VolcanoHeight,
    VolcanoSize,
    Rivers,
    RiverSize,
    Dunes,
    RedRock,
    RedRockSize,
    Swamps,
    SwampSize,
    Rough,
    Boulders,
    Bulge,
    Cities,
    Trees,
    TreeSize,
    Bushes,
    BushSize,
    Grass,
    GrassSize,
    Pebbles,
    PebbleSize,
    Variety,
    ObjectRange,
    ObjectDetail,
}

use Param::*;

/// Kinds of land, by climate. They blend into each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Biome {
    Tundra,
    Taiga,
    #[default]
    Forest,
    Steppe,
    Savanna,
    Jungle,
    Desert,
    RedRock,
    Swamp,
    /// Not by climate: cities stand here and there.
    City,
}

impl Biome {
    pub const ALL: [Self; 10] = [
        Self::Tundra,
        Self::Taiga,
        Self::Forest,
        Self::Steppe,
        Self::Savanna,
        Self::Jungle,
        Self::Desert,
        Self::RedRock,
        Self::Swamp,
        Self::City,
    ];

    /// Also the group in [`TABLE`] of what only this biome has.
    pub fn name(self) -> &'static str {
        [
            "Tundra", "Taiga", "Forest", "Steppe", "Savanna", "Jungle", DESERT, RED_ROCK, SWAMP,
            CITY,
        ][self as usize]
    }

    /// For `--set` and scripts.
    pub fn key(self) -> &'static str {
        [
            "tundra", "taiga", "forest", "steppe", "savanna", "jungle", "desert", "red-rock",
            "swamp", "city",
        ][self as usize]
    }

    /// Bars that do something, from the shortest waves. A swamp is level, and too
    /// small to move continents. So is a city, but for its edge.
    pub fn bands(self) -> usize {
        if matches!(self, Self::Swamp | Self::City) {
            15
        } else {
            BANDS
        }
    }
}

/// What every biome has a setting for, on top of the one for all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
    Vertical,
    Relief,
    Trees,
    Bushes,
    Grass,
}

const TRAIT_COUNT: usize = Trait::Grass as usize + 1;

/// In the order of [`Trait`].
#[rustfmt::skip]
pub const TRAITS: [Info<Trait>; TRAIT_COUNT] = [
    info((Trait::Vertical, "y"), "", ("Y multiplier", "Added to the one of all land; below 0 takes away from it."), [-4.0, 4.0, 0.1, 0.0]),
    info((Trait::Relief, "relief"), "", ("Mountains and hills", "Times the height that they have everywhere."), [0.0, 4.0, 0.1, 1.0]),
    info((Trait::Trees, "trees"), "", ("Trees", "Times the density under Objects."), [0.0, 4.0, 0.1, 1.0]),
    info((Trait::Bushes, "bushes"), "", ("Bushes and rocks", "Times the density under Objects."), [0.0, 4.0, 0.1, 1.0]),
    info((Trait::Grass, "grass"), "", ("Grass", "Times the density under Objects."), [0.0, 4.0, 0.1, 1.0]),
];

/// How to show and limit a parameter.
pub struct Info<P = Param> {
    pub param: P,
    /// For `--set` and scripts.
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub default: f64,
}

impl<P> Info<P> {
    /// The nearest allowed value.
    pub(crate) fn nearest(&self, value: f64) -> f64 {
        let steps = ((value - self.min) / self.step).round();
        // Written as few decimals, so that a value typed or stepped to is the same
        // number.
        let value = ((self.min + steps * self.step) * 1000.0).round() / 1000.0;
        value.clamp(self.min, self.max)
    }

    pub(crate) fn json(&self, group: &str) -> String {
        format!(
            "{{\"key\":{:?},\"group\":{group:?},\"label\":{:?},\"hint\":{:?},\"min\":{},\"max\":{},\"step\":{},\"value\":{}}}",
            self.key, self.label, self.hint, self.min, self.max, self.step, self.default
        )
    }

    fn check(&self, value: f64) -> Result<(), String> {
        if (self.min..=self.max).contains(&value) {
            return Ok(());
        }
        Err(format!("{} must be {} to {}", self.key, self.min, self.max))
    }
}

pub(crate) const fn info<P: Copy>(
    (param, key): (P, &'static str),
    group: &'static str,
    (label, hint): (&'static str, &'static str),
    [min, max, step, default]: [f64; 4],
) -> Info<P> {
    Info {
        param,
        key,
        group,
        label,
        hint,
        min,
        max,
        step,
        default,
    }
}

const COUNT: usize = ObjectDetail as usize + 1;
const VOXELS: &str = "Voxels";
const TERRAIN: &str = "Terrain";
const LANDFORMS: &str = "Landforms";
const DESERT: &str = "Desert";
const RED_ROCK: &str = "Red rock";
const SWAMP: &str = "Swamp";
const OWN_HEIGHTS: &str = "Maps with heights";
const CITY: &str = "City";
const OBJECTS: &str = "Objects";

/// In the order of [`Param`].
#[rustfmt::skip]
pub const TABLE: [Info; COUNT] = [
    info((Vertical, "y"), "", ("Y multiplier", "How fast waves change going up. 0 is plain hills; more gives overhangs, arches and holes, and takes longer to load."), [0.0, 4.0, 0.1, 0.0]),
    info((Subdivisions, "subdivisions"), VOXELS, ("Subdivisions", "Times a 1 m voxel is halved: 0 is 1 m, 3 is 1/8 m. Shows only near the ground."), [0.0, 3.0, 1.0, 2.0]),
    info((Seed, "seed"), TERRAIN, ("Seed", "Another number gives another world."), [1.0, 999.0, 1.0, 1.0]),
    info((Size, "size"), TERRAIN, ("Feature size", "Width of everything from continents to bumps. Moves the whole spectrum."), [0.1, 4.0, 0.05, 0.25]),
    info((Shift, "shift"), TERRAIN, ("Octave shift", "Each step makes everything twice as large, or half: widths and heights alike."), [-3.0, 3.0, 1.0, 0.0]),
    info((Height, "height"), TERRAIN, ("Height", "Height of all land and depth of the sea."), [0.1, 3.0, 0.1, 1.0]),
    info((Mountains, "mountains"), TERRAIN, ("Mountains", "Height of mountain ranges alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Hills, "hills"), TERRAIN, ("Hills", "Height of hills and bumps alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Land, "land"), TERRAIN, ("Land", "More land above zero, more sea below."), [-0.4, 0.4, 0.02, 0.0]),
    info((Temperature, "temperature"), TERRAIN, ("Temperature", "Warmer above zero, colder below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Moisture, "moisture"), TERRAIN, ("Moisture", "More forest above zero, more desert below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Volcanoes, "volcanoes"), LANDFORMS, ("Volcanoes, %", "Share of places for a volcano that have one."), [0.0, 100.0, 5.0, 40.0]),
    info((VolcanoHeight, "volcano-height"), LANDFORMS, ("Volcano height", "Times the usual height; 0 is none."), [0.0, 3.0, 0.1, 1.0]),
    info((VolcanoSize, "volcano-size"), LANDFORMS, ("Volcano size", "Width of the whole cone. Its height follows."), [-3.0, 1.5, 0.5, 0.0]),
    info((Rivers, "rivers"), LANDFORMS, ("Rivers", "Depth of valleys and river beds; 0 is none."), [0.0, 3.0, 0.1, 1.0]),
    info((RiverSize, "river-size"), LANDFORMS, ("River valley size", "Width of the valley. Rivers lie as much farther apart."), [-2.0, 2.0, 0.5, 0.0]),
    info((Dunes, "dunes"), DESERT, ("Dunes", "Times the usual height; 0 is none."), [0.0, 3.0, 0.1, 1.0]),
    info((RedRock, "red-rock"), RED_ROCK, ("Plateaus", "Height of terraced plateaus; 0 is none."), [0.0, 3.0, 0.1, 1.0]),
    info((RedRockSize, "red-rock-size"), RED_ROCK, ("Area size", "Width of an area of them."), [-2.0, 2.0, 0.5, 0.0]),
    info((Swamps, "swamps"), SWAMP, ("Pools", "How far wet lowland is levelled to pools; 0 is not at all."), [0.0, 1.0, 0.1, 1.0]),
    info((SwampSize, "swamp-size"), SWAMP, ("Pool size", "Width of the largest pools."), [-2.0, 2.0, 0.5, 0.0]),
    info((Rough, "rough"), OWN_HEIGHTS, ("Rough ground", "Height of hummocks and outcrops between the cells of a map with heights of its own; 0 is none."), [0.0, 2.0, 0.1, 1.0]),
    info((Boulders, "boulders"), OWN_HEIGHTS, ("Boulders", "Times the usual number in the ground there. At 0 rocks lie on it instead, as on other land."), [0.0, 4.0, 0.1, 1.0]),
    info((Bulge, "bulge"), OWN_HEIGHTS, ("Bulges", "How fast the bumps there change going up. Over 0 rocks lean over and have hollows under them."), [0.0, 4.0, 0.1, 0.0]),
    info((Cities, "cities"), CITY, ("People", "How many people live in the world: from lone houses and villages to cities with towers. 0 is nobody. None in a world with overhangs."), [0.0, 100.0, 5.0, 50.0]),
    info((Trees, "trees"), OBJECTS, ("Tree density", "Times the usual number."), [0.0, 4.0, 0.1, 1.0]),
    info((TreeSize, "tree-size"), OBJECTS, ("Tree size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Bushes, "bushes"), OBJECTS, ("Bush and rock density", "Times the usual number."), [0.0, 4.0, 0.1, 1.0]),
    info((BushSize, "bush-size"), OBJECTS, ("Bush and rock size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Grass, "grass"), OBJECTS, ("Grass density", "Times the usual number, flowers included."), [0.0, 4.0, 0.1, 1.0]),
    info((GrassSize, "grass-size"), OBJECTS, ("Grass size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Pebbles, "pebbles"), OBJECTS, ("Pebbles", "Times the usual number of small stones, most on shores and slopes."), [0.0, 4.0, 0.1, 1.0]),
    info((PebbleSize, "pebble-size"), OBJECTS, ("Pebble size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Variety, "variety"), OBJECTS, ("Variety", "How much objects of a kind differ in size, height and colour. At 0 all are alike; most are near the middle."), [0.0, 2.0, 0.05, 1.0]),
    info((ObjectRange, "object-range"), OBJECTS, ("View distance", "Each step doubles or halves how far objects show."), [-3.0, 2.0, 1.0, 0.0]),
    info((ObjectDetail, "object-detail"), OBJECTS, ("Polygons", "Steps to finer or coarser models of grass, flowers, ferns and reeds; there are four."), [-3.0, 3.0, 1.0, 0.0]),
];

/// Bars of the terrain spectrum. Bar `i` is for waves of 2^i to 2^(i+1) metres,
/// before the feature size.
pub const BANDS: usize = 20;
/// The top of a bar. Halfway up, waves are as high as usual.
pub const BAR_TOP: f64 = 2.0;
const BAR_STEP: f64 = 0.05;

/// A shape of the land that does not follow the spectrum.
pub struct Landform {
    pub name: &'static str,
    pub strength: Param,
    pub size: Param,
    /// Usual width in metres, before the feature size.
    pub metres: f64,
}

pub const FORMS: [Landform; 4] = [
    Landform {
        name: "Volcano",
        strength: VolcanoHeight,
        size: VolcanoSize,
        metres: 26_000.0,
    },
    Landform {
        name: "River valley",
        strength: Rivers,
        size: RiverSize,
        metres: 8400.0,
    },
    Landform {
        name: "Terraced rock",
        strength: RedRock,
        size: RedRockSize,
        metres: 98_304.0,
    },
    Landform {
        name: "Swamp pool",
        strength: Swamps,
        size: SwampSize,
        metres: 160.0,
    },
];

/// Two to the power of `octaves`, in halves. Exact in every runtime.
fn octaves(octaves: f64) -> f64 {
    let whole = octaves.floor();
    let power = f64::from_bits(((1023 + whole as i64) as u64) << 52);
    if octaves > whole {
        power * std::f64::consts::SQRT_2
    } else {
        power
    }
}

/// The bar for a wave of at least 1 metre: its binary exponent, which is exact
/// in every runtime, unlike a logarithm.
pub fn band(wave: f64) -> usize {
    let exponent = (wave.to_bits() >> 52 & 0x7ff) as usize;
    exponent.saturating_sub(1023).min(BANDS - 1)
}

/// What a biome changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Land {
    values: [f64; TRAIT_COUNT],
    bars: [f64; BANDS],
}

impl Default for Land {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|i| TRAITS[i].default),
            bars: [1.0; BANDS],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    values: [f64; COUNT],
    /// Of the spectrum for all land.
    bars: [f64; BANDS],
    biomes: [Land; Biome::ALL.len()],
    /// The one bar that is heard, if not all are.
    solo: Option<u8>,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|i| TABLE[i].default),
            bars: [1.0; BANDS],
            biomes: Default::default(),
            solo: None,
        }
    }
}

impl Index<Param> for Params {
    type Output = f64;
    fn index(&self, param: Param) -> &f64 {
        &self.values[param as usize]
    }
}

impl Params {
    /// Set to the nearest allowed value.
    pub fn set(&mut self, param: Param, value: f64) {
        if value.is_finite() {
            self.values[param as usize] = TABLE[param as usize].nearest(value);
        }
    }

    /// A setting of one biome.
    pub fn biome(&self, biome: Biome, which: Trait) -> f64 {
        self.biomes[biome as usize].values[which as usize]
    }

    pub fn set_biome(&mut self, biome: Biome, which: Trait, value: f64) {
        if value.is_finite() {
            let nearest = TRAITS[which as usize].nearest(value);
            self.biomes[biome as usize].values[which as usize] = nearest;
        }
    }

    /// The highest that a setting is in any biome.
    pub fn most(&self, which: Trait) -> f64 {
        let values = Biome::ALL.map(|b| self.biome(b, which));
        values.into_iter().fold(0.0, f64::max)
    }

    /// How fast noise changes going up in a biome, 0 to 4.
    pub fn vertical(&self, biome: Biome) -> f64 {
        (self[Vertical] + self.biome(biome, Trait::Vertical)).clamp(0.0, 4.0)
    }

    /// Can there be ground over air anywhere?
    pub fn is_deep(&self) -> bool {
        Biome::ALL.iter().any(|&b| self.vertical(b) > 0.0)
    }

    /// Do biomes differ from what is set for all land?
    pub fn has_biomes(&self) -> bool {
        self.biomes != Self::default().biomes
    }

    /// The usual world, but with features four times as wide as by default.
    /// Tests and benchmarks know places in it.
    pub fn wide() -> Self {
        let mut params = Self::default();
        params.set(Size, 1.0);
        params
    }

    /// How high a bar stands, from 0 to [`BAR_TOP`]: of a biome, or of all land.
    pub fn bar(&self, biome: Option<Biome>, band: usize) -> f64 {
        match biome {
            Some(biome) => self.biomes[biome as usize].bars[band],
            None => self.bars[band],
        }
    }

    pub fn set_bar(&mut self, biome: Option<Biome>, band: usize, value: f64) {
        if value.is_finite() && band < biome.map_or(BANDS, Biome::bands) {
            let steps = (value.clamp(0.0, BAR_TOP) / BAR_STEP).round();
            self.bars_of(biome)[band] = (steps * BAR_STEP * 1000.0).round() / 1000.0;
        }
    }

    fn bars_of(&mut self, biome: Option<Biome>) -> &mut [f64; BANDS] {
        match biome {
            Some(biome) => &mut self.biomes[biome as usize].bars,
            None => &mut self.bars,
        }
    }

    pub fn solo(&self) -> Option<usize> {
        self.solo.map(usize::from)
    }

    pub fn set_solo(&mut self, band: Option<usize>) {
        self.solo = band.filter(|b| *b < BANDS).map(|b| b as u8);
    }

    pub fn reset_bars(&mut self, biome: Option<Biome>) {
        *self.bars_of(biome) = [1.0; BANDS];
        self.solo = None;
    }

    /// Times the usual height that waves of a bar have on all land: 0 to 8. The cube makes
    /// small changes near the middle fine, and is exact in every runtime.
    pub fn strength(&self, band: usize) -> f64 {
        if self.solo.is_some_and(|s| s as usize != band) {
            return 0.0;
        }
        let bar = self.bars[band];
        bar * bar * bar
    }

    /// The same in a biome, both spectra together.
    pub fn strength_in(&self, biome: Biome, band: usize) -> f64 {
        let bar = self.biomes[biome as usize].bars[band];
        self.strength(band) * (bar * bar * bar)
    }

    /// The most that it is in any biome.
    fn peak(&self, band: usize) -> f64 {
        let strengths = Biome::ALL.map(|b| self.strength_in(b, band));
        strengths.into_iter().fold(0.0, f64::max)
    }

    /// Shortest wave of a bar as it is in the world, in metres.
    pub fn wavelength(&self, band: usize) -> f64 {
        (1u32 << band) as f64 * self.size()
    }

    /// Times the usual width of everything.
    pub fn size(&self) -> f64 {
        self[Size] * octaves(self[Shift])
    }

    /// Times the usual height of everything.
    pub fn height(&self) -> f64 {
        self[Height] * octaves(self[Shift])
    }

    /// Times the usual width, for the size of a landform.
    pub fn scale(&self, size: Param) -> f64 {
        octaves(self[size])
    }

    /// Width of a landform in the world, in metres.
    pub fn width(&self, form: &Landform) -> f64 {
        form.metres * self.scale(form.size) * self.size()
    }

    /// Where a width belongs in the spectrum: 0 at its left end, 1 at its right.
    pub fn place(&self, metres: f64) -> f32 {
        1.0 - ((metres / self.size()).log2() / BANDS as f64) as f32
    }

    /// Take away everything that makes the ground uneven, or only a biome's waves.
    pub fn flatten(&mut self, biome: Option<Biome>) {
        *self.bars_of(biome) = [0.0; BANDS];
        self.solo = None;
        if biome.is_some() {
            return;
        }
        FORMS.iter().for_each(|f| self.set(f.strength, 0.0));
        self.set(Cities, 0.0);
    }

    /// How people read a value of a parameter.
    pub fn describe(&self, param: Param, value: f64) -> String {
        if let Some(form) = FORMS.iter().find(|f| f.size == param) {
            return length(form.metres * octaves(value) * self.size());
        }
        if param == Shift {
            return format!("× {}", octaves(value));
        }
        let decimals = if TABLE[param as usize].step < 1.0 {
            2
        } else {
            0
        };
        format!("{value:.decimals$}")
    }

    /// Set a parameter of the table, a bar (`wave-512`, by its shortest wave
    /// before the feature size) or the bar heard alone (`solo`, 0 for none). Of a
    /// biome with its key first: `taiga.wave-512`, `taiga.trees`.
    pub fn set_by_key(&mut self, name: &str, value: f64) -> Result<(), String> {
        let (biome, key) = match name.split_once('.') {
            Some((biome, key)) => {
                let known = Biome::ALL.into_iter().find(|b| b.key() == biome);
                (Some(known.ok_or(format!("unknown biome {biome}"))?), key)
            }
            None => (None, name),
        };
        let exact = |wave: f64| (0..BANDS).find(|&b| (1u32 << b) as f64 == wave);
        if let Some(wave) = key.strip_prefix("wave-") {
            let band = wave.parse().ok().and_then(exact);
            let band = band.ok_or(format!("unknown wave {wave}; waves are 1, 2, 4 ... 524288"))?;
            if !(0.0..=BAR_TOP).contains(&value) {
                return Err(format!("{key} must be 0 to {BAR_TOP}"));
            }
            self.set_bar(biome, band, value);
            return Ok(());
        }
        if let Some(biome) = biome {
            let info = TRAITS.iter().find(|i| i.key == key);
            let info = info.ok_or(format!("unknown parameter {name}"))?;
            info.check(value)?;
            self.set_biome(biome, info.param, value);
            return Ok(());
        }
        if key == "solo" {
            let band = exact(value);
            if band.is_none() && value != 0.0 {
                return Err("solo must be 0 or a wave: 1, 2, 4 ... 524288".into());
            }
            self.set_solo(band);
            return Ok(());
        }
        let info = TABLE.iter().find(|i| i.key == key);
        let info = info.ok_or(format!("unknown parameter {key}"))?;
        info.check(value)?;
        self.set(info.param, value);
        Ok(())
    }

    /// The value that [`Self::set_by_key`] sets.
    pub fn by_key(&self, name: &str) -> Option<f64> {
        let (biome, key) = match name.split_once('.') {
            Some((biome, key)) => (
                Some(Biome::ALL.into_iter().find(|b| b.key() == biome)?),
                key,
            ),
            None => (None, name),
        };
        if let Some(wave) = key.strip_prefix("wave-") {
            let wave: u32 = wave.parse().ok()?;
            let band = (0..BANDS).find(|b| 1 << b == wave)?;
            return Some(self.bar(biome, band));
        }
        if let Some(biome) = biome {
            let info = TRAITS.iter().find(|i| i.key == key)?;
            return Some(self.biome(biome, info.param));
        }
        if key == "solo" {
            return Some(self.solo().map_or(0.0, |b| (1 << b) as f64));
        }
        Some(self[TABLE.iter().find(|i| i.key == key)?.param])
    }

    /// Lowest, highest, step and usual value for [`Self::set_by_key`], but for bars.
    pub fn limits(name: &str) -> Option<[f64; 4]> {
        fn of<P>(i: &Info<P>) -> [f64; 4] {
            [i.min, i.max, i.step, i.default]
        }
        match name.split_once('.') {
            Some((_, key)) => TRAITS.iter().find(|i| i.key == key).map(of),
            None => TABLE.iter().find(|i| i.key == name).map(of),
        }
    }

    /// [`Self::describe`] for a setting by its key.
    pub fn describe_by_key(&self, name: &str, value: f64) -> String {
        match TABLE.iter().find(|i| i.key == name) {
            Some(info) => self.describe(info.param, value),
            None => format!("{value:.2}"),
        }
    }

    pub fn whole(&self, param: Param) -> i32 {
        self[param] as i32
    }

    /// How much steeper than usual the ground can get between samples `step`
    /// metres apart, at least 1. Usually every bar adds about as much slope.
    pub fn steepness(&self, step: f64) -> f64 {
        let relief = [
            self[Mountains] * self.most(Trait::Relief),
            self[Hills] * self.most(Trait::Relief),
            self[Dunes],
            self[VolcanoHeight],
            self[RedRock] / self.scale(RedRockSize),
            1.0 / self.scale(RiverSize),
        ];
        let relief = relief.into_iter().fold(1.0, f64::max);
        // Waves too short to be seen in these samples, the longest counting
        // most, and the rest.
        let shortest = (0..BANDS)
            .find(|&b| self.wavelength(b) >= 2.0 * step)
            .unwrap_or(BANDS);
        let (mut unseen, mut share) = (0.0, 1.0);
        for band in (0..shortest).rev() {
            share *= 0.5;
            unseen += share * self.peak(band);
        }
        let seen: f64 = (shortest..BANDS)
            .map(|b| (self.peak(b) - 1.0).max(0.0))
            .sum();
        let bars = unseen.max(1.0 + seen / 6.0);
        (relief * bars * self.height() / self.size()).max(1.0)
    }
}

/// A length for people: "256 m", "1.5 km".
pub fn length(metres: f64) -> String {
    let (value, unit) = if metres >= 1000.0 {
        // Bars are powers of two, and so are these kilometres.
        (metres / 1024.0, "km")
    } else {
        (metres, "m")
    };
    let digits = if value < 1.0 {
        100.0
    } else if value < 10.0 {
        10.0
    } else {
        1.0
    };
    format!("{} {unit}", (value * digits).round() / digits)
}

/// The landforms and their place in the spectrum as JSON, for the web page.
pub fn landforms(params: &Params) -> String {
    let forms = FORMS.each_ref().map(|f| {
        let info = &TABLE[f.strength as usize];
        format!(
            "{{\"name\":{:?},\"key\":{:?},\"place\":{},\"strength\":{}}}",
            f.name,
            info.key,
            params.place(params.width(f)),
            params[f.strength] / info.max
        )
    });
    format!("[{}]", forms.join(","))
}

/// The table as JSON, for the web page.
pub fn json() -> String {
    format!("[{}]", TABLE.each_ref().map(|i| i.json(i.group)).join(","))
}

/// The biomes with their settings and number of bars as JSON, for the web page.
pub fn biomes() -> String {
    let biomes = Biome::ALL.map(|b| {
        format!(
            "{{\"name\":{:?},\"key\":{:?},\"bars\":{},\"settings\":[{}]}}",
            b.name(),
            b.key(),
            b.bands(),
            TRAITS.each_ref().map(|i| i.json(b.name())).join(",")
        )
    });
    format!("[{}]", biomes.join(","))
}
