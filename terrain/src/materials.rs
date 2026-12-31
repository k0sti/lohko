//! What the land, its plants and things are made of.

pub const GOLD: u16 = 0;
pub const STONE: u16 = 1;
pub const DIRT: u16 = 2;
pub const GRASS: u16 = 3;
pub const SAND: u16 = 4;
pub const SNOW: u16 = 5;
pub const WATER: u16 = 6;
pub const ICE: u16 = 7;
pub const REDROCK: u16 = 8;
pub const BASALT: u16 = 9;
pub const LAVA: u16 = 10;
/// Of trees, which have their own colours.
pub const WOOD: u16 = 11;
pub const LEAVES: u16 = 12;
pub const BOULDER: u16 = 13;
/// Of things.
pub const PLANKS: u16 = 14;
pub const IRON: u16 = 15;
pub const RUBBER: u16 = 16;
pub const PAINT: u16 = 17;
/// Of cities.
pub const ASPHALT: u16 = 18;
pub const PAVING: u16 = 19;
pub const MARKING: u16 = 20;
pub const MASONRY: u16 = 21;
pub const GLASS: u16 = 22;
pub const ROOFING: u16 = 23;

/// Only for the picture of the land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Softness {
    Flat,
    Light,
    /// Share of the way to neighbouring corners, from zero to one.
    Round(f32),
}

pub(crate) fn softness(material: u16) -> Softness {
    match material {
        WOOD => Softness::Round(0.65),
        SNOW => Softness::Round(0.82),
        LEAVES | DIRT | GRASS | SAND => Softness::Light,
        _ => Softness::Flat,
    }
}

/// How a material behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Stops things.
    Solid,
    /// Things sink into it and are slowed.
    Liquid,
    /// Only looks: things go through.
    Passable,
}

/// Lava is still as hard as rock, as nothing says how deep it is.
pub fn state(material: u16) -> State {
    match material {
        WATER => State::Liquid,
        LEAVES => State::Passable,
        _ => State::Solid,
    }
}

/// Kilograms per cubic metre. Things are light, as if partly hollow, so that one can push
/// them.
pub fn density(material: u16) -> f32 {
    match material {
        WOOD | PLANKS => 400.0,
        IRON => 1200.0,
        RUBBER | PAINT => 150.0,
        SNOW => 300.0,
        WATER | ICE => 1000.0,
        LEAVES => 50.0,
        DIRT | GRASS | SAND => 1600.0,
        GOLD => 19300.0,
        _ => 2600.0,
    }
}

/// Roughness and bare metal, in the same order as the colours below.
pub const FINISH: [[f32; 2]; 24] = [
    [0.25, 1.], // gold
    [0.85, 0.], // stone
    [0.95, 0.], // dirt
    [0.95, 0.], // grass
    [0.95, 0.], // sand
    [0.7, 0.],  // snow
    [0.05, 0.], // water
    [0.1, 0.],  // ice
    [0.85, 0.], // red rock
    [0.8, 0.],  // basalt
    [0.65, 0.], // lava
    [0.95, 0.], // bark
    [0.95, 0.], // leaves
    [0.85, 0.], // boulder
    [0.65, 0.], // planks
    [0.35, 1.], // iron
    [0.8, 0.],  // rubber
    [0.25, 0.], // paint
    [0.85, 0.], // asphalt
    [0.75, 0.], // paving
    [0.55, 0.], // markings
    [0.85, 0.], // masonry
    [0.05, 0.], // glass
    [0.8, 0.],  // roofing
];

/// Two low bits of each channel carry the finish. Glass and moving water
/// have their own packing. Inlays without a known finish stay matt.
pub(crate) fn paint(color: [u8; 3], material: u16) -> [u8; 3] {
    if matches!(material, GLASS | WATER) {
        return color;
    }
    let [rough, metal] = FINISH.get(material as usize).copied().unwrap_or([0.9, 0.0]);
    let wet = matches!(
        material,
        STONE | DIRT | REDROCK | BASALT | BOULDER | ASPHALT | PAVING | MARKING | MASONRY | ROOFING
    );
    let code = if material == GRASS {
        62
    } else if material == SNOW {
        63
    } else {
        (rough * 20.).round() as u8 + 21 * metal as u8 + 42 * u8::from(wet)
    };
    std::array::from_fn(|i| (color[i] & 252) | (code >> (2 * i) & 3))
}

/// Their colours.
pub const PALETTE: [[u8; 3]; 24] = [
    [226, 170, 62],
    [122, 124, 130],
    [118, 84, 54],
    [88, 152, 70],
    [206, 190, 138],
    [236, 240, 246],
    [52, 104, 158],
    [186, 214, 230],
    [172, 92, 56],
    [66, 60, 62],
    [255, 116, 32],
    [104, 80, 58],
    [88, 138, 54],
    [128, 128, 128],
    [184, 142, 90],
    [74, 78, 86],
    [204, 74, 56],
    [238, 228, 204],
    [78, 80, 86],
    [164, 160, 154],
    [222, 220, 212],
    [188, 176, 160],
    [84, 120, 142],
    [124, 76, 62],
];

#[test]
fn only_nature_gets_soft_light() {
    for material in [
        STONE,
        REDROCK,
        BASALT,
        BOULDER,
        PLANKS,
        IRON,
        GLASS,
        ASPHALT,
        MARKING,
        PAVING,
        MASONRY,
        ROOFING,
        crate::inlay::FIRST,
    ] {
        assert_eq!(softness(material), Softness::Flat);
    }
    for material in [LEAVES, DIRT, GRASS, SAND] {
        assert_eq!(softness(material), Softness::Light);
    }
}
