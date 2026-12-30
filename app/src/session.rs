//! An app as the machine of a person has it: alone, as the host of others, or as a guest. A window
//! and a page treat all three alike.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Act, Answer, App, Clip, Files, Guest, Host, How, Id, Key, Look, Order, Picture, Point, Seats,
    Value, Wish,
    input::{self, half},
    screen::{Panel, Screen},
    smooth::{Measures, Tuning},
    talk::step_of,
};

const STEP: f64 = 1.0 / 60.0;
/// So many steps after someone has pressed something, an app may still do what only they can want.
const RECENT: u32 = 300;

enum Role {
    Alone,
    Host(Box<Host>),
}

pub struct Session {
    side: Side,
    screen: Screen,
    /// What is held on each device, as the app knows it.
    felt: BTreeMap<i64, (String, BTreeMap<String, f64>)>,
    /// The camera through which the world is pressed now.
    held: Option<Id>,
    errands: Vec<Errand>,
    /// The two gamepads that the keyboard is, if it is. One for whom there is no room has none.
    halves: Option<[Option<i64>; 2]>,
    /// Does the app want the mouse for itself?
    grabs: bool,
    /// Steps since someone here pressed something.
    calm: u32,
    /// Who here speaks how loud, as the app knows it.
    loud: Option<(i64, f64)>,
}

/// What an app wants of the machine that it is on. Each with a number needs an answer.
#[derive(Clone, Debug)]
pub enum Errand {
    /// With files, speech or a language model. For `answer`.
    Wish(u64, Wish),
    /// Turn the microphone on, until this person has said something. For `listened`.
    Listen(u64, i64),
    /// Write down what is said in this WAV file. For `answer`.
    Transcribe(u64, Vec<u8>),
    /// A guest wants to go to the room where voices are. For `Host::room`.
    Enter(u32, i64),
    /// This guest can go to that room.
    Room { address: String, token: String },
    /// The host is gone: leave the room, and turn off what listens. Ask for a room again later.
    Leave,
}

enum Side {
    Own(Box<App>, Seats, Role),
    Guest(Box<Guest>),
}

/// What a machine tells of itself, when a script asks with `machine.recall`.
#[derive(Clone, Debug, Default)]
pub struct Here {
    /// What was last kept for this app.
    pub kept: Option<Value>,
    /// What it can do of `copy`, `full`, `host`, `join` and `quit`. With `rooms`, `host` opens the
    /// app through a server, so that others can come in over the internet. With `server`, scripts
    /// can use `machine.server`: signing in, and rooms of one's own.
    pub can: Vec<&'static str>,
    pub full: bool,
    /// For others to come in, if it is open to them.
    pub invitation: Option<String>,
}

/// How it is looked at.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    /// In pixels.
    pub size: (i32, i32),
    /// Pixels in a point.
    pub sharp: f32,
    pub look: Look,
    /// As `Session::between` gives it.
    pub between: f64,
    pub seconds: f32,
}

impl Session {
    fn of(side: Side) -> Self {
        Self {
            side,
            screen: Screen::default(),
            felt: BTreeMap::new(),
            held: None,
            errands: Vec::new(),
            halves: None,
            grabs: false,
            calm: RECENT,
            loud: None,
        }
    }

    /// What is to be done here since the last time.
    pub fn errands(&mut self) -> Vec<Errand> {
        let mut all = std::mem::take(&mut self.errands);
        match &mut self.side {
            Side::Own(app, seats, role) => {
                for (number, wish) in app.take_wishes() {
                    let Wish::Hear { person } = wish else {
                        all.push(Errand::Wish(number, wish));
                        continue;
                    };
                    let far = match role {
                        Role::Host(host) => host.listen(number, person),
                        Role::Alone => false,
                    };
                    // One without a device is there only in tests.
                    if seats.people().any(|p| p == person) {
                        all.push(Errand::Listen(number, person));
                    } else if !far {
                        let why = "there is no such person";
                        app.answer(number, Answer::Refused(why.into()));
                    }
                }
                if let Role::Host(host) = role {
                    all.append(&mut host.errands);
                }
            }
            Side::Guest(guest) => all.append(&mut guest.errands),
        }
        all
    }

    /// What this machine should do for the people here. Some of it only if someone has just pressed
    /// something: an app can't quit by itself, or take them elsewhere.
    pub fn orders(&mut self) -> Vec<Order> {
        let here: Vec<i64> = match &self.side {
            Side::Own(_, seats, _) => seats.people().collect(),
            Side::Guest(guest) => guest.people().collect(),
        };
        let recent = self.calm < RECENT;
        let Some(app) = self.app_mut() else {
            return Vec::new();
        };
        let world = &mut *app.world_mut();
        let mut all = std::mem::take(&mut world.input.orders);
        all.retain(|(person, what, value)| {
            if !here.contains(person) || !input::ORDERS.contains(&what.as_str()) {
                return false;
            }
            if let ("louder", Value::List(list)) = (what.as_str(), value) {
                if let [Value::Text(group), volume] = list.as_slice()
                    && let Some(volume) = volume.number()
                    && world.sounds.group(group).is_some()
                {
                    world.louder.insert(group.clone(), volume.clamp(0.0, 4.0));
                }
                return false;
            }
            // To ask how things are changes nothing.
            let looks = what == "server"
                && matches!(value, Value::List(all) if all.first() == Some(&"look".into()));
            recent || looks || what == "keep" || what == "recall"
        });
        all
    }

    /// The answer to `recall`, or what has changed since.
    pub fn tell_here(&mut self, person: i64, here: Here) {
        let role = match &self.side {
            Side::Own(_, _, Role::Alone) => "alone",
            Side::Own(..) => "host",
            Side::Guest(_) => "guest",
        };
        let can = here.can.into_iter().map(Value::from).collect();
        let mut all = BTreeMap::from([
            ("can".to_owned(), Value::List(can)),
            ("full".to_owned(), here.full.into()),
            ("role".to_owned(), role.into()),
        ]);
        all.extend(here.kept.map(|v| ("kept".to_owned(), v)));
        let link = here.invitation.map(|v| v.as_str().into());
        all.extend(link.map(|v| ("invitation".to_owned(), v)));
        self.tell_machine(person, "here", Value::Map(all));
    }

    /// The nodes of a person get `on_machine`, with this.
    pub fn tell_machine(&mut self, person: i64, what: &str, value: Value) {
        match &mut self.side {
            Side::Own(app, ..) => app.machine_says(person, what, value),
            Side::Guest(guest) => guest.machine_says(person, what, value),
        }
    }

    /// Lets others come into an app that was alone until now, or was open to others before. The
    /// people here stay.
    pub fn share(&mut self, files: (Files, Vec<Files>), invitation: &str) -> Result<(), String> {
        if let Side::Own(_, _, Role::Host(host)) = &mut self.side
            && host.is_shut()
        {
            host.invite(invitation);
            return Ok(());
        }
        let Side::Own(app, seats, role @ Role::Alone) = &mut self.side else {
            return Err("it is shared already".into());
        };
        let host = Host::new(app, files, invitation)?;
        for person in seats.people() {
            if let Some(own) = app.world_mut().people.get_mut(&person) {
                own.away = None;
            }
        }
        *role = Role::Host(Box::new(host));
        Ok(())
    }

    /// Nobody else can come in any more, and those from elsewhere are gone.
    pub fn shut(&mut self) {
        if let Side::Own(app, _, Role::Host(host)) = &mut self.side {
            host.drop_all(app);
            host.invite("");
        }
    }

    pub fn answer(&mut self, number: u64, answer: Answer) {
        if let Side::Own(app, ..) = &mut self.side {
            app.answer(number, answer);
        }
    }

    /// What the microphone has heard of someone, as a WAV file, or why it has not.
    pub fn listened(&mut self, number: u64, sound: Result<Vec<u8>, String>) {
        match &mut self.side {
            Side::Own(app, ..) => match sound {
                // It may have been given up meanwhile. Then nobody else should get it.
                Ok(_) if !app.world().waits_for(number) => {}
                Ok(sound) => self.errands.push(Errand::Transcribe(number, sound)),
                Err(why) => app.answer(number, Answer::Refused(why)),
            },
            Side::Guest(guest) => guest.listened(number, sound),
        }
    }

    /// The first person here speaks so loud, 0 to 1. Without a microphone that is 0.
    pub fn loud(&mut self, level: f64) {
        let Some(person) = self.someone() else {
            return;
        };
        let level = step_of(level);
        match &mut self.side {
            Side::Own(..) if self.loud == Some((person, level)) => {}
            Side::Own(app, ..) => {
                self.loud = Some((person, level));
                app.loud(person, level);
            }
            Side::Guest(guest) => guest.loud(person, level),
        }
    }

    /// Draws the world and the 2D tree. Whether anything moves by itself.
    pub fn draw(&mut self, picture: &mut Picture, shot: &Shot) -> bool {
        let app = match &self.side {
            Side::Own(app, ..) => &**app,
            Side::Guest(guest) => match guest.app() {
                Some(app) => app,
                None => return false,
            },
        };
        picture.sharp = shot.sharp;
        let moves = picture.draw(app, shot.size, shot.look, shot.between, shot.seconds);
        if picture.gaze.is_some() {
            return moves;
        }
        let screen = &mut self.screen;
        picture.draw_over(app, screen, shot.size, shot.sharp, shot.seconds) || moves
    }

    /// Lays out the 2D tree without drawing it, on a screen of so many points.
    pub fn lay(&mut self, size: [f32; 2]) {
        let app = match &self.side {
            Side::Own(app, ..) => &**app,
            Side::Guest(guest) => match guest.app() {
                Some(app) => app,
                None => return,
            },
        };
        let land = app.world().first_land().is_some();
        let world = land || app.has_things();
        self.screen.lay(app, size, 1.0, world, &|_| None);
    }

    /// What the page can show in tabs, for the first of the people here. If several share the
    /// screen, each has their panels in their own part of it.
    pub fn panels(&self) -> Vec<Panel> {
        let person = self.first();
        let app = self.app().filter(|app| app.parts().len() < 2);
        app.map_or_else(Vec::new, |app| Screen::panels(app, person))
    }

    pub fn screen(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// The first of the people here, who has the keys and the mouse.
    pub fn first(&self) -> i64 {
        self.someone().unwrap_or(1)
    }

    /// The same, or none if nobody plays here, as on a host without a window.
    pub fn someone(&self) -> Option<i64> {
        match &self.side {
            Side::Own(_, seats, _) => seats.people().next(),
            Side::Guest(guest) => guest.people().min(),
        }
    }

    /// What was done in the 2D tree goes to the app.
    pub(crate) fn tell(&mut self) {
        for (person, node, act) in self.screen.take_acts() {
            match &mut self.side {
                Side::Own(app, ..) => app.act(person, node, act),
                Side::Guest(guest) => guest.act(person, node, act),
            }
        }
    }

    /// Who just went to the 2D tree lets go of all that moves something in the world.
    fn let_go(&mut self, person: i64) {
        let felt = std::mem::take(&mut self.felt);
        for (device, (kind, mut held)) in felt {
            if self.person_of(device) == Some(person) {
                for control in std::mem::take(&mut held).into_keys() {
                    self.pass_on(device, &control, 0.0);
                }
            }
            self.felt.insert(device, (kind, held));
        }
    }

    fn pass_on(&mut self, device: i64, control: &str, far: f64) {
        match &mut self.side {
            Side::Own(app, ..) => app.feel(device, control, far),
            Side::Guest(guest) => guest.feel(device as u32, control, far),
        }
    }

    /// A key goes down on these keys. True if it was for the 2D tree. Then it must not be given to
    /// `feel`. `round` is whether Tab goes on with the first after the last.
    pub fn key(&mut self, device: i64, key: &Key, clip: &mut dyn Clip, round: bool) -> bool {
        let person = self.person_of(device).unwrap_or_else(|| self.first());
        self.calm = 0;
        // On a keyboard that is two gamepads it goes on as a button of one, unless it writes.
        if self.is_button(key.code) && self.screen.writing(person).is_none() {
            return false;
        }
        let writes = self.screen.writing(person).is_some();
        let had = self.screen.has(person);
        let own = self.screen.key(person, key, clip, round);
        // Escape leaves the 2D tree, and closes what the app has open, if it asks for that key.
        if own && key.code == "Escape" && !writes && self.escapes() {
            self.after(person, had);
            return false;
        }
        self.after(person, had);
        own
    }

    /// Does the app do something with Escape?
    pub fn escapes(&self) -> bool {
        self.app().is_some_and(|app| {
            let mut all = app.package().actions.iter();
            all.any(|a| a.keys.iter().any(|k| k == "Escape"))
        })
    }

    /// Is this key a button of a gamepad now?
    pub fn is_button(&self, key: &str) -> bool {
        self.halves.is_some() && half(key).is_some()
    }

    /// What the first of the people here waits for, in words.
    pub fn waits(&self) -> Option<String> {
        let (app, person) = (self.app()?, self.first());
        let world = app.world();
        let tree = &world.tree;
        let mut all = tree.with("input.waits").iter();
        let own = all.find(|id| input::person(tree, **id) == Some(person))?;
        let words = tree.get(*own, "input.waits")?.text()?;
        (!words.is_empty()).then(|| words.to_owned())
    }

    /// Should the mouse have no pointer, and tell only `feel` what it does? Not while the 2D tree is
    /// used.
    pub fn grabs(&self) -> bool {
        self.grabs && !self.busy()
    }

    fn after(&mut self, person: i64, had: bool) {
        if !had && self.screen.has(person) {
            self.let_go(person);
        }
        self.tell();
    }

    /// A mouse or a finger at a place in points. True if there is something of the 2D tree.
    pub fn point(&mut self, at: [f32; 2], how: Point, touch: bool) -> bool {
        if how != Point::Move {
            self.calm = 0;
        }
        let person = self.first();
        let had = self.screen.has(person);
        let own = self.screen.point(person, at, how, touch);
        self.after(person, had);
        own
    }

    /// A mouse or a finger is at a place on the screen, given in shares of it, where the 2D tree has
    /// nothing. True if a camera of the app is there, so that this is for the app.
    pub fn aim(&mut self, picture: &Picture, at: [f64; 2], how: Point) -> bool {
        let held = self.held.filter(|_| how != Point::Down);
        let Some((node, start, along, at)) = picture.along(at, held) else {
            self.held = None;
            return false;
        };
        // One that only passes by does nothing.
        if held.is_none() && how != Point::Down {
            return true;
        }
        let how = match how {
            Point::Down => How::Down,
            Point::Move => How::Move,
            Point::Up => How::Up,
        };
        self.held = (how != How::Up).then_some(node);
        let person = self.first();
        let act = Act::Pointed(start, along, at, how);
        match &mut self.side {
            Side::Own(app, ..) => app.act(person, node, act),
            Side::Guest(guest) => guest.act(person, node, act),
        }
        true
    }

    pub fn wheel(&mut self, at: [f32; 2], by: f32) -> bool {
        let person = self.first();
        let own = self.screen.wheel(person, at, by);
        self.tell();
        own
    }

    /// What the first person writes, as `Screen::writing` gives it.
    pub fn writing(&self) -> Option<(&str, usize, usize, bool)> {
        self.screen.writing(self.first())
    }

    pub fn write(&mut self, text: &str, from: usize, to: usize) {
        let person = self.first();
        self.screen.set_writing(person, text, from, to);
        self.tell();
    }

    /// What the first person is at in the 2D tree, in words.
    pub fn said(&self) -> Option<&str> {
        self.screen.said(self.first())
    }

    /// Does the first person use the 2D tree now?
    pub fn busy(&self) -> bool {
        self.screen.has(self.first())
    }

    pub fn alone(app: App) -> Self {
        Self::of(Side::Own(Box::new(app), Seats::default(), Role::Alone))
    }

    /// Others can come in, if they know the invitation. The app runs these files.
    pub fn host(
        mut app: App,
        files: (Files, Vec<Files>),
        invitation: &str,
    ) -> Result<Self, String> {
        let host = Host::new(&mut app, files, invitation)?;
        let role = Role::Host(Box::new(host));
        Ok(Self::of(Side::Own(Box::new(app), Seats::default(), role)))
    }

    pub fn guest(guest: Guest) -> Self {
        Self::of(Side::Guest(Box::new(guest)))
    }

    /// None while a guest waits for the host.
    pub fn app(&self) -> Option<&App> {
        match &self.side {
            Side::Own(app, ..) => Some(app),
            Side::Guest(guest) => guest.app(),
        }
    }

    pub fn app_mut(&mut self) -> Option<&mut App> {
        match &mut self.side {
            Side::Own(app, ..) => Some(app),
            Side::Guest(guest) => guest.app_mut(),
        }
    }

    pub fn as_host(&mut self) -> Option<(&mut Host, &mut App)> {
        match &mut self.side {
            Side::Own(app, _, Role::Host(host)) => Some((host, app)),
            _ => None,
        }
    }

    pub fn as_guest(&mut self) -> Option<&mut Guest> {
        match &mut self.side {
            Side::Guest(guest) => Some(guest),
            Side::Own(..) => None,
        }
    }

    /// Lets a sixtieth of a second go by. Whether anything has changed.
    pub fn step(&mut self) -> bool {
        self.calm = self.calm.saturating_add(1);
        self.screen.pass(STEP);
        self.tell();
        let changed = match &mut self.side {
            Side::Own(app, _, role) => {
                if let Role::Host(host) = role {
                    host.before(app);
                }
                // While guests are in a world that rests, only the host has something to do.
                let rests = matches!(role, Role::Host(_)) && !app.awake();
                let changes = if rests { Vec::new() } else { app.step() };
                let world = app.world.clone();
                app.smooth.stepped(&world.borrow(), &changes);
                if let Role::Host(host) = role {
                    host.note(app, &changes);
                    host.pass(app, STEP);
                }
                !changes.is_empty()
            }
            Side::Guest(guest) => guest.pass(STEP),
        };
        self.agree();
        changed || self.screen.stale()
    }

    fn agree(&mut self) {
        let here: Vec<i64> = match &self.side {
            Side::Own(_, seats, _) => seats.people().collect(),
            Side::Guest(guest) => guest
                .people()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        };
        let mice = self.felt.iter().filter(|(_, (kind, _))| kind == "mouse");
        // The people who have them.
        let mice: Vec<i64> = mice.filter_map(|(id, _)| self.person_of(*id)).collect();
        let (app, sure) = match &mut self.side {
            Side::Own(app, ..) => (&mut **app, true),
            Side::Guest(guest) => match guest.app_mut() {
                Some(app) => (app, false),
                None => return,
            },
        };
        self.screen.agree(app, sure);
        let wanted = std::mem::take(&mut app.world_mut().focus);
        self.screen.wants(&wanted, &here);
        let (split, grabs) = {
            let world = app.world();
            let tree = &world.tree;
            let says = |name: &str, what: &Value, mine: &dyn Fn(Option<i64>) -> bool| {
                let mut all = tree.with(name).iter();
                all.any(|id| tree.get(*id, name) == Some(what) && mine(input::person(tree, *id)))
            };
            let split = says("input.split", &true.into(), &|p| {
                p.is_none_or(|p| here.contains(&p))
            });
            let held = "held".into();
            (
                split,
                says("input.mouse", &held, &|p| {
                    p.is_some_and(|p| mice.contains(&p))
                }),
            )
        };
        self.grabs = grabs;
        self.halve(split);
    }

    /// Makes two gamepads of the keyboard, or one keyboard of them.
    fn halve(&mut self, split: bool) {
        let keys = self.felt.iter().find(|(_, (kind, _))| kind == "keys");
        let keys = keys.map(|(id, _)| *id);
        if split == self.halves.is_some() || (split && keys.is_none()) {
            return;
        }
        if let Some(keys) = keys {
            self.release(keys);
        }
        if let Some(old) = self.halves.take() {
            old.into_iter().flatten().for_each(|pad| self.rise(pad));
        }
        if split {
            let names = ["Keyboard, left", "Keyboard, right"];
            self.halves = Some(names.map(|name| self.sit("gamepad", name)));
        }
    }

    /// All that is held on a device is let go.
    fn release(&mut self, device: i64) {
        let held = self.felt.get(&device).map(|(_, held)| held.clone());
        for control in held.unwrap_or_default().into_keys() {
            self.feel(device, &control, 0.0);
        }
    }

    /// Must steps be taken, also if nobody presses anything?
    pub fn awake(&self) -> bool {
        let goes_on = match &self.side {
            Side::Own(app, _, Role::Alone) => app.awake(),
            Side::Own(app, _, Role::Host(host)) => app.awake() || host.guests() > 0,
            Side::Guest(guest) => guest.awake(),
        };
        goes_on || self.screen.awake()
    }

    /// How it was set to be drawn, or as it is by itself.
    pub fn tuning(&self) -> Tuning {
        self.app().map(|app| app.smooth.tuning).unwrap_or_default()
    }

    pub fn tune(&mut self, tuning: Tuning) {
        match &mut self.side {
            Side::Own(app, ..) => app.smooth.tuning = tuning,
            Side::Guest(guest) => guest.tune(tuning),
        }
    }

    /// How it goes, for a guest. Some of it counts from when this was last asked.
    pub fn measures(&mut self) -> Option<Measures> {
        self.as_guest().map(Guest::measures)
    }

    /// For what is drawn `part` of a step after the last one.
    pub fn between(&self, part: f64) -> f64 {
        if let Some(app) = self.app() {
            // What rests is where it is.
            app.smooth.part.set(if self.awake() { part } else { 1.0 });
        }
        match &self.side {
            Side::Own(..) => part,
            Side::Guest(guest) => guest.between(part),
        }
    }

    /// The first person here says what they are called, and what else the app should know of them:
    /// up to 256 bytes that only the app understands. It is done before the first device, and
    /// again when they change: the app then hears `changed`.
    pub fn introduce(&mut self, name: &str, card: &str) {
        match &mut self.side {
            Side::Own(app, seats, _) => seats.change(app, name, card),
            Side::Guest(guest) => guest.introduce(name, card),
        }
    }

    /// A device was plugged in: `keys`, `mouse`, `touch` or `gamepad`. Gives its number.
    pub fn sit(&mut self, kind: &str, name: &str) -> Option<i64> {
        let device = match &mut self.side {
            Side::Own(app, seats, _) => seats.sit(app, kind, name),
            Side::Guest(guest) => Some(guest.sit(kind, name).into()),
        }?;
        self.felt.insert(device, (kind.to_owned(), BTreeMap::new()));
        Some(device)
    }

    pub fn rise(&mut self, device: i64) {
        // What keys do on the two gamepads that they are has to end too.
        if self
            .felt
            .get(&device)
            .is_some_and(|(kind, _)| kind == "keys")
        {
            self.release(device);
        }
        self.felt.remove(&device);
        match &mut self.side {
            Side::Own(app, seats, _) => seats.rise(app, device),
            Side::Guest(guest) => guest.rise(device as u32),
        }
    }

    /// Something is pressed so far. What a gamepad does in the 2D tree doesn't reach the app.
    pub fn feel(&mut self, device: i64, control: &str, far: f64) {
        if far.abs() >= 0.5 && !input::MOTION.contains(&control) {
            self.calm = 0;
        }
        let person = self.person_of(device);
        let pad = self
            .felt
            .get(&device)
            .is_some_and(|(kind, _)| kind == "gamepad");
        if let Some(person) = person.filter(|_| pad) {
            let had = self.screen.has(person);
            let own = self.screen.pad(person, control, far);
            self.after(person, had);
            if own {
                return;
            }
        }
        // How far a mouse goes is nothing that it could let go of.
        if input::MOTION.contains(&control) {
            return self.pass_on(device, control, far);
        }
        if let Some((_, held)) = self.felt.get_mut(&device) {
            if far == 0.0 {
                held.remove(control);
            } else {
                held.insert(control.to_owned(), far);
            }
        }
        if let (Some(halves), Some((side, button, keys))) = (self.halves, half(control)) {
            let Some(pad) = halves[side] else { return };
            let held = self.felt.get(&device).map(|(_, held)| held);
            let at = |key: &str| held.and_then(|h| h.get(key)).copied().unwrap_or(0.0);
            let far = match keys {
                [back, on] => at(on) - at(back),
                _ => far,
            };
            return self.feel(pad, button, far);
        }
        self.pass_on(device, control, far);
    }

    /// The first person here presses an action, or lets it go.
    pub fn press(&mut self, action: &str, down: bool) {
        match &mut self.side {
            Side::Own(app, seats, _) => {
                let first = seats.people().next();
                app.press(first.unwrap_or(1), action, down);
            }
            Side::Guest(guest) => guest.press(action, down),
        }
    }

    pub fn person_of(&self, device: i64) -> Option<i64> {
        match &self.side {
            Side::Own(app, ..) => app.person_of(device),
            Side::Guest(guest) => guest.person_of(device as u32),
        }
    }
}
