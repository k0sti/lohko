//! What a machine does for an app beside running it: files, speech, a language model, its
//! microphone and the voices of people.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

use lohko_app::{Answer, App, Docs, Errand, Session, Wish, secret};
use lohko_sound::{Listener, Microphone};

use crate::{Services, voice::Voice};

/// Samples a second of the microphone.
const RATE: u32 = 48_000;
/// How often one asks to come to the room where voices are.
const AGAIN: Duration = Duration::from_secs(5);

type Heard = (u64, Result<Vec<u8>, String>);

pub struct Crew {
    title: String,
    services: Services,
    docs: Option<Docs>,
    allowed: Vec<String>,
    /// Has the person read what a guest's app asks for?
    told: bool,
    microphones: BTreeMap<u64, Microphone>,
    heard: (Sender<Heard>, Receiver<Heard>),
    /// Of this world, so that voices of two never meet.
    room: String,
    voice: Option<Voice>,
    /// Does the person want to be heard?
    speaks: bool,
    asked: Option<Instant>,
}

impl Crew {
    /// For an app that runs here. `allowed` is what the person lets it have.
    pub fn for_app(
        app: &mut App,
        services: Services,
        docs: Option<&Path>,
        allowed: &[String],
    ) -> Result<Self, String> {
        let names: Vec<&str> = allowed.iter().map(String::as_str).collect();
        let docs = Docs::for_app(app, docs, &names)?;
        app.able(services.able());
        Ok(Self {
            docs,
            told: true,
            ..Self::for_guest(services, allowed)
        })
    }

    /// For an app that runs elsewhere.
    pub fn for_guest(services: Services, allowed: &[String]) -> Self {
        Self {
            title: "Lohko".into(),
            services,
            docs: None,
            allowed: allowed.to_vec(),
            told: false,
            microphones: BTreeMap::new(),
            heard: channel(),
            room: format!("lohko-{}", secret()),
            voice: None,
            speaks: false,
            asked: None,
        }
    }

    /// Lets others hear the person, or no longer. Nobody does until this was called.
    pub fn speak(&mut self, yes: bool) {
        self.speaks = yes;
    }

    /// Does the person want others to hear them, in an app that may have voices?
    pub fn speaks(&self) -> bool {
        self.speaks && self.allowed.iter().any(|name| name == "voice")
    }

    /// After every step, and before what is new is sent to others.
    pub fn tend(&mut self, session: &mut Session) {
        self.allow(session);
        for errand in session.errands() {
            match errand {
                Errand::Wish(number, wish @ (Wish::Say { .. } | Wish::Ask { .. })) => {
                    self.services.wish(number, wish);
                }
                Errand::Wish(number, wish) => {
                    let none = || Answer::Refused("no files are allowed".into());
                    let answer = self.docs.as_ref().map_or_else(none, |d| d.fulfil(&wish));
                    session.answer(number, answer);
                }
                Errand::Listen(number, _) => self.listen(number),
                Errand::Transcribe(number, sound) => self.services.transcribe(number, sound),
                Errand::Enter(link, person) => {
                    let room = self.services.room(&self.room, person);
                    if let (Some((address, token)), Some((host, app))) = (room, session.as_host())
                        && app.allows("voice")
                    {
                        host.room(link, &address, &token);
                    }
                }
                Errand::Room { address, token } if self.voice.is_none() => {
                    self.enter(&address, &token);
                }
                Errand::Room { .. } => {}
                Errand::Leave => {
                    self.microphones.clear();
                    self.leave(session);
                    self.asked = None;
                }
            }
        }
        for (number, answer) in self.services.answers() {
            session.answer(number, answer);
        }
        for (number, sound) in self.heard.1.try_iter() {
            // One that was turned off has nothing to say any more.
            if self.microphones.remove(&number).is_some() {
                session.listened(number, sound);
            }
        }
        self.voices(session);
    }

    /// The app of a guest comes only when it is there, and comes anew after a break.
    fn allow(&mut self, session: &mut Session) {
        if self.told && session.as_guest().is_none() {
            return;
        }
        let Some(app) = session.app_mut() else {
            return;
        };
        for name in &self.allowed {
            if !app.allows(name) {
                app.allow(name, true);
            }
        }
        if !std::mem::replace(&mut self.told, true) {
            for (name, why) in app.reasons() {
                if !app.allows(name) {
                    eprintln!("It asks for {name}: {why}. --allow {name} lets it.");
                }
            }
        }
    }

    /// Until the person has said something.
    fn listen(&mut self, number: u64) {
        let (tell, lost) = (self.heard.0.clone(), self.heard.0.clone());
        let mut listener = Listener::new(RATE);
        let mut over = false;
        let take = move |samples: &[f32]| {
            if over {
                return;
            }
            if let Some(end) = listener.hear(samples) {
                over = true;
                _ = tell.send((number, end.ok_or("nothing was said".into())));
            }
        };
        let lost = move |why| _ = lost.send((number, Err(why)));
        let microphone = Microphone::open(&self.title, RATE, take, lost);
        self.microphones.insert(number, microphone);
    }

    fn enter(&mut self, address: &str, token: &str) {
        match Voice::enter(address, token) {
            Ok(voice) => self.voice = Some(voice),
            Err(why) => {
                eprintln!("voice: {why}");
                // It will not get better by trying again.
                self.allowed.retain(|name| name != "voice");
            }
        }
    }

    /// Out of the room where voices are.
    fn leave(&mut self, session: &mut Session) {
        let Some(voice) = self.voice.take() else {
            return;
        };
        if let Some(app) = session.app_mut() {
            voice.people().for_each(|person| app.voice(person, None));
        }
        session.loud(0.0);
    }

    fn voices(&mut self, session: &mut Session) {
        if let Some(voice) = &mut self.voice {
            voice.speak(&self.title, self.speaks);
            let level = voice.level();
            session.loud(level);
            if let Some(app) = session.app_mut() {
                for (person, sound) in voice.changed() {
                    app.voice(person, sound);
                }
            }
            if voice.over() {
                self.leave(session);
                self.asked = Some(Instant::now());
            }
            return;
        }
        let late = self.asked.is_none_or(|t| t.elapsed() > AGAIN);
        if !late || !self.allowed.iter().any(|n| n == "voice") {
            return;
        }
        let person = session.someone();
        if let Some(guest) = session.as_guest() {
            // While the host is not there, nobody is asked.
            if guest.enter() {
                self.asked = Some(Instant::now());
            }
            return;
        }
        self.asked = Some(Instant::now());
        if let Some(person) = person
            && session
                .as_host()
                .is_some_and(|(_, app)| app.allows("voice"))
            && let Some((address, token)) = self.services.room(&self.room, person)
        {
            self.enter(&address, &token);
        }
    }
}
