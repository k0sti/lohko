//! What voxels are made of. Every material has four shades, and its pattern says which one a voxel
//! gets.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use lohko_render::surface::{SurfaceMap, SurfaceStyle};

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
    /// From a mirror to a matt surface.
    pub rough: f32,
    /// How much of the surface is bare metal.
    pub metal: f32,
    /// Rain darkens and polishes exposed surfaces. None uses the pattern default.
    pub wettable: Option<bool>,
    /// Angle in degrees up to which cut facets share lighting. Zero leaves them flat.
    pub crease: f32,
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
            rough: 0.9,
            metal: 0.0,
            wettable: None,
            crease: 0.,
            round: 0.0,
        }
    }
}

impl Material {
    // Model alpha used to be just a switch. Keep 0 for light and 255 for old models.
    fn finish(&self) -> u8 {
        if self.glows {
            return 0;
        }
        let rough = (self.rough * 20.).round() as u8;
        let metal = (self.metal * 4.).round() as u8;
        // Old snow materials used light rock with roughness 0.7. An explicit
        // rain response always wins, even for the same colour and finish.
        let snow = rough == 14 && self.colour[0] > 178 && self.colour[2] > 178;
        let porous = self.wettable.unwrap_or(
            matches!(
                self.pattern,
                Pattern::Rock | Pattern::Brick | Pattern::Plate
            ) && rough >= 14
                && metal == 0
                && !snow,
        );
        1 + rough + 21 * metal + 128 * u8::from(porous)
    }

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

#[derive(Clone, Debug, Default)]
pub struct Materials {
    places: BTreeMap<String, u16>,
    /// Other names of the same.
    also: BTreeMap<String, u16>,
    all: Vec<Material>,
    pub(crate) shades: Vec<[u8; 3]>,
    pub(crate) styles: Option<Box<SurfaceMap>>,
    /// For each shade the first one that looks the same, written as a colour.
    pub(crate) looks: Vec<[u8; 3]>,
}

impl Materials {
    /// More than [`Self::MOST`] have no place.
    pub fn new(all: BTreeMap<String, Material>) -> Self {
        let mut own = Self::default();
        let mut first = HashMap::new();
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
            for place in own.shades.len() - SHADES..own.shades.len() {
                if material.crease > 0. {
                    let style = SurfaceStyle {
                        preserve_planes: true,
                        ..SurfaceStyle::smooth([true; 3], material.crease)
                    };
                    own.styles
                        .get_or_insert_default()
                        .set_material_default(place as u16, Some(style));
                }
                let look = (
                    own.shades[place],
                    material.glows,
                    material.mark(),
                    material.rough.to_bits(),
                    material.metal.to_bits(),
                    material.crease.to_bits(),
                    // Model-wide roughness overrides can change the default
                    // rain response after two shades have been interned.
                    material.wettable,
                    material.finish(),
                );
                let [low, high] = (*first.entry(look).or_insert(place as u16)).to_le_bytes();
                own.looks.push([low, high, 0]);
            }
        }
        own
    }

    /// Gives materials other names. One that is of none here has no meaning.
    pub fn also(mut self, names: &BTreeMap<String, String>) -> Self {
        for (name, of) in names {
            if let Some(place) = self.places.get(of) {
                self.also.insert(name.clone(), *place);
            }
        }
        self
    }

    pub const MOST: usize = u16::MAX as usize / SHADES;

    /// Change the finish of a model while keeping its colours and patterns.
    pub fn finish(&mut self, rough: Option<f32>, metal: Option<f32>) {
        for of in &mut self.all {
            of.rough = rough.unwrap_or(of.rough);
            of.metal = metal.unwrap_or(of.metal);
        }
    }

    pub fn find(&self, name: &str) -> Option<Mat> {
        let place = self.places.get(name).or_else(|| self.also.get(name));
        place.copied().map(Mat)
    }

    pub fn get(&self, m: Mat) -> &Material {
        &self.all[usize::from(m.0)]
    }

    /// The colour of one of `looks`, with an alpha of 0 where it glows, and what the last number of
    /// its normals says.
    pub(crate) fn look(&self, [low, high, _]: [u8; 3]) -> ([u8; 4], i8) {
        let shade = u16::from_le_bytes([low, high]);
        let ([r, g, b], of) = (self.shades[usize::from(shade)], self.of_shade(shade));
        ([r, g, b, of.finish()], of.mark())
    }

    /// Its four shades. The alpha is 0 where it glows.
    pub(crate) fn colours(&self, m: Mat) -> [[u8; 4]; SHADES] {
        let first = usize::from(m.0) * SHADES;
        let alpha = self.get(m).finish();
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

#[test]
fn same_colour_different_surfaces() {
    let chalk = Material::default();
    assert_eq!((chalk.rough, chalk.metal), (0.9, 0.0));
    let polished = Material {
        rough: 0.25,
        ..chalk
    };
    let metal = Material {
        metal: 1.0,
        ..polished
    };
    let all = Materials::new(BTreeMap::from([
        ("a".into(), chalk),
        ("b".into(), polished),
        ("c".into(), metal),
    ]));
    let mut finishes = std::collections::BTreeSet::new();
    for look in all.looks.iter().step_by(4) {
        assert!(finishes.insert(all.look(*look).0[3]));
    }
    assert_eq!(std::mem::size_of::<lohko_render::mesh::Vertex>(), 20);
}

#[test]
fn wettable_is_independent_of_finish_and_pattern() {
    let rock = Material {
        pattern: Pattern::Rock,
        ..Material::default()
    };
    let sealed = Material {
        wettable: Some(false),
        ..rock
    };
    let wet = Material {
        wettable: Some(true),
        ..Material::default()
    };
    let mut all = Materials::new(BTreeMap::from([
        ("rock".into(), rock),
        ("sealed".into(), sealed),
        ("wet".into(), wet),
    ]));
    let code = |i| all.look(all.looks[i]).0[3];
    assert_eq!(code(0), code(4) | 128);
    assert_eq!(code(0), code(8));
    assert_ne!(code(0), code(4));
    all.finish(Some(0.25), None);
    assert_ne!(all.look(all.looks[0]).0[3], all.look(all.looks[8]).0[3]);
    assert_eq!(Material { glows: true, ..wet }.finish(), 0);
    let snow = Material {
        rough: 0.7,
        colour: [240; 3],
        ..rock
    };
    assert_eq!(snow.finish() & 128, 0);
    let white = Material {
        wettable: Some(true),
        ..snow
    };
    assert_ne!(white.finish() & 128, 0);
}
