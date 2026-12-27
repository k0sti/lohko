//! A simulation in steps of one length that comes out the same on every machine. It has no clocks,
//! files or networking. Systems own their state, and may change only the bodies they made.

use std::{any::Any, collections::BTreeMap};

use rapier3d::math::Pose;
use rapier3d::parry::{
    query::{ShapeCastHit, ShapeCastOptions},
    shape::Shape,
};
use rapier3d::prelude::*;

pub type EntityId = u64;
pub type Inputs = BTreeMap<EntityId, Vec<f32>>;

#[derive(Clone, Copy, Debug)]
pub struct BodyState {
    pub pose: Pose,
    pub linear_velocity: Vector,
    pub angular_velocity: Vector,
    pub mass: f32,
}

/// FNV-1a over explicitly little-endian bytes, independent of host word size.
pub struct StateHasher(u64);
impl Default for StateHasher {
    fn default() -> Self {
        Self(0xcbf29ce484222325)
    }
}
impl StateHasher {
    pub fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x100000001b3);
        }
    }
    pub fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }
    pub fn f32(&mut self, value: f32) {
        self.bytes(&value.to_bits().to_le_bytes());
    }
    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// Object-safe read-only type inspection, automatically implemented for concrete systems.
pub trait AsAny {
    fn as_any(&self) -> &dyn Any;
}
impl<T: Any> AsAny for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub trait System: AsAny {
    fn name(&self) -> &'static str;
    fn spawn(
        &mut self,
        _api: &mut WorldApi<'_>,
        _entity: EntityId,
        _params: &str,
    ) -> Result<(), String> {
        Ok(())
    }
    fn pre_step(&mut self, _api: &mut WorldApi<'_>, _dt: f32) {}
    /// A command between ticks. Who replays a run must do it before the same tick.
    fn command(
        &mut self,
        _api: &mut WorldApi<'_>,
        _entity: EntityId,
        _command: &str,
    ) -> Result<(), String> {
        Err(format!("{} takes no commands", self.name()))
    }
    fn post_step(&mut self, _api: &mut WorldApi<'_>, _dt: f32) {}
    /// Include every piece of component state that affects subsequent ticks.
    fn hash(&self, h: &mut StateHasher);
}

struct OwnedBody {
    owner: usize,
    handle: RigidBodyHandle,
}

/// Queries (wheel and spawn casts) see only colliders in group 1, which is every
/// collider by default. Loose props leave group 1 so wheels drive through them.
const QUERY_GROUPS: InteractionGroups =
    InteractionGroups::new(Group::ALL, Group::GROUP_1, InteractionTestMode::And);

/// A capability supplied by World, never constructible by a system itself.
/// Rapier values here are data/builders, never access to mutable world storage.
pub struct WorldApi<'a> {
    physics: &'a mut PhysicsWorld,
    bodies: &'a mut BTreeMap<EntityId, OwnedBody>,
    inputs: &'a Inputs,
    owner: usize,
}
impl WorldApi<'_> {
    pub fn input(&self, entity: EntityId) -> &[f32] {
        if self
            .bodies
            .get(&entity)
            .is_some_and(|body| body.owner == self.owner)
        {
            self.inputs.get(&entity).map_or(&[], Vec::as_slice)
        } else {
            &[]
        }
    }
    pub fn body(&self, entity: EntityId) -> Option<BodyState> {
        let b = self.physics.bodies.get(self.bodies.get(&entity)?.handle)?;
        Some(BodyState {
            pose: *b.position(),
            linear_velocity: b.linvel(),
            angular_velocity: b.angvel(),
            mass: b.mass(),
        })
    }
    pub fn create_body(
        &mut self,
        entity: EntityId,
        body: RigidBodyBuilder,
        collider: ColliderBuilder,
    ) -> Result<(), String> {
        if self.bodies.contains_key(&entity) {
            return Err(format!("body already exists: {entity}"));
        }
        let (handle, _) = self.physics.insert(body, collider);
        self.bodies.insert(
            entity,
            OwnedBody {
                owner: self.owner,
                handle,
            },
        );
        self.physics.detect_collisions(&(), &());
        Ok(())
    }
    fn owned_handle(&self, entity: EntityId) -> Result<RigidBodyHandle, String> {
        self.bodies
            .get(&entity)
            .filter(|b| b.owner == self.owner)
            .map(|b| b.handle)
            .ok_or_else(|| format!("body not owned: {entity}"))
    }
    pub fn remove_body(&mut self, entity: EntityId) -> Result<(), String> {
        let handle = self.owned_handle(entity)?;
        self.physics.remove_body(handle);
        self.bodies.remove(&entity);
        self.physics.detect_collisions(&(), &());
        Ok(())
    }
    pub fn add_force_torque(
        &mut self,
        entity: EntityId,
        force: Vector,
        torque: Vector,
    ) -> Result<(), String> {
        let handle = self.owned_handle(entity)?;
        let body = &mut self.physics.bodies[handle];
        body.add_force(force, true);
        body.add_torque(torque, true);
        Ok(())
    }
    pub fn cast_shape(
        &self,
        pose: &Pose,
        velocity: Vector,
        shape: &dyn Shape,
        options: ShapeCastOptions,
        exclude: &[EntityId],
    ) -> Option<(ColliderHandle, ShapeCastHit)> {
        let predicate = |_: ColliderHandle, collider: &Collider| {
            !exclude.iter().any(|e| {
                self.bodies
                    .get(e)
                    .is_some_and(|b| Some(b.handle) == collider.parent())
            })
        };
        self.physics.cast_shape(
            pose,
            velocity,
            shape,
            options,
            QueryFilter::default()
                .exclude_sensors()
                .groups(QUERY_GROUPS)
                .predicate(&predicate),
        )
    }
}

pub struct World {
    physics: PhysicsWorld,
    tick: u64,
    tick_hz: u32,
    systems: Vec<Box<dyn System>>,
    bodies: BTreeMap<EntityId, OwnedBody>,
}
impl World {
    pub fn new(tick_hz: u32) -> Result<Self, String> {
        if tick_hz == 0 {
            return Err("tick_hz must be positive".into());
        }
        let mut physics = PhysicsWorld::new();
        physics.integration_parameters.dt = 1.0 / tick_hz as f32;
        Ok(Self {
            physics,
            tick: 0,
            tick_hz,
            systems: Vec::new(),
            bodies: BTreeMap::new(),
        })
    }
    /// Add a system, before anything of it is spawned.
    pub fn add_system(&mut self, system: Box<dyn System>) -> Result<(), String> {
        if self.systems.iter().any(|s| s.name() == system.name()) {
            return Err(format!("duplicate system: {}", system.name()));
        }
        self.systems.push(system);
        Ok(())
    }
    /// Inspect a system without exposing a second mutation path around tick/hash handling.
    pub fn system<T: System + 'static>(&self) -> Option<&T> {
        self.systems
            .iter()
            .find_map(|s| s.as_ref().as_any().downcast_ref())
    }
    pub fn tick(&self) -> u64 {
        self.tick
    }
    pub fn spawn(&mut self, system: &str, entity: EntityId, params: &str) -> Result<(), String> {
        let owner = self
            .systems
            .iter()
            .position(|s| s.name() == system)
            .ok_or_else(|| format!("unknown system: {system}"))?;
        self.systems[owner].spawn(
            &mut WorldApi {
                physics: &mut self.physics,
                bodies: &mut self.bodies,
                inputs: &Inputs::new(),
                owner,
            },
            entity,
            params,
        )
    }
    /// Apply a host command to one system's entity between ticks.
    pub fn command(&mut self, system: &str, entity: EntityId, command: &str) -> Result<(), String> {
        let owner = self
            .systems
            .iter()
            .position(|s| s.name() == system)
            .ok_or_else(|| format!("unknown system: {system}"))?;
        self.systems[owner].command(
            &mut WorldApi {
                physics: &mut self.physics,
                bodies: &mut self.bodies,
                inputs: &Inputs::new(),
                owner,
            },
            entity,
            command,
        )
    }
    /// Tick zero is the first simulated tick. The hash returned has the count of completed ticks in it.
    pub fn step(&mut self, inputs: Inputs) -> u64 {
        let dt = self.physics.integration_parameters.dt;
        // Rapier forces persist until reset; systems supply each tick's forces anew.
        for (_, body) in self.physics.bodies.iter_mut() {
            body.reset_forces(false);
            body.reset_torques(false);
        }
        for (owner, system) in self.systems.iter_mut().enumerate() {
            system.pre_step(
                &mut WorldApi {
                    physics: &mut self.physics,
                    bodies: &mut self.bodies,
                    inputs: &inputs,
                    owner,
                },
                dt,
            );
        }
        self.physics.step();
        for (owner, system) in self.systems.iter_mut().enumerate() {
            system.post_step(
                &mut WorldApi {
                    physics: &mut self.physics,
                    bodies: &mut self.bodies,
                    inputs: &inputs,
                    owner,
                },
                dt,
            );
        }
        self.tick += 1;
        self.state_hash()
    }
    pub fn state_hash(&self) -> u64 {
        let mut h = StateHasher::default();
        h.u64(self.tick);
        h.u64(u64::from(self.tick_hz));
        h.u64(self.bodies.len() as u64);
        for (entity, owned) in &self.bodies {
            h.u64(*entity);
            h.u64(owned.owner as u64);
            let b = &self.physics.bodies[owned.handle];
            for x in b.position().translation.to_array() {
                h.f32(x);
            }
            for x in b.position().rotation.to_array() {
                h.f32(x);
            }
            for x in b.linvel().to_array() {
                h.f32(x);
            }
            for x in b.angvel().to_array() {
                h.f32(x);
            }
            h.f32(b.mass());
            h.bytes(&[b.is_sleeping() as u8]);
        }
        for system in &self.systems {
            h.u64(system.name().len() as u64);
            h.bytes(system.name().as_bytes());
            system.hash(&mut h);
        }
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_needs_a_rate() {
        assert!(World::new(0).is_err());
    }

    struct Probe {
        name: &'static str,
        state: Vec<f32>,
    }
    impl System for Probe {
        fn name(&self) -> &'static str {
            self.name
        }
        fn spawn(
            &mut self,
            api: &mut WorldApi<'_>,
            entity: EntityId,
            _: &str,
        ) -> Result<(), String> {
            api.create_body(
                entity,
                RigidBodyBuilder::dynamic().translation(Vector::new(0.0, entity as f32 * 3.0, 0.0)),
                ColliderBuilder::ball(0.5),
            )?;
            if self.name == "b" {
                // Sensors are not ground.
                api.create_body(
                    3,
                    RigidBodyBuilder::fixed().translation(Vector::new(0.0, 9.0, 0.0)),
                    ColliderBuilder::ball(0.2).sensor(true),
                )?;
                assert!(api.remove_body(1).is_err());
                assert!(api.add_force_torque(1, Vector::ZERO, Vector::ZERO).is_err());
                assert!(
                    api.create_body(1, RigidBodyBuilder::fixed(), ColliderBuilder::ball(1.0))
                        .is_err()
                );
                assert!(api.body(1).is_some());
                let hit = api
                    .cast_shape(
                        &Pose::translation(0.0, 10.0, 0.0),
                        -Vector::Y,
                        &Ball::new(0.25),
                        ShapeCastOptions::with_max_time_of_impact(20.0),
                        &[2],
                    )
                    .unwrap();
                assert!(hit.1.time_of_impact > 6.0);
                assert!(
                    api.cast_shape(
                        &Pose::translation(0.0, 10.0, 0.0),
                        -Vector::Y,
                        &Ball::new(0.25),
                        ShapeCastOptions::with_max_time_of_impact(20.0),
                        &[1, 2]
                    )
                    .is_none()
                );
                api.remove_body(2)?;
                assert!(api.body(2).is_none());
            }
            Ok(())
        }
        fn pre_step(&mut self, api: &mut WorldApi<'_>, _: f32) {
            if self.name == "a" {
                assert_eq!(api.input(1), &[2.0]);
                self.state.push(api.body(1).unwrap().pose.translation.y);
                api.add_force_torque(1, Vector::Y, Vector::ZERO).unwrap();
            }
        }
        fn post_step(&mut self, api: &mut WorldApi<'_>, _: f32) {
            if self.name == "a" {
                self.state.push(api.body(1).unwrap().pose.translation.y);
            }
        }
        fn hash(&self, h: &mut StateHasher) {
            for &v in &self.state {
                h.f32(v);
            }
        }
    }
    #[test]
    fn systems_own_bodies_and_run_around_each_step() {
        let mut world = World::new(60).unwrap();
        for name in ["a", "b"] {
            let state = vec![];
            world.add_system(Box::new(Probe { name, state })).unwrap();
        }
        world.spawn("a", 1, "").unwrap();
        world.spawn("b", 2, "").unwrap();
        for _ in 0..3 {
            world.step(Inputs::from([(1, vec![2.0])]));
        }
        assert!(
            world
                .add_system(Box::new(Probe {
                    name: "a",
                    state: vec![]
                }))
                .is_err()
        );
        let typed = world.system::<Probe>().unwrap();
        assert_eq!(typed.name(), "a");
        let states = &typed.state;
        assert_eq!(states.len(), 6);
        for pair in states.as_chunks::<2>().0 {
            assert!(pair[1] < pair[0], "Rapier must run between stages");
        }
        assert_eq!(states[1], states[2]);
    }

    #[derive(Default)]
    struct ForceSystem {
        entities: Vec<EntityId>,
        applied: u64,
    }
    impl System for ForceSystem {
        fn name(&self) -> &'static str {
            "test-force"
        }
        fn spawn(
            &mut self,
            api: &mut WorldApi<'_>,
            entity: EntityId,
            _params: &str,
        ) -> Result<(), String> {
            let body = match entity {
                0 => RigidBodyBuilder::fixed().translation(Vector::new(0.0, -1.0, 0.0)),
                1 => RigidBodyBuilder::fixed()
                    .translation(Vector::new(0.0, 1.0, 0.0))
                    .rotation(Vector::new(0.0, 0.0, 0.25)),
                _ => RigidBodyBuilder::dynamic()
                    .translation(Vector::new(
                        (entity % 2) as f32 * 0.25,
                        4.0 + (entity - 2) as f32 * 1.2,
                        0.0,
                    ))
                    .can_sleep(false),
            };
            let shape = match entity {
                0 => ColliderBuilder::cuboid(30.0, 0.5, 30.0),
                1 => ColliderBuilder::cuboid(4.0, 0.25, 3.0),
                _ => ColliderBuilder::cuboid(0.5, 0.5, 0.5),
            };
            api.create_body(entity, body, shape)?;
            self.entities.push(entity);
            Ok(())
        }
        fn pre_step(&mut self, api: &mut WorldApi<'_>, _dt: f32) {
            for &entity in self.entities.iter().filter(|&&e| e >= 2) {
                let force = api.input(entity).first().copied().unwrap_or(0.0);
                api.add_force_torque(
                    entity,
                    Vector::new(force, 0.0, 0.0),
                    Vector::new(0.0, force * 0.1, 0.0),
                )
                .unwrap();
                self.applied += 1;
            }
        }
        fn hash(&self, h: &mut StateHasher) {
            h.u64(self.applied);
            h.u64(self.entities.len() as u64);
            for &entity in &self.entities {
                h.u64(entity);
            }
        }
    }

    fn scene_hashes(tick_hz: u32, ticks: u32) -> Result<Vec<u64>, String> {
        let mut world = World::new(tick_hz)?;
        world.add_system(Box::<ForceSystem>::default())?;
        for entity in 0..7 {
            world.spawn("test-force", entity, "")?;
        }
        let mut hashes = Vec::with_capacity(ticks as usize);
        for tick in 0..ticks {
            // Integer-generated, quantized inputs. Continuous forcing keeps contacts
            // active after the boxes have landed instead of hashing sleeping bodies.
            let inputs = (2..7)
                .map(|e| (e, vec![(((tick / 90 + e as u32) % 3) as f32 - 1.0) * 0.75]))
                .collect();
            hashes.push(world.step(inputs));
        }
        Ok(hashes)
    }

    #[test]
    fn box_ramp_replay_10000_ticks_at_both_rates() {
        for hz in [60, 120] {
            let first = scene_hashes(hz, 10_000).unwrap();
            let second = scene_hashes(hz, 10_000).unwrap();
            assert_eq!(first.len(), 10_000);
            assert_eq!(first, second, "{hz} Hz diverged");
            assert!(first.windows(2).all(|w| w[0] != w[1]));
        }
    }
}
