//! Things that fall, roll and walk on Lohko worlds. Holodeck's `sim` crate does the
//! physics, in steps of 1/60 s that come out the same on every machine.
//!
//! The world itself stays an octree. Around whatever moves, a [`Ground`] is asked for
//! the surface of its chunks, which are solid until nothing is near them any more.
//! Physics counts in `f32`, too coarse for a world of thousands of kilometres, so it
//! runs around an origin that follows what it is about.

mod bodies;
mod shape;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use glam::{DVec3, Vec3};
use holodeck_sim::{EntityId, Inputs, Registry, World};

use bodies::{Bodies, NAME, Order, Wet};
pub use shape::{Piece, Shape, Weight};

/// Height of a walker's eyes over the feet, in metres.
pub const EYE: f64 = 1.7;
/// Steps per second.
pub const RATE: u32 = 60;
/// More things than this push out the oldest.
pub const MOST: usize = 200;
/// Metres from the origin at which it moves.
const FAR: f64 = 512.0;
/// The origin is a multiple of this, which is exact in `f32` and a whole number of
/// chunks, unless they are larger.
const ROUND: f64 = 64.0;
/// Things farther than this from what the origin follows are dropped when it moves.
const LOST: f64 = 2048.0;
/// Slower machines run behind rather than do more steps than this at once.
const AT_ONCE: u32 = 6;
/// Metres around a moving thing where the ground must be solid: to the sides, below and
/// above. Trunks belong to the chunk of their foot, which may be far below.
const AROUND: [f64; 3] = [2.0, 12.0, 2.0];
/// Worlds have nothing under height 0. What falls this far below is gone.
pub const GONE: f64 = -50.0;
/// Ground is let go this much farther away than it was asked for.
const KEEP: f64 = 6.0;

/// The solid part of a world.
pub trait Ground {
    /// Side of a chunk in metres, a power of two.
    fn size(&self) -> f64;
    /// What is solid in a chunk, by its place in the grid of chunks from the world's
    /// origin. None if there is nothing. Positions are in metres from its low corner.
    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid>;

    /// If a place is in a liquid, the height of its surface above there.
    fn liquid(&mut self, _place: DVec3) -> Option<f64> {
        None
    }
}

/// What is solid in a chunk.
#[derive(Clone, Debug, Default)]
pub struct Solid {
    /// Seen from outside, their corners go around to the left.
    pub triangles: Vec<[[f32; 3]; 3]>,
}

/// Where something loose is, for drawing.
#[derive(Clone, Copy, Debug)]
pub struct Loose {
    /// What the caller said it is.
    pub what: usize,
    pub position: DVec3,
    /// A quaternion: x, y, z and w.
    pub turn: [f32; 4],
}

pub struct Physics {
    world: World,
    /// What the next body is, for the system to pick up.
    order: Rc<RefCell<Option<Order>>>,
    /// What is in a liquid in the next step.
    wet: Wet,
    origin: DVec3,
    /// Bodies of each chunk that is solid now.
    chunks: BTreeMap<[i32; 3], Vec<EntityId>>,
    /// What is loose and what it is to the caller, the oldest first.
    loose: BTreeMap<EntityId, (Rc<Shape>, usize)>,
    walker: Option<EntityId>,
    next: EntityId,
    /// Seconds that are not simulated yet.
    late: f64,
}

fn new_world(order: &Rc<RefCell<Option<Order>>>, wet: &Wet) -> World {
    let mut world = World::new(RATE, &[], &Registry::default()).expect("a rate over 0");
    let bodies = Bodies::new(order.clone(), wet.clone());
    world
        .add_system(Box::new(bodies))
        .expect("the only system there is");
    world
}

impl Physics {
    /// Nothing yet, around a place.
    pub fn new(place: DVec3) -> Self {
        let (order, wet) = (Rc::default(), Wet::default());
        Self {
            world: new_world(&order, &wet),
            order,
            wet,
            origin: round(place),
            chunks: BTreeMap::new(),
            loose: BTreeMap::new(),
            walker: None,
            next: 0,
            late: 0.0,
        }
    }

    /// Let something go at a place, with a speed in metres per second. `what` comes back in
    /// [`Loose`].
    pub fn throw(&mut self, what: usize, shape: &Rc<Shape>, place: DVec3, speed: Vec3) {
        if self.loose.is_empty() && self.walker.is_none() {
            self.move_origin(round(place));
        }
        while self.loose.len() >= MOST {
            let (oldest, _) = self.loose.pop_first().expect("there are some");
            self.remove(oldest);
        }
        let at = self.local(place);
        let id = self.spawn(Order::Loose {
            shape: shape.clone(),
            at,
            turn: [0.0, 0.0, 0.0, 1.0],
            speed: speed.to_array(),
            spin: [0.0; 3],
        });
        if let Some(id) = id {
            self.loose.insert(id, (shape.clone(), what));
        }
    }

    /// Remove all that is loose.
    pub fn clear(&mut self) {
        for id in std::mem::take(&mut self.loose).into_keys() {
            self.remove(id);
        }
    }

    /// Put a walker's feet on the ground near a place, or take the walker away.
    pub fn stand(&mut self, ground: &mut dyn Ground, feet: Option<DVec3>) {
        if let Some(old) = self.walker.take() {
            self.remove(old);
        }
        let Some(feet) = feet else { return };
        if (feet - self.origin).abs().max_element() > FAR {
            self.follow(feet);
        }
        self.solidify(ground, feet, Vec3::ZERO, 1.0);
        let at = self.local(feet);
        self.walker = self.spawn(Order::Walker { feet: at });
    }

    /// Let time pass. The walker wants to go `wish`, in metres per second; more than 0 up
    /// is a jump. Gives the number of steps made.
    pub fn go(&mut self, ground: &mut dyn Ground, wish: Vec3, seconds: f64) -> u32 {
        if self.loose.is_empty() && self.walker.is_none() {
            return 0;
        }
        self.late += seconds;
        // A little less, or rounding would now and then make it one step fewer.
        let due = (self.late * RATE as f64 + 1e-6) as u32;
        let steps = due.min(AT_ONCE);
        self.late -= due as f64 / RATE as f64;
        for _ in 0..steps {
            self.step(ground, wish);
        }
        steps
    }

    /// One step.
    pub fn step(&mut self, ground: &mut dyn Ground, wish: Vec3) {
        let middle = match self.walker.and_then(|id| self.bodies().place(id)) {
            Some(at) => Some(at),
            None => self
                .loose
                .keys()
                .last()
                .and_then(|&id| self.bodies().place(id)),
        };
        if let Some(middle) = middle
            && DVec3::from_array(middle.map(f64::from)).abs().max_element() > FAR
        {
            self.follow(self.origin + DVec3::from_array(middle.map(f64::from)));
        }
        let moving: Vec<_> = self.bodies().moving().collect();
        for (place, speed, reach) in moving {
            let place = self.origin + DVec3::from_array(place.map(f64::from));
            self.solidify(ground, place, Vec3::from_array(speed), reach);
        }
        self.soak(ground);
        // Not in each step, as nothing depends on it.
        if self.world.tick().is_multiple_of(RATE as u64) {
            self.let_go(ground.size());
            let gone = (GONE - self.origin.y) as f32;
            let fallen = |id: &EntityId| self.bodies().place(*id).is_none_or(|p| p[1] < gone);
            let fallen: Vec<_> = self.loose.keys().copied().filter(fallen).collect();
            for id in fallen {
                self.loose.remove(&id);
                self.remove(id);
            }
        }
        let wishes = self.walker.map(|id| (id, wish.to_array().to_vec()));
        self.world.step(wishes.into_iter().collect::<Inputs>());
    }

    /// Find out what is in a liquid.
    fn soak(&mut self, ground: &mut dyn Ground) {
        let lowest: Vec<_> = self.bodies().lowest().collect();
        let mut wet = self.wet.borrow_mut();
        wet.clear();
        for (id, place) in lowest {
            let place = self.origin + DVec3::from_array(place.map(f64::from));
            if let Some(top) = ground.liquid(place) {
                wet.insert(id, (top - self.origin.y) as f32);
            }
        }
    }

    /// Forget the ground, as it has changed. It becomes solid again where it is needed.
    pub fn forget_ground(&mut self) {
        for id in std::mem::take(&mut self.chunks).into_values().flatten() {
            self.remove(id);
        }
    }

    /// Where the walker's feet are now.
    pub fn feet(&self) -> Option<DVec3> {
        let feet = self.bodies().feet(self.walker?, self.part())?;
        Some(self.origin + DVec3::from_array(feet.map(f64::from)))
    }

    /// Does the walker stand on something?
    pub fn stands(&self) -> bool {
        self.bodies().stands()
    }

    /// All that is loose, the oldest first.
    pub fn loose(&self) -> impl Iterator<Item = Loose> {
        self.loose.iter().filter_map(|(&id, &(_, what))| {
            let (at, turn) = self.bodies().pose(id, self.part())?;
            Some(Loose {
                what,
                position: self.origin + DVec3::from_array(at.map(f64::from)),
                turn,
            })
        })
    }

    /// How many things are loose, and how many chunks are solid.
    pub fn counts(&self) -> (usize, usize) {
        (self.loose.len(), self.chunks.len())
    }

    /// Changes with anything that matters for what comes next.
    pub fn hash(&self) -> u64 {
        self.world.state_hash()
    }

    /// How far time is between the last two steps, 0 to 1.
    fn part(&self) -> f32 {
        (self.late * RATE as f64).clamp(0.0, 1.0) as f32
    }

    fn bodies(&self) -> &Bodies {
        self.world.system().expect("it was added at the start")
    }

    fn local(&self, place: DVec3) -> [f32; 3] {
        (place - self.origin).as_vec3().to_array()
    }

    fn spawn(&mut self, order: Order) -> Option<EntityId> {
        let id = self.next;
        self.next += 1;
        self.order.replace(Some(order));
        // Shapes without a volume are refused.
        self.world.spawn(NAME, id, "").ok().map(|()| id)
    }

    fn remove(&mut self, id: EntityId) {
        // It fails only for what is gone already.
        let _ = self.world.command(NAME, id, "remove");
    }

    /// Make the ground around something solid.
    fn solidify(&mut self, ground: &mut dyn Ground, place: DVec3, speed: Vec3, reach: f32) {
        let size = ground.size();
        // As far as it may get in a tenth of a second.
        let ahead = speed.as_dvec3() * 0.1;
        let [side, below, above] = AROUND.map(|v| v + reach as f64);
        let low = place + ahead.min(DVec3::ZERO) - DVec3::new(side, below, side);
        let high = place + ahead.max(DVec3::ZERO) + DVec3::new(side, above, side);
        let [low, high] = [low, high].map(|p| (p / size).floor().as_ivec3());
        for y in low.y..=high.y {
            for z in low.z..=high.z {
                for x in low.x..=high.x {
                    if !self.chunks.contains_key(&[x, y, z]) {
                        self.load(ground, [x, y, z], size);
                    }
                }
            }
        }
    }

    fn load(&mut self, ground: &mut dyn Ground, chunk: [i32; 3], size: f64) {
        let mut made = Vec::new();
        if let Some(Solid { triangles }) = ground.load(chunk) {
            let corner = DVec3::from_array(chunk.map(|c| c as f64 * size));
            let at = self.local(corner);
            if !triangles.is_empty() {
                made.extend(self.spawn(Order::Surface { triangles, at }));
            }
        }
        self.chunks.insert(chunk, made);
    }

    /// Let go of the ground that nothing is near.
    fn let_go(&mut self, size: f64) {
        let mut near = BTreeSet::new();
        for (place, _, reach) in self.bodies().all() {
            let place = self.origin + DVec3::from_array(place.map(f64::from));
            let [side, below, above] = AROUND.map(|v| v + reach as f64 + KEEP);
            let low = place - DVec3::new(side, below, side);
            let high = place + DVec3::new(side, above, side);
            let [low, high] = [low, high].map(|p| (p / size).floor().as_ivec3());
            for y in low.y..=high.y {
                for z in low.z..=high.z {
                    near.extend((low.x..=high.x).map(|x| [x, y, z]));
                }
            }
        }
        let gone: Vec<_> = self
            .chunks
            .keys()
            .filter(|c| !near.contains(*c))
            .copied()
            .collect();
        for chunk in gone {
            for id in self.chunks.remove(&chunk).into_iter().flatten() {
                self.remove(id);
            }
        }
    }

    /// Move the origin near a place, and drop what is far from there.
    fn follow(&mut self, place: DVec3) {
        let origin = round(place);
        let by = (self.origin - origin).as_vec3().to_array();
        self.loose.retain(|id, _| {
            let at = self.world.system::<Bodies>().and_then(|b| b.place(*id));
            at.is_some_and(|at| (0..3).all(|a| (at[a] + by[a]).abs() < LOST as f32))
        });
        let mut orders: Vec<(EntityId, Order)> = Vec::new();
        for (&id, (shape, _)) in &self.loose {
            let state = self.bodies().state(id).expect("those left are there");
            orders.push((id, state.order(shape.clone(), by)));
        }
        let walker = self
            .walker
            .and_then(|id| Some((id, self.bodies().walker(by)?)));
        self.move_origin(origin);
        for (id, order) in orders.into_iter().chain(walker) {
            self.order.replace(Some(order));
            self.world
                .spawn(NAME, id, "")
                .expect("it was there before the move");
        }
    }

    /// Start anew around another origin, with nothing in the world.
    fn move_origin(&mut self, origin: DVec3) {
        self.origin = origin;
        self.chunks.clear();
        self.world = new_world(&self.order, &self.wet);
    }
}

fn round(place: DVec3) -> DVec3 {
    (place / ROUND).round() * ROUND
}
