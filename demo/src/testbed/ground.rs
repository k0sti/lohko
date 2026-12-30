//! Checks of the huge terrain: the generator, its chunks and how they load.

use std::collections::{HashMap, HashSet};

use glam::{DVec3, Vec3};
use lohko::Address;

use super::{Outcome, Random};
use crate::{
    chunk::{Mesher, Shape},
    city::Cover,
    flow::{self, CARDS, Flow, Line, Piece, pieces},
    landscape::{HEIGHTS, START, Terrain},
    mesh::Mesh,
    params::{BANDS, Biome, Params, TABLE, TRAITS, band},
    patch::{self, Patch},
    plants::{
        cells::{Forest, Wood},
        models::Forms,
    },
    scene::{ICE, WATER},
    terrain::{Column, DEPTH, Ground, METRE, SEA, SEA_METRES, WORLD_METRES, With, cell_size},
    world::{Key, Land, Seams, Sink, World, distance},
};

/// The usual world with changes, as in `size=1 y=2`. `flat` takes away all waves.
pub fn world(changes: &str) -> Params {
    let mut params = Params::default();
    for change in changes.split_whitespace() {
        match change.split_once('=') {
            Some((key, value)) => params.set_by_key(key, value.parse().unwrap()).unwrap(),
            None => params.flatten(None),
        }
    }
    params
}

fn terrain(changes: &str) -> Terrain {
    Terrain::new(&world(changes))
}

/// A place within 65 km of the start.
fn nearby(random: &mut Random) -> [f64; 2] {
    START.map(|c| c + random.below(1 << 17) as f64 - (1 << 16) as f64)
}

/// Heights of the surfaces on a vertical line, from the top down, in metres.
fn surfaces(terrain: &Terrain, [x, z]: [f64; 2], step: f64) -> Vec<f64> {
    let (profile, _) = terrain.profile(x, z, step);
    profile.surfaces().map(|h| h * step).collect()
}

// Generator

pub fn bars() -> Outcome {
    for (wave, bar) in [
        (0.3, 0),
        (1.5, 0),
        (2.0, 1),
        (3072.0, 11),
        (4096.0, 12),
        (1e9, BANDS - 1),
    ] {
        equal!(band(wave), bar);
    }
    let params = world("wave-512=2 wave-1=0");
    equal!([0, 1, 9].map(|b| params.strength(b)), [0.0, 1.0, 8.0]);
    let alone = world("wave-512=2 wave-1=0 solo=512");
    equal!([0, 1, 9].map(|b| alone.strength(b)), [0.0, 0.0, 8.0]);
    // Second differences of height, metre by metre, with the five shortest bars set.
    let rough = |bar: &str| {
        let waves: String = (0..5).map(|b| format!("wave-{}={bar} ", 1 << b)).collect();
        let terrain = terrain(&format!("size=1 {waves}"));
        let h: Vec<_> = (0..400)
            .map(|i| terrain.height(2_100_000.0 + i as f64, 2_100_000.0, 0.25))
            .collect();
        h.windows(3)
            .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
            .sum::<f64>()
            / 400.0
    };
    let [none, usual, most] = ["0", "1", "2"].map(rough);
    ensure!(none * 4.0 < usual && usual * 4.0 < most);
    Ok(format!(
        "short bars at none, usual, most: {none:.3}, {usual:.2}, {most:.2} m of bumps"
    ))
}

pub fn settings() -> Outcome {
    for info in &TABLE {
        let mut params = Params::default();
        params.set(info.param, info.default);
        ensure!(params == Params::default(), "{} moves", info.key);
        equal!(params.set_by_key(info.key, info.max + 1.0).is_err(), true);
    }
    for key in [
        "wave-500",
        "nothing",
        "moon.trees",
        "taiga.solo",
        "taiga.seed",
    ] {
        ensure!(
            Params::default().set_by_key(key, 1.0).is_err(),
            "{key} is known"
        );
    }
    ensure!(Params::default().set_by_key("height", f64::NAN).is_err());
    for biome in Biome::ALL {
        let params = world(&format!(
            "wave-512=2 {0}.wave-512=0 {0}.trees=2",
            biome.key()
        ));
        let of = |b| params.strength_in(b, 9);
        ensure!(
            Biome::ALL
                .iter()
                .all(|b| of(*b) == if *b == biome { 0.0 } else { 8.0 })
        );
    }
    Ok(format!(
        "{} for all land, {} and {BANDS} bars for each biome",
        TABLE.len(),
        TRAITS.len()
    ))
}

/// The flow of the generator tells the truth: its end is the ground, and a setting
/// changes what comes out of the card that it is on.
pub fn flow() -> Outcome {
    let mut random = Random::default();
    for changes in ["", "size=1 height=2 shift=1", "volcanoes=100 rivers=2"] {
        let terrain = terrain(changes);
        for _ in 0..200 {
            let [x, z] = nearby(&mut random);
            let (cut, height) = (terrain.cut(x, z, 1.0), terrain.height(x, z, 1.0));
            let end = cut.heights[HEIGHTS - 1];
            ensure!(
                (end - (height - SEA_METRES)).abs() < 1e-6 && (cut.surfaces[0] - end).abs() < 1e-6
            );
        }
    }
    let usual = terrain("");
    let mut places = vec![START];
    let wanted = [Biome::Desert, Biome::RedRock, Biome::Swamp];
    places.extend(wanted.iter().filter_map(|b| usual.find(*b, START)));
    let lines = places.iter().flat_map(|place| {
        let line = |metres| Line {
            place: *place,
            along: [0.6, 0.8],
            metres,
        };
        [1_500_000.0, 300_000.0, 16_000.0, 5000.0].map(line)
    });
    let lines: Vec<_> = lines.collect();
    let before: Vec<_> = lines.iter().map(|l| Flow::new(usual.params(), l)).collect();
    let mut settings = HashSet::new();
    for (i, card) in CARDS.iter().enumerate() {
        for piece in pieces(card.formula, Biome::Forest) {
            let Piece::Setting(key) = piece else { continue };
            let differs = lines.iter().zip(&before).any(|(line, before)| {
                let key = match key.split_once('.') {
                    Some((_, own)) => format!("{}.{own}", before.biome.key()),
                    None => key.clone(),
                };
                let [least, most, ..] = Params::limits(&key).unwrap();
                [least, most].iter().any(|value| {
                    let changed = Flow::new(&world(&format!("{key}={value}")), line);
                    changed.plots[i] != before.plots[i]
                })
            });
            ensure!(differs, "{key} does not change {}", card.title);
            settings.insert(key);
        }
    }
    for info in TABLE.iter().filter(|i| flow::is_shape(i.param)) {
        ensure!(settings.contains(info.key), "{} is on no card", info.key);
    }
    Ok(format!(
        "{} settings on {} cards",
        settings.len(),
        CARDS.len()
    ))
}

pub fn flat() -> Outcome {
    let mut random = Random::default();
    for land in [-0.12, 0.0, 0.2] {
        let terrain = terrain(&format!("land={land} flat"));
        let first = terrain.height(1.0, 1.0, 1.0);
        for _ in 0..1000 {
            let [x, z] = [0; 2].map(|_| random.below(1 << 22) as f64);
            equal!(terrain.height(x, z, 1.0), first);
        }
    }
    // Low land is land from any distance, although its height rounds to the sea's.
    let terrain = terrain("flat");
    for lod in 0..20 {
        let column = Column::new(&terrain, lod, 0, 0);
        ensure!((0..1024).all(|n| ![WATER, ICE].contains(&column.ground(n % 32, n / 32).0)));
    }
    Ok("one height at 3000 places, to the last bit".into())
}

/// Streets are as wide in a world of any size, so cities are left out.
pub fn shift() -> Outcome {
    let (one, two) = (
        terrain("size=1 cities=0"),
        terrain("size=1 shift=1 cities=0"),
    );
    let mut random = Random::default();
    for _ in 0..500 {
        let place = nearby(&mut random);
        let far = [0, 1].map(|a| START[a] + 2.0 * (place[a] - START[a]));
        let low = one.height(place[0], place[1], 1.0) - SEA_METRES;
        let high = two.height(far[0], far[1], 2.0) - SEA_METRES;
        ensure!((high - 2.0 * low).abs() < 1e-6, "{low} and {high}");
    }
    Ok("twice as far out it is twice as high, at 500 places".into())
}

pub fn biomes() -> Outcome {
    let usual = terrain("");
    for biome in Biome::ALL {
        let mut params = world(&format!("{}.trees=0", biome.key()));
        params.flatten(Some(biome));
        let changed = Terrain::new(&params);
        // Far in climate, so that it has none of this one.
        let far = if (biome as usize) < Biome::Savanna as usize {
            Biome::Jungle
        } else {
            Biome::Tundra
        };
        let change = |of: Biome| {
            let [x, z] = usual.find(of, START).ok_or(format!("no {}", of.name()))?;
            let at = |t: &Terrain, i: i32| t.height(x + i as f64 * 7.0, z, 1.0);
            let sum: f64 = (0..200)
                .map(|i| (at(&usual, i) - at(&changed, i)).abs())
                .sum();
            Ok::<_, String>((sum, changed.ground(x, z, 1.0).1.plants[0]))
        };
        let ((own, trees), (other, _)) = (change(biome)?, change(far)?);
        ensure!(
            own > 20.0 && other == 0.0 && trees < 0.7,
            "{}",
            biome.name()
        );
    }
    Ok(format!("{} biomes, each flattened alone", Biome::ALL.len()))
}

/// Tells what is found in each city, so that other machines can be seen to have the same.
pub fn cities() -> Outcome {
    // With many people, so that the cities are large.
    let mut land = Land::new(&world("cities=100"), None);
    let (mut roads, mut solid, mut sum) = (0, 0, 0u64);
    for square in 0..3 {
        let from = START.map(|v| v + f64::from(square) * 40_000.0);
        let city = land.terrain.nearest_city(from).ok_or("no city")?;
        let floor = SEA_METRES + f64::from(city.level) + 2.1;
        let half = city.radius / 2;
        for n in 0..900 {
            let off = [n % 30, n / 30].map(|k| (k - 15) * half / 15);
            let [x, z] = [0, 1].map(|a| f64::from(city.middle[a] + off[a]));
            let held = land.holds([x, floor, z].map(|v| (v * METRE as f64) as i32));
            if land.terrain.ground(x, z, 0.25).1.cover == Cover::Road {
                ensure!(held.is_none(), "{held:?} on the street at {x}, {z}");
                roads += 1;
            }
            solid += usize::from(held.is_some());
            sum = sum
                .wrapping_mul(31)
                .wrapping_add(held.map_or(0, |m| u64::from(m) + 1));
        }
    }
    ensure!(roads > 200 && solid > 200, "{roads} and {solid}");
    Ok(format!(
        "{roads} places on streets, {solid} in buildings, sum {sum:x}"
    ))
}

pub fn overhangs() -> Outcome {
    // A world with overhangs has no cities.
    let (usual, deep, taiga) = (terrain("cities=0"), terrain("y=2"), terrain("taiga.y=2"));
    let mut random = Random::default();
    let (mut over, mut arches) = (0, 0);
    for _ in 0..300 {
        let place = nearby(&mut random);
        let [x, z] = place;
        equal!(surfaces(&usual, place, 2.0).len(), 1);
        let (height, climate) = usual.ground(x, z, 2.0);
        if [Biome::Desert, Biome::Jungle, Biome::Savanna, Biome::RedRock].contains(&climate.biome) {
            ensure!((surfaces(&taiga, place, 2.0)[0] - height).abs() < 0.01);
        }
        // Tops and ceilings take turns. A place in the air has its floor under it, and
        // one in the ground is moved up.
        let s = surfaces(&deep, place, 1.0);
        ensure!(s.windows(2).all(|w| w[0] > w[1]) && s.len() % 2 == 1);
        equal!(deep.floor(x, 1e7, z), s[0]);
        for i in (1..s.len()).step_by(2) {
            equal!(deep.floor(x, (s[i] + s[i + 1]) / 2.0, z), s[i + 1]);
            equal!(deep.floor(x, (s[i - 1] + s[i]) / 2.0, z), s[i - 1]);
            arches += 1;
        }
        over += (s.len() > 1) as usize;
    }
    ensure!(over > 30, "{over}");
    Ok(format!(
        "{over} of 300 places have ground over air, {arches} times in all"
    ))
}

/// Worlds that are hard to foresee from afar: steep, strong or lonely waves, small
/// landforms, and overhangs.
pub fn bounds() -> Outcome {
    let mut worlds: Vec<String> = [
        "",
        "size=1",
        "height=3 mountains=2.5 hills=2.5",
        "volcanoes=100 volcano-height=3 volcano-size=-3",
        "rivers=3 river-size=-2",
        "red-rock=3 red-rock-size=-2",
        "swamp-size=-2 shift=-3",
        "shift=3 hills=2",
        "y=1",
        "y=2.5",
    ]
    .map(String::from)
    .into();
    worlds.extend((0..BANDS).map(|b| format!("wave-{}=2", 1 << b)));
    worlds.extend(
        (0..BANDS)
            .step_by(3)
            .map(|b| format!("wave-{0}=2 solo={0}", 1 << b)),
    );
    let raised = Biome::ALL.iter().enumerate();
    worlds
        .extend(raised.map(|(i, b)| format!("{0}.wave-{1}=2 {0}.relief=2", b.key(), 1 << (2 * i))));
    let mut random = Random::default();
    for changes in &worlds {
        let terrain = terrain(changes);
        for _ in 0..25 {
            let lod = random.below(20) as u8;
            let size = cell_size(lod);
            let [x, z] = [0; 2].map(|_| random.below(1 << lod));
            let column = Column::new(&terrain, lod, x, z);
            for _ in 0..40 {
                let place = [x, z].map(|c| {
                    (c as i32 * size + random.below(size as u32) as i32) as f64 / METRE as f64
                });
                for fine in surfaces(&terrain, place, 1.0) {
                    let fine = ((fine * METRE as f64) as i32).max(SEA);
                    ensure!(
                        column.may_split(fine, 1, With::default()),
                        "{changes}, LOD {lod} {x},{z}: {fine} outside {:?}",
                        column.range()
                    );
                }
            }
        }
    }
    Ok(format!("{} worlds, 1000 places in each", worlds.len()))
}

// Chunks

fn triangles<'a>(patches: impl Iterator<Item = &'a Patch>) -> impl Iterator<Item = [DVec3; 3]> {
    let all = patches.flat_map(|p| p.triangles());
    all.map(|t| t.map(|p| Vec3::from_array(p).as_dvec3()))
}

/// Area seen from above less that seen from below, where the chunk has 1.
fn upward<'a>(patches: impl Iterator<Item = &'a Patch>) -> f64 {
    triangles(patches)
        .map(|[a, b, c]| (b - a).cross(c - a).y / 2.0)
        .sum()
}

#[derive(Default)]
struct Builder(Ground, Mesher);

impl Builder {
    fn chunk(&mut self, column: &Column, bottom: i32) -> Shape {
        let Self(ground, mesher) = self;
        let node = column.build(ground, bottom, With::default());
        mesher.clear();
        mesher.put(&ground.tree, node, [0; 3], 32);
        column.margin(ground, bottom, With::default(), mesher);
        mesher.build(&ground.tree, &Seams::new(column, bottom))
    }
}

/// Places of the chunks of a column that may have surface. A cell's surface may end up
/// a cell from it.
fn levels(column: &Column, lod: u8) -> std::ops::RangeInclusive<i32> {
    let (lo, hi) = column.range();
    let [lo, hi] = [lo - column.step, hi + column.step].map(|v| v.div_euclid(cell_size(lod)));
    lo..=hi
}

fn somewhere(random: &mut Random) -> (u8, [u32; 2]) {
    let lod = 6 + random.below(14) as u8;
    (lod, [0; 2].map(|_| random.below((1 << lod) - 1)))
}

pub fn columns() -> Outcome {
    let terrain = terrain("size=1");
    let (mut random, mut builder) = (Random::default(), Builder::default());
    let (mut sloped, mut count, mut walls) = (0, 0, 0);
    for _ in 0..80 {
        let (lod, [x, z]) = somewhere(&mut random);
        let column = Column::new(&terrain, lod, x, z);
        let mut area = 0.0;
        for y in levels(&column, lod) {
            let bottom = y * cell_size(lod);
            let shape = builder.chunk(&column, bottom);
            area += upward(shape.outside());
            for t in triangles(shape.outside()) {
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                count += 1;
                sloped += (n.y > 0.1 && n.y < 0.999) as usize;
                for p in t {
                    // Between the lowest and highest ground nearby.
                    let [i, j] = [p.x, p.z].map(|v| (v * 32.0) as i32);
                    let near = (0..16).map(|k| {
                        column.surface((i + k % 4 - 1).clamp(-1, 33), (j + k / 4 - 1).clamp(-1, 33))
                    });
                    let (lo, hi) =
                        near.fold((i32::MAX, i32::MIN), |(a, b), h| (a.min(h), b.max(h)));
                    let height = bottom as f64 + p.y * 32.0 * column.step as f64;
                    let slack = column.step as f64 + 1.0;
                    ensure!(
                        height > lo as f64 - slack && height < hi as f64 + slack,
                        "LOD {lod} {x},{z}"
                    );
                }
            }
            // Walls hang from the far edges of aprons and face away from the chunk.
            ensure!(!shape.outside().any(|p| p.is_wall()));
            for (side, apron) in shape.aprons.iter().enumerate() {
                let (axis, up) = (side / 2, side & 1 == 1);
                for patch in apron {
                    let wall = patch.is_wall();
                    walls += wall as usize;
                    for t in patch.shifted(patch::shift(side)) {
                        let [a, b, c] = t.map(Vec3::from_array);
                        let away = |p: Vec3| if up { p[axis] - 1.0 } else { -p[axis] } * 32.0;
                        let from = if wall { 0.0 } else { -1.0 };
                        ensure!(
                            [a, b, c].iter().all(|p| (from..=2.0).contains(&away(*p))),
                            "{side} {t:?}"
                        );
                        let n = (b - a).cross(c - a)[axis];
                        ensure!(
                            !wall || (axis != 1 && if up { n > 0.0 } else { n < 0.0 }),
                            "{side} {t:?}"
                        );
                    }
                }
            }
        }
        // The outline follows the surface, within a cell of the chunk's sides.
        ensure!((area - 1.0).abs() < 0.03, "LOD {lod} {x},{z}: {area}");
    }
    ensure!(
        sloped * 2 > count && walls > 5000,
        "{sloped} of {count}, {walls}"
    );
    Ok(format!(
        "{} % of {count} triangles are sloped",
        sloped * 100 / count
    ))
}

pub fn neighbours() -> Outcome {
    let mut builder = Builder::default();
    let mut inside = 0;
    for changes in ["size=1", "y=1.5"] {
        let (terrain, mut random) = (terrain(changes), Random::default());
        for _ in 0..25 {
            let (lod, [x, z]) = somewhere(&mut random);
            let mut edges: HashMap<[[i32; 3]; 2], i32> = HashMap::new();
            for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let column = Column::new(&terrain, lod, x + dx, z + dz);
                for y in levels(&column, lod) {
                    let shape = builder.chunk(&column, y * cell_size(lod));
                    let place = [dx as i32, y - SEA / cell_size(lod), dz as i32];
                    for t in shape.outside().flat_map(|p| p.triangles()) {
                        let t =
                            t.map(|p| [0, 1, 2].map(|a| (p[a] * 2048.0) as i32 + place[a] * 2048));
                        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                            let (key, sign) = if a < b { ([a, b], 1) } else { ([b, a], -1) };
                            *edges.entry(key).or_default() += if a == b { 0 } else { sign };
                        }
                    }
                }
            }
            // Slivers without area are left out, so follow edges by position: what is
            // open at a point must cancel. The outline is within a cell of the sides.
            let outer = |p: &[i32; 3]| [p[0], p[2]].iter().any(|v| !(65..4096 - 64).contains(v));
            let mut points: HashMap<[i32; 3], i32> = HashMap::new();
            let mut open = 0;
            for ([a, b], count) in edges.iter().filter(|e| *e.1 != 0) {
                open += !(outer(a) && outer(b)) as usize;
                for (p, count) in [(a, *count), (b, -count)] {
                    *points.entry(*p).or_default() += if outer(p) { 0 } else { count };
                }
            }
            inside += edges.len();
            let loose = points.values().filter(|v| **v != 0).count();
            ensure!(
                loose == 0 && open * 100 <= edges.len(),
                "{changes}, LOD {lod} {x},{z}: {open} and {loose} open"
            );
        }
    }
    Ok(format!("{inside} edges, all with a triangle on each side"))
}

// Loading

#[derive(Default)]
struct Meshes {
    /// Checksum, and the area from above of all and of water, which has ground under it.
    kept: HashMap<Key, (u64, [f64; 2])>,
    twice: bool,
}

impl Sink for Meshes {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let seas = &mesh.patches[mesh.patches.len() - mesh.seas..];
        let areas = [upward(mesh.outside()), upward(seas.iter())];
        let new = (mesh.checksum(), areas);
        self.twice |= self.kept.insert(key, new).is_some();
    }
    fn remove(&mut self, key: Key) {
        self.kept.remove(&key);
    }
}

fn eye(world: &World, x: f64, z: f64, above: f64) -> DVec3 {
    DVec3::new(
        x,
        world.land.terrain.floor(x, 1e7, z).max(SEA_METRES) + above,
        z,
    )
}

/// The drawn chunks fill the world once, without gaps or overlaps.
fn covers(world: &World) -> Result<(), String> {
    let volume: u128 = world
        .stream
        .drawn
        .iter()
        .map(|k| 1u128 << (3 * (DEPTH - k.0)))
        .sum();
    equal!(volume, 1u128 << (3 * DEPTH));
    let mut random = Random::default();
    for _ in 0..50 {
        let p = [0; 3].map(|_| random.below(1 << DEPTH));
        let holds = |k: &&Key| p.map(|v| v >> (DEPTH - k.0)) == k.1;
        equal!(world.stream.drawn.iter().filter(holds).count(), 1);
    }
    Ok(())
}

pub fn complete_view() -> Outcome {
    let (mut world, mut meshes) = (World::new(&world("size=1")), Meshes::default());
    let eye = eye(&world, 2_100_000.0, 2_100_000.0, 8.0);
    world.update(eye, 32.0, f64::INFINITY, &mut meshes);
    covers(&world)?;
    ensure!(world.stream.stats.pending == 0 && !meshes.twice);
    let shown: Vec<_> = world
        .stream
        .drawn
        .iter()
        .filter_map(|k| Some((*k, meshes.kept.get(k)?.1)))
        .collect();
    // Together they show the whole world from above, most of the water with its ground.
    let [area, water] = [0, 1].map(|i| {
        let areas = shown.iter().map(|(k, a)| a[i] / 4f64.powi(k.0.into()));
        areas.sum::<f64>()
    });
    ensure!(
        area > 0.99 && area - water < 1.01,
        "{area} of the world, {water} of it water"
    );
    ensure!(shown.iter().any(|(k, _)| k.0 == 19));
    for (key, _) in shown.iter().filter(|(k, _)| k.0 < 19) {
        let (near, size) = distance(WORLD_METRES, *key, eye);
        ensure!(near >= size, "{key:?} is too coarse");
    }
    // What is solid does not depend on how it is drawn.
    let mut random = Random::default();
    for _ in 0..300 {
        let [x, z] = [0, 2].map(|a| eye[a] + random.below(2000) as f64 / 100.0 - 10.0);
        let height = world.land.terrain.height(x, z, 0.25).max(SEA_METRES);
        for (off, solid) in [(-1.0, true), (1.0, false)] {
            let place = [x, height + off, z].map(|v| (v * METRE as f64) as u64);
            let node = world.land.ground.tree.get(
                world.land.root(),
                &Address::from_grid(place, DEPTH).unwrap(),
            );
            equal!(world.land.ground.tree.material(node).is_some(), solid);
        }
    }
    Ok(format!(
        "{} chunks with surface show {area:.4} of the world from above",
        shown.len()
    ))
}

pub fn streaming() -> Outcome {
    let new = || (World::new(&world("size=1")), Meshes::default());
    let ((mut a, mut parts), (mut b, mut whole)) = (new(), new());
    let eye = eye(&a, 1_900_000.0, 2_300_000.0, 100.0);
    let mut updates = 0;
    while updates == 0 || a.stream.stats.pending > 0 {
        a.update(eye, 32.0, 3.0, &mut parts);
        covers(&a)?;
        updates += 1;
    }
    b.update(eye, 32.0, f64::INFINITY, &mut whole);
    ensure!(updates > 3 && a.stream.drawn == b.stream.drawn && !parts.twice);
    ensure!(
        b.stream
            .drawn
            .iter()
            .all(|k| parts.kept.get(k) == whole.kept.get(k))
    );
    Ok("a whole world at each step, and the same in the end".into())
}

pub fn leaving() -> Outcome {
    let (mut world, mut meshes) = (World::new(&world("size=1")), Meshes::default());
    let mut visit = |x: f64, z: f64| {
        let eye = eye(&world, x, z, 50.0);
        world.update(eye, 32.0, f64::INFINITY, &mut meshes);
        let (mut seen, mut open) = (HashSet::new(), vec![world.land.root()]);
        while let Some(link) = open.pop() {
            if seen.insert(link.index()) {
                open.extend(world.land.ground.tree.children(link).into_iter().flatten());
            }
        }
        (
            [world.stream.stats.chunks, meshes.kept.len()],
            seen.len(),
            world.land.ground.tree.len(),
        )
    };
    let first = visit(2_100_000.0, 2_100_000.0);
    let mut trip = || {
        for i in 1..4 {
            visit(2_100_000.0 - i as f64 * 60_000.0, 1_900_000.0);
        }
        visit(2_100_000.0, 2_100_000.0)
    };
    let (once, twice) = (trip(), trip());
    // Cells split on the way to other chunks may remain, but do not pile up.
    ensure!(once.0 == first.0 && twice.0 == first.0);
    ensure!(twice.1 == once.1, "{} cells, then {}", once.1, twice.1);
    // Nodes no longer used are dropped before they are many more than the rest.
    ensure!(twice.2 < 200_000 + 3 * twice.1, "{twice:?}");
    world.clear(&mut meshes);
    ensure!(meshes.kept.is_empty());
    Ok(format!(
        "{} chunks before a trip of 600 km, after it, and after another",
        first.0[0]
    ))
}

pub fn subdivisions() -> Outcome {
    let mut chunks = 0;
    for (count, size) in [(0, 1.0), (1, 0.5), (2, 0.25), (3, 0.125)] {
        let mut world = World::new(&world(&format!("size=1 subdivisions={count}")));
        let eye = eye(&world, 2_100_000.0, 2_100_000.0, 2.0);
        world.update(eye, 32.0, f64::INFINITY, &mut Meshes::default());
        ensure!(world.finest_drawn() == size && world.stream.stats.chunks > chunks);
        chunks = world.stream.stats.chunks;
    }
    Ok("cells down to 1, 1/2, 1/4 and 1/8 m".into())
}

// Plants

/// Of the area around a forest: one chunk column of `side` metres, or as many smaller
/// ones, `1 << split` on a side.
fn plants(changes: &str, side: u32, split: u32) -> Result<Vec<([i32; 2], f32)>, String> {
    let terrain = terrain(&format!("size=1 {changes}"));
    let lod = (22 - side.trailing_zeros() + split) as u8;
    let (n, size) = (1 << split, (side >> split) as f32);
    let mut found = Vec::new();
    for i in 0..n * n {
        let [x, z] = [2_193_000 / side * n + i % n, 2_152_000 / side * n + i / n];
        let column = Column::new(&terrain, lod, x, z);
        let (lo, hi) = column.range();
        for plant in &column.plants {
            let [px, height, pz] = plant.instance.position;
            let height = (height * METRE as f32) as i32 + SEA;
            ensure!((0.0..size).contains(&px) && (0.0..size).contains(&pz));
            ensure!(height >= lo - column.step && height <= hi + column.step);
            let place = [px + (i % n) as f32 * size, pz + (i / n) as f32 * size];
            found.push((
                place.map(|v| (v * 4.0).round() as i32),
                plant.instance.width,
            ));
        }
    }
    Ok(found)
}

pub fn plants_stay() -> Outcome {
    let near: HashSet<_> = plants("", 256, 3)?.into_iter().map(|p| p.0).collect();
    let far = plants("", 256, 0)?;
    let kept = far.iter().filter(|p| near.contains(&p.0)).count();
    // Slopes and heights differ a little, so a few may not grow in both.
    ensure!(
        far.len() > 300 && kept * 20 > far.len() * 19,
        "{kept} of {}",
        far.len()
    );
    // The smallest chunks are smaller than a tree's tile, and share its tree.
    let small = "subdivisions=3 bushes=0 grass=0";
    let [a, b] = [plants(small, 128, 4)?.len(), plants(small, 128, 5)?.len()];
    ensure!(a > 60 && a.abs_diff(b) * 20 <= a, "{a} and {b}");
    Ok(format!(
        "{kept} of {} plants seen from afar are there up close",
        far.len()
    ))
}

/// Trees as cells in a jungle: chunks see the same ones at their edges, and coarse cells
/// keep about as much of them as fine ones.
pub fn tree_cells() -> Outcome {
    let terrain = terrain("size=1 bushes=0");
    let mut forest = Forest::new(&Forms::default());
    let place = [2_193_000, 2_152_000];
    let (mut edge, mut said) = (0, Vec::new());
    for levels in [1, 2, 4] {
        // Cells of a quarter of a metre, half a metre and 2 m.
        let size = 4u32 << levels;
        let lod = 22 - size.trailing_zeros() as u8;
        let mut column = |x: u32, z: u32| {
            let mut column = Column::new(&terrain, lod, x, z);
            column.grow(&mut forest, &terrain, lod);
            column
        };
        let [x, z] = place.map(|p| p / size);
        let columns = [column(x, z), column(x + 1, z)];
        let step = columns[0].step;
        let first = columns[0].range().0.div_euclid(32 * step);
        let chunk = |c: &Column, y: i32| c.wood((first + y) * 32 * step, true);
        let same = |a: &Option<Wood>, at: [i32; 3], b: &Option<Wood>, to: [i32; 3]| {
            let [a, b] = [(a, at), (b, to)].map(|(w, at)| {
                let w = w.as_ref()?;
                w.at(at).map(|cell| (cell, w.color(at)))
            });
            (a == b, a.is_some())
        };
        for y in 0..3 {
            let [here, beside] = [0, 1].map(|i| chunk(&columns[i], y));
            let above = chunk(&columns[0], y + 1);
            for n in 0..32 * 32 * 2 {
                let [i, a, b] = [n % 2 - 1, n / 2 % 32, n / 64];
                let across = same(&here, [32 + i, a, b], &beside, [i, a, b]);
                let up = same(&here, [a, 32 + i, b], &above, [a, i, b]);
                ensure!(across.0 && up.0, "{size} m: they differ at {i}, {a}, {b}");
                edge += (across.1 || up.1) as usize;
            }
        }
    }
    // The volume over 256 m of jungle.
    for lod in [16u8, 15, 14] {
        let n = 1u32 << (lod - 14);
        let size = 256 / n;
        let mut volume = 0.0;
        for i in 0..n * n {
            let [x, z] = [place[0] / 256 * n + i % n, place[1] / 256 * n + i / n];
            let mut column = Column::new(&terrain, lod, x, z);
            column.grow(&mut forest, &terrain, lod);
            let (step, (low, high)) = (column.step, column.range());
            let chunks = low.div_euclid(32 * step)..=(high + 60 * METRE).div_euclid(32 * step);
            for wood in chunks.filter_map(|y| column.wood(y * 32 * step, true)) {
                let cells = (0..32 * 32 * 32).map(|n| [n % 32, n / 32 % 32, n / 1024]);
                let eighths = cells.filter_map(|c| wood.at(c)).map(|c| c.0.count_ones());
                let cell = (size as f64 / 32.0).powi(3);
                volume += eighths.sum::<u32>() as f64 / 8.0 * cell;
            }
        }
        said.push(volume);
    }
    let ratios = [said[1] / said[0], said[2] / said[0]];
    ensure!(edge > 500, "only {edge} cells at edges");
    ensure!(
        ratios.iter().all(|r| (0.6..1.8).contains(r)),
        "volumes {said:?}"
    );
    Ok(format!(
        "{edge} cells at edges agree; cells of 4 and 8 m hold {:.2} and {:.2} times the volume of those of 2 m",
        ratios[0], ratios[1]
    ))
}

pub fn plant_settings() -> Outcome {
    let trees = |set: &str| plants(&format!("bushes=0 grass=0 {set}"), 512, 2);
    let usual = trees("")?;
    ensure!(usual.len() > 500 && trees("trees=0")?.is_empty());
    let mut counts = vec![usual.len()];
    for density in [0.5, 2.0, 4.0] {
        let count = trees(&format!("trees={density}"))?.len();
        let ratio = count as f64 / usual.len() as f64;
        ensure!((ratio / density - 1.0).abs() < 0.15, "{density}: {ratio}");
        counts.push(count);
    }
    let widest = |trees: &[([i32; 2], f32)]| trees.iter().fold(0.0, |w: f32, t| w.max(t.1));
    let ratio = widest(&trees("tree-size=2")?) / widest(&usual);
    ensure!((ratio - 2.0).abs() < 1e-3, "{ratio}");
    Ok(format!("density 1, 1/2, 2 and 4 give {counts:?} trees"))
}
