//! Lets bodies slide and roll over blocks and land as over one floor. Rapier knows a floor of
//! blocks as many cubes and land as many triangles, and without this things would stumble where
//! two of them meet.

use rapier3d::{
    geometry::{ContactData, ContactManifold, ContactManifoldData},
    math::{Pose, Real, Vector},
    parry::query::{
        ClosestPoints, Contact, NonlinearRigidMotion, PersistentQueryDispatcher, QueryDispatcher,
        Ray, RayCast, ShapeCastHit, ShapeCastOptions, ShapeCastStatus, ShapeDistance,
        ShapeIntersection, Unsupported,
        details::{ContactManifoldsWorkspace, NormalConstraints},
    },
    prelude::*,
};

/// Drops what a ball feels of a side of a block that is inside the floor, and what anything feels
/// of an edge of land that does not stand out.
pub(crate) struct Seams;

/// How far the way out of land may be from one that its surface has there, as a cosine.
const SAME_WAY: f32 = 0.9998;

/// Can `out` be the way out of this triangle, when its neighbours are there too?
fn is_real(land: &TriMesh, triangle: u32, out: Vector) -> bool {
    let known = land.pseudo_normals_if_oriented();
    let Some(edges) = known.and_then(|k| k.edges_pseudo_normal.get(triangle as usize)) else {
        return true;
    };
    let Some(face) = land.triangle(triangle).normal() else {
        return true;
    };
    let ways = TrianglePseudoNormals {
        face,
        edges: edges.map(|e| e.try_normalize().unwrap_or(face)),
        two_sided: false,
    };
    let way = ways.project_local_normal(out);
    way.is_some_and(|way| way.dot(out) > SAME_WAY)
}

impl PhysicsHooks for Seams {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        let ModifiableContacts::Rigid(contacts) = &mut context.contacts else {
            return;
        };
        let [a, b] = [context.collider1, context.collider2].map(|c| context.colliders[c].shape());
        let manifold = contacts.manifold;
        let Some(first) = manifold.points.first() else {
            return;
        };
        let land = match (a.as_trimesh(), b.as_trimesh()) {
            (Some(land), None) => Some((land, manifold.subshape1, manifold.local_n1)),
            (None, Some(land)) => Some((land, manifold.subshape2, manifold.local_n2)),
            _ => None,
        };
        if let Some((land, triangle, out)) = land {
            if !is_real(land, triangle, out) {
                contacts.solver_contacts.clear();
            }
            return;
        }
        let (blocks, at, out) = match (a.as_voxels(), b.as_voxels()) {
            (Some(blocks), None) => (blocks, first.local_p1, manifold.local_n1),
            (None, Some(blocks)) => (blocks, first.local_p2, manifold.local_n2),
            _ => return,
        };
        let block = blocks.voxel_at_point(at - out * (blocks.voxel_size().x * 0.01));
        let Some(state) = blocks.voxel_state(block).filter(|s| !s.is_empty()) else {
            return;
        };
        // Two bits for each axis: is there a block after it, and before it?
        let beside = (!state.free_faces()).bits();
        let inside = |(axis, way): (usize, f32)| {
            let side = axis * 2 + usize::from(way < 0.0);
            way.abs() > 1e-3 && beside >> side & 1 != 0
        };
        if out.to_array().into_iter().enumerate().any(inside) {
            contacts.solver_contacts.clear();
        }
    }
}

/// What is so fast that it could go through blocks is stopped when its core comes to one. Its
/// contacts do the rest. All other questions go to the next one who answers them.
pub(crate) struct Sweeps;

impl QueryDispatcher for Sweeps {
    fn cast_shapes_nonlinear(
        &self,
        motion: &NonlinearRigidMotion,
        shape: &dyn Shape,
        still: &NonlinearRigidMotion,
        blocks: &dyn Shape,
        from: Real,
        to: Real,
        _: bool,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        let Some(blocks) = blocks.as_voxels() else {
            return Err(Unsupported);
        };
        let middle = shape.compute_local_aabb().center();
        let [start, end] = [from, to].map(|time| {
            let at = motion.position_at_time(time).transform_point(middle);
            still.position_at_time(time).inverse_transform_point(at)
        });
        let way = end - start;
        let core = shape.ccd_thickness() / 2.0;
        // As parts of the way.
        let core = core / way.length().max(1e-9);
        let hit = blocks.cast_local_ray(&Ray::new(start, way), 1.0 + core, false);
        Ok(hit.map(|far| ShapeCastHit {
            time_of_impact: from + (to - from) * (far - core).max(far / 2.0),
            witness1: middle,
            witness2: start + way * far,
            normal1: Vector::Y,
            normal2: Vector::Y,
            status: ShapeCastStatus::Converged,
            subshape1: 0,
            subshape2: 0,
        }))
    }

    fn intersection_test(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
    ) -> Result<ShapeIntersection, Unsupported> {
        Err(Unsupported)
    }

    fn distance(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
    ) -> Result<ShapeDistance, Unsupported> {
        Err(Unsupported)
    }

    fn contact(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
        _: Real,
    ) -> Result<Option<Contact>, Unsupported> {
        Err(Unsupported)
    }

    fn closest_points(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
        _: Real,
    ) -> Result<ClosestPoints, Unsupported> {
        Err(Unsupported)
    }

    fn cast_shapes(
        &self,
        _: &Pose,
        _: Vector,
        _: &dyn Shape,
        _: &dyn Shape,
        _: ShapeCastOptions,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        Err(Unsupported)
    }
}

impl PersistentQueryDispatcher<ContactManifoldData, ContactData> for Sweeps {
    fn contact_manifolds(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
        _: Real,
        _: &mut Vec<ContactManifold>,
        _: &mut Option<ContactManifoldsWorkspace>,
    ) -> Result<(), Unsupported> {
        Err(Unsupported)
    }

    fn contact_manifold_convex_convex(
        &self,
        _: &Pose,
        _: &dyn Shape,
        _: &dyn Shape,
        _: Option<&dyn NormalConstraints>,
        _: Option<&dyn NormalConstraints>,
        _: Real,
        _: &mut ContactManifold,
    ) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}
