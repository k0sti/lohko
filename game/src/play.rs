//! The rules. Marbles race down the course. Who falls, melts or stays behind the others
//! comes back in the middle of them.

use std::sync::Arc;

use glam::{Vec2, Vec3};

use crate::{
    course::{Course, GATE, Kind, progress},
    place::Site,
    sim::{Id, Marble, RADIUS, STEP, Sim},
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
const GLASS_DENSITY: f32 = 1000.0;
const STEEL_DENSITY: f32 = 2200.0;

/// What a player asks for in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Control {
    /// Right and ahead, no longer than 1.
    pub go: Vec2,
    /// These are true only when the button goes down.
    pub hop: bool,
    pub dash: bool,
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
    land: Option<Arc<Site>>,
    /// If the marbles may go everywhere, all of the land is solid.
    soil: Option<Soil>,
    triangles: Vec<[[f32; 3]; 3]>,
    sim: Sim,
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
            middle: course.at(GATE / 2.0, 0.0),
            course,
            land,
            soil: None,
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
        self.restart();
    }

    /// The same players in the land around a course, free to go where they like.
    pub fn roam(&mut self, site: Arc<Site>) {
        self.course = site.course.clone();
        self.triangles.clear();
        self.sim = Sim::new(&[]);
        self.ready = false;
        self.soil = Some(Soil::new(site.clone()));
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
        for player in self.players.iter_mut().flatten() {
            player.deaths = 0;
            player.tired = 0.0;
            player.state = State::Away(0.0);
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
        self.players[i] = Some(Player {
            bot,
            state: State::Away(0.0),
            deaths: 0,
            wins: 0,
            tired: 0.0,
            falls: false,
        });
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
        self.tell(What::Leaves, self.middle, Some(i));
    }

    fn tell(&mut self, what: What, place: Vec3, player: Option<usize>) {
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

    fn rolling(&self) -> impl Iterator<Item = (usize, &Marble)> {
        (0..MOST).filter_map(|i| Some((i, self.marble(i)?)))
    }

    /// What must be on the screen. Marbles that fall below the track are lost already.
    pub fn in_sight(&self) -> Vec<Vec3> {
        self.rolling()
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

    /// Put a player's marble in the middle of the others.
    fn enter(&mut self, i: usize) {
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
            }
        }
        steps > 0
    }

    /// One step of the simulation.
    pub fn step(&mut self, controls: &[Control; MOST]) {
        let mut pushes = Vec::new();
        let mut events = Vec::new();
        for i in 0..MOST {
            let Some(mut player) = self.players[i] else {
                continue;
            };
            player.tired = (player.tired - STEP).max(0.0);
            if let (State::Rolling(id), Some(marble)) = (player.state, self.marble(i)) {
                let control = match player.bot {
                    true if self.roams() => self.wander(i, marble),
                    true => self.steer(i, marble),
                    false => controls[i],
                };
                let (push, does) = self.push(marble, control, &mut player.tired);
                pushes.push((id, push));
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
        if self.roams() {
            for (id, push) in &mut pushes {
                if let Some(marble) = self.sim.get(*id) {
                    let back = (self.middle - marble.place) * Vec3::new(1.0, 0.0, 1.0);
                    let over = ((back.length() - ROAM) / 15.0).clamp(0.0, 1.5);
                    *push += back.normalize_or_zero() * over * PUSH;
                }
            }
            let marbles: Vec<(Id, Vec3, Vec3)> = pushes
                .iter()
                .filter_map(|(id, _)| self.sim.get(*id).map(|m| (*id, m.place, m.speed)))
                .collect();
            if let Some(soil) = &mut self.soil {
                soil.tend(&mut self.sim, &marbles);
            }
        }
        pushes.extend(self.steel.iter().filter_map(|s| self.hunt(s)));
        self.sim.step(&pushes);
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

    /// The push for a marble, and what its player did for it.
    fn push(
        &self,
        marble: &Marble,
        control: Control,
        tired: &mut f32,
    ) -> (Vec3, [Option<What>; 2]) {
        let go = control.go.clamp_length_max(1.0);
        let ahead = Vec3::new(go.x, 0.0, -go.y);
        let level = Vec3::new(marble.speed.x, 0.0, marble.speed.z);
        let ice = self
            .course
            .tile(marble.place.x, marble.place.z)
            .is_some_and(|t| t.kind == Kind::Ice);
        let mut push = match (marble.stands, ice) {
            (true, false) => ahead * PUSH - level * DRAG,
            (true, true) => (ahead * PUSH - level * DRAG) * ICE,
            (false, _) => ahead * PUSH * AIR,
        };
        let mut does = [None; 2];
        if control.hop && marble.stands {
            does[0] = Some(What::Hops);
            let hop = if self.roams() { LEAP } else { HOP };
            push.y += (hop - marble.speed.y.max(0.0)) / STEP;
        }
        if control.dash && *tired == 0.0 {
            let way = if go.length() > 0.2 { ahead } else { level };
            push += way.normalize_or(Vec3::NEG_Z) * DASH / STEP;
            *tired = DASH_PAUSE;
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
            dash: false,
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
            dash: false,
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
