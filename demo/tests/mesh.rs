use atom::{Cell, CellRef, Payload};
use atom_demo::{
    mesh::{Mesh, View},
    scene::{Scene, sierpinski},
};
use glam::Vec3;

fn view(max_lod: u8, detail: f32) -> View {
    View {
        eye: Vec3::new(0.2, 0.6, 0.3),
        max_lod,
        detail,
        tint_lod: false,
        outlines: false,
    }
}

/// Sum of triangle area vectors, and enclosed volume.
fn area_and_volume(mesh: &Mesh) -> (glam::DVec3, f64) {
    let point = |i: u32| Vec3::from_array(mesh.vertices[i as usize].position).as_dvec3();
    mesh.indices
        .chunks(3)
        .fold((glam::DVec3::ZERO, 0.0), |(area, volume), t| {
            let [a, b, c] = [point(t[0]), point(t[1]), point(t[2])];
            (
                area + (b - a).cross(c - a) / 2.0,
                volume + a.dot(b.cross(c)) / 6.0,
            )
        })
}

/// Volume of the solid cells the view should draw, computed independently.
fn solid_volume(cell: CellRef, min: Vec3, size: f32, lod: u8, view: &View) -> f64 {
    let near = (view.eye.clamp(min, min + size) - view.eye).length() < view.detail * size;
    if let Some(children) = cell.children()
        && lod < view.max_lod
        && (view.detail == 0.0 || near)
    {
        let half = size / 2.0;
        return (0..8)
            .map(|i| {
                let offset = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * half;
                solid_volume(children[i], min + offset, half, lod + 1, view)
            })
            .sum();
    }
    if matches!(cell.payload(), Payload::Voxel(_)) {
        (size as f64).powi(3)
    } else {
        0.0
    }
}

#[test]
fn one_voxel_is_a_cube() {
    let mesh = Mesh::build(&Cell::new(Payload::Voxel(1)), &view(4, 0.0));
    assert_eq!(
        (mesh.cells, mesh.vertices.len(), mesh.triangles()),
        (1, 24, 12)
    );
    let (area, volume) = area_and_volume(&mesh);
    assert!(area.length() < 1e-9 && (volume - 1.0).abs() < 1e-9);
}

#[test]
fn faces_between_solid_cells_are_hidden() {
    let mut root = Cell::default();
    root.subdivide(|_| Payload::Voxel(1));
    assert_eq!(Mesh::build(&root, &view(1, 0.0)).triangles(), 6 * 4 * 2);
}

/// A closed, outward-facing surface has zero net area and encloses exactly the
/// drawn cells. Mixed levels of detail would break this if faces were missing.
#[test]
fn terrain_is_closed_at_every_detail() {
    let root = Scene::Terrain.build(6);
    let mut volumes = Vec::new();
    for detail in [0.0, 1.0, 2.5, 6.0] {
        for max_lod in [0, 3, 6] {
            let view = view(max_lod, detail);
            let (area, volume) = area_and_volume(&Mesh::build(&root, &view));
            let expected = solid_volume(root.view(), Vec3::ZERO, 1.0, 0, &view);
            assert!(area.length() < 1e-6, "open surface at {view:?}: {area}");
            assert!(
                (volume - expected).abs() < 1e-6,
                "{volume} != {expected} at {view:?}"
            );
            volumes.push(volume);
        }
    }
    assert!(volumes.iter().any(|v| *v > 0.1));
}

#[test]
fn distance_lod_draws_less() {
    let root = Scene::World.build(7);
    let full = Mesh::build(&root, &view(7, 0.0)).triangles();
    let reduced = Mesh::build(&root, &view(7, 6.0)).triangles();
    assert!(reduced > 0 && reduced * 2 < full, "{reduced} of {full}");
}

#[test]
fn sierpinski_refines_its_stand_in() {
    let root = sierpinski(5);
    for lod in 0..=5u8 {
        let mesh = Mesh::build(&root, &view(lod, 0.0));
        // Stand-ins show two more recursions, if there are any.
        let levels = (lod + 2).min(5) as i32;
        assert_eq!(mesh.triangles(), 4 * 4usize.pow(levels as u32));
        // Each split keeps half of the volume; a cube's tetrahedron is 1/3.
        let (area, volume) = area_and_volume(&mesh);
        assert!(area.length() < 1e-6);
        assert!(
            (volume - 0.5f64.powi(levels) / 3.0).abs() < 1e-6,
            "LOD {lod}: {volume}"
        );
    }
}
