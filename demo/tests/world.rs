use std::collections::HashMap;

use atom_demo::{
    landscape::Terrain,
    mesh::{Mesh, Surroundings, View},
    params::Params,
    scene,
    terrain::{CHUNK_CELLS, Column, Covered, DEPTH, METRE, SEA, SEA_METRES, Shapes, cell_size},
    world::{Key, Sink, World, distance},
};
use glam::{DVec3, Vec3};

#[derive(Default)]
struct Meshes(HashMap<Key, (u64, f64)>);

/// Everything drawn, patches included.
fn triangles(mesh: &Mesh) -> impl Iterator<Item = [DVec3; 3]> {
    let point = |i: u32| mesh.vertices[i as usize].position;
    let cut = mesh
        .indices
        .chunks(3)
        .map(move |t| [0, 1, 2].map(|i| point(t[i])));
    let patches = mesh.patches.iter().flat_map(|p| p.triangles());
    cut.chain(patches)
        .map(|t| t.map(|p| Vec3::from_array(p).as_dvec3()))
}

/// Area seen from above less that seen from below, where the root has 1.
fn upward(mesh: &Mesh) -> f64 {
    triangles(mesh)
        .map(|[a, b, c]| (b - a).cross(c - a).y / 2.0)
        .sum()
}

impl Sink for Meshes {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        assert!(
            self.0
                .insert(key, (mesh.checksum(), upward(mesh)))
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
    let mut world = World::new(&Params::default());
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
    let mut world = World::new(&Params::default());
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

    let mut whole = World::new(&Params::default());
    let mut expected = Meshes::default();
    whole.update(eye, 40.0, f64::INFINITY, &mut expected);
    assert_eq!(world.drawn, whole.drawn);
    for key in &whole.drawn {
        assert_eq!(meshes.0.get(key), expected.0.get(key), "{key:?}");
    }
}

#[test]
fn leaving_frees_chunks_and_cells() {
    let mut world = World::new(&Params::default());
    let mut meshes = Meshes::default();
    let mut visit = |world: &mut World, x: f64, z: f64| {
        let eye = eye(world, x, z, 50.0);
        world.update(eye, 40.0, f64::INFINITY, &mut meshes);
        (
            world.stats.chunks,
            scene::count(world.root()),
            meshes.0.len(),
        )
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
}

/// Seen from above, the sloped surface of a chunk column covers it exactly once:
/// cells on top of each other neither leave gaps nor repeat faces.
#[test]
fn surface_covers_each_column_once() {
    struct Buried<'a>(&'a Column, i32);
    impl Surroundings for Buried<'_> {
        fn hidden(&self, [x, y, z]: [u32; 3], lod: u8, direction: usize) -> bool {
            let cells = CHUNK_CELLS >> lod;
            let top = self.1 + ((y + 1) * cells) as i32 * self.0.step;
            let ([i, j], n) = ([x, z].map(|c| (c * cells) as i32), cells as i32);
            // Only level ground at the chunk's top is open.
            direction != 3
                || [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .any(|(a, b)| self.0.is_above(i + a * n, j + b * n, top))
        }
    }
    let terrain = Terrain::new(&Params::default());
    let mut shapes = Shapes::default();
    let mut random = random();
    let (mut sloped, mut triangles) = (0, 0);
    for _ in 0..150 {
        let lod = 6 + random(14) as u8;
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        let size = cell_size(lod);
        let (lo, hi) = column.range();
        let mut area = 0.0;
        for y in (lo - 1).div_euclid(size)..=(hi + 64).div_euclid(size) {
            let mut root = atom::Cell::default();
            column.refine(&mut shapes, &mut root, [x, y as u32, z], lod);
            let view = View {
                eye: glam::Vec3::ZERO,
                max_lod: 5,
                detail: 0.0,
                tint_lod: false,
                outlines: false,
            };
            let mesh = Mesh::build_within(&root, &view, &Buried(&column, y * size));
            area += upward(&mesh);
            // Lids at the chunk's top are for seams between LODs.
            for t in mesh.indices.chunks(3) {
                let [a, b, c] =
                    [0, 1, 2].map(|i| Vec3::from_array(mesh.vertices[t[i] as usize].position));
                let [i, j] = [0, 2].map(|axis| ((a + b + c)[axis] / 3.0 * 32.0).min(31.0) as i32);
                let corners = [(0, 0), (1, 0), (0, 1), (1, 1)];
                let above = corners
                    .iter()
                    .any(|(u, v)| column.is_above(i + u, j + v, (y + 1) * size));
                if [a, b, c].iter().all(|p| p.y == 1.0) && above {
                    area -= (b - a).cross(c - a).as_dvec3().y / 2.0;
                }
            }
            if lo <= SEA {
                continue;
            }
            triangles += mesh.triangles();
            sloped += mesh
                .vertices
                .iter()
                .filter(|v| v.normal[1].abs() < 126 && v.normal[1] != 0)
                .count()
                / 3;
        }
        assert!((area - 1.0).abs() < 1e-3, "LOD {lod} {x},{z}: {}", area);
    }
    assert!(
        sloped * 3 > triangles,
        "{sloped} of {triangles} triangles are sloped"
    );
}

/// Patches and the mesh left beside them show the same surface as cells alone.
#[test]
fn patches_match_the_cells() {
    /// Without walls and the seams' lids.
    struct Open<'a>(Option<&'a Covered>);
    impl Surroundings for Open<'_> {
        fn hidden(&self, _: [u32; 3], _: u8, direction: usize) -> bool {
            direction != 3
        }
        fn covered(&self, coord: [u32; 3], lod: u8) -> bool {
            self.0.is_some_and(|c| c.contains(coord, lod))
        }
    }
    /// Per square: area from above, and its moments, which tell heights and
    /// slopes apart.
    fn squares(mesh: &Mesh) -> Vec<[f64; 4]> {
        let mut squares = vec![[0.0; 4]; 1024];
        for [a, b, c] in triangles(mesh) {
            let area = (b - a).cross(c - a).y / 2.0;
            let middle = (a + b + c) / 3.0;
            if area.abs() < 1e-12 {
                continue;
            }
            let square = (middle.z * 32.0) as usize * 32 + (middle.x * 32.0) as usize;
            let squared = a.y * a.y + b.y * b.y + c.y * c.y + 9.0 * middle.y * middle.y;
            for (sum, v) in
                squares[square]
                    .iter_mut()
                    .zip([1.0, middle.y, middle.x * middle.y, squared / 12.0])
            {
                *sum += area * v * 1024.0;
            }
        }
        squares
    }
    let terrain = Terrain::new(&Params::default());
    let mut shapes = Shapes::default();
    let mut random = random();
    let (mut patches, mut left) = (0, 0);
    for _ in 0..150 {
        let lod = 6 + random(14) as u8;
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        let size = cell_size(lod);
        let (lo, hi) = column.range();
        for y in (lo - 1).div_euclid(size)..=hi.div_euclid(size) {
            let mut root = atom::Cell::default();
            column.refine(&mut shapes, &mut root, [x, y as u32, z], lod);
            let view = View {
                eye: Vec3::ZERO,
                max_lod: 5,
                detail: 0.0,
                tint_lod: false,
                outlines: false,
            };
            let cells = Mesh::build_within(&root, &view, &Open(None));
            let (made, covered) = column.patches(y * size);
            let mut mixed = Mesh::build_within(&root, &view, &Open(Some(&covered)));
            left += mixed.triangles();
            mixed.patches = made;
            patches += mixed.patches.len();
            for (i, (a, b)) in squares(&cells).iter().zip(squares(&mixed)).enumerate() {
                assert!(
                    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3),
                    "LOD {lod} {x},{y},{z}, square {i}: {a:?} {b:?}"
                );
            }
        }
    }
    assert!(
        patches > 10 * left,
        "{patches} patches, {left} triangles left"
    );
}

/// Plants stand on the drawn surface, and coarser chunks show some of the
/// plants of finer ones, not others.
#[test]
fn plants_stand_on_the_ground_at_every_lod() {
    let terrain = Terrain::new(&Params::default());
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
            assert!(cells(height) >= lo - 1 && cells(height) <= hi);
        }
        let place = |p: &atom_demo::plants::Plant| {
            let [px, _, pz] = p.instance.position;
            [px + x as f32 * size, pz + z as f32 * size].map(|v| (v * 4.0).round() as i32)
        };
        column.plants.iter().map(place).collect::<Vec<_>>()
    };
    let fine: std::collections::HashSet<_> = (0..64)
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
    let mut params = Params::default();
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
