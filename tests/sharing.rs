//! Turned and shared cells must look exactly like the plain ones.

use std::sync::Arc;

use atom::{
    Address, Cell, CellRef, Function, Model, Payload, PolygonModel, Pool, Symmetry, Transform,
};

const SIZE: u16 = PolygonModel::SIZE;

fn random() -> impl FnMut(u32) -> u32 {
    let mut state = 0x2545_F491u32;
    move |below| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    }
}

/// A few models: without symmetry, with some, and with triangles at one half.
fn shapes() -> Vec<Arc<PolygonModel>> {
    let h = SIZE / 2;
    [
        (vec![[[0, 0, 0], [SIZE, 0, 0], [0, h, 100]]], 0b00_0110),
        (
            vec![
                [[0, 0, 0], [0, 0, SIZE], [SIZE, SIZE, 0]],
                [[SIZE, SIZE, 0], [0, 0, SIZE], [SIZE, SIZE, SIZE]],
            ],
            0b11_0110,
        ),
        (vec![[[h, 0, h], [0, h, h], [h, h, 0]]], 0),
    ]
    .map(|(triangles, filled_sides)| {
        Arc::new(PolygonModel {
            triangles,
            filled_sides,
            generator: None,
        })
    })
    .into()
}

fn all() -> Vec<Transform> {
    Transform::all().collect()
}

fn random_cell(
    levels: u8,
    shapes: &[Arc<PolygonModel>],
    group: &[Transform],
    random: &mut impl FnMut(u32) -> u32,
) -> Cell {
    let turn = |random: &mut dyn FnMut(u32) -> u32| group[random(group.len() as u32) as usize];
    let payload = match random(4) {
        0 => Payload::Empty,
        1 | 2 => Payload::Voxel(random(2) as u16),
        _ => {
            let shape = shapes[random(shapes.len() as u32) as usize].clone();
            Payload::Model(Model::new(shape, random(2) as u16).turned(turn(random)))
        }
    };
    if levels == 0 || random(4) == 0 {
        return Cell::new(payload);
    }
    let children = std::array::from_fn(|_| random_cell(levels - 1, shapes, group, random));
    Cell::with_children(payload, children).turned(turn(random))
}

type Look = (Vec<u8>, u16, Vec<[[u16; 3]; 3]>, u8);

/// Everything visible in a tree, by address, with `by` applied to the result.
fn look(cell: CellRef, by: Transform) -> Vec<Look> {
    fn visit(cell: CellRef, path: Vec<u8>, by: Transform, out: &mut Vec<Look>) {
        let (material, triangles, sides) = match cell.payload() {
            Payload::Empty => (u16::MAX, vec![], 0),
            Payload::Voxel(m) => (m, vec![], 63),
            Payload::Model(m) => {
                let mut triangles: Vec<_> = m.triangles(by).collect();
                for t in &mut triangles {
                    let lowest = (0..3).min_by_key(|&i| t[i]).unwrap();
                    t.rotate_left(lowest);
                }
                triangles.sort();
                let sides = (0..6).map(|s| (m.fills(s, by) as u8) << s).sum();
                (m.material, triangles, sides)
            }
        };
        for i in 0..8 {
            if let Some(child) = cell.child(i) {
                let mut path = path.clone();
                path.push(by.octant(i));
                visit(child, path, by, out);
            }
        }
        out.push((path, material, triangles, sides));
    }
    let mut out = Vec::new();
    visit(cell, vec![], by, &mut out);
    out.sort();
    out
}

fn determinant(t: Transform) -> i32 {
    let mut m = [[0; 3]; 3];
    for (i, axis) in t.axes().into_iter().enumerate() {
        let axis = axis as usize;
        m[axis][i] = if t.flips()[axis] { -1 } else { 1 };
    }
    (0..3)
        .map(|i| {
            m[0][i]
                * (m[1][(i + 1) % 3] * m[2][(i + 2) % 3] - m[1][(i + 2) % 3] * m[2][(i + 1) % 3])
        })
        .sum()
}

#[test]
fn transforms_are_the_symmetries_of_a_cube() {
    let corner = |octant: u8| [0, 1, 2].map(|a| (octant >> a & 1) as u16 * SIZE);
    let all: Vec<_> = Transform::all().collect();
    assert_eq!((all.len(), Transform::upright().count()), (48, 8));
    assert_eq!(all.iter().filter(|t| t.mirrors()).count(), 24);
    for &a in &all {
        assert_eq!(Transform::new(a.axes(), a.flips()), Some(a));
        assert_eq!(Transform::from_code(a.code()), Some(a));
        assert_eq!(a.after(a.inverse()), Transform::IDENTITY);
        assert_eq!(a.inverse().after(a), Transform::IDENTITY);
        assert_eq!(a.mirrors(), determinant(a) < 0);
        for octant in 0..8 {
            assert_eq!(a.point(corner(octant), SIZE), corner(a.octant(octant)));
            for side in 0..6 {
                let on = |o: u8, side: u8| o >> (side / 2) & 1 == side & 1;
                assert_eq!(on(octant, side), on(a.octant(octant), a.side(side)));
            }
        }
        for &b in &all {
            let p = [1, 20, 300];
            assert_eq!(a.after(b).point(p, SIZE), a.point(b.point(p, SIZE), SIZE));
            for octant in 0..8 {
                assert_eq!(a.after(b).octant(octant), a.octant(b.octant(octant)));
            }
        }
    }
    assert!(Transform::from_code(48).is_none());
    assert!(Transform::new([0, 0, 1], [false; 3]).is_none());
}

#[test]
fn turning_a_model_keeps_its_volume() {
    let tetrahedron = PolygonModel {
        triangles: vec![
            [[0, 0, 0], [0, 9, 0], [5, 0, 0]],
            [[0, 0, 0], [5, 0, 0], [0, 0, 7]],
            [[0, 0, 0], [0, 0, 7], [0, 9, 0]],
            [[5, 0, 0], [0, 9, 0], [0, 0, 7]],
        ],
        ..Default::default()
    };
    // Six times the volume; a wrong winding would make it negative.
    let volume = |m: &PolygonModel| -> i64 {
        let triangles = m.triangles.iter().map(|t| {
            let [a, b, c] = t.map(|p| p.map(i64::from));
            (0..3)
                .map(|i| {
                    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                    a[i] * (b[j] * c[k] - b[k] * c[j])
                })
                .sum::<i64>()
        });
        triangles.sum()
    };
    assert_eq!(volume(&tetrahedron), 5 * 7 * 9);
    for by in Transform::all() {
        assert_eq!(volume(&tetrahedron.turned(by)), 5 * 7 * 9);
    }
}

#[test]
fn turned_and_shared_cells_look_the_same() {
    let mut random = random();
    let shapes = shapes();
    for _ in 0..40 {
        let cell = random_cell(3, &shapes, &all(), &mut random);
        let plain = look(cell.view(), Transform::IDENTITY);
        for by in Transform::all() {
            let turned = cell.turned(by);
            assert_eq!(
                look(turned.view(), Transform::IDENTITY),
                look(cell.view(), by)
            );
        }
        for symmetry in [Symmetry::None, Symmetry::Upright, Symmetry::All] {
            let shared = Pool::new(symmetry, symmetry).share(&cell);
            assert_eq!(look(shared.view(), Transform::IDENTITY), plain);
        }
    }
}

/// Every orientation in the pool's group ends in the same stored parts, and equal looks
/// in equal cells.
#[test]
fn a_pool_stores_one_form() {
    let mut random = random();
    let shapes = shapes();
    for (symmetry, group) in [
        (Symmetry::Upright, Transform::upright().collect::<Vec<_>>()),
        (Symmetry::All, all()),
    ] {
        for _ in 0..8 {
            let cell = random_cell(3, &shapes, &group, &mut random);
            let mut pool = Pool::new(symmetry, symmetry);
            pool.share(&cell);
            let size = (pool.models(), pool.groups());
            let mut seen: Vec<(Vec<Look>, Cell)> = Vec::new();
            for &by in &group {
                let turned = pool.share(&cell.turned(by));
                assert_eq!((pool.models(), pool.groups()), size);
                assert_eq!(pool.share(&turned), turned);
                let looks = look(turned.view(), Transform::IDENTITY);
                for (other, stored) in &seen {
                    assert_eq!(*other == looks, *stored == turned);
                }
                seen.push((looks, turned));
            }
        }
    }
}

#[test]
fn recursive_cells_are_stored_once_per_level() {
    let mut cell = Cell::new(Payload::Voxel(1));
    for _ in 0..40 {
        let children = std::array::from_fn(|i| {
            if i == 0 {
                Cell::default()
            } else {
                cell.clone()
            }
        });
        cell = Cell::with_children(Payload::Voxel(1), children);
    }
    let mut pool = Pool::new(Symmetry::None, Symmetry::None);
    let shared = pool.share(&cell);
    assert_eq!(pool.groups(), 40);
    let deep = Address::from_grid([(1 << 40) - 1; 3], 40).unwrap();
    assert_eq!(shared.get(&deep).unwrap().payload(), Payload::Voxel(1));
}

#[test]
fn edits_copy_shared_cells() {
    let mut random = random();
    let shapes = shapes();
    let part = Cell::with_children(
        Payload::Empty,
        std::array::from_fn(|_| random_cell(2, &shapes, &all(), &mut random)),
    );
    let flip = Transform::new([2, 1, 0], [true, false, false]).unwrap();
    let mut pool = Pool::new(Symmetry::All, Symmetry::All);
    let whole = pool.share(&Cell::with_children(
        Payload::Empty,
        std::array::from_fn(|i| {
            if i % 2 == 0 {
                part.clone()
            } else {
                part.turned(flip)
            }
        }),
    ));
    let before = look(whole.view(), Transform::IDENTITY);

    let mut edited = whole.clone();
    let child = &mut edited.children_mut().unwrap()[3];
    child.subdivide(|_| panic!("already split"))[6] = Cell::new(Payload::Voxel(77));
    let after = look(edited.view(), Transform::IDENTITY);
    assert_eq!(look(whole.view(), Transform::IDENTITY), before);
    let outside = |looks: &[Look]| {
        let kept = looks.iter().filter(|l| !l.0.starts_with(&[3, 6]));
        kept.cloned().collect::<Vec<_>>()
    };
    assert_eq!(outside(&after), outside(&before));
    let at = Address::root().child(3).unwrap().child(6).unwrap();
    assert_eq!(edited.get(&at).unwrap().payload(), Payload::Voxel(77));
}

#[test]
fn sweeping_forgets_unused_parts() {
    let mut random = random();
    let shapes = shapes();
    let mut pool = Pool::new(Symmetry::Upright, Symmetry::Upright);
    let kept = pool.share(&random_cell(3, &shapes, &all(), &mut random));
    pool.sweep();
    let size = (pool.models(), pool.groups());
    for _ in 0..20 {
        pool.share(&random_cell(3, &shapes, &all(), &mut random));
    }
    assert!(pool.groups() > size.1);
    pool.sweep();
    assert_eq!((pool.models(), pool.groups()), size);
    assert_eq!(pool.share(&kept), kept);
    drop(kept);
    pool.sweep();
    assert_eq!((pool.models(), pool.groups()), (0, 0));
}

#[test]
fn function_cells_are_leaves_for_now() {
    let function = Function {
        name: "hills".into(),
        version: 1,
        input: vec![7],
    };
    let flip = Transform::new([0, 1, 2], [true, false, false]).unwrap();
    let cell = Cell::with_function(Payload::Voxel(1), function.clone()).turned(flip);
    let mut pool = Pool::new(Symmetry::All, Symmetry::All);
    let mut shared = pool.share(&cell);
    assert_eq!(shared, cell);
    assert_eq!(shared.function(), Some((&function, flip)));
    assert!(shared.children().is_none() && shared.children_mut().is_none());
    assert_eq!(shared.function(), Some((&function, flip)));
    shared.subdivide(|_| Payload::Voxel(2));
    assert!(shared.function().is_none() && shared.children().is_some());
}
