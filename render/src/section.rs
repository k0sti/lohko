//! Vertical cross sections of an octree. Preserve the existing subtrees
//! away from the boundary and generate just the newly exposed faces.
use glam::{Vec2, Vec3};
use lohko::{Link, Node, Octree};

/// A vertical cut through the unit root, retaining normal.dot(xy) <= offset.
/// The callback receives the four corners, material and depth of each exposed
/// strip. At the detail limit a mixed cell is classified by majority volume.
pub fn section(
    tree: &mut Octree,
    root: Link,
    normal: Vec2,
    offset: f32,
    depth: u8,
    emit: impl FnMut([Vec3; 4], u16, u8),
) -> Link {
    assert!(normal.is_normalized() && offset.is_finite() && depth <= 24);
    let mut cut = Cut {
        normal,
        offset,
        depth,
        emit,
    };
    cut.visit(tree, root, Vec3::ZERO, 1., 0)
}

struct Cut<F> {
    normal: Vec2,
    offset: f32,
    depth: u8,
    emit: F,
}

impl<F: FnMut([Vec3; 4], u16, u8)> Cut<F> {
    fn visit(&mut self, tree: &mut Octree, root: Link, low: Vec3, size: f32, lod: u8) -> Link {
        if root == Link::EMPTY {
            return root;
        }
        let center = low + size * 0.5;
        let delta = self.offset - self.normal.dot(center.truncate());
        let reach = 0.5 * size * self.normal.abs().element_sum();
        if delta > reach {
            return root;
        }
        if delta <= -reach {
            return Link::EMPTY;
        }
        // An axis-aligned cut can pass exactly between adjacent cells.
        // Visit the retained face as well, even when its link stays intact.
        let solid = matches!(tree.node(root), Node::Solid(_));
        if lod < self.depth && (!solid || (delta < reach && self.normal.x.abs() == 1.)) {
            let half = size * 0.5;
            let mut children = tree.split(root);
            for (i, child) in children.iter_mut().enumerate() {
                let origin =
                    low + Vec3::from([1, 2, 4].map(|bit| if i & bit == 0 { 0. } else { half }));
                *child = self.visit(tree, *child, origin, half, lod + 1);
            }
            return if delta == reach {
                root
            } else {
                tree.branch(children)
            };
        }
        if !solid && tree.surface(root).is_some_and(|s| !s.is_solid()) {
            return if delta == reach { root } else { Link::EMPTY };
        }
        let material = tree.material(root).unwrap_or_default();
        let normal = self.normal;
        let tangent = normal.perp();
        let point = center.truncate() + normal * delta;
        // Intersect the line in XY with the square. Extrude along Z.
        let (mut a, mut b) = (-size, size);
        for axis in 0..2 {
            if tangent[axis].abs() < 1e-7 {
                continue;
            }
            let x = (low[axis] - point[axis]) / tangent[axis];
            let y = (low[axis] + size - point[axis]) / tangent[axis];
            a = a.max(x.min(y));
            b = b.min(x.max(y));
        }
        if a < b {
            let start = (point + tangent * a).extend(low.z);
            let end = (point + tangent * b).extend(low.z);
            let up = Vec3::Z * size;
            (self.emit)([start, end, end + up, start + up], material, lod);
        }
        if delta == reach {
            return root;
        }
        let p = Vec3::splat(0.5) + normal.extend(0.) * (delta / size);
        tree.plane(
            p.as_dvec3().to_array(),
            normal.extend(0.).as_dvec3().to_array(),
            material,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lohko::{Address, Symmetry};

    #[test]
    fn slide_removes_and_restores_cells_and_respects_holes() {
        let mut tree = Octree::new(Symmetry::None);
        let full = tree.solid(3);
        let source = tree
            .fill_box(full, 4, [0, 4, 4], [16, 12, 12], Link::EMPTY)
            .unwrap();
        for x in [9, 3, 12, 0, 16] {
            let at = x as f32 / 16.;
            let mut area = 0.;
            let cut = section(&mut tree, source, Vec2::X, at, 4, |p, m, _| {
                assert_eq!(m, 3);
                assert!(p.iter().all(|v| v.x == at));
                area += (p[1] - p[0]).cross(p[3] - p[0]).x;
            });
            assert_eq!(area, if x == 0 { 0. } else { 0.75 });
            for i in 0..16 {
                let pos = Address::from_grid([i, 1, 1], 4).unwrap();
                assert_eq!(tree.get(cut, &pos), if i < x { full } else { Link::EMPTY });
            }
            if x == 16 {
                assert_eq!(cut, source);
            }
        }
    }

    #[test]
    fn rotated_plane_updates_geometry_and_normals() {
        let mut tree = Octree::new(Symmetry::None);
        let full = tree.solid(4);
        let normal = Vec2::ONE.normalize();
        let mut area = 0.;
        let root = section(&mut tree, full, normal, normal.x, 6, |p, _, _| {
            area += (p[1] - p[0]).cross(p[3] - p[0]).dot(normal.extend(0.));
        });
        assert!((area - 2f32.sqrt()).abs() < 1e-5);
        assert!((tree.surface(root).unwrap().fill() - 0.5).abs() < 0.001);
    }
}
