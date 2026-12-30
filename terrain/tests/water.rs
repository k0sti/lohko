//! Lakes and rivers high over the sea.

use std::sync::Arc;

use glam::DVec3;
use lohko_render::patch::CHUNK_CELLS;
use lohko_terrain::{
    city::City,
    drawn::{Cause, Map, River},
    landscape::{Clearing, Terrain},
    params::{Param, Params},
    terrain::{Column, SEA_METRES, metres},
    world::Land,
};

const CORNER: [i32; 2] = [2_051_072, 2_295_808];
const WIDE: usize = 128;
const SIDE: f64 = 4096.0;
/// Metres over the sea of the lake.
const LAKE: f32 = 230.0;

/// Land that falls to the south, with a hollow in it whose rim is lowest in the south.
fn ground(x: f32, z: f32) -> f32 {
    let far = ((x - 0.5) * (x - 0.5) + (z - 0.35) * (z - 0.35)).sqrt();
    340.0 - 320.0 * z + 60.0 * (x - 0.5).abs() - 70.0 * (1.0 - far / 0.14).max(0.0)
}

fn map() -> Map {
    let at = |n: usize| [n % WIDE, n / WIDE].map(|v| (v as f32 + 0.5) / WIDE as f32);
    let cells = (0..WIDE * WIDE).map(|n| {
        let [x, z] = at(n);
        Cause {
            height: ground(x, z),
            temperature: 0.5,
            moisture: 0.6,
            ..Cause::default()
        }
    });
    let lakes = (0..WIDE * WIDE).map(|n| {
        let [x, z] = at(n);
        let near = (x - 0.5).abs() < 0.15 && (z - 0.35).abs() < 0.15;
        // In the south the land beyond the rim is lower than the lake.
        (near && z < 0.4 && ground(x, z) < LAKE).then_some(LAKE)
    });
    let line = [
        [0.5, 0.39],
        [0.5, 0.44],
        [0.52, 0.6],
        [0.45, 0.8],
        [0.5, 0.95],
    ];
    let heights = [LAKE, LAKE - 14.0, 146.0, 82.0, 30.0];
    let river = River {
        radius: 5,
        line: line.map(|[x, z]| place(x, z).map(|v| v as i32)).to_vec(),
        heights: heights.to_vec(),
    };
    Map::new(CORNER, WIDE, cells.collect(), 5, 1.0)
        .and_then(|m| m.with_own_heights(0.1))
        .and_then(|m| m.with_lakes(lakes.collect()))
        .expect("it is a map")
        .with_rivers(vec![river])
}

fn place(x: f64, z: f64) -> [f64; 2] {
    [0, 1].map(|a| f64::from(CORNER[a]) + [x, z][a] * SIDE)
}

fn land() -> Terrain {
    let mut land = Terrain::new(&Params::default());
    land.draw(Arc::new(map()));
    land
}

/// Metres over the sea of the ground, and of the water if there is any.
fn wet(land: &Terrain, [x, z]: [f64; 2], step: f64) -> (f64, Option<f64>) {
    let (height, climate) = land.ground(x, z, step);
    (height - SEA_METRES, climate.fresh.map(f64::from))
}

#[test]
fn a_lake_lies_high_in_the_land() {
    let land = land();
    let (ground, water) = wet(&land, place(0.5, 0.35), 1.0);
    assert_eq!(water, Some(f64::from(LAKE)));
    assert!(ground < f64::from(LAKE) - 50.0, "{ground}");
    assert_eq!(wet(&land, place(0.2, 0.7), 1.0).1, None);
}

/// How high the river is that has its line here. It leaves the line by some metres, as no river is straight.
fn river_near(land: &Terrain, [x, z]: [f64; 2]) -> Option<f64> {
    let mut near: Vec<[i32; 2]> = (-24..=24)
        .flat_map(|j| (-24..=24).map(move |i| [i, j]))
        .collect();
    near.sort_by_key(|[i, j]| i * i + j * j);
    near.into_iter().find_map(|[i, j]| {
        let (ground, water) = wet(land, [x + f64::from(i), z + f64::from(j)], 0.5);
        water.filter(|w| *w > ground + 0.3)
    })
}

/// It goes down in pools and falls: never over its line, and at most a pool lower.
#[test]
fn a_river_runs_down_the_slope() {
    let land = land();
    let mut pools = 0;
    let mut last = f64::INFINITY;
    for n in 0..100 {
        // Along its last part.
        let t = f64::from(n) / 100.0;
        let water = river_near(&land, place(0.45 + 0.05 * t, 0.8 + 0.15 * t));
        let water = water.expect("the river is there");
        let line = 82.0 - 52.0 * t;
        // The nearest water may be some way up or down the river.
        assert!(
            (line - 6.5..line + 2.5).contains(&water),
            "{n}: {water} by {line}"
        );
        assert!(water <= last + 2.5, "{n}: {water} after {last}");
        pools += i32::from((water - last).abs() < 0.01);
        last = water;
    }
    assert!(pools > 20, "{pools} places as high as the one before");
}

/// Between the cells of a map, which are 32 m wide, the ground is not smooth.
#[test]
fn the_ground_is_rough_close_up() {
    let land = land();
    let bend = |step: f64| {
        let all = (0..400).map(|n| {
            let [x, z] = place(
                0.1 + 0.01 * f64::from(n % 20),
                0.5 + 0.01 * f64::from(n / 20),
            );
            let [a, b, c] = [-step, 0.0, step].map(|d| wet(&land, [x + d, z], 0.25).0);
            (0.5 * (a + c) - b).abs()
        });
        all.sum::<f64>() / 400.0
    };
    // Between hardly to be seen and too rough to walk.
    let [small, large] = [bend(1.0), bend(8.0)];
    assert!((0.05..0.5).contains(&small), "{small}");
    assert!((0.3..3.0).contains(&large), "{large}");
}

/// An app can have it smooth, as where people drive.
#[test]
fn the_ground_can_be_smooth_and_without_boulders() {
    let mut smooth = Params::default();
    smooth.set_by_key("rough", 0.0).unwrap();
    smooth.set_by_key("boulders", 0.0).unwrap();
    let mut smooth = Terrain::new(&smooth);
    smooth.draw(Arc::new(map()));
    let rough = land();
    // How much the ground bends within a metre.
    let bend = |land: &Terrain| {
        (0..400)
            .map(|n| {
                let [x, z] = place(
                    0.1 + 0.01 * f64::from(n % 20),
                    0.5 + 0.01 * f64::from(n / 20),
                );
                assert!(land.ground(x, z, 0.25).1.boulder.is_some() == std::ptr::eq(land, &rough));
                let [a, b, c] = [-1.0, 0.0, 1.0].map(|d| wet(land, [x + d, z], 0.25).0);
                (0.5 * (a + c) - b).abs()
            })
            .sum::<f64>()
            / 400.0
    };
    assert!(
        bend(&smooth) < 0.2 * bend(&rough),
        "{} {}",
        bend(&smooth),
        bend(&rough)
    );
}

/// Beside every place under water the ground is over it, or there is more water. Far away, where samples
/// step over a whole bank, a few may miss it.
const TOWN: City = City {
    middle: [CORNER[0] + 3072, CORNER[1] + 2867],
    level: 110,
    radius: 200,
    slope: 100,
    seed: 5,
    people: 30,
    drawn: None,
};

/// Where people walk and drive, though the land is rough.
#[test]
fn the_ground_is_smooth_around_clearings_and_towns() {
    let params = |rough| {
        let mut params = Params::default();
        params.set(Param::Rough, rough);
        params.set(Param::Boulders, 2.0 * rough);
        params
    };
    let made = |rough: f64| {
        let mut land = Terrain::new(&params(rough));
        land.draw(Arc::new(map()));
        let [x, z] = place(0.2, 0.3);
        let round = |middle, radius| Clearing {
            middle,
            half: [radius; 2],
            round: true,
        };
        land.clearings = vec![round([x, z], 30.0)];
        land.towns = vec![TOWN];
        land
    };
    let (rough, smooth) = (made(1.0), made(0.0));
    // How far the two are apart in rings around a place, at most.
    let apart = |[x, z]: [f64; 2], from: f64, to: f64| {
        let far = (0..720).map(|n| {
            let (turn, off) = (
                f64::from(n) * 0.7,
                from + (to - from) * f64::from(n % 9) / 8.0,
            );
            let at = [x + off * turn.sin(), z + off * turn.cos()];
            (wet(&rough, at, 0.25).0 - wet(&smooth, at, 0.25).0).abs()
        });
        far.fold(0.0, f64::max)
    };
    let edge = f64::from(TOWN.radius + TOWN.slope);
    for (middle, edge) in [(place(0.2, 0.3), 30.0), (TOWN.middle.map(f64::from), edge)] {
        let inside = apart(middle, 0.0, edge + 38.0);
        let beside = apart(middle, edge + 40.0, edge + 70.0);
        let beyond = apart(middle, edge + 165.0, edge + 225.0);
        assert!(inside < 1e-6, "{inside}");
        assert!(beside < 0.6 * beyond && beyond > 0.8, "{beside}, {beyond}");
    }
}

/// Land that goes down into the sea in the south, with a river that ends where the sea begins.
fn coast() -> Terrain {
    let ground = |z: f32| 60.0 * (0.6 - z);
    let cells = (0..WIDE * WIDE).map(|n| Cause {
        height: ground(((n / WIDE) as f32 + 0.5) / WIDE as f32),
        temperature: 0.5,
        moisture: 0.6,
        ..Cause::default()
    });
    let ends = [0.3, 0.4, 0.5, 0.57, 0.61];
    let river = River {
        radius: 6,
        line: ends.map(|z| place(0.5, z).map(|v| v as i32)).to_vec(),
        heights: ends.map(|z| ground(z as f32).max(0.0)).to_vec(),
    };
    let map = Map::new(CORNER, WIDE, cells.collect(), 5, 1.0)
        .and_then(|m| m.with_own_heights(0.1))
        .expect("it is a map")
        .with_rivers(vec![river]);
    let mut land = Terrain::new(&Params::default());
    land.draw(Arc::new(map));
    land
}

/// No bank goes on around a river that has come to the sea.
#[test]
fn a_river_leaves_no_bar_in_the_sea() {
    let land = coast();
    let bars = (0..200 * 60).filter(|n| {
        let [x, z] = place(0.5, 0.607);
        let at = [x + f64::from(n % 200) - 100.0, z + f64::from(n / 200)];
        wet(&land, at, 1.0).0 > 0.0
    });
    assert_eq!(bars.count(), 0);
}

/// Neither its water nor its bed ends in a wall there.
#[test]
fn a_river_goes_evenly_into_the_sea() {
    let land = coast();
    let [x, z] = place(0.5, 0.56);
    for aside in [-6.0, 0.0, 6.0] {
        let along = (0..260).map(|n| wet(&land, [x + aside, z + f64::from(n)], 1.0));
        let along: Vec<_> = along.collect();
        assert!(
            along[0].1.is_some_and(|w| w > along[0].0),
            "it is in the river"
        );
        assert!(
            along[259].1.is_none() && along[259].0 < 0.0,
            "and in the sea"
        );
        for (n, two) in along.windows(2).enumerate() {
            let [a, b] = [two[0], two[1]];
            // Where no fresh water is, that of the sea is.
            let [up, down] = [a, b].map(|(_, w)| w.unwrap_or(0.0));
            assert!(
                (up - down).abs() < 0.35,
                "{aside}, {n}: water {up} to {down}"
            );
            assert!(
                (a.0 - b.0).abs() < 0.7,
                "{aside}, {n}: bed {} to {}",
                a.0,
                b.0
            );
        }
    }
}

#[test]
fn water_ends_only_at_a_shore() {
    let land = land();
    for step in [2.0, 8.0, 32.0, 64.0] {
        let count = (SIDE / step) as i32;
        // A band with the lake, its outlet and some of the river.
        let (from, to) = (count * 3 / 8, count * 5 / 8);
        let rows = to - from + 1;
        let all: Vec<_> = (count / 5..count * 3 / 5)
            .flat_map(|j| (from..=to).map(move |i| [i, j]))
            .map(|at| {
                wet(
                    &land,
                    [0, 1].map(|a| f64::from(CORNER[a]) + f64::from(at[a]) * step),
                    step,
                )
            })
            .collect();
        let (mut some, mut open) = (0, 0);
        for (n, (ground, water)) in all.iter().enumerate() {
            let Some(water) = water.filter(|w| w > ground) else {
                continue;
            };
            some += 1;
            let (i, deep) = (n as i32 % rows, all.len() as i32 / rows);
            for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let j = n as i32 / rows + dj;
                if !(0..rows).contains(&(i + di)) || !(0..deep).contains(&j) {
                    continue;
                }
                let (ground, beside) = all[(j * rows + i + di) as usize];
                open += u32::from(beside.is_none() && ground < water);
            }
        }
        assert!(some > 40, "{some} at {step}");
        let most = if step < 32.0 { 0 } else { some / 10 };
        assert!(open <= most, "{open} of {some} at {step}");
    }
}

#[test]
fn a_map_keeps_its_water() {
    let map = map();
    let bytes = map.write();
    assert!(bytes.starts_with(b"lohko-land/5\n"));
    let read = Map::read(&bytes).expect("it was written");
    assert_eq!(read.write(), bytes);
    let mut again = Terrain::new(&Params::default());
    again.draw(Arc::new(read));
    let land = land();
    for n in 0..400 {
        let at = place(f64::from(n % 20) / 20.0, f64::from(n / 20) / 20.0);
        let [a, b] = [&land, &again].map(|l| wet(l, at, 1.0));
        assert_eq!(a, b);
    }
    assert!(Map::read(&bytes[..bytes.len() - 1]).is_none());
}

/// As the map editor writes it.
#[test]
fn a_map_with_water_need_not_be_packed() {
    let magic = b"lohko-land/5\n";
    let mut numbers: Vec<u32> = CORNER.map(|v| v as u32).to_vec();
    numbers.extend([32, 5, 1f32.to_bits(), 2048, 0]);
    // A river of two places, that falls from 60 to 40 m.
    let [x, z] = CORNER.map(|v| v as u32);
    numbers.extend([1, 3, 2, x + 100, z + 100, 480, x + 900, z + 500, 320]);
    numbers.extend([32, 0, 32 * 32 * 32, 32 * 32 * 4]);
    let land = (0..32 * 32).flat_map(|_| [50.0f32, 0.5, 0.6, 0.0, 0.0, 0.0, 0.0, 0.0]);
    numbers.extend(land.map(f32::to_bits));
    let lake = |n: usize| (n / 32 > 20 && n % 32 > 20) as u32 as f32 * 55.0;
    numbers.extend((0..32 * 32).map(|n| lake(n).to_bits()));
    let mut bytes = magic.to_vec();
    bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
    let mut land = Terrain::new(&Params::default());
    let map = Map::read(&bytes).expect("it is a map");
    let packed = map.write();
    assert!(packed.len() < bytes.len() / 4);
    assert_eq!(Map::read(&packed).expect("it was written").write(), packed);
    land.draw(Arc::new(map));
    let at = |v: f64| [0, 1].map(|a| f64::from(CORNER[a]) + v);
    assert_eq!(wet(&land, at(850.0), 1.0).1, Some(55.0));
    let river = river_near(&land, [at(500.0)[0], at(300.0)[1]]).expect("it is there");
    assert!((45.0..51.0).contains(&river), "{river}");
    assert!(Map::read(&bytes[..bytes.len() - 3]).is_none());
}

#[test]
fn one_can_swim_in_it() {
    let mut land = Land::new(&Params::default(), None);
    land.terrain.draw(Arc::new(map()));
    let [x, z] = place(0.5, 0.35);
    let top = SEA_METRES + f64::from(LAKE);
    assert_eq!(land.water(DVec3::new(x, top - 1.0, z)), Some(top));
    assert_eq!(land.water(DVec3::new(x, top + 1.0, z)), None);
    // Deep in the rock under it is none.
    assert_eq!(land.water(DVec3::new(x, top - 150.0, z)), None);
    let [x, z] = place(0.2, 0.7);
    assert_eq!(land.water(DVec3::new(x, top - 1.0, z)), None);
}

#[test]
fn it_is_seen_from_above() {
    let mut land = Land::new(&Params::default(), None);
    land.terrain.draw(Arc::new(map()));
    let lod = land.finest() - 6;
    let wide = metres(lod);
    let seen = |x: f64, z: f64| {
        let at = place(x, z).map(|v| v / wide);
        let column = Column::new(&land.terrain, lod, at[0] as u32, at[1] as u32);
        let [i, j] = at.map(|v| (v.fract() * CHUNK_CELLS as f64) as i32);
        column.is_fresh(i, j)
    };
    assert!(seen(0.5, 0.35), "the lake is");
    assert!(!seen(0.1, 0.1), "the hill is not");
}

/// Bumps from noise in three dimensions.
fn bulging(by: f64) -> Terrain {
    let mut params = Params::default();
    params.set(Param::Bulge, by);
    let mut land = Terrain::new(&params);
    land.draw(Arc::new(map()));
    let [x, z] = place(0.2, 0.3);
    land.clearings = vec![Clearing {
        middle: [x, z],
        half: [40.0; 2],
        round: true,
    }];
    land
}

#[test]
fn rocks_lean_over_but_not_in_a_clearing() {
    let land = bulging(3.0);
    // Columns with air under some ground.
    let over = |[x, z]: [f64; 2], apart: f64| {
        let columns = (0..900).filter(|n| {
            let [i, j] = [n % 30, n / 30].map(|v| (f64::from(v) - 14.5) * apart);
            land.profile(x + i, z + j, 0.25).0.surfaces().count() > 1
        });
        columns.count()
    };
    let (wild, calm) = (over(place(0.8, 0.6), 7.0), over(place(0.2, 0.3), 1.5));
    assert!(wild > 20, "{wild}");
    assert_eq!(calm, 0);
}

/// The top of what stands there, for whoever asks how high the ground is.
#[test]
fn the_ground_is_as_high_as_its_highest_rock() {
    let land = bulging(1.0);
    for n in 0..200 {
        let [x, z] = place(0.7 + 0.001 * f64::from(n), 0.6);
        let top = land.profile(x, z, 0.5).0.surfaces().next().unwrap() * 0.5;
        assert!((land.ground(x, z, 0.5).0 - top).abs() < 1e-9);
    }
}

#[test]
fn water_ends_at_a_shore_also_under_rocks_that_lean_over() {
    let land = bulging(1.0);
    // Across the river, where its line is.
    let [x, z] = place(0.485, 0.7);
    let all: Vec<_> = (0..120 * 120)
        .map(|n| {
            let at = [x + f64::from(n % 120) - 60.0, z + f64::from(n / 120) - 60.0];
            wet(&land, at, 1.0)
        })
        .collect();
    let (mut some, mut open) = (0, 0);
    for (n, (ground, water)) in all.iter().enumerate() {
        let Some(water) = water.filter(|w| w > ground) else {
            continue;
        };
        some += 1;
        let (i, j) = (n % 120, n / 120);
        if !(1..119).contains(&i) || !(1..119).contains(&j) {
            continue;
        }
        for beside in [n - 1, n + 1, n - 120, n + 120] {
            open += u32::from(all[beside].1.is_none() && all[beside].0 < water);
        }
    }
    assert!(some > 300, "{some}");
    assert_eq!(open, 0, "of {some}");
}
