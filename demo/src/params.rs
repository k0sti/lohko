//! What can be changed about the huge terrain while it runs. The native panel,
//! the web page and `--set` all come from the table here.

use std::ops::Index;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Subdivisions,
    Seed,
    Size,
    Height,
    Mountains,
    Hills,
    Land,
    Temperature,
    Moisture,
    Volcanoes,
    Trees,
    TreeSize,
    Bushes,
    BushSize,
    Grass,
    GrassSize,
    ObjectRange,
    ObjectDetail,
    Branches,
    Forks,
    Leaves,
}

use Param::*;

/// How to show and limit a parameter.
pub struct Info {
    pub param: Param,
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

const fn info(
    (param, key): (Param, &'static str),
    group: &'static str,
    (label, hint): (&'static str, &'static str),
    [min, max, step, default]: [f64; 4],
) -> Info {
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

const COUNT: usize = Leaves as usize + 1;
const VOXELS: &str = "Voxels";
const TERRAIN: &str = "Terrain";
const OBJECTS: &str = "Objects";
const GROWTH: &str = "Tree growth";

/// In the order of [`Param`].
#[rustfmt::skip]
pub const TABLE: [Info; COUNT] = [
    info((Subdivisions, "subdivisions"), VOXELS, ("Subdivisions", "Times a 1 m voxel is halved: 0 is 1 m, 3 is 1/8 m. Shows only near the ground."), [0.0, 3.0, 1.0, 2.0]),
    info((Seed, "seed"), TERRAIN, ("Seed", "Another number gives another world."), [1.0, 999.0, 1.0, 1.0]),
    info((Size, "size"), TERRAIN, ("Feature size", "Width of everything from continents to bumps. Moves the whole spectrum."), [0.1, 4.0, 0.05, 0.25]),
    info((Height, "height"), TERRAIN, ("Height", "Height of all land and depth of the sea."), [0.1, 3.0, 0.1, 1.0]),
    info((Mountains, "mountains"), TERRAIN, ("Mountains", "Height of mountain ranges alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Hills, "hills"), TERRAIN, ("Hills", "Height of hills and bumps alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Land, "land"), TERRAIN, ("Land", "More land above zero, more sea below."), [-0.4, 0.4, 0.02, 0.0]),
    info((Temperature, "temperature"), TERRAIN, ("Temperature", "Warmer above zero, colder below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Moisture, "moisture"), TERRAIN, ("Moisture", "More forest above zero, more desert below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Volcanoes, "volcanoes"), TERRAIN, ("Volcanoes, %", "Share of places for a volcano that have one."), [0.0, 100.0, 5.0, 40.0]),
    info((Trees, "trees"), OBJECTS, ("Tree density", "Times the usual number."), [0.0, 4.0, 0.1, 1.0]),
    info((TreeSize, "tree-size"), OBJECTS, ("Tree size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Bushes, "bushes"), OBJECTS, ("Bush and rock density", "Times the usual number."), [0.0, 4.0, 0.1, 1.0]),
    info((BushSize, "bush-size"), OBJECTS, ("Bush and rock size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((Grass, "grass"), OBJECTS, ("Grass density", "Times the usual number, flowers included."), [0.0, 4.0, 0.1, 1.0]),
    info((GrassSize, "grass-size"), OBJECTS, ("Grass size", "Times the usual size."), [0.25, 4.0, 0.05, 1.0]),
    info((ObjectRange, "object-range"), OBJECTS, ("View distance", "Each step doubles or halves how far objects show."), [-3.0, 2.0, 1.0, 0.0]),
    info((ObjectDetail, "object-detail"), OBJECTS, ("Polygons", "Steps to finer or coarser models; there are four."), [-3.0, 3.0, 1.0, 0.0]),
    info((Branches, "branches"), GROWTH, ("Branches", "More or fewer at each fork; also tiers of spruces."), [-3.0, 3.0, 1.0, 0.0]),
    info((Forks, "forks"), GROWTH, ("Forks", "Times that branches fork again."), [-1.0, 1.0, 1.0, 0.0]),
    info((Leaves, "leaves"), GROWTH, ("Loose leaves", "Times the usual number, on the finest models."), [0.0, 4.0, 0.25, 1.0]),
];

/// Bars of the terrain spectrum. Bar `i` is for waves of 2^i to 2^(i+1) metres,
/// before the feature size.
pub const BANDS: usize = 20;
/// The top of a bar. Halfway up, waves are as high as usual.
pub const BAR_TOP: f64 = 2.0;
const BAR_STEP: f64 = 0.05;

/// The bar for a wave of at least 1 metre: its binary exponent, which is exact
/// in every runtime, unlike a logarithm.
pub fn band(wave: f64) -> usize {
    let exponent = (wave.to_bits() >> 52 & 0x7ff) as usize;
    exponent.saturating_sub(1023).min(BANDS - 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    values: [f64; COUNT],
    bars: [f64; BANDS],
    /// The one bar that is heard, if not all are.
    solo: Option<u8>,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|i| TABLE[i].default),
            bars: [1.0; BANDS],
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
        let info = &TABLE[param as usize];
        if value.is_finite() {
            let steps = ((value - info.min) / info.step).round();
            // Written as few decimals, so that a value typed or stepped to is
            // the same number.
            let value = ((info.min + steps * info.step) * 1000.0).round() / 1000.0;
            self.values[param as usize] = value.clamp(info.min, info.max);
        }
    }

    /// The usual world, but with features four times as wide as by default.
    /// Tests and benchmarks know places in it.
    pub fn wide() -> Self {
        let mut params = Self::default();
        params.set(Size, 1.0);
        params
    }

    /// How high a bar stands, from 0 to [`BAR_TOP`].
    pub fn bar(&self, band: usize) -> f64 {
        self.bars[band]
    }

    pub fn set_bar(&mut self, band: usize, value: f64) {
        if value.is_finite() {
            let steps = (value.clamp(0.0, BAR_TOP) / BAR_STEP).round();
            self.bars[band] = (steps * BAR_STEP * 1000.0).round() / 1000.0;
        }
    }

    pub fn solo(&self) -> Option<usize> {
        self.solo.map(usize::from)
    }

    pub fn set_solo(&mut self, band: Option<usize>) {
        self.solo = band.filter(|b| *b < BANDS).map(|b| b as u8);
    }

    pub fn reset_bars(&mut self) {
        (self.bars, self.solo) = ([1.0; BANDS], None);
    }

    /// Times the usual height that waves of a bar have: 0 to 8. The cube makes
    /// small changes near the middle fine, and is exact in every runtime.
    pub fn strength(&self, band: usize) -> f64 {
        if self.solo.is_some_and(|s| s as usize != band) {
            return 0.0;
        }
        let bar = self.bars[band];
        bar * bar * bar
    }

    /// Shortest wave of a bar as it is in the world, in metres.
    pub fn wavelength(&self, band: usize) -> f64 {
        (1u32 << band) as f64 * self[Size]
    }

    /// Set a parameter of the table, a bar (`wave-512`, by its shortest wave
    /// before the feature size) or the bar heard alone (`solo`, 0 for none).
    pub fn set_by_key(&mut self, key: &str, value: f64) -> Result<(), String> {
        let exact = |wave: f64| (0..BANDS).find(|&b| (1u32 << b) as f64 == wave);
        if let Some(wave) = key.strip_prefix("wave-") {
            let band = wave.parse().ok().and_then(exact);
            let band = band.ok_or(format!("unknown wave {wave}; waves are 1, 2, 4 ... 524288"))?;
            if !(0.0..=BAR_TOP).contains(&value) {
                return Err(format!("{key} must be 0 to {BAR_TOP}"));
            }
            self.set_bar(band, value);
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
        if !(info.min..=info.max).contains(&value) {
            return Err(format!("{key} must be {} to {}", info.min, info.max));
        }
        self.set(info.param, value);
        Ok(())
    }

    pub fn whole(&self, param: Param) -> i32 {
        self[param] as i32
    }

    /// Do both grow the same plant models?
    pub fn same_models(&self, other: &Self) -> bool {
        [Branches, Forks, Leaves]
            .iter()
            .all(|&p| self[p] == other[p])
    }

    /// How much steeper than usual the ground can get between samples `step`
    /// metres apart, at least 1. Usually every bar adds about as much slope.
    pub fn steepness(&self, step: f64) -> f64 {
        let relief = self[Mountains].max(self[Hills]).max(1.0);
        // Waves too short to be seen in these samples, the longest counting
        // most, and the rest.
        let shortest = (0..BANDS)
            .find(|&b| self.wavelength(b) >= 2.0 * step)
            .unwrap_or(BANDS);
        let (mut unseen, mut share) = (0.0, 1.0);
        for band in (0..shortest).rev() {
            share *= 0.5;
            unseen += share * self.strength(band);
        }
        let seen: f64 = (shortest..BANDS)
            .map(|b| (self.strength(b) - 1.0).max(0.0))
            .sum();
        let bars = unseen.max(1.0 + seen / 6.0);
        (relief * bars * self[Height] / self[Size]).max(1.0)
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

/// The table as JSON, for the web page.
pub fn json() -> String {
    let entries: Vec<_> = TABLE
        .iter()
        .map(|i| {
            format!(
                "{{\"key\":{:?},\"group\":{:?},\"label\":{:?},\"hint\":{:?},\"min\":{},\"max\":{},\"step\":{},\"value\":{}}}",
                i.key, i.group, i.label, i.hint, i.min, i.max, i.step, i.default
            )
        })
        .collect();
    format!("[{}]", entries.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_follows_the_order_of_params() {
        for (i, info) in TABLE.iter().enumerate() {
            assert_eq!(info.param as usize, i, "{}", info.key);
            // Setting the default must not move it.
            let mut params = Params::default();
            params.set(info.param, info.default);
            assert_eq!(params, Params::default(), "{}", info.key);
        }
    }

    #[test]
    fn bars_scale_their_own_waves() {
        for (wave, bar) in [(1.0, 0), (1.5, 0), (2.0, 1), (3072.0, 11), (4096.0, 12)] {
            assert_eq!(band(wave), bar);
        }
        assert_eq!((band(0.3), band(1e9)), (0, BANDS - 1));
        let mut params = Params::default();
        assert!((0..BANDS).all(|b| params.strength(b) == 1.0));
        assert!(params.set_by_key("wave-500", 1.0).is_err());
        assert!(params.set_by_key("wave-512", 2.1).is_err());
        assert!(params.set_by_key("solo", 3.0).is_err());
        params.set_by_key("wave-512", 2.0).unwrap();
        params.set_by_key("wave-1", 0.0).unwrap();
        assert_eq!([0, 1, 9].map(|b| params.strength(b)), [0.0, 1.0, 8.0]);
        params.set_by_key("solo", 512.0).unwrap();
        assert_eq!([0, 1, 9].map(|b| params.strength(b)), [0.0, 0.0, 8.0]);
        params.set_by_key("solo", 0.0).unwrap();
        assert_eq!(params.strength(1), 1.0);
        params.reset_bars();
        assert_eq!(params, Params::default());
    }

    #[test]
    fn bad_values_are_refused() {
        let mut params = Params::default();
        assert!(params.set_by_key("subdivisions", 4.0).is_err());
        assert!(params.set_by_key("height", f64::NAN).is_err());
        assert!(params.set_by_key("nothing", 1.0).is_err());
        assert_eq!(params, Params::default());
        params.set_by_key("subdivisions", 3.0).unwrap();
        assert_eq!(params.whole(Subdivisions), 3);
    }
}
