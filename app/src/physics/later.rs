//! What a guest makes solid only when someone comes near. It runs no more than its own people
//! ahead, and the host puts right all that differs, so what is far from them needs no body. To make
//! those of a whole world at once would take seconds, in which nothing moves.

use std::collections::BTreeSet;

use glam::DVec3;

use super::{Ray3, Sim, form, goes_along, holder, owner, part_of, text, three};
use crate::{
    host::World,
    models::Look,
    place::Frame,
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

/// What someone comes to in so many seconds has its land made before.
const AHEAD: f64 = 2.0;
/// The same for land: it takes longer, and nobody can go on without it.
const LAND_PAUSE: f64 = 3.0;
/// For so many milliseconds a step makes models of a body that is to come.
const PART: f64 = 4.0;
/// If there is nothing to make, it is looked for again after so many milliseconds.
const LOOKS: f64 = 50.0;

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

/// Where the parts of a model are is known only when it is made. This is the node of the topmost
/// one that isn't made yet and that a node, or something above it, is a part of.
fn unmade(world: &World, id: Id) -> Option<Id> {
    let tree = &world.tree;
    let is_part = |id: &Id| tree.get(*id, "model.part").is_some();
    let mut found = None;
    let mut at = Some(id);
    while let Some(part) = at {
        at = tree.up(part);
        if is_part(&part)
            && let Some(owner) = at.filter(|up| !is_part(up))
            && Look::of(tree, owner).is_some_and(|look| world.models.waits(&look))
        {
            found = Some(owner);
        }
    }
    found
}

/// The models of a body, and of all below it, that aren't made yet.
fn waiting(world: &World, body: Id) -> Vec<Look> {
    let mut all = Vec::new();
    let mut next = vec![unmade(world, body).unwrap_or(body)];
    while let Some(id) = next.pop() {
        next.extend(world.tree.down(id));
        all.extend(Look::of(&world.tree, id).filter(|look| world.models.waits(look)));
    }
    all
}

/// Where a body is and how far it reaches, if it can wait.
fn later(world: &World, body: Id) -> Option<Later> {
    let tree: &Tree = &world.tree;
    if !world.models.waiting || !tree.has(body) || holder(tree, body) != Some(body) {
        return None;
    }
    let own = tree.get(body, "body.kind").is_some();
    let at = DVec3::from(world.frame(unmade(world, body).unwrap_or(body)).at);
    let mut reach = 0.0f64;
    let mut next = vec![body];
    while let Some(id) = next.pop() {
        let free = |down: &&Id| {
            tree.get(**down, "body.kind").is_none() && (own || goes_along(tree, **down))
        };
        next.extend(tree.down(id).iter().filter(free));
        let form = form(tree, id);
        if form.is_none() && !goes_along(tree, id) {
            continue;
        }
        // To ask for the place of a part would make the model now.
        let owner = unmade(world, id);
        let frame = world.frame(owner.unwrap_or(id));
        let away = DVec3::from(frame.at).distance(at);
        let far = match form {
            // Its ground is made around those who stand on it.
            Some("cells") => return None,
            None | Some("model" | "car") => MODEL * frame.scale.abs().max(1.0),
            _ if owner.is_some() => MODEL * frame.scale.abs().max(1.0),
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

/// Goes on with the surfaces of all models that are solid with a body, as `Sim::gather` wants them.
/// True if they are there.
fn solid(world: &World, body: Id, time: impl Fn() -> bool) -> bool {
    let tree = &world.tree;
    if matches!(text(tree, body, "body.kind"), Some("moving" | "driven")) {
        return true;
    }
    let own = tree.get(body, "body.kind").is_some();
    let place = Frame {
        scale: 1.0,
        ..world.frame(body)
    };
    let mut next = vec![body];
    while let Some(id) = next.pop() {
        let with = |down: &&Id| {
            tree.get(**down, "body.kind").is_none() && (own || goes_along(tree, **down))
        };
        next.extend(tree.down(id).iter().filter(with));
        if form(tree, id).unwrap_or("model") != "model"
            || (form(tree, id).is_none() && !goes_along(tree, id))
        {
            continue;
        }
        let Some(made) = owner(tree, id).and_then(|id| world.made(id)) else {
            continue;
        };
        if let Some(part) = part_of(tree, id, &made) {
            let scale = world.frame(id).within(&place).scale;
            if !solids::go_on(&made, (part, scale, true), &time) {
                return false;
            }
        }
    }
    true
}

/// Where these people are, and how far from them all has its body.
pub(super) fn people(world: &World, all: &BTreeSet<Id>) -> Vec<(DVec3, f64)> {
    let tree = &world.tree;
    let person = |id: &Id| {
        let speed = three(tree, *id, "body.speed").unwrap_or_default();
        let at = DVec3::from(world.frame(*id).at);
        (at, GAP + DVec3::from(speed).length())
    };
    let there = all.iter().filter(|id| tree.has(**id));
    there.map(person).collect()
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
        let people = self::people(world, people);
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
            // Its models first, in parts. They are only kept for when they are needed, so nothing goes
            // another way because of it.
            let time = || lohko_terrain::now_ms() < start + PART;
            let models = waiting(world, id);
            if models.iter().all(|look| world.models.go_on(look, time)) && solid(world, id, time) {
                self.make_now(world, id);
            }
            let end = lohko_terrain::now_ms();
            self.pause = end + (end - start) * PAUSE;
        }
    }

    /// Makes a piece of the land that these people are coming to, now and then. It is only kept for
    /// when it is needed, so nothing goes another way because of it.
    pub(super) fn land_ahead(&mut self, world: &World, people: Option<&BTreeSet<Id>>) {
        let start = lohko_terrain::now_ms();
        let Some(people) = people.filter(|_| !self.grounds.is_empty() && start >= self.looks)
        else {
            return;
        };
        let tree = &world.tree;
        let mut made = false;
        'all: for id in self.grounds.keys() {
            let frame = world.frame(*id);
            for person in people.iter().filter(|p| tree.has(**p)) {
                let speed = three(tree, *person, "body.speed").unwrap_or_default();
                let at = DVec3::from(world.frame(*person).at);
                let there = at + DVec3::from(speed) * AHEAD;
                let way = [at, there].map(|v| DVec3::from(frame.seen(v.to_array())));
                if world.land(*id, |lay, dug| lay.make_along(way, dug)) == Some(true) {
                    made = true;
                    break 'all;
                }
            }
        }
        let end = lohko_terrain::now_ms();
        self.looks = end
            + if made {
                (end - start) * LAND_PAUSE
            } else {
                LOOKS
            };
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
