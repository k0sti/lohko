//! What people hold: gamepads, keys, a mouse, touch, and controllers that scripts press. Each step
//! reads them once, before all else, and makes named actions of them.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{App, host::World, package::Action, tree::Id, value::Value};

/// By their places, as makers write different letters on them.
pub const BUTTONS: [&str; 17] = [
    "south",
    "east",
    "west",
    "north",
    "left-bumper",
    "right-bumper",
    "left-trigger",
    "right-trigger",
    "view",
    "menu",
    "left-stick",
    "right-stick",
    "up",
    "down",
    "left",
    "right",
    "home",
];
/// −1 is left and down.
pub const AXES: [&str; 4] = [
    "left-stick-x",
    "left-stick-y",
    "right-stick-x",
    "right-stick-y",
];
/// On the glass, drawn by the host.
pub(crate) const TOUCH: [&str; 4] = ["button", "stick", "stick-x", "stick-y"];
/// On a mouse, as actions name them: `left` is the control `mouse-left`.
pub(crate) const MOUSE: [&str; 7] = [
    "left",
    "right",
    "middle",
    "back",
    "forward",
    "wheel-up",
    "wheel-down",
];
/// How far a mouse has gone, in points: right and up. Each time it is felt, that is more.
pub(crate) const MOTION: [&str; 2] = ["mouse-x", "mouse-y"];
/// Points that a mouse goes at once.
const LEAP: f64 = 10_000.0;
/// Of all people on all machines.
const MOST_DEVICES: usize = 1024;

// The gateway counts sockets. Only the host knows how many seats their pads use.
#[derive(Clone, Copy, Debug)]
struct RoomLimit(usize);

impl RoomLimit {
    fn new(max: i64, manifest: [i64; 2], saved: usize) -> Result<Self, String> {
        if !(1..=64).contains(&max) || max < manifest[0] {
            return Err("--max-people must be 1..64 and meet the app minimum".into());
        }
        let limit = max.min(manifest[1]) as usize;
        if saved > limit {
            return Err("the save has more people than the room allows".into());
        }
        Ok(Self(limit))
    }

    fn admits(self, here: usize, total: usize, returning: bool) -> bool {
        here < 8 && (returning || total < self.0)
    }
}

/// Controls of one device that are pressed at once.
const MOST_HELD: usize = 256;
/// How far a stick lies when nobody touches it.
const DEAD: f64 = 0.15;
/// From here on, an action is pressed, and it is let go below the second.
const PRESSED: [f64; 2] = [0.5, 0.4];
/// What a person presses without a device of their own, by the names of actions.
const SCREEN: &str = "screen";
pub(crate) const VIRTUAL: &str = "virtual";

/// What a script wants of the machine of a person: whose, what, and with what.
pub type Order = (i64, String, Value);
/// How large what it gets with that can be.
pub(crate) const KEPT: usize = 4000;
/// All that it can want.
pub(crate) const ORDERS: [&str; 9] = [
    "copy", "full", "host", "join", "keep", "louder", "quit", "recall", "server",
];

/// By person and name.
type Actions = BTreeMap<i64, BTreeMap<String, (f64, bool)>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Device {
    pub kind: String,
    pub name: String,
    pub person: Option<i64>,
    /// How far what isn't at rest is pressed, −1 to 1.
    pub held: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Input {
    pub devices: BTreeMap<i64, Device>,
    // The operator sets this at host startup. A save cannot set it.
    #[serde(skip)]
    room: Option<RoomLimit>,
    next: i64,
    /// What has been done with them since the last step.
    events: VecDeque<(i64, String, f64)>,
    /// How far each person presses each action, and whether that counts as pressed.
    actions: Actions,
    /// Must actions be looked at again?
    changed: bool,
    /// For the hosts of these people: low and high, 0 to 1, and seconds.
    #[serde(skip)]
    pub rumbles: Vec<(i64, [f64; 2], f64)>,
    /// What the machines of these people should do.
    #[serde(skip)]
    pub orders: Vec<Order>,
}

/// `a` is short for `KeyA`, and `5` for `Digit5`. Others are as browsers name them.
pub(crate) fn key(name: &str) -> String {
    match name.as_bytes() {
        [c] if c.is_ascii_alphabetic() => format!("Key{}", c.to_ascii_uppercase() as char),
        [c] if c.is_ascii_digit() => format!("Digit{name}"),
        _ => name.to_owned(),
    }
}

pub(crate) fn is_key(name: &str) -> bool {
    let fits = name.bytes().all(|c| c.is_ascii_alphanumeric());
    fits && (2..=20).contains(&name.len()) && name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// Is it on a gamepad?
pub(crate) fn on_pad(name: &str) -> bool {
    BUTTONS.contains(&name) || AXES.contains(&name)
}

/// Something on a device of any kind.
pub(crate) fn is_control(name: &str) -> bool {
    let mouse = |name: &str| {
        let own = name.strip_prefix("mouse-");
        own.is_some_and(|own| MOUSE.contains(&own)) || MOTION.contains(&name)
    };
    on_pad(name) || is_key(name) || name == "touch-x" || name == "touch-y" || mouse(name)
}

/// The two gamepads that one keyboard can be, as the left and the right hand reach the keys. An
/// axis has two keys, back and on.
const HALVES: [&[(&str, &[&str])]; 2] = [
    &[
        ("left-stick-x", &["KeyA", "KeyD"]),
        ("left-stick-y", &["KeyS", "KeyW"]),
        ("right-stick-x", &["KeyF", "KeyH"]),
        ("right-stick-y", &["KeyG", "KeyT"]),
        ("south", &["Space"]),
        ("east", &["KeyE"]),
        ("west", &["KeyQ"]),
        ("north", &["KeyR"]),
        ("left-bumper", &["Digit1"]),
        ("right-bumper", &["Digit2"]),
        ("left-trigger", &["KeyZ"]),
        ("right-trigger", &["KeyX"]),
        ("left-stick", &["ShiftLeft"]),
        ("view", &["KeyC"]),
        ("menu", &["KeyV"]),
    ],
    &[
        ("left-stick-x", &["ArrowLeft", "ArrowRight"]),
        ("left-stick-y", &["ArrowDown", "ArrowUp"]),
        ("right-stick-x", &["KeyJ", "KeyL"]),
        ("right-stick-y", &["KeyK", "KeyI"]),
        ("south", &["Enter"]),
        ("east", &["Backspace"]),
        ("west", &["KeyM"]),
        ("north", &["KeyN"]),
        ("left-bumper", &["KeyU"]),
        ("right-bumper", &["KeyO"]),
        ("left-trigger", &["Comma"]),
        ("right-trigger", &["Period"]),
        ("left-stick", &["ShiftRight"]),
        ("view", &["Digit0"]),
        ("menu", &["KeyP"]),
    ],
];

/// What a key does on a keyboard that is two gamepads: on which of them, on which control, and its
/// keys. Nothing if it stays a key.
pub(crate) fn half(key: &str) -> Option<(usize, &'static str, &'static [&'static str])> {
    let own = |(i, all): (usize, &&'static [(&'static str, &'static [&'static str])])| {
        let (control, keys) = all.iter().find(|(_, keys)| keys.contains(&key))?;
        Some((i, *control, *keys))
    };
    HALVES.iter().enumerate().find_map(own)
}

impl Device {
    fn at(&self, control: &str) -> f64 {
        self.held.get(control).copied().unwrap_or(0.0)
    }

    /// How far an action is pressed on it.
    fn does(&self, action: &Action) -> f64 {
        if self.kind == SCREEN {
            return self.at(&action.name);
        }
        let pad = action.pad.as_ref().map_or(0.0, |name| {
            let at = self.at(name);
            if AXES.contains(&name.as_str()) {
                (at.abs() - DEAD).max(0.0) / (1.0 - DEAD) * at.signum()
            } else {
                at
            }
        });
        let keys = match action.keys.as_slice() {
            [back, on] if action.axis => self.at(on) - self.at(back),
            keys => keys.iter().map(|k| self.at(k)).fold(0.0, f64::max),
        };
        let touch = match action.touch.as_deref() {
            Some("stick" | "stick-x") => self.at("touch-x"),
            Some("stick-y") => self.at("touch-y"),
            _ => 0.0,
        };
        let mouse = action.mouse.as_ref();
        let mouse = mouse.map_or(0.0, |name| self.at(&format!("mouse-{name}")));
        [pad, keys, touch, mouse].into_iter().fold(0.0, further)
    }
}

/// The one that is farther from rest.
fn further(a: f64, b: f64) -> f64 {
    if b.abs() > a.abs() { b } else { a }
}

/// Keeps what is farther. Has anything changed?
fn gather(to: &mut Actions, from: &Actions) -> bool {
    let mut changed = false;
    for (person, own) in from {
        for (name, (far, _)) in own {
            let all = to.entry(*person).or_default();
            let (old, _) = all.entry(name.clone()).or_default();
            let new = further(*old, *far);
            changed |= new != *old;
            *old = new;
        }
    }
    changed
}

impl Input {
    fn device_limit(&self) -> usize {
        // Allow keys, touch, a pad and a screen per person in a full room.
        self.room
            .map_or(MOST_DEVICES, |r| MOST_DEVICES.max(4 * r.0))
    }

    pub fn add(&mut self, kind: &str, name: &str, person: Option<i64>) -> Result<i64, String> {
        let limit = self.device_limit();
        if self.devices.len() >= limit {
            return Err(format!("there can be {limit} devices"));
        }
        self.next += 1;
        let device = Device {
            kind: kind.into(),
            name: name.into(),
            person,
            held: BTreeMap::new(),
        };
        self.devices.insert(self.next, device);
        Ok(self.next)
    }

    pub fn remove(&mut self, id: i64) -> bool {
        self.events.retain(|(of, ..)| *of != id);
        self.changed = true;
        self.devices.remove(&id).is_some()
    }

    pub fn give(&mut self, id: i64, person: Option<i64>) -> Result<(), String> {
        let device = self.devices.get_mut(&id).ok_or("the device is gone")?;
        device.person = person;
        self.changed = true;
        Ok(())
    }

    /// Something is pressed so far from now on.
    pub fn feel(&mut self, id: i64, control: &str, far: f64) {
        if self.devices.contains_key(&id) && far.is_finite() && self.events.len() < 10_000 {
            let far = if MOTION.contains(&control) {
                far.clamp(-LEAP, LEAP)
            } else {
                far.clamp(-1.0, 1.0)
            };
            self.events.push_back((id, control.to_owned(), far));
        }
    }

    pub fn awake(&self) -> bool {
        self.changed || !self.events.is_empty()
    }

    /// Reads all devices. Gives who has pressed an action or let it go, in that order. What is
    /// pressed and let go at once is told too, and counts as pressed until the next step.
    pub fn step(&mut self, all: &[Action]) -> Vec<(i64, String, bool)> {
        let mut told = Vec::new();
        let mut most = Actions::new();
        for (id, control, far) in std::mem::take(&mut self.events) {
            let Some(device) = self.devices.get_mut(&id) else {
                continue;
            };
            if MOTION.contains(&control.as_str()) {
                *device.held.entry(control).or_default() += far;
                continue;
            }
            let flips = (device.at(&control).abs() >= PRESSED[0]) != (far.abs() >= PRESSED[0]);
            if far == 0.0 {
                device.held.remove(&control);
            } else if device.held.len() < MOST_HELD || device.held.contains_key(&control) {
                device.held.insert(control, far);
            }
            self.changed = true;
            if flips {
                self.look(all, &mut told);
                gather(&mut most, &self.actions);
            }
        }
        if self.changed {
            self.look(all, &mut told);
        }
        self.changed = gather(&mut self.actions, &most);
        self.devices
            .retain(|_, d| d.kind != SCREEN || !d.held.is_empty());
        told
    }

    /// Works out the actions anew.
    fn look(&mut self, all: &[Action], told: &mut Vec<(i64, String, bool)>) {
        let mut now = Actions::new();
        for device in self.devices.values() {
            let Some(person) = device.person else {
                continue;
            };
            let own = now.entry(person).or_default();
            let mut add = |name: &str, far: f64| {
                if far != 0.0 {
                    let (sum, _) = own.entry(name.to_owned()).or_default();
                    *sum = further(*sum, far);
                }
            };
            if device.kind == SCREEN {
                device.held.iter().for_each(|(name, far)| add(name, *far));
            } else {
                all.iter().for_each(|a| add(&a.name, device.does(a)));
            }
        }
        for (person, own) in &self.actions {
            for (name, (_, down)) in own {
                let new = now.entry(*person).or_default().entry(name.clone());
                new.or_default().1 = *down;
            }
        }
        for (person, own) in &mut now {
            for (name, (far, down)) in own.iter_mut() {
                let new = far.abs() >= PRESSED[*down as usize];
                if new != *down {
                    told.push((*person, name.clone(), new));
                    *down = new;
                }
            }
            own.retain(|_, (far, _)| *far != 0.0);
        }
        now.retain(|_, own| !own.is_empty());
        self.actions = now;
        self.changed = false;
    }

    pub fn action(&self, person: i64, name: &str) -> f64 {
        let own = self.actions.get(&person).and_then(|own| own.get(name));
        own.map_or(0.0, |(far, _)| *far)
    }

    /// How far the mouse of a person has gone since it came, right and up. None without a mouse.
    pub fn mouse(&self, person: i64) -> Option<[f64; 2]> {
        let own = |d: &&Device| d.kind == "mouse" && d.person == Some(person);
        let mouse = self.devices.values().find(own)?;
        Some(MOTION.map(|name| mouse.at(name)))
    }

    /// In a save, only what scripts press is there still. All else was let go.
    pub fn opened(&mut self) {
        let real = self.devices.extract_if(.., |_, d| d.kind != VIRTUAL);
        self.changed |= real.count() > 0;
        let there = |id: &i64| self.devices.contains_key(id);
        self.events.retain(|(id, ..)| there(id));
    }

    pub(crate) fn screen(&mut self, person: i64) -> Option<i64> {
        let own = |d: &Device| d.kind == SCREEN && d.person == Some(person);
        let found = self.devices.iter().find(|(_, d)| own(d)).map(|(id, _)| *id);
        found.or_else(|| self.add(SCREEN, SCREEN, Some(person)).ok())
    }

    /// Those that scripts see.
    pub fn seen(&self) -> impl Iterator<Item = (i64, &Device)> {
        let all = self.devices.iter().map(|(id, d)| (*id, d));
        all.filter(|(_, d)| d.kind != SCREEN)
    }
}

impl App {
    /// Set at startup before accepting connections. Away seats count until they expire.
    pub fn limit_room(&mut self, max: i64) -> Result<(), String> {
        let room = RoomLimit::new(
            max,
            self.package().manifest.people,
            self.world().people.len(),
        )?;
        self.world_mut().input.room = Some(room);
        Ok(())
    }

    /// Who has a place now, as JSON. Whoever is away for a moment still has theirs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn roster(&self) -> serde_json::Value {
        let world = self.world();
        let mut places = BTreeMap::new();
        for &node in world.tree.with("input.person") {
            if let Some(Value::Int(id)) = world.tree.get(node, "input.person") {
                places
                    .entry(*id)
                    .or_insert_with(|| world.frame(node).at.map(|x| x.round() as i32));
            }
        }
        let mut all = Vec::new();
        for (id, p) in &world.people {
            let mut player =
                serde_json::json!({"id": id, "name": p.name, "away": p.away.is_some()});
            if let Some(at) = places.get(id) {
                player["at"] = serde_json::json!(at);
                player["link"] = serde_json::json!(p.link);
            }
            all.push(player);
        }
        serde_json::json!({ "players": all })
    }

    /// A device was plugged in: a `gamepad`, `keys`, `mouse` or `touch`. Gives its number.
    pub fn plug(&mut self, kind: &str, name: &str, person: Option<i64>) -> Option<i64> {
        let id = self.world_mut().input.add(kind, name, person).ok()?;
        self.tell_device(id, true);
        Some(id)
    }

    pub fn unplug(&mut self, device: i64) {
        if self.world_mut().input.remove(device) {
            self.tell_device(device, false);
        }
    }

    fn tell_device(&mut self, id: i64, came: bool) {
        let root = self.tree().root().expect("an app has a root");
        let with = [("device".into(), id.into()), ("came".into(), came.into())];
        self.post(root, "device", with);
    }

    /// How far something on a device is pressed from now on, −1 to 1. Keys are named as browsers
    /// do, by their place: `KeyW`. A stick on the glass is `touch-x` and `touch-y`. A mouse has
    /// `mouse-left` and so on, and `mouse-x` and `mouse-y` are how many points it goes on.
    pub fn feel(&mut self, device: i64, control: &str, far: f64) {
        self.world_mut().input.feel(device, control, far);
    }

    /// A person presses an action or lets it go, by whatever the host shows for it.
    pub fn press(&mut self, person: i64, action: &str, down: bool) {
        self.lean(person, action, down as u8 as f64);
    }

    /// As `press`, for an axis: how far, from -1 to 1.
    pub fn lean(&mut self, person: i64, action: &str, far: f64) {
        let input = &mut self.world_mut().input;
        if let Some(id) = input.screen(person) {
            input.feel(id, action, far);
        }
    }

    /// What gamepads should do: whose, how strongly the slow and the fast motor, and for how long.
    pub fn take_rumbles(&mut self) -> Vec<(i64, [f64; 2], f64)> {
        std::mem::take(&mut self.world_mut().input.rumbles)
    }

    /// The machine of a person tells their nodes something, as `on_machine`.
    pub(crate) fn machine_says(&mut self, person: i64, what: &str, value: Value) {
        let to: Vec<Id> = {
            let tree = self.tree();
            let own = |id: &Id| tree.get(*id, "input.person") == Some(&Value::Int(person));
            tree.ids().filter(own).collect()
        };
        for id in to {
            let with = [
                ("about".into(), what.into()),
                ("value".into(), value.clone()),
            ];
            self.post(id, "machine", with);
        }
    }

    pub fn person_of(&self, device: i64) -> Option<i64> {
        self.world().input.devices.get(&device)?.person
    }
}

/// Steps until one who has lost the connection counts as gone.
const PATIENCE: u64 = 600;

/// Someone who uses the app.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Person {
    pub name: String,
    /// What they say of themselves, such as how they want to look. Only the app knows what it means.
    #[serde(default)]
    pub card: String,
    /// Has the server through which they came never seen them sign in?
    #[serde(default)]
    pub visitor: bool,
    /// Is this world theirs to look after? It is of whoever sits at the machine that runs it, and of
    /// those whom the server that brings them says it of.
    #[serde(default)]
    pub admin: bool,
    /// The same for all who are at one machine. 0 is the one that runs the app.
    key: u64,
    /// The room server's name for this connection. It lasts only until they leave.
    #[serde(skip)]
    link: String,
    /// Since which step they are away, if they are.
    pub away: Option<u64>,
}

impl Person {
    /// Is it someone at the machine that runs the app?
    pub fn at_host(&self) -> bool {
        self.key == 0
    }
}

impl World {
    /// Those who were away for too long.
    pub fn lost(&mut self) -> Vec<(i64, String)> {
        let now = self.now;
        let over = |p: &mut Person| p.away.is_some_and(|since| now > since + PATIENCE);
        let gone = self.people.extract_if(.., |_, p| over(p));
        gone.map(|(person, p)| (person, p.name)).collect()
    }
}

impl App {
    fn tell_person(&mut self, what: &str, person: i64, about: &Person) {
        let root = self.tree().root().expect("an app has a root");
        let with = [
            ("person".into(), person.into()),
            ("name".into(), about.name.as_str().into()),
            ("card".into(), about.card.as_str().into()),
            ("visitor".into(), about.visitor.into()),
            ("admin".into(), about.admin.into()),
        ];
        self.post(root, what, with);
    }

    pub fn join(&mut self, person: i64) {
        self.join_as(person, Person::default());
    }

    pub(crate) fn join_as(&mut self, person: i64, new: Person) {
        self.tell_person("join", person, &new);
        self.world_mut().people.insert(person, new);
    }

    pub fn leave(&mut self, person: i64) {
        let gone = self.world_mut().people.remove(&person);
        self.tell_person("leave", person, &gone.unwrap_or_default());
    }

    /// After opening a save: those who were there then have to come back, or they leave.
    pub fn nobody_here(&mut self) {
        let world = &mut *self.world_mut();
        for person in world.people.values_mut() {
            person.away.get_or_insert(world.now);
        }
    }
}

/// Who plays with what on one machine. The first person has the keys, the mouse and the first
/// gamepad, and each further gamepad brings one more, as many as the app takes.
#[derive(Default)]
pub struct Seats {
    here: Vec<(i64, Vec<i64>)>,
    /// What is known of whoever sits there.
    about: Person,
}

impl Seats {
    /// Of another machine.
    pub(crate) fn far(
        key: u64,
        link: String,
        name: &str,
        card: &str,
        [visitor, admin]: [bool; 2],
    ) -> Self {
        let about = Person {
            name: name.into(),
            card: card.into(),
            visitor,
            admin,
            key,
            link,
            away: None,
        };
        Self {
            here: Vec::new(),
            about,
        }
    }

    /// The person at this machine says who they are, before they sit down.
    pub(crate) fn introduce(&mut self, name: &str, card: &str) {
        (self.about.name, self.about.card) = (name.into(), card.into());
    }

    /// They are called something else now, or say something else of themselves, while they are here.
    pub(crate) fn change(&mut self, app: &mut App, name: &str, card: &str) {
        self.introduce(name, card);
        for (n, (person, _)) in self.here.iter().enumerate() {
            let changed = {
                let world = &mut *app.world_mut();
                let Some(about) = world.people.get_mut(person) else {
                    continue;
                };
                let old = about.clone();
                about.name = name.into();
                // As in `enter`: only the first one has the card.
                if n == 0 {
                    about.card = card.into();
                }
                (*about != old).then(|| about.clone())
            };
            if let Some(about) = changed {
                app.tell_person("changed", *person, &about);
            }
        }
    }

    pub(crate) fn key(&self) -> u64 {
        self.about.key
    }

    pub fn people(&self) -> impl Iterator<Item = i64> {
        self.here.iter().map(|(person, _)| *person)
    }

    pub(crate) fn person_with(&self, device: i64) -> Option<i64> {
        let own = self.here.iter().find(|(_, all)| all.contains(&device))?;
        Some(own.0)
    }

    /// Lets one more person of this machine in: one who was away, or a new one. False if there is
    /// no room.
    pub(crate) fn enter(&mut self, app: &mut App) -> bool {
        let most = app.package().manifest.people[1];
        let key = self.about.key;
        // Further ones at the same machine only have its name in common.
        let first = self.here.is_empty();
        let about = Person {
            card: if first {
                self.about.card.clone()
            } else {
                String::new()
            },
            admin: key == 0 || self.about.admin,
            ..self.about.clone()
        };
        let silent = Person {
            admin: true,
            ..Person::default()
        };
        let mut changed = false;
        let known = {
            let world = &mut *app.world_mut();
            let room = world.input.room;
            let people = &mut world.people;
            let total = people.len();
            let mut all = people.iter_mut();
            let here: Vec<i64> = self.people().collect();
            let own = |id: &i64| key == 0 && !here.contains(id);
            let back = all.find(|(id, p)| p.key == key && (p.away.is_some() || own(id)));
            if room.is_some_and(|r| !r.admits(here.len(), total, back.is_some())) {
                return false;
            }
            back.map(|(id, p)| {
                p.away = None;
                // Without a word from them, what a save knows of them stays.
                if first && (key != 0 || about != silent) {
                    let is = |p: &Person| (p.name.clone(), p.card.clone(), p.visitor, p.admin);
                    changed = is(p) != is(&about);
                    *p = about.clone();
                } else {
                    // But not who looks after the app: that is for this time.
                    changed = p.admin != about.admin;
                    p.admin = about.admin;
                    p.link.clone_from(&about.link);
                }
                (*id, p.clone())
            })
        };
        let free = |app: &App| (1..=most).find(|p| !app.world().people.contains_key(p));
        let Some(person) = known.as_ref().map(|k| k.0).or_else(|| free(app)) else {
            return false;
        };
        match known {
            None => app.join_as(person, about),
            Some((_, about)) if changed => app.tell_person("changed", person, &about),
            Some(_) => {}
        }
        self.here.push((person, Vec::new()));
        self.tell(app);
        true
    }

    /// On the machine that runs the app, what is only for others is not shown.
    fn tell(&self, app: &mut App) {
        if self.about.key == 0 {
            app.here = Some(self.people().collect());
        }
    }

    pub fn sit(&mut self, app: &mut App, kind: &str, name: &str) -> Option<i64> {
        // Avoid joining a new player if the device would fail to plug.
        {
            let input = &app.world().input;
            if input.devices.len() >= input.device_limit() {
                return None;
            }
        }
        if self.here.is_empty() && !self.enter(app) {
            return None;
        }
        let first = self.here[0].0;
        let person = if kind != "gamepad" || self.pads(app, first) == 0 || !self.enter(app) {
            first
        } else {
            self.here.last()?.0
        };
        let id = app.plug(kind, name, Some(person))?;
        let own = self.here.iter_mut().find(|(p, _)| *p == person)?;
        own.1.push(id);
        Some(id)
    }

    fn pads(&self, app: &App, person: i64) -> usize {
        let world = app.world();
        let own = self.here.iter().filter(|(p, _)| *p == person);
        let own = own.flat_map(|(_, all)| all);
        let devices = &world.input.devices;
        let pad = |id: &&i64| devices.get(id).is_some_and(|d| d.kind == "gamepad");
        own.filter(pad).count()
    }

    /// The first person stays, also without a device.
    pub fn rise(&mut self, app: &mut App, device: i64) {
        app.unplug(device);
        for (_, own) in &mut self.here {
            own.retain(|d| *d != device);
        }
        let first = self.here.first().map(|(person, _)| *person);
        self.here.retain(|(person, own)| {
            let stays = Some(*person) == first || !own.is_empty();
            if !stays {
                app.leave(*person);
            }
            stays
        });
        self.tell(app);
    }

    /// The machine is no longer heard. What its people held is let go, and they may come back.
    pub(crate) fn lose(self, app: &mut App) {
        for (person, devices) in self.here {
            devices.into_iter().for_each(|id| app.unplug(id));
            let world = &mut *app.world_mut();
            if let Some(person) = world.people.get_mut(&person) {
                person.away = Some(world.now);
                person.link.clear();
            }
            let held = |d: &Device| d.kind == SCREEN && d.person == Some(person);
            let screens = world.input.devices.iter().filter(|(_, d)| held(d));
            let screens: Vec<i64> = screens.map(|(id, _)| *id).collect();
            screens
                .into_iter()
                .for_each(|id| _ = world.input.remove(id));
        }
    }
}

/// Whose actions a node gets: those of the person at it, or at the nearest above it.
pub(crate) fn person(tree: &crate::Tree, id: Id) -> Option<i64> {
    std::iter::successors(Some(id), |id| tree.up(*id)).find_map(|id| {
        match tree.get(id, "input.person") {
            Some(Value::Int(person)) => Some(*person),
            _ => None,
        }
    })
}

#[cfg(test)]
mod room_tests {
    use super::RoomLimit;

    #[test]
    fn rejects_invalid_limits_and_overfull_saves() {
        for max in [-1, 0, 1, 65] {
            assert!(RoomLimit::new(max, [2, 128], 0).is_err());
        }
        assert!(RoomLimit::new(8, [1, 64], 9).is_err());
        assert!(RoomLimit::new(64, [1, 4], 5).is_err());
    }

    #[test]
    fn respects_manifest_and_operator_on_new_joins_and_reconnect() {
        for (request, manifest, limit) in [(64, 128, 64), (64, 4, 4), (12, 64, 12)] {
            let room = RoomLimit::new(request, [1, manifest], limit).unwrap();
            assert!(room.admits(0, limit - 1, false));
            assert!(!room.admits(0, limit, false));
            assert!(room.admits(0, limit, true));
        }
        let room = RoomLimit::new(64, [1, 64], 0).unwrap();
        for socket in 0..8 {
            for pad in 0..8 {
                assert!(room.admits(pad, socket * 8 + pad, false));
            }
            assert!(!room.admits(8, socket * 8 + 8, false));
            assert!(!room.admits(8, socket * 8 + 8, true));
        }
        assert!(!room.admits(0, 64, false));
    }
}
