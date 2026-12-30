//! A guest runs the script of its own people ahead, so that they move at once and not when the
//! host has answered. A node asks for it with `input.ahead`. The host stays right: each packet says
//! which step of the guest it has heard, what was run ahead is taken back, and the steps after
//! that one are run again. What differs then is made up for within a few pictures.
//!
//! Only what a script does to its own node, and those below it, counts here. What it sends, makes,
//! digs or plays comes from the host.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use glam::DVec3;

use crate::{
    acts::{Act, Done},
    app::{App, STEPS_A_SECOND, from_engine, rate},
    host::World,
    input::Input,
    smooth::JUMP,
    tree::{Change, Id},
    value::Value,
};

/// So many steps are run ahead at most. With a slower answer one waits for the host.
const MOST: usize = 45;
/// Loose things so near to someone, in metres, are run ahead too, and no more of them than `LOOSE`.
/// Whoever is fast meets those that are farther: as far as they come in `SOON` seconds.
const NEAR: f64 = 6.0;
const SOON: f64 = 0.4;
const LOOSE: usize = 8;

/// What the people here did in one step.
struct Step {
    number: u32,
    input: Input,
    told: Vec<(i64, String, bool)>,
    acts: Vec<Done>,
}

#[derive(Default)]
pub(crate) struct Ahead {
    /// The devices here, as the host has them.
    input: Input,
    /// By the number that the guest gave.
    devices: BTreeMap<u32, i64>,
    acts: Vec<Done>,
    /// Those that the host has not answered.
    steps: VecDeque<Step>,
    last: u32,
    /// What they have changed.
    done: Vec<Change>,
    /// The nodes that are run ahead.
    nodes: BTreeSet<Id>,
    /// Bodies near them that they may push. Their scripts are not run.
    loose: BTreeSet<Id>,
    /// Where they were drawn before the packets after which no step was run again yet.
    owed: Option<BTreeMap<Id, DVec3>>,
    mistake: f64,
}

impl Ahead {
    pub fn sit(&mut self, device: u32, kind: &str, name: &str) {
        if let Ok(id) = self.input.add(kind, name, None) {
            self.devices.insert(device, id);
        }
    }

    pub fn rise(&mut self, device: u32) {
        if let Some(id) = self.devices.remove(&device) {
            self.input.remove(id);
        }
    }

    pub fn people(&mut self, all: &BTreeMap<u32, i64>) {
        for (device, id) in &self.devices {
            let person = all.get(device).copied();
            if self
                .input
                .devices
                .get(id)
                .is_some_and(|d| d.person != person)
            {
                _ = self.input.give(*id, person);
            }
        }
    }

    pub fn feel(&mut self, device: u32, control: &str, far: f64) {
        if let Some(id) = self.devices.get(&device) {
            self.input.feel(*id, control, far);
        }
    }

    pub fn press(&mut self, person: i64, action: &str, down: bool) {
        if let Some(id) = self.input.screen(person) {
            self.input.feel(id, action, down as u8 as f64);
        }
    }

    pub fn act(&mut self, person: i64, node: Id, act: &Act) {
        // What is done in the 2D tree waits for the host.
        if matches!(act, Act::Pointed(..)) && act.is_finite() && self.acts.len() < 100 {
            self.acts.push((person, node, act.clone()));
        }
    }

    pub fn is_on(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// The connection is another one, and all comes anew.
    pub fn reset(&mut self) {
        self.steps.clear();
        self.done.clear();
        self.nodes.clear();
        self.loose.clear();
        self.acts.clear();
        self.owed = None;
    }

    /// Lets a step go by. Gives its number if the host should know where it ends.
    pub fn pass(&mut self, app: &mut App) -> Option<u32> {
        app.smooth.steps.clear();
        if self.steps.len() >= MOST {
            return None;
        }
        let told = self.input.step(&app.package().actions);
        let acts = std::mem::take(&mut self.acts);
        if !self.is_on() {
            return None;
        }
        self.last = self.last.wrapping_add(1);
        let step = Step {
            number: self.last,
            input: self.input.clone(),
            told,
            acts,
        };
        self.steps.push_back(step);
        self.run(app, self.steps.len() - 1);
        Some(self.last)
    }

    /// How many steps the host has not answered.
    pub fn waits(&self) -> usize {
        self.steps.len()
    }

    /// The largest one since this was last asked.
    pub fn take_mistake(&mut self) -> f64 {
        std::mem::take(&mut self.mistake)
    }

    fn run(&mut self, app: &mut App, number: usize) {
        let who = (&self.nodes, &self.loose);
        let more = app.go_ahead(who, &self.steps[number], number as u64 + 1);
        let world = app.world.clone();
        app.smooth.stepped(&world.borrow(), &more);
        self.done.extend(more);
    }

    /// Takes a packet in with `apply`, after which the host has heard the step with this number.
    /// Then `catch_up` is due, once for all packets that have come.
    pub fn answered(
        &mut self,
        app: &mut App,
        number: u32,
        mine: &BTreeSet<i64>,
        apply: impl FnOnce(&mut App) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self.owed.take().unwrap_or_else(|| self.drawn(app));
        for change in std::mem::take(&mut self.done).into_iter().rev() {
            if let Change::Set { id, name, old, .. } = change {
                app.world_mut().tree.set(id, &name, old);
            }
        }
        apply(app)?;
        // Numbers begin anew after the largest.
        let heard = |s: &Step| number.wrapping_sub(s.number) < u32::MAX / 2;
        self.steps.retain(|s| !heard(s));
        let old = std::mem::take(&mut self.nodes);
        let tuning = app.smooth.tuning;
        self.nodes = if tuning.ahead {
            wanted(&app.world(), mine)
        } else {
            BTreeSet::new()
        };
        self.loose = if tuning.loose {
            bodies_near(&app.world(), &self.nodes)
        } else {
            BTreeSet::new()
        };
        app.smooth.steps.clear();
        if !self.is_on() {
            self.steps.clear();
            app.smooth.nudges.clear();
            app.world_mut().tree.take_changes();
            return Ok(());
        }
        if old.is_empty() {
            // Nobody has told it what has changed since.
            app.stand_still();
            app.world_mut().tree.take_changes();
        }
        app.smooth.trails.retain(|id, _| {
            let world = app.world.borrow();
            let mut own = self.nodes.union(&self.loose);
            !own.any(|own| world.tree.below(*id, *own))
        });
        self.owed = Some(before);
        Ok(())
    }

    /// Where those that are run ahead are drawn, and those that may be from now on.
    fn drawn(&self, app: &App) -> BTreeMap<Id, DVec3> {
        // As it would be drawn at the end of the last step.
        app.smooth.part.set(1.0);
        let mut all: BTreeSet<Id> = self.nodes.union(&self.loose).copied().collect();
        all.extend(bodies_near(&app.world(), &self.nodes));
        all.into_iter()
            .filter_map(|id| Some((id, drawn_at(app, id)?)))
            .collect()
    }

    /// Runs the steps again that the host has not heard, if packets have come.
    pub fn catch_up(&mut self, app: &mut App) {
        let Some(before) = self.owed.take() else {
            return;
        };
        app.smooth.part.set(1.0);
        for number in 0..self.steps.len() {
            self.run(app, number);
        }
        app.smooth.nudges.clear();
        for (id, old) in before {
            let Some(off) = drawn_at(app, id).map(|now| old - now) else {
                continue;
            };
            if off.length() < JUMP {
                if self.nodes.contains(&id) {
                    self.mistake = self.mistake.max(off.length());
                }
                app.smooth.nudges.insert(id, off);
            }
        }
    }
}

fn drawn_at(app: &App, id: Id) -> Option<DVec3> {
    let world = app.world();
    let there = world.tree.has(id);
    there.then(|| DVec3::from(app.drawn(&world, id, 0.0).at))
}

/// The nodes of these people that ask for it.
fn wanted(world: &World, mine: &BTreeSet<i64>) -> BTreeSet<Id> {
    let tree = &world.tree;
    let own = |id: &&Id| {
        let person = tree.get(**id, "input.person");
        let person = matches!(person, Some(Value::Int(p)) if mine.contains(p));
        person && tree.get(**id, "input.ahead") == Some(&Value::Flag(true))
    };
    tree.with("input.person")
        .iter()
        .filter(own)
        .copied()
        .collect()
}

/// Loose things that these may push now, such as a ball: the nearest ones, without a script.
fn bodies_near(world: &World, nodes: &BTreeSet<Id>) -> BTreeSet<Id> {
    let tree = &world.tree;
    let at = |id: Id| DVec3::from(world.frame(id).at);
    let reach = |id: Id| {
        let speed = tree.get(id, "body.speed").and_then(Value::three);
        NEAR + DVec3::from(speed.unwrap_or_default()).length() * SOON
    };
    let people: Vec<(DVec3, f64)> = nodes.iter().map(|id| (at(*id), reach(*id))).collect();
    if people.is_empty() {
        return BTreeSet::new();
    }
    let mut all: Vec<(f64, Id)> = tree
        .with("body.kind")
        .iter()
        .filter(|id| tree.get(**id, "body.kind").and_then(Value::text) == Some("moving"))
        .filter(|id| tree.get(**id, "input.person").is_none())
        .filter(|id| tree.get(**id, "script.file").is_none())
        .filter_map(|id| {
            let here = at(*id);
            let far = people.iter().map(|(p, reach)| (p.distance(here), *reach));
            let far = far.filter(|(far, reach)| far < reach).map(|(far, _)| far);
            far.min_by(f64::total_cmp).map(|far| (far, *id))
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all.into_iter().take(LOOSE).map(|(_, id)| id).collect()
}

impl App {
    /// One step of these nodes alone, and of loose bodies near them. `after` is how many steps after the last packet. Gives what
    /// has changed.
    fn go_ahead(
        &mut self,
        (nodes, loose): (&BTreeSet<Id>, &BTreeSet<Id>),
        step: &Step,
        after: u64,
    ) -> Vec<Change> {
        let (first, lines, input) = {
            let world = &mut *self.world_mut();
            let input = std::mem::replace(&mut world.input, step.input.clone());
            (world.tree.mark(), world.log.len(), input)
        };
        let mut all = Vec::new();
        {
            let shared = self.world.clone();
            let world = &mut *shared.borrow_mut();
            for (person, action, down) in &step.told {
                let what = if *down { "pressed" } else { "released" };
                for id in nodes {
                    if world.tree.get(*id, "input.person") == Some(&Value::Int(*person)) {
                        let with = [("action", action.as_str().into())];
                        all.push(from_engine(*id, what, with));
                    }
                }
            }
            world.acts.clone_from(&step.acts);
            self.acts(world);
            let acts = std::mem::take(&mut world.queue);
            all.extend(acts.into_iter().filter(|m| nodes.contains(&m.to)));
            for id in nodes {
                let Some(rate) = rate(&world.tree, *id) else {
                    continue;
                };
                let now = world.now + after;
                let count = |step: u64| (step as f64 * rate / STEPS_A_SECOND).floor();
                if count(now) > count(now - 1) {
                    let seconds = Value::Float(1.0 / rate);
                    all.push(from_engine(*id, "step", [("seconds", seconds)]));
                }
            }
        }
        self.ahead = true;
        for message in all {
            let mark = self.tree().mark();
            self.handle(message);
            let own = |change: &Change| match change {
                Change::Set { id, .. } => nodes.iter().any(|n| self.tree().below(*id, *n)),
                _ => false,
            };
            let other = !self.tree().since(mark).iter().all(own);
            if other {
                self.world_mut().tree.undo(mark);
            }
        }
        self.ahead = false;
        let world = &mut *self.world.borrow_mut();
        {
            let physics = &mut *self.physics.borrow_mut();
            physics.ahead = Some(nodes.clone());
            physics.step(world, &BTreeSet::new());
            physics.ahead = None;
        }
        world.input = input;
        world.log.truncate(lines);
        let all = world.tree.take_changes().split_off(first);
        // Others are where the host has them. That is told to the bodies in the next step.
        let own = |id: Id| nodes.union(loose).any(|n| world.tree.below(id, *n));
        let (own, others): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|change| matches!(change, Change::Set { id, .. } if own(*id)));
        for change in others.into_iter().rev() {
            if let Change::Set { id, name, old, .. } = change {
                world.tree.set(id, &name, old);
            }
        }
        own
    }

    /// Bodies are made anew from the tree when they are needed next.
    pub(crate) fn stand_still(&mut self) {
        *self.physics.borrow_mut() = Default::default();
        self.world_mut().masses.clear();
    }
}
