//! Bake a procedural surface into ordinary solid and plane-cut octree leaves.
use glam::Vec3;
use lohko::{Address, Frame, Link, Octree, World};

/// Sample a signed distance in metres (negative inside) and its surface material.
/// The distance must be conservative for skipping empty and solid cubes.
/// Material inside a skipped solid is taken at its centre.
///
/// The frame unit sets the finest cell size. Up to `max_plane` metres across,
/// accept a coarser tangent plane if the distance at all eight corners agrees
/// within `tolerance` metres and the material is constant. This is a sampled
/// error estimate. Keep max_plane small around thin, closely spaced features.
/// Set it to zero to always refine the surface to the frame unit.
pub fn bake(
    tree: &mut Octree,
    frame: Frame,
    max_plane: f32,
    tolerance: f32,
    sample: impl Fn(Vec3) -> (f32, u16),
) -> World {
    bake_adaptive(tree, frame, max_plane, tolerance, |_, _| true, sample)
}

/// As [bake], with an additional local limit on refinement. `refine` receives
/// the cell centre and side in metres. Returning false accepts a final sample
/// at this size, even if the plane would fail the corner test. Returning true
/// allows normal subdivision up to the frame's resolution.
pub fn bake_adaptive(
    tree: &mut Octree,
    frame: Frame,
    max_plane: f32,
    tolerance: f32,
    refine: impl Fn(Vec3, f32) -> bool,
    sample: impl Fn(Vec3) -> (f32, u16),
) -> World {
    let (low, side) = frame.place(&Address::root());
    let centre = (glam::DVec3::from(low) + side * 0.5).as_vec3();
    let field = Field {
        refine,
        max_plane,
        tolerance,
        sample,
    };
    World {
        frame,
        root: field.cell(tree, centre, side as f32, frame.depth()),
    }
}

struct Field<F, R> {
    refine: R,
    max_plane: f32,
    tolerance: f32,
    sample: F,
}

fn offset(i: usize) -> Vec3 {
    Vec3::from([1, 2, 4].map(|bit| if i & bit == 0 { -0.5 } else { 0.5 }))
}

impl<F: Fn(Vec3) -> (f32, u16), R: Fn(Vec3, f32) -> bool> Field<F, R> {
    fn cell(&self, tree: &mut Octree, at: Vec3, side: f32, left: u8) -> Link {
        let (d, mat) = (self.sample)(at);
        let full = |tree: &mut Octree| {
            if d <= 0. {
                tree.solid(mat)
            } else {
                Link::EMPTY
            }
        };
        // Half the space diagonal, rounded up.
        if d.abs() > side * 0.867 {
            return full(tree);
        }
        let last = left == 0 || !(self.refine)(at, side);
        if last || side <= self.max_plane {
            let n = Vec3::from([Vec3::X, Vec3::Y, Vec3::Z].map(|axis| {
                let delta = axis * (side * 0.05);
                (self.sample)(at + delta).0 - (self.sample)(at - delta).0
            }))
            .normalize_or_zero();
            if n != Vec3::ZERO
                && (last
                    || (0..8).all(|i| {
                        let delta = side * offset(i);
                        let (actual, material) = (self.sample)(at + delta);
                        material == mat && (actual - (d + n.dot(delta))).abs() <= self.tolerance
                    }))
            {
                return tree.plane(
                    (Vec3::splat(0.5) - n * (d / side)).as_dvec3().to_array(),
                    n.as_dvec3().to_array(),
                    mat,
                );
            }
            if last {
                return full(tree);
            }
        }
        let children = std::array::from_fn(|i| {
            self.cell(tree, at + offset(i) * (side * 0.5), side * 0.5, left - 1)
        });
        tree.branch(children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lohko::Symmetry;

    #[test]
    fn local_limits_match_fixed_resolution_on_each_side() {
        let mut tree = Octree::new(Symmetry::None);
        let frame = Frame::centred(1, -5).unwrap();
        let ball = |p: Vec3| (p.length() - 0.67, 1);
        let coarse = bake(&mut tree, Frame::centred(1, -3).unwrap(), 0., 0., ball);
        let fine = bake(&mut tree, frame, 0., 0., ball);
        let mixed = bake_adaptive(
            &mut tree,
            frame,
            0.,
            0.,
            |p, side| p.x > 0. || side > 0.125,
            ball,
        );
        for i in 0..8 {
            let expected = if i & 1 == 0 { coarse.root } else { fine.root };
            assert_eq!(
                tree.children(mixed.root).unwrap()[i],
                tree.children(expected).unwrap()[i]
            );
        }
    }

    #[test]
    fn diagonal_keeps_subcell_intersections() {
        let mut tree = Octree::new(Symmetry::None);
        let frame = Frame::centred(1, -6).unwrap();
        let n = Vec3::new(1., 0., 1.).normalize();
        let world = bake(&mut tree, frame, 0.25, 0.0001, |p| (p.dot(n), 4));
        for x in [-0.62, -0.13, 0.17, 0.71] {
            let ray = lohko::Ray {
                origin: [x, 0.13, 1.2],
                direction: [0., 0., -1.],
            };
            let hit = world.cast(&mut tree, ray, frame.unit()).unwrap();
            assert!((hit.distance - (1.2 + x)).abs() < 0.002);
            assert!(glam::DVec3::from(hit.normal.unwrap()).dot(n.as_dvec3()) > 0.999);
        }
    }

    #[test]
    fn large_planes_only_where_the_samples_agree() {
        let mut tree = Octree::new(Symmetry::None);
        let frame = Frame::new(0, -5, [32, 0, 0]).unwrap();
        let plane = bake(&mut tree, frame, 1., 0.0001, |p| (p.x - 1.25, 3));
        assert_eq!(plane.root, tree.plane([0.25, 0., 0.], [1., 0., 0.], 3));
        let seam = bake(&mut tree, frame, 1., 0.0001, |p| {
            (p.x - 1.25, if p.y > 0.5 { 4 } else { 3 })
        });
        assert_ne!(plane.root, seam.root);
        let ball = |p: Vec3| (p.distance(Vec3::new(1.5, 0.5, 0.5)) - 0.32, 3);
        let coarse = bake(&mut tree, frame, 1., 0.01, ball);
        let fine = bake(&mut tree, frame, 0., 0., ball);
        assert_ne!(coarse.root, Link::EMPTY);
        assert_ne!(coarse.root, fine.root);
    }
}
