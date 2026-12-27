//! Small pictures of forms, made without a GPU: for lists to choose from.

use glam::Vec3;

use super::{Grid, PALETTE};

/// RGBA rows, top first, `side` pixels wide and high. Follows a ray per pixel through
/// the voxels, with shadows from the sun. What is lower than `ground` is under it; the
/// cube's side is 1.
pub fn picture(grid: &Grid, side: usize, ground: f32) -> Vec<u8> {
    let cells = grid.side() as f32;
    let eye = Vec3::new(1.35, 0.95, 2.1) * cells;
    let ahead = (Vec3::new(0.5, 0.45, 0.5) * cells - eye).normalize();
    let right = ahead.cross(Vec3::Y).normalize();
    let up = right.cross(ahead);
    // What stands on the ground has nothing to show below it.
    let view = if ground > 0.0 { 0.62 } else { 0.72 };
    let sun = Vec3::new(0.35, 0.8, 0.5).normalize();
    let light = |at: Vec3, normal: Vec3| {
        let lit = normal.dot(sun).max(0.0);
        let shadow = lit > 0.0 && march(grid, at + normal * 0.01, sun).is_some();
        0.5 + 0.12 * normal.y + if shadow { 0.0 } else { 0.55 * lit }
    };
    let mut pixels = Vec::with_capacity(side * side * 4);
    for (y, x) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))) {
        let [u, v] = [x as f32, (side - y) as f32].map(|p| (p / side as f32 - 0.5) * view);
        let ray = (ahead + right * u + up * v).normalize();
        let level = ground * cells;
        let first = march(grid, eye, ray).filter(|(at, ..)| at.y >= level - 0.01);
        let color = if let Some((at, normal, material)) = first {
            let light = light(at, normal);
            PALETTE[material as usize].map(|c| c as f32 * light)
        } else {
            let at = eye + ray * ((level - eye.y) / ray.y);
            let meadow = ray.y < 0.0 && (at / cells - 0.5).abs().max_element() < 0.75;
            if meadow {
                let light = light(at, Vec3::Y);
                [128.0, 160.0, 92.0].map(|c| c * light)
            } else {
                [186.0, 206.0, 226.0]
            }
        };
        pixels.extend(color.map(|c| c.min(255.0) as u8));
        pixels.push(255);
    }
    pixels
}

/// The first voxel on a ray: where it is hit, on which side, and its material.
fn march(grid: &Grid, from: Vec3, ray: Vec3) -> Option<(Vec3, Vec3, u16)> {
    let side = grid.side() as f32;
    let inverse = ray.recip();
    let (a, b) = (-from * inverse, (Vec3::splat(side) - from) * inverse);
    let (enter, leave) = (a.min(b), a.max(b));
    let start = enter.max_element().max(0.0);
    if start >= leave.min_element() {
        return None;
    }
    let begin = from + ray * start;
    let mut cell = begin.floor().clamp(Vec3::ZERO, Vec3::splat(side - 1.0));
    let mut axis = (0..3).find(|&a| enter[a] == start).unwrap_or(1);
    let step = ray.signum();
    let mut t = start;
    loop {
        if let Some(material) = grid.get(cell.to_array().map(|v| v as usize)) {
            let mut normal = Vec3::ZERO;
            normal[axis] = -step[axis];
            return Some((from + ray * t, normal, material));
        }
        let next = (cell + step.max(Vec3::ZERO) - from) * inverse;
        axis = (0..3).min_by(|&a, &b| next[a].total_cmp(&next[b]))?;
        t = next[axis];
        cell[axis] += step[axis];
        if cell[axis] < 0.0 || cell[axis] >= side {
            return None;
        }
    }
}
