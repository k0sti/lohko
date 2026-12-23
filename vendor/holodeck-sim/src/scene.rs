//! Shared acceptance scene: identical code in native and browser Workers.
use crate::*;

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

pub fn scene_hashes(tick_hz: u32, ticks: u32) -> Result<Vec<u64>, String> {
    let mut registry = Registry::default();
    registry.register("test-force", || Box::<ForceSystem>::default())?;
    let mut world = World::new(tick_hz, &["test-force".into()], &registry)?;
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

#[cfg(test)]
mod tests {
    use super::*;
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
