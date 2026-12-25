//! What a car asks of the world, for a body in a physics world of someone else.

use rapier3d::{
    parry::query::{ShapeCastHit, ShapeCastOptions},
    prelude::*,
};

pub type EntityId = u64;

/// As the car sees its body: from the centre of its weight, with +Z ahead.
#[derive(Clone, Copy, Debug)]
pub struct BodyState {
    pub pose: Pose,
    pub linear_velocity: Vector,
    pub angular_velocity: Vector,
}

/// One car's body, for as long as something is done with it.
pub struct WorldApi<'a> {
    pub physics: &'a mut PhysicsWorld,
    pub body: RigidBodyHandle,
    /// The turn from the car, whose front is +Z, to the body.
    pub turn: Rotation,
}

impl WorldApi<'_> {
    pub fn body(&self, _: EntityId) -> Option<BodyState> {
        let body = self.physics.bodies.get(self.body)?;
        Some(BodyState {
            pose: Pose::from_parts(body.center_of_mass(), body.position().rotation * self.turn),
            linear_velocity: body.linvel(),
            angular_velocity: body.angvel(),
        })
    }

    /// It is there already. Whoever has the world made it.
    pub fn create_body(
        &mut self,
        _: EntityId,
        _: RigidBodyBuilder,
        _: ColliderBuilder,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Whoever has the world puts it somewhere else.
    pub fn place_body(&mut self, _: EntityId, _: Pose) -> Result<(), String> {
        Err("a car is moved by its body".into())
    }

    /// It doesn't keep the body from its rest.
    pub fn add_force_torque(
        &mut self,
        _: EntityId,
        force: Vector,
        torque: Vector,
    ) -> Result<(), String> {
        let body = &mut self.physics.bodies[self.body];
        body.add_force(force, false);
        body.add_torque(torque, false);
        Ok(())
    }

    /// The nearest thing that the body can touch, without itself.
    pub fn cast_shape(
        &self,
        pose: &Pose,
        velocity: Vector,
        shape: &dyn Shape,
        options: ShapeCastOptions,
        _: &[EntityId],
    ) -> Option<(ColliderHandle, ShapeCastHit)> {
        let own = self.physics.bodies[self.body].colliders().first();
        let groups = own.map(|c| self.physics.colliders[*c].collision_groups());
        let filter = QueryFilter::default()
            .exclude_sensors()
            .exclude_rigid_body(self.body)
            .groups(groups.unwrap_or(InteractionGroups::all()));
        self.physics
            .cast_shape(pose, velocity, shape, options, filter)
    }
}

/// Takes in numbers and gives one for all of them. Nothing here compares cars by it.
#[derive(Default)]
pub struct StateHasher(u64);

impl StateHasher {
    pub fn u64(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn f32(&mut self, value: f32) {
        self.u64(u64::from(value.to_bits()));
    }

    pub fn finish(&self) -> u64 {
        self.0
    }
}
