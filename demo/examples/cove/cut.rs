//! Ways to cut the same samples into triangles.

use std::{collections::HashMap, thread};

use glam::{DMat3, DVec3, IVec3, Vec3, dvec3, ivec3};
use lohko::{Link, Octree, Symmetry};
use lohko_render::{contour, mesh::View};

use crate::land::{Land, Material};

/// Between samples, in metres.
pub const STEP: f64 = 0.25;
/// Samples along each axis.
pub const SIDE: IVec3 = ivec3(256, 64, 224);
/// Where the first is.
pub const FROM: DVec3 = dvec3(-32.0, -2.0, -40.0);

pub struct Samples {
    /// How far each is into the ground, in metres, and its material.
    all: Vec<(f32, Material)>,
}

pub struct Triangle {
    pub corners: [u32; 3],
    pub material: Material,
}

#[derive(Default)]
pub struct Surface {
    pub places: Vec<Vec3>,
    pub triangles: Vec<Triangle>,
}

fn index(at: IVec3) -> usize {
    ((at.z * SIDE.y + at.y) * SIDE.x + at.x) as usize
}

fn place(at: DVec3) -> DVec3 {
    FROM + at * STEP
}

const AXES: [IVec3; 3] = [IVec3::X, IVec3::Y, IVec3::Z];

impl Samples {
    pub fn new(land: &Land) -> Self {
        let threads = thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1)) as i32;
        let slab = |n: i32| {
            let (from, to) = (SIDE.z * n / threads, SIDE.z * (n + 1) / threads);
            let mut out = Vec::new();
            for z in from..to {
                for y in 0..SIDE.y {
                    for x in 0..SIDE.x {
                        let (depth, material) = land.at(place(ivec3(x, y, z).as_dvec3()));
                        out.push((depth as f32, material));
                    }
                }
            }
            out
        };
        let all = thread::scope(|scope| {
            let slabs: Vec<_> = (0..threads).map(|n| scope.spawn(move || slab(n))).collect();
            slabs.into_iter().flat_map(|s| s.join().unwrap()).collect()
        });
        Self { all }
    }

    fn at(&self, at: IVec3) -> (f32, Material) {
        self.all[index(at.clamp(IVec3::ZERO, SIDE - 1))]
    }

    /// The way out of the ground, only from the samples around a place between two.
    fn slope(&self, low: IVec3, high: IVec3, t: f64) -> DVec3 {
        let at = |s: IVec3| {
            let along = |by: IVec3| f64::from(self.at(s - by).0 - self.at(s + by).0);
            dvec3(along(IVec3::X), along(IVec3::Y), along(IVec3::Z))
        };
        at(low).lerp(at(high), t).normalize_or(DVec3::Y)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Corners {
    /// In the middle of where the surface crosses the cell.
    Middle,
    /// Where the planes of the surface meet, if there is rock, or else in the middle.
    ByMaterial,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Known {
    /// Each crossing has its exact place and direction.
    Planes,
    /// Both are worked out from the depths of the samples.
    Depths,
}

struct Crossing {
    at: DVec3,
    normal: DVec3,
    material: Material,
}

/// Where planes meet: least squares, held to the middle where they leave it open.
fn meet(crossings: &[&Crossing]) -> DVec3 {
    let middle = crossings.iter().map(|c| c.at).sum::<DVec3>() / crossings.len() as f64;
    let mut turn = DMat3::from_diagonal(DVec3::splat(0.03));
    let mut toward = DVec3::ZERO;
    for c in crossings {
        let n = c.normal;
        turn += DMat3::from_cols(n * n.x, n * n.y, n * n.z);
        toward += n * n.dot(c.at - middle);
    }
    middle + turn.inverse() * toward
}

/// A corner in each cell of eight samples that the surface crosses, and a face for each edge
/// between a sample in the ground and one in the air.
pub fn dual(samples: &Samples, land: &Land, corners: Corners, known: Known) -> Surface {
    let mut crossings = Vec::new();
    let mut edges = Vec::new();
    let mut in_cell: HashMap<IVec3, Vec<u32>> = HashMap::new();
    let around = |axis: usize| {
        let (u, v) = (AXES[(axis + 1) % 3], AXES[(axis + 2) % 3]);
        [-u - v, -v, IVec3::ZERO, -u]
    };
    for z in 1..SIDE.z - 1 {
        for y in 1..SIDE.y - 1 {
            for x in 1..SIDE.x - 1 {
                let low = ivec3(x, y, z);
                let (d0, m0) = samples.at(low);
                for (axis, along) in AXES.into_iter().enumerate() {
                    let high = low + along;
                    let (d1, m1) = samples.at(high);
                    if (d0 > 0.0) == (d1 > 0.0) {
                        continue;
                    }
                    let mut t = f64::from(d0 / (d0 - d1));
                    let ways = [low, high].map(|s| place(s.as_dvec3()));
                    let mut normal = DVec3::Y;
                    if known == Known::Planes {
                        let (mut from, mut to) = (0.0, 1.0);
                        for _ in 0..10 {
                            t = (from + to) / 2.0;
                            let inside = land.depth(ways[0].lerp(ways[1], t)) > 0.0;
                            if inside == (d0 > 0.0) {
                                from = t
                            } else {
                                to = t
                            }
                        }
                        normal = land.normal(ways[0].lerp(ways[1], t));
                    } else {
                        normal = samples.slope(low, high, t).normalize_or(normal);
                    }
                    let n = crossings.len() as u32;
                    crossings.push(Crossing {
                        at: ways[0].lerp(ways[1], t),
                        normal,
                        material: if d0 > 0.0 { m0 } else { m1 },
                    });
                    edges.push((low, axis, d0 > 0.0));
                    for by in around(axis) {
                        in_cell.entry(low + by).or_default().push(n);
                    }
                }
            }
        }
    }
    let mut out = Surface::default();
    let mut corner_of = HashMap::new();
    let mut soft = Vec::new();
    for (cell, all) in &in_cell {
        let all: Vec<&Crossing> = all.iter().map(|n| &crossings[*n as usize]).collect();
        let hard = all.iter().any(|c| c.material == Material::Rock);
        let at = if hard && corners == Corners::ByMaterial {
            meet(&all)
        } else {
            all.iter().map(|c| c.at).sum::<DVec3>() / all.len() as f64
        };
        let low = place(cell.as_dvec3());
        corner_of.insert(*cell, out.places.len() as u32);
        out.places.push(at.clamp(low, low + STEP).as_vec3());
        soft.push(!hard || corners == Corners::Middle);
    }
    let mut beside = vec![(Vec3::ZERO, 0.0f32); out.places.len()];
    for (crossing, (low, axis, up)) in crossings.iter().zip(&edges) {
        let mut face = around(*axis).map(|by| corner_of[&(*low + by)]);
        if !up {
            face.reverse();
        }
        for k in 0..4 {
            let (a, b) = (face[k] as usize, face[(k + 1) % 4] as usize);
            for (a, b) in [(a, b), (b, a)] {
                beside[a].0 += out.places[b];
                beside[a].1 += 1.0;
            }
        }
        // The diagonal that bends the least.
        let [a, b, c, d] = face.map(|n| out.places[n as usize]);
        let bend = |n: Vec3, m: Vec3| n.normalize_or_zero().dot(m.normalize_or_zero());
        let ac = bend((b - a).cross(c - a), (c - a).cross(d - a));
        let bd = bend((c - b).cross(d - b), (d - b).cross(a - b));
        let [a, b, c, d] = face;
        let two = if ac >= bd {
            [[a, b, c], [a, c, d]]
        } else {
            [[b, c, d], [b, d, a]]
        };
        let material = crossing.material;
        out.triangles
            .extend(two.map(|corners| Triangle { corners, material }));
    }
    // What is soft gives way to what is beside it.
    for ((at, soft), (sum, count)) in out.places.iter_mut().zip(soft).zip(beside) {
        if soft && count > 0.0 {
            *at = at.lerp(sum / count, 0.5);
        }
    }
    out
}

/// What Lohko draws today: the same land in an octree, cut by the engine.
pub fn today(land: &Land, smooth: f32) -> Surface {
    const LEVELS: u8 = 8;
    let wide = SIDE + 1;
    let threads = 16;
    let slab = |n: i32| {
        let (from, to) = (wide.z * n / threads, wide.z * (n + 1) / threads);
        let mut out = Vec::new();
        for z in from..to {
            for y in 0..wide.y {
                for x in 0..wide.x {
                    out.push(land.depth(place(ivec3(x, y, z).as_dvec3() - 0.5)));
                }
            }
        }
        out
    };
    let depths: Vec<f64> = thread::scope(|scope| {
        let slab = &slab;
        let slabs: Vec<_> = (0..threads).map(|n| scope.spawn(move || slab(n))).collect();
        slabs.into_iter().flat_map(|s| s.join().unwrap()).collect()
    });
    let mut tree = Octree::new(Symmetry::None);
    let mut cell = |tree: &mut Octree, at: IVec3| {
        if at.cmpge(SIDE).any() {
            return Link::EMPTY;
        }
        let corner = |i: i32| {
            let c = at + ivec3(i & 1, i >> 1 & 1, i >> 2);
            depths[((c.z * wide.y + c.y) * wide.x + c.x) as usize]
        };
        let eight = [0, 1, 2, 3, 4, 5, 6, 7].map(corner);
        if eight.iter().all(|d| *d <= 0.0) {
            return Link::EMPTY;
        }
        let middle = place(at.as_dvec3());
        // A cell that is mostly air has the material of the ground in it.
        let deepest = (0..8)
            .max_by(|a, b| eight[*a].total_cmp(&eight[*b]))
            .unwrap() as i32;
        let toward = ivec3(deepest & 1, deepest >> 1 & 1, deepest >> 2).as_dvec3() - 0.5;
        let (depth, own) = land.at(middle);
        let material = if depth > 0.0 {
            own
        } else {
            land.at(middle + toward * STEP).1
        } as u16;
        if eight.iter().all(|d| *d >= 0.0) {
            return tree.solid(material);
        }
        let mut out = DVec3::ZERO;
        for (i, depth) in eight.iter().enumerate() {
            let way = ivec3(i as i32 & 1, i as i32 >> 1 & 1, i as i32 >> 2) * 2 - 1;
            out -= way.as_dvec3() * *depth / 4.0;
        }
        let mean = eight.iter().sum::<f64>() / 8.0;
        let point = DVec3::splat(0.5) + out * mean / out.length_squared().max(1e-9);
        tree.plane(point.to_array(), out.to_array(), material)
    };
    fn branch(
        tree: &mut Octree,
        at: IVec3,
        size: i32,
        cell: &mut impl FnMut(&mut Octree, IVec3) -> Link,
    ) -> Link {
        if size == 1 {
            return cell(tree, at);
        }
        let half = size / 2;
        let children = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
            branch(
                tree,
                at + ivec3(i & 1, i >> 1 & 1, i >> 2) * half,
                half,
                cell,
            )
        });
        tree.branch(children)
    }
    let root = branch(&mut tree, IVec3::ZERO, 1 << LEVELS, &mut cell);
    let palette = [[0; 3], [1; 3], [2; 3]];
    let view = View {
        palette: &palette,
        eye: Vec3::ZERO,
        max_lod: LEVELS,
        detail: 0.0,
        tint_lod: false,
        outlines: false,
        smooth,
    };
    let mesh = contour::build(&tree, root, &view);
    let scale = STEP * f64::from(1 << LEVELS);
    let from = place(DVec3::splat(-0.5));
    // Corners of polygons beside each other are one.
    let mut known = HashMap::new();
    let mut out = Surface::default();
    let mut corner = |n: u32| {
        let p = Vec3::from_array(mesh.vertices[n as usize].position).as_dvec3() * scale + from;
        *known
            .entry((p * 2000.0).round().as_ivec3())
            .or_insert_with(|| {
                out.places.push(p.as_vec3());
                out.places.len() as u32 - 1
            })
    };
    let triangles = mesh.indices.chunks(3).map(|t| Triangle {
        corners: [corner(t[0]), corner(t[1]), corner(t[2])],
        material: Material::ALL[mesh.vertices[t[0] as usize].color[0] as usize],
    });
    let triangles: Vec<_> = triangles.collect();
    out.triangles = triangles;
    out
}
