//! Slowly blend the places around the first ear. A single bank of beds keeps playing through
//! weather changes, even when the app is asleep between frames.

use glam::{DVec3, Vec3};
use lohko_sound::{Scene, Voice};

use super::bank;
use crate::{components, host::World, tree::Id, value::Value, weather::Weather};

const NATURE: u64 = super::RAIN | 1 << 59;

#[derive(Default)]
pub(super) struct Nature {
    last: Option<u64>,
    survey: Option<(u64, DVec3, Habitat)>,
    gains: [f32; 4],
}

#[derive(Default)]
struct Habitat {
    birds: f32,
    insects: f32,
    water: f32,
    under: bool,
}

impl Habitat {
    fn shore(&mut self, distance: f64, submerged: bool) {
        self.water = self
            .water
            .max((1.0 - distance as f32 / 18.0).clamp(0.0, 1.0));
        self.under |= submerged;
    }

    fn pond(&mut self, world: &World, id: Id, here: DVec3) {
        let get = |key| world.tree.get(id, key);
        if get("area.on") == Some(&Value::Flag(false)) {
            return;
        }
        let Some(size) = get("shape.size").and_then(components::sizes) else {
            return;
        };
        let frame = world.frame(id);
        let [x, y, z] = frame.seen(here.to_array());
        let depth = match (get("shape.form").and_then(Value::text), size.as_slice()) {
            (Some("box"), [w, h, d]) => {
                let dx = (x.abs() - w / 2.0).max(0.0);
                let dz = (z.abs() - d / 2.0).max(0.0);
                self.shore(
                    dx.hypot(dz).hypot(y - h) * frame.scale,
                    dx == 0.0 && dz == 0.0 && (0.0..*h).contains(&y),
                );
                return;
            }
            (Some("ball"), [r]) => r - x.hypot(y).hypot(z),
            (Some("capsule"), [r, h]) if *h >= 2.0 * r => {
                r - x.hypot(y - y.clamp(*r, h - r)).hypot(z)
            }
            _ => return,
        };
        self.shore(depth.abs() * frame.scale, depth > 0.0);
    }

    fn around(world: &World, here: DVec3) -> Self {
        let mut h = Self::default();
        for &id in world.tree.with("area.liquid") {
            h.pond(world, id, here);
        }
        let Some(id) = world.first_land() else {
            // A hand-built outdoor scene with sky.nature.
            h.birds = 0.65;
            h.insects = 0.7;
            return h;
        };
        let [x, y, z] = world.frame(id).seen(here.to_array());
        world.land(id, |lay, dug| {
            let Some((height, biome)) = lay.nature([x, z]) else {
                return;
            };
            let (birds, insects) = match biome {
                "forest" | "jungle" => (1.0, 0.9),
                "swamp" => (0.8, 1.0),
                "taiga" => (0.7, 0.25),
                "steppe" | "savanna" => (0.4, 0.75),
                "city" => (0.22, 0.13),
                _ => (0.0, 0.0),
            };
            let ground = (1.0 - ((y - height).abs() as f32 - 6.0).max(0.0) / 55.0).max(0.0);
            let trees = world
                .tree
                .get(id, "terrain.trees")
                .and_then(Value::number)
                .unwrap_or(1.0);
            h.birds = birds * ground * (0.3 + 0.7 * trees.min(1.0) as f32);
            h.insects = insects * ground;
            // Check the actual water column, including changes made by the app.
            if y > -18.0 {
                for (dx, dz) in [(0., 0.), (7., 0.), (-7., 0.), (0., 7.), (0., -7.)] {
                    let water = lay.water_at([x + dx, z + dz], dug);
                    if let Some([top, _]) = water.filter(|[top, _]| (y - top).abs() < 18.0) {
                        let distance = DVec3::new(dx, y - top, dz).length();
                        h.shore(distance, dx == 0.0 && dz == 0.0 && y < top);
                        if dx == 0.0 && dz == 0.0 {
                            h.birds *= 0.12;
                            h.insects *= 0.12;
                        }
                        break;
                    }
                }
            }
        });
        h
    }
}

impl Nature {
    pub fn listen(
        &mut self,
        world: &World,
        here: DVec3,
        weather: Weather,
        gain: f32,
        night: f32,
        scene: &mut Scene,
    ) {
        let now = world.now;
        let survey = self.survey.get_or_insert_with(Default::default);
        if self.last.is_none()
            || now < survey.0
            || now - survey.0 >= 12
            || here.distance_squared(survey.1) >= 4.0
        {
            *survey = (now, here, Habitat::around(world, here));
        }
        let h = &survey.2;
        let wind = (weather.wind.length() as f32 / 14.0).min(1.0);
        let calm = (1.0 - weather.rain as f32).powi(2) * (1.0 - 0.65 * wind);
        let levels = [
            0.29 * wind,
            0.32 * h.birds * (1.0 - night) * calm,
            0.085 * h.insects * night * calm,
            0.24 * h.water,
        ];
        let blend = match self.last.replace(now) {
            Some(last) if now >= last => 1.0 - (-((now - last) as f32) / 24.0).exp(),
            _ => 1.0,
        };
        let outside = if h.under { 0.12 } else { 1.0 };
        let pitch = [
            0.82 + wind * 0.32,
            1.0,
            0.97,
            if h.under { 0.45 } else { 1.0 },
        ];
        for (i, name) in ["@wind", "@birds", "@insects", "@water"]
            .into_iter()
            .enumerate()
        {
            let target = gain * levels[i] * if i == 3 { 1.0 } else { outside };
            self.gains[i] += (target - self.gains[i]) * blend;
            let volume = self.gains[i] * weather.volume as f32;
            if volume < 0.0005 {
                continue;
            }
            let sound = bank::get(name).expect("a nature loop");
            let from = (weather.seconds * f64::from(pitch[i])) % sound.seconds();
            scene.voices.push((
                NATURE | i as u64,
                Voice {
                    sound,
                    repeat: true,
                    from,
                    volume,
                    pitch: pitch[i],
                    place: Vec3::ZERO,
                    speed: Vec3::ZERO,
                    near: 1.0,
                    far: 2.0,
                    cone: None,
                    flat: true,
                    group: None,
                },
            ));
        }
    }
}
