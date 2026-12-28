//! Checks of worlds from files.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use lohko::{Address, IoWorld, Link, Octree, Symmetry, sha256};

use super::{Outcome, Random};
use crate::{
    mesh::Mesh,
    patch::{self, CHUNK_CELLS, CHUNK_LEVELS, Moved, Patch, STEPS},
    scene::{PALETTE, Scene},
    stored::Stored,
    stream::{Key, Sink, Stream},
    whole,
};

/// 64 cells of 12.5 cm a side, written by Holodeck.
pub const HUT: &[u8] = include_bytes!("hut.world");

/// Boxes that the hut was made from, each over those before: low and high corners.
const BOXES: [([u64; 3], [u64; 3], Option<u16>); 6] = [
    ([0, 0, 0], [64, 4, 64], Some(1)),
    ([16, 4, 16], [48, 24, 48], Some(2)),
    ([18, 4, 18], [46, 22, 46], None),
    ([28, 4, 16], [36, 18, 18], None),
    ([16, 10, 26], [18, 18, 38], Some(GLASS)),
    ([14, 24, 14], [50, 26, 50], Some(3)),
];
const GLASS: u16 = 4;

fn material([x, y, z]: [u64; 3]) -> Option<u16> {
    let holds = |(low, high, _): &&([u64; 3], [u64; 3], Option<u16>)| {
        [x, y, z]
            .iter()
            .enumerate()
            .all(|(a, v)| (low[a]..high[a]).contains(v))
    };
    BOXES.iter().rev().find(holds).and_then(|b| b.2)
}

fn cells() -> impl Iterator<Item = [u64; 3]> {
    (0..64 * 64 * 64).map(|i| [i % 64, i / 64 % 64, i / 4096])
}

pub fn opens() -> Outcome {
    let mut tree = Octree::new(Symmetry::None);
    let world = IoWorld::load(&mut tree, HUT)?;
    equal!((world.level, world.unit, world.materials.len()), (3, -3, 5));
    equal!(world.materials[GLASS as usize], [150, 190, 220, 120]);
    for cell in cells() {
        let address = Address::from_grid(cell, 6).unwrap();
        let link = tree.get(world.root, &address);
        ensure!(tree.material(link) == material(cell), "{cell:?} is wrong");
    }
    Ok(format!("64 cells a side in {} nodes", tree.len()))
}

pub fn refuses() -> Outcome {
    let load = |file: &[u8]| IoWorld::load(&mut Octree::new(Symmetry::None), file).err();
    let mut random = Random::default();
    for _ in 0..300 {
        let mut file = HUT.to_vec();
        let at = random.below(file.len() as u32) as usize;
        file[at] ^= 1 << random.below(8);
        ensure!(load(&file).is_some(), "a change at {at} passes");
        let length = random.below(HUT.len() as u32) as usize;
        ensure!(load(&HUT[..length]).is_some(), "{length} bytes pass");
    }
    ensure!(load(&[HUT, &[0]].concat()).is_some(), "bytes at the end");

    // Files whose ids are right, but not what they hold.
    let pack = |objects: &[&[u8]]| {
        let mut file = b"IOWORLD1".to_vec();
        file.extend(sha256(objects[0]));
        file.extend((objects.len() as u32).to_le_bytes());
        for object in objects {
            file.extend(sha256(object));
            file.extend((object.len() as u32).to_le_bytes());
            file.extend(*object);
        }
        file
    };
    let root = |levels: &[u8], voxels: &[u8]| {
        let mut root = vec![2, 1];
        root.extend(levels);
        root.extend([0; 32]);
        root.extend(b"\x01\x08material");
        root.extend(sha256(voxels));
        root
    };
    let world = |levels: &[u8], voxels: &[u8]| load(&pack(&[&root(levels, voxels), voxels]));
    // Levels are zigzag: 2 is 1, 1 is -1.
    let whole = [1, 2, 1, 5, 0];
    equal!(world(&[2, 0], &whole), None);
    equal!(world(&[2, 0], &[1, 2, 2, 1, 1, 5, 0]), None);
    let alike = [&[1, 2, 2, 255][..], &[1, 5, 0].repeat(8)].concat();
    let deep = [&[1, 32, 2, 1, 8][..], &[7; 32], &[0; 23]].concat();
    for (levels, voxels, what) in [
        (&[2, 0][..], &[1, 4, 1, 5, 0][..], "another level"),
        (&[2, 0], &[1, 2, 0, 0], "bytes after a cell"),
        (&[2, 0], &[1, 2, 2, 0], "a cell divided into nothing"),
        (&[2, 0], &alike, "a cell divided into the same"),
        (&[2, 0], &[1, 2, 2, 1, 0], "an empty cell that is written"),
        (&[2, 0], &[1, 2, 7, 0, 0], "a shaped cell"),
        (&[2, 0], &[1, 2, 99], "an unknown cell"),
        (&[2, 2], &[1, 2, 2, 1, 1, 5, 0], "cells below the smallest"),
        (&[0, 2], &[1, 0, 1, 5, 0], "a root below the smallest"),
        (&[32, 0], &deep, "too many levels"),
        (&[130, 0, 0], &whole, "a level in a longer form"),
        (&[255, 255, 255, 255, 15, 0], &whole, "a level far away"),
        (&[255, 255, 255, 255, 255, 0], &whole, "a level without end"),
        (&[6, 0], &[1, 6, 2, 1, 2, 1, 1, 5, 0], "a cell not apart"),
    ] {
        ensure!(world(levels, voxels).is_some(), "{what} passes");
    }
    let lone = root(&[2, 0], &whole);
    ensure!(load(&pack(&[&lone])).is_some(), "a missing object passes");
    Ok("300 changed bits, 300 cuts and 16 made-up files".into())
}

pub fn hashes() -> Outcome {
    let long = [b'a'; 1000];
    for (bytes, starts) in [
        (&b""[..], 0xe3b0_c442_98fc_1c14),
        (b"abc", 0xba78_16bf_8f01_cfea),
        (&long[..56], 0xb354_39a4_ac6f_0948),
        (&long[..64], 0xffe0_54fe_7ae0_cb6d),
        (&long, 0x41ed_ece4_2d63_e8d9),
    ] {
        let id = sha256(bytes);
        equal!(u64::from_be_bytes(id[..8].try_into().unwrap()), starts);
    }
    Ok("5 texts, around the size of a block too".into())
}

/// A scene as a world of 256 cells a side.
pub fn stored(scene: Scene) -> Stored {
    let (tree, root) = scene.build(8);
    Stored {
        tree,
        root,
        clear: Link::EMPTY,
        palette: PALETTE.to_vec(),
        finest: 8 - CHUNK_LEVELS,
        merge: true,
        whole: false,
    }
}

/// Volumes that the surfaces of the drawn chunks and their glass close in.
#[derive(Default)]
struct Volumes(HashMap<Key, [f64; 2]>);

impl Sink for Volumes {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let size = 0.5f64.powi(key.0.into());
        let corner = DVec3::from_array(key.1.map(f64::from));
        let volume = |patches: &[Patch]| {
            let triangles = patches.iter().flat_map(|p| p.triangles());
            let volumes = triangles.map(|t| {
                let [a, b, c] = t.map(|p| (Vec3::from_array(p).as_dvec3() + corner) * size * 64.0);
                a.dot(b.cross(c)) / 6.0
            });
            volumes.sum::<f64>()
        };
        let glass = mesh.patches.len() - mesh.clear - mesh.seas;
        let both = [volume(mesh.surface()), volume(&mesh.patches[glass..])];
        self.0.insert(key, both);
    }

    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

pub fn glass() -> Outcome {
    let (mut stored, size) = Stored::from_io(HUT)?;
    equal!((size, stored.finest), (8.0, 1));
    equal!(stored.bounds(), [[0; 3], [64, 26, 64]]);
    ensure!(stored.root != Link::EMPTY && stored.clear != Link::EMPTY);
    let (mut stream, mut volumes) = (Stream::new(size), Volumes::default());
    stream.update(&mut stored, DVec3::ZERO, 1e9, None, None, &mut volumes);
    let drawn = stream.drawn.iter().filter_map(|k| volumes.0.get(k));
    let sum = drawn.fold([0.0; 2], |[a, b], [c, d]| [a + c, b + d]);
    let count = |glass: bool| {
        let of = cells().filter(|c| material(*c).is_some_and(|m| (m == GLASS) == glass));
        of.count() as f64
    };
    for (drawn, wanted) in sum.into_iter().zip([count(false), count(true)]) {
        ensure!((drawn - wanted).abs() < 0.05, "{drawn} cells, not {wanted}");
    }
    Ok(format!(
        "{} cells, and {} of glass",
        count(false),
        count(true)
    ))
}

/// How often each square of a cell's size is covered, by its corner, its span and its
/// colour. Pieces that are not made of such squares count as they are.
type Cover = HashMap<([[i32; 3]; 3], [u8; 3]), u32>;

/// `cells` is how many the patches' own space is wide.
fn cover(patches: &[Patch], cells: i32) -> Cover {
    let mut cover = Cover::new();
    for patch in patches {
        let steps = |p: [f32; 3]| p.map(|v| (v * (cells * STEPS) as f32) as i32);
        let [[a, b, c], [_, _, d]] = patch.triangles().map(|t| t.map(steps));
        let minus = |p: [i32; 3], q: [i32; 3]| [0, 1, 2].map(|i| p[i] - q[i]);
        let (along, up) = (minus(b, a), minus(d, a));
        let straight = |v: [i32; 3]| {
            let count = v.iter().filter(|v| **v != 0).count();
            count == 1 && v.iter().all(|v| v % STEPS == 0)
        };
        let square = minus(c, b) == up && straight(along) && straight(up);
        if !square {
            for t in [[a, b, c], [a, c, d]] {
                *cover.entry((t, patch.color())).or_default() += 1;
            }
            continue;
        }
        // Cut along both, and written from the lowest corner, with the way it faces.
        let long = |v: [i32; 3]| v.iter().map(|v| v.abs()).sum::<i32>() / STEPS;
        let face = [0, 1, 2].map(|i| {
            let [j, k] = [(i + 1) % 3, (i + 2) % 3];
            (along[j] as i64 * up[k] as i64 - along[k] as i64 * up[j] as i64).signum() as i32
        });
        let low = [0, 1, 2].map(|i| a[i].min(c[i]));
        for m in 0..long(along) {
            for n in 0..long(up) {
                let at = [0, 1, 2].map(|i| {
                    low[i] + m * along[i].signum().abs() * STEPS + n * up[i].signum().abs() * STEPS
                });
                *cover
                    .entry(([at, face, [0; 3]], patch.color()))
                    .or_default() += 1;
            }
        }
    }
    cover
}

/// What the surface, each apron, the lids and the glass of each chunk cover, and the
/// number of patches.
#[derive(Default)]
struct Covers(HashMap<Key, Vec<Cover>>, usize);

impl Sink for Covers {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let mut rest = &mesh.patches[..];
        let counts = [
            &[mesh.surface().len()],
            &mesh.aprons[..],
            &[mesh.clear, mesh.seas],
        ]
        .concat();
        let covers = counts.into_iter().map(|count| {
            let (part, others) = rest.split_at(count);
            rest = others;
            cover(part, CHUNK_CELLS as i32)
        });
        self.0.insert(key, covers.collect());
        self.1 += mesh.patches.len();
    }

    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

pub fn merges() -> Outcome {
    let mut said = Vec::new();
    for (name, make) in [
        (
            "hut",
            (|| Stored::from_io(HUT).unwrap().0) as fn() -> Stored,
        ),
        ("shapes", || stored(Scene::Shapes)),
        ("world", || stored(Scene::World)),
    ] {
        let run = |merge: bool| {
            let (mut stored, mut covers) = (make(), Covers::default());
            (stored.merge, stored.whole) = (merge, false);
            let (mut stream, eye) = (Stream::new(1.0), DVec3::new(0.2, 0.3, 0.2));
            stream.update(&mut stored, eye, 40.0, None, None, &mut covers);
            covers
        };
        let (apart, merged) = (run(false), run(true));
        ensure!(apart.0 == merged.0, "{name} is covered in another way");
        ensure!(merged.1 < apart.1, "{name} has as many patches");
        said.push(format!("{name}: {} instead of {}", merged.1, apart.1));
    }

    // Walls side by side: alike, with ends that move, and longer.
    let moves = [[0.0; 3], [0.25, 0.0, 0.0]].map(Moved::new);
    let walls = |ends: [usize; 2], length: i32| -> Vec<Patch> {
        let ends = ends.map(|i| moves[i]);
        let cells = (3..6).map(|x| [x, 7, 9]);
        let sides = cells.flat_map(|cell| (0..4).map(move |edge| (cell, 3, edge)));
        sides
            .map(|side| Patch::wall(side, ends, 2, length, false, [0.0, 1.0, 0.0], [9; 3]))
            .collect()
    };
    let apart = [walls([0, 0], 1), walls([0, 1], 1), walls([1, 0], 2)].concat();
    let mut merged = apart.clone();
    patch::merge(&mut merged);
    ensure!(
        cover(&apart, 32) == cover(&merged, 32),
        "walls are covered in another way"
    );
    ensure!(merged.len() < apart.len(), "no walls are put together");
    Ok(said.join(", "))
}

/// All that can be seen of a world, drawn at once, against a look at each side of each
/// of its cells.
pub fn wholes() -> Outcome {
    ensure!(
        whole::surface(&Octree::new(Symmetry::None), Link::EMPTY, 11, &|_| [0; 3]).is_none(),
        "too large a world is drawn at once"
    );
    // The lower half of the widest world is a box: a rectangle for each side.
    let mut tree = Octree::new(Symmetry::None);
    let solid = tree.solid(1);
    let half =
        tree.branch([0, 1, 2, 3, 4, 5, 6, 7].map(|i| if i & 2 == 0 { solid } else { Link::EMPTY }));
    let sides = whole::surface(&tree, half, whole::LEVELS, &|_| [0; 3]).ok_or("no box")?;
    let area: f32 = sides
        .iter()
        .flat_map(|side| side.triangles())
        .map(|[a, b, c]| [a, b, c].map(Vec3::from_array))
        .map(|[a, b, c]| (b - a).cross(c - a).length() / 2.0)
        .sum();
    ensure!(
        sides.len() == 6 && (area - 4.0).abs() < 1e-5,
        "a box has {} sides, {area} in all",
        sides.len()
    );
    let mut said = Vec::new();
    let mixed = || {
        // Cubes of all sizes and three materials, with large ones and empty space.
        let mut random = 7u32;
        let (mut tree, mut root) = (Octree::new(Symmetry::None), Link::EMPTY);
        for i in 0..500u32 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let lod = 2 + (i % 5) as u8;
            let at = [27, 20, 13].map(|by| (random >> by & ((1 << lod) - 1)) as u64);
            let link = match random >> 8 & 3 {
                0 => Link::EMPTY,
                material => tree.solid(material as u16),
            };
            root = tree.set(root, &Address::from_grid(at, lod).unwrap(), link);
        }
        (tree, root)
    };
    let hut = Stored::from_io(HUT).unwrap().0;
    let hut_levels = hut.finest + CHUNK_LEVELS;
    let (mixed, mixed_root) = mixed();
    for (name, tree, root, levels) in [
        ("hut", &hut.tree, hut.root, hut_levels),
        ("glass", &hut.tree, hut.clear, hut_levels),
        ("cubes", &mixed, mixed_root, 6),
    ] {
        let color = |material: u16| [material as u8, 1, 2];
        let patches = whole::surface(tree, root, levels, &color).ok_or("it is not drawn")?;
        let size = 1 << levels;
        let material = |at: [i32; 3]| {
            let inside = at.iter().all(|v| (0..size).contains(v));
            let place = || Address::from_grid(at.map(|v| v as u64), levels).unwrap();
            inside
                .then(|| tree.material(tree.get(root, &place())))
                .flatten()
        };
        let mut sides = Cover::new();
        for i in 0..size * size * size {
            let cell = [i % size, i / size % size, i / size / size];
            let Some(own) = material(cell) else {
                continue;
            };
            for side in 0..6 {
                let (axis, up) = (side / 2, side as i32 % 2);
                let mut beside = cell;
                beside[axis] += 2 * up - 1;
                if material(beside).is_none() {
                    let (mut at, mut face) = (cell.map(|v| v * STEPS), [0; 3]);
                    at[axis] += up * STEPS;
                    face[axis] = 2 * up - 1;
                    sides.insert(([at, face, [0; 3]], color(own)), 1);
                }
            }
        }
        ensure!(!sides.is_empty(), "{name} has no sides");
        ensure!(
            cover(&patches, size) == sides,
            "{name} is covered in another way"
        );
        said.push(format!(
            "{name}: {} for {} sides",
            patches.len(),
            sides.len()
        ));
    }
    Ok(said.join(", "))
}
