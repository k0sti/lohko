//! An app as the machine of a person has it: alone, as the host of others, or as a guest. A window
//! and a page treat all three alike.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Act, Answer, App, Clip, Files, Guest, Host, How, Id, Key, Look, Picture, Point, Seats, Wish,
    screen::Screen, talk::step_of,
};

const STEP: f64 = 1.0 / 60.0;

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
        let moves = picture.draw(app, shot.size, shot.look, shot.between, shot.seconds);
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
        let world = land || !app.things(0.0, 0.0).is_empty();
        self.screen.lay(app, size, 1.0, world, &|_| None);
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
    fn tell(&mut self) {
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
        let had = self.screen.has(person);
        let own = self.screen.key(person, key, clip, round);
        self.after(person, had);
        own
    }

    fn after(&mut self, person: i64, had: bool) {
        if !had && self.screen.has(person) {
            self.let_go(person);
        }
        self.tell();
    }

    /// A mouse or a finger at a place in points. True if there is something of the 2D tree.
    pub fn point(&mut self, at: [f32; 2], how: Point, touch: bool) -> bool {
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
        self.screen.pass(STEP);
        self.tell();
        let changed = match &mut self.side {
            Side::Own(app, _, role) => {
                // While guests are in a world that rests, only the host has something to do.
                let rests = matches!(role, Role::Host(_)) && !app.awake();
                let changes = if rests { Vec::new() } else { app.step() };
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

    /// For what is drawn `part` of a step after the last one.
    pub fn between(&self, part: f64) -> f64 {
        match &self.side {
            Side::Own(..) => part,
            Side::Guest(guest) => guest.between(part),
        }
    }

    /// A device was plugged in: `keys`, `touch` or `gamepad`. Gives its number.
    pub fn sit(&mut self, kind: &str, name: &str) -> Option<i64> {
        let device = match &mut self.side {
            Side::Own(app, seats, _) => seats.sit(app, kind, name),
            Side::Guest(guest) => Some(guest.sit(kind, name).into()),
        }?;
        self.felt.insert(device, (kind.to_owned(), BTreeMap::new()));
        Some(device)
    }

    pub fn rise(&mut self, device: i64) {
        self.felt.remove(&device);
        match &mut self.side {
            Side::Own(app, seats, _) => seats.rise(app, device),
            Side::Guest(guest) => guest.rise(device as u32),
        }
    }

    /// Something is pressed so far. What a gamepad does in the 2D tree doesn't reach the app.
    pub fn feel(&mut self, device: i64, control: &str, far: f64) {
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
        if let Some((_, held)) = self.felt.get_mut(&device) {
            if far == 0.0 {
                held.remove(control);
            } else {
                held.insert(control.to_owned(), far);
            }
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
