//! Cities of the huge world: where they are, and what of them stops things.

use lohko_render::{chunk::Mesher, stream::Source};
use lohko_terrain::{
    changes::{Change, Changes},
    city::{City, Cover, KERB},
    landscape::START,
    materials::{GLASS, MASONRY},
    params::{Biome, Param, Params},
    plan::{Built, Drawn},
    terrain::{METRE, SEA_METRES, cell_size},
    world::Land,
};

fn land() -> (Land, City) {
    let land = Land::new(&Params::default(), None);
    let city = land.terrain.nearest_city(START).unwrap();
    (land, city)
}

/// Places in a city, so many metres apart.
fn places(city: &City, apart: i32) -> impl Iterator<Item = [f64; 2]> {
    let (middle, half) = (city.middle, city.radius / apart);
    (-half..half).flat_map(move |i| {
        (-half..half).map(move |j| [middle[0] + i * apart, middle[1] + j * apart].map(f64::from))
    })
}

fn cells(at: [f64; 3]) -> [i32; 3] {
    at.map(|v| (v * METRE as f64) as i32)
}

#[test]
fn streets_are_level_and_yards_a_kerb_higher() {
    let (land, city) = land();
    let level = SEA_METRES + f64::from(city.level);
    let mut roads = 0;
    for [x, z] in places(&city, 13) {
        let (height, climate) = land.terrain.ground(x, z, 0.25);
        if (x - f64::from(city.middle[0])).hypot(z - f64::from(city.middle[1]))
            >= f64::from(city.radius)
        {
            continue;
        }
        assert_eq!(climate.biome, Biome::City);
        assert!(
            (0.0..=KERB).contains(&(height - level)),
            "{height} at {x}, {z}"
        );
        roads += usize::from(climate.cover == Cover::Road);
    }
    assert!(roads > 500, "{roads}");
    // And the ground goes over to it without a step.
    let edge = f64::from(city.middle[0] + city.radius);
    let heights: Vec<_> = (-10..260)
        .map(|n| {
            land.terrain
                .height(edge + f64::from(n), f64::from(city.middle[1]), 0.25)
        })
        .collect();
    assert!(heights.windows(2).all(|w| (w[1] - w[0]).abs() < 3.0));
}

#[test]
fn buildings_stop_things_and_streets_are_free() {
    let (mut land, city) = land();
    let level = SEA_METRES + f64::from(city.level);
    let (mut roads, mut walls) = (0, 0);
    for [x, z] in places(&city, 37) {
        let cover = land.terrain.ground(x, z, 0.25).1.cover;
        let held = land.holds(cells([x, level + 2.1, z]));
        match cover {
            Cover::Road => {
                assert_eq!(held, None, "at {x}, {z}");
                roads += 1;
            }
            // Hills around it may be higher than the streets.
            Cover::Wild => continue,
            _ => walls += usize::from(matches!(held, Some(MASONRY | GLASS))),
        }
        // Whoever comes in has room.
        let [x, z] = land.clearing([x, z]);
        assert_eq!(land.holds(cells([x, level + 1.0, z])), None);
    }
    assert!(roads > 50 && walls > 60, "{roads} roads, {walls} walls");
}

#[test]
fn a_chunk_is_the_same_whatever_was_made_before() {
    let (mut used, city) = land();
    let at = cells([
        f64::from(city.middle[0]) - 90.0,
        SEA_METRES + f64::from(city.level) + 10.0,
        f64::from(city.middle[1]) + 60.0,
    ]);
    let mut drawn = 0;
    for lod in [9, 11, 13, 15, 17, used.finest()] {
        let key = (lod, at.map(|v| (v / cell_size(lod)) as u32));
        let (mut land, _) = land();
        let sum = |land: &mut Land| {
            let mesh = land.load(key, &mut Mesher::default()).mesh;
            mesh.map_or((0, 0), |m| (m.triangles(), m.checksum()))
        };
        let [a, b] = [sum(&mut used), sum(&mut land)];
        assert_eq!(a, b, "at LOD {lod}");
        drawn += a.0;
    }
    assert!(drawn > 1000, "only {drawn} triangles");
}

/// A plan with a corner missing: nothing is built where both x and z are beyond the middle.
fn corner(middle: [i32; 2]) -> Drawn {
    let cells = (0..64 * 64).map(|n| {
        let none = n % 64 >= 32 && n / 64 >= 32;
        Built {
            share: if none { 0.0 } else { 1.0 },
            high: if n % 64 < 16 { 60.0 } else { 15.0 },
        }
    });
    Drawn::new(middle.map(|m| m - 1024), 32, 64, cells.collect()).unwrap()
}

#[test]
fn a_drawn_city_stands_where_it_was_drawn() {
    // Where the seed has one there is room.
    let old = land().1;
    let mut params = Params::default();
    params.set(Param::Cities, 0.0);
    let mut land = Land::new(&params, None);
    assert_eq!(land.terrain.nearest_city(START), None);
    let draw = |land: &mut Land, middle, radius| {
        land.terrain.draw_city(middle, radius, corner(old.middle))
    };
    // Over the edge of its square, too large, and too small.
    let edge = old.middle.map(|v| v.div_euclid(8192) * 8192 + 300);
    assert_eq!(draw(&mut land, edge, 600), None);
    assert_eq!(draw(&mut land, old.middle, 5000), None);
    assert_eq!(draw(&mut land, old.middle, 10), None);
    let city = draw(&mut land, old.middle, old.radius).unwrap();
    assert_eq!(draw(&mut land, old.middle, old.radius), None, "twice");
    assert_eq!(land.terrain.nearest_city(START), Some(city));
    let level = SEA_METRES + f64::from(city.level);
    let (mut roads, mut walls) = (0, 0);
    for [x, z] in places(&city, 23) {
        let [dx, dz] = [x - f64::from(city.middle[0]), z - f64::from(city.middle[1])];
        if dx.hypot(dz) >= f64::from(city.radius) {
            continue;
        }
        let cover = land.terrain.ground(x, z, 0.25).1.cover;
        let held = land.holds(cells([x, level + 2.1, z]));
        if dx > 120.0 && dz > 120.0 {
            assert_eq!((cover, held), (Cover::Wild, None), "at {dx}, {dz}");
        }
        roads += usize::from(cover == Cover::Road);
        walls += usize::from(matches!(held, Some(MASONRY | GLASS)));
    }
    assert!(roads > 100 && walls > 100, "{roads} roads, {walls} walls");
}

/// A cube of air.
struct Hole([i32; 3], i32);

impl Changes for Hole {
    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        (0..3).all(|a| low[a] < self.0[a] + self.1 && low[a] + size > self.0[a])
    }

    fn at(&self, low: [i32; 3], size: i32) -> Option<Change> {
        let middle = low.map(|v| v + size / 2);
        let inside = (0..3).all(|a| (self.0[a]..self.0[a] + self.1).contains(&middle[a]));
        inside.then_some(Change::Air)
    }
}

#[test]
fn one_can_dig_into_a_wall() {
    let (mut land, city) = land();
    let level = SEA_METRES + f64::from(city.level);
    let lod = land.finest();
    let wide = cell_size(lod);
    let inside = places(&city, 7).find_map(|[x, z]| {
        let at = cells([x, level + 2.0, z]).map(|v| v / wide * wide);
        // A chunk that is all of a building has no surface.
        let full = |by: i32| {
            land.holds([at[0] + by, at[1] + wide / 2, at[2] + by])
                .is_some()
        };
        let full = [1, wide / 2, wide - 1].into_iter().all(full);
        let key = (lod, at.map(|v| (v / wide) as u32));
        let bare = land
            .near(key, false, None)
            .is_none_or(|m| m.triangles() == 0);
        (full && bare).then_some((at, key))
    });
    let (at, key) = inside.expect("some building is that large");
    let hole = Hole(at.map(|v| v + wide / 4), wide / 2);
    let dug = land.near(key, false, Some(&hole)).unwrap();
    assert!(dug.triangles() > 50);
}

#[test]
fn some_worlds_have_no_cities() {
    for (param, value) in [(Param::Cities, 0.0), (Param::Vertical, 1.0)] {
        let mut params = Params::default();
        params.set(param, value);
        let land = Land::new(&params, None);
        assert_eq!(land.terrain.nearest_city(START), None);
        assert_eq!(land.terrain.find(Biome::City, START), None);
    }
    // Nor does one that is all sea.
    let mut params = Params::default();
    params.set(Param::Land, -0.4);
    params.set(Param::Cities, 100.0);
    let land = Land::new(&params, None);
    let some = land.terrain.nearest_city(START);
    assert!(some.is_none_or(|c| {
        land.terrain
            .height(c.middle[0].into(), c.middle[1].into(), 1.0)
            > SEA_METRES
    }));
}
