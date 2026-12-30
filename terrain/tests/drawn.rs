//! Land that follows a map.

use std::sync::Arc;

use lohko_terrain::{
    city::{Cover, Kind},
    drawn::{CELL, Cause, Map, River, Town},
    landscape::Terrain,
    params::{Biome, Params},
    plan::{Built, Drawn},
    terrain::SEA_METRES,
};

const CORNER: [i32; 2] = [2_051_072, 2_295_808];
const WIDE: usize = 128;
/// Metres across.
const SIDE: f64 = 4096.0;

/// A lake in the west, a mountain in the north-east and a desert in the south.
fn cause(i: usize, j: usize) -> Cause {
    let [x, z] = [i, j].map(|v| (v as f32 + 0.5) / WIDE as f32);
    let far = |a: f32, b: f32| ((x - a) * (x - a) + (z - b) * (z - b)).sqrt();
    let water = far(0.3, 0.45) < 0.12;
    let south = z > 0.7;
    Cause {
        height: if water {
            -20.0
        } else {
            20.0 + 900.0 * (1.0 - far(0.7, 0.3) / 0.25).max(0.0)
        },
        temperature: if south { 0.8 } else { 0.55 },
        moisture: if south { 0.2 } else { 0.6 },
        water: f32::from(water),
        sand: f32::from(south),
        ..Cause::default()
    }
}

fn map(strength: f64) -> Map {
    let cells = (0..WIDE).flat_map(|j| (0..WIDE).map(move |i| cause(i, j)));
    Map::new(CORNER, WIDE, cells.collect(), 5, strength).expect("it is a map")
}

fn land(strength: f64) -> Terrain {
    let mut land = Terrain::new(&Params::default());
    land.draw(Arc::new(map(strength)));
    land
}

/// A place by its share of the sides.
fn at(x: f64, z: f64) -> [f64; 2] {
    [x, z]
        .iter()
        .zip(CORNER)
        .map(|(v, c)| f64::from(c) + v * SIDE)
        .collect::<Vec<_>>()
        .try_into()
        .expect("they are two")
}

#[test]
fn land_is_as_drawn() {
    let land = land(1.0);
    let ground = |x, z| {
        let [x, z] = at(x, z);
        let (height, climate) = land.ground(x, z, 1.0);
        (height - SEA_METRES, climate)
    };
    assert!(ground(0.3, 0.45).0 < -5.0);
    let (top, _) = ground(0.7, 0.3);
    assert!((500.0..1100.0).contains(&top), "{top}");
    let (_, south) = ground(0.5, 0.74);
    assert_eq!(south.biome, Biome::Desert);
    assert!(south.dunes > 0.9);
    assert_eq!(ground(0.5, 0.5).1.biome, Biome::Forest);
}

#[test]
fn nearly_all_water_is_where_it_was_drawn() {
    let land = land(1.0);
    let (mut both, mut any) = (0, 0);
    // Where the map alone says how it is.
    for j in 32..WIDE - 32 {
        for i in 32..WIDE - 32 {
            let half = 0.5 / WIDE as f64;
            let [x, z] = [i, j].map(|v| v as f64 / WIDE as f64 + half);
            let [x, z] = at(x, z);
            let wet = land.height(x, z, 32.0) < SEA_METRES;
            let drawn = cause(i, j).water > 0.5;
            both += u32::from(wet && drawn);
            any += u32::from(wet || drawn);
        }
    }
    assert!(any > 100 && both * 100 >= any * 97, "{both} of {any}");
}

#[test]
fn outside_of_the_map_is_the_land_of_the_seed() {
    let (usual, drawn) = (Terrain::new(&Params::default()), land(1.0));
    for [x, z] in [at(-0.26, 0.5), at(0.5, 1.26), at(3.0, -2.0)] {
        for step in [1.0, 64.0, 2048.0] {
            let [a, b] = [&usual, &drawn].map(|l| l.height(x, z, step).to_bits());
            assert_eq!(
                a,
                b,
                "{x} {z} {step} {:?} {:?}",
                usual.city(x, z),
                drawn.city(x, z)
            );
        }
    }
}

#[test]
fn a_place_is_the_same_wherever_one_begins() {
    let places: Vec<_> = (0..40)
        .map(|n| at(f64::from(n * 7 % 40) / 40.0, f64::from(n * 11 % 40) / 40.0))
        .collect();
    for step in [1.0, 64.0, 256.0, 512.0] {
        let [there, back] = [land(1.0), land(1.0)];
        let of = |l: &Terrain, [x, z]: [f64; 2]| l.height(x, z, step).to_bits();
        let there: Vec<_> = places.iter().map(|p| of(&there, *p)).collect();
        let mut back: Vec<_> = places.iter().rev().map(|p| of(&back, *p)).collect();
        back.reverse();
        assert_eq!(there, back);
    }
}

#[test]
fn there_is_no_step_from_tile_to_tile() {
    let land = land(1.0);
    // Along a line from outside over the border, the lake and the plain, where tiles of 2 km end.
    let mut most = 0f64;
    for n in 0..9000 {
        let [x, z] = at(-0.3 + f64::from(n) * 0.0001, 0.6);
        let [a, b] = [x, x + 0.25].map(|x| land.height(x, z, 1.0));
        most = most.max((a - b).abs());
    }
    assert!(most < 1.0, "{most} m in a quarter of a metre");
}

#[test]
fn a_map_can_be_kept() {
    let bytes = map(0.5).write();
    let read = Map::read(&bytes).expect("it was written here");
    assert_eq!(read.write(), bytes);
    assert_eq!(read.middle(), at(0.5, 0.5));
    let cut = &bytes[..bytes.len() - 1];
    let no_cells = &bytes[..32];
    for bad in [&b""[..], b"lohko-land/1\n", cut, no_cells] {
        assert!(Map::read(bad).is_none());
    }
}

#[test]
fn what_is_no_map_is_refused() {
    let cells = |count| vec![Cause::default(); count];
    let new = |corner, wide, cells| Map::new(corner, wide, cells, 1, 1.0);
    assert!(new([0, 0], 16, cells(256)).is_some());
    assert!(new([0, 0], 0, cells(0)).is_none());
    assert!(new([0, 0], 16, cells(255)).is_none());
    assert!(new([0, 0], 24, cells(24 * 16)).is_none());
    assert!(new([CELL, 0], 16, cells(256)).is_none());
    assert!(new([-512, 0], 16, cells(256)).is_none());
    let mut odd = cells(256);
    odd[3].height = f32::NAN;
    assert!(new([0, 0], 16, odd).is_none());
}

/// The same number in every runtime. Whoever changes the learned numbers changes it.
#[test]
fn drawn_land_is_what_it_was() {
    let land = land(1.0);
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    for n in 0..10_000 {
        let [x, z] = at(f64::from(n % 100) / 100.0, f64::from(n / 100) / 100.0);
        let step = [1.0, 32.0, 200.0, 600.0][n as usize % 4];
        let bits = land.height(x, z, step).to_bits();
        sum = (sum ^ bits).wrapping_mul(0x100_0000_01b3);
    }
    assert_eq!(sum, 0x8430_84b9_5c7d_8f0c, "{sum:#x}");
}

/// Towns stand where the map has them, as high as it says, and nothing is built elsewhere.
#[test]
fn a_town_with_nothing_built_is_level_ground() {
    // On the side of the mountain.
    let [x, z] = at(0.6, 0.4).map(|v| v as i32);
    let plan = Drawn::new([x - 200, z - 200], 400, 1, vec![Built::default()]);
    let town = Town {
        middle: [x, z],
        radius: 200,
        plan: plan.expect("it is a plan"),
    };
    let steep = |land: &Terrain| {
        let mut heights = vec![];
        for i in -28..=28 {
            for k in -28..=28 {
                let [x, z] = [(x, i), (z, k)].map(|(v, n)| f64::from(v + 5 * n));
                let (height, climate) = land.ground(x, z, 1.0);
                heights.push(height);
                assert_eq!(climate.cover, Cover::Wild, "nothing is built at {x} {z}");
            }
        }
        heights.iter().copied().fold(f64::MIN, f64::max)
            - heights.iter().copied().fold(f64::MAX, f64::min)
    };
    assert!(steep(&land(1.0)) > 50.0);
    let mut level = Terrain::new(&Params::default());
    let map = map(1.0).with_towns(vec![town]);
    assert_eq!(level.draw(Arc::new(map)).len(), 1);
    assert!(steep(&level) < 0.01);
}

#[test]
fn a_map_has_its_towns() {
    let built = |x: usize| Built {
        share: f32::from(u8::from(x < 4)),
        high: 9.0,
    };
    let [x, z] = at(0.5, 0.55).map(|v| v as i32);
    let plan = Drawn::new(
        [x - 400, z - 400],
        100,
        8,
        (0..64).map(|n| built(n % 8)).collect(),
    );
    let town = Town {
        middle: [x, z],
        radius: 400,
        plan: plan.expect("it is a plan"),
    };
    let lake = at(0.3, 0.45).map(|v| v as i32);
    let drowned = Town {
        middle: lake,
        ..town.clone()
    };
    let same = town.clone();
    let map = map(1.0).with_towns(vec![town, drowned, same]);
    let bytes = map.write();
    let map = Map::read(&bytes).expect("it was written");
    assert_eq!(map.write(), bytes);

    let mut land = Terrain::new(&Params::default());
    let towns = land.draw(Arc::new(map));
    assert_eq!(
        towns.len(),
        1,
        "one is in the lake and one on top of another"
    );
    let city = towns[0];
    assert_eq!(land.city(x.into(), z.into()), Some(city));
    let level = SEA_METRES + f64::from(city.level);
    assert!((land.height(x.into(), z.into(), 1.0) - level).abs() < 1.0);
    let plan = land.plan(&city);
    let mut some = 0;
    for i in -4..4 {
        for k in -4..4 {
            let Some(what) = plan.built(&city, [i, k]) else {
                continue;
            };
            assert!(city.place([i, k])[0] < x, "nothing is drawn in the east");
            assert!(matches!(what.kind, Kind::Houses | Kind::Park));
            some += 1;
        }
    }
    assert!(some > 4, "only {some} blocks");
}

/// A narrow river runs through a mountain, in a valley, and changes nothing far away.
#[test]
fn a_river_runs_where_it_was_drawn() {
    let line = [[0.45, 0.2], [0.7, 0.33], [0.95, 0.3]].map(|[x, z]| at(x, z).map(|v| v as i32));
    let river = River {
        radius: 12,
        line: line.to_vec(),
        ..River::default()
    };
    let map = map(1.0).with_edge(2000).with_rivers(vec![river]);
    let bytes = map.write();
    let map = Map::read(&bytes).expect("it was written");
    assert_eq!(map.write(), bytes);
    let mut with = Terrain::new(&Params::default());
    with.draw(Arc::new(map));
    let mut without = Terrain::new(&Params::default());
    without.draw(Arc::new(self::map(1.0).with_edge(2000)));
    let mut most = 0f64;
    for n in 0..=200 {
        let part = f64::from(n % 100) / 100.0;
        let [a, b] = [line[n as usize / 101], line[n as usize / 101 + 1]];
        let [x, z] = [0, 1].map(|k| f64::from(a[k]) + part * f64::from(b[k] - a[k]));
        assert!(with.height(x, z, 1.0) < SEA_METRES, "it is dry at {n}");
        // One walks down to it: no walls beside it.
        for k in 0..400 {
            let [p, q] = [k, k + 1].map(|k| with.height(x, z - 30.0 - f64::from(k), 1.0));
            most = most.max((p - q).abs());
        }
        // Coarse samples have a valley, but no ponds.
        assert!(with.height(x, z, 200.0) > SEA_METRES);
    }
    assert!(most < 3.0, "{most} m in a metre");
    let [x, z] = at(0.2, 0.9);
    assert_eq!(
        with.height(x, z, 1.0).to_bits(),
        without.height(x, z, 1.0).to_bits()
    );
}

/// How much the map of [`map`] says, all in the middle of the mountain and nothing in the west.
fn shares() -> Vec<f32> {
    let share = |i: usize| ((i as f32 - 64.0) / 16.0).clamp(0.0, 1.0);
    (0..WIDE * WIDE).map(|n| share(n % WIDE)).collect()
}

#[test]
fn where_a_map_says_nothing_the_land_is_as_it_was() {
    let map = map(1.0).with_shares(shares()).expect("there are as many");
    let bytes = map.write();
    assert_eq!(Map::read(&bytes).expect("it was written").write(), bytes);
    assert!(Map::read(&bytes[..bytes.len() - 4]).is_none());

    let own = Terrain::new(&Params::default());
    let whole = land(1.0);
    let mut part = Terrain::new(&Params::default());
    part.draw(Arc::new(Map::read(&bytes).expect("it is a map")));
    let (mut changed, mut gone) = (0, 0);
    for n in 0..400 {
        let z = f64::from(n % 20) / 20.0;
        let x = f64::from(n / 20) / 20.0;
        let [west_x, z] = at(0.45 * x, z);
        // A city of the seed that reaches to where the map says something isn't there at all.
        if own.city(west_x, z) != part.city(west_x, z) {
            gone += 1;
            continue;
        }
        let [was, is] = [&own, &part].map(|land| format!("{:?}", land.ground(west_x, z, 1.0)));
        assert_eq!(was, is, "{west_x} {z}");
        let [east_x, _] = at(0.68 + 0.3 * x, 0.0);
        let height = part.height(east_x, z, 1.0);
        assert_eq!(height, whole.height(east_x, z, 1.0));
        changed += u32::from(height != own.height(east_x, z, 1.0));
    }
    assert!(changed + gone > 390 && gone < 200, "{changed} {gone}");
    // Between them it is no higher than both: nature's mountains don't grow on the map's.
    for n in 0..400 {
        let [x, z] = at(
            0.5 + 0.12 * f64::from(n % 20) / 20.0,
            f64::from(n / 20) / 20.0,
        );
        if own.city(x, z).is_none() {
            let [a, b, h] = [&own, &whole, &part].map(|land| land.height(x, z, 1.0));
            assert!(
                h < a.max(b) + 60.0 && h > a.min(b) - 60.0,
                "{h} of {a} and {b}"
            );
        }
    }
    // It goes over without a step.
    let mut most = 0f64;
    for n in 0..4000 {
        let [x, z] = at(0.45 + f64::from(n) * 0.00006, 0.3);
        let [a, b] = [x, x + 0.25].map(|x| part.height(x, z, 1.0));
        most = most.max((a - b).abs());
    }
    assert!(most < 1.5, "{most} m in a quarter of a metre");
}

#[test]
fn odd_shares_are_refused() {
    assert!(map(1.0).with_shares(vec![1.0; 5]).is_none());
    assert!(map(1.0).with_shares(vec![f32::NAN; WIDE * WIDE]).is_none());
    assert!(map(1.0).with_shares(vec![1.5; WIDE * WIDE]).is_none());
}

/// Hills in every cell, which the mean over 512 m says nothing of.
fn hilly(i: usize, j: usize) -> f32 {
    let [x, z] = [i, j].map(|v| v as f32);
    300.0 + 60.0 * (x * 0.7).sin() + 40.0 * (z * 0.4).cos() + 2.0 * x
}

fn own(off: f32) -> Map {
    let one = |i, j| Cause {
        height: hilly(i, j),
        ..cause(i, j)
    };
    let cells = (0..WIDE).flat_map(|j| (0..WIDE).map(move |i| one(i, j)));
    let map = Map::new(CORNER, WIDE, cells.collect(), 5, 1.0).expect("it is a map");
    map.with_own_heights(off).expect("they fit")
}

#[test]
fn land_can_be_as_high_as_every_cell_says() {
    for off in [0.1, 4.0] {
        let map = own(off);
        for (i, j) in [(3, 90), (64, 64), (65, 64), (120, 7)] {
            let [x, z] = [i, j].map(|v| (v as f64 + 0.5) * f64::from(CELL));
            let place = map.place(f64::from(CORNER[0]) + x, f64::from(CORNER[1]) + z, 1.0);
            let height = place.expect("it is on the map").height;
            let far = (height - f64::from(hilly(i, j))).abs();
            assert!(far <= f64::from(off) + 0.07, "{far} at {i}, {j}");
        }
    }
}

#[test]
fn own_heights_can_be_kept_in_few_bytes() {
    let map = own(4.0);
    let bytes = map.write();
    assert!(bytes.len() < WIDE * WIDE, "{}", bytes.len());
    let read = Map::read(&bytes).expect("it was written");
    assert_eq!(read.write(), bytes);
    for k in 0..200 {
        let [x, z] = at(f64::from(k) / 199.0, f64::from(k * 37 % 200) / 199.0);
        let [a, b] = [&map, &read].map(|m| m.place(x, z, 1.0).expect("it is on the map"));
        assert_eq!((a.height, a.cause), (b.height, b.cause));
    }
    let shares = map.with_shares(shares()).expect("there are as many");
    let more = shares.write();
    assert!(more.len() > bytes.len());
    assert_eq!(Map::read(&more).expect("it was written").write(), more);
}

#[test]
fn packed_land_that_is_not_whole_is_refused() {
    let bytes = own(4.0).write();
    for long in [13, 40, bytes.len() / 2, bytes.len() - 1] {
        assert!(Map::read(&bytes[..long]).is_none(), "{long}");
    }
    let high = vec![
        Cause {
            height: 1e9,
            ..Cause::default()
        };
        WIDE * WIDE
    ];
    let map = Map::new(CORNER, WIDE, high, 5, 1.0).expect("it is a map");
    assert!(map.with_own_heights(4.0).is_none());
}

#[test]
fn land_with_own_heights_goes_on_beyond_its_border_as_in_a_mirror() {
    let map = own(0.1);
    for far in [10.0, 700.0, 3000.0] {
        for z in [0.2, 0.6] {
            let [x, z] = at(1.0, z);
            let [inside, outside] = [-far, far].map(|v| map.place(x + v, z, 1.0));
            let (inside, outside) = (inside.expect("on the map"), outside.expect("near it"));
            assert!((inside.height - outside.height).abs() < 0.01);
            assert!(outside.share < inside.share);
        }
    }
    let [x, z] = at(1.0, 0.5);
    assert!(map.place(x + 8200.0, z, 1.0).is_none());
}
