//! Cities of the huge world: where they are, and what of them stops things.

use std::collections::BTreeMap;

use lohko_render::{chunk::Mesher, stream::Source};
use lohko_terrain::{
    changes::{Change, Changes},
    city::{City, Cover, KERB},
    landscape::{Clearing, START},
    materials::{GLASS, MASONRY},
    params::{Biome, Param, Params},
    plan::{Built, Drawn},
    terrain::{METRE, SEA_METRES, cell_size},
    world::Land,
};

/// A world of many people, and a large city there.
fn land() -> (Land, City) {
    let mut params = Params::default();
    params.set(Param::Cities, 100.0);
    let land = Land::new(&params, None);
    let city = land.terrain.nearest_city([2_037_000.0, 2_323_000.0]);
    let city = city.unwrap();
    assert!(city.radius > 700 && city.people > 80, "{city:?}");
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
    // Houses have rooms, so few places are in a wall.
    assert!(roads > 50 && walls > 20, "{roads} roads, {walls} walls");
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
    // In the sea, too large, and too small.
    let mut around = (0..900).map(|n| [n % 30, n / 30].map(|v| f64::from(v - 15) * 2048.0));
    let sea = around
        .find(|[x, z]| land.terrain.height(START[0] + x, START[1] + z, 32.0) < SEA_METRES - 5.0);
    let sea = sea.expect("some of it is sea");
    let sea = [0, 1].map(|a| (START[a] + sea[a]) as i32);
    assert_eq!(draw(&mut land, sea, 600), None);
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

/// A land with a town of our own.
fn town() -> (Land, City) {
    town_of(0)
}

fn town_of(people: u8) -> (Land, City) {
    let city = City {
        middle: [2_055_440, 2_300_440],
        level: 3,
        radius: 280,
        slope: 90,
        seed: 1,
        people,
        drawn: None,
    };
    let mut params = Params::default();
    params.set(Param::Seed, 6.0);
    params.set(Param::Subdivisions, 2.0);
    (Land::new(&params, None).settled(vec![city]), city)
}

#[test]
fn a_town_is_where_someone_put_it() {
    let (land, city) = town();
    let middle = city.middle.map(f64::from);
    assert_eq!(land.terrain.nearest_city(middle), Some(city));
    let (height, climate) = land.terrain.ground(middle[0] - 40.0, middle[1], 0.25);
    assert_eq!(climate.biome, Biome::City);
    assert!((height - SEA_METRES - 3.0).abs() <= KERB, "{height}");
    // Beyond its slope all is as before.
    let mut params = Params::default();
    params.set(Param::Seed, 6.0);
    params.set(Param::Subdivisions, 2.0);
    let bare = Land::new(&params, None);
    let out = middle[0] + 371.0;
    let both = [&land, &bare].map(|l| l.terrain.height(out, middle[1], 0.25));
    assert_eq!(both[0], both[1]);
}

/// Is a cell of a building there? Heights are over the streets.
fn built(land: &mut Land, city: &City, [x, y, z]: [f64; 3]) -> bool {
    let at = [x, SEA_METRES + f64::from(city.level) + y, z];
    matches!(land.holds(cells(at)), Some(MASONRY | GLASS))
}

#[test]
fn nothing_is_built_in_a_clearing() {
    let (mut land, city) = town();
    let one = |x: f64, z: f64| Clearing {
        middle: [f64::from(city.middle[0]) + x, f64::from(city.middle[1]) + z],
        half: [36.0, 27.0],
        round: false,
    };
    let count = |land: &mut Land, clearing: &Clearing| {
        let along = |a: usize| {
            let (from, half) = (clearing.middle[a] - clearing.half[a], clearing.half[a]);
            (0..half as i32 * 2).map(move |n| from + 0.5 + f64::from(n))
        };
        let mut all = 0;
        for x in along(0) {
            for z in along(1) {
                all += usize::from(built(land, &city, [x, 1.5, z]));
            }
        }
        all
    };
    let clearing = one(-88.0, 0.0);
    assert!(count(&mut land, &clearing) > 100);
    let mut land = town().0.cleared(vec![clearing]);
    assert_eq!(count(&mut land, &clearing), 0);
    assert!(
        count(&mut land, &one(88.0, 0.0)) > 100,
        "elsewhere there are houses"
    );
}

/// Gardens have grass, and the rooms beside them none.
#[test]
fn no_grass_grows_in_houses() {
    let (mut land, city) = town_of(25);
    let lod = land.finest();
    let size = cell_size(lod);
    let wide = f64::from(size) / METRE as f64;
    let around = (60.0 / wide) as i32;
    let level = SEA_METRES + f64::from(city.level);
    let corner = [
        f64::from(city.middle[0]),
        level + KERB,
        f64::from(city.middle[1]),
    ]
    .map(|v| (v * METRE as f64) as i32 / size);
    let (mut outside, mut inside) = (0, Vec::new());
    for x in -around..around {
        for z in -around..around {
            let index = [corner[0] + x, corner[1], corner[2] + z];
            let key = (lod, index.map(|v| v as u32));
            let Some(mesh) = land.load(key, &mut Mesher::default()).mesh else {
                continue;
            };
            for plant in &mesh.plants {
                let [px, _, pz] = plant.instance.position.map(f64::from);
                let at = [
                    f64::from(index[0]) * wide + px,
                    f64::from(index[2]) * wide + pz,
                ];
                // Under a ceiling?
                let covered = (0..12)
                    .any(|n| built(&mut land, &city, [at[0], 2.4 + f64::from(n) / 8.0, at[1]]));
                if covered {
                    inside.push(at);
                } else {
                    outside += 1;
                }
            }
        }
    }
    assert!(outside > 100, "{outside} in gardens");
    assert!(
        inside.is_empty(),
        "{} in houses: {:?}",
        inside.len(),
        inside.first()
    );
}

/// Who walks in from the street gets to every floor.
#[test]
fn one_gets_into_houses_and_up_their_stairs() {
    let (mut land, city) = town();
    let level = SEA_METRES + f64::from(city.level);
    // Places of a quarter of a metre where someone can stand: solid below and free above.
    const WIDE: i32 = 260;
    let at = |i: i32, k: i32| {
        [
            f64::from(city.middle[0]) - 120.0 + (f64::from(i) + 0.5) / 4.0,
            f64::from(city.middle[1]) - 32.0 + (f64::from(k) + 0.5) / 4.0,
        ]
    };
    let mut known = std::collections::HashMap::new();
    let mut full = |i: i32, y: i32, k: i32| {
        *known.entry((i, y, k)).or_insert_with(|| {
            let [x, z] = at(i, k);
            y < 0
                || land
                    .holds(cells([x, level + (f64::from(y) + 0.5) / 4.0, z]))
                    .is_some()
        })
    };
    let mut free = |i: i32, y: i32, k: i32| (y..y + 7).all(|y| !full(i, y, k));
    let mut stand = |i: i32, near: i32, k: i32| {
        // Up or down one step.
        (near - 1..=near + 1)
            .rev()
            .find(|y| free(i, *y, k) && !free(i, *y - 1, k))
    };
    let start = (0..WIDE).find_map(|i| stand(i, 1, 2).map(|y| (i, y, 2)));
    let mut open = vec![start.expect("a street")];
    let mut seen: std::collections::HashSet<_> = open.iter().copied().collect();
    while let Some((i, y, k)) = open.pop() {
        for (i, k) in [(i - 1, k), (i + 1, k), (i, k - 1), (i, k + 1)] {
            if !(0..WIDE).contains(&i) || !(0..WIDE).contains(&k) {
                continue;
            }
            if let Some(y) = stand(i, y, k)
                && seen.insert((i, y, k))
            {
                open.push((i, y, k));
            }
        }
    }
    let floors: Vec<_> = (0..8)
        .map(|n| {
            seen.iter()
                .filter(|s| (n * 12 + 4..n * 12 + 16).contains(&s.1))
                .count()
        })
        .collect();
    assert!(floors[1] > 500 && floors[2] > 300, "{floors:?}");
}

#[test]
fn people_live_where_the_world_has_them() {
    let count = |cities: f64| {
        let mut params = Params::default();
        params.set(Param::Cities, cities);
        let land = Land::new(&params, None);
        // Villages are looked for only in small squares.
        let mut found = Vec::new();
        for i in -4..4 {
            for j in -4..4 {
                let low = [
                    START[0] + f64::from(i) * 4096.0,
                    START[1] + f64::from(j) * 4096.0,
                ];
                for city in land.terrain.cities(low, low.map(|v| v + 4096.0)) {
                    if !found.contains(&city) {
                        found.push(city);
                    }
                }
            }
        }
        for c in &found {
            let [x, z] = c.middle.map(f64::from);
            assert_eq!(land.terrain.city(x, z), Some(*c));
            let own = f64::from(c.people) / 100.0;
            assert!((land.terrain.people(x, z) - own).abs() < 0.11);
            // None reaches into another.
            for other in found.iter().filter(|o| *o != c) {
                let far = [0, 1].map(|a| f64::from(c.middle[a] - other.middle[a]));
                let reach = c.radius + c.slope + other.radius + other.slope;
                assert!(far[0].hypot(far[1]) > f64::from(reach));
            }
        }
        found.iter().map(|c| u32::from(c.people)).sum::<u32>()
    };
    let [none, few, usual, many] = [0.0, 20.0, 50.0, 100.0].map(count);
    assert_eq!(none, 0);
    assert!(
        0 < few && few < usual && usual < many,
        "{few} {usual} {many}"
    );
}

#[test]
fn things_have_room_where_a_town_has_spots_for_them() {
    let (mut land, city) = town();
    let [low, high] = [-150.0, 150.0].map(|v| city.middle.map(|m| f64::from(m) + v));
    let spots = land.terrain.spots(low, high);
    assert_eq!(spots, land.terrain.spots(low, high));
    let mut names: Vec<_> = spots.iter().map(|(name, _)| name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), spots.len());
    // From a part of the town come the same, with the same names.
    let part = land.terrain.spots(low, city.middle.map(f64::from));
    assert!(!part.is_empty() && part.iter().all(|s| spots.contains(s)));
    for kind in ["room", "shop", "garden", "square", "street"] {
        assert!(spots.iter().any(|(_, s)| s.kind.name() == kind), "{kind}");
    }
    assert!(spots.iter().any(|(_, s)| s.storey > 1));
    // Those of a room are close to each other on one floor, and only indoors there are rooms.
    let block = |name: &str| name.rsplit_once('.').unwrap().0.to_owned();
    let mut rooms = BTreeMap::<_, Vec<_>>::new();
    for (name, spot) in &spots {
        let indoors = matches!(spot.kind.name(), "room" | "shop");
        assert_eq!(spot.room.is_some(), indoors, "{name}: {spot:?}");
        if let Some(room) = spot.room {
            rooms.entry((block(name), room)).or_default().push(spot);
        }
    }
    assert!(rooms.values().any(|own| own.len() == 3));
    for own in rooms.values() {
        assert!(own.len() <= 3);
        for spot in own {
            assert_eq!((spot.storey, spot.at[1]), (own[0].storey, own[0].at[1]));
            let off = [0, 2].map(|a| spot.at[a] - own[0].at[a]);
            assert!(off[0].hypot(off[1]) < 12.0, "{own:?}");
        }
    }
    for (name, spot) in &spots {
        let [wide, high, deep] = spot.size;
        assert!(
            wide >= 0.5 && high >= 2.0 && deep >= 0.5,
            "{name}: {spot:?}"
        );
        let half = if spot.turn % 180 == 0 {
            [wide, deep]
        } else {
            [deep, wide]
        };
        // Nothing of the house is in it, up to its corners.
        for [i, j, k] in [0, 1, 2, 3, 4, 5, 6, 7].map(|n| [n & 1, n >> 1 & 1, n >> 2]) {
            let to = |v: i32, half: f64| (f64::from(v) - 0.5) * (half - 0.14);
            let y = SEA_METRES + spot.at[1] + 0.1 + f64::from(j) * (high - 0.3);
            let at = [spot.at[0] + to(i, half[0]), y, spot.at[2] + to(k, half[1])];
            let held = land.holds(cells(at));
            assert!(
                !matches!(held, Some(MASONRY | GLASS)),
                "{name}: {spot:?} at {i}{j}{k}"
            );
        }
        // And a room has a floor under it.
        if spot.storey > 0 {
            let under = [spot.at[0], SEA_METRES + spot.at[1] - 0.1, spot.at[2]];
            assert_eq!(land.holds(cells(under)), Some(MASONRY), "{name}: {spot:?}");
        }
    }
}

#[test]
fn a_village_has_tracks_and_a_town_has_streets() {
    let covers = |people: u8| {
        let (land, city) = town_of(people);
        let of = |[x, z]: [f64; 2]| land.terrain.ground(x, z, 0.25).1.cover;
        let all: Vec<_> = places(&city, 1).map(of).collect();
        [
            Cover::Track,
            Cover::Verge,
            Cover::Yard,
            Cover::Road,
            Cover::Line,
            Cover::Paving,
        ]
        .map(|c| all.iter().filter(|own| **own == c).count())
    };
    let [track, verge, yard, streets @ ..] = covers(30);
    assert_eq!(streets, [0; 3]);
    // One can walk along it, and it is narrower than what is beside it.
    assert!(
        track > 500 && verge > track && yard > verge,
        "{track} {verge} {yard}"
    );
    for people in [0, 60] {
        let [track, verge, _, road, _, paving] = covers(people);
        assert_eq!([track, verge], [0, 0]);
        assert!(road > 500 && paving > 500, "{people}: {road} {paving}");
    }
}

#[test]
fn the_same_glass_is_clear_to_the_eye_and_solid_to_the_feet() {
    let (mut land, city) = town();
    let lod = land.finest();
    let mut mesher = Mesher::default();
    for x in -120..-55 {
        let at = cells([
            f64::from(city.middle[0] + x),
            SEA_METRES + f64::from(city.level) + 1.5,
            f64::from(city.middle[1] - 24),
        ]);
        let key = (lod, at.map(|v| (v / cell_size(lod)) as u32));
        if let Some(mesh) = land.load(key, &mut mesher).mesh
            && mesh.clear > 0
        {
            let solid = land.near(key, false, None).unwrap();
            assert_eq!(solid.clear, 0);
            assert!(
                solid
                    .surface()
                    .iter()
                    .any(|p| matches!(p.color(), [164, 206, 226] | [255, 206, 121]))
            );
            return;
        }
    }
    panic!("no clear window in the street");
}
