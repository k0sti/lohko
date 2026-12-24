//! Solid ground for marbles that roam: that of the land around each of them, at its finest,
//! with the course in it and tree trunks. It is made on a thread of its own. Marbles wait
//! where there is none yet.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

use atom_demo::{plants::models::Forms, solid::Huge, world::World};
use atom_physics::Ground;
use glam::{DVec3, Vec3};
use rapier3d::prelude::ColliderBuilder;

use crate::{
    place::{self, Site},
    sim::{Id, Sim, surface},
};

/// By its place among all chunks of the finest size.
pub type Chunk = [i32; 3];

/// Metres along a chunk.
const SIZE: f64 = 32.0;
/// Metres around a marble in which there must be ground, and in which it should be made.
const MUST: f64 = 2.0;
const SOON: f64 = 10.0;
/// Ground is made for where marbles are in so many seconds.
const LATER: f32 = 1.2;
/// Metres from all marbles where it is taken away.
const LEFT: f64 = 110.0;

pub struct Soil {
    wants: Sender<Chunk>,
    laid: Receiver<(Chunk, Option<ColliderBuilder>)>,
    /// Those that were asked for. True if they are there.
    known: HashMap<Chunk, bool>,
    origin: DVec3,
    /// Let time stand still instead of the marbles, as when nobody looks.
    pub patient: bool,
}

/// Chunks that a cube around a place in the world meets.
fn around(place: DVec3, reach: f64) -> impl Iterator<Item = Chunk> {
    let edge = |by: f64| ((place + by) / SIZE).floor().as_ivec3();
    let (low, high) = (edge(-reach), edge(reach));
    (low.x..=high.x).flat_map(move |x| {
        (low.y..=high.y).flat_map(move |y| (low.z..=high.z).map(move |z| [x, y, z]))
    })
}

impl Soil {
    pub fn new(site: Arc<Site>) -> Self {
        let (wants, from_wants) = mpsc::channel::<Chunk>();
        let (to_laid, laid) = mpsc::channel();
        let origin = site.origin();
        // A ship is in the water, and marbles float in it.
        let hard_water = site.berth.is_none();
        std::thread::spawn(move || {
            let mut world = World::inlaid(&place::params(), Some(&Forms::default()), site);
            let mut ground = Huge {
                land: &mut world.land,
                hard_water,
            };
            assert_eq!(ground.size(), SIZE);
            for chunk in from_wants {
                let corner = glam::IVec3::from_array(chunk).as_dvec3() * SIZE - origin;
                let solid = ground.load(chunk).and_then(|s| surface(&s.triangles));
                let solid = solid.map(|s| s.translation(corner.as_vec3().to_array().into()));
                if to_laid.send((chunk, solid)).is_err() {
                    return;
                }
            }
        });
        Self {
            wants,
            laid,
            known: HashMap::new(),
            origin,
            patient: false,
        }
    }

    fn want(&mut self, chunk: Chunk) {
        if !self.known.contains_key(&chunk) && self.wants.send(chunk).is_ok() {
            self.known.insert(chunk, false);
        }
    }

    fn lay(&mut self, sim: &mut Sim, (chunk, solid): (Chunk, Option<ColliderBuilder>)) {
        self.known.insert(chunk, true);
        sim.lay(chunk, solid);
    }

    /// Bring the ground up to date for marbles with these places and speeds. True if there is
    /// some for all of them. Those without a number do not wait for it, as the ship carries them.
    pub fn tend(&mut self, sim: &mut Sim, marbles: &[(Option<Id>, Vec3, Vec3)]) -> bool {
        while let Ok(laid) = self.laid.try_recv() {
            self.lay(sim, laid);
        }
        let origin = self.origin;
        let place = |p: Vec3| origin + p.as_dvec3();
        let must: Vec<(Option<Id>, Vec<Chunk>)> = marbles
            .iter()
            .map(|(id, p, _)| (*id, around(place(*p), MUST).collect()))
            .collect();
        let soon: Vec<Chunk> = marbles
            .iter()
            .flat_map(|(_, p, speed)| {
                around(place(*p), SOON).chain(around(place(*p + *speed * LATER), SOON))
            })
            .collect();
        let most_needed = must.iter().flat_map(|(_, chunks)| chunks);
        for chunk in most_needed.chain(&soon) {
            self.want(*chunk);
        }
        let mut whole = true;
        for (id, chunks) in &must {
            let missing = |s: &Self| chunks.iter().any(|c| s.known.get(c) != Some(&true));
            while self.patient && missing(self) {
                match self.laid.recv() {
                    Ok(laid) => self.lay(sim, laid),
                    Err(_) => break,
                }
            }
            if let Some(id) = id {
                sim.hold(*id, missing(self));
            }
            whole &= !missing(self);
        }

        let places: Vec<DVec3> = marbles.iter().map(|(_, p, _)| place(*p)).collect();
        self.known.retain(|chunk, there| {
            let middle = (glam::IVec3::from_array(*chunk).as_dvec3() + 0.5) * SIZE;
            // What is still being made is taken away later.
            let stays = !*there || places.iter().any(|p| p.distance(middle) < LEFT);
            if !stays {
                sim.lift(*chunk);
            }
            stays
        });
        whole
    }
}
