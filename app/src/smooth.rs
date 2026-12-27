//! What is drawn moves evenly, though steps and packets don't come evenly.
//!
//! - Between two steps, things are drawn on the way from where the last step had them. So the
//!   picture is a step behind, at most a sixtieth of a second.
//! - A guest draws what others move as it was a little earlier. How much earlier follows from how
//!   unevenly the packets come: just so much that the next one is nearly always there in time.
//! - What a guest runs ahead (`ahead.rs`) is where it says, and mistakes fade away.
//!
//! `Tuning` turns each of these off, to see what it does, and `Measures` tells how it goes.

use std::{
    cell::Cell,
    collections::{BTreeMap, VecDeque},
};

use glam::{DMat3, DQuat, DVec3};

use crate::{
    app::App,
    host::World,
    place::Frame,
    tree::{Change, Id},
    value::Value,
};

/// What moves by more than this in a step, in metres, was put there.
pub(crate) const JUMP: f64 = 3.0;
/// The same from one packet to the next.
const LEAP: f64 = 10.0;
/// How much of a mistake is still seen after a step.
pub(crate) const FADES: f64 = 0.85;
/// Steps from one packet to the next.
const PACE: f64 = 3.0;
/// So many packets tell how evenly they come: three seconds of them.
const HEARD: usize = 60;
/// Of those, so many may be later than what is waited for.
const LATE: usize = 2;
/// One waits for no more than this, in steps. What comes later still is seen to stop.
const MOST: f64 = 18.0;

/// What can be tried out while one plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Draw things between two steps.
    pub between: bool,
    /// A guest runs its own people ahead.
    pub ahead: bool,
    /// And loose things near them, such as a ball.
    pub loose: bool,
    /// How much earlier a guest sees what others do, in milliseconds. None follows the connection.
    pub buffer: Option<f64>,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            between: true,
            ahead: true,
            loose: true,
            buffer: None,
        }
    }
}

/// How it goes on the machine of a guest. Times are in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Measures {
    /// From a step here until the answer to it, or 0 if nothing runs ahead.
    pub answer: f64,
    /// The largest mistake in what was run ahead, in metres, since this was last asked.
    pub mistake: f64,
    /// How much earlier than the newest packet others are seen.
    pub buffer: f64,
    /// How much later than the earliest the late packets come.
    pub uneven: f64,
    /// Steps a second at the host. It should be 60.
    pub host: f64,
    /// Since this was last asked.
    pub packets: u32,
    pub bytes: u64,
}

/// When packets come, and which time of the host is drawn.
#[derive(Default)]
pub(crate) struct Clock {
    /// Steps here since the beginning.
    here: f64,
    /// Which step of the host each of the last packets had, and when it came.
    heard: VecDeque<(f64, f64)>,
    /// The time of the host that is drawn, at the last step and at this one.
    pub shown: [f64; 2],
}

impl Clock {
    pub fn heard(&mut self, now: f64) {
        if self.heard.back().is_some_and(|(last, _)| *last == now) {
            // The host rests.
            return;
        }
        // After a rest or a long break, what was before tells nothing.
        let late = |(last, came): &(f64, f64)| (now - last) - (self.here - came);
        if self
            .heard
            .back()
            .is_some_and(|last| late(last).abs() > 30.0)
        {
            self.heard.clear();
        }
        self.heard.push_back((now, self.here));
        if self.heard.len() > HEARD {
            self.heard.pop_front();
        }
    }

    /// How far the host is ahead of the steps here, for late packets and for early ones.
    fn off(&self) -> Option<[f64; 2]> {
        let mut all: Vec<f64> = self.heard.iter().map(|(now, came)| now - came).collect();
        all.sort_by(f64::total_cmp);
        let late = all.get(LATE.min(all.len() / 8))?;
        Some([*late, *all.last()?])
    }

    pub fn uneven(&self) -> f64 {
        self.off().map_or(0.0, |[late, early]| early - late)
    }

    /// Steps a second at the host.
    pub fn host(&self) -> f64 {
        match (self.heard.front(), self.heard.back()) {
            (Some(a), Some(b)) if b.1 > a.1 => (b.0 - a.0) / (b.1 - a.1) * 60.0,
            _ => 60.0,
        }
    }

    /// How many steps before the newest that can be known.
    pub fn buffer(&self) -> f64 {
        self.off()
            .map_or(0.0, |[_, early]| self.here + early - self.shown[1])
    }

    pub fn pass(&mut self, buffer: Option<f64>) {
        self.here += 1.0;
        let Some([late, early]) = self.off() else {
            return;
        };
        let waits = match buffer {
            Some(ms) => ms * 0.06,
            None => (early - late + PACE).min(MOST),
        };
        let wanted = self.here + early - waits;
        let next = self.shown[1] + 1.0;
        // It goes a little faster or slower, so that nobody sees it change.
        let off = wanted - next;
        self.shown = if off.abs() > 30.0 {
            [wanted; 2]
        } else {
            [self.shown[1], next + (off * 0.05).clamp(-0.15, 0.15)]
        };
    }
}

/// For the picture alone. It follows from the steps and packets, and is not saved.
#[derive(Default)]
pub(crate) struct Smooth {
    pub tuning: Tuning,
    /// How far the time has come from the last step to the next, 0 to 1.
    pub part: Cell<f64>,
    /// Where nodes were before the last step.
    pub steps: BTreeMap<Id, Frame>,
    /// Of a guest: where the host has had nodes, and when.
    pub trails: BTreeMap<Id, VecDeque<(f64, Frame)>>,
    pub clock: Clock,
    /// Of a guest: how far nodes are still drawn from where they are.
    pub nudges: BTreeMap<Id, DVec3>,
}

const PLACES: [&str; 3] = ["node.place", "node.turn", "node.scale"];

pub(crate) fn is_place(name: &str) -> bool {
    PLACES.contains(&name)
}

impl Smooth {
    pub fn clear(&mut self) {
        *self = Self {
            tuning: self.tuning,
            ..Self::default()
        };
    }

    /// Something was in a step with these changes. All that moved is drawn on its way.
    pub fn stepped(&mut self, world: &World, changes: &[Change]) {
        self.steps.clear();
        if !self.tuning.between {
            return;
        }
        let mut old: BTreeMap<Id, [Option<&Option<Value>>; 3]> = BTreeMap::new();
        for change in changes {
            if let Change::Set {
                id, name, old: was, ..
            } = change
                && let Some(which) = PLACES.iter().position(|p| p == name)
            {
                old.entry(*id).or_default()[which].get_or_insert(was);
            }
        }
        for change in changes {
            // Its place was counted from elsewhere, or it was nowhere.
            if let Change::Made { id, .. } | Change::Moved { id, .. } = change {
                old.remove(id);
            }
        }
        for (id, was) in old {
            if !world.tree.has(id) {
                continue;
            }
            let from = Frame::with(|name| {
                let which = PLACES.iter().position(|p| *p == name);
                match which.and_then(|which| was[which]) {
                    Some(old) => old.as_ref(),
                    None => world.tree.get(id, name),
                }
            });
            if far(&from, &Frame::own(&world.tree, id)) < JUMP {
                self.steps.insert(id, from);
            }
        }
    }

    /// The host has had a node here, and before that there.
    pub fn trail(&mut self, id: Id, [before, now]: [f64; 2], [from, to]: [Frame; 2]) {
        let trail = self.trails.entry(id).or_default();
        // It stood until then.
        match trail.back() {
            Some((last, frame)) if *last < before => {
                let frame = *frame;
                trail.push_back((before, frame));
            }
            None => trail.push_back((before, from)),
            _ => {}
        }
        trail.push_back((now, to));
    }

    /// Lets a step go by for what others move.
    pub fn pass(&mut self) {
        self.nudges.retain(|_, off| {
            *off *= FADES;
            off.length() > 0.001
        });
        self.clock.pass(self.tuning.buffer);
        let now = self.clock.shown[0];
        self.trails.retain(|_, trail| {
            while trail.get(1).is_some_and(|(at, _)| *at <= now) {
                trail.pop_front();
            }
            trail.len() > 1
        });
    }

    fn frame(&self, id: Id, own: Frame) -> Frame {
        let part = self.part.get();
        let mut to = own;
        if let Some(trail) = self.trails.get(&id) {
            let [a, b] = self.clock.shown;
            to = along(trail, a + (b - a) * part).unwrap_or(own);
        } else if let Some(from) = self.steps.get(&id) {
            to = mix(from, &own, part);
        }
        if let Some(off) = self.nudges.get(&id) {
            to.at = (DVec3::from(to.at) + *off * FADES.powf(part)).to_array();
        }
        to
    }
}

fn along(trail: &VecDeque<(f64, Frame)>, now: f64) -> Option<Frame> {
    let after = trail.iter().position(|(at, _)| *at > now);
    match after {
        Some(0) => trail.front().map(|(_, frame)| *frame),
        Some(n) => {
            let ((a, from), (b, to)) = (&trail[n - 1], &trail[n]);
            if far(from, to) < LEAP {
                Some(mix(from, to, (now - a) / (b - a)))
            } else {
                Some(*from)
            }
        }
        None => trail.back().map(|(_, frame)| *frame),
    }
}

pub(crate) fn far(a: &Frame, b: &Frame) -> f64 {
    DVec3::from(a.at).distance(b.at.into())
}

fn mix(from: &Frame, to: &Frame, part: f64) -> Frame {
    let turn = if from.turn == to.turn {
        to.turn
    } else {
        let turn = |f: &Frame| DQuat::from_mat3(&DMat3::from_cols_array_2d(&f.turn).transpose());
        let turned = turn(from).slerp(turn(to), part);
        DMat3::from_quat(turned).transpose().to_cols_array_2d()
    };
    Frame {
        at: DVec3::from(from.at).lerp(to.at.into(), part).to_array(),
        turn,
        scale: from.scale + (to.scale - from.scale) * part,
    }
}

impl App {
    /// Where a node is drawn from the one above it, `between` steps after the last one or, for a
    /// guest, after the last packet.
    pub(crate) fn drawn(&self, world: &World, id: Id, between: f64) -> Frame {
        let own = self.smooth.frame(id, Frame::own(&world.tree, id));
        world.posed_at(id, own, world.now as f64 + between)
    }
}
