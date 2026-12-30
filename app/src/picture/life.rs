//! Keep a few places from the meshes as they arrive, including those from workers.
//! A square belongs to the land. Looking the other way doesn't move it.

use super::*;
use crate::{app::STEPS_A_SECOND, lights, weather::Weather};
use lohko_render::particles::{Group, Groups, Kind};
use lohko_terrain::{
    landscape::hash,
    plants::{Species, who},
    terrain::{CHUNK_CELLS, SEA_METRES, metres},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Site {
    Grass,
    Water,
    Flower,
}

#[derive(Clone, Copy)]
struct Place {
    site: Site,
    at: DVec3,
    seed: u32,
}

#[derive(Default)]
pub(super) struct Places(HashMap<ChunkKey, Vec<Place>>);

impl Places {
    pub fn remove(&mut self, key: ChunkKey) {
        self.0.remove(&key);
    }

    pub fn insert(&mut self, key: ChunkKey, mesh: &Mesh) {
        let (lod, coord) = key;
        let wide = metres(lod);
        if wide > 32.0 {
            return;
        }
        let base = DVec3::from(coord.map(f64::from)) * wide;
        let mut places = [None; 64];
        let mut add = |site, pos: Vec3| {
            let at = base + pos.as_dvec3();
            if at.y <= SEA_METRES {
                return;
            }
            let tile = |v: f32| ((v / 4.0) as usize).min(7);
            let here = &mut places[tile(pos.x) + 8 * tile(pos.z)];
            if here.is_none_or(|p: Place| p.site < site) {
                let seed = hash((at.x / 4.0) as i32, (at.z / 4.0) as i32, 71);
                *here = Some(Place { site, at, seed });
            }
        };
        // Plants are already absent under the houses and where the ground was dug.
        for plant in &mesh.plants {
            let instance = plant.instance;
            let foot = Vec3::from(instance.position);
            match who(plant.model).0 {
                Species::Flower => add(Site::Flower, foot + Vec3::Y * 0.43 * instance.height),
                Species::Tuft | Species::Fern | Species::Reed => {
                    add(Site::Grass, foot + Vec3::Y * 0.34)
                }
                _ => {}
            }
        }
        if base.y >= SEA_METRES {
            let cell = wide as f32 / CHUNK_CELLS as f32;
            for patch in &mesh.patches[mesh.patches.len() - mesh.seas..] {
                let [a, _, c] = patch.triangles()[0].map(Vec3::from);
                add(Site::Water, (a + c) * (0.5 * cell));
            }
        }
        let all: Vec<_> = places.into_iter().flatten().collect();
        if !all.is_empty() {
            self.0.insert(key, all);
        }
    }
}

fn insects(place: Place, sun: f32, all: &mut Vec<Group>) {
    let Place { site, at, seed } = place;
    let mut add = |kind, count, reach, width, colour| {
        all.push(Group {
            at,
            seed,
            kind,
            count,
            reach,
            width,
            colour,
            drift: Vec3::ZERO,
        })
    };
    let water = site == Site::Water;
    if sun > 0.06 {
        if water {
            if seed.is_multiple_of(4) {
                add(Kind::Dragonfly, 2, 1.8, 0.085, Vec3::ONE);
            }
        } else {
            if site == Site::Flower || seed.is_multiple_of(3) {
                add(Kind::Butterfly, 2, 1.4, 0.092, Vec3::ONE);
            }
            if site == Site::Flower {
                add(Kind::Bee, 3, 0.5, 0.032, Vec3::ONE);
            }
        }
    } else {
        if water && sun > -0.18 && seed.is_multiple_of(3) {
            add(Kind::Midge, 14, 0.49, 0.015, Vec3::splat(1.3));
        }
        if !water || seed.is_multiple_of(3) {
            add(Kind::Firefly, 4, 1.75, 0.115, Vec3::new(0.82, 1.0, 0.23));
        }
    }
}

pub(super) struct Scene {
    pub weather: Option<Weather>,
    pub sun: f32,
    pub between: f64,
    pub ease: f32,
    pub seconds: f32,
}

impl Scene {
    pub fn gather(
        &self,
        app: &App,
        land: Option<&Ground>,
        eye: DVec3,
        hidden: &BTreeSet<Id>,
        groups: &mut Groups,
    ) {
        let all = &mut groups.all;
        all.clear();
        if self.seconds == 0.0 {
            return;
        }
        let world = app.world();
        // Guests get the same clock. Keep enough bits for a wing beat after long runs.
        let time = (world.now as f64 + self.between) / STEPS_A_SECOND;
        groups.seconds = 1.0 + time.rem_euclid(86400.0) as f32;
        groups.ease = self.ease;
        let flies = self.ease >= 0.4
            && self.weather.is_some_and(|w| {
                w.insects && w.rain == 0.0 && w.snow == 0.0 && w.wind.length() < 9.0
            });
        let shift = land.map_or(DVec3::ZERO, |l| l.shift);
        if flies && let Some(land) = land {
            for key in &land.stream.drawn {
                if let Some(places) = land.places.0.get(key) {
                    for place in places {
                        if place.at.distance_squared(eye + shift) < 30.0 * 30.0 {
                            insects(*place, self.sun, all);
                        }
                    }
                }
            }
        }
        let tree = &world.tree;
        for &id in tree.with("particles.kind") {
            if hidden.contains(&id) {
                continue;
            }
            let Some(frame) = lights::seen(app, &world, id, self.between) else {
                continue;
            };
            let get = |key| tree.get(id, key);
            let offset = get("particles.at")
                .and_then(Value::three)
                .unwrap_or_default();
            let at = DVec3::from(frame.put(offset)) + shift;
            if flies
                && self.sun > 0.06
                && get("particles.kind").and_then(Value::text) == Some("bees")
            {
                all.push(Group {
                    at,
                    kind: Kind::Bee,
                    seed: id.0,
                    count: 12,
                    reach: 0.91,
                    width: 0.035,
                    colour: Vec3::ONE,
                    drift: Vec3::ZERO,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_place_per_square_and_flowers_first() {
        use lohko_render::mesh::{Instance, Plant};
        use lohko_terrain::plants::{DETAILS, VARIANTS};
        let plant = |species, x| Plant {
            model: (species as usize * VARIANTS * DETAILS) as u16,
            instance: Instance {
                position: [x, 1.0, 2.0],
                width: 1.0,
                height: 1.0,
                turn: [1.0, 0.0],
                color: [255; 4],
            },
        };
        let mesh = Mesh {
            plants: vec![
                plant(Species::Tuft, 1.0),
                plant(Species::Flower, 2.0),
                plant(Species::Tuft, 5.0),
            ],
            ..Mesh::default()
        };
        let mut places = Places::default();
        let key = (19, [1, 262144, 1]);
        places.insert(key, &mesh);
        let near = &places.0[&key];
        assert_eq!(near.len(), 2);
        assert!(near[0].site == Site::Flower);
        let seed = near[0].seed;
        places.remove(key);
        places.insert(key, &mesh);
        assert_eq!(places.0[&key][0].seed, seed);
    }

    #[test]
    fn flowers_and_water_have_different_visitors() {
        let visitors = |site, sun| {
            let mut all = Vec::new();
            insects(
                Place {
                    site,
                    at: DVec3::ZERO,
                    seed: 12,
                },
                sun,
                &mut all,
            );
            all.iter().map(|g| g.kind).collect::<Vec<_>>()
        };
        assert_eq!(visitors(Site::Flower, 0.7), [Kind::Butterfly, Kind::Bee]);
        assert_eq!(visitors(Site::Water, 0.7), [Kind::Dragonfly]);
        assert_eq!(visitors(Site::Water, 0.0), [Kind::Midge, Kind::Firefly]);
        assert_eq!(visitors(Site::Grass, -0.5), [Kind::Firefly]);
    }
}
