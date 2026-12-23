//! What is solid in the demo's worlds, for [`atom_physics`], and the look of what is
//! thrown into them.

use std::collections::HashMap;

use atom_physics::{Ground, Loose, Shape, Solid};
use atom_render::{
    chunk::Mesher,
    mesh::{Mesh, Plant, Vertex},
    stored::Stored,
    stream::{Key, Source, lod_size},
};
use glam::{Vec3, Vec3Swizzles};

use crate::{
    grow::recipe::Recipe,
    plants::{
        self, Species, circle,
        models::{Forms, HABITS, rock, trunk},
    },
    world::Land,
};

/// Trunks end at this share of the plant's height, where leaves hide it. One walks and
/// throws through leaves.
const TRUNK: f32 = 0.45;

/// The huge world at its finest: what is drawn near the camera.
pub struct Huge<'a> {
    pub land: &'a mut Land,
    pub plants: &'a mut Trunks,
    /// Are there plants?
    pub grown: bool,
}

/// A world from a file.
pub struct File<'a> {
    pub stored: &'a mut Stored,
    pub size: f64,
}

fn key(lod: u8, chunk: [i32; 3]) -> Option<Key> {
    let inside = chunk.iter().all(|c| (0..1 << lod).contains(c));
    inside.then(|| (lod, chunk.map(|c| c as u32)))
}

/// The surface of a chunk that is `size` metres wide, see-through parts included.
fn surface(mesh: &Mesh, size: f64) -> Vec<[[f32; 3]; 3]> {
    let clear = &mesh.patches[mesh.patches.len() - mesh.clear..];
    let patches = mesh.surface().iter().chain(clear);
    let triangles = patches.flat_map(|p| p.triangles());
    triangles
        .map(|t| t.map(|p| p.map(|v| v * size as f32)))
        .collect()
}

impl Ground for Huge<'_> {
    fn size(&self) -> f64 {
        lod_size(crate::terrain::WORLD_METRES, self.land.finest())
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        let mesh = self.land.near(key(self.land.finest(), chunk)?)?;
        let plants = mesh.plants.iter().filter(|_| self.grown);
        Some(Solid {
            triangles: surface(&mesh, self.size()),
            fixed: plants.filter_map(|p| self.plants.solid(p)).collect(),
        })
    }
}

impl Ground for File<'_> {
    fn size(&self) -> f64 {
        lod_size(self.size, self.stored.finest())
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        let key = key(self.stored.finest(), chunk)?;
        let mesh = self.stored.load(key, &mut Mesher::default()).mesh?;
        Some(Solid {
            triangles: surface(&mesh, self.size()),
            fixed: Vec::new(),
        })
    }
}

/// How thick the trunks of the plants are, worked out when one is first met.
#[derive(Default)]
pub struct Trunks {
    forms: Forms,
    /// Radius in metres of each individual, by its form.
    known: HashMap<(usize, usize), f32>,
}

impl Trunks {
    pub fn new(forms: &Forms) -> Self {
        Self {
            forms: *forms,
            known: HashMap::new(),
        }
    }

    /// The solid part of a plant, if it has one, and where its middle is.
    fn solid(&mut self, plant: &Plant) -> Option<([f32; 3], Shape)> {
        let (species, variant) = plants::who(plant.model);
        let i = plant.instance;
        let [x, y, z] = i.position;
        if species == Species::Rock {
            let [cos, sin] = i.turn;
            let [mesh, ..] = rock(variant);
            let points = mesh.vertices.iter().map(|v| {
                let [x, y, z] = v.position;
                let [x, y, z] = [x * i.width, y * i.height, z * i.width];
                [cos * x - sin * z, y, sin * x + cos * z]
            });
            return Some((i.position, Shape::Hull(points.collect())));
        }
        let habit = HABITS.iter().position(|h| h.species == species)?;
        let share = match species {
            Species::Cactus => 0.9,
            Species::Shrub | Species::Fern | Species::Reed => return None,
            Species::Tuft | Species::Flower => return None,
            _ => TRUNK,
        };
        let forms = &self.forms;
        let radius = *self.known.entry((habit, variant)).or_insert_with(|| {
            let recipe: Recipe = forms.individual(habit, variant);
            trunk(&recipe, &HABITS[habit])
        });
        if radius <= 0.0 {
            return None;
        }
        // Its foot goes into the ground, which may slope.
        let half = HABITS[habit].height * i.height * share / 2.0 + 0.5;
        let radius = radius * i.width;
        Some(([x, y + half - 1.0, z], Shape::Post(half, radius)))
    }
}

/// What is thrown, one after another.
pub fn nth(n: usize) -> Shape {
    // Sizes differ a little.
    let size = 0.8 + 0.1 * (n * 7 % 5) as f32;
    match n % 3 {
        0 => Shape::Box([0.4 * size, 0.3 * size, 0.3 * size]),
        1 => Shape::Ball(0.35 * size),
        _ => Shape::Post(0.45 * size, 0.27 * size),
    }
}

const COLORS: [[f32; 3]; 6] = [
    [214.0, 92.0, 66.0],
    [236.0, 178.0, 62.0],
    [92.0, 156.0, 206.0],
    [232.0, 226.0, 212.0],
    [142.0, 104.0, 176.0],
    [96.0, 172.0, 122.0],
];

/// Triangles of something loose, with its middle at `at`.
pub fn draw(thing: &Loose, at: Vec3, into: &mut Vec<Vertex>) {
    let color = COLORS[thing.number * 5 % 6];
    let [x, y, z, w] = thing.turn;
    let axis = Vec3::new(x, y, z);
    let turned = |v: Vec3| {
        let t = 2.0 * axis.cross(v);
        v + w * t + axis.cross(t)
    };
    // Two tones show how it turns.
    let mut face = |points: [Vec3; 3], out: [Vec3; 3], dark: bool| {
        let [a, b, c] = points;
        let ahead = (b - a).cross(c - a).dot(out[0] + out[1] + out[2]) > 0.0;
        let order = if ahead { [0, 1, 2] } else { [0, 2, 1] };
        let [r, g, b] = color.map(|c| (c * if dark { 0.72 } else { 1.0 }) as u8);
        into.extend(order.map(|i| {
            let normal = turned(out[i].normalize_or(Vec3::Y)) * 127.0;
            Vertex {
                position: (at + turned(points[i])).to_array(),
                normal: [normal.x as i8, normal.y as i8, normal.z as i8, 0],
                color: [r, g, b, 255],
            }
        }));
    };
    match thing.shape {
        Shape::Box(half) => {
            let half = Vec3::from_array(*half);
            for side in 0..6 {
                let out = Vec3::from_array(patch_axis(side));
                let (u, v) = (out.yzx().abs(), out.zxy().abs());
                let corner = |a: f32, b: f32| (out + u * a + v * b) * half;
                let [a, b, c, d] =
                    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| corner(a, b));
                face([a, b, c], [out; 3], side < 2);
                face([a, c, d], [out; 3], side < 2);
            }
        }
        Shape::Ball(radius) => {
            for (i, [a, b, c]) in plants::icosahedron().into_iter().enumerate() {
                let [d, e, f] = [a + b, b + c, c + a].map(|p| p.normalize());
                for t in [[a, d, f], [d, b, e], [f, e, c], [d, e, f]] {
                    face(t.map(|p| p * *radius), t, i % 2 == 0);
                }
            }
        }
        Shape::Post(half, radius) => {
            const SIDES: usize = 12;
            let around = |i: usize| {
                let p = circle(i as f32 / SIDES as f32);
                Vec3::new(p.x, 0.0, p.y)
            };
            let up = Vec3::Y * *half;
            for i in 0..SIDES {
                let (p, q) = (around(i), around(i + 1));
                let [a, b] = [p, q].map(|p| p * *radius);
                face([a - up, b - up, b + up], [p, q, q], i % 6 < 3);
                face([a - up, b + up, a + up], [p, q, p], i % 6 < 3);
                for up in [up, -up] {
                    face([up, a + up, b + up], [up; 3], true);
                }
            }
        }
        // Only what is fixed has this shape, and the renderer draws that.
        Shape::Hull(_) => {}
    }
}

fn patch_axis(side: usize) -> [f32; 3] {
    let mut axis = [0.0; 3];
    axis[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
    axis
}
