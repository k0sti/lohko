use std::collections::HashMap;

use atom::{Address, Link, Node, Octree, Symmetry, Transform};
use atom_demo::{
    contour,
    mesh::{Mesh, View},
    scene::{PALETTE, Scene},
};
use glam::{DVec3, Vec3};

fn view(max_lod: u8, detail: f32) -> View {
    View {
        eye: Vec3::new(0.2, 0.6, 0.3),
        max_lod,
        detail,
        tint_lod: false,
        outlines: false,
        smooth: 1.0,
    }
}

fn triangles(mesh: &Mesh) -> impl Iterator<Item = [Vec3; 3]> {
    let point = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position);
    mesh.indices
        .chunks(3)
        .map(move |t| [0, 1, 2].map(|i| point(t[i])))
}

fn volume(mesh: &Mesh) -> f64 {
    triangles(mesh)
        .map(|t| {
            let [a, b, c] = t.map(|p| p.as_dvec3());
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

/// Every edge is used as often in one direction as in the other. Slivers
/// without area are left out of meshes, so edges along them are followed by
/// position alone.
fn assert_closed(mesh: &Mesh, what: &str) {
    let mut edges: HashMap<[[u32; 3]; 2], i32> = HashMap::new();
    for t in triangles(mesh) {
        for i in 0..3 {
            let [a, b] = [t[i], t[(i + 1) % 3]].map(|p| p.to_array().map(f32::to_bits));
            let (key, sign) = if a < b { ([a, b], 1) } else { ([b, a], -1) };
            *edges.entry(key).or_default() += sign;
        }
    }
    // What a missing sliver leaves is a line walked back and forth.
    let mut open: DVec3 = DVec3::ZERO;
    let mut left = 0;
    for ([a, b], count) in edges {
        if count != 0 {
            left += 1;
            let [a, b] = [a, b].map(|p| Vec3::from_array(p.map(f32::from_bits)).as_dvec3());
            open += (b - a) * count as f64;
        }
    }
    let area: DVec3 = triangles(mesh)
        .map(|t| {
            let [a, b, c] = t.map(|p| p.as_dvec3());
            (b - a).cross(c - a) / 2.0
        })
        .sum();
    assert!(area.length() < 1e-5, "{what}: open by {area}");
    assert!(
        open.length() < 1e-5 && left * 200 <= mesh.triangles(),
        "{what}: {left} open edges of {} triangles",
        mesh.triangles()
    );
}

#[test]
fn a_plain_voxel_stays_a_cube() {
    let mut tree = Octree::new(Symmetry::None);
    let solid = tree.solid(1);
    let address = Address::from_grid([1, 1, 1], 2).unwrap();
    let root = tree.set(Link::EMPTY, &address, solid);
    let mesh = contour::build(&tree, root, &view(4, 0.0));
    assert_eq!((mesh.cells, mesh.triangles()), (1, 12));
    assert!((volume(&mesh) - 1.0 / 64.0).abs() < 1e-9);
    for v in &mesh.vertices {
        assert!(v.position.iter().all(|p| *p == 0.25 || *p == 0.5));
    }
    assert_closed(&mesh, "voxel");
    // Alone in the world, too.
    let mesh = contour::build(&tree, solid, &view(4, 0.0));
    assert!((volume(&mesh) - 1.0).abs() < 1e-9);
}

/// A slope that contains itself is a plane at any LOD.
#[test]
fn endless_slopes_are_flat() {
    for (normal, distance) in [
        ([1, 1, 0], 1),
        ([1, 2, 0], 2),
        ([2, 3, 1], 3),
        ([-1, 3, 1], 2),
    ] {
        let mut tree = Octree::new(Symmetry::All);
        let root = tree.convex(&[(normal, distance)], 1);
        for lod in 1..=6 {
            let mesh = contour::build(&tree, root, &view(lod, 0.0));
            assert_closed(&mesh, &format!("{normal:?} at LOD {lod}"));
            let n = DVec3::from_array(normal.map(f64::from));
            let cell = 0.5f64.powi(lod.into());
            for t in triangles(&mesh) {
                // At the world's sides, corners settle between plane and side.
                let sides = cell as f32..1.0 - cell as f32;
                let inside = |p: &Vec3| p.to_array().iter().all(|v| sides.contains(v));
                if !t.iter().all(inside) {
                    continue;
                }
                for p in t {
                    let off = (n.dot(p.as_dvec3()) - distance as f64) / n.length();
                    assert!(
                        off.abs() < 0.02 * cell,
                        "{normal:?} LOD {lod}: {p} is {off} off"
                    );
                }
            }
        }
    }
}

#[test]
fn surfaces_are_closed_where_lods_meet() {
    for scene in [
        Scene::Terrain,
        Scene::World,
        Scene::Shapes,
        Scene::Sierpinski,
    ] {
        let (tree, root) = scene.build(7);
        for detail in [0.0, 1.0, 1.7, 2.5, 6.0] {
            for max_lod in [0, 3, 5, 7] {
                let view = view(max_lod, detail);
                let mesh = contour::build(&tree, root, &view);
                assert_closed(&mesh, &format!("{} at {view:?}", scene.name()));
            }
        }
    }
}

/// Coarser views enclose about the same volume.
#[test]
fn lods_keep_the_volume() {
    let (tree, root) = Scene::Terrain.build(7);
    let exact = tree.surface(root).unwrap().fill();
    let finest = volume(&contour::build(&tree, root, &view(7, 0.0)));
    assert!((finest - exact).abs() < 0.01, "{finest} {exact}");
    for lod in 3..7 {
        let coarse = volume(&contour::build(&tree, root, &view(lod, 0.0)));
        assert!(
            (coarse - finest).abs() < 0.02,
            "LOD {lod}: {coarse} {finest}"
        );
    }
}

#[test]
fn distance_lod_draws_less() {
    let (tree, root) = Scene::World.build(7);
    let full = contour::build(&tree, root, &view(7, 0.0)).triangles();
    let reduced = contour::build(&tree, root, &view(7, 6.0)).triangles();
    assert!(reduced > 0 && reduced * 2 < full, "{reduced} of {full}");
}

/// Works for what a heightmap cannot hold: a cave with an entrance.
#[test]
fn caves_are_drawn() {
    let mut tree = Octree::new(Symmetry::None);
    let solid = tree.solid(1);
    let mut root = solid;
    for x in 2..8 {
        let address = Address::from_grid([x, 3, 4], 3).unwrap();
        root = tree.set(root, &address, Link::EMPTY);
    }
    let mesh = contour::build(&tree, root, &view(3, 0.0));
    assert_closed(&mesh, "cave");
    assert!((volume(&mesh) - (1.0 - 6.0 / 512.0)).abs() < 1e-6);
}

#[test]
fn turned_trees_give_turned_meshes() {
    let mut tree = Octree::new(Symmetry::All);
    let (slope, solid) = (tree.convex(&[([1, 2, 0], 2)], 1), tree.solid(2));
    let root = tree.branch([
        solid,
        slope,
        Link::EMPTY,
        solid,
        slope,
        slope,
        solid,
        Link::EMPTY,
    ]);
    let expected = volume(&contour::build(&tree, root, &view(5, 0.0)));
    for by in Transform::all() {
        let turned = tree.turned(root, by);
        let mesh = contour::build(&tree, turned, &view(5, 0.0));
        assert_closed(&mesh, "turned");
        assert!((volume(&mesh) - expected).abs() < 1e-4);
    }
    assert!(matches!(tree.node(root), Node::Branch(_)));
}

/// Grass on dirt stays green from above and brown from below when both are in
/// one cell.
#[test]
fn coarse_cells_show_the_material_of_each_side() {
    let mut tree = Octree::new(Symmetry::None);
    let (grass, dirt) = (tree.solid(3), tree.solid(2));
    let layers = tree.branch(std::array::from_fn(|i| {
        if i >> 1 & 1 == 1 { grass } else { dirt }
    }));
    let root = tree.branch(std::array::from_fn(|i| {
        if i == 0 { layers } else { Link::EMPTY }
    }));
    let mesh = contour::build(&tree, root, &view(1, 0.0));
    let color = |up: i8| {
        let v = mesh.vertices.iter().find(|v| v.normal[1] == up).unwrap();
        [v.color[0], v.color[1], v.color[2]]
    };
    assert_eq!(color(127), PALETTE[3]);
    assert_eq!(color(-127), PALETTE[2]);
}

/// Without smoothing, all that is drawn are sides of cells, and they are closed.
#[test]
fn plain_voxels_have_only_level_and_upright_sides() {
    for scene in [Scene::World, Scene::Shapes] {
        let (tree, root) = scene.build(6);
        for detail in [0.0, 6.0] {
            let view = View {
                smooth: 0.0,
                ..view(6, detail)
            };
            let mesh = contour::build(&tree, root, &view);
            assert_closed(&mesh, scene.name());
            for v in &mesh.vertices {
                assert_eq!(v.normal.iter().filter(|n| **n != 0).count(), 1);
            }
        }
    }
}
