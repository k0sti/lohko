//! Deterministic fixed-step simulation. No clocks, files, or networking.
//! Systems own their component state and may mutate only bodies they created.
use std::{any::Any, collections::BTreeMap};

pub use rapier3d;
use rapier3d::math::Pose;
use rapier3d::parry::{
    query::{ShapeCastHit, ShapeCastOptions},
    shape::Shape,
};
use rapier3d::prelude::*;

pub type EntityId = u64;
pub type Inputs = BTreeMap<EntityId, Vec<f32>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub tick: u64,
    pub entity: EntityId,
    pub name: String,
    pub data: Vec<f32>,
}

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
    /// A host command between ticks (e.g. place a car). Hosts that replay runs must
    /// record commands with the tick before which they were applied.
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
    fn telemetry(&self, _entity: EntityId) -> Vec<f32> {
        Vec::new()
    }
}

type Factory = fn() -> Box<dyn System>;
#[derive(Default)]
pub struct Registry {
    factories: BTreeMap<String, Factory>,
}
impl Registry {
    pub fn register(&mut self, name: &str, factory: Factory) -> Result<(), String> {
        if self.factories.contains_key(name) {
            return Err(format!("duplicate system: {name}"));
        }
        self.factories.insert(name.into(), factory);
        Ok(())
    }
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
    events: &'a mut Vec<Event>,
    owner: usize,
    tick: u64,
}
impl WorldApi<'_> {
    pub fn tick(&self) -> u64 {
        self.tick
    }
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
    /// Move an owned body and stop it (linear and angular velocity zero).
    pub fn place_body(&mut self, entity: EntityId, pose: Pose) -> Result<(), String> {
        let handle = self.owned_handle(entity)?;
        let body = &mut self.physics.bodies[handle];
        body.set_position(pose, true);
        body.set_linvel(Vector::ZERO, true);
        body.set_angvel(Vector::ZERO, true);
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
    pub fn cast_ray(
        &self,
        ray: &Ray,
        max: f32,
        solid: bool,
        exclude: &[EntityId],
    ) -> Option<(ColliderHandle, RayIntersection)> {
        let predicate = |_: ColliderHandle, collider: &Collider| {
            !exclude.iter().any(|e| {
                self.bodies
                    .get(e)
                    .is_some_and(|b| Some(b.handle) == collider.parent())
            })
        };
        self.physics.cast_ray_and_get_normal(
            ray,
            max,
            solid,
            QueryFilter::default()
                .exclude_sensors()
                .groups(QUERY_GROUPS)
                .predicate(&predicate),
        )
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
    /// World stamps emission ticks; scripts see these on the following tick.
    pub fn emit(&mut self, entity: EntityId, name: &str, data: Vec<f32>) {
        self.events.push(Event {
            tick: self.tick,
            entity,
            name: name.into(),
            data,
        });
    }
}

pub struct ScriptContext<'a> {
    pub tick: u64,
    pub dt: f32,
    pub inputs: &'a mut Inputs,
    pub events: &'a [Event],
    pub emitted: &'a mut Vec<Event>,
    systems: &'a [Box<dyn System>],
}
impl ScriptContext<'_> {
    pub fn system<T: System + 'static>(&self) -> Option<&T> {
        self.systems
            .iter()
            .find_map(|s| s.as_ref().as_any().downcast_ref())
    }
}
type Callback = Box<dyn FnMut(&mut ScriptContext<'_>) -> Result<(), String>>;
struct Script {
    every: u64,
    callback: Callback,
}

pub struct World {
    physics: PhysicsWorld,
    tick: u64,
    tick_hz: u32,
    systems: Vec<Box<dyn System>>,
    bodies: BTreeMap<EntityId, OwnedBody>,
    scripts: Vec<Script>,
    events: Vec<Event>,
}
impl World {
    pub fn new(tick_hz: u32, names: &[String], registry: &Registry) -> Result<Self, String> {
        if tick_hz == 0 {
            return Err("tick_hz must be positive".into());
        }
        let mut systems: Vec<Box<dyn System>> = Vec::new();
        for name in names {
            if systems.iter().any(|s| s.name() == name) {
                return Err(format!("duplicate system: {name}"));
            }
            let system = registry
                .factories
                .get(name)
                .ok_or_else(|| format!("unknown system: {name}"))?();
            if system.name() != name {
                return Err(format!("system factory name mismatch: {name}"));
            }
            systems.push(system);
        }
        let mut physics = PhysicsWorld::new();
        physics.integration_parameters.dt = 1.0 / tick_hz as f32;
        Ok(Self {
            physics,
            tick: 0,
            tick_hz,
            systems,
            bodies: BTreeMap::new(),
            scripts: Vec::new(),
            events: Vec::new(),
        })
    }
    /// Add a configured system before spawning entities. Registration by name remains available.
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
    pub fn tick_hz(&self) -> u32 {
        self.tick_hz
    }
    pub fn events(&self) -> &[Event] {
        &self.events
    }
    pub fn telemetry(&self, system: &str, entity: EntityId) -> Option<Vec<f32>> {
        self.systems
            .iter()
            .find(|s| s.name() == system)
            .map(|s| s.telemetry(entity))
    }
    pub fn add_script(
        &mut self,
        every: u64,
        callback: impl FnMut(&mut ScriptContext<'_>) + 'static,
    ) -> Result<(), String> {
        let mut callback = callback;
        self.add_fallible_script(every, move |ctx| {
            callback(ctx);
            Ok(())
        })
    }
    pub fn add_fallible_script(
        &mut self,
        every: u64,
        callback: impl FnMut(&mut ScriptContext<'_>) -> Result<(), String> + 'static,
    ) -> Result<(), String> {
        if every == 0 {
            return Err("script every must be positive".into());
        }
        self.scripts.push(Script {
            every,
            callback: Box::new(callback),
        });
        Ok(())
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
                events: &mut self.events,
                owner,
                tick: self.tick,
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
                events: &mut self.events,
                owner,
                tick: self.tick,
            },
            entity,
            command,
        )
    }
    /// Tick zero is the first simulated tick. Returned hash includes the completed tick count.
    pub fn step(&mut self, inputs: Inputs) -> u64 {
        self.try_step(inputs).expect("simulation script failed")
    }
    /// A script failure prevents physics advancement. Reset the world before retrying;
    /// a failed callback may already have changed its private controller state.
    pub fn try_step(&mut self, mut inputs: Inputs) -> Result<u64, String> {
        let dt = self.physics.integration_parameters.dt;
        let mut events = Vec::new();
        for script in &mut self.scripts {
            if self.tick.is_multiple_of(script.every) {
                (script.callback)(&mut ScriptContext {
                    tick: self.tick,
                    dt,
                    inputs: &mut inputs,
                    events: &self.events,
                    emitted: &mut events,
                    systems: &self.systems,
                })?;
            }
        }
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
                    events: &mut events,
                    owner,
                    tick: self.tick,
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
                    events: &mut events,
                    owner,
                    tick: self.tick,
                },
                dt,
            );
        }
        self.events = events;
        self.tick += 1;
        Ok(self.state_hash())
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
    fn empty_world_and_divisors() {
        use std::{cell::RefCell, rc::Rc};
        let mut world = World::new(60, &[], &Registry::default()).unwrap();
        let ticks = Rc::new(RefCell::new(Vec::new()));
        let out = ticks.clone();
        world
            .add_script(2, move |ctx| out.borrow_mut().push(ctx.tick))
            .unwrap();
        for _ in 0..10 {
            world.step(Inputs::new());
        }
        assert_eq!(*ticks.borrow(), [0, 2, 4, 6, 8]);
        assert_eq!(world.tick(), 10);
        assert!(World::new(0, &[], &Registry::default()).is_err());
        assert!(World::new(60, &["unknown".into()], &Registry::default()).is_err());
    }
}

pub mod scene;

#[cfg(test)]
mod api_tests {
    use super::*;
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
                // Trigger volumes must not count as physical ground in module casts.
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
                let ray = Ray::new(Vector::new(0.0, 10.0, 0.0), -Vector::Y);
                let all = api.cast_ray(&ray, 20.0, true, &[]).unwrap();
                let excluded = api.cast_ray(&ray, 20.0, true, &[2]).unwrap();
                assert!(all.1.time_of_impact < excluded.1.time_of_impact);
                assert!(api.cast_ray(&ray, 20.0, true, &[1, 2]).is_none());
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
                api.emit(1, "pre", vec![api.tick() as f32]);
            }
        }
        fn post_step(&mut self, api: &mut WorldApi<'_>, _: f32) {
            if self.name == "a" {
                self.state.push(api.body(1).unwrap().pose.translation.y);
                api.emit(1, "post", vec![]);
            }
        }
        fn hash(&self, h: &mut StateHasher) {
            for &v in &self.state {
                h.f32(v);
            }
        }
        fn telemetry(&self, _: EntityId) -> Vec<f32> {
            self.state.clone()
        }
    }
    #[test]
    fn ownership_queries_stages_and_next_tick_events() {
        let mut registry = Registry::default();
        registry
            .register("a", || {
                Box::new(Probe {
                    name: "a",
                    state: vec![],
                })
            })
            .unwrap();
        registry
            .register("b", || {
                Box::new(Probe {
                    name: "b",
                    state: vec![],
                })
            })
            .unwrap();
        assert!(registry.register("a", || unreachable!()).is_err());
        let mut world = World::new(60, &["a".into(), "b".into()], &registry).unwrap();
        world.spawn("a", 1, "").unwrap();
        world.spawn("b", 2, "").unwrap();
        world
            .add_script(1, |ctx| {
                if ctx.tick == 0 {
                    assert!(ctx.events.is_empty());
                } else {
                    assert_eq!(ctx.events.len(), 2);
                    assert_eq!(ctx.events[0].tick, ctx.tick - 1);
                    assert_eq!(ctx.events[0].name, "pre");
                    assert_eq!(ctx.events[1].name, "post");
                }
                ctx.inputs.insert(1, vec![2.0]);
            })
            .unwrap();
        for _ in 0..3 {
            world.step(Inputs::new());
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
        let states = world.telemetry("a", 1).unwrap();
        assert_eq!(typed.state, states);
        for pair in states.as_chunks::<2>().0 {
            assert!(pair[1] < pair[0], "Rapier must run between stages");
        }
        assert_eq!(states[1], states[2]);
    }
}
