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
    info((Size, "size"), TERRAIN, ("Feature size", "Width of everything from continents to bumps."), [0.25, 4.0, 0.25, 1.0]),
    info((Height, "height"), TERRAIN, ("Height", "Height of all land and depth of the sea."), [0.1, 3.0, 0.1, 1.0]),
    info((Mountains, "mountains"), TERRAIN, ("Mountains", "Height of mountain ranges alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Hills, "hills"), TERRAIN, ("Hills", "Height of hills and bumps alone."), [0.0, 2.5, 0.1, 1.0]),
    info((Land, "land"), TERRAIN, ("Land", "More land above zero, more sea below."), [-0.4, 0.4, 0.02, 0.0]),
    info((Temperature, "temperature"), TERRAIN, ("Temperature", "Warmer above zero, colder below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Moisture, "moisture"), TERRAIN, ("Moisture", "More forest above zero, more desert below."), [-0.5, 0.5, 0.02, 0.0]),
    info((Volcanoes, "volcanoes"), TERRAIN, ("Volcanoes, %", "Share of 200 km squares with a volcano."), [0.0, 100.0, 5.0, 40.0]),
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params([f64; COUNT]);

impl Default for Params {
    fn default() -> Self {
        Self(std::array::from_fn(|i| TABLE[i].default))
    }
}

impl Index<Param> for Params {
    type Output = f64;
    fn index(&self, param: Param) -> &f64 {
        &self.0[param as usize]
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
            self.0[param as usize] = value.clamp(info.min, info.max);
        }
    }

    pub fn set_by_key(&mut self, key: &str, value: f64) -> Result<(), String> {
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

    /// How much steeper than usual the ground can get, at least 1.
    pub fn steepness(&self) -> f64 {
        let relief = self[Mountains].max(self[Hills]).max(1.0);
        (relief * self[Height] / self[Size]).max(1.0)
    }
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
