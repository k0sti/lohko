//! Checks of the small scenes' polygons.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use lohko::{Address, Link, Octree, Symmetry, Transform};

use super::Outcome;
use crate::{
    contour,
    mesh::{Mesh, View},
    patch::CHUNK_LEVELS,
    scene::{PALETTE, Scene},
    stored::Stored,
    stream::{Key, Sink, Stream},
};

fn view(max_lod: u8, detail: f32, smooth: f32) -> View<'static> {
    View {
        palette: &PALETTE,
        eye: Vec3::new(0.2, 0.6, 0.3),
        max_lod,
        detail,
        tint_lod: false,
        outlines: false,
        smooth,
    }
}

fn smooth(tree: &Octree, root: Link, lod: u8) -> Mesh {
    contour::build(tree, root, &view(lod, 0.0, 1.0))
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = [DVec3; 3]> {
    let point = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position).as_dvec3();
    mesh.indices
        .chunks(3)
        .map(move |t| [0, 1, 2].map(|i| point(t[i])))
}

fn volume(mesh: &Mesh) -> f64 {
    triangles(mesh)
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

/// Every edge is used as often in one direction as in the other. Slivers without
/// area are left out of meshes: what they leave is a line walked back and forth.
fn closed(mesh: &Mesh, what: &str) -> Result<(), String> {
    let mut edges: HashMap<[[u64; 3]; 2], (DVec3, i32)> = HashMap::new();
    let mut area = DVec3::ZERO;
    for t in triangles(mesh) {
        area += (t[1] - t[0]).cross(t[2] - t[0]) / 2.0;
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let [p, q] = [a, b].map(|p| p.to_array().map(f64::to_bits));
            let (key, along, sign) = if p < q {
                ([p, q], b - a, 1)
            } else {
                ([q, p], a - b, -1)
            };
            edges.entry(key).or_insert((along, 0)).1 += sign;
        }
    }
    let left: Vec<_> = edges.values().filter(|e| e.1 != 0).collect();
    let open: DVec3 = left.iter().map(|(along, n)| *along * *n as f64).sum();
    let few = left.len() * 200 <= mesh.triangles();
    ensure!(
        area.length() < 1e-5 && open.length() < 1e-5 && few,
        "{what} is open"
    );
    Ok(())
}

pub fn cubes_and_caves() -> Outcome {
    let mut tree = Octree::new(Symmetry::None);
    let solid = tree.solid(1);
    let root = tree.set(
        Link::EMPTY,
        &Address::from_grid([1, 1, 1], 2).unwrap(),
        solid,
    );
    let mesh = smooth(&tree, root, 4);
    equal!((mesh.cells, mesh.triangles()), (1, 12));
    ensure!((volume(&mesh) - 1.0 / 64.0).abs() < 1e-9);
    closed(&mesh, "a voxel")?;
    let mut root = solid;
    for x in 2..8 {
        root = tree.set(
            root,
            &Address::from_grid([x, 3, 4], 3).unwrap(),
            Link::EMPTY,
        );
    }
    let mesh = smooth(&tree, root, 3);
    closed(&mesh, "a cave")?;
    ensure!((volume(&mesh) - (1.0 - 6.0 / 512.0)).abs() < 1e-6);
    Ok("a voxel is 12 triangles; a cave of 6 cells is as large as they are".into())
}

pub fn slopes_are_flat() -> Outcome {
    let mut most: f64 = 0.0;
    for (normal, distance) in [
        ([1, 1, 0], 1),
        ([1, 2, 0], 2),
        ([2, 3, 1], 3),
        ([-1, 3, 1], 2),
    ] {
        let mut tree = Octree::new(Symmetry::All);
        let root = tree.convex(&[(normal, distance)], 1);
        for lod in 1..=6 {
            let mesh = smooth(&tree, root, lod);
            closed(&mesh, &format!("{normal:?} at LOD {lod}"))?;
            let (n, cell) = (
                DVec3::from_array(normal.map(f64::from)),
                0.5f64.powi(lod.into()),
            );
            // At the world's sides, corners settle between plane and side.
            let inside = |p: &DVec3| p.min_element() >= cell && p.max_element() < 1.0 - cell;
            for p in triangles(&mesh).filter(|t| t.iter().all(inside)).flatten() {
                most = most.max((n.dot(p) - distance as f64).abs() / n.length() / cell);
            }
        }
    }
    ensure!(most < 0.02, "{most} cells off");
    Ok(format!("at most {most:.4} cells off, LOD 1 to 6"))
}

pub fn closed_everywhere() -> Outcome {
    let mut count = 0;
    for scene in [
        Scene::Terrain,
        Scene::World,
        Scene::Shapes,
        Scene::Sierpinski,
    ] {
        let (tree, root) = scene.build(6);
        for detail in [0.0, 1.0, 1.7, 2.5, 6.0] {
            for (lod, smooth) in [(0, 1.0), (3, 1.0), (6, 1.0), (6, 0.0)] {
                let view = view(lod, detail, smooth);
                let mesh = contour::build(&tree, root, &view);
                closed(&mesh, &format!("{} at {view:?}", scene.name()))?;
                let straight = |n: [i8; 4]| n[..3].iter().filter(|v| **v != 0).count() == 1;
                ensure!(smooth > 0.0 || mesh.vertices.iter().all(|v| straight(v.normal)));
                count += 1;
            }
        }
    }
    Ok(format!("{count} meshes without a gap"))
}

pub fn lods_keep_the_volume() -> Outcome {
    let (tree, root) = Scene::Terrain.build(7);
    let exact = tree.surface(root).unwrap().fill();
    let volumes: Vec<f64> = (3..=7)
        .map(|lod| volume(&smooth(&tree, root, lod)))
        .collect();
    ensure!(
        volumes.iter().all(|v| (v - exact).abs() < 0.03),
        "{volumes:?} {exact}"
    );
    let (tree, root) = Scene::World.build(7);
    let [full, near] =
        [0.0, 6.0].map(|d| contour::build(&tree, root, &view(7, d, 1.0)).triangles());
    ensure!(near > 0 && near * 2 < full, "{near} of {full}");
    Ok(format!(
        "{:.4} to {:.4} at LOD 3 to 7; by distance, {near} of {full} triangles are left",
        volumes[0], volumes[4]
    ))
}

pub fn turned_meshes() -> Outcome {
    let mut tree = Octree::new(Symmetry::All);
    let (a, b) = (tree.convex(&[([1, 2, 0], 2)], 1), tree.solid(2));
    let root = tree.branch([b, a, Link::EMPTY, b, a, a, b, Link::EMPTY]);
    let expected = volume(&smooth(&tree, root, 5));
    for by in Transform::all() {
        let turned = tree.turned(root, by);
        let mesh = smooth(&tree, turned, 5);
        closed(&mesh, "a turned tree")?;
        ensure!((volume(&mesh) - expected).abs() < 1e-4);
    }
    Ok("48 turns, one volume".into())
}

pub fn sides_have_their_material() -> Outcome {
    let mut tree = Octree::new(Symmetry::None);
    let (grass, dirt) = (tree.solid(3), tree.solid(2));
    let layers = tree.branch(std::array::from_fn(|i| {
        if i >> 1 & 1 == 1 { grass } else { dirt }
    }));
    let root = tree.branch(std::array::from_fn(|i| {
        if i == 0 { layers } else { Link::EMPTY }
    }));
    let mesh = smooth(&tree, root, 1);
    for (up, material) in [(127, 3), (-127, 2)] {
        let side = mesh.vertices.iter().find(|v| v.normal[1] == up).unwrap();
        equal!(side.color[..3], PALETTE[material][..]);
    }
    Ok("green from above, brown from below".into())
}

/// The chunks' own surfaces, in the root cube.
#[derive(Default)]
struct Pieces(HashMap<Key, Vec<[DVec3; 3]>>);

impl Sink for Pieces {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let (size, corner) = (
            0.5f64.powi(key.0.into()),
            DVec3::from_array(key.1.map(f64::from)),
        );
        let place = |p: DVec3| (corner + p) * size;
        let triangles = mesh.surface().iter().flat_map(|p| p.triangles());
        let point = |p: [f32; 3]| place(Vec3::from_array(p).as_dvec3());
        self.0
            .insert(key, triangles.map(|t| t.map(point)).collect());
    }
    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

/// Volume that the drawn chunks close in, and what is missing to close them.
fn within(stream: &Stream, pieces: &Pieces) -> (f64, DVec3) {
    let drawn = stream.drawn.iter().filter_map(|k| pieces.0.get(k));
    let (mut volume, mut open) = (0.0, DVec3::ZERO);
    for [a, b, c] in drawn.flatten() {
        volume += a.dot(b.cross(*c)) / 6.0;
        open += (*b - *a).cross(*c - *a) / 2.0;
    }
    (volume, open)
}

/// Any octree can be drawn in chunks, not only the huge terrain.
pub fn stored_worlds() -> Outcome {
    const DEPTH: u8 = 7;
    let mut chunks = 0;
    for scene in [Scene::World, Scene::Shapes, Scene::Placed] {
        let name = scene.name();
        let (mut tree, root) = scene.build(DEPTH);
        // Drawing it whole does not go into placed cells by itself.
        let open = tree.open(root, DEPTH);
        let whole = volume(&smooth(&tree, open, DEPTH));
        let mut stored = Stored {
            tree,
            root,
            clear: Link::EMPTY,
            palette: PALETTE.to_vec(),
            finest: DEPTH - CHUNK_LEVELS,
            merge: false,
            whole: false,
        };
        let (mut stream, mut pieces) = (Stream::new(1.0), Pieces::default());
        let eye = DVec3::new(0.1, 0.3, 0.1);
        stream.update(&mut stored, eye, 1e9, None, None, &mut pieces);
        let (fine, gap) = within(&stream, &pieces);
        ensure!((fine - whole).abs() < 1e-5, "{name}: {fine}, not {whole}");
        ensure!(gap.length() < 1e-5, "{name} is open");
        ensure!(stream.finest_drawn() == stored.finest, "{name} is coarse");
        chunks += stream.stats.chunks;

        // Farther cells are larger. The rest of the finer chunks goes.
        stream.update(&mut stored, eye, 20.0, None, None, &mut pieces);
        let lods: Vec<_> = stream.drawn.iter().map(|k| k.0).collect();
        ensure!(lods.contains(&1) && lods.contains(&2), "{name}: {lods:?}");
        let (mixed, _) = within(&stream, &pieces);
        ensure!(
            (mixed / whole - 1.0).abs() < 0.05,
            "{name}: {mixed}, not {whole}"
        );
        stream.clear(&mut pieces);
        ensure!(pieces.0.is_empty(), "{name} stays");
    }
    Ok(format!(
        "three octrees in {chunks} chunks close in what they do as a whole"
    ))
}
