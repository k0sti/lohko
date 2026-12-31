//! The worlds of today, as numbers. Whoever changes how they are made without meaning to
//! change them learns it here.

use std::sync::Arc;

use lohko::{Link, Octree};
use lohko_render::{chunk::Mesher, stream::Source};
use lohko_terrain::{
    inlay::{self, Inlay},
    landscape::{Climate, START},
    params::{Param, Params},
    plants::models::Forms,
    terrain::{METRE, SEA, SEA_METRES, WORLD_METRES, cell_size},
    world::{Land, World},
};

const PLACES: [[f64; 2]; 4] = [
    START,
    [2_193_000.0, 2_152_000.0],
    [2_100_000.0, 2_100_000.0],
    // The edge of the world.
    [0.5, 0.5],
];

/// Where much ground is over air if there are overhangs, and the edge of the world.
const OVERHANGS: [[f64; 2]; 3] = [
    [2_089_000.0, 2_215_000.0],
    [2_080_000.0, 2_233_000.0],
    [0.5, 0.5],
];

/// FNV-1a, as of a mesh.
struct Sum(u64);

impl Sum {
    fn add(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// Of chunks at the surface and right over and under it, and of cells down through it.
fn sum(land: &mut Land, places: &[[f64; 2]]) -> u64 {
    let mut sum = Sum(0xcbf2_9ce4_8422_2325);
    let mut drawn = 0;
    for &[x, z] in places {
        let floor = land.terrain.floor(x, WORLD_METRES, z).max(SEA_METRES);
        let at = [x, floor, z].map(|v| (v * METRE as f64) as i32);
        for lod in [6, 10, 14, land.finest()] {
            let [x, y, z] = at.map(|v| v / cell_size(lod));
            for y in y - 1..=y + 1 {
                let key = (lod, [x, y, z].map(|v| v as u32));
                let loaded = land.load(key, &mut Mesher::default());
                sum.add(loaded.finer.into());
                if let Some(mesh) = loaded.mesh {
                    drawn += mesh.triangles();
                    sum.add(mesh.checksum());
                    mesh.plants.iter().for_each(|p| sum.add(p.model.into()));
                }
                let near = land.near(key, false, None);
                sum.add(near.map_or(0, |m| m.checksum()));
            }
        }
        for down in -32..32 {
            let held = land.holds([at[0], at[1] - down * METRE / 4, at[2]]);
            sum.add(held.map_or(u64::MAX, u64::from));
        }
    }
    assert!(drawn > 1000, "only {drawn} triangles");
    sum.0
}

/// A cube of 8 m at the start, on level ground.
struct Block;

const LEVEL: f64 = 20.0;

impl Block {
    fn low() -> [i32; 3] {
        let [x, z] = START.map(|v| v as i32 * METRE);
        [x, SEA + LEVEL as i32 * METRE, z]
    }
}

impl Inlay for Block {
    fn ground(&self, place: [f64; 2], height: f64, _: &mut Climate) -> f64 {
        let near = (0..2).all(|a| (place[a] - START[a]).abs() < 16.0);
        if near { LEVEL } else { height }
    }

    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        let own = Self::low();
        (0..3).all(|a| low[a] < own[a] + 8 * METRE && low[a] + size > own[a])
    }

    fn cell(&self, tree: &mut Octree, low: [i32; 3], size: i32) -> Link {
        let own = Self::low();
        let middle = low.map(|v| v + size / 2);
        if (0..3).all(|a| (own[a]..own[a] + 8 * METRE).contains(&middle[a])) {
            tree.solid(inlay::FIRST)
        } else {
            Link::EMPTY
        }
    }

    fn top(&self, low: [i32; 2], size: i32) -> Option<i32> {
        let own = Self::low();
        self.meets([low[0], own[1], low[1]], size)
            .then_some(own[1] + 8 * METRE)
    }

    fn color(&self, _: u16) -> [u8; 3] {
        [200, 40, 40]
    }
}

#[test]
fn worlds_are_what_they_were() {
    let forms = Forms::default();
    // As before there were cities.
    let wild = |mut params: Params| {
        params.set(Param::Cities, 0.0);
        params
    };
    let [usual, wide] = [Params::default(), Params::wide()].map(wild);
    // Overhangs leave no room for any.
    let mut deep = Params::default();
    deep.set(Param::Vertical, 1.0);
    let inlaid = World::inlaid(&usual, None, Arc::new(Block));
    // Keep the unrounded meshes as a separate check on the generator.
    let both = |mut land: Land, places: &[[f64; 2]]| {
        let normal = sum(&mut land, places);
        land.soft = false;
        [normal, sum(&mut land, places)]
    };
    let sums = [
        both(Land::new(&usual, Some(&forms)), &PLACES),
        both(Land::new(&wide, Some(&forms)), &PLACES),
        both(Land::new(&deep, None), &PLACES[..2]),
        both(inlaid.land, &PLACES[..1]),
        both(Land::new(&deep, None), &OVERHANGS),
    ];
    let were = [
        [0x50a8_b7b4_d9e5_d48e; 2],
        [0xe2db_9712_d67b_e1e0, 0xcb5e_1984_d9f5_715d],
        [0xdca1_244b_4473_99e4; 2],
        [0x38bd_6ceb_1012_3511; 2],
        [0xf179_3b8f_4ca1_327f, 0x7db3_92fb_58d8_95a2],
    ];
    assert_eq!(sums, were, "{sums:#x?}");
}
