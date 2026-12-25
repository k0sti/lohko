//! An app as the machine of a person has it: alone, as the host of others, or as a guest. A window
//! and a page treat all three alike.

use crate::{App, Files, Guest, Host, Seats};

const STEP: f64 = 1.0 / 60.0;

enum Role {
    Alone,
    Host(Box<Host>),
}

pub struct Session(Side);

enum Side {
    Own(Box<App>, Seats, Role),
    Guest(Box<Guest>),
}

impl Session {
    pub fn alone(app: App) -> Self {
        Self(Side::Own(Box::new(app), Seats::default(), Role::Alone))
    }

    /// Others can come in, if they know the invitation. The app runs these files.
    pub fn host(
        mut app: App,
        files: (Files, Vec<Files>),
        invitation: &str,
    ) -> Result<Self, String> {
        let host = Host::new(&mut app, files, invitation)?;
        let role = Role::Host(Box::new(host));
        Ok(Self(Side::Own(Box::new(app), Seats::default(), role)))
    }

    pub fn guest(guest: Guest) -> Self {
        Self(Side::Guest(Box::new(guest)))
    }

    /// None while a guest waits for the host.
    pub fn app(&self) -> Option<&App> {
        match &self.0 {
            Side::Own(app, ..) => Some(app),
            Side::Guest(guest) => guest.app(),
        }
    }

    pub fn app_mut(&mut self) -> Option<&mut App> {
        match &mut self.0 {
            Side::Own(app, ..) => Some(app),
            Side::Guest(guest) => guest.app_mut(),
        }
    }

    pub fn as_host(&mut self) -> Option<(&mut Host, &mut App)> {
        match &mut self.0 {
            Side::Own(app, _, Role::Host(host)) => Some((host, app)),
            _ => None,
        }
    }

    pub fn as_guest(&mut self) -> Option<&mut Guest> {
        match &mut self.0 {
            Side::Guest(guest) => Some(guest),
            Side::Own(..) => None,
        }
    }

    /// Lets a sixtieth of a second go by. Whether anything has changed.
    pub fn step(&mut self) -> bool {
        match &mut self.0 {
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
        }
    }

    /// Must steps be taken, also if nobody presses anything?
    pub fn awake(&self) -> bool {
        match &self.0 {
            Side::Own(app, _, Role::Alone) => app.awake(),
            Side::Own(app, _, Role::Host(host)) => app.awake() || host.guests() > 0,
            Side::Guest(guest) => guest.awake(),
        }
    }

    /// For what is drawn `part` of a step after the last one.
    pub fn between(&self, part: f64) -> f64 {
        match &self.0 {
            Side::Own(..) => part,
            Side::Guest(guest) => guest.between(part),
        }
    }

    /// A device was plugged in: `keys`, `touch` or `gamepad`. Gives its number.
    pub fn sit(&mut self, kind: &str, name: &str) -> Option<i64> {
        match &mut self.0 {
            Side::Own(app, seats, _) => seats.sit(app, kind, name),
            Side::Guest(guest) => Some(guest.sit(kind, name).into()),
        }
    }

    pub fn rise(&mut self, device: i64) {
        match &mut self.0 {
            Side::Own(app, seats, _) => seats.rise(app, device),
            Side::Guest(guest) => guest.rise(device as u32),
        }
    }

    pub fn feel(&mut self, device: i64, control: &str, far: f64) {
        match &mut self.0 {
            Side::Own(app, ..) => app.feel(device, control, far),
            Side::Guest(guest) => guest.feel(device as u32, control, far),
        }
    }

    /// The first person here presses an action, or lets it go.
    pub fn press(&mut self, action: &str, down: bool) {
        match &mut self.0 {
            Side::Own(app, seats, _) => {
                let first = seats.people().next();
                app.press(first.unwrap_or(1), action, down);
            }
            Side::Guest(guest) => guest.press(action, down),
        }
    }

    pub fn person_of(&self, device: i64) -> Option<i64> {
        match &self.0 {
            Side::Own(app, ..) => app.person_of(device),
            Side::Guest(guest) => guest.person_of(device as u32),
        }
    }
}
