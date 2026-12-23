use std::collections::{HashMap, HashSet};

use atom::Octree;
use atom_demo::{
    chunk::{Mesher, Outside},
    landscape::{START, Terrain},
    mesh::Mesh,
    params::{BANDS, BAR_TOP, Params},
    patch::Patch,
    scene::{ICE, WATER},
    terrain::{Column, DEPTH, Ground, METRE, SEA, SEA_METRES, cell_size},
    world::{Key, Sink, World, distance},
};
use glam::{DVec3, Vec3};

#[derive(Default)]
struct Meshes(HashMap<Key, (u64, f64)>);

fn triangles(patches: &[Patch]) -> impl Iterator<Item = [DVec3; 3]> {
    patches
        .iter()
        .flat_map(|p| p.triangles())
        .map(|t| t.map(|p| Vec3::from_array(p).as_dvec3()))
}

/// Area seen from above less that seen from below, where the root has 1.
fn upward(patches: &[Patch]) -> f64 {
    triangles(patches)
        .map(|[a, b, c]| (b - a).cross(c - a).y / 2.0)
        .sum()
}

impl Sink for Meshes {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        assert!(
            self.0
                .insert(key, (mesh.checksum(), upward(&mesh.patches)))
                .is_none(),
            "{key:?} loaded twice"
        );
    }
    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

fn random() -> impl FnMut(u32) -> u32 {
    let mut state = 0x2545_F491u32;
    move |below| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    }
}

fn eye(world: &World, x: f64, z: f64, above: f64) -> DVec3 {
    DVec3::new(
        x,
        world.terrain.height(x, z, 1.0).max(SEA_METRES) + above,
        z,
    )
}

/// The drawn chunks fill the world once, without gaps or overlaps.
fn assert_covers(world: &World) {
    let volume: u128 = world
        .drawn
        .iter()
        .map(|&(lod, _)| 1u128 << (3 * (DEPTH - lod)))
        .sum();
    assert_eq!(volume, 1u128 << (3 * DEPTH));
    let mut random = random();
    for _ in 0..200 {
        let p = [random(1 << DEPTH), random(1 << DEPTH), random(1 << DEPTH)];
        let hits = world
            .drawn
            .iter()
            .filter(|(lod, c)| p.map(|v| v >> (DEPTH - lod)) == *c)
            .count();
        assert_eq!(hits, 1);
    }
}

/// A chunk that will not split must not hide surface found at finer LODs.
#[test]
fn coarse_ranges_bound_the_finest_surface() {
    let terrain = Terrain::new(&Params::default());
    let mut random = random();
    for _ in 0..400 {
        let lod = random(20) as u8;
        let size = cell_size(lod);
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        for _ in 0..50 {
            let at = |c: u32, r: u32| (c as i32 * size + r as i32) as f64 / METRE as f64;
            let fine = terrain.height(at(x, random(size as u32)), at(z, random(size as u32)), 1.0);
            let fine = ((fine * METRE as f64) as i32).max(SEA);
            assert!(
                column.may_split(fine, 1),
                "LOD {lod} {x},{z}: {fine} outside {:?}",
                column.range()
            );
        }
    }
}

#[test]
fn complete_view_is_fine_near_and_coarse_far() {
    let mut world = World::new(&Params::wide());
    let mut meshes = Meshes::default();
    let eye = eye(&world, 2_100_000.0, 2_100_000.0, 8.0);
    world.update(eye, 48.0, f64::INFINITY, &mut meshes);
    assert_eq!(world.stats.pending, 0);
    assert_covers(&world);
    // Together, chunks of all LODs show the whole world from above. Tops of
    // chunks repeat where the surface is just above them, out of sight.
    let area = |key: &Key| {
        meshes
            .0
            .get(key)
            .map_or(0.0, |m| m.1 / 4f64.powi(key.0.into()))
    };
    let area: f64 = world.drawn.iter().map(area).sum();
    assert!(
        (0.99..2.0).contains(&area),
        "{area} of the world is covered"
    );
    assert!(
        world
            .drawn
            .iter()
            .any(|k| k.0 == 19 && meshes.0.contains_key(k))
    );
    for &key in world
        .drawn
        .iter()
        .filter(|k| k.0 < 19 && meshes.0.contains_key(k))
    {
        let (near, size) = distance(key, eye);
        assert!(near >= 1.5 * size, "{key:?} is too coarse");
    }
}

/// Every update shows a whole world, however little it may load.
#[test]
fn streaming_never_leaves_holes_and_ends_complete() {
    let mut world = World::new(&Params::wide());
    let mut meshes = Meshes::default();
    let eye = eye(&world, 1_900_000.0, 2_300_000.0, 100.0);
    let mut updates = 0;
    loop {
        world.update(eye, 40.0, 0.0, &mut meshes);
        updates += 1;
        assert_covers(&world);
        if world.stats.pending == 0 {
            break;
        }
        world.update(eye, 40.0, 3.0, &mut meshes);
    }
    assert!(updates > 3);

    let mut whole = World::new(&Params::wide());
    let mut expected = Meshes::default();
    whole.update(eye, 40.0, f64::INFINITY, &mut expected);
    assert_eq!(world.drawn, whole.drawn);
    for key in &whole.drawn {
        assert_eq!(meshes.0.get(key), expected.0.get(key), "{key:?}");
    }
}

/// Distinct nodes that the world uses.
fn nodes(world: &World) -> usize {
    let (mut seen, mut open) = (HashSet::new(), vec![world.root()]);
    while let Some(link) = open.pop() {
        if seen.insert(link.index()) {
            open.extend(world.ground.tree.children(link).into_iter().flatten());
        }
    }
    seen.len()
}

#[test]
fn leaving_frees_chunks_and_cells() {
    let mut world = World::new(&Params::wide());
    let mut meshes = Meshes::default();
    let mut visit = |world: &mut World, x: f64, z: f64| {
        let eye = eye(world, x, z, 50.0);
        world.update(eye, 40.0, f64::INFINITY, &mut meshes);
        (world.stats.chunks, nodes(world), meshes.0.len())
    };
    let first = visit(&mut world, 2_100_000.0, 2_100_000.0);
    for i in 1..6 {
        visit(&mut world, 2_100_000.0 - i as f64 * 60_000.0, 1_900_000.0);
    }
    let back = visit(&mut world, 2_100_000.0, 2_100_000.0);
    assert_eq!(back.0, first.0);
    assert_eq!(back.2, first.2);
    // Cells split on the way to other chunks may remain.
    assert!(back.1 < first.1 * 11 / 10, "{first:?} {back:?}");
    // Nodes no longer used are dropped before they are many more than the rest.
    let stored = world.ground.tree.len();
    assert!(stored < 200_000 + 3 * back.1, "{stored} for {}", back.1);
}

/// Surface alone, or with walls and lids.
struct Seams<'a>(&'a Column, bool);

impl Outside for Seams<'_> {
    fn color(&self, [x, z]: [i32; 2], material: u16) -> [u8; 3] {
        self.0.color(x, z, material)
    }
    fn lid(&self, _: [i32; 2]) -> bool {
        self.1
    }
    fn walls(&self) -> i32 {
        self.0.walls
    }
}

fn chunk(
    ground: &mut Ground,
    mesher: &mut Mesher,
    column: &Column,
    bottom: i32,
    lids: bool,
) -> Vec<Patch> {
    let node = column.build(ground, bottom);
    mesher.clear();
    mesher.put(&ground.tree, node, [0; 3], 32);
    column.margin(ground, bottom, mesher);
    mesher.build(&ground.tree, &Seams(column, lids))
}

/// LOD and place of random columns, and the bottoms of their chunks with surface.
fn columns(
    terrain: &Terrain,
    count: usize,
    mut visit: impl FnMut(u8, [u32; 2], &Column, Vec<i32>),
) {
    let mut random = random();
    for _ in 0..count {
        let lod = 6 + random(14) as u8;
        let place = [random((1 << lod) - 1), random((1 << lod) - 1)];
        let column = Column::new(terrain, lod, place[0], place[1]);
        let size = cell_size(lod);
        let (lo, hi) = column.range();
        // A cell's surface may end up a cell from it.
        let [lo, hi] = [lo - column.step, hi + column.step].map(|v| v.div_euclid(size));
        let bottoms = (lo..=hi).map(|y| y * size).collect();
        visit(lod, place, &column, bottoms);
    }
}

/// Chunks on top of each other show their column exactly once from above, and
/// the surface is where the generator has it.
#[test]
fn surface_covers_each_column_once() {
    let terrain = Terrain::new(&Params::wide());
    let (mut ground, mut mesher) = (Ground::default(), Mesher::default());
    let (mut sloped, mut count) = (0, 0);
    columns(&terrain, 150, |lod, place, column, bottoms| {
        let mut area = 0.0;
        for bottom in bottoms {
            let mut patches = chunk(&mut ground, &mut mesher, column, bottom, false);
            patches.retain(|p| !p.is_wall());
            area += upward(&patches);
            for t in triangles(&patches) {
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                count += 1;
                sloped += (n.y > 0.1 && n.y < 0.999) as usize;
                for p in t {
                    // Above the lowest and below the highest ground nearby.
                    let [i, j] = [p.x, p.z].map(|v| (v * 32.0) as i32);
                    let near = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|k| {
                        let at = |v: i32, d: i32| (v + d - 1).clamp(-1, 33);
                        column.surface(at(i, k % 3 + (k % 3) / 2), at(j, k / 3 + k / 6))
                    });
                    let height = bottom as f64 + p.y * 32.0 * column.step as f64;
                    let [lo, hi] = [near.iter().min(), near.iter().max()].map(|v| *v.unwrap());
                    let slack = 1.0 * column.step as f64 + 1.0;
                    assert!(
                        height > lo as f64 - slack && height < hi as f64 + slack,
                        "LOD {lod} {place:?}: {height} outside {lo} to {hi}"
                    );
                }
            }
        }
        assert!((area - 1.0).abs() < 1e-3, "LOD {lod} {place:?}: {area}");
    });
    assert!(
        sloped * 2 > count,
        "{sloped} of {count} triangles are sloped"
    );
}

/// Eight chunks of one LOD, or as many as have surface, make one closed surface
/// without walls: every edge inside has a triangle on each side.
#[test]
fn chunks_of_one_lod_join_exactly() {
    let terrain = Terrain::new(&Params::wide());
    let (mut ground, mut mesher) = (Ground::default(), Mesher::default());
    let mut inside = 0;
    columns(&terrain, 40, |lod, [x, z], first, _| {
        let mut edges: HashMap<[[i32; 3]; 2], i32> = HashMap::new();
        let size = cell_size(lod);
        let base = first.range().0.div_euclid(size) - 2;
        for n in 0..4 {
            let (dx, dz) = (n % 2, n / 2);
            let column = Column::new(&terrain, lod, x + dx, z + dz);
            let (lo, hi) = column.range();
            let [lo, hi] = [lo - column.step, hi + column.step].map(|v| v.div_euclid(size));
            for y in lo..=hi {
                let mut patches = chunk(&mut ground, &mut mesher, &column, y * size, false);
                patches.retain(|p| !p.is_wall());
                let place = [dx as i32, y - base, dz as i32];
                for t in patches.iter().flat_map(|p| p.triangles()) {
                    let t = t.map(|p| [0, 1, 2].map(|a| (p[a] * 2048.0) as i32 + place[a] * 2048));
                    for i in 0..3 {
                        let (a, b) = (t[i], t[(i + 1) % 3]);
                        if a != b {
                            let (key, sign) = if a < b { ([a, b], 1) } else { ([b, a], -1) };
                            *edges.entry(key).or_default() += sign;
                        }
                    }
                }
            }
        }
        // Slivers without area are left out, so follow edges by position: what
        // is open at a point must cancel.
        let mut points: HashMap<[i32; 3], i32> = HashMap::new();
        let mut open = 0;
        for ([a, b], count) in &edges {
            let outer = |axis: usize| a[axis] == b[axis] && (a[axis] == 0 || a[axis] == 4096);
            if *count != 0 && !outer(0) && !outer(2) {
                open += 1;
                *points.entry(*a).or_default() += count;
                *points.entry(*b).or_default() -= count;
            }
        }
        inside += edges.len();
        assert!(
            open * 100 <= edges.len(),
            "LOD {lod} {x},{z}: {open} of {}",
            edges.len()
        );
        let loose = points.values().filter(|v| **v != 0).count();
        assert_eq!(loose, 0, "LOD {lod} {x},{z}: {open} of {}", edges.len());
    });
    assert!(inside > 100_000);
}

/// Walls stand on the chunk's sides, face away from it and reach down.
#[test]
fn walls_close_the_sides() {
    let terrain = Terrain::new(&Params::wide());
    let (mut ground, mut mesher) = (Ground::default(), Mesher::default());
    let mut walls = 0;
    columns(&terrain, 60, |_, _, column, bottoms| {
        for bottom in bottoms {
            let patches = chunk(&mut ground, &mut mesher, column, bottom, true);
            for patch in patches.iter().filter(|p| p.is_wall()) {
                walls += 1;
                for t in triangles(std::slice::from_ref(patch)) {
                    let n = (t[1] - t[0]).cross(t[2] - t[0]);
                    let axis = if n.x != 0.0 { 0 } else { 2 };
                    let side = t[0][axis];
                    assert!(side == 0.0 || side == 1.0);
                    assert!(t.iter().all(|p| p[axis] == side));
                    assert!(n[axis] * (side - 0.5) > 0.0, "{t:?}");
                }
            }
        }
    });
    assert!(walls > 60 * 128, "{walls}");
}

/// The tree alone holds the terrain: what is solid does not depend on how it is
/// drawn.
#[test]
fn the_tree_knows_the_ground() {
    let mut world = World::new(&Params::wide());
    let eye = eye(&world, 2_100_000.0, 2_100_000.0, 20.0);
    world.update(eye, 40.0, f64::INFINITY, &mut Meshes::default());
    let tree: &Octree = &world.ground.tree;
    let mut random = random();
    for _ in 0..300 {
        let at = [0, 2].map(|a| eye[a] + random(4000) as f64 / 100.0 - 20.0);
        let height = world.terrain.height(at[0], at[1], 0.25).max(SEA_METRES);
        for (off, solid) in [(-1.0, true), (1.0, false)] {
            let place = [at[0], height + off, at[1]].map(|v| (v * METRE as f64) as u64);
            let address = atom::Address::from_grid(place, DEPTH).unwrap();
            let node = tree.get(world.root(), &address);
            assert_eq!(tree.material(node).is_some(), solid, "{place:?} {off}");
        }
    }
}

/// Plants stand on the drawn surface, and coarser chunks show some of the
/// plants of finer ones, not others.
#[test]
fn plants_stand_on_the_ground_at_every_lod() {
    let terrain = Terrain::new(&Params::wide());
    let (mut trees, mut kept) = (0, 0);
    // A forest: 256 m with samples of 8 m, then its 64 parts.
    let (x, z) = (2_193_000 / 256, 2_152_000 / 256);
    let positions = |lod: u8, x: u32, z: u32| {
        let column = Column::new(&terrain, lod, x, z);
        let (lo, hi) = column.range();
        let cells = |metres: f32| (metres * METRE as f32) as i32 + SEA;
        let size = (cell_size(lod) / METRE) as f32;
        for plant in &column.plants {
            let [px, height, pz] = plant.instance.position;
            assert!((0.0..size).contains(&px) && (0.0..size).contains(&pz));
            assert!(cells(height) >= lo - column.step && cells(height) <= hi + column.step);
        }
        let place = |p: &atom_demo::plants::Plant| {
            let [px, _, pz] = p.instance.position;
            [px + x as f32 * size, pz + z as f32 * size].map(|v| (v * 4.0).round() as i32)
        };
        column.plants.iter().map(place).collect::<Vec<_>>()
    };
    let fine: HashSet<_> = (0..64)
        .flat_map(|n| positions(17, x * 8 + n % 8, z * 8 + n / 8))
        .collect();
    for place in positions(14, x, z) {
        trees += 1;
        kept += fine.contains(&place) as usize;
    }
    assert!(trees > 300, "{trees} trees");
    // Slopes and heights differ a little, so a few may not grow in both.
    assert!(kept * 20 > trees * 19, "{kept} of {trees} trees remain");
}

fn with(changes: &[(&str, f64)]) -> Params {
    let mut params = Params::wide();
    for (key, value) in changes {
        params.set_by_key(key, *value).unwrap();
    }
    params
}

/// Subdivisions set the smallest cells, and a cleared world leaves nothing.
#[test]
fn subdivisions_limit_the_smallest_cells() {
    let mut triangles = 0;
    for (count, size) in [(0.0, 1.0), (1.0, 0.5), (2.0, 0.25), (3.0, 0.125)] {
        let mut world = World::new(&with(&[("subdivisions", count)]));
        let mut meshes = Meshes::default();
        let eye = eye(&world, 2_100_000.0, 2_100_000.0, 2.0);
        world.update(eye, 48.0, f64::INFINITY, &mut meshes);
        assert_covers(&world);
        assert_eq!(world.finest_drawn(), size);
        assert!(world.stats.chunks > triangles);
        triangles = world.stats.chunks;
        world.clear(&mut meshes);
        assert!(meshes.0.is_empty());
    }
}

/// Also the steepest land must not appear where coarser chunks saw none.
#[test]
fn coarse_ranges_bound_steep_land() {
    let terrain = Terrain::new(&with(&[
        ("size", 0.25),
        ("height", 3.0),
        ("mountains", 2.5),
        ("hills", 2.5),
    ]));
    let mut random = random();
    for _ in 0..400 {
        let lod = random(20) as u8;
        let size = cell_size(lod);
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        for _ in 0..50 {
            let at = |c: u32, r: u32| (c as i32 * size + r as i32) as f64 / METRE as f64;
            let fine = terrain.height(at(x, random(size as u32)), at(z, random(size as u32)), 1.0);
            let fine = ((fine * METRE as f64) as i32).max(SEA);
            assert!(column.may_split(fine, 1), "LOD {lod} {x},{z}: {fine}");
        }
    }
}

/// Finer LODs of random columns have no surface where coarser ones rule it out.
fn assert_bounded(params: &Params, columns: usize, what: &str) {
    let mut random = random();
    let terrain = Terrain::new(params);
    for _ in 0..columns {
        let lod = random(20) as u8;
        let size = cell_size(lod);
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        for _ in 0..50 {
            let mut at =
                |c: u32| (c as i32 * size + random(size as u32) as i32) as f64 / METRE as f64;
            let fine = terrain.height(at(x), at(z), 1.0);
            let fine = ((fine * METRE as f64) as i32).max(SEA);
            assert!(
                column.may_split(fine, 1),
                "{what}, LOD {lod} {x},{z}: {fine} outside {:?}",
                column.range()
            );
        }
    }
}

/// The same with any one bar of the spectrum raised to the top, or alone.
#[test]
fn coarse_ranges_bound_every_bar() {
    for band in 0..BANDS {
        for solo in [false, true] {
            let mut params = Params::default();
            params.set_bar(band, BAR_TOP);
            params.set_solo(solo.then_some(band));
            assert_bounded(&params, 60, &format!("bar {band}"));
        }
    }
}

/// A bar at the bottom takes its waves away, and one alone leaves only its own.
#[test]
fn bars_change_only_their_waves() {
    let heights = |params: &Params| {
        let terrain = Terrain::new(params);
        (0..400)
            .map(|i| terrain.height(2_100_000.0 + i as f64, 2_100_000.0, 0.25))
            .collect::<Vec<_>>()
    };
    // Mean change of height from one metre to the next.
    let rough = |h: &[f64]| {
        h.windows(3)
            .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
            .sum::<f64>()
    };
    let usual = heights(&Params::wide());
    let short = |bar: f64| {
        let mut params = Params::wide();
        (0..5).for_each(|b| params.set_bar(b, bar));
        heights(&params)
    };
    let (none, much) = (short(0.0), short(BAR_TOP));
    assert!(rough(&none) * 4.0 < rough(&usual) && rough(&usual) * 4.0 < rough(&much));
    let far = |h: &[f64]| {
        h.iter()
            .zip(&usual)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    };
    assert!(far(&none) < 10.0, "{}", far(&none));
}

/// With every bar and landform at zero the ground is level, on land and near
/// the sea.
#[test]
fn zero_is_flat() {
    let mut random = random();
    for land in [-0.12, 0.0, 0.2] {
        let mut params = with(&[("land", land)]);
        params.flatten();
        let terrain = Terrain::new(&params);
        let first = terrain.height(1.0, 1.0, 1.0);
        for _ in 0..3000 {
            let [x, z] = [0; 2].map(|_| random(1 << 22) as f64);
            assert_eq!(terrain.height(x, z, 1.0), first, "{x}, {z}, land {land}");
        }
    }
}

/// A shift makes everything twice as wide and twice as high.
#[test]
fn a_shift_doubles_everything() {
    let one = Terrain::new(&Params::wide());
    let two = Terrain::new(&with(&[("shift", 1.0)]));
    let mut random = random();
    for _ in 0..1000 {
        let [dx, dz] = [0; 2].map(|_| random(1 << 20) as f64 - (1 << 19) as f64);
        let low = one.height(START[0] + dx, START[1] + dz, 1.0) - SEA_METRES;
        let high = two.height(START[0] + 2.0 * dx, START[1] + 2.0 * dz, 2.0) - SEA_METRES;
        assert!((high - 2.0 * low).abs() < 1e-6, "{low} and {high}");
    }
}

/// Landforms at their steepest stay within what coarser chunks expect.
#[test]
fn coarse_ranges_bound_landforms() {
    for changes in [
        [("volcano-height", 3.0), ("volcano-size", -3.0)],
        [("rivers", 3.0), ("river-size", -2.0)],
        [("red-rock", 3.0), ("red-rock-size", -2.0)],
        [("swamp-size", -2.0), ("shift", -3.0)],
        [("shift", 3.0), ("hills", 2.0)],
    ] {
        let mut params = with(&changes);
        params.set_by_key("size", 0.25).unwrap();
        params.set_by_key("volcanoes", 100.0).unwrap();
        assert_bounded(&params, 200, &format!("{changes:?}"));
    }
}

/// Low land is land from any distance, although its height rounds to the sea's.
#[test]
fn low_land_is_not_water_from_afar() {
    let mut params = Params::default();
    params.flatten();
    let terrain = Terrain::new(&params);
    for lod in 0..20 {
        let column = Column::new(&terrain, lod, 0, 0);
        for n in 0..1024 {
            let (material, _) = column.ground(n % 32, n / 32);
            assert!(![WATER, ICE].contains(&material), "LOD {lod}");
        }
    }
}

#[test]
fn density_and_size_change_the_plants() {
    // 512 m of forest.
    let (x, z) = (2_193_000 / 512, 2_152_000 / 512);
    let plants = |changes: &[(&str, f64)], lod: u8| {
        let (side, terrain) = (1 << (lod - 13), Terrain::new(&with(changes)));
        let columns = (0..side * side)
            .map(|n| Column::new(&terrain, lod, x * side + n % side, z * side + n / side));
        columns.flat_map(|c| c.plants).collect::<Vec<_>>()
    };
    let trees = |density: f64| {
        let set = [("trees", density), ("bushes", 0.0), ("grass", 0.0)];
        plants(&set, 15).len() as f64
    };
    let usual = trees(1.0);
    assert!(usual > 500.0, "{usual} trees");
    assert_eq!(trees(0.0), 0.0);
    for density in [0.5, 2.0, 4.0] {
        let ratio = trees(density) / usual;
        assert!((ratio / density - 1.0).abs() < 0.15, "{density}: {ratio}");
    }
    let width = |size: f64| {
        let set = [("tree-size", size), ("bushes", 0.0), ("grass", 0.0)];
        plants(&set, 15)
            .iter()
            .map(|p| p.instance.width as f64)
            .fold(0.0, f64::max)
    };
    let ratio = width(2.0) / width(1.0);
    assert!((ratio - 2.0).abs() < 1e-3, "{ratio}");
}

/// The smallest chunks are smaller than a tree's tile, and share its tree.
#[test]
fn smallest_chunks_keep_the_same_trees() {
    let terrain = Terrain::new(&with(&[
        ("subdivisions", 3.0),
        ("bushes", 0.0),
        ("grass", 0.0),
    ]));
    let count = |lod: u8| {
        let side = 1 << (lod - 15);
        let (x, z) = (2_193_000 / 128 * side, 2_152_000 / 128 * side);
        (0..side * side)
            .map(|n| {
                Column::new(&terrain, lod, x + n % side, z + n / side)
                    .plants
                    .len()
            })
            .sum::<usize>()
    };
    // Chunks of 8 and of 4 metres. Slopes differ a little.
    let (coarse, fine) = (count(19), count(20));
    assert!(coarse > 60, "{coarse} trees");
    assert!(coarse.abs_diff(fine) * 20 <= coarse, "{coarse} and {fine}");
}
