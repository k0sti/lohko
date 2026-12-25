//! The rules. Marbles race down the course. Who falls, melts or stays behind the others
//! comes back in the middle of them.

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use crate::{
    course::{Course, GATE, Kind, progress},
    crew::{Gait, Panel},
    lode::Lode,
    menu::Menu,
    place::Site,
    remote::{Rover, SEEN},
    ship::{Post, Ship},
    sim::{GRAVITY, Id, Marble, RADIUS, Ride, STEP, Sim, Thrust},
    soil::Soil,
};

pub const MOST: usize = 6;

/// How quickly a marble gets going, in metres per second in a second. On level ground
/// [`PUSH`] / [`DRAG`] is the most speed, less what rolling takes.
const PUSH: f32 = 16.0;
const DRAG: f32 = 0.9;
/// The part of that in the air, and on ice.
const AIR: f32 = 0.35;
const ICE: f32 = 0.3;
/// Metres per second up.
const HOP: f32 = 8.0;
/// The same for those who roam: over the rims of the course.
const LEAP: f32 = 10.5;
/// They begin so many metres beside the start of the course.
const BESIDE: f32 = 34.0;
/// Metres per second more, and seconds until the next time.
const DASH: f32 = 7.0;
pub const DASH_PAUSE: f32 = 1.5;
/// Seconds between a death and the return.
pub const AWAY: f32 = 1.2;
/// The last may be this far behind the first, in metres, so that all fit on the screen.
pub const SPREAD: f32 = 100.0;
/// While they roam, marbles this far from the middle of all are drawn back to it, in metres.
pub const ROAM: f32 = 110.0;
/// The same from the ship: land is made as far as that.
pub const WANDER: f32 = 260.0;
/// Marbles this far below the track have fallen.
const FALLEN: f32 = 7.0;
/// Returning marbles fall from this height.
const DROP: f32 = 3.0;
/// Before the start they are put this much over the ground.
const CLEAR: f32 = 0.4;
/// Seconds until the gate opens, and for the others after the first is in the goal.
const COUNT: f32 = 3.0;
pub const LAST_CALL: f32 = 30.0;
/// Steel marbles roll after those that are nearer than this, but not farther than that
/// from where they wait.
const SEES: f32 = 13.0;
const LEASH: f32 = 16.0;
/// The last seconds are counted aloud.
const TICKS: f32 = 10.0;
/// A marble in the water is pushed up by so many times its weight if it is all under.
const FLOATS: f32 = 2.2;
/// What the water holds back, per second, and the part of [`PUSH`] that a marble has there.
const WADES: f32 = 1.1;
const SWIM: f32 = 0.4;
/// How a robot is held at its place on the ship: by how far it is off, and by its speed. No
/// more than so many metres per second in a second.
const HELD: [f32; 2] = [40.0, 11.0];
const MOST_HELD: f32 = 60.0;
/// The same ashore: enough for steep slopes, but others can push it away.
const BRAKES: f32 = 22.0;
/// Who rests on the deck stays there, unless something moves them so many metres.
const NUDGED: f32 = 0.7;
/// Slower than this is at rest.
const RESTS: f32 = 0.9;
/// Who is this far from their post is not attached any more.
const TORN: f32 = 2.0;
pub(crate) const GLASS_DENSITY: f32 = 1000.0;
const STEEL_DENSITY: f32 = 2200.0;

/// What a player asks for in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Control {
    /// Right and ahead, no longer than 1.
    pub go: Vec2,
    /// These are true only when the button goes down.
    pub hop: bool,
    pub dash: bool,
    /// Attach to what is near on the ship, or let go of it.
    pub take: bool,
    /// Open or close the menu of the ship.
    pub menu: bool,
    /// As the stick is held, whichever way the camera looks: right and up.
    pub tilt: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Rolling(Id),
    /// For so many seconds more.
    Away(f32),
    /// In the goal, as the first, second and so on.
    Home(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub bot: bool,
    pub state: State,
    pub deaths: u32,
    /// Races won since the game was opened.
    pub wins: u32,
    /// Seconds until the next dash.
    pub tired: f32,
    /// Off the track, and lost.
    falls: bool,
    /// What the robot is attached to on the ship.
    pub post: Option<Post>,
    /// Where it stays on the ship, in the ship's own metres.
    spot: Option<Vec3>,
    /// It is under way, by its own will.
    goes: bool,
    pub panel: Option<Panel>,
    /// Seconds until the stick, or the digging, does something again.
    pub(crate) pause: f32,
    pub digs: bool,
    pub gait: Gait,
    /// Its weight is not right yet.
    pub(crate) weighs: bool,
    /// Where a drone wants to be, by its height.
    pub(crate) climb: Option<f32>,
    /// Which way it last went, as an angle to the right.
    pub face: f32,
    /// Where it stands ashore with its brakes on.
    stays: Option<Vec3>,
}

impl Player {
    pub(crate) fn new(bot: bool) -> Self {
        Self {
            bot,
            state: State::Away(0.0),
            deaths: 0,
            wins: 0,
            tired: 0.0,
            falls: false,
            post: None,
            spot: None,
            goes: false,
            panel: None,
            pause: 0.0,
            digs: false,
            gait: Gait::default(),
            weighs: false,
            climb: None,
            face: 0.0,
            stays: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Behind the gate, until someone starts.
    Waiting,
    /// Seconds until the gate opens.
    Counting(f32),
    /// Seconds left, once someone is in the goal.
    Racing(Option<f32>),
    Over,
    /// There is no race.
    Roaming,
}

/// Where something broke, for the picture.
#[derive(Clone, Copy, Debug)]
pub struct Burst {
    pub place: Vec3,
    /// None for steel.
    pub player: Option<usize>,
    pub age: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Joins,
    Leaves,
    Hops,
    Dashes,
    /// These come with a change of speed, in metres per second.
    Lands(f32),
    /// Against a rim, the gate or a step.
    Bumps(f32),
    /// Two marbles, true if one is of steel.
    Clacks(f32, bool),
    /// Off the track.
    Falls,
    /// Far below it.
    Breaks,
    /// A robot works at something.
    Knocks,
    /// In lava.
    Melts,
    /// Too far behind the first.
    StaysBehind,
    /// Is back on the track.
    Returns,
    /// So many seconds until the gate opens.
    Counts(u32),
    Opens,
    /// In the goal, as the first, second and so on.
    Arrives(usize),
    /// One of the last seconds.
    Ticks,
    Ends,
}

/// Something that can be heard.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub what: What,
    pub place: Vec3,
    /// None for steel, and for what concerns all.
    pub player: Option<usize>,
}

struct Steel {
    home: Vec3,
    state: State,
}

pub struct Game {
    pub course: Arc<Course>,
    /// The land around the course, if there is any. Who touches it is lost.
    pub(crate) land: Option<Arc<Site>>,
    pub ship: Option<Ship>,
    /// If the marbles may go everywhere, all of the land is solid.
    soil: Option<Soil>,
    triangles: Vec<[[f32; 3]; 3]>,
    pub(crate) sim: Sim,
    /// What can be dug here, and the rocks in the air that some of it lies on.
    pub lodes: Vec<Lode>,
    pub(crate) rocks: Vec<Id>,
    /// Robots without a player in them, and the one that each player steers.
    pub rovers: Vec<Rover>,
    pub steers: [Option<usize>; MOST],
    /// Balls sink in the sand here.
    pub(crate) sinks: bool,
    /// The part that each player goes around the ship with. None to take one off.
    pub(crate) carries: [Option<String>; MOST],
    /// What is told to each player, and for how many seconds more.
    pub notes: [(String, f32); MOST],
    pub(crate) works: [Option<String>; MOST],
    pub(crate) last_menu: [Menu; MOST],
    /// The ship goes to another place, which has to be made.
    pub sails: bool,
    gate: Option<Id>,
    pub players: [Option<Player>; MOST],
    steel: Vec<Steel>,
    pub phase: Phase,
    pub bursts: Vec<Burst>,
    /// What happened, for the one who shows the game to take.
    pub events: Vec<Event>,
    /// Seconds since the gate opened.
    pub time: f32,
    /// Is there all that must be seen? The count does not start before.
    pub ready: bool,
    /// The players want another race.
    pub again: bool,
    /// The mood and number of the music.
    pub tune: (usize, u32),
    /// Where the middle of the players last was.
    middle: Vec3,
    /// Seconds that are not simulated yet.
    late: f32,
}

/// Middle and half of the sides of the gate.
pub fn gate(course: &Course) -> (Vec3, Vec3) {
    let place = course.at(GATE, 0.0);
    (place + Vec3::Y * 0.9, Vec3::new(9.0, 0.9, 0.3))
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Self {
        Self::upon(Course::new(), None)
    }

    pub fn upon(course: impl Into<Arc<Course>>, land: Option<Arc<Site>>) -> Self {
        let course = course.into();
        let triangles = course.triangles();
        let mut game = Self {
            sim: Sim::new(&triangles),
            lodes: Vec::new(),
            rocks: Vec::new(),
            rovers: Vec::new(),
            steers: [None; MOST],
            sinks: false,
            carries: Default::default(),
            notes: Default::default(),
            works: Default::default(),
            last_menu: [Menu { tab: 0, row: 0 }; MOST],
            sails: false,
            middle: course.at(GATE / 2.0, 0.0),
            course,
            land,
            soil: None,
            ship: None,
            triangles,
            gate: None,
            players: [None; MOST],
            steel: Vec::new(),
            phase: Phase::Waiting,
            bursts: Vec::new(),
            events: Vec::new(),
            time: 0.0,
            ready: true,
            again: false,
            tune: (0, 0),
            late: 0.0,
        };
        game.restart();
        game
    }

    pub fn is_in_land(&self) -> bool {
        self.land.is_some()
    }

    /// The same players on another course. If it is in the land, it is not ready yet.
    pub fn change(&mut self, course: impl Into<Arc<Course>>, land: Option<Arc<Site>>) {
        self.course = course.into();
        self.triangles = self.course.triangles();
        self.ready = land.is_none();
        self.land = land;
        self.soil = None;
        self.ship = None;
        self.restart();
    }

    /// The same players in the land around a course, free to go where they like.
    pub fn roam(&mut self, site: Arc<Site>) {
        self.course = site.course.clone();
        self.triangles.clear();
        self.sim = Sim::new(&[]);
        self.rocks.clear();
        self.lodes.clear();
        self.ready = false;
        self.soil = Some(Soil::new(site.clone()));
        // The same ship goes to the next place.
        self.ship = match site.berth {
            Some(_) => Some(self.ship.take().unwrap_or_default()),
            None => None,
        };
        self.sim.sea = site.berth.map(|_| site.sea());
        self.land = Some(site);
        self.restart();
    }

    pub fn roams(&self) -> bool {
        self.soil.is_some()
    }

    /// Wait for the ground rather than hold the marbles.
    pub fn be_patient(&mut self) {
        if let Some(soil) = &mut self.soil {
            soil.patient = true;
        }
    }

    /// How high the land is at a place, if there is any.
    pub fn ground(&self, place: Vec3) -> Option<f32> {
        Some(self.land.as_ref()?.ground(place.x, place.z))
    }

    /// How high the track is at a place, or else the land.
    pub fn cover(&self, place: Vec3) -> Option<f32> {
        let track = self.course.height(place.x, place.z);
        track.or_else(|| self.ground(place))
    }

    /// What is solid straight below a place, and which way it faces.
    pub fn under(&self, place: Vec3) -> Option<(Vec3, Vec3)> {
        self.sim.under(place)
    }

    /// Where the ship is, if there is one.
    pub fn ride(&self) -> Option<&Ride> {
        self.sim.ride()
    }

    /// The ship back to where it began.
    fn berth(&mut self) {
        let berth = self.land.as_ref().and_then(|l| l.berth);
        let (Some((place, yaw)), Some(ship)) = (berth, &mut self.ship) else {
            return;
        };
        for (i, player) in self.players.iter().enumerate() {
            ship.let_go(i);
            match player {
                Some(_) => _ = ship.rules.join(i),
                None => ship.rules.leave(i),
            }
        }
        let turn = Quat::from_rotation_y(-yaw);
        ship.climb = None;
        self.sim.launch(ship.build(), place, turn);
        for (i, player) in self.players.iter_mut().enumerate() {
            if let Some(player) = player {
                player.gait = Gait::of(ship, i);
                (player.panel, player.climb) = (None, None);
            }
        }
        self.lay_lodes();
    }

    /// Everyone back behind the gate.
    pub fn restart(&mut self) {
        if self.roams() {
            // The ground stays.
            let old: Vec<Id> = self.rolling_ids().collect();
            old.into_iter().for_each(|id| self.sim.remove(id));
            self.gate = None;
        } else {
            self.sim = Sim::new(&self.triangles);
            let (middle, half) = gate(&self.course);
            self.gate = Some(self.sim.gate(middle, half));
        }
        self.steel = (self.course.steel.iter())
            .map(|(progress, across)| Steel {
                home: self.course.at(*progress, *across),
                state: State::Away(0.0),
            })
            .filter(|_| !self.roams())
            .collect();
        self.phase = match self.roams() {
            true => Phase::Roaming,
            false => Phase::Waiting,
        };
        self.bursts.clear();
        self.time = 0.0;
        let aside = if self.roams() { BESIDE } else { 0.0 };
        self.middle = self.course.at(GATE / 2.0, 0.0) + Vec3::X * aside;
        self.middle.y = self
            .ground(self.middle)
            .filter(|_| self.roams())
            .unwrap_or(self.middle.y);
        self.berth();
        self.middle = self.ride().map_or(self.middle, |r| r.place);
        for player in self.players.iter_mut().flatten() {
            player.deaths = 0;
            player.tired = 0.0;
            player.state = State::Away(0.0);
            (player.post, player.spot) = (None, None);
        }
        for i in 0..MOST {
            if self.players[i].is_some() {
                self.enter(i);
            }
        }
    }

    /// Give a newcomer a marble. None if there are six already.
    pub fn join(&mut self, bot: bool) -> Option<usize> {
        let i = self.players.iter().position(Option::is_none)?;
        self.players[i] = Some(Player::new(bot));
        if let Some(ship) = &mut self.ship {
            ship.rules.join(i);
            let gait = Gait::of(ship, i);
            self.players[i].iter_mut().for_each(|p| p.gait = gait);
        }
        self.tell(What::Joins, self.middle, Some(i));
        if self.phase != Phase::Over {
            self.enter(i);
        }
        Some(i)
    }

    /// Take a player out of the game.
    pub fn leave(&mut self, i: usize) {
        let Some(player) = self.players[i].take() else {
            return;
        };
        if let State::Rolling(id) = player.state {
            self.sim.remove(id);
        }
        self.steers[i] = None;
        if let Some(ship) = &mut self.ship {
            ship.rules.leave(i);
        }
        self.tell(What::Leaves, self.middle, Some(i));
    }

    pub(crate) fn tell(&mut self, what: What, place: Vec3, player: Option<usize>) {
        self.events.push(Event {
            what,
            place,
            player,
        });
    }

    /// Go on, from waiting to the count, and from the end to the next race.
    pub fn start(&mut self) {
        match self.phase {
            Phase::Waiting if self.ready && self.players.iter().any(Option::is_some) => {
                self.phase = Phase::Counting(COUNT);
                self.tell(What::Counts(COUNT as u32), self.middle, None);
            }
            Phase::Over => {
                self.restart();
                self.again = true;
            }
            _ => {}
        }
    }

    /// The marble of a player who has one.
    pub fn marble(&self, i: usize) -> Option<&Marble> {
        match self.players[i]?.state {
            State::Rolling(id) => self.sim.get(id),
            _ => None,
        }
    }

    pub fn steel(&self) -> impl Iterator<Item = &Marble> {
        self.steel.iter().filter_map(|s| match s.state {
            State::Rolling(id) => self.sim.get(id),
            _ => None,
        })
    }

    pub fn gate_closed(&self) -> bool {
        self.gate.is_some()
    }

    fn rolling_ids(&self) -> impl Iterator<Item = Id> {
        let players = self.players.iter().flatten();
        players.filter_map(|p| match p.state {
            State::Rolling(id) => Some(id),
            _ => None,
        })
    }

    pub(crate) fn rolling(&self) -> impl Iterator<Item = (usize, &Marble)> {
        (0..MOST).filter_map(|i| Some((i, self.marble(i)?)))
    }

    /// What must be on the screen. Marbles that fall below the track are lost already.
    pub fn in_sight(&self) -> Vec<Vec3> {
        self.seen(&[true; SEEN])
    }

    /// The same of some players.
    pub fn seen(&self, whom: &[bool; SEEN]) -> Vec<Vec3> {
        let all = (0..SEEN).filter_map(|i| Some((i, self.body(i)?)));
        all.filter(|(i, _)| whom[*i])
            .filter(|(_, m)| self.on(m))
            .map(|(_, m)| m.between(self.part()).0)
            .collect()
    }

    /// Not below the track.
    fn on(&self, marble: &Marble) -> bool {
        self.roams() || marble.place.y > self.course.level(progress(marble.place)) - 2.0
    }

    /// The middle of the players, or where it last was.
    pub fn middle(&self) -> Vec3 {
        self.middle
    }

    /// How far time is between the last two steps, 0 to 1.
    pub fn part(&self) -> f32 {
        (self.late / STEP).clamp(0.0, 1.0)
    }

    /// The nearest place to the middle with room, on the course or beside it.
    fn landing(&self, others: &[Vec3]) -> Option<Vec3> {
        let level = |p: Vec3| Vec2::new(p.x, p.z);
        // In growing circles.
        let around = (0..400).map(|i| {
            let (s, c) = (i as f32 * 2.4).sin_cos();
            self.middle + Vec3::new(c, 0.0, s) * 0.9 * (i as f32).sqrt()
        });
        around
            .filter(|p| {
                others
                    .iter()
                    .all(|o| level(*o).distance(level(*p)) > 2.4 * RADIUS)
            })
            .find_map(|p| {
                let y = match self.course.tile(p.x, p.z) {
                    Some(t) if t.kind != Kind::Floor => return None,
                    Some(_) => self.course.height(p.x, p.z)?,
                    None => self.ground(p)?,
                };
                Some(Vec3::new(p.x, y, p.z))
            })
    }

    /// Put a player's marble on the ship, which is home, if there is room.
    fn board(&mut self, i: usize) -> bool {
        let (Some(ship), Some(ride)) = (&self.ship, self.ride()) else {
            return false;
        };
        let others: Vec<Vec3> = self.rolling().map(|(_, m)| ride.own(m.place)).collect();
        // On top of the others if it is full, but never in the hull.
        let full = || Some(ship.room(&[])? + Vec3::Y * 3.0 * RADIUS);
        let Some(room) = ship.room(&others).or_else(full) else {
            return false;
        };
        let (place, speed) = (ride.out(room + Vec3::Y * CLEAR), ride.speed);
        let id = self.sim.marble(place, GLASS_DENSITY / 30.0);
        self.sim.send(id, speed);
        if let Some(player) = &mut self.players[i] {
            player.state = State::Rolling(id);
            player.falls = false;
            player.climb = None;
            player.weighs = true;
        }
        true
    }

    /// Put a player's marble in the middle of the others.
    fn enter(&mut self, i: usize) {
        if self.board(i) {
            return;
        }
        let others: Vec<Vec3> = self
            .rolling()
            .map(|(_, m)| m.place)
            .chain(self.steel().map(|m| m.place))
            .collect();
        let place = match self.roams() {
            true => self.landing(&others),
            false => self.course.nearest_safe(self.middle, &others),
        };
        let Some(place) = place else {
            return;
        };
        let up = match self.phase {
            Phase::Waiting | Phase::Counting(_) => RADIUS + CLEAR,
            _ => DROP,
        };
        let id = self.sim.marble(place + Vec3::Y * up, GLASS_DENSITY);
        if let Some(player) = &mut self.players[i] {
            player.state = State::Rolling(id);
            player.falls = false;
        }
    }

    fn lose(&mut self, i: usize, how: What) {
        let Some(player) = &mut self.players[i] else {
            return;
        };
        let State::Rolling(id) = player.state else {
            return;
        };
        player.state = State::Away(AWAY);
        player.deaths += 1;
        (player.post, player.spot) = (None, None);
        if let Some(ship) = &mut self.ship {
            ship.let_go(i);
        }
        if let Some(place) = self.sim.get(id).map(|m| m.place) {
            self.bursts.push(Burst {
                place,
                player: Some(i),
                age: 0.0,
            });
            self.tell(how, place, Some(i));
        }
        self.sim.remove(id);
    }

    /// Let time pass. Gives true if there was a step, which has used up the buttons.
    pub fn go(&mut self, controls: &[Control; MOST], seconds: f32) -> bool {
        self.late += seconds.min(0.1);
        let steps = (self.late / STEP + 1e-3) as u32;
        self.late = (self.late - steps as f32 * STEP).max(0.0);
        let mut controls = *controls;
        for _ in 0..steps {
            self.step(&controls);
            for control in &mut controls {
                (control.hop, control.dash) = (false, false);
                (control.take, control.menu) = (false, false);
            }
        }
        steps > 0
    }

    /// One step of the simulation.
    pub fn step(&mut self, controls: &[Control; MOST]) {
        let mut pushes = Vec::new();
        let mut events = Vec::new();
        // What players do with the robots that they steer from afar.
        let mut remote = [Control::default(); MOST];
        for i in 0..MOST {
            let Some(mut player) = self.players[i] else {
                continue;
            };
            player.tired = (player.tired - STEP).max(0.0);
            if let (State::Rolling(id), Some(marble)) = (player.state, self.marble(i)) {
                let control = match player.bot {
                    true if self.ship.is_some() => self.crew(i, marble, &player),
                    true if self.roams() => self.wander(i, marble),
                    true => self.steer(i, marble),
                    false => controls[i],
                };
                let marble = &marble.clone();
                let own = self.ride().map_or(Vec3::ZERO, |r| r.own(marble.place));
                let mut control = self.panel(i, &mut player, control, own);
                if self.steers[i].is_some() {
                    remote[i] = std::mem::take(&mut control);
                }
                let asked = control;
                let control = self.aboard(i, &mut player, marble, control);
                if self.ship.is_some() {
                    let take = asked.take && control.take;
                    self.dig(i, &mut player, marble, Control { take, ..asked }, false);
                    if std::mem::take(&mut player.weighs) {
                        self.sim.weigh(id, player.gait.weight);
                    }
                }
                let (push, does) = self.push(marble, control, &mut player);
                pushes.push((id, push + self.hold(&player, marble)));
                events.extend(does.into_iter().flatten().map(|what| Event {
                    what,
                    place: marble.place,
                    player: Some(i),
                }));
                if !player.falls && !self.on(marble) {
                    player.falls = true;
                    events.push(Event {
                        what: What::Falls,
                        place: marble.place,
                        player: Some(i),
                    });
                }
            }
            self.players[i] = Some(player);
        }
        pushes.extend(self.rove(&remote));
        if self.roams() {
            for (id, push) in &mut pushes {
                if let Some(marble) = self.sim.get(*id) {
                    // The ship has views to spare for those who are away.
                    let (home, far) = match self.ride() {
                        Some(ride) => (ride.place, WANDER),
                        None => (self.middle, ROAM),
                    };
                    let back = (home - marble.place) * Vec3::new(1.0, 0.0, 1.0);
                    let over = ((back.length() - far) / 15.0).clamp(0.0, 1.5);
                    *push += back.normalize_or_zero() * over * PUSH;
                }
            }
            let on_ship = |place: Vec3| {
                let there = self.ship.as_ref().zip(self.ride());
                there.is_some_and(|(ship, ride)| ship.is_over(ride.own(place)))
            };
            let mut marbles: Vec<(Option<Id>, Vec3, Vec3)> = pushes
                .iter()
                .filter_map(|(id, _)| {
                    let m = self.sim.get(*id)?;
                    Some(((!on_ship(m.place)).then_some(*id), m.place, m.speed))
                })
                .collect();
            if let (Some(ship), Some(ride)) = (&self.ship, self.ride()) {
                let corners = ship.corners().map(|c| (None, ride.out(c), ride.speed));
                marbles.extend(corners);
            }
            if let Some(soil) = &mut self.soil {
                soil.tend(&mut self.sim, &marbles);
            }
        }
        pushes.extend(self.steel.iter().filter_map(|s| self.hunt(s)));
        let mut thrusts = Vec::new();
        if let (Some(ship), Some(ride)) = (&mut self.ship, self.sim.ride().copied()) {
            let flies = ship.hover(&ride, self.sim.sea.unwrap_or(0.0));
            self.sim.fly(flies);
            thrusts = ship.step(flies);
            self.look_after();
        }
        // Who pushes off from the deck, or is held by it, pushes the ship the other way.
        if let Some(ride) = self.ride() {
            thrusts.extend(pushes.iter().filter_map(|(id, push)| {
                let marble = self.sim.get(*id).filter(|m| m.aboard.is_some())?;
                let level = Vec3::new(push.x, 0.0, push.z);
                Some(Thrust {
                    place: ride.own(marble.place - Vec3::Y * RADIUS),
                    push: ride.turn.inverse() * -level * self.sim.weight(*id),
                    in_water: false,
                })
            }));
        }
        self.sim.step(&pushes, &thrusts);
        self.events.append(&mut events);
        self.hear_knocks();

        self.bursts.iter_mut().for_each(|b| b.age += STEP);
        self.bursts.retain(|b| b.age < 1.0);
        self.judge();
        self.pass_time();
    }

    fn hear_knocks(&mut self) {
        let player = |id: Id| {
            let has = |p: &Option<Player>| p.is_some_and(|p| p.state == State::Rolling(id));
            self.players.iter().position(has)
        };
        let events: Vec<Event> = (self.sim.knocks.iter())
            .map(|knock| {
                let strength = knock.by.length();
                let who = player(knock.marble);
                let what = match knock.other {
                    Some(other) => {
                        let steel = who.is_none() || player(other).is_none();
                        What::Clacks(strength, steel)
                    }
                    None if knock.by.y > 0.7 * strength => What::Lands(strength),
                    None => What::Bumps(strength),
                };
                Event {
                    what,
                    place: knock.place,
                    player: who,
                }
            })
            .collect();
        self.events.extend(events);
    }

    /// What a player does on the ship. Gives what is left of it for the marble.
    fn aboard(&mut self, i: usize, player: &mut Player, marble: &Marble, does: Control) -> Control {
        let Some(ride) = self.sim.ride().copied() else {
            return does;
        };
        let Some(ship) = &mut self.ship else {
            return does;
        };
        let own = ride.own(marble.place);
        let sea = self.sim.sea.unwrap_or(0.0);
        let mut does = does;
        if player.post == Some(Post::Helm) {
            // With thrusters, these go up and down.
            let by = f32::from(i8::from(does.hop) - i8::from(does.dash)) * 4.0;
            if by != 0.0 && ship.go_up(by, &ride, sea) {
                (does.hop, does.dash) = (false, false);
            }
        }
        if player.post.is_some() {
            let torn = player.spot.is_none_or(|s| s.distance(own) > TORN);
            if does.hop || does.take || torn {
                ship.let_go(i);
                (player.post, player.spot) = (None, None);
                return Control {
                    take: false,
                    ..does
                };
            }
        } else if does.take
            && let Some((post, spot)) = ship.attach(i, own)
        {
            (player.post, player.spot) = (Some(post), Some(spot));
            does.take = false;
        }
        match player.post {
            Some(Post::Helm) => ship.steer(i, does.go, &ride),
            Some(Post::Wheel(wheel)) => ship.tread(wheel, does.go.length().min(1.0)),
            None => {
                player.goes = does.go.length() >= 0.1;
                // It makes way for who wants to pass.
                let rests = !player.goes && !does.hop && !does.dash && !self.is_in_the_way(i);
                let slow = |deck: Vec3| (marble.speed - deck).length() < RESTS;
                player.spot = match (marble.aboard, player.spot) {
                    (Some(_), Some(spot)) if rests && spot.distance(own) < NUDGED => Some(spot),
                    (Some(deck), _) if rests && slow(deck) => Some(own),
                    _ => None,
                };
                return does;
            }
        }
        Control::default()
    }

    /// Does another who is under way touch this one, or nearly?
    fn is_in_the_way(&self, i: usize) -> bool {
        let Some(here) = self.marble(i).map(|m| m.place) else {
            return false;
        };
        self.rolling().any(|(j, m)| {
            let goes = self.players[j].is_some_and(|p| p.goes && p.post.is_none());
            j != i && goes && m.place.distance(here) < 2.3 * RADIUS
        })
    }

    /// The push that keeps a robot at its place on the ship.
    fn hold(&self, player: &Player, marble: &Marble) -> Vec3 {
        let (Some(spot), Some(ride)) = (player.spot, self.ride()) else {
            return Vec3::ZERO;
        };
        let at = ride.out(spot);
        let speed = ride.speed + ride.spin.cross(at - ride.place);
        let [by_far, by_speed] = HELD;
        let push = (at - marble.place) * by_far + (speed - marble.speed) * by_speed;
        // On the deck its weight keeps it down, but in a wheel nothing holds it up.
        let level = match player.post {
            Some(Post::Wheel(_)) => Vec3::ONE,
            _ => Vec3::new(1.0, 0.0, 1.0),
        };
        (push * level).clamp_length_max(MOST_HELD)
    }

    /// How much of a marble is under water, 0 to 1.
    fn wet(&self, marble: &Marble) -> f32 {
        let deep = |sea: f32| (sea - marble.place.y + RADIUS) / (2.0 * RADIUS);
        self.sim.sea.map_or(0.0, |sea| deep(sea).clamp(0.0, 1.0))
    }

    /// Who steers, or else is nearest to where one does.
    fn captain(&self) -> Option<usize> {
        let steers = |p: &Option<Player>| p.is_some_and(|p| p.post == Some(Post::Helm));
        let helm = self.ship.as_ref()?.helm()?;
        let ride = self.ride()?;
        let far = |m: &Marble| ride.own(m.place).distance(helm);
        self.players.iter().position(steers).or_else(|| {
            let all = self.rolling();
            let nearest = all.min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
            nearest.map(|(i, _)| i)
        })
    }

    /// How a bot plays on the ship. If there are only bots, one of them steers.
    fn crew(&self, i: usize, marble: &Marble, player: &Player) -> Control {
        let mut does = Control::default();
        let (Some(ship), Some(ride)) = (&self.ship, self.ride()) else {
            return does;
        };
        let own = ride.own(marble.place);
        let go_to = |to: Vec3| {
            let to = if ship.is_over(own) {
                ship.way(own, to)
            } else {
                to
            };
            let way = ride.turn * (to - own);
            (Vec2::new(way.x, -way.z) / 2.0).clamp_length_max(0.4)
        };
        let captain = self.captain() == Some(i) && self.players.iter().flatten().all(|p| p.bot);
        match (captain, player.post) {
            (true, Some(_)) => {
                // Out to sea, and then in long bows.
                let berth = self.land.as_ref().and_then(|l| l.berth);
                let yaw = berth.map_or(0.0, |b| b.1) + 0.8 * (self.time / 25.0).sin();
                does.go = Vec2::from_angle(std::f32::consts::FRAC_PI_2 - yaw);
            }
            (true, None) => {
                if let Some(helm) = ship.helm() {
                    does.go = go_to(helm);
                    does.take = ship.reaches_helm(own);
                }
            }
            _ => {
                // Back aboard if one fell off.
                if !ship.is_over(own) {
                    does.go = go_to(Vec3::ZERO) * 2.5;
                    does.hop = self.time.fract() < 0.03;
                }
            }
        }
        does
    }

    /// The push for a marble, and what its player did for it.
    pub(crate) fn push(
        &self,
        marble: &Marble,
        control: Control,
        player: &mut Player,
    ) -> (Vec3, [Option<What>; 2]) {
        let soars = self.soar(player, marble, control);
        let gait = player.gait;
        let aboard_ship = self.ship.is_some();
        // Balls sink in soft sand.
        let sinks = self.sinks && gait.grip < 2.0 && marble.aboard.is_none();
        let part = if sinks { 0.4 } else { 1.0 };
        let (strong, slows) = match aboard_ship {
            true => (gait.push * part, gait.drag),
            false => (PUSH, DRAG),
        };
        let go = control.go.clamp_length_max(1.0);
        let ahead = Vec3::new(go.x, 0.0, -go.y);
        // On the ship, as it moves.
        let speed = marble.speed - marble.aboard.unwrap_or_default();
        let level = Vec3::new(speed.x, 0.0, speed.z);
        let wet = self.wet(marble);
        let ice = self
            .course
            .tile(marble.place.x, marble.place.z)
            .is_some_and(|t| t.kind == Kind::Ice);
        let mut push = match (marble.stands, ice) {
            _ if soars.is_some() => ahead * strong - level * slows,
            (true, false) => ahead * strong - level * slows,
            (true, true) => (ahead * PUSH - level * DRAG) * ICE,
            (false, _) if wet > 0.0 => ahead * PUSH * SWIM,
            (false, _) => ahead * PUSH * AIR,
        };
        if wet > 0.0 {
            push += Vec3::Y * wet * (FLOATS * GRAVITY - 4.0 * marble.speed.y);
            push -= level * WADES * wet;
        }
        push.y += soars.unwrap_or(0.0);
        // Robots have brakes, or they would roll off every beach.
        let rests = go.length() < 0.1 && !control.hop && !control.dash && soars.is_none();
        if aboard_ship && rests && marble.stands && marble.aboard.is_none() && wet < 0.3 {
            let near = |at: &Vec3| (*at - marble.place).with_y(0.0).length() < NUDGED;
            player.stays = player.stays.filter(near);
            if player.stays.is_none() && level.length() < RESTS {
                player.stays = Some(marble.place);
            }
            let back = player.stays.map_or(Vec3::ZERO, |at| at - marble.place);
            let brake = back * HELD[0] - level * HELD[1];
            push += brake.with_y(0.0).clamp_length_max(BRAKES);
        } else {
            player.stays = None;
        }
        if go.length() > 0.1 {
            player.face = go.x.atan2(go.y);
        }
        let mut does = [None; 2];
        if gait.base == crate::crew::Base::Drone && aboard_ship {
            return (push, does);
        }
        if control.hop && (marble.stands || wet > 0.15) {
            does[0] = Some(What::Hops);
            let hop = match self.roams() {
                true if aboard_ship => gait.hop,
                true => LEAP,
                false => HOP,
            };
            push.y += (hop - marble.speed.y.max(0.0)) / STEP;
        }
        if control.dash && player.tired == 0.0 {
            let way = if go.length() > 0.2 { ahead } else { level };
            push += way.normalize_or(Vec3::NEG_Z) * DASH / STEP;
            player.tired = DASH_PAUSE;
            does[1] = Some(What::Dashes);
        }
        (push, does)
    }

    /// How a bot roams: around the others, somewhere else every few seconds.
    fn wander(&self, i: usize, marble: &Marble) -> Control {
        let time = self.time + 1.7 * i as f32;
        let (s, c) = ((time / 5.0).floor() * 2.4 + i as f32).sin_cos();
        let to = self.middle + Vec3::new(c, 0.0, s) * 28.0 - marble.place;
        let go = Vec2::new(to.x, -to.z) / 6.0;
        Control {
            go: go.clamp_length_max(0.8),
            // Over what is in the way.
            hop: marble.stands && marble.speed.length() < 1.0 && time.fract() < 0.03,
            ..Control::default()
        }
    }

    /// How a bot plays: along the way through, no faster than is good there.
    fn steer(&self, i: usize, marble: &Marble) -> Control {
        let along = progress(marble.place);
        let (mut to, pace) = self.course.way(along + 3.5);
        // Side by side rather than all in one line, where there is room.
        let aside = to + Vec3::X * (i as f32 - 2.5) * 0.7;
        let floor = |p: Vec3| {
            let tile = self.course.tile(p.x, p.z);
            tile.is_some_and(|t| matches!(t.kind, Kind::Floor | Kind::Goal))
        };
        if [-1.5, 1.5].iter().all(|x| floor(aside + Vec3::X * *x)) {
            to = aside;
        }
        let way = (to - marble.place) * Vec3::new(1.0, 0.0, 1.0);
        let wish = way.normalize_or_zero() * pace * (1.0 - 0.03 * i as f32);
        let need = (wish - marble.speed) * 0.5;
        // Off the ground just before there is none.
        let soon = marble.place + marble.speed * 0.13;
        let gap = self.course.tile(soon.x, soon.z).is_none();
        Control {
            go: Vec2::new(need.x, -need.z).clamp_length_max(1.0),
            hop: gap && marble.stands,
            ..Control::default()
        }
    }

    /// Steel marbles go for the nearest player.
    fn hunt(&self, steel: &Steel) -> Option<(Id, Vec3)> {
        let State::Rolling(id) = steel.state else {
            return None;
        };
        let marble = self.sim.get(id)?;
        let far = |p: Vec3| p.distance(marble.place);
        let prey = self
            .rolling()
            .map(|(_, m)| m.place)
            .filter(|p| far(*p) < SEES && p.distance(steel.home) < LEASH)
            .min_by(|a, b| far(*a).total_cmp(&far(*b)));
        let to = prey.unwrap_or(steel.home) - marble.place;
        let ahead = Vec3::new(to.x, 0.0, to.z).clamp_length_max(1.0);
        let level = Vec3::new(marble.speed.x, 0.0, marble.speed.z);
        let push = if marble.stands {
            ahead * 0.6 * PUSH - level * 1.5
        } else {
            Vec3::ZERO
        };
        Some((id, push))
    }

    /// Does the track, or that there is none, end this marble?
    fn dies(&self, marble: &Marble) -> Option<What> {
        let p = marble.place;
        if self.roams() {
            // Through a hole in the ground, which should not be.
            if self.ground(p).is_some_and(|g| p.y < g - 40.0) {
                return Some(What::Breaks);
            }
        } else if p.y < self.course.level(progress(p)) - FALLEN {
            return Some(What::Breaks);
        }
        let tile = self.course.tile(p.x, p.z);
        if let (None, Some(land), false) = (tile, &self.land, self.roams())
            && p.y < land.ground(p.x, p.z) + RADIUS + 0.1
        {
            return Some(What::Breaks);
        }
        let height = self.course.height(p.x, p.z);
        let lava = tile.is_some_and(|t| t.kind == Kind::Lava)
            && height.is_some_and(|h| (-2.0..RADIUS + 0.15).contains(&(p.y - h)));
        lava.then_some(What::Melts)
    }

    /// Who is lost, and who is in the goal?
    fn judge(&mut self) {
        let lost: Vec<(usize, What)> = self
            .rolling()
            .filter_map(|(i, m)| Some((i, self.dies(m)?)))
            .collect();
        lost.into_iter().for_each(|(i, how)| self.lose(i, how));

        if let Phase::Racing(left) = self.phase {
            let mut home: Vec<(usize, f32)> = self
                .rolling()
                .map(|(i, m)| (i, progress(m.place)))
                .filter(|(_, p)| *p > self.course.goal + RADIUS)
                .collect();
            home.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, _) in home {
                let place = 1 + self.count(|s| matches!(s, State::Home(_)));
                let Some(player) = &mut self.players[i] else {
                    continue;
                };
                if let State::Rolling(id) = player.state {
                    self.sim.remove(id);
                }
                player.state = State::Home(place);
                player.wins += (place == 1) as u32;
                let (goal, _) = self.course.way(self.course.goal);
                self.tell(What::Arrives(place), goal, Some(i));
            }
            if left.is_none() && self.count(|s| matches!(s, State::Home(_))) > 0 {
                self.phase = Phase::Racing(Some(LAST_CALL));
            }
        }

        // Those too far behind the first would not fit on the screen.
        let along = |m: &Marble| progress(m.place);
        let first = self.rolling().map(|(_, m)| along(m)).fold(0.0, f32::max);
        let behind: Vec<usize> = self
            .rolling()
            .filter(|(_, m)| !self.roams() && along(m) < first - SPREAD)
            .map(|(i, _)| i)
            .collect();
        behind
            .into_iter()
            .for_each(|i| self.lose(i, What::StaysBehind));

        let places: Vec<Vec3> = self.in_sight();
        if !places.is_empty() {
            self.middle = places.iter().sum::<Vec3>() / places.len() as f32;
        }
    }

    fn count(&self, what: impl Fn(State) -> bool) -> usize {
        let players = self.players.iter().flatten();
        players.filter(|p| what(p.state)).count()
    }

    fn pass_time(&mut self) {
        // Has a whole second begun, with so much left?
        let second = |left: f32| left > 0.0 && left.ceil() < (left + STEP).ceil();
        match &mut self.phase {
            Phase::Waiting | Phase::Over => {}
            Phase::Roaming => self.time += STEP,
            Phase::Counting(left) => {
                *left -= STEP;
                let left = *left;
                if left <= 0.0 {
                    self.phase = Phase::Racing(None);
                    if let Some(gate) = self.gate.take() {
                        self.sim.remove(gate);
                    }
                    self.tell(What::Opens, self.course.at(GATE, 0.0), None);
                } else if second(left) {
                    self.tell(What::Counts(left.ceil() as u32), self.middle, None);
                }
            }
            Phase::Racing(left) => {
                self.time += STEP;
                let over = left.as_mut().is_some_and(|left| {
                    *left -= STEP;
                    *left <= 0.0
                });
                let ticks = left.is_some_and(|left| left <= TICKS && second(left));
                let players = self.players.iter().flatten().count();
                if over || players > 0 && self.count(|s| matches!(s, State::Home(_))) == players {
                    self.phase = Phase::Over;
                    self.tell(What::Ends, self.middle, None);
                } else if ticks {
                    self.tell(What::Ticks, self.middle, None);
                }
            }
        }
        for i in 0..MOST {
            if let Some(Player {
                state: State::Away(left),
                ..
            }) = &mut self.players[i]
            {
                *left -= STEP;
                if *left <= 0.0 && self.phase != Phase::Over {
                    self.enter(i);
                    if let Some(place) = self.marble(i).map(|m| m.place) {
                        self.tell(What::Returns, place, Some(i));
                    }
                }
            }
        }
        for i in 0..self.steel.len() {
            match self.steel[i].state {
                State::Rolling(id) => {
                    let marble = self.sim.get(id);
                    let Some((place, how)) = marble.and_then(|m| Some((m.place, self.dies(m)?)))
                    else {
                        continue;
                    };
                    self.bursts.push(Burst {
                        place,
                        player: None,
                        age: 0.0,
                    });
                    self.tell(how, place, None);
                    self.sim.remove(id);
                    self.steel[i].state = State::Away(4.0);
                }
                State::Away(left) if left > 0.0 => {
                    self.steel[i].state = State::Away(left - STEP);
                }
                _ => {
                    let place = self.steel[i].home + Vec3::Y * (RADIUS + CLEAR);
                    let id = self.sim.marble(place, STEEL_DENSITY);
                    self.steel[i].state = State::Rolling(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{CARDS, Eye};

    const REST: [Control; MOST] = [Control {
        go: Vec2::ZERO,
        hop: false,
        dash: false,
        take: false,
        menu: false,
        tilt: Vec2::ZERO,
    }; MOST];

    fn wait(game: &mut Game, seconds: f32) {
        (0..(seconds / STEP) as u32).for_each(|_| game.step(&REST));
    }

    #[test]
    fn the_gate_holds_until_the_start() {
        let mut game = Game::new();
        assert_eq!(game.join(false), Some(0));
        let mut ahead = REST;
        ahead[0].go = Vec2::Y;
        (0..300).for_each(|_| game.step(&ahead));
        let at = |game: &Game| progress(game.marble(0).unwrap().place);
        assert!((14.0..GATE).contains(&at(&game)), "{}", at(&game));
        game.start();
        (0..300).for_each(|_| game.step(&ahead));
        assert!(at(&game) > GATE + 5.0, "{}", at(&game));
    }

    #[test]
    fn six_fit_and_a_seventh_does_not() {
        let mut game = Game::new();
        assert!((0..MOST).all(|i| game.join(false) == Some(i)));
        assert_eq!(game.join(false), None);
        wait(&mut game, 2.0);
        assert_eq!(game.rolling().count(), MOST);
        game.leave(3);
        assert_eq!(game.join(false), Some(3));
    }

    /// Put a player's marble elsewhere.
    fn carry(game: &mut Game, i: usize, place: Vec3) {
        let player = game.players[i].as_mut().unwrap();
        if let State::Rolling(id) = player.state {
            game.sim.remove(id);
        }
        player.state = State::Rolling(game.sim.marble(place, GLASS_DENSITY));
    }

    #[test]
    fn the_dead_come_back_in_the_middle() {
        let mut game = Game::new();
        (0..3).for_each(|_| _ = game.join(false));
        game.start();
        wait(&mut game, COUNT + 0.1);
        let up = Vec3::Y * (RADIUS + CLEAR);
        let [a, b] = [(130.0, -9.0), (180.0, 0.0)].map(|(p, x)| game.course.at(p, x));
        let b = Vec3::new(b.x, b.y, a.z - 30.0);
        let b = Vec3::new(b.x, game.course.height(b.x, b.z).unwrap(), b.z);
        carry(&mut game, 0, a + up);
        carry(&mut game, 1, b + up);
        carry(&mut game, 2, a + Vec3::new(-30.0, -7.0, -10.0));
        wait(&mut game, 0.5);
        assert!(matches!(game.players[2].unwrap().state, State::Away(_)));
        assert_eq!(game.players[2].unwrap().deaths, 1);
        while game.marble(2).is_none() {
            game.step(&REST);
        }
        let middle = (game.marble(0).unwrap().place + game.marble(1).unwrap().place) / 2.0;
        let back = game.marble(2).unwrap().place;
        let far = Vec2::new(back.x - middle.x, back.z - middle.z).length();
        assert!(far < 8.0, "{far} m from the middle");
        wait(&mut game, 1.0);
        assert!(game.marble(2).is_some(), "it dies at once");
    }

    #[test]
    fn who_stays_behind_is_brought_along() {
        let mut game = Game::new();
        (0..2).for_each(|_| _ = game.join(false));
        game.start();
        wait(&mut game, COUNT + 0.1);
        let ahead = game.course.way(130.0).0;
        carry(&mut game, 1, ahead + Vec3::Y * (RADIUS + CLEAR));
        wait(&mut game, AWAY + 0.5);
        assert_eq!(game.players[0].unwrap().deaths, 1);
        assert_eq!(game.players[1].unwrap().deaths, 0);
        let [a, b] = [0, 1].map(|i| game.marble(i).unwrap().place);
        assert!(a.distance(b) < 12.0, "{}", a.distance(b));
    }

    #[test]
    fn the_camera_rises_when_they_are_far_apart() {
        let mut game = Game::new();
        (0..2).for_each(|_| _ = game.join(false));
        let up = Vec3::Y * (RADIUS + CLEAR);
        // How high it is over the last, and how far behind.
        let mut from = |apart: f32| {
            let [last, first] = [22.0, 22.0 + apart].map(|p| game.course.at(p, 0.0) + up);
            carry(&mut game, 0, last);
            carry(&mut game, 1, first);
            let to = Eye::new(&game, 16.0 / 9.0).place() - last;
            (to.y, to.z)
        };
        let (near, far) = (from(3.0), from(42.0));
        assert!(far.0 > 2.0 * near.0, "{near:?} {far:?}");
        assert!(far.0 / far.1 > 1.5 * near.0 / near.1, "{near:?} {far:?}");
    }

    #[test]
    fn steel_marbles_wait_where_they_are_put() {
        let mut game = Game::new();
        wait(&mut game, 20.0);
        assert_eq!(game.steel().count(), game.course.steel.len());
        for (marble, steel) in game.steel().zip(&game.steel) {
            assert!(marble.place.distance(steel.home) < 2.0, "{}", marble.place);
        }
        assert!(game.events.iter().all(|e| matches!(e.what, What::Lands(_))));
    }

    #[test]
    fn what_happens_can_be_heard() {
        let mut game = Game::new();
        (0..2).for_each(|_| _ = game.join(false));
        game.start();
        wait(&mut game, COUNT + 0.1);
        let told = |game: &mut Game| -> Vec<What> {
            std::mem::take(&mut game.events)
                .iter()
                .map(|e| e.what)
                .collect()
        };
        let joined = [What::Joins, What::Joins];
        let counted = [
            What::Counts(3),
            What::Counts(2),
            What::Counts(1),
            What::Opens,
        ];
        let mut first = told(&mut game);
        first.retain(|w| !matches!(w, What::Lands(_)));
        assert_eq!(first, [&joined[..], &counted[..]].concat());

        // Rolling and standing are not knocks.
        let at = |game: &Game, p: f32, x: f32| game.course.at(p, x) + Vec3::Y * RADIUS;
        let place = at(&game, 24.0, 0.0);
        carry(&mut game, 0, place);
        let place = at(&game, 24.0, 5.0);
        carry(&mut game, 1, place);
        wait(&mut game, 1.0);
        assert_eq!(told(&mut game), []);

        // One hops and lands.
        let mut hop = REST;
        hop[0].hop = true;
        game.step(&hop);
        wait(&mut game, 1.2);
        let heard = told(&mut game);
        assert_eq!(heard[0], What::Hops);
        assert!(matches!(heard[1], What::Lands(s) if s > 3.0), "{heard:?}");

        // One runs into the other.
        let [a, b] = [-6.0, -4.0].map(|x| at(&game, 10.0, x));
        carry(&mut game, 0, a);
        carry(&mut game, 1, b);
        let mut dash = REST;
        dash[0] = Control {
            go: Vec2::X,
            hop: false,
            dash: true,
            ..REST[0]
        };
        game.step(&dash);
        wait(&mut game, 0.3);
        let heard = told(&mut game);
        assert_eq!(heard[0], What::Dashes);
        assert!(matches!(heard[1], What::Clacks(_, false)), "{heard:?}");

        // One falls off the bridge, breaks and returns.
        let place = at(&game, 180.0, 0.0);
        carry(&mut game, 1, place);
        let place = at(&game, 170.0, 0.0) + Vec3::X * 40.0;
        carry(&mut game, 0, place);
        wait(&mut game, 1.0);
        let mut heard = told(&mut game);
        heard.retain(|w| matches!(w, What::Falls | What::Breaks | What::StaysBehind));
        assert_eq!(heard, [What::Falls, What::Breaks]);
        wait(&mut game, AWAY);
        assert!(told(&mut game).contains(&What::Returns));
    }

    /// Bots race on a course by chance. Gives how many got through.
    fn race(seed: u32, course: impl Into<Arc<Course>>, land: Option<Arc<Site>>) -> usize {
        let mut game = Game::upon(course, land.clone());
        (0..MOST).for_each(|_| _ = game.join(true));
        game.start();
        let aspect = 16.0 / 9.0;
        let mut eye = Eye::new(&game, aspect);
        let (mut seen, mut hidden) = (0, 0);
        for step in 0..200 * 60 {
            game.step(&REST);
            eye.follow(&game, aspect, STEP);
            if step % 10 == 0 {
                let tops = game.in_sight().into_iter().map(|p| p + Vec3::Y * RADIUS);
                for top in tops {
                    let covers = |i: i32| {
                        let p = top.lerp(eye.place(), i as f32 / 100.0);
                        let track = game.course.height(p.x, p.z);
                        let ground = land.as_ref().map(|l| l.ground(p.x, p.z));
                        track.into_iter().chain(ground).any(|h| h > p.y)
                    };
                    seen += 1;
                    hidden += (1..=100).any(covers) as u32;
                }
            }
            if game.phase == Phase::Over {
                break;
            }
        }
        let home = game.count(|s| matches!(s, State::Home(_)));
        let deaths: u32 = game.players.iter().flatten().map(|p| p.deaths).sum();
        println!(
            "{seed}: {home} home, {:.0} s of {} m, {deaths} deaths, {hidden} of {seen} hidden",
            game.time,
            game.course.length()
        );
        assert!(hidden * 50 < seen, "{seed}: {hidden} of {seen} hidden");
        home
    }

    #[test]
    fn marbles_roam_the_land() {
        let mut game = Game::new();
        (0..MOST).for_each(|_| _ = game.join(true));
        game.roam(Arc::new(Site::find(3)));
        game.be_patient();
        let start = game.middle();
        let mut away = REST;
        game.leave(0);
        assert_eq!(game.join(false), Some(0));
        away[0].go = Vec2::X;
        for step in 0..40 * 60 {
            away[0].hop = step % 50 == 0;
            game.step(&away);
        }
        assert_eq!(game.rolling().count(), MOST);
        let deaths: u32 = game.players.iter().flatten().map(|p| p.deaths).sum();
        let far = game.marble(0).unwrap().place.distance(start);
        println!("{far} m away, {deaths} deaths");
        assert!(far > 60.0 && deaths < 4);
    }

    /// A ship with six robots aboard, off a shore.
    fn afloat(seed: u32) -> Game {
        let mut game = Game::new();
        (0..MOST).for_each(|_| _ = game.join(false));
        game.roam(Arc::new(Site::shore(seed, &[])));
        game.be_patient();
        game
    }

    fn all_aboard(game: &Game) -> bool {
        let (ship, ride) = (game.ship.as_ref().unwrap(), game.ride().unwrap());
        let on = |i| {
            let marble = game.marble(i);
            marble.is_some_and(|m| ship.is_over(ride.own(m.place)))
        };
        (0..MOST).all(on)
    }

    #[test]
    fn the_ship_floats_level_with_six_aboard() {
        let mut game = afloat(1);
        wait(&mut game, 20.0);
        let (ride, sea) = (*game.ride().unwrap(), game.sim.sea.unwrap());
        let up = ride.turn * Vec3::Y;
        println!(
            "bottom {} m under water, up {up}, speed {}",
            sea - ride.place.y,
            ride.speed
        );
        assert!(
            (0.03..0.4).contains(&(sea - ride.place.y)),
            "{}",
            ride.place.y - sea
        );
        assert!(up.y > 0.995, "{up}");
        assert!(ride.speed.length() < 0.1, "{}", ride.speed);
        assert!(all_aboard(&game));
    }

    #[test]
    fn six_ride_along_while_one_steers() {
        let mut game = afloat(2);
        wait(&mut game, 3.0);
        let one = game.captain().unwrap();
        // The nearest goes to the panel by itself, over the deck.
        let mut does = REST;
        for _ in 0..20 * 60 {
            let (marble, player) = (*game.marble(one).unwrap(), game.players[one].unwrap());
            if player.post.is_some() {
                break;
            }
            let (ship, ride) = (game.ship.as_ref().unwrap(), game.ride().unwrap());
            let (own, helm) = (ride.own(marble.place), ship.helm().unwrap());
            let way = ride.turn * (ship.way(own, helm) - own);
            does[one].go = Vec2::new(way.x, -way.z).clamp_length_max(0.4);
            does[one].take = ship.reaches_helm(own);
            game.step(&does);
        }
        assert_eq!(game.players[one].unwrap().post, Some(Post::Helm));
        let before =
            |game: &Game, i: usize| game.ride().unwrap().own(game.marble(i).unwrap().place);
        let places: Vec<Vec3> = (0..MOST).map(|i| before(&game, i)).collect();
        let (_, yaw) = game.land.as_ref().unwrap().berth.unwrap();
        let start = game.ride().unwrap().place;
        let mut most: f32 = 0.0;
        does[one].take = false;
        // Out, to the right, back to the left, and out again.
        for off in [0.0, 1.2, -0.6, 0.0] {
            does[one].go = Vec2::from_angle(std::f32::consts::FRAC_PI_2 - yaw - off);
            for _ in 0..15 * 60 {
                game.step(&does);
                most = most.max(game.ride().unwrap().speed.length());
                assert!(all_aboard(&game));
            }
            let bow = game.ride().unwrap().turn * Vec3::NEG_Z;
            let wish = Vec3::new(does[one].go.x, 0.0, -does[one].go.y);
            assert!(bow.dot(wish) > 0.95, "bow {bow}, not {wish}");
        }
        let far = game.ride().unwrap().place.distance(start);
        let charge = game.ship.as_ref().unwrap().charge();
        println!("{far} m, at most {most} m/s, charge {charge}");
        assert!(far > 100.0 && most > 3.0);
        for (i, place) in places.iter().enumerate() {
            let off = before(&game, i).distance(*place);
            assert!(off < 0.6, "{i} slid {off} m");
        }
        // One leaps into the sea, floats, and comes back.
        does[one].go = Vec2::ZERO;
        does[one].hop = true;
        game.step(&does);
        assert_eq!(game.players[one].unwrap().post, None);
        assert!(game.players.iter().flatten().all(|p| p.deaths == 0));
    }

    #[test]
    fn who_falls_in_the_water_floats_and_climbs_back() {
        let mut game = afloat(3);
        wait(&mut game, 2.0);
        let beside = game.ride().unwrap().out(Vec3::new(6.0, 1.0, 0.0));
        let State::Rolling(id) = game.players[2].unwrap().state else {
            panic!("it is away");
        };
        game.sim.remove(id);
        let id = game.sim.marble(beside, GLASS_DENSITY / 30.0);
        game.players[2].as_mut().unwrap().state = State::Rolling(id);
        wait(&mut game, 5.0);
        let (y, sea) = (game.marble(2).unwrap().place.y, game.sim.sea.unwrap());
        assert!((y - sea).abs() < RADIUS, "{y} {sea}");
        let mut does = REST;
        for step in 0..15 * 60 {
            let to =
                game.ride().unwrap().out(Vec3::new(2.0, 1.0, 1.0)) - game.marble(2).unwrap().place;
            does[2].go = Vec2::new(to.x, -to.z).clamp_length_max(1.0);
            does[2].hop = step % 40 == 0;
            game.step(&does);
            if all_aboard(&game) {
                return;
            }
        }
        panic!("it is still in the water");
    }

    #[test]
    fn treading_the_wheel_charges_the_battery() {
        let mut game = afloat(4);
        let wheel = game.ship.as_ref().unwrap().rules.parts();
        let wheel = wheel.into_iter().find(|(_, m, _)| m.part == "treadwheel");
        let (.., cells) = wheel.unwrap();
        let place = Vec3::from_array(cells.middle().map(|v| v as f32 / 2.0));
        let ship = game.ship.as_mut().unwrap();
        let (post, spot) = ship.attach(1, place).unwrap();
        let player = game.players[1].as_mut().unwrap();
        (player.post, player.spot) = (Some(post), Some(spot));
        let at = game.ride().unwrap().out(spot);
        let State::Rolling(id) = game.players[1].unwrap().state else {
            panic!("it is away");
        };
        game.sim.remove(id);
        let id = game.sim.marble(at, GLASS_DENSITY / 30.0);
        game.players[1].as_mut().unwrap().state = State::Rolling(id);
        // Use some of it first.
        let ride = *game.ride().unwrap();
        let ship = game.ship.as_mut().unwrap();
        let helm = ship.helm().unwrap();
        assert_eq!(ship.attach(0, helm).unwrap().0, Post::Helm);
        ship.steer(0, Vec2::from_angle(1.0), &ride);
        (0..600).for_each(|_| _ = ship.step(false));
        ship.let_go(0);
        let low = ship.charge();
        let mut does = REST;
        does[1].go = Vec2::X;
        (0..600).for_each(|_| game.step(&does));
        assert_eq!(game.players[1].unwrap().post, Some(post));
        let high = game.ship.as_ref().unwrap().charge();
        println!("{low} {high}");
        assert!(low < 1.0 && high > low);
    }

    #[test]
    fn bots_sail_by_themselves() {
        let mut game = Game::new();
        (0..MOST).for_each(|_| _ = game.join(true));
        game.roam(Arc::new(Site::shore(5, &[])));
        game.be_patient();
        let start = game.ride().unwrap().place;
        wait(&mut game, 45.0);
        let far = game.ride().unwrap().place.distance(start);
        println!("{far} m, {:?}", game.players[0].unwrap().post);
        assert!(far > 40.0 && all_aboard(&game));
    }

    #[test]
    fn bots_finish_in_the_land() {
        for seed in 0..3 {
            let site = Arc::new(Site::find(seed));
            assert!(race(seed, site.course.clone(), Some(site)) >= 4);
        }
    }

    #[test]
    fn bots_finish_and_all_stay_on_the_screen() {
        let mut game = Game::new();
        (0..MOST).for_each(|_| _ = game.join(true));
        game.start();
        let aspect = 16.0 / 9.0;
        let mut eye = Eye::new(&game, aspect);
        let (mut seen_at_all, mut hidden) = (0, 0);
        for step in 0..180 * 60 {
            game.step(&REST);
            eye.follow(&game, aspect, STEP);
            let matrix = eye.view_projection(aspect);
            for place in game.in_sight() {
                let seen = matrix.project_point3(place - eye.place());
                let inside = seen.x.abs() < 1.0 && seen.y > CARDS - 1.0 && seen.y < 1.0;
                assert!(inside, "{place} is at {seen} in step {step}");
                // Is the track in front of its top?
                let top = place + Vec3::Y * RADIUS;
                let covers = |i: i32| {
                    let p = top.lerp(eye.place(), i as f32 / 200.0);
                    game.course.height(p.x, p.z).is_some_and(|h| h > p.y)
                };
                seen_at_all += 1;
                hidden += (1..200).any(covers) as u32;
            }
            if game.phase == Phase::Over {
                break;
            }
        }
        let deaths: Vec<_> = game.players.iter().flatten().map(|p| p.deaths).collect();
        let count = |what: fn(&What) -> bool| game.events.iter().filter(|e| what(&e.what)).count();
        println!(
            "lands {}, bumps {}, clacks {}, all {}",
            count(|w| matches!(w, What::Lands(_))),
            count(|w| matches!(w, What::Bumps(_))),
            count(|w| matches!(w, What::Clacks(..))),
            game.events.len()
        );
        println!("{:.1} s, deaths {deaths:?}", game.time);
        println!("hidden: {hidden} of {seen_at_all}");
        assert!(
            hidden * 200 < seen_at_all,
            "{hidden} of {seen_at_all} hidden"
        );
        assert_eq!(game.phase, Phase::Over, "at {}", progress(game.middle));
        assert!(game.count(|s| matches!(s, State::Home(_))) >= 4);
        game.start();
        assert_eq!(game.phase, Phase::Waiting);
        assert_eq!(game.rolling().count(), MOST);
    }
}
