//! Someone in a world whom an AI moves: a guest like any other. The host gets only what it presses,
//! so it can do what a player can, and no more. The world goes on while the AI thinks, so `pass`
//! has to be called all the time.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant},
};

use lohko_app::{App, Guest, Id, Line, Point, Session, Talk, Tree, Value, read_link, secret};
use serde_json::{Value as Json, json};

use crate::{
    admin::Site,
    drawer::Drawer,
    drive::{Wheel, through_bend},
    path::{CELL, Ground, Shut, Stop, Three, WIDE, Way, cell},
    sight::{plain, short},
};

const STEP: Duration = Duration::from_micros(16_667);
/// Points of the screen on which menus are laid out.
pub const SCREEN: [f32; 2] = [1280.0, 720.0];
/// Letters in a name, as the chat has them.
const NAME: usize = 30;
/// Letters that can be said at once.
pub const WORDS: usize = 500;
/// What has happened and wasn't told yet. The oldest goes first.
const MOST_EVENTS: usize = 40;
/// Someone who comes nearer than the first has come to it, until they are farther than the second.
const COMES: [f64; 2] = [4.0, 8.0];

/// What one hears who can come nearer at most.
fn no_way(left: f64) -> String {
    format!(
        "No way was found there on foot. {left:.1} m are left. Something may be in the way that you have to go \
         around, or a menu may be open."
    )
}

/// Farther than this in one step, nobody walks.
const LEAP: f64 = 6.0;
/// Places that are looked at for a way, and for one after someone who walks themselves.
const PLACES: usize = 9000;
const PLACES_BEHIND: usize = 1500;
/// So often it can be held up on a way.
const MOST_STUCK: usize = 5;
/// Who leads someone waits when they are so many metres behind, and until they are this near again.
const BEHIND: f64 = 9.0;
const CATCHES_UP: f64 = 4.5;
/// Metres from the middle of a vehicle to what stands beside its way.
const CLEAR: f64 = 2.2;
/// Metres from a place at which a vehicle is there, at least.
const PARKS: f64 = 4.0;
/// Steps after which it is seen whether it moves, and how far it has to have gone.
const LOOKS: u32 = 45;
const MOVES: f64 = 0.3;

/// Where a world is, and as whom one goes there.
pub struct Join {
    pub link: String,
    pub name: String,
    /// What games choose a look by.
    pub card: String,
    /// The address of the chat, if it doesn't follow from the link.
    pub chat: Option<String>,
    /// The host for which it has a key to the chat, and the key.
    pub key: Option<(String, String)>,
    /// The host where it has signed in with an account of its own, and the session there.
    pub session: Option<(String, String)>,
    /// It gets no pictures: drawing takes a graphics card, and much memory.
    pub blind: bool,
}

#[derive(Clone, PartialEq)]
pub enum Goal {
    Place(Three),
    /// From west to east and from north to south, on whatever height the ground is there.
    Spot([f64; 2]),
    /// A person, by number.
    Person(i64),
}

enum Rides {
    Not,
    /// Which way the vehicle looks, in degrees, and whether it is a boat.
    Drives {
        yaw: f64,
        floats: bool,
    },
    /// On another seat than the driver's.
    Along,
}

struct Trip {
    goal: Goal,
    near: f64,
    /// It goes on when it is there, and goes after them.
    follows: bool,
    /// Whom it leads there, by number, and whether it waits for them just now.
    leads: Option<i64>,
    waits: bool,
    stops: VecDeque<Stop>,
    whole: bool,
    /// Where the goal was when the way was made, and steps since then.
    made_for: Three,
    since: u32,
    shut: Shut,
    stuck: usize,
    /// How near it was when a way that isn't whole was made.
    left: f64,
    checked: (u32, Three),
    wheel: Wheel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Went {
    There,
    /// Metres that are left.
    OnTheWay(f64),
    /// For whom it leads, who are so many metres behind.
    Waits(f64),
    Failed(String),
    Nowhere,
}

pub struct Someone {
    pub number: i64,
    pub name: String,
    pub at: Three,
    pub node: Id,
}

pub struct Body {
    session: Session,
    line: Line,
    /// Why the host doesn't let it in.
    refused: Option<String>,
    pad: Option<i64>,
    chat: Option<Talk>,
    /// Its number in the chat, and the names of the others there.
    own_talk: i64,
    talkers: BTreeMap<i64, String>,
    told_player: i64,
    /// The room lets it neither write nor read, as it isn't signed in.
    pub is_quiet: bool,
    pub name: String,
    pub(crate) blind: bool,
    drawer: Option<Drawer>,
    next: Instant,
    /// Where it looks to: degrees around and up.
    gaze: Option<[f64; 2]>,
    /// How fast it turns: 1 is as fast as it can.
    haste: f64,
    trip: Option<Trip>,
    pub went: Went,
    /// Steps until it may jump again, and until it lets go.
    jump: (u32, u32),
    events: VecDeque<String>,
    here: Option<BTreeMap<i64, String>>,
    close: BTreeSet<i64>,
    was: Option<Three>,
    linked: bool,
    pub(crate) site: Site,
}

/// From -180 to 180 degrees.
fn around(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

pub fn text_of(tree: &Tree, id: Id, name: &str) -> Option<String> {
    let text = tree.get(id, name).and_then(Value::text)?;
    // The keys that help stand at the end of long lines.
    let text = short(text.trim(), 200);
    (!text.is_empty()).then_some(text)
}

pub fn person_of(tree: &Tree, id: Id) -> Option<i64> {
    match tree.get(id, "input.person") {
        Some(Value::Int(person)) => Some(*person),
        _ => None,
    }
}

/// Is it there for this person?
pub fn is_for(tree: &Tree, id: Id, person: i64) -> bool {
    let mut up = std::iter::successors(Some(id), |id| tree.up(*id));
    up.all(|id| {
        let others = tree
            .get(id, "node.for")
            .is_some_and(|p| *p != Value::Int(person));
        !others && tree.get(id, "node.shown") != Some(&Value::Flag(false))
    })
}

/// The chat is beside the world on a server with rooms: its address, and the code for it.
fn chat_of(address: &str) -> Option<String> {
    let room = address.strip_prefix("wss://")?.strip_suffix("/socket")?;
    Some(format!("wss://{room}/chat"))
}

/// The session for an address. No other server gets to know it, and nobody on the way.
fn session_for<'a>(address: &str, session: Option<&'a (String, String)>) -> Option<&'a str> {
    let (host, session) = session?;
    let own = address.starts_with(&format!("wss://{host}/"));
    own.then_some(session.as_str())
}

/// What is said first in a chat. No other server gets to know the key, and nobody on the way.
fn hello(name: &str, code: &str, chat: &str, key: Option<&(String, String)>) -> Json {
    let mut first = json!({"hello": name, "code": code});
    if let Some((host, key)) = key
        && chat.starts_with(&format!("wss://{host}/"))
    {
        first["key"] = json!(key);
    }
    first
}

impl Body {
    /// Begins to go to a world. It isn't there yet: see `ready`.
    pub fn join(join: &Join) -> Result<Self, String> {
        let (address, code) = read_link(&join.link)?;
        // Everyone should see that it is an AI, whatever it is called.
        let mark = " (AI)";
        let own: String = plain(join.name.trim());
        let own = own.trim_end_matches(mark).chars();
        let name: String = own.take(NAME - mark.len()).collect::<String>() + mark;
        let mut guest = Guest::new(&code, &name, &secret());
        guest.introduce(&name, &join.card);
        let session = |at: &str| session_for(at, join.session.as_ref());
        if join.session.is_some() && session(&address).is_none() {
            return Err("the session is for another server than the link".into());
        }
        // A world may only let in those with an account, or an AI with a key.
        let pass = session(&address).or_else(|| session_for(&address, join.key.as_ref()));
        let beside = chat_of(&address);
        let chat = join.chat.clone().or_else(|| beside.clone());
        let word = (chat.is_some() && chat == beside).then(secret);
        let line = Line::with_chat(&address, pass, word.clone())?;
        let chat = chat.map(|at| {
            let mut first = hello(&name, &code, &at, join.key.as_ref());
            if let Some(word) = word {
                first["game"] = json!(word);
            }
            Talk::signed(&at, first.to_string(), session(&at))
        });
        let chat = chat.transpose()?;
        Ok(Self {
            session: Session::guest(guest),
            line,
            refused: None,
            pad: None,
            chat,
            own_talk: 0,
            talkers: BTreeMap::new(),
            told_player: 0,
            is_quiet: false,
            name,
            blind: join.blind,
            drawer: None,
            next: Instant::now(),
            gaze: None,
            haste: 1.0,
            trip: None,
            went: Went::Nowhere,
            jump: (0, 0),
            events: VecDeque::new(),
            here: None,
            close: BTreeSet::new(),
            was: None,
            linked: false,
            site: Site::default(),
        })
    }

    /// Lets the time go by that has gone by. Says when it wants to be called again.
    pub fn pass(&mut self) -> Instant {
        let now = Instant::now();
        // After a long picture it doesn't hurry after what it has missed.
        if now.duration_since(self.next) > Duration::from_millis(500) {
            self.next = now;
        }
        while self.next <= now {
            self.next += STEP;
            self.step();
        }
        self.next
    }

    pub fn pass_for(&mut self, time: Duration) {
        let end = Instant::now() + time;
        self.pass_until(end, |_| false);
    }

    /// Until the end, or until something is so. Says if it is.
    pub fn pass_until(&mut self, end: Instant, done: impl Fn(&Self) -> bool) -> bool {
        loop {
            let next = self.pass();
            if done(self) {
                return true;
            }
            let now = Instant::now();
            if now >= end {
                return false;
            }
            std::thread::sleep(next.min(end).saturating_duration_since(now));
        }
    }

    /// Waits until it is in the world. An error is why it can't be.
    pub fn ready(&mut self, most: Duration) -> Result<(), String> {
        let here = |b: &Self| b.refused.is_some() || b.own().is_some();
        self.pass_until(Instant::now() + most, here);
        if let Some(why) = &self.refused {
            return Err(format!("The world doesn't let you in: {why}"));
        }
        if self.own().is_some() {
            return Ok(());
        }
        Err(match (self.line.connected, self.session.app()) {
            (false, _) => "There is no connection to the world. It is tried again all the time.",
            (true, None) => "The world is still coming. Try again in a moment.",
            (true, Some(_)) => {
                "You are connected, but the game has no body for you. It may be full."
            }
        }
        .into())
    }

    fn step(&mut self) {
        if self.refused.is_none()
            && let Err(why) = self.line.tend(&mut self.session)
        {
            self.refused = Some(why);
        }
        if self.pad.is_none() && self.session.app().is_some() {
            self.pad = self.session.sit("gamepad", "AI");
        }
        self.session.step();
        if self.linked != self.line.connected {
            self.linked = self.line.connected;
            if self.was.is_some() {
                let how = if self.linked {
                    "is back"
                } else {
                    "is gone, and is tried again"
                };
                self.happens(format!("The connection to the world {how}."));
            }
        }
        self.hear();
        if self.own().is_some() {
            self.notice();
            self.steer();
        }
    }

    pub fn happens(&mut self, what: String) {
        self.events.push_back(what);
        if self.events.len() > MOST_EVENTS {
            self.events.pop_front();
        }
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn take_events(&mut self) -> Vec<String> {
        self.events.drain(..).collect()
    }

    pub fn app(&self) -> Option<&App> {
        self.session.app()
    }

    pub(crate) fn guest(&mut self) -> &mut Guest {
        self.session.as_guest().expect("it joined as one")
    }

    /// Is there a connection to the world now?
    pub fn is_linked(&self) -> bool {
        self.linked
    }

    pub fn number(&self) -> i64 {
        self.session.someone().unwrap_or(0)
    }

    /// Its own node and where that is.
    pub fn own(&self) -> Option<(Id, Three)> {
        let app = self.session.app()?;
        let own = self.session.someone()?;
        let tree = app.tree();
        let id = tree.ids().find(|id| person_of(&tree, *id) == Some(own))?;
        drop(tree);
        Some((id, app.place(id).at))
    }

    /// Everyone but itself.
    pub fn others(&self) -> Vec<Someone> {
        let Some(app) = self.session.app() else {
            return Vec::new();
        };
        let own = self.number();
        let mut all: Vec<Someone> = Vec::new();
        let tree = app.tree();
        for id in tree.ids() {
            let Some(number) = person_of(&tree, id).filter(|p| *p != own) else {
                continue;
            };
            if all.iter().any(|o| o.number == number) {
                continue;
            }
            let name = text_of(&tree, id, "called").map(|name| plain(&name));
            all.push(Someone {
                number,
                name: name.unwrap_or_else(|| format!("Player {number}")),
                at: app.place(id).at,
                node: id,
            });
        }
        all
    }

    /// Where its eyes are, and to where they look: degrees around and up.
    pub fn eyes(&self) -> Option<(Three, [f64; 2])> {
        let gaze = self.app()?.first_gaze();
        match gaze {
            Some(gaze) => Some((gaze.at, [gaze.yaw.to_degrees(), gaze.pitch.to_degrees()])),
            // A game may have no camera. Then it is where a head would be.
            None => {
                let (_, [x, y, z]) = self.own()?;
                Some(([x, y + 1.6, z], [0.0, 0.0]))
            }
        }
    }

    /// The degrees around and up under which its eyes see a place.
    fn towards(&self, to: Three) -> Option<[f64; 2]> {
        let ([x, y, z], _) = self.eyes()?;
        let [x, y, z] = [to[0] - x, to[1] - y, to[2] - z];
        let up = y.atan2(x.hypot(z)).to_degrees();
        Some([(-x).atan2(-z).to_degrees(), up])
    }

    /// Turns to a place, and says if it looks there now.
    pub fn face(&mut self, to: Three) -> bool {
        // The eyes may move when the head turns, so it is looked at again.
        let end = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < end {
            let Some(goal) = self.towards(to) else {
                return false;
            };
            self.gaze = Some(goal);
            let there = |b: &Self| b.is_turned(goal);
            self.pass_until(Instant::now() + Duration::from_millis(300), there);
            if self.towards(to).is_some_and(|goal| self.is_turned(goal)) {
                self.pass_for(Duration::from_millis(60));
                return true;
            }
        }
        false
    }

    /// Turns by so many degrees to the right and up.
    pub fn turn(&mut self, right: f64, up: f64) {
        let Some((_, [yaw, pitch])) = self.eyes() else {
            return;
        };
        let goal = [around(yaw - right), (pitch + up).clamp(-80.0, 80.0)];
        // Its eyes may see what was some time ago, and then it turns too far. So it lets go, waits
        // until all has come, and turns back more gently.
        for haste in [1.0, 0.4, 0.15] {
            (self.gaze, self.haste) = (Some(goal), haste);
            let end = Instant::now() + Duration::from_secs(3);
            self.pass_until(end, |b| b.is_turned(goal));
            self.rest_eyes();
            self.settle();
            if self.is_turned(goal) {
                break;
            }
        }
        self.haste = 1.0;
    }

    /// Waits until its eyes don't move any more.
    fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            let was = self.eyes().map(|(_, turn)| turn);
            self.pass_for(Duration::from_millis(250));
            if self.eyes().map(|(_, turn)| turn) == was {
                return;
            }
        }
    }

    fn is_turned(&self, [yaw, pitch]: [f64; 2]) -> bool {
        self.eyes().is_some_and(|(_, now)| {
            around(yaw - now[0]).abs() < 1.0 && (pitch - now[1]).abs() < 1.0
        })
    }

    // Moving ------------------------------------------------------------------------------------

    fn feel(&mut self, control: &str, far: f64) {
        if let Some(pad) = self.pad {
            // Nobody presses exactly so far, and the host only hears of what differs.
            self.session.feel(pad, control, (far * 50.0).round() / 50.0);
        }
    }

    /// A stick that has to leave its middle before anything counts.
    fn lean(far: f64) -> f64 {
        if far.abs() < 0.004 {
            return 0.0;
        }
        (0.15 + far.abs().min(1.0) * 0.85) * far.signum()
    }

    pub fn go(&mut self, goal: Goal, near: f64, follows: bool, leads: Option<i64>) {
        // Who says it again on the way goes on, and what held them up still counts.
        let same =
            |trip: &&mut Trip| trip.goal == goal && trip.follows == follows && trip.leads == leads;
        if let Some(trip) = self.trip.as_mut().filter(same) {
            trip.near = near;
            return;
        }
        self.trip = Some(Trip {
            goal,
            near,
            follows,
            leads,
            waits: false,
            stops: VecDeque::new(),
            whole: false,
            made_for: [f64::MAX; 3],
            since: 0,
            shut: Shut::new(),
            stuck: 0,
            left: f64::MAX,
            checked: (0, [f64::MAX; 3]),
            wheel: Wheel::default(),
        });
        self.went = Went::OnTheWay(f64::MAX);
    }

    /// Releasing the controls alone leaves a moving car coasting.
    pub fn park(&mut self) {
        let mut wheel = self.trip.take().map(|t| t.wheel).unwrap_or_default();
        let end = Instant::now() + Duration::from_secs(3);
        while let (Some(gas), Rides::Drives { yaw, .. }) = (wheel.brake(), self.rides()) {
            if Instant::now() >= end {
                break;
            }
            self.pedals([0.0, gas]);
            self.pass_for(STEP);
            let Some((_, at)) = self.own() else { break };
            wheel.feel(at, yaw);
        }
        self.stop();
    }

    pub fn stop(&mut self) {
        self.trip = None;
        self.went = Went::Nowhere;
        self.walk([0.0, 0.0]);
    }

    pub fn is_going(&self) -> bool {
        self.trip.is_some()
    }

    fn walk(&mut self, [x, z]: [f64; 2]) {
        let yaw = self.eyes().map_or(0.0, |(_, [yaw, _])| yaw.to_radians());
        let (s, c) = yaw.sin_cos();
        let (right, ahead) = (x * c - z * s, -x * s - z * c);
        // Each axis alone has to leave its middle.
        self.feel("left-stick-x", Self::lean(right));
        self.feel("left-stick-y", Self::lean(ahead));
    }

    fn steer(&mut self) {
        if self.jump.1 > 0 {
            self.jump.1 -= 1;
            if self.jump.1 == 0 {
                self.session.press("jump", false);
            }
        }
        self.jump.0 = self.jump.0.saturating_sub(1);
        if let Some(trip) = self.trip.take() {
            self.trip = self.travel(trip);
            if self.trip.is_none() {
                self.walk([0.0, 0.0]);
                // Or it goes on turning.
                self.rest_eyes();
            }
        }
        let (Some(goal), Some((_, now))) = (self.gaze, self.eyes()) else {
            return;
        };
        let off = [around(goal[0] - now[0]), goal[1] - now[1]];
        if off.iter().all(|d| d.abs() < 0.6) {
            self.rest_eyes();
            return;
        }
        self.feel("right-stick-x", Self::lean(-off[0] / 25.0 * self.haste));
        self.feel("right-stick-y", Self::lean(off[1] / 20.0 * self.haste));
    }

    fn rest_eyes(&mut self) {
        self.gaze = None;
        self.feel("right-stick-x", 0.0);
        self.feel("right-stick-y", 0.0);
    }

    fn leap(&mut self) {
        if self.jump.0 == 0 {
            self.session.press("jump", true);
            self.jump = (30, 6);
        }
    }

    /// One step of a way. Gives back the trip if it isn't over.
    fn travel(&mut self, mut trip: Trip) -> Option<Trip> {
        let (_, at) = self.own()?;
        let goal = match &trip.goal {
            Goal::Place(place) => *place,
            Goal::Spot([x, z]) => [*x, at[1], *z],
            Goal::Person(number) => match self.others().into_iter().find(|o| o.number == *number) {
                Some(other) => other.at,
                None => {
                    self.went = Went::Failed("They are not here any more.".into());
                    self.happens("Whom you went to is not here any more.".into());
                    return None;
                }
            },
        };
        let flat = |a: Three, b: Three| (a[0] - b[0]).hypot(a[2] - b[2]);
        let left = flat(at, goal);
        if let Some(number) = trip.leads {
            let Some(other) = self.others().into_iter().find(|o| o.number == number) else {
                self.went = Went::Failed("Whom you led is not here any more.".into());
                self.happens("Whom you led is not here any more.".into());
                return None;
            };
            let behind = flat(at, other.at);
            trip.waits = behind > if trip.waits { CATCHES_UP } else { BEHIND };
            if trip.waits {
                self.went = Went::Waits(behind);
                if let Rides::Drives { yaw, .. } = self.rides() {
                    trip.wheel.feel(at, yaw);
                    self.pedals([0.0, trip.wheel.brake().unwrap_or(0.0)]);
                } else {
                    self.walk([0.0, 0.0]);
                }
                let [x, y, z] = other.at;
                self.gaze = self.towards([x, y + 1.5, z]);
                trip.checked = (0, at);
                return Some(trip);
            }
        }
        match self.rides() {
            Rides::Drives { yaw, floats } => return self.drive(trip, at, goal, yaw, floats),
            Rides::Along => {
                let why = "You ride along, and someone else drives. Ask them, or get out first.";
                self.went = Went::Failed(why.into());
                return None;
            }
            Rides::Not => {}
        }
        if left <= trip.near && (at[1] - goal[1]).abs() < 2.0 {
            self.went = Went::There;
            if !trip.follows {
                return None;
            }
            // It stands and looks at them.
            self.walk([0.0, 0.0]);
            self.gaze = self.towards([goal[0], goal[1] + 1.5, goal[2]]);
            trip.stops.clear();
            trip.made_for = [f64::MAX; 3];
            trip.checked = (0, at);
            trip.stuck = 0;
            return Some(trip);
        }
        self.went = Went::OnTheWay(left);
        // Who follows leaves them some room before it begins again.
        if trip.follows
            && trip.stops.is_empty()
            && left < trip.near + 0.8
            && trip.made_for[0] == f64::MAX
        {
            return Some(trip);
        }

        trip.since += 1;
        let moved = flat(goal, trip.made_for) > 1.5;
        if trip.stops.is_empty() || (moved && trip.since > 20) {
            let most = if trip.follows { PLACES_BEHIND } else { PLACES };
            let way = {
                let app = self.session.app()?;
                let ground = Ground::new(app);
                let mut way = ground.way(ground.below(at), goal, trip.near * 0.8, &trip.shut, most);
                // Between leaves, or half in a block, there is no place to step to. A person pushes on, and to the
                // sides, and mostly gets out.
                if way.stops.is_empty() && !way.whole && left > trip.near && trip.stuck < MOST_STUCK
                {
                    let turn = [0.0_f64, 1.0, -1.0, 2.0, 3.1][trip.stuck % 5];
                    let (s, c) = turn.sin_cos();
                    let on = [(goal[0] - at[0]) / left, (goal[2] - at[2]) / left];
                    way.stops.push(Stop {
                        at: [
                            at[0] + on[0] * c - on[1] * s,
                            at[1],
                            at[2] + on[0] * s + on[1] * c,
                        ],
                        jump: trip.stuck > 0,
                    });
                }
                way
            };
            // From a place that is only nearer, it goes on only if that has helped.
            if !way.whole && !moved && left > trip.left - 0.7 {
                trip.stuck += 1;
            }
            if way.stops.is_empty() || trip.stuck > MOST_STUCK {
                let up = goal[1] - at[1];
                let why = if left <= trip.near {
                    // It is under the place or over it, and "0.1 m are left" would say nothing.
                    let side = if up > 0.0 { "below" } else { "above" };
                    format!(
                        "You are at that spot, but {:.1} m {side} the height you asked for, and no way was \
                         found to it on foot. Give `to` as [x, z] if the height doesn't matter.",
                        up.abs()
                    )
                } else {
                    no_way(left)
                };
                if trip.follows {
                    self.happens(format!("You don't follow any more. {why}"));
                }
                self.went = Went::Failed(why);
                return None;
            }
            (trip.whole, trip.stops) = (way.whole, way.stops.into());
            (trip.made_for, trip.since, trip.left) = (goal, 0, left);
        }

        while let Some(stop) = trip.stops.front() {
            let there = flat(at, stop.at) < 0.4 && (at[1] - stop.at[1]).abs() < 0.8;
            // A place farther on may be nearer than the next one.
            let past = trip.stops.get(1).is_some_and(|next| {
                !next.jump && !stop.jump && flat(at, next.at) < flat(stop.at, next.at)
            });
            if !there && !past {
                break;
            }
            trip.stops.pop_front();
        }
        let Some(stop) = trip.stops.front().copied() else {
            // The next step makes a new way, or is there.
            if trip.whole && left < trip.near + 0.6 {
                let far = left.max(0.01);
                self.walk([(goal[0] - at[0]) / far * 0.4, (goal[2] - at[2]) / far * 0.4]);
            }
            return Some(trip);
        };
        let far = flat(at, stop.at).max(0.01);
        let by = [(stop.at[0] - at[0]) / far, (stop.at[2] - at[2]) / far];
        // Slower where the way bends, before a jump and at its end.
        let later = trip
            .stops
            .get(3)
            .or(trip.stops.back())
            .copied()
            .unwrap_or(stop);
        let ahead = flat(at, later.at).max(0.01);
        let on = [(later.at[0] - at[0]) / ahead, (later.at[2] - at[2]) / ahead];
        let bend = (by[0] * on[0] + by[1] * on[1]).clamp(0.35, 1.0);
        let end = (left / 2.0).clamp(0.35, 1.0);
        let speed = if stop.jump { 0.6 } else { bend.min(end) };
        self.walk(by.map(|v| v * speed));
        if stop.jump && far < 1.15 {
            self.leap();
        }
        // It looks where it goes, a little down.
        if self.trip_turns(on, ahead) {
            self.gaze = Some([(-on[0]).atan2(-on[1]).to_degrees(), -6.0]);
        }

        trip.checked.0 += 1;
        if trip.checked.0 >= LOOKS {
            if flat(at, trip.checked.1) < MOVES {
                trip.stuck += 1;
                if trip.stuck == 1 {
                    self.leap();
                } else {
                    // Something that isn't of blocks: a house, a car, a person. It is as wide as
                    // the one who walks into it, at least.
                    for d in [0.5, 0.9] {
                        for side in [-0.5, 0.0, 0.5] {
                            let x = at[0] + by[0] * d - by[1] * side;
                            let z = at[2] + by[1] * d + by[0] * side;
                            trip.shut.insert(cell([x, 0.0, z]));
                        }
                    }
                    trip.stops.clear();
                }
                if trip.stuck > MOST_STUCK {
                    let why = if trip.whole {
                        format!(
                            "Something holds you up, {left:.1} m before it. Look what is there. A menu may \
                             also be open."
                        )
                    } else {
                        // It only tried to come nearer, and what holds it up there isn't why it can't arrive.
                        no_way(left)
                    };
                    if trip.follows {
                        self.happens(format!("You don't follow any more. {why}"));
                    }
                    self.went = Went::Failed(why);
                    return None;
                }
            } else if flat(at, trip.checked.1) > MOVES * 6.0 {
                // It walks well again, so a long way may hold it up more often.
                trip.stuck = trip.stuck.saturating_sub(1);
            }
            trip.checked = (0, at);
        }
        Some(trip)
    }

    /// What it is in, as vehicles of the kit `lohko-rides` tell it. With a rocket pack on, one walks.
    fn rides(&self) -> Rides {
        let Some((app, (own, _))) = self.session.app().zip(self.own()) else {
            return Rides::Not;
        };
        let tree = app.tree();
        let kind = text_of(&tree, own, "ride.kind").unwrap_or_default();
        if kind.is_empty() || kind == "rocket-pack" {
            return Rides::Not;
        }
        let seat = tree.get(own, "ride.seat").and_then(|v| v.number());
        if seat.unwrap_or(0.0) > 0.0 {
            return Rides::Along;
        }
        drop(tree);
        let [x, _, z] = app.place(own).way([0.0, 0.0, -1.0]);
        Rides::Drives {
            yaw: (-x).atan2(-z).to_degrees(),
            floats: kind == "boat",
        }
    }

    /// One step at the wheel. Gives back the trip if it isn't over.
    fn drive(
        &mut self,
        mut trip: Trip,
        at: Three,
        goal: Three,
        yaw: f64,
        floats: bool,
    ) -> Option<Trip> {
        let flat = |a: Three, b: Three| (a[0] - b[0]).hypot(a[2] - b[2]);
        let left = flat(at, goal);
        trip.wheel.feel(at, yaw);
        self.went = Went::OnTheWay(left);
        if left <= trip.near.max(PARKS) && (at[1] - goal[1]).abs() < 4.0 {
            if let Some(gas) = trip.wheel.brake() {
                self.pedals([0.0, gas]);
                return Some(trip);
            }
            self.went = Went::There;
            self.pedals([0.0, 0.0]);
            trip.stops.clear();
            return trip.follows.then_some(trip);
        }

        trip.since += 1;
        if !floats && trip.since % 20 == 1 && self.keeps_clear(&mut trip, at, goal) {
            trip.stops.clear();
        }
        let moved = flat(goal, trip.made_for) > 5.0;
        if trip.stops.is_empty() || (moved && trip.since > 60) {
            let near = trip.near.max(PARKS) * 0.8;
            let way = if floats {
                let stops = vec![Stop {
                    at: goal,
                    jump: false,
                }];
                Way { stops, whole: true }
            } else {
                let app = self.session.app()?;
                let from = Ground::new(app).below(at);
                // It can always get out of where it stands.
                let mut shut = trip.shut.clone();
                shut.retain(|(i, j)| {
                    let place = [f64::from(*i) * CELL, 0.0, f64::from(*j) * CELL];
                    flat(at, place) > 2.2
                });
                let by = |side| Ground::wide(app, side).way(from, goal, near, &shut, PLACES);
                let roomy = by(WIDE[0]);
                let way = if roomy.whole { roomy } else { by(WIDE[1]) };
                // Close beside a tree there is no room for a van, but it stands there already.
                match way.stops.is_empty() && !way.whole {
                    true => Ground::new(app).way(from, goal, near, &shut, PLACES),
                    false => way,
                }
            };
            if !way.whole && !moved && left > trip.left - 2.0 {
                trip.stuck += 1;
            }
            if way.stops.is_empty() || trip.stuck > MOST_STUCK {
                self.went = Went::Failed(format!(
                    "No way was found to drive there. {left:.1} m are left. Try a place on open ground nearer to \
                     you, back up with `move`, or get out and walk."
                ));
                return None;
            }
            (trip.whole, trip.stops) = (way.whole, way.stops.into());
            (trip.made_for, trip.since, trip.left) = (goal, 0, left);
        }

        // What it has passed is over, and it steers for a place some way ahead.
        let nearest = (0..trip.stops.len().min(40))
            .min_by(|a, b| flat(at, trip.stops[*a].at).total_cmp(&flat(at, trip.stops[*b].at)))?;
        trip.stops.drain(..nearest);
        let ahead = 3.5 + trip.wheel.speed.max(0.0) * 0.5;
        let to = trip.stops.iter().find(|s| flat(at, s.at) >= ahead);
        let to = to.or(trip.stops.back())?.at;
        let end = trip.stops.back()?.at;
        if !floats && flat(at, end) < 3.0 || flat(at, trip.stops[0].at) > 8.0 && !floats {
            // At the end of a part of the way, or far beside it: a new one is made in the next step.
            trip.stops.clear();
            return Some(trip);
        }
        // How it goes on from there tells how fast it may come there.
        let beyond = |far: f64| trip.stops.iter().find(|s| flat(at, s.at) >= far);
        let most = match (beyond(ahead + 5.0), beyond(ahead + 10.0)) {
            (Some(b), Some(c)) if !floats => {
                let way = |a: Three, b: Three| [b[0] - a[0], b[2] - a[2]];
                through_bend([way(at, to), way(to, b.at)], ahead + 2.5)
                    .min(through_bend([way(to, b.at), way(b.at, c.at)], 5.0) + 1.5)
            }
            _ => f64::MAX,
        };
        let (pedals, stands) = trip.wheel.press(at, yaw, to, [left, most]);
        self.pedals(pedals);
        if trip.wheel.jams > MOST_STUCK {
            self.went = Went::Failed(format!(
                "Something holds the vehicle up, {left:.1} m before it. Back up with `move`, or get out and look."
            ));
            return None;
        }
        if stands {
            // Whatever it is stands before the front, and not only as wide as the van.
            let (s, c) = yaw.to_radians().sin_cos();
            for d in 0..=4 {
                for a in -3..=3 {
                    let (d, a) = (2.5 + f64::from(d) * 0.5, f64::from(a) * 0.5);
                    let place = [at[0] - s * d + c * a, 0.0, at[2] - c * d - s * a];
                    trip.shut.insert(cell(place));
                }
            }
            trip.stops.clear();
        }
        let far = flat(at, to).max(0.01);
        let on = [(to[0] - at[0]) / far, (to[2] - at[2]) / far];
        if self.trip_turns(on, far) {
            self.gaze = Some([(-on[0]).atan2(-on[1]).to_degrees(), -10.0]);
        }
        // It drives well again, so a long way may hold it up more often.
        if flat(at, trip.checked.1) > 25.0 {
            trip.checked.1 = at;
            trip.wheel.jams = trip.wheel.jams.saturating_sub(1);
        }
        Some(trip)
    }

    /// Closes the places of what stands near a driver's way, such as other vehicles: the ground only knows its blocks.
    /// It is true if the way leads through one of them.
    fn keeps_clear(&self, trip: &mut Trip, at: Three, goal: Three) -> bool {
        let Some((app, (own, _))) = self.session.app().zip(self.own()) else {
            return false;
        };
        let tree = app.tree();
        for (id, [low, high]) in app.solids_near(at, 40.0) {
            let of_own = std::iter::successors(Some(id), |id| tree.up(*id)).any(|id| id == own);
            // What lies on a van goes along, and nothing stops it that it can drive over or under.
            let passes = high[1] < at[1] + 0.3 || low[1] > at[1] + 2.0;
            if of_own || passes || tree.kind(id) == "load" {
                continue;
            }
            let beside = |p: Three| {
                let out = |i: usize| (low[i] - p[i]).max(p[i] - high[i]).max(0.0);
                out(0).hypot(out(2))
            };
            // Not what one drives to. And who is near something already must get away from it.
            let room = CLEAR.min(beside(at) - 0.5);
            if beside(goal) < PARKS || room <= 0.0 {
                continue;
            }
            let [a, b] = [(low, -room), (high, room)].map(|(p, by)| cell(p.map(|v| v + by)));
            for i in a.0..=b.0 {
                for j in a.1..=b.1 {
                    let place = [f64::from(i) * CELL, 0.0, f64::from(j) * CELL];
                    if beside(place) < room {
                        trip.shut.insert((i, j));
                    }
                }
            }
        }
        // Also what was seen long before the way came near it. Where it stands is open to it in any case.
        let mut ahead = trip.stops.iter().take(60).map(|s| s.at);
        ahead.any(|p| (p[0] - at[0]).hypot(p[2] - at[2]) > 3.0 && trip.shut.contains(&cell(p)))
    }

    /// Steering and gas, which count from the vehicle.
    fn pedals(&mut self, [side, gas]: [f64; 2]) {
        self.feel("left-stick-x", Self::lean(side));
        self.feel("left-stick-y", Self::lean(gas));
    }

    fn trip_turns(&self, on: [f64; 2], ahead: f64) -> bool {
        let goal = (-on[0]).atan2(-on[1]).to_degrees();
        let off = self
            .eyes()
            .map_or(0.0, |(_, now)| around(goal - now[0]).abs());
        ahead > 0.8 && off > 8.0
    }

    /// Presses an action of the game and lets it go.
    pub fn press(&mut self, action: &str, time: Duration) {
        self.press_all(&[action], time);
    }

    /// The same for several at once, as one key can be of several actions.
    pub fn press_all(&mut self, actions: &[&str], time: Duration) {
        for action in actions {
            self.session.press(action, true);
        }
        self.pass_for(time);
        for action in actions {
            self.session.press(action, false);
        }
        self.pass_for(Duration::from_millis(80));
    }

    /// Moves by hand, as with the keys: so far ahead and to the right, from -1 to 1, while it holds actions and
    /// turns to a goal. What it holds goes down first and comes up last, as one who pulls at something does it.
    pub fn by_hand(
        &mut self,
        hold: &[String],
        [right, ahead]: [f64; 2],
        turn: Option<[f64; 2]>,
        time: Duration,
    ) {
        self.stop();
        self.rest_eyes();
        let end = Instant::now() + time;
        for action in hold {
            self.session.press(action, true);
        }
        if let (Some([right, up]), Some((_, [yaw, pitch]))) = (turn, self.eyes()) {
            if !hold.is_empty() {
                self.pass_for(Duration::from_millis(150));
            }
            (self.gaze, self.haste) = (
                Some([around(yaw - right), (pitch + up).clamp(-80.0, 80.0)]),
                0.4,
            );
        }
        self.feel("left-stick-x", Self::lean(right));
        self.feel("left-stick-y", Self::lean(ahead));
        self.pass_until(end, |_| false);
        // A turn may take longer than was asked for.
        let late = Instant::now() + Duration::from_secs(4);
        self.pass_until(late, |b| b.gaze.is_none());
        self.rest_eyes();
        self.haste = 1.0;
        self.walk([0.0, 0.0]);
        if turn.is_some() && !hold.is_empty() {
            self.pass_for(Duration::from_millis(150));
        }
        for action in hold {
            self.session.press(action, false);
        }
        // The host answers a little later.
        self.pass_for(Duration::from_millis(300));
    }

    // The screen --------------------------------------------------------------------------------

    /// What can be pressed on its screen, and the middle of it.
    pub fn buttons(&mut self) -> Vec<(String, [f32; 2])> {
        self.session.lay(SCREEN);
        let all = self.session.screen().places();
        let seen = all
            .into_iter()
            .filter(|(_, [_, _, w, h])| *w > 0.0 && *h > 0.0);
        let mut all: Vec<(String, [f32; 2])> = Vec::new();
        for (words, [x, y, w, h]) in seen {
            // Slots can be empty or alike, and each has to have a name of its own.
            let words = Some(plain(&words)).filter(|w| !w.is_empty());
            let words = words.unwrap_or_else(|| "empty".into());
            let mut name = words.clone();
            let mut n = 1;
            while all.iter().any(|(known, _)| *known == name) {
                n += 1;
                name = format!("{words} ({n})");
            }
            all.push((name, [x + w / 2.0, y + h / 2.0]));
        }
        all
    }

    /// Drags a button onto another, such as from one slot to the next.
    pub fn drag(&mut self, from: [f32; 2], onto: [f32; 2]) {
        self.session.point(from, Point::Down, false);
        self.pass_for(Duration::from_millis(50));
        for part in [0.3, 0.7, 1.0] {
            let at = std::array::from_fn(|i| from[i] + (onto[i] - from[i]) * part);
            self.session.point(at, Point::Move, false);
            self.pass_for(Duration::from_millis(30));
        }
        self.session.point(onto, Point::Up, false);
        self.pass_for(Duration::from_millis(400));
    }

    /// Turns the wheel over a place, or anywhere on the screen where that does something.
    pub fn scroll(&mut self, over: Option<[f32; 2]>, by: f32) -> bool {
        let mut places: Vec<[f32; 2]> = match over {
            Some(at) => vec![at],
            None => self.buttons().into_iter().map(|(_, at)| at).collect(),
        };
        places.extend(over.is_none().then_some([SCREEN[0] / 2.0, SCREEN[1] / 2.0]));
        // A panel takes the wheel also where it has nothing to scroll. All its texts are told anyway, so only what
        // can be pressed counts.
        let before = self.session.screen().places();
        let done = places.into_iter().any(|at| {
            self.session.wheel(at, by);
            self.session.lay(SCREEN);
            self.session.screen().places() != before
        });
        self.pass_for(Duration::from_millis(250));
        done
    }

    /// Presses a button, or goes to a field and writes in it.
    pub fn touch(&mut self, at: [f32; 2], write: Option<&str>) {
        self.session.point(at, Point::Down, false);
        self.pass_for(Duration::from_millis(50));
        self.session.point(at, Point::Up, false);
        self.pass_for(Duration::from_millis(150));
        if let Some(text) = write {
            let end = text.chars().count();
            self.session.write(text, end, end);
            self.pass_for(Duration::from_millis(150));
        }
        self.pass_for(Duration::from_millis(250));
    }

    /// What is written on its screen, by the nodes that say it.
    pub fn texts(&self) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let (own, tree) = (self.number(), app.tree());
        let mut all = Vec::new();
        let letter = |text: &String| text.chars().count() == 1;
        for id in tree.ids() {
            // A slot may show a thing as a model, and not in words.
            let text = text_of(&tree, id, "text.text").or_else(|| text_of(&tree, id, "view.model"));
            // Numbers of slots and such tell nothing by themselves.
            let Some(text) = text.filter(|t| !letter(t)) else {
                continue;
            };
            if !is_for(&tree, id, own) {
                continue;
            }
            // But the key that a label belongs to stands beside it.
            let beside = tree.up(id).map_or(&[][..], |up| tree.down(up));
            let key = beside.iter().filter(|other| **other != id);
            let key = key
                .filter_map(|other| text_of(&tree, *other, "text.text"))
                .find(|t| letter(t));
            let text = key.map_or(text.clone(), |key| format!("{key}: {text}"));
            if !all.contains(&text) {
                all.push(text);
            }
        }
        all
    }

    /// Its screen as a picture: rows of red, green and blue, and how large it is.
    pub fn picture(&mut self, large: bool) -> Result<(Vec<u8>, [usize; 2]), String> {
        // Nothing is felt while it draws, and getting ready for the first picture takes seconds.
        // Whoever held a stick would go on.
        self.gaze = None;
        self.feel("right-stick-x", 0.0);
        self.feel("right-stick-y", 0.0);
        self.walk([0.0, 0.0]);
        let _ = self.line.tend(&mut self.session);
        if self.drawer.is_none() {
            let made = Drawer::new().map_err(|e| {
                format!("No pictures can be made on this computer: {e}. Use `around`.")
            })?;
            self.drawer = Some(made);
        }
        let drawer = self.drawer.as_mut().expect("it was made");
        Ok(drawer.screen(&mut self.session, large))
    }

    // Others ------------------------------------------------------------------------------------

    pub fn can_talk(&self) -> bool {
        self.chat.as_ref().is_some_and(|c| c.connected)
    }

    pub fn has_chat(&self) -> bool {
        self.chat.is_some()
    }

    pub fn say(&self, text: &str) -> bool {
        let line = json!({"say": text}).to_string();
        self.chat.as_ref().is_some_and(|c| c.say(line))
    }

    /// Who is in the chat, which may be more than those who are seen.
    pub fn talkers(&self) -> Vec<&str> {
        let all = self.talkers.iter().filter(|(id, _)| **id != self.own_talk);
        all.map(|(_, name)| name.as_str()).collect()
    }

    fn hear(&mut self) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let lines = chat.heard();
        let connected = chat.connected;
        for line in lines {
            if let Ok(what) = serde_json::from_str::<Json>(&line) {
                self.told(&what);
            }
        }
        // The others see by the sign that it is an AI, and which player it is.
        let own = self.number();
        if !connected {
            self.told_player = 0;
        } else if own > 0
            && self.told_player != own
            && let Some(chat) = &self.chat
        {
            let state = json!({"state": {"status": "🤖", "player": own}});
            if chat.say(state.to_string()) {
                self.told_player = own;
            }
        }
    }

    fn told(&mut self, what: &Json) {
        let id = |j: &Json, name: &str| j.get(name).and_then(Json::as_i64);
        let name = |j: &Json| j.get("name").and_then(Json::as_str).map(plain);
        if let Some(own) = id(what, "you") {
            self.own_talk = own;
            self.is_quiet = what.get("quiet") == Some(&Json::Bool(true));
            let people = what.get("people").and_then(Json::as_array);
            let known = |p: &Json| Some((id(p, "id")?, name(p)?));
            self.talkers = people.into_iter().flatten().filter_map(known).collect();
        } else if let Some(person) = what.get("person") {
            if let (Some(id), Some(name)) = (id(person, "id"), name(person)) {
                self.talkers.insert(id, name);
            }
        } else if let Some(left) = id(what, "left") {
            self.talkers.remove(&left);
        }
        let written = what.get("said").map(|said| (said, "writes"));
        // What a microphone hears is told again and again until it is whole.
        let heard = what
            .get("heard")
            .filter(|h| h.get("done") == Some(&Json::Bool(true)));
        let Some((said, how)) = written.or(heard.map(|heard| (heard, "says"))) else {
            return;
        };
        let text = said.get("text").and_then(Json::as_str).unwrap_or("");
        if id(said, "from") == Some(self.own_talk) || text.is_empty() {
            return;
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(2 * WORDS)
            .collect();
        let who = name(said).unwrap_or_default();
        self.happens(format!("{who} {how}: {text:?}"));
    }

    /// Who comes and goes, and what happens to itself.
    fn notice(&mut self) {
        let Some((_, at)) = self.own() else {
            return;
        };
        if let Some(was) = self.was.replace(at) {
            let far = (0..3).map(|i| (at[i] - was[i]).powi(2)).sum::<f64>().sqrt();
            if far > LEAP {
                let [x, y, z] = at.map(|v| v.round());
                self.happens(format!("You were moved, and are at [{x}, {y}, {z}] now."));
            }
        }
        let others = self.others();
        let now: BTreeMap<i64, String> =
            others.iter().map(|o| (o.number, o.name.clone())).collect();
        if let Some(old) = self.here.take() {
            for (number, name) in &now {
                if !old.contains_key(number) {
                    self.happens(format!("{name} has come into the world."));
                }
            }
            for (number, name) in &old {
                if !now.contains_key(number) {
                    self.happens(format!("{name} has left."));
                    self.close.remove(number);
                }
            }
        }
        let goes_to = match self.trip.as_ref().map(|t| &t.goal) {
            Some(Goal::Person(number)) => Some(*number),
            _ => None,
        };
        for other in &others {
            let far = (0..3)
                .map(|i| (other.at[i] - at[i]).powi(2))
                .sum::<f64>()
                .sqrt();
            if far > COMES[1] {
                self.close.remove(&other.number);
            } else if far < COMES[0] && self.close.insert(other.number) {
                // Not when it was itself who came.
                if goes_to != Some(other.number) && self.trip.is_none() {
                    self.happens(format!("{} has come close to you.", other.name));
                }
            }
        }
        self.here = Some(now);
    }

    /// Leaves the world, so that others don't see it stand there.
    pub fn leave(&mut self) {
        self.stop();
        if let Some(pad) = self.pad.take() {
            self.session.rise(pad);
        }
        let end = Instant::now() + Duration::from_millis(200);
        while Instant::now() < end {
            let _ = self.line.tend(&mut self.session);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_server_gets_the_key() {
        let key = ("play.example.org".to_owned(), "secret".to_owned());
        let at = |address| session_for(address, Some(&key));
        assert_eq!(at("wss://play.example.org/rooms/a/socket"), Some("secret"));
        assert_eq!(at("ws://play.example.org/rooms/a/socket"), None);
        assert_eq!(at("wss://play.example.org.evil.net/rooms/a/socket"), None);
        assert_eq!(at("wss://play.example.org:81/rooms/a/socket"), None);
        let told = |chat| {
            hello("Kodama", "code", chat, Some(&key))
                .get("key")
                .cloned()
        };
        assert_eq!(
            told("wss://play.example.org/rooms/a/chat"),
            Some(json!("secret"))
        );
        for other in [
            "ws://play.example.org/chat",
            "wss://play.example.org.evil.net/chat",
            "wss://evil.net/play.example.org/chat",
        ] {
            assert_eq!(told(other), None);
        }
    }
}
