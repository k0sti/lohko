//! Boxes that sample a surface. Move their shared corners together, even across a change of paint.

use super::{Cell, Grid, Materials, Vertex, WAYS, most, pause};
use glam::{IVec3, Vec3};

fn shade(grid: &Grid, p: IVec3) -> Option<u16> {
    if p.cmplt(IVec3::ZERO).any() || p.cmpge(grid.size).any() {
        return None;
    }
    match grid.cells[grid.place(p.to_array())] {
        Cell::Cut { away, .. } if away > 0. => None,
        cell => cell.shade(),
    }
}

/// Take a lone bump off a flat face. A post has another cell along it.
/// On a curved surface also fill narrow pits and leave out detached specks.
pub(super) async fn clean(grid: &mut Grid, smooth: bool) {
    let size = grid.size;
    let mut changes = Vec::new();
    let mut connected = false;
    for z in 0..size.z {
        pause().await;
        for y in 0..size.y {
            for x in 0..size.x {
                let p = IVec3::new(x, y, z);
                let i = grid.place(p.to_array());
                let near = WAYS.map(|d| shade(grid, p + d));
                let count = near.iter().flatten().count();
                if matches!(grid.cells[i], Cell::Empty) {
                    // A hole right through has two opposite sides open.
                    let open = near.as_chunks::<2>().0.contains(&[None, None]);
                    let narrow = count == 3
                        && WAYS.iter().any(|&d| {
                            shade(grid, p - d).is_some() && shade(grid, p + 2 * d).is_some()
                        });
                    if !open
                        && (count >= 5 || smooth && (count >= 4 || narrow))
                        && let Some(m) = most(near.into_iter().flatten())
                    {
                        changes.push((i, Cell::Full(m)));
                    }
                } else if count <= 1 {
                    let support = near.iter().position(Option::is_some).map_or(0, |side| {
                        let q = p + WAYS[side];
                        WAYS.iter()
                            .filter(|&&w| shade(grid, q + w).is_some())
                            .count()
                    });
                    if support >= 5 || smooth && support <= 1 {
                        changes.push((i, Cell::Empty));
                    }
                } else {
                    connected = true;
                }
            }
        }
    }
    if connected {
        for (i, c) in changes {
            grid.cells[i] = c;
        }
    }
}

#[derive(Default)]
struct Corner {
    at: Vec3,
    start: Vec3,
    normal: Vec3,
    colour: Vec3,
    round: f32,
    count: f32,
    pin: Vec3,
    half: Vec3,
}

struct Face {
    corners: [usize; 4],
    colour: [u8; 4],
}

/// Each exposed side has four corners. Opposite sides of even the thinnest handle
/// have separate ones, so a hollow in the handle cannot fill up as it gets rounder.
pub(super) async fn draw(
    grid: &Grid,
    (lo, wide): (Vec3, f32),
    materials: &Materials,
    rounded: bool,
) -> Vec<Vertex> {
    let size = grid.size;
    let stride = size + 1;
    let mut flat = std::collections::HashMap::<super::Plane, Vec<[i32; 2]>>::new();
    let mut ids = vec![
        u32::MAX;
        if rounded {
            stride.element_product() as usize
        } else {
            0
        }
    ];
    let mut points = Vec::<Corner>::new();
    let mut faces = Vec::new();
    let empty = |p| shade(grid, p).is_none();
    for z in 0..size.z {
        pause().await;
        for y in 0..size.y {
            for x in 0..size.x {
                let p = IVec3::new(x, y, z);
                let Some(m) = shade(grid, p) else {
                    continue;
                };
                let [low, high] = m.to_le_bytes();
                let colour = materials.look([low, high, 0]).0;
                let material = materials.of_shade(m);
                let round = material.model_round.unwrap_or(material.round);
                for (i, d) in WAYS.into_iter().enumerate() {
                    if !empty(p + d) {
                        continue;
                    }
                    let axis = i / 2;
                    let up = i % 2 == 0;
                    if !rounded {
                        let key = (axis, up, p[axis] + i32::from(up), [low, high, 0, 0]);
                        flat.entry(key)
                            .or_default()
                            .push([p[(axis + 1) % 3], p[(axis + 2) % 3]]);
                        continue;
                    }
                    let pin = if empty(p - d) {
                        0.6
                    } else if empty(p - d * 2) {
                        0.24
                    } else {
                        0.0
                    };
                    let u = IVec3::AXES[(axis + 1) % 3];
                    let v = IVec3::AXES[(axis + 2) % 3];
                    let (u, v) = if up { (u, v) } else { (v, u) };
                    let corners = [IVec3::ZERO, u, u + v, v].map(|by| {
                        let q = p + d.max(IVec3::ZERO) + by;
                        let id = &mut ids[((q.z * stride.y + q.y) * stride.x + q.x) as usize];
                        if *id == u32::MAX {
                            *id = points.len() as u32;
                            points.push(Corner {
                                at: q.as_vec3(),
                                start: q.as_vec3(),
                                ..Default::default()
                            });
                        }
                        let point = &mut points[*id as usize];
                        point.colour += Vec3::from_slice(&colour.map(f32::from));
                        point.round += round;
                        point.count += 1.;
                        point.pin[axis] = point.pin[axis].max(pin);
                        if (q[axis] == 0 || q[axis] == size[axis]) && round < 0.5 {
                            point.pin[axis] = point.pin[axis].max((1. - round).powi(2));
                        }
                        *id as usize
                    });
                    faces.push(Face { corners, colour });
                }
            }
        }
    }
    if !rounded {
        let mut out = Vec::new();
        super::rectangles(flat, lo, materials, &mut out).await;
        for v in &mut out {
            let [low, high, zero, _] = v.color;
            (v.color, v.normal[3]) = materials.look([low, high, zero]);
        }
        return out;
    }
    relax(&mut points, &faces, wide).await;
    join(&mut points, &mut faces).await;
    for p in &mut points {
        p.at = lo + p.at * wide;
        // Flat boards catch the light along the axes.
        let n = p.normal;
        p.normal = n
            .lerp(n * n * n, (1. - 1.5 * p.round).max(0.))
            .normalize_or_zero();
    }
    triangles(&points, faces)
}

/// Average the centres of the touching faces. Hold a thin wall across its
/// thickness only, so the handle can still bend along its length.
async fn relax(points: &mut [Corner], faces: &[Face], wide: f32) {
    let passes = (12. / wide) as usize;
    for p in &mut *points {
        p.round /= p.count;
        p.colour /= p.count;
    }
    let mut sum = vec![Vec3::ZERO; points.len()];
    for pass in 1..=2 * passes + 1 {
        sum.fill(Vec3::ZERO);
        for f in faces {
            let [a, b, c, d] = f.corners.map(|i| points[i].at);
            let centre = (a + b + c + d) * 0.25;
            for i in f.corners {
                sum[i] += centre;
            }
        }
        for (i, p) in points.iter_mut().enumerate() {
            // One last pass softens the join with a thin wall.
            if pass > 2 * passes {
                p.at = p.at.lerp(sum[i] / p.count, 0.85 * p.round);
                continue;
            }
            p.at = p.at.lerp(sum[i] / p.count, p.round);
            p.at += (p.start - p.at) * p.pin;
            // Give back most of what the broad curves lost. Short steps
            // have already gone by halfway, so they do not come back.
            if pass == passes {
                p.half = p.at;
            }
            if pass == 2 * passes {
                p.at = p.half + 0.78 * (p.half - p.at);
            }
        }
        pause().await;
    }
    // The diagonals give the normal, weighted by the area of the face.
    for f in faces {
        let [a, b, c, d] = f.corners.map(|i| points[i].at);
        let normal = (c - a).cross(d - b);
        for i in f.corners {
            points[i].normal += normal;
        }
    }
    for _ in 0..4 {
        sum.fill(Vec3::ZERO);
        for f in faces {
            let [a, b, c, d] = f.corners.map(|i| points[i].normal);
            for i in f.corners {
                sum[i] += a + b + c + d;
            }
        }
        for (i, p) in points.iter_mut().enumerate() {
            p.normal = p
                .normal
                .normalize_or_zero()
                .lerp(sum[i].normalize_or_zero(), p.round)
                .normalize_or_zero();
        }
        pause().await;
    }
}

/// Join pairs along the gentlest slopes. On boards we can go further along
/// the flat sides. Move all faces that use either end of the edge together.
async fn join(points: &mut [Corner], faces: &mut [Face]) {
    let mut to: Vec<_> = (0..points.len()).collect();
    for pass in 0..4 {
        let mut any = false;
        for f in &*faces {
            for j in 0..4 {
                let a = f.corners[j];
                let b = f.corners[(j + 1) % 4];
                if a == b || to[a] != a || to[b] != b {
                    continue;
                }
                let (p, q) = (&points[a], &points[b]);
                if pass > 0 && p.round.max(q.round) > 0.35 {
                    continue;
                }
                let limit = if pass == 0 { 0.95 } else { 0.996 };
                if p.normal.dot(q.normal) < limit || p.colour.distance_squared(q.colour) > 15. * 15.
                {
                    continue;
                }
                to[a] = b;
                to[b] = a;
                any = true;
            }
        }
        if !any {
            break;
        }
        for i in 0..points.len() {
            let j = to[i];
            if j > i {
                points[i].at = (points[i].at + points[j].at) * 0.5;
                points[i].normal = (points[i].normal + points[j].normal).normalize_or_zero();
                points[i].colour = (points[i].colour + points[j].colour) * 0.5;
                to[i] = i;
            }
        }
        for f in &mut *faces {
            f.corners = f.corners.map(|i| to[i]);
        }
        for (i, t) in to.iter_mut().enumerate() {
            *t = i;
        }
        pause().await;
    }
}

fn triangles(points: &[Corner], faces: Vec<Face>) -> Vec<Vertex> {
    let mut out = Vec::new();
    for f in faces {
        let [a, b, c, d] = f.corners;
        for tri in [[a, b, c], [a, c, d]] {
            let [a, b, c] = tri;
            if a == b || b == c || c == a {
                continue;
            }
            out.extend(tri.map(|i| {
                let p = &points[i];
                let [x, y, z] = (p.normal * 127.).to_array().map(|n| n.round() as i8);
                let mut color = f.colour;
                if p.round >= 0.35 {
                    color[..3].copy_from_slice(&p.colour.to_array().map(|c| c.round() as u8));
                }
                Vertex {
                    position: p.at.to_array(),
                    normal: [x, y, z, 0],
                    color,
                }
            }));
        }
    }
    out
}
