use std::collections::HashMap;

use atom_demo::{
    mesh::Mesh,
    scene,
    terrain::{Column, SEA, Terrain, cell_size},
    world::{Key, Sink, World, distance},
};
use glam::DVec3;

#[derive(Default)]
struct Meshes(HashMap<Key, u64>);

impl Sink for Meshes {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        assert!(
            self.0.insert(key, mesh.checksum()).is_none(),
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
        world.terrain.height(x, z, 1.0).max(SEA as f64) + above,
        z,
    )
}

/// The drawn chunks fill the world once, without gaps or overlaps.
fn assert_covers(world: &World) {
    let volume: u128 = world
        .drawn
        .iter()
        .map(|&(lod, _)| 1u128 << (3 * (20 - lod)))
        .sum();
    assert_eq!(volume, 1 << 60);
    let mut random = random();
    for _ in 0..200 {
        let p = [random(1 << 20), random(1 << 20), random(1 << 20)];
        let hits = world
            .drawn
            .iter()
            .filter(|(lod, c)| p.map(|v| v >> (20 - lod)) == *c)
            .count();
        assert_eq!(hits, 1);
    }
}

/// A chunk that will not split must not hide surface found at finer LODs.
#[test]
fn coarse_ranges_bound_the_finest_surface() {
    let terrain = Terrain::new(1);
    let mut random = random();
    for _ in 0..400 {
        let lod = random(16) as u8;
        let size = cell_size(lod);
        let (x, z) = (random(1 << lod), random(1 << lod));
        let column = Column::new(&terrain, lod, x, z);
        for _ in 0..50 {
            let at = |c: u32, r: u32| (c as i32 * size) as f64 + r as f64;
            let fine = terrain.height(at(x, random(size as u32)), at(z, random(size as u32)), 1.0);
            let fine = (fine as i32).max(SEA);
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
    let mut world = World::new(1);
    let mut meshes = Meshes::default();
    let eye = eye(&world, 524_000.0, 524_000.0, 40.0);
    world.update(eye, 48.0, f64::INFINITY, &mut meshes);
    assert_eq!(world.stats.pending, 0);
    assert_covers(&world);
    assert!(
        world
            .drawn
            .iter()
            .any(|k| k.0 == 15 && meshes.0.contains_key(k))
    );
    for &key in world
        .drawn
        .iter()
        .filter(|k| k.0 < 15 && meshes.0.contains_key(k))
    {
        let (near, size) = distance(key, eye);
        assert!(near >= 1.5 * size, "{key:?} is too coarse");
    }
}

/// Every update shows a whole world, however little it may load.
#[test]
fn streaming_never_leaves_holes_and_ends_complete() {
    let mut world = World::new(1);
    let mut meshes = Meshes::default();
    let eye = eye(&world, 300_000.0, 700_000.0, 100.0);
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

    let mut whole = World::new(1);
    let mut expected = Meshes::default();
    whole.update(eye, 40.0, f64::INFINITY, &mut expected);
    assert_eq!(world.drawn, whole.drawn);
    for key in &whole.drawn {
        assert_eq!(meshes.0.get(key), expected.0.get(key), "{key:?}");
    }
}

#[test]
fn leaving_frees_chunks_and_cells() {
    let mut world = World::new(1);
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
    let first = visit(&mut world, 524_000.0, 524_000.0);
    for i in 1..6 {
        visit(&mut world, 524_000.0 - i as f64 * 60_000.0, 400_000.0);
    }
    let back = visit(&mut world, 524_000.0, 524_000.0);
    assert_eq!(back.0, first.0);
    assert_eq!(back.2, first.2);
    // Cells split on the way to other chunks may remain.
    assert!(back.1 < first.1 * 11 / 10, "{first:?} {back:?}");
}
