//! Blocks that are not there yet, drawn over the world.

use std::collections::HashSet;

use egui::{Color32, Mesh, Painter, Pos2, Shape};
use glam::DVec3;
use lohko_app::{Brick, place::Frame};

use crate::{levels::VOXELS, shapes::Voxel, view::Lens};

/// Sides that are drawn. Of more, those that are nearest.
const MOST: usize = 12_000;
/// More blocks are drawn as their box alone.
const MOST_BRICKS: usize = 250_000;

struct Side {
    at: Voxel,
    level: u8,
    axis: usize,
    /// Does it look towards larger numbers?
    up: bool,
    colour: [u8; 3],
}

/// The outer sides of blocks, from 0.
#[derive(Default)]
pub struct Ghost(Vec<Side>);

impl Ghost {
    pub fn new(bricks: &[Brick], colour: impl Fn(u16) -> [u8; 3]) -> Self {
        if bricks.len() > MOST_BRICKS {
            return Self::default();
        }
        let there: HashSet<(u8, Voxel)> = bricks.iter().map(|b| (b.level, b.at)).collect();
        let mut all = Vec::new();
        for brick in bricks {
            let colour = colour(brick.number);
            for axis in 0..3 {
                for up in [false, true] {
                    let mut next = brick.at;
                    next[axis] += if up { 1 } else { -1 } << brick.level;
                    if !there.contains(&(brick.level, next)) {
                        all.push(Side {
                            at: brick.at,
                            level: brick.level,
                            axis,
                            up,
                            colour,
                        });
                    }
                }
            }
        }
        Self(all)
    }

    /// With its 0 at a place in a layer.
    pub fn draw(&self, painter: &Painter, lens: &Lens, frame: &Frame, at: Voxel, alpha: f32) {
        let own = DVec3::from(frame.seen(lens.eye.to_array())) * VOXELS;
        let eye: DVec3 = own - DVec3::from(at.map(f64::from));
        let eye = eye.to_array();
        let mut seen: Vec<(f64, &Side)> = self
            .0
            .iter()
            .filter_map(|side| {
                let wide = f64::from(1 << side.level);
                let plane = f64::from(side.at[side.axis]) + if side.up { wide } else { 0.0 };
                let faces = (eye[side.axis] > plane) == side.up && eye[side.axis] != plane;
                let far = |a: usize| (f64::from(side.at[a]) + wide / 2.0 - eye[a]).powi(2);
                faces.then(|| (far(0) + far(1) + far(2), side))
            })
            .collect();
        if seen.len() > MOST {
            seen.select_nth_unstable_by(MOST, |a, b| a.0.total_cmp(&b.0));
            seen.truncate(MOST);
        }
        seen.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut mesh = Mesh::default();
        for (_, side) in seen {
            let wide = 1 << side.level;
            let (u, v) = ((side.axis + 1) % 3, (side.axis + 2) % 3);
            let corner = |i: usize| {
                let mut c: Voxel = std::array::from_fn(|a| side.at[a] + at[a]);
                c[side.axis] += if side.up { wide } else { 0 };
                c[u] += if i == 1 || i == 2 { wide } else { 0 };
                c[v] += if i >= 2 { wide } else { 0 };
                lens.at(to_world(frame, c))
            };
            let all: Option<Vec<Pos2>> = (0..4).map(corner).collect();
            let Some(all) = all else { continue };
            if !all.iter().any(|p| lens.rect.contains(*p)) {
                continue;
            }
            let light = match (side.axis, side.up) {
                (1, true) => 1.12,
                (1, false) => 0.55,
                (0, _) => 0.82,
                _ => 0.95,
            };
            let [r, g, b] = side.colour.map(|c| (f32::from(c) * light).min(255.0) as u8);
            let colour = Color32::from_rgb(r, g, b).gamma_multiply(alpha);
            let first = mesh.vertices.len() as u32;
            all.into_iter().for_each(|p| mesh.colored_vertex(p, colour));
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// A corner of voxels in a layer, in the world.
pub fn to_world(frame: &Frame, at: Voxel) -> DVec3 {
    frame.put(at.map(|v| f64::from(v) / VOXELS)).into()
}
