//! Robots that are steered from afar by radio, those of others that can be taken over, and what
//! robots with a computer do on their own.

use atom_rules::{
    game::{Ask, Game as Rules, RECEIVER},
    radio::{Band, Lock, Sender},
    tree::{Kind, Model},
};
use glam::{Vec2, Vec3};

use crate::{
    crew::Gait,
    levels::Luck,
    lode::Lode,
    menu::{self, Act, Row},
    play::{Control, GLASS_DENSITY, Game, MOST, Player, State},
    ship::Ship,
    sim::{Marble, STEP},
};

/// Robots that the crew can have out at once, and those of others at each place.
pub const OUT: usize = 3;
pub const OTHERS: usize = 3;
/// All that a view can follow: the players, and robots of theirs.
pub const SEEN: usize = MOST + OUT;
/// Metres from the ship at which a robot hands over what it carries, and can be taken in.
pub const BESIDE: f32 = 15.0;
/// Seconds between two looks at the links, and metres between looks at the ground on the way.
const LOOKS: f32 = 0.4;
const FINE: f32 = 4.0;
/// Antennas are so many metres over a robot, and over the deck.
const TALL: [f32; 2] = [1.5, 4.0];
/// Seconds that a computer has to hear a simple code to break it.
pub const BREAKS: f32 = 40.0;
/// It goes home with so many things.
const FULL: i64 = 30;
/// Metres around which robots of others wander.
const WANDERS: f32 = 14.0;

/// What a robot with a computer does while nobody steers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    #[default]
    ComesHome,
    /// Digs what is near, and brings it to the ship.
    Digs,
}

impl Program {
    fn name(self) -> &'static str {
        match self {
            Self::ComesHome => "comes home",
            Self::Digs => "digs and brings it home",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rover {
    /// Its number in the rules, among those of the players. None if it is of others.
    pub key: Option<usize>,
    pub body: Player,
    pub chassis: String,
    pub program: Program,
    /// How well it hears the ship, 0 to 1.
    pub signal: f32,
    /// For those of others.
    pub lock: Lock,
    /// Seconds that its code was listened to.
    pub heard: f32,
    home: Vec3,
    /// Where it was a while ago, and for how long it has not got away from there.
    was: (Vec3, f32),
}

/// What a player tells the radio to do, with the number of a robot in the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Out with a robot on this chassis.
    Send(String),
    Steer(usize),
    LetGo,
    Fit(usize, String),
    Program(usize),
    TakeOver(usize),
    TakeIn(usize),
}

fn fits(rules: &Rules, key: Option<usize>, item: &str) -> bool {
    let robot = key.and_then(|key| rules.robot(key));
    robot.is_some_and(|r| rules.fitted(r, item))
}

impl Rover {
    pub fn id(&self) -> Option<crate::sim::Id> {
        match self.body.state {
            State::Rolling(id) => Some(id),
            _ => None,
        }
    }

    /// As it is written on the screen.
    pub fn name(&self) -> String {
        match self.key {
            Some(key) => format!("R{}", key - MOST + 1),
            None => match self.lock {
                Lock::Open => "open".into(),
                Lock::Code => "code".into(),
                Lock::Sealed => "sealed".into(),
            },
        }
    }
}

impl Game {
    /// The player or the robot of a number that views use.
    pub fn body(&self, i: usize) -> Option<&Marble> {
        if i < MOST {
            return self.marble(i);
        }
        let steered = (0..MOST).any(|p| self.steers[p] == Some(i));
        let rover = self.rovers.iter().find(|r| r.key == Some(i) && steered);
        self.sim.get(rover?.id()?)
    }

    /// Where a player looks: at the robot that they steer, or else at their own.
    pub fn looks_at(&self, player: usize) -> usize {
        self.steers[player].unwrap_or(player)
    }

    /// The robot that a player steers.
    pub fn steered(&self, player: usize) -> Option<&Rover> {
        let key = self.steers[player]?;
        self.rovers.iter().find(|r| r.key == Some(key))
    }

    pub fn rover_marble(&self, rover: &Rover) -> Option<&Marble> {
        self.sim.get(rover.id()?)
    }

    fn ground_between(&self, a: Vec3, b: Vec3) -> f32 {
        let steps = (a.distance(b) / FINE).ceil().max(1.0);
        let under = |i: u32| {
            let at = a.lerp(b, i as f32 / steps);
            self.ground(at).is_some_and(|g| g > at.y)
        };
        let count = (1..steps as u32).filter(|i| under(*i)).count();
        count as f32 * a.distance(b) / steps
    }

    fn heard(&self, senders: &[Sender], from: Vec3, to: Vec3) -> f32 {
        if senders.is_empty() {
            return 0.0;
        }
        let (metres, ground) = (from.distance(to), self.ground_between(from, to));
        let all = senders.iter();
        let best = all.map(|s| s.heard(metres.into(), ground.into()) as f32);
        best.fold(0.0, f32::max)
    }

    /// How well each robot hears the ship, straight or by way of robots with a relay.
    fn listen(&mut self) {
        let (Some(ship), Some(ride)) = (&self.ship, self.ride()) else {
            return;
        };
        let senders = ship.rules.senders();
        let mast = ride.place + Vec3::Y * TALL[1];
        let relay = [Sender {
            band: Band::Medium,
            range: 1000.0,
        }];
        let places: Vec<Option<Vec3>> = (self.rovers.iter())
            .map(|r| Some(self.rover_marble(r)?.place + Vec3::Y * TALL[0]))
            .collect();
        let straight = places.iter().map(|p| {
            let place = p.as_ref()?;
            Some(self.heard(&senders, mast, *place))
        });
        let mut signals: Vec<f32> = straight.map(|s| s.unwrap_or(0.0)).collect();
        let relays: Vec<usize> = (0..self.rovers.len())
            .filter(|i| fits(&ship.rules, self.rovers[*i].key, "relay"))
            .collect();
        // One relay can feed the next.
        for _ in 0..relays.len() {
            for &from in &relays {
                for to in (0..places.len()).filter(|to| *to != from) {
                    let (Some(a), Some(b)) = (places[from], places[to]) else {
                        continue;
                    };
                    if signals[from] > signals[to] {
                        let by_relay = self.heard(&relay, a, b).min(signals[from]);
                        signals[to] = signals[to].max(by_relay);
                    }
                }
            }
        }
        let breaks = ship.rules.works("listening-post") && ship.rules.works("computer");
        for (rover, signal) in self.rovers.iter_mut().zip(signals) {
            rover.signal = signal;
            if breaks && signal > 0.0 && rover.lock == Lock::Code {
                rover.heard = (rover.heard + LOOKS).min(BREAKS);
            }
        }
    }

    /// Set a robot down beside the ship, towards the land.
    fn beside(&self, n: usize) -> Option<Vec3> {
        let ride = self.ride()?;
        let near = self.lodes.iter().map(|l| l.place - ride.place);
        let way = near.min_by(|a, b| a.length().total_cmp(&b.length()));
        let way = way.unwrap_or(Vec3::X) * Vec3::new(1.0, 0.0, 1.0);
        let turn = glam::Quat::from_rotation_y(0.35 * (n as f32 - 1.0));
        let at = ride.place + turn * way.normalize_or(Vec3::X) * 10.0;
        let high = self.ground(at)?.max(self.sim.sea?);
        Some(Vec3::new(at.x, high + 1.0, at.z))
    }

    /// Give robots their bodies again after the place was made anew, and fill it with others.
    pub(crate) fn lay_rovers(&mut self, fresh: bool) {
        self.steers = [None; MOST];
        let old: Vec<_> = self.rovers.iter().filter_map(Rover::id).collect();
        old.into_iter().for_each(|id| self.sim.remove(id));
        if fresh {
            self.rovers.retain(|r| r.key.is_some());
            self.lay_others();
        }
        for i in 0..self.rovers.len() {
            let own = self.rovers[i].key.is_some();
            let Some(place) = (if own {
                self.beside(i)
            } else {
                Some(self.rovers[i].home)
            }) else {
                continue;
            };
            let id = self.sim.marble(place, GLASS_DENSITY);
            self.rovers[i].body.state = State::Rolling(id);
            self.rovers[i].body.weighs = true;
            self.rovers[i].body.climb = None;
            self.rovers[i].was = (place, 0.0);
        }
    }

    /// Robots of others are near what lies in the land, each kind of link once.
    fn lay_others(&mut self) {
        let berth = self.land.as_ref().and_then(|l| l.berth);
        let Some((berth, _)) = berth else { return };
        let mut far: Vec<&Lode> = self.lodes.iter().filter(|l| !l.floats).collect();
        far.sort_by(|a, b| {
            let far = |l: &Lode| l.place.distance(berth);
            far(a).total_cmp(&far(b))
        });
        let mut luck = Luck::new(berth.x.to_bits() ^ berth.z.to_bits());
        let locks = [Lock::Open, Lock::Code, Lock::Sealed];
        let mut others = Vec::new();
        for (n, lock) in locks.into_iter().enumerate().take(OTHERS) {
            // The first is near, and the last far.
            let Some(lode) = far.get(((n + 1) * far.len() / 4).min(far.len().saturating_sub(1)))
            else {
                continue;
            };
            let chassis = ["ball@iron", "wheels", "legs"][n].to_owned();
            let aside = Vec3::new(luck.within([-2.0, 2.0]), 0.0, 3.0);
            let mut home = lode.place + aside;
            home.y = self.ground(home).unwrap_or(home.y) + 1.0;
            others.push((chassis, lock, home));
        }
        for (chassis, lock, home) in others {
            let mut body = Player::new(true);
            if let Some(ship) = &self.ship {
                body.gait = Gait::with(&ship.rules, &chassis);
            }
            self.rovers.push(Rover {
                key: None,
                body,
                chassis,
                program: Program::default(),
                signal: 0.0,
                lock,
                heard: 0.0,
                home,
                was: (home, 0.0),
            });
        }
    }

    /// A number for one more robot of the crew.
    fn free_key(&self) -> Option<usize> {
        let taken = |key| self.rovers.iter().any(|r| r.key == Some(key));
        (MOST..SEEN).find(|key| !taken(*key))
    }

    pub(crate) fn order(&mut self, i: usize, order: &Order) -> Result<String, String> {
        let no = |why: &str| Err(why.to_owned());
        match order {
            Order::LetGo => {
                self.steers[i] = None;
                Ok("Back in your own robot".into())
            }
            Order::Steer(n) => {
                let Some(rover) = self.rovers.get(*n).filter(|r| r.key.is_some()) else {
                    return no("It is gone");
                };
                if (0..MOST).any(|p| p != i && self.steers[p] == rover.key) {
                    return no("Someone steers it");
                }
                if rover.signal <= 0.0 {
                    return no("It does not hear the ship");
                }
                let name = rover.name();
                self.steers[i] = rover.key;
                Ok(format!("You steer {name}"))
            }
            Order::Send(chassis) => {
                let Some(key) = self.free_key() else {
                    return no("No more robots can be out");
                };
                let Some(place) = self.beside(key - MOST) else {
                    return no("No room beside the ship");
                };
                let Some(ship) = &mut self.ship else {
                    return no("There is no ship");
                };
                ship.rules.join(key);
                let model = chassis.clone();
                let made = (ship.rules.ask(key, &Ask::Mount { model })).and_then(|()| {
                    let item = RECEIVER.to_owned();
                    ship.rules.ask(key, &Ask::Fit { item })
                });
                if made.is_err() {
                    ship.rules.leave(key);
                    return no("The ship lacks a chassis or a receiver");
                }
                let mut body = Player::new(true);
                body.gait = Gait::of(ship, key);
                body.weighs = true;
                body.state = State::Rolling(self.sim.marble(place, GLASS_DENSITY));
                self.rovers.push(Rover {
                    key: Some(key),
                    body,
                    chassis: chassis.clone(),
                    program: Program::default(),
                    signal: 1.0,
                    lock: Lock::Sealed,
                    heard: 0.0,
                    home: place,
                    was: (place, 0.0),
                });
                self.listen();
                Ok(format!("R{} is out beside the ship", key - MOST + 1))
            }
            Order::Fit(n, item) => {
                if !self.is_beside(*n) {
                    return no("Only beside the ship");
                }
                let key = self.rovers[*n].key;
                let (Some(key), Some(ship)) = (key, &mut self.ship) else {
                    return no("It is not yours");
                };
                let kind = ship.rules.tree.part(&Model::read(item)).map(|p| p.kind);
                let ask = match kind {
                    Some(Kind::Tool) => Ask::Mount {
                        model: item.clone(),
                    },
                    _ => Ask::Fit { item: item.clone() },
                };
                match ship.rules.ask(key, &ask) {
                    Ok(()) => Ok(format!("{} is built in", menu::name(&ship.rules, item))),
                    Err(_) => no("The ship has none"),
                }
            }
            Order::Program(n) => {
                let Some(rover) = self.rovers.get_mut(*n) else {
                    return no("It is gone");
                };
                if rover.signal <= 0.0 {
                    return no("It does not hear the ship");
                }
                rover.program = match rover.program {
                    Program::ComesHome => Program::Digs,
                    Program::Digs => Program::ComesHome,
                };
                Ok(format!("{} now {}", rover.name(), rover.program.name()))
            }
            Order::TakeIn(n) => {
                if !self.is_beside(*n) {
                    return no("It is too far from the ship");
                }
                let rover = self.rovers.remove(*n);
                if let Some(id) = rover.id() {
                    self.sim.remove(id);
                }
                for steers in &mut self.steers {
                    *steers = steers.filter(|key| Some(*key) != rover.key);
                }
                if let (Some(key), Some(ship)) = (rover.key, &mut self.ship) {
                    ship.rules.leave(key);
                }
                Ok("All of it is in the hold".into())
            }
            Order::TakeOver(n) => {
                let key = self.free_key();
                let Some(rover) = self.rovers.get_mut(*n).filter(|r| r.key.is_none()) else {
                    return no("It is gone");
                };
                if rover.signal <= 0.0 {
                    return no("It does not hear the ship");
                }
                match rover.lock {
                    Lock::Sealed => return no("Its radio is encrypted"),
                    Lock::Code if rover.heard < BREAKS => return no("The code is not broken yet"),
                    _ => {}
                }
                let Some(key) = key else {
                    return no("No more robots can be out");
                };
                let Some(ship) = &mut self.ship else {
                    return no("There is no ship");
                };
                ship.rules.adopt(key, &rover.chassis);
                rover.key = Some(key);
                rover.body.digs = false;
                rover.lock = Lock::Sealed;
                Ok(format!("{} obeys you now", rover.name()))
            }
        }
    }

    fn is_beside(&self, n: usize) -> bool {
        let marble = self.rovers.get(n).and_then(|r| self.rover_marble(r));
        let ride = self.ride();
        let far = marble.zip(ride).map(|(m, r)| m.place.distance(r.place));
        far.is_some_and(|far| far < BESIDE)
    }

    /// What can be done by radio now.
    pub(crate) fn radio(&self, i: usize) -> Vec<Row> {
        let Some(ship) = &self.ship else {
            return Vec::new();
        };
        let rules = &ship.rules;
        let mut rows = Vec::new();
        let mut row = |text: String, more: String, ready: bool, order: Order| {
            rows.push(Row {
                text,
                more,
                ready,
                act: Act::Radio(order),
            });
        };
        if self.steers[i].is_some() {
            let more = "back to your own robot";
            row(
                "Let go of the robot".into(),
                more.into(),
                true,
                Order::LetGo,
            );
        }
        let percent = |r: &Rover| match r.signal {
            s if s > 0.0 => format!("signal {:.0} %", 100.0 * s),
            _ => "it does not hear the ship".into(),
        };
        let mut all: Vec<_> = self.rovers.iter().enumerate().collect();
        all.sort_by_key(|(_, r)| r.key.is_none());
        for (n, rover) in all {
            let (name, hears) = (rover.name(), rover.signal > 0.0);
            let Some(_) = rover.key else {
                let (more, ready) = match rover.lock {
                    _ if !hears => (percent(rover), false),
                    Lock::Open => (percent(rover), true),
                    Lock::Code if rover.heard >= BREAKS => ("its code is broken".into(), true),
                    Lock::Code => {
                        let part = 100.0 * rover.heard / BREAKS;
                        let needs = "a listening post and a computer break its code";
                        (format!("{needs}: {part:.0} %"), false)
                    }
                    Lock::Sealed => ("encrypted: one only hears that it sends".into(), false),
                };
                let what = menu::name(rules, &rover.chassis);
                let text = format!("Take over: {what}, {name}");
                row(text, more, ready, Order::TakeOver(n));
                continue;
            };
            if self.steers[i] != rover.key {
                row(
                    format!("Steer {name}"),
                    percent(rover),
                    hears,
                    Order::Steer(n),
                );
            }
            let beside = self.is_beside(n);
            if fits(rules, rover.key, "computer") {
                let text = format!("{name}: {}", rover.program.name());
                let more = "while nobody steers it; choose for the other program";
                row(text, more.into(), hears, Order::Program(n));
            }
            for item in ["computer", "relay"] {
                if fits(rules, rover.key, item) {
                    continue;
                }
                let some = rules.has(rules.ship(), item) > 0;
                let why = match (some, item) {
                    (false, _) => "the hold has none",
                    (_, "computer") => "it comes home or digs by itself",
                    _ => "it passes the signal on",
                };
                let text = format!("{name}: build in a {item}");
                let more = if beside { why } else { "only beside the ship" };
                row(
                    text,
                    more.into(),
                    some && beside,
                    Order::Fit(n, item.into()),
                );
            }
            for (item, _) in rules.stock(rules.ship()) {
                let part = rules.tree.part(&Model::read(&item));
                if part.is_some_and(|p| p.kind == Kind::Tool) {
                    let text = format!("{name}: build in {}", menu::name(rules, &item));
                    let more = if beside {
                        "to dig with it"
                    } else {
                        "only beside the ship"
                    };
                    row(text, more.into(), beside, Order::Fit(n, item));
                }
            }
            let more = if beside {
                "into the hold"
            } else {
                "only beside the ship"
            };
            row(
                format!("Take {name} in"),
                more.into(),
                beside,
                Order::TakeIn(n),
            );
        }
        let missing = if rules.senders().is_empty() {
            Some("needs a transmitter and an antenna with power on the ship")
        } else if rules.has(rules.ship(), RECEIVER) == 0 {
            Some("needs a receiver")
        } else if self.free_key().is_none() {
            Some("no more can be out")
        } else {
            None
        };
        for (item, n) in rules.stock(rules.ship()) {
            let part = rules.tree.part(&Model::read(&item));
            if part.is_some_and(|p| p.kind == Kind::Chassis) {
                let text = format!("Send out: {} ×{n}", menu::name(rules, &item));
                let more = missing.unwrap_or("to steer it from afar").to_owned();
                row(text, more, missing.is_none(), Order::Send(item));
            }
        }
        rows
    }

    /// Let all robots without a player in them do something. Gives how they are pushed.
    pub(crate) fn rove(&mut self, controls: &[Control; MOST]) -> Vec<(crate::sim::Id, Vec3)> {
        if self.rovers.is_empty() {
            return Vec::new();
        }
        let looks = |time: f32| (time / LOOKS) as i32;
        if looks(self.time) != looks(self.time - STEP) {
            self.listen();
        }
        let mut pushes = Vec::new();
        for n in 0..self.rovers.len() {
            let Some(id) = self.rovers[n].id() else {
                continue;
            };
            let Some(marble) = self.sim.get(id).cloned() else {
                continue;
            };
            let mut body = self.rovers[n].body;
            body.tired = (body.tired - STEP).max(0.0);
            let rover = &self.rovers[n];
            let steers = (0..MOST).find(|i| rover.key.is_some() && self.steers[*i] == rover.key);
            let does = match (steers, rover.key) {
                (_, None) => self.wanders(rover, &marble),
                (Some(i), _) if rover.signal > 0.0 => controls[i],
                _ => self.runs(rover, &marble, &body),
            };
            let does = self.unstick(n, &marble, does, steers.is_some());
            if let Some(key) = self.rovers[n].key {
                let near = self.is_beside(n);
                self.dig(key, &mut body, &marble, does, near);
            }
            if std::mem::take(&mut body.weighs) {
                self.sim.weigh(id, body.gait.weight);
            }
            let (push, did) = self.push(&marble, does, &mut body);
            for what in did.into_iter().flatten() {
                self.tell(what, marble.place, steers);
            }
            pushes.push((id, push));
            self.rovers[n].body = body;
        }
        pushes
    }

    /// Those of others go around where they are.
    fn wanders(&self, rover: &Rover, marble: &Marble) -> Control {
        let back = rover.home - marble.place;
        let around = Vec2::from_angle(self.time * 0.25 + rover.home.x);
        let go = match Vec2::new(back.x, -back.z) {
            far if far.length() > WANDERS => far.normalize(),
            _ => around,
        };
        Control {
            go: 0.45 * go,
            ..Control::default()
        }
    }

    /// What it does on its own. Without a computer it stops.
    fn runs(&self, rover: &Rover, marble: &Marble, body: &Player) -> Control {
        let rest = Control::default();
        let (Some(ship), Some(ride), Some(key)) = (&self.ship, self.ride(), rover.key) else {
            return rest;
        };
        if !fits(&ship.rules, rover.key, "computer") {
            return rest;
        }
        let robot = ship.rules.robot(key);
        let stock = robot.map(|r| ship.rules.stock(r)).unwrap_or_default();
        let carried: i64 = stock.iter().map(|(_, n)| n).sum();
        let can = |l: &&Lode| {
            let cuts = robot.is_some_and(|r| ship.rules.can_dig(r, &l.material));
            l.left > 0 && !l.floats && cuts
        };
        let far = |l: &&Lode| l.place.distance(marble.place);
        let lode = (self.lodes.iter())
            .filter(|_| rover.program == Program::Digs && carried < FULL)
            .filter(can)
            .min_by(|a, b| far(a).total_cmp(&far(b)));
        let (to, near) = match lode {
            Some(lode) => (lode.place, 1.6),
            None => (ride.place, 0.75 * BESIDE),
        };
        let way = Vec2::new(to.x - marble.place.x, marble.place.z - to.z);
        if way.length() < near {
            // Slow down first, so that it does not roll past.
            let slow = marble.speed.length() < 2.0;
            return Control {
                take: lode.is_some() && !body.digs && slow,
                go: Vec2::new(-marble.speed.x, marble.speed.z).clamp_length_max(0.6),
                ..rest
            };
        }
        // While it digs it stays, though it may have slid a little.
        if body.digs && way.length() < 2.0 {
            return rest;
        }
        let speed = (way.length() / 8.0).clamp(0.3, 0.9);
        Control {
            go: way.normalize() * speed,
            ..rest
        }
    }

    /// A robot on its own that does not get on hops, and tries to go around.
    fn unstick(&mut self, n: usize, marble: &Marble, does: Control, steered: bool) -> Control {
        let time = self.time;
        let was = &mut self.rovers[n].was;
        if steered || does.go.length() < 0.2 || was.0.distance(marble.place) > 2.0 {
            *was = (marble.place, 0.0);
            return does;
        }
        was.1 += STEP;
        if was.1 < 1.0 {
            return does;
        }
        let side = if (was.1 % 8.0) < 4.0 { 1.0 } else { -1.0 };
        Control {
            go: Vec2::from_angle(side * 1.1).rotate(does.go).normalize(),
            hop: (time * 1.5).fract() < 1.5 * STEP,
            ..does
        }
    }
}

/// Those that were out when the ship was saved are back in the hold.
pub fn take_all_in(ship: &mut Ship) {
    (MOST..SEEN).for_each(|key| ship.rules.leave(key));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{place::Site, sim::RADIUS, split::Views};

    /// A ship with all kinds of radio, which are on the end of its first wires or in the
    /// batteries' reach.
    fn on_air() -> Game {
        let mut game = Game::new();
        game.join(false);
        let mut ship = Ship::default();
        ship.rules.join(0);
        ship.rules.grow_rich();
        let battery = ship.rules.parts().find(|(_, m, _)| m.part == "battery");
        let battery = battery.expect("it has one").2;
        let mut put = |model: &str, by: atom_rules::power::Cells| {
            let size = ship.size(model);
            let near =
                (-5..6).flat_map(|y| (-5..6).flat_map(move |x| (-5..6).map(move |z| [x, y, z])));
            let mut near = near.map(|c| atom_rules::power::Cells {
                at: std::array::from_fn(|i| by.at[i] + c[i]),
                size,
            });
            let at = near
                .find(|c| c.touches(&by) && ship.rules.fits(c))
                .expect(model);
            let model = model.to_owned();
            ship.rules
                .ask(
                    0,
                    &Ask::Attach {
                        model,
                        place: at.at,
                    },
                )
                .unwrap();
            at
        };
        // A row of wires up from the battery gives room for all.
        let mut end = battery;
        for part in ["transmitter", "antenna", "computer"] {
            put(part, end);
            end = put("wire@copper", end);
        }
        put("listening-post", end);
        game.ship = Some(ship);
        game.roam(Arc::new(Site::shore(1, &[])));
        game.be_patient();
        wait(&mut game, 2.0);
        assert!(!game.ship.as_ref().unwrap().rules.senders().is_empty());
        game
    }

    fn wait(game: &mut Game, seconds: f32) {
        for _ in 0..(seconds / STEP) as u32 {
            game.step(&[Control::default(); MOST]);
        }
    }

    fn go(game: &mut Game, way: Vec2, seconds: f32) {
        let mut does = [Control::default(); MOST];
        does[0].go = way;
        (0..(seconds / STEP) as u32).for_each(|_| game.step(&does));
    }

    fn own(game: &Game, key: usize) -> usize {
        let there = game.rovers.iter().position(|r| r.key == Some(key));
        there.expect("it is out")
    }

    fn place(game: &Game, key: usize) -> Vec3 {
        game.rover_marble(&game.rovers[own(game, key)])
            .unwrap()
            .place
    }

    fn put(game: &mut Game, key: usize, place: Vec3) {
        let id = game.rovers[own(game, key)].id().unwrap();
        game.sim.put(id, place);
        wait(game, 1.0);
    }

    /// Dry land so far from the ship, with this much signal or none.
    fn spot(game: &Game, far: [f32; 2], heard: bool) -> Vec3 {
        let ride = *game.ride().unwrap();
        let senders = game.ship.as_ref().unwrap().rules.senders();
        let mast = ride.place + Vec3::Y * TALL[1];
        for i in 0..4000 {
            let far = far[0] + (far[1] - far[0]) * (i % 40) as f32 / 40.0;
            let way = Vec2::from_angle((i / 40) as f32 * 0.0628) * far;
            let at = ride.place + Vec3::new(way.x, 0.0, way.y);
            let high = game.ground(at).unwrap();
            let at = Vec3::new(at.x, high + RADIUS + 0.5, at.z);
            let up = at + Vec3::Y * (TALL[0] - 0.5);
            if high > game.sim.sea.unwrap() + 1.0 && (game.heard(&senders, mast, up) > 0.0) == heard
            {
                return at;
            }
        }
        panic!("no such place with the signal {heard}");
    }

    fn send(game: &mut Game, chassis: &str) -> usize {
        let key = game.free_key().unwrap();
        game.order(0, &Order::Send(chassis.into())).unwrap();
        wait(game, 1.0);
        key
    }

    #[test]
    fn a_robot_obeys_in_range_and_stops_outside_until_a_relay_reaches_it() {
        let mut game = on_air();
        let far = send(&mut game, "wheels");
        let n = own(&game, far);
        game.order(0, &Order::Steer(n)).unwrap();
        let near = spot(&game, [40.0, 90.0], true);
        put(&mut game, far, near);
        let mine = game.marble(0).unwrap().place;
        let from = place(&game, far);
        go(&mut game, Vec2::X, 1.5);
        assert!(place(&game, far).distance(from) > 2.0, "it obeys");
        let ride = *game.ride().unwrap();
        assert!(
            game.marble(0).unwrap().place.distance(mine) < 3.0,
            "{}",
            ride.place
        );
        // Behind hills there is no signal.
        let lost = spot(&game, [120.0, 250.0], false);
        put(&mut game, far, lost);
        wait(&mut game, 1.0);
        assert_eq!(game.rovers[own(&game, far)].signal, 0.0);
        let rests = place(&game, far);
        // It may roll down a slope, as it would without being steered.
        let views = Views::new(&game, 1.6);
        assert_eq!(views.eyes.len(), 2, "whoever steers sees from the robot");
        wait(&mut game, 3.0);
        let n = own(&game, far);
        assert!(game.order(1, &Order::Steer(n)).is_err());

        // Another with a relay, where it hears the ship and the lost one.
        let relay = send(&mut game, "legs");
        let n = own(&game, relay);
        game.order(0, &Order::Fit(n, "relay".into())).unwrap();
        let sends = [Sender {
            band: Band::Medium,
            range: 1000.0,
        }];
        let senders = game.ship.as_ref().unwrap().rules.senders();
        let mast = game.ride().unwrap().place + Vec3::Y * TALL[1];
        let lost = place(&game, far);
        println!(
            "lost {} m away, {} m from where it stopped",
            lost.distance(mast),
            lost.distance(rests)
        );
        let hill = (0..60 * 60).find_map(|i| {
            let at = lost
                + Vec3::new(
                    (i % 60) as f32 * 6.0 - 180.0,
                    0.0,
                    (i / 60) as f32 * 6.0 - 180.0,
                );
            let at = Vec3::new(at.x, game.ground(at)? + RADIUS + 0.3, at.z);
            let up = at + Vec3::Y * (TALL[0] - 0.3);
            let hears = game.heard(&senders, mast, up) > 0.15;
            let passes = game.heard(&sends, up, lost + Vec3::Y * TALL[0]) > 0.15;
            (hears && passes && at.distance(mast) < 250.0).then_some(at)
        });
        put(&mut game, relay, hill.expect("a hill between them"));
        assert!(game.rovers[own(&game, far)].signal > 0.0, "it hears again");
    }

    #[test]
    fn a_robot_with_a_computer_comes_home_and_one_can_dig_alone() {
        let mut game = on_air();
        let key = send(&mut game, "wheels");
        let n = own(&game, key);
        game.order(0, &Order::Fit(n, "computer".into())).unwrap();
        let lost = spot(&game, [60.0, 200.0], false);
        put(&mut game, key, lost);
        for _ in 0..90 {
            wait(&mut game, 1.0);
            if game.is_beside(own(&game, key)) {
                break;
            }
        }
        let ship = game.ride().unwrap().place;
        let left = place(&game, key).distance(ship);
        assert!(game.is_beside(own(&game, key)), "still {left} m away");
        // And now it works for the crew.
        let n = own(&game, key);
        game.order(0, &Order::Program(n)).unwrap();
        let stock = |game: &Game| -> i64 {
            let rules = &game.ship.as_ref().unwrap().rules;
            let ores = [
                "wood",
                "stone",
                "sand",
                "clay",
                "ice",
                "copper-ore",
                "iron-ore",
            ];
            ores.iter().map(|m| rules.has(rules.ship(), m)).sum()
        };
        let before = stock(&game);
        for _ in 0..180 {
            wait(&mut game, 1.0);
            if stock(&game) >= before + 20 {
                break;
            }
        }
        println!("brought {}", stock(&game) - before);
        assert!(stock(&game) >= before + 20);
    }

    #[test]
    fn an_open_link_can_be_taken_over_and_an_encrypted_one_can_not() {
        let mut game = on_air();
        let near = spot(&game, [30.0, 60.0], true);
        let find = |game: &Game, lock| {
            let all = &game.rovers;
            all.iter()
                .position(|r| r.key.is_none() && r.lock == lock)
                .unwrap()
        };
        for lock in [Lock::Open, Lock::Code, Lock::Sealed] {
            let n = find(&game, lock);
            let id = game.rovers[n].id().unwrap();
            game.rovers[n].home = near;
            game.sim.put(id, near + Vec3::X * n as f32 * 2.0);
        }
        wait(&mut game, 2.0);
        let sealed = Order::TakeOver(find(&game, Lock::Sealed));
        assert!(game.order(0, &sealed).is_err());
        let code = Order::TakeOver(find(&game, Lock::Code));
        assert!(game.order(0, &code).is_err());
        let open = Order::TakeOver(find(&game, Lock::Open));
        game.order(0, &open).unwrap();
        // The listening post needs time for the code.
        wait(&mut game, BREAKS + 5.0);
        game.order(0, &code).unwrap();
        assert!(game.order(0, &sealed).is_err());
        assert_eq!(game.rovers.iter().filter(|r| r.key.is_some()).count(), 2);
        // Its chassis goes into the hold, if it is brought there.
        let wheels = |game: &Game| {
            let rules = &game.ship.as_ref().unwrap().rules;
            rules.has(rules.ship(), "wheels")
        };
        let before = wheels(&game);
        let Order::TakeOver(n) = code else {
            unreachable!()
        };
        let key = game.rovers[n].key.unwrap();
        let beside = game.beside(1).unwrap();
        put(&mut game, key, beside);
        let n = own(&game, key);
        game.order(0, &Order::TakeIn(n)).unwrap();
        assert_eq!(wheels(&game), before + 1);
    }

    #[test]
    fn robots_that_are_out_are_not_lost_when_the_ship_is_saved() {
        let mut game = on_air();
        let count = |rules: &Rules, item: &str| rules.has(rules.ship(), item);
        let before = count(&game.ship.as_ref().unwrap().rules, RECEIVER);
        send(&mut game, "wheels");
        let rules = &game.ship.as_ref().unwrap().rules;
        assert_eq!(count(rules, RECEIVER), before - 1);
        let again = Ship::loaded(&rules.save()).unwrap();
        assert_eq!(count(&again.rules, RECEIVER), before);
    }
}
