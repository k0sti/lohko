//! What a ray meets first.

use crate::{Address, Link, Node, Octree};

/// Points `origin + distance * direction`. `direction` may have any length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: [f64; 3],
    pub direction: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The cell that was hit, and what is in it.
    pub address: Address,
    pub link: Link,
    /// In lengths of the ray's direction.
    pub distance: f64,
    /// The side where the ray came into the cell, in the order of
    /// [`Address::neighbour`]. None if it started inside.
    pub side: Option<u8>,
    /// Direction out of what was hit. None if the ray started inside it.
    pub normal: Option<[f64; 3]>,
}

impl Ray {
    /// Seen from an octant that spans 0 to 1. Distances stay the same.
    fn within(&self, octant: usize) -> Self {
        Self {
            origin: [0, 1, 2].map(|a| self.origin[a] * 2.0 - (octant >> a & 1) as f64),
            direction: self.direction.map(|d| d * 2.0),
        }
    }

    /// Where the ray is in the cell that spans 0 to 1, and where it came in.
    fn through(&self) -> Option<(f64, f64, Option<u8>)> {
        let (mut from, mut to, mut side) = (0.0, f64::INFINITY, None);
        for a in 0..3 {
            let (o, d) = (self.origin[a], self.direction[a]);
            if d == 0.0 {
                // A side belongs to the cell above it.
                if !(0.0..1.0).contains(&o) {
                    return None;
                }
                continue;
            }
            let (low, high) = (-o / d, (1.0 - o) / d);
            let (near, far, entry) = if d > 0.0 {
                (low, high, 2 * a)
            } else {
                (high, low, 2 * a + 1)
            };
            if near > from {
                (from, side) = (near, Some(entry as u8));
            }
            to = to.min(far);
        }
        (from < to && to < f64::INFINITY).then_some((from, to, side))
    }
}

impl Octree {
    /// The first solid that a ray meets in `root`, which spans 0 to 1. Cells
    /// `max_lod` below it count as they look, and so do nodes that are stored
    /// elsewhere. Placed nodes are worked out along the way.
    pub fn cast(&mut self, root: Link, ray: Ray, max_lod: u8) -> Option<Hit> {
        let mut path = Vec::new();
        let (distance, side, normal, link) = self.cast_below(root, ray, max_lod, &mut path)?;
        Some(Hit {
            address: Address(path),
            link,
            distance,
            side,
            normal,
        })
    }

    #[allow(clippy::type_complexity)]
    fn cast_below(
        &mut self,
        link: Link,
        ray: Ray,
        levels: u8,
        path: &mut Vec<u8>,
    ) -> Option<(f64, Option<u8>, Option<[f64; 3]>, Link)> {
        if link == Link::EMPTY {
            return None;
        }
        let (from, to, side) = ray.through()?;
        if levels > 0 && matches!(self.node(link), Node::Branch(_) | Node::Placed(_)) {
            let children = self.split(link);
            let mut order: Vec<_> = (0..8)
                .filter(|i| children[*i] != Link::EMPTY)
                .filter_map(|i| Some((ray.within(i).through()?.0, i)))
                .collect();
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, i) in order {
                path.push(i as u8);
                let hit = self.cast_below(children[i], ray.within(i), levels - 1, path);
                if hit.is_some() {
                    return hit;
                }
                path.pop();
            }
            return None;
        }
        let out = side.map(|side| {
            let mut normal = [0.0; 3];
            normal[side as usize / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
            normal
        });
        let Some(surface) = self.surface(link) else {
            return Some((from, side, out, link));
        };
        let Some(normal) = surface.normal() else {
            return surface.is_solid().then_some((from, side, out, link));
        };
        let point = surface.point();
        let above = |t: f64| -> f64 {
            let at = |a: usize| ray.origin[a] + ray.direction[a] * t - point[a];
            (0..3).map(|a| normal[a] * at(a)).sum()
        };
        let (a, b) = (above(from), above(to));
        if a <= 0.0 {
            return Some((from, side, out, link));
        }
        (b <= 0.0).then(|| (from + (to - from) * a / (a - b), side, Some(normal), link))
    }
}
