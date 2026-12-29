//! What voxels are made of. Every material has four shades, and its pattern says which one a voxel
//! gets.

use std::collections::BTreeMap;

use glam::Vec3;

/// A material, by its place in [`Materials`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mat(u16);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pattern {
    /// Nearly even, each block of 8 voxels a little different.
    Plate,
    /// Boards with streaks.
    Grain,
    /// Blotches and specks.
    Rock,
    /// Courses with mortar.
    Brick,
    Weave,
    #[default]
    Plain,
}

impl Pattern {
    pub const ALL: [(&str, Self); 6] = [
        ("brick", Self::Brick),
        ("grain", Self::Grain),
        ("plain", Self::Plain),
        ("plate", Self::Plate),
        ("rock", Self::Rock),
        ("weave", Self::Weave),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub colour: [u8; 3],
    pub pattern: Pattern,
    /// How far apart its shades are, 0 to 0.5.
    pub spread: f32,
    /// It is dark without power.
    pub glows: bool,
    /// How much one sees through it: 0 is nothing. What is behind takes on its colour.
    pub clear: f32,
    /// Its surface moves as water does.
    pub waves: bool,
    /// Kilograms in a cubic metre.
    pub weight: f32,
    /// How much it holds what slides on it: 0 is ice, 1 is rubber.
    pub grip: f32,
    /// How much of its speed it keeps when it hits something: 0 is clay, 1 loses nothing.
    pub bounce: f32,
    /// 0 is a pillow, 1 is steel.
    pub hard: f32,
    /// How much corners and steps give way in models: 0 leaves them sharp.
    pub round: f32,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            colour: [0; 3],
            pattern: Pattern::default(),
            spread: 0.0,
            glows: false,
            clear: 0.0,
            waves: false,
            weight: 1000.0,
            grip: 0.6,
            bounce: 0.0,
            hard: 0.7,
            round: 0.0,
        }
    }
}

impl Material {
    /// What the last number of a normal says: 0 for what is solid, and else how clear it is, less
    /// than 0 if it has waves.
    pub(crate) fn mark(&self) -> i8 {
        if self.clear <= 0.0 {
            return 0;
        }
        let clear = 1 + (self.clear.min(1.0) * 126.0) as i8;
        if self.waves { -clear } else { clear }
    }
}

const SHADES: usize = 4;

#[derive(Debug, Default)]
pub struct Materials {
    places: BTreeMap<String, u16>,
    all: Vec<Material>,
    pub(crate) shades: Vec<[u8; 3]>,
}

impl Materials {
    /// More than [`Self::MOST`] have no place.
    pub fn new(all: BTreeMap<String, Material>) -> Self {
        let mut own = Self::default();
        for (place, (name, material)) in all.into_iter().take(Self::MOST).enumerate() {
            own.places.insert(name, place as u16);
            own.all.push(material);
            let s = material.spread;
            own.shades
                .extend([1.0 + s, 1.0, 1.0 - s, 1.0 - 2.0 * s].map(|k| {
                    material
                        .colour
                        .map(|c| (c as f32 * k).clamp(0.0, 255.0) as u8)
                }));
        }
        own
    }

    pub const MOST: usize = u16::MAX as usize / SHADES;

    pub fn find(&self, name: &str) -> Option<Mat> {
        self.places.get(name).copied().map(Mat)
    }

    /// Whether a colour is a shade of something that glows.
    pub(crate) fn glows(&self, colour: [u8; 3]) -> bool {
        let glowing = self.all.iter().zip(self.shades.chunks(SHADES));
        glowing
            .into_iter()
            .any(|(m, shades)| m.glows && shades.contains(&colour))
    }

    pub fn get(&self, m: Mat) -> &Material {
        &self.all[usize::from(m.0)]
    }

    /// What the last number of a normal says of the material of a shade.
    pub(crate) fn mark(&self, colour: [u8; 3]) -> i8 {
        let own = self.all.iter().zip(self.shades.chunks(SHADES));
        let mut own = own.filter(|(m, shades)| m.clear > 0.0 && shades.contains(&colour));
        own.next().map_or(0, |(m, _)| m.mark())
    }

    /// Its four shades. The alpha is 0 where it glows.
    pub(crate) fn colours(&self, m: Mat) -> [[u8; 4]; SHADES] {
        let first = usize::from(m.0) * SHADES;
        let alpha = if self.get(m).glows { 0 } else { 255 };
        std::array::from_fn(|i| {
            let [r, g, b] = self.shades[first + i];
            [r, g, b, alpha]
        })
    }

    /// The material that a shade belongs to.
    pub(crate) fn of_shade(&self, shade: u16) -> &Material {
        &self.all[usize::from(shade) / SHADES]
    }

    /// Which material a shade belongs to, as a place in `names`.
    pub(crate) fn place_of_shade(&self, shade: u16) -> usize {
        usize::from(shade) / SHADES
    }

    pub(crate) fn names(&self) -> Vec<&str> {
        let mut all = vec![""; self.all.len()];
        for (name, place) in &self.places {
            all[usize::from(*place)] = name;
        }
        all
    }

    /// The shade at a place, as a number in `shades`.
    pub(crate) fn shade(&self, m: Mat, p: Vec3) -> u16 {
        let at = |size: f32| (p / size).floor().as_ivec3().to_array();
        let [x, y, z] = at(1.0);
        let k = match self.all[m.0 as usize].pattern {
            Pattern::Plain => 1,
            Pattern::Plate => (noise(at(8.0)) * 3.0) as u16,
            Pattern::Grain => {
                // Boards four voxels wide, with streaks along x and z alike.
                let board = noise([x.div_euclid(4), y.div_euclid(4), z.div_euclid(4)]);
                let streak = noise([(x + z).div_euclid(7), y, 5]);
                ((board * 0.5 + streak * 0.5) * 4.0) as u16
            }
            Pattern::Rock => {
                let v = noise(at(3.0)) * 0.6 + noise([x, y, z]) * 0.4;
                (v * 4.0) as u16
            }
            Pattern::Brick => {
                let row = y.div_euclid(4);
                let along = x + z + if row & 1 == 0 { 0 } else { 4 };
                if y.rem_euclid(4) == 3 || along.rem_euclid(8) == 7 {
                    3
                } else {
                    (noise([row, along.div_euclid(8), 1]) * 3.0) as u16
                }
            }
            Pattern::Weave => ((x + z).div_euclid(2) + y.div_euclid(2)).rem_euclid(2) as u16 * 2,
        };
        m.0 * SHADES as u16 + k.min(3)
    }
}

/// 0 to 1, the same for the same place.
pub(crate) fn noise([x, y, z]: [i32; 3]) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h = (h ^ h >> 13).wrapping_mul(0x5bd1_e995);
    (h ^ h >> 15) as f32 / u32::MAX as f32
}
