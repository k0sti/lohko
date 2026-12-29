//! What a guest makes solid only when someone comes near. It runs no more than its own people
//! ahead, and the host puts right all that differs, so what is far from them needs no body. To make
//! those of a whole world at once would take seconds, in which nothing moves.

use std::collections::BTreeSet;

use glam::DVec3;

use super::{Ray3, Sim, form, goes_along, holder, three};
use crate::{
    host::World,
    solids,
    tree::{Id, Tree},
};

/// How far a model may reach from its node, in metres. It isn't known before the model is made. The
/// few that are larger are solid a little late at their far ends.
const MODEL: f64 = 40.0;
/// All that is so near to someone has its body, and what they reach in a second.
const GAP: f64 = 24.0;
/// What is nearer than this is made before it is needed.
const SOON: f64 = 120.0;
/// So many times as long as it took to make one, nothing else is made before it is needed.
const PAUSE: f64 = 9.0;

/// A body that isn't made yet.
#[derive(Clone, Copy)]
pub(super) struct Later {
    at: DVec3,
    reach: f64,
}

impl Later {
    /// How far a place is from what may be solid of it.
    fn from(&self, place: DVec3) -> f64 {
        self.at.distance(place) - self.reach
    }
}

/// Where a body is and how far it reaches, if it can wait.
fn later(world: &World, body: Id) -> Option<Later> {
    let tree: &Tree = &world.tree;
    if !world.models.waiting || !tree.has(body) || holder(tree, body) != Some(body) {
        return None;
    }
    let own = tree.get(body, "body.kind").is_some();
    let at = DVec3::from(world.frame(body).at);
    let mut reach = 0.0f64;
    let mut next = vec![body];
    while let Some(id) = next.pop() {
        let free = |down: &&Id| {
            tree.get(**down, "body.kind").is_none() && (own || goes_along(tree, **down))
        };
        next.extend(tree.down(id).iter().filter(free));
        let frame = world.frame(id);
        let away = DVec3::from(frame.at).distance(at);
        let far = match form(tree, id) {
            // Its ground is made around those who stand on it.
            Some("cells") => return None,
            Some("model" | "car") => MODEL * frame.scale.abs().max(1.0),
            None if goes_along(tree, id) => MODEL * frame.scale.abs().max(1.0),
            None => continue,
            Some(form) => {
                let solid = solids::plain(world, id, form, frame).ok()?;
                let around = solid.shape.compute_aabb(&solids::pose(&solid.at));
                let half = f64::from(around.half_extents().length());
                let middle = around.center().to_array().map(f64::from);
                DVec3::from(middle).distance(frame.at.into()) + half
            }
        };
        reach = reach.max(away + far);
    }
    (at.is_finite() && reach.is_finite()).then_some(Later { at, reach })
}

impl Sim {
    /// Makes a body, or notes that it is to be made when someone comes near.
    pub(super) fn make_or_wait(&mut self, world: &mut World, id: Id) {
        self.later.remove(&id);
        let new = !self.bodies.contains_key(&id);
        match later(world, id).filter(|_| new) {
            Some(later) => _ = self.later.insert(id, later),
            None => self.make(world, id),
        }
    }

    /// A body, or something of it, is somewhere else.
    pub(super) fn moved_later(&mut self, world: &World, id: Id) {
        if self.later.contains_key(&id)
            && let Some(now) = later(world, id)
        {
            self.later.insert(id, now);
        }
    }

    /// Now it is needed.
    pub(super) fn make_now(&mut self, world: &mut World, id: Id) {
        if self.later.remove(&id).is_some() {
            self.make(world, id);
            if world.tree.get(id, "joint.form").is_some() {
                self.join(world, id);
            }
        }
    }

    /// Makes what these people may meet in this step, and one more that they are coming to, now and
    /// then.
    pub(super) fn come_near(&mut self, world: &mut World, people: Option<&BTreeSet<Id>>) {
        let Some(people) = people.filter(|_| !self.later.is_empty()) else {
            return;
        };
        let tree = &world.tree;
        let person = |id: &Id| {
            let speed = three(tree, *id, "body.speed").unwrap_or_default();
            let at = DVec3::from(world.frame(*id).at);
            (at, GAP + DVec3::from(speed).length())
        };
        let there = people.iter().filter(|id| tree.has(**id));
        let people: Vec<(DVec3, f64)> = there.map(person).collect();
        let far = |later: &Later| {
            let each = people.iter().map(|(at, gap)| later.from(*at) - gap);
            each.fold(f64::INFINITY, f64::min)
        };
        let all = self.later.iter().map(|(id, later)| (far(later), *id));
        let (now, soon): (Vec<_>, Vec<_>) = all
            .filter(|(far, _)| *far < SOON)
            .partition(|(far, _)| *far <= 0.0);
        for (_, id) in now {
            self.make_now(world, id);
        }
        let start = lohko_terrain::now_ms();
        let next = soon
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, id)) = next.filter(|_| start >= self.pause) {
            self.make_now(world, id);
            let end = lohko_terrain::now_ms();
            self.pause = end + (end - start) * PAUSE;
        }
    }

    /// Makes what a ray may meet.
    pub(super) fn come_along(&mut self, world: &mut World, (from, along, far): Ray3) {
        let (from, way) = (DVec3::from(from), DVec3::from(along) * far);
        let meets = |later: &Later| {
            let part = (later.at - from).dot(way) / way.length_squared().max(1e-12);
            later.from(from + way * part.clamp(0.0, 1.0)) <= 0.0
        };
        let all = self.later.iter().filter(|(_, later)| meets(later));
        let all: Vec<Id> = all.map(|(id, _)| *id).collect();
        all.into_iter().for_each(|id| self.make_now(world, id));
    }
}
