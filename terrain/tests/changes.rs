//! What is dug into the land and heaped up on it, in what is drawn and in what is solid.

use std::collections::HashMap;

use glam::DVec3;
use lohko_render::{
    chunk::Mesher,
    mesh::Mesh,
    stream::{Key, Sink, Source, Stream, lod_size},
};
use lohko_terrain::{
    changes::{Change, Changes},
    landscape::START,
    materials::{SAND, STONE},
    params::{Param, Params},
    terrain::{CHUNK_CELLS, METRE, SEA, WORLD_METRES, cell_size},
    world::{Changed, Land},
};

/// Boxes in finest cells. The last one that has a cell counts.
#[derive(Default)]
struct Boxes(Vec<([i32; 3], [i32; 3], Change)>);

impl Changes for Boxes {
    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        let touches = |(a, b, _): &&([i32; 3], [i32; 3], Change)| {
            (0..3).all(|i| a[i] < low[i] + size && b[i] > low[i])
        };
        self.0.iter().any(|b| touches(&b))
    }

    fn at(&self, low: [i32; 3], size: i32) -> Option<Change> {
        let at = low.map(|v| v + size / 2);
        let has = |a: &[i32; 3], b: &[i32; 3]| (0..3).all(|i| (a[i]..b[i]).contains(&at[i]));
        let found = self.0.iter().rev().find(|(a, b, _)| has(a, b));
        found.map(|(_, _, change)| *change)
    }
}

fn land() -> Land {
    let mut params = Params::default();
    params.set(Param::Subdivisions, 3.0);
    Land::new(&params, None)
}

/// Where the ground ends above a place near the start, in finest cells.
fn top(land: &mut Land, [x, z]: [i32; 2]) -> i32 {
    let mut y = SEA + 4000 * METRE;
    let mut step = 1024;
    while step > 0 {
        while land.holds([x, y - step, z]).is_none() {
            y -= step;
        }
        step /= 2;
    }
    y
}

/// All heights where a line straight down meets the surface of the finest chunks, in finest cells.
fn heights(land: &mut Land, changes: &Boxes, [x, z]: [f64; 2], from: i32, to: i32) -> Vec<f64> {
    let lod = land.finest();
    let wide = cell_size(lod);
    let mut all = Vec::new();
    for y in from.div_euclid(wide)..=to.div_euclid(wide) {
        let key = [x as i32 / wide, y, z as i32 / wide].map(|v| v as u32);
        let Some(mesh) = land.near((lod, key), false, Some(changes)) else {
            continue;
        };
        let low = key.map(|v| f64::from(v) * f64::from(wide));
        let at = [x - low[0], z - low[2]].map(|v| v / f64::from(wide));
        for t in mesh.surface().iter().flat_map(|p| p.triangles()) {
            let [a, b, c] = t.map(|p| p.map(f64::from));
            let side = |p: [f64; 3], q: [f64; 3]| {
                (q[0] - p[0]) * (at[1] - p[2]) - (q[2] - p[2]) * (at[0] - p[0])
            };
            let (u, v, w) = (side(b, c), side(c, a), side(a, b));
            let whole = u + v + w;
            if whole.abs() > 1e-12 && [u, v, w].iter().all(|s| s / whole >= 0.0) {
                let high = (u * a[1] + v * b[1] + w * c[1]) / whole;
                all.push(low[1] + high * f64::from(wide));
            }
        }
    }
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    all
}

fn same(a: &Option<Mesh>, b: &Option<Mesh>) -> bool {
    let points = |m: &Option<Mesh>| -> Vec<[[u32; 3]; 3]> {
        let all = m.iter().flat_map(|m| m.surface());
        let all = all.flat_map(|p| p.triangles());
        all.map(|t| t.map(|p| p.map(f32::to_bits))).collect()
    };
    points(a) == points(b)
}

/// A dry place, in finest cells.
fn place() -> [i32; 2] {
    START.map(|v| v as i32 * METRE + 3)
}

#[test]
fn land_that_nobody_has_touched_stays_as_it_is() {
    let mut land = land();
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let (lod, wide) = (land.finest(), cell_size(land.finest()));
    // Something far away was dug.
    let far = Boxes(vec![([0; 3], [8; 3], Change::Air)]);
    for by in -1..=1 {
        let key = [x / wide, y / wide + by, z / wide].map(|v| v as u32);
        let before = land.near((lod, key), false, None);
        let after = land.near((lod, key), false, Some(&far));
        assert!(same(&before, &after));
    }
}

#[test]
fn a_hole_has_a_floor_and_a_heap_a_top() {
    let mut land = land();
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let middle = [x, z].map(|v| f64::from(v) + 0.45);
    let whole = heights(&mut land, &Boxes::default(), middle, y - 64, y + 64);
    assert_eq!(whole.len(), 1, "{whole:?}");
    assert!((whole[0] - f64::from(y)).abs() <= 1.5, "{whole:?} not {y}");

    // 2 m wide and 2 m deep, and across the edges of chunks.
    let hole = ([x - 8, y - 16, z - 8], [x + 8, y + 8, z + 8], Change::Air);
    let dug = Boxes(vec![hole]);
    let found = heights(&mut land, &dug, middle, y - 64, y + 64);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0] - f64::from(y - 16)).abs() < 0.6, "{found:?}");

    // A tunnel leaves what is above it.
    let tunnel = (
        [x - 40, y - 30, z - 4],
        [x + 40, y - 20, z + 4],
        Change::Air,
    );
    let found = heights(&mut land, &Boxes(vec![tunnel]), middle, y - 64, y + 64);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!((found[0] - f64::from(y - 30)).abs() < 0.6, "{found:?}");
    assert!((found[1] - f64::from(y - 20)).abs() < 0.6, "{found:?}");

    let heap = (
        [x - 8, y - 4, z - 8],
        [x + 8, y + 16, z + 8],
        Change::Of(SAND),
    );
    let found = heights(&mut land, &Boxes(vec![heap]), middle, y - 64, y + 64);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0] - f64::from(y + 16)).abs() < 0.6, "{found:?}");

    // What others draw is no part of the land, and the ground goes on up to it.
    let block = ([x - 8, y - 16, z - 8], [x + 8, y, z + 8], Change::Taken);
    let found = heights(&mut land, &Boxes(vec![block]), middle, y - 64, y + 64);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0] - f64::from(y - 16)).abs() < 0.01, "{found:?}");
}

#[test]
fn a_room_has_no_ground_in_its_corners() {
    let mut land = land();
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let (low, high) = ([x - 16, y + 64, z - 16], [x + 16, y + 96, z + 16]);
    let room = (low.map(|v| v + 4), high.map(|v| v - 4), Change::Air);
    let walls = (low, high, Change::Taken);
    // The last one that has a cell tells what is there.
    let rooms = Boxes(vec![walls, room]);
    for [a, b] in [[-12, -12], [11, -12], [11, 11]] {
        let corner = [x + a, z + b].map(|v| f64::from(v) + 0.4);
        let found = heights(&mut land, &rooms, corner, y + 60, y + 100);
        assert_eq!(found, [], "{corner:?}");
    }
}

#[test]
fn what_is_dug_is_seen_from_far_away_too() {
    let mut land = land();
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let pit = (
        [x - 256, y - 256, z - 256],
        [x + 256, y + 512, z + 256],
        Change::Air,
    );
    let dug = Boxes(vec![pit]);
    let mut mesher = Mesher::default();
    for lod in (land.finest() - 3..=land.finest()).rev() {
        let wide = cell_size(lod);
        let key = [x / wide, (y - 256) / wide, z / wide].map(|v| v as u32);
        let mut path = Vec::new();
        for up in (0..=lod).rev() {
            path.push((lod - up, key.map(|v| v >> up)));
        }
        let mut last = None;
        for key in path {
            let mut source = Changed {
                land: &mut land,
                changes: &dug,
            };
            last = source.load(key, &mut mesher).mesh;
        }
        let mesh = last.expect("the floor of the pit is there");
        let floor = f64::from(y - 256) / f64::from(wide) - f64::from(key[1]);
        let at = [x, z].map(|v| f64::from(v.rem_euclid(wide)) / f64::from(wide));
        let near = |p: &[f32; 3]| {
            let away = (f64::from(p[0]) - at[0])
                .abs()
                .max((f64::from(p[2]) - at[1]).abs());
            away < 3.0 / CHUNK_CELLS as f64
        };
        let points = mesh.surface().iter().flat_map(|p| p.triangles()).flatten();
        let points: Vec<f64> = points.filter(near).map(|p| p[1].into()).collect();
        assert!(!points.is_empty(), "nothing is there at {lod}");
        for high in points {
            let cells = (high - floor).abs() * CHUNK_CELLS as f64;
            assert!(cells <= 1.01, "{cells} cells beside the floor at {lod}");
        }
    }
}

#[test]
fn chunks_beside_each_other_agree_about_a_hole() {
    let mut land = land();
    let [x, z] = place();
    let (lod, wide) = (land.finest(), cell_size(land.finest()));
    // Right at the edge of a chunk.
    let edge = x / wide * wide;
    let y = top(&mut land, [edge, z]);
    let hole = (
        [edge - 6, y - 12, z - 6],
        [edge + 6, y + 8, z + 6],
        Change::Air,
    );
    let stone = (
        [edge - 6, y - 12, z - 6],
        [edge + 2, y - 8, z + 6],
        Change::Of(STONE),
    );
    let dug = Boxes(vec![hole, stone]);
    let mut on_edge = |side: i32| {
        let mut all = std::collections::BTreeSet::new();
        for by in -1..=0 {
            let key = [edge / wide - 1 + side, (y - 4) / wide + by, z / wide];
            let Some(mesh) = land.near((lod, key.map(|v| v as u32)), false, Some(&dug)) else {
                continue;
            };
            let wanted = if side == 0 { 1.0 } else { 0.0 };
            for p in mesh.surface().iter().flat_map(|p| p.triangles()).flatten() {
                if p[0] == wanted {
                    let at = |v: f32| (f64::from(v) * 4096.0).round() as i64;
                    all.insert([at(p[1] + (key[1] - y / wide) as f32), at(p[2])]);
                }
            }
        }
        all
    };
    let (left, right) = (on_edge(0), on_edge(1));
    assert!(left.len() >= 8, "{}", left.len());
    let odd = left.symmetric_difference(&right).count();
    // Flat pieces may have a corner more on one side.
    assert!(odd * 4 <= left.len(), "{odd} of {}", left.len());
}

#[test]
fn the_sea_fills_what_is_dug_in_it() {
    let mut params = Params::default();
    params.set(Param::Subdivisions, 1.0);
    params.set(Param::Seed, 7.0);
    let mut land = Land::new(&params, None);
    let [x, z] = START.map(|v| v as i32 * METRE);
    let wide = cell_size(land.finest());
    let key = [x / wide, (SEA - 1) / wide, z / wide].map(|v| v as u32);
    let key = (land.finest(), key);
    let changes = Boxes(vec![(
        [x, SEA - 5 * METRE, z],
        [x + 3 * METRE, SEA + METRE, z + 3 * METRE],
        Change::Air,
    )]);
    let mesher = &mut Mesher::default();
    let calm = land.load(key, mesher).mesh;
    assert!(calm.as_ref().is_some_and(|m| !m.patches.is_empty()));
    let changes = &changes;
    let mut changed = Changed {
        land: &mut land,
        changes,
    };
    assert!(same(&calm, &changed.load(key, mesher).mesh));
}

/// The corners of each chunk that is there.
#[derive(Default)]
struct Kept(HashMap<Key, Vec<[f32; 3]>>);

impl Sink for Kept {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let patches = mesh.surface().iter();
        let all = patches.flat_map(|p| p.triangles()).flatten();
        self.0.insert(key, all.collect());
    }

    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

#[test]
fn many_small_holes_are_seen_from_far_away_as_one() {
    let mut params = Params::default();
    params.set(Param::Subdivisions, 0.0);
    let mut land = Land::new(&params, None);
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let metres = |v: [i32; 3]| DVec3::from(v.map(f64::from)) / f64::from(METRE);
    let near = metres([x, y + 2 * METRE, z]);
    let far = near + DVec3::Y * 6000.0;
    let (mut stream, mut seen) = (Stream::new(WORLD_METRES), Kept::default());
    stream.update(&mut land, near, 32.0, None, None, &mut seen);

    let wide = 80 * METRE;
    let from = [x - wide, y - wide, z - wide];
    let hole = Boxes(vec![(from, [x + wide, y + wide, z + wide], Change::Air)]);
    let step = 4 * METRE;
    for i in 0..40 * 40 * 40 {
        let by = [i % 40, i / 40 % 40, i / 1600];
        let low: [i32; 3] = std::array::from_fn(|a| from[a] + by[a] * step);
        stream.again(metres(low), metres(low.map(|v| v + step)));
    }
    let mut land = Changed {
        land: &mut land,
        changes: &hole,
    };
    stream.update(&mut land, near, 32.0, None, None, &mut seen);
    stream.update(&mut land, far, 32.0, None, None, &mut seen);
    let (mut other, mut new) = (Stream::new(WORLD_METRES), Kept::default());
    other.update(&mut land, far, 32.0, None, None, &mut new);
    assert_eq!(stream.drawn, other.drawn);
    for key in &stream.drawn {
        assert!(seen.0.get(key) == new.0.get(key), "{key:?}");
    }
}

#[test]
fn what_is_in_sight_comes_first() {
    let mut params = Params::default();
    params.set(Param::Subdivisions, 0.0);
    let mut land = Land::new(&params, None);
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let eye = DVec3::from([x, y + 2 * METRE, z].map(f64::from)) / f64::from(METRE);
    // Only what is on one side.
    let sees = |middle: DVec3, reach: f64| middle.x + reach > eye.x;
    let (mut stream, mut seen) = (Stream::new(WORLD_METRES), Kept::default());
    let late = |in_sight: bool| !in_sight;
    stream.update(&mut land, eye, 32.0, Some(&sees), Some(&late), &mut seen);
    let there = stream.drawn.clone();
    assert!(stream.stats.pending > 0);
    stream.update(&mut land, eye, 32.0, Some(&sees), None, &mut seen);
    assert_eq!(stream.stats.pending, 0);
    let in_sight = |key: &&Key| {
        let size = lod_size(WORLD_METRES, key.0);
        // The one that is cut into it and those beside it are there together.
        f64::from(key.1[0] & !1) * size > eye.x
    };
    let all: Vec<_> = stream.drawn.iter().filter(in_sight).collect();
    assert!(all.len() > 100 && all.iter().all(|key| there.contains(key)));
    // The rest is as if one had waited for all of it.
    let (mut other, mut new) = (Stream::new(WORLD_METRES), Kept::default());
    other.update(&mut land, eye, 32.0, None, None, &mut new);
    assert_eq!(stream.drawn, other.drawn);
}

#[test]
fn one_can_dig_at_every_edge_of_a_chunk() {
    let mut land = land();
    let [x, z] = place();
    let y = top(&mut land, [x, z]);
    let lod = land.finest();
    let wide = cell_size(lod);
    let corner = [x, y, z].map(|v| v.div_euclid(wide) * wide);
    // Holes of all sizes in and beside the cells around the chunk.
    for i in 0..13 * 13 {
        let (a, b) = (i % 13 - 6, i / 13 - 6);
        for far in [0, wide] {
            let low = [corner[0] + far + a, y - 9, corner[2] + far + b];
            let high = [low[0] + 1 + i % 5, y + 1 + i % 3, low[2] + 1 + i % 4];
            let hole = Boxes(vec![(low, high, Change::Air)]);
            for up in -1..=1 {
                let key = [corner[0], corner[1] + up * wide, corner[2]];
                let key = key.map(|v| (v / wide) as u32);
                land.near((lod, key), false, Some(&hole));
            }
        }
    }
}

#[test]
fn snow_around_a_tunnel_stays_within_five_centimetres_of_the_floor() {
    use lohko_terrain::materials::{ASPHALT, SNOW, WOOD};

    for subdivisions in 0..=3 {
        let mut params = Params::default();
        params.set(Param::Subdivisions, subdivisions.into());
        let mut land = Land::new(&params, None);
        let lod = land.finest();
        let wide = cell_size(lod);
        let step = wide / CHUNK_CELLS as i32;
        let [x, z] = place();
        let y = top(&mut land, [x, z]);
        let key = [x, y + wide, z].map(|v| (v / wide) as u32);
        let at = |cell: [i32; 3]| [0, 1, 2].map(|a| key[a] as i32 * wide + cell[a] * step);
        let changes = Boxes(vec![
            (at([4, 5, 4]), at([28, 20, 28]), Change::Of(SNOW)),
            (at([10, 7, 3]), at([18, 16, 29]), Change::Air),
            (at([10, 5, 3]), at([18, 7, 29]), Change::Of(ASPHALT)),
            (at([4, 5, 4]), at([7, 20, 28]), Change::Taken),
            (at([22, 5, 4]), at([28, 21, 10]), Change::Of(WOOD)),
        ]);
        let key = (lod, key);
        let floor = land.near(key, false, Some(&changes)).unwrap();
        let mesh = Changed {
            land: &mut land,
            changes: &changes,
        }
        .load(key, &mut Mesher::default())
        .mesh
        .unwrap();
        assert_eq!(floor.surface().len(), mesh.surface().len());
        let mut far = 0.0f64;
        for (old, new) in floor.surface().iter().zip(mesh.surface()) {
            let points = |patch: &lohko_render::patch::Patch| {
                patch
                    .triangles()
                    .into_iter()
                    .flatten()
                    .map(|p| DVec3::from(p.map(f64::from)))
            };
            for (a, b) in points(old).zip(points(new)) {
                far = far.max(a.distance(b) * f64::from(wide) / f64::from(METRE));
            }
        }
        assert!(far > 0.0 && far <= 0.05, "{subdivisions}: {far} m");
    }
}
