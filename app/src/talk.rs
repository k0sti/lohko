//! Speech, language models and the voices of people. Others make the sounds and the answers. Here
//! is what the world knows of them: who speaks from where and until when, and what was asked.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use lohko_sound::Sound;
use serde::{Deserialize, Serialize};

use crate::{
    App, Value,
    app::{STEPS_A_SECOND, from_engine},
    host::World,
    input,
    outside::Wish,
    tree::{Id, Tree},
};

/// Letters of a text that is said, and of one that a language model gets.
pub(crate) const MOST_SAID: usize = 1000;
pub(crate) const MOST_ASKED: usize = 4000;
/// Of an answer.
const MOST_ANSWER: usize = 4000;
/// What one app can ask for in a minute, of each kind.
const A_MINUTE: usize = 20;
const MINUTE: u64 = 60 * STEPS_A_SECOND as u64;
/// Turns of a talk that are kept, and talks of one node.
const MOST_TURNS: usize = 20;
const MOST_TALKS: usize = 16;
/// Seconds of one speech, and bytes.
const LONGEST: f64 = 120.0;
const LARGEST: usize = 16 << 20;
/// `voice.loudness` has so many steps, so that it doesn't change all the time.
const LEVELS: f64 = 4.0;

/// One part of a talk with a language model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// Did the model say it, or the app?
    pub model: bool,
    pub text: String,
}

/// What a node says now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Speaking {
    pub number: u64,
    pub text: String,
    /// The first step, and how many.
    pub first: u64,
    pub steps: u64,
}

/// A speech as it came and as it is played.
#[derive(Clone, Debug)]
pub(crate) struct Speech {
    pub bytes: Arc<[u8]>,
    pub sound: Arc<Sound>,
}

impl Speech {
    pub fn read(bytes: Arc<[u8]>) -> Result<Self, String> {
        if bytes.len() > LARGEST {
            return Err("the speech is too large".into());
        }
        let sound = Sound::read(bytes.clone()).map_err(|e| format!("the speech {e}"))?;
        if sound.seconds() > LONGEST {
            return Err("the speech is too long".into());
        }
        let sound = Arc::new(sound);
        Ok(Self { bytes, sound })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Talk {
    pub speaking: BTreeMap<Id, Speaking>,
    /// With a language model, by node and name.
    talks: BTreeMap<Id, BTreeMap<String, Vec<Turn>>>,
    /// In which steps something was asked for.
    asked: BTreeMap<String, VecDeque<u64>>,
    /// By number. A save has none, and what was said then is over in silence.
    #[serde(skip)]
    pub sounds: BTreeMap<u64, Speech>,
    /// What comes from people on other machines now.
    #[serde(skip)]
    pub voices: BTreeMap<i64, Arc<Sound>>,
    /// How loud people speak that has not been told to nodes yet.
    #[serde(skip)]
    pub loud: BTreeMap<i64, f64>,
}

impl Talk {
    /// Counts what is asked for. False if it is too much.
    pub fn count(&mut self, what: &str, now: u64) -> bool {
        let all = self.asked.entry(what.to_owned()).or_default();
        while all.front().is_some_and(|step| step + MINUTE <= now) {
            all.pop_front();
        }
        let free = all.len() < A_MINUTE;
        if free {
            all.push_back(now);
        }
        free
    }

    /// What was said before in a talk that goes on, and this.
    pub fn with(&self, by: Id, keep: Option<&str>, text: &str) -> Vec<Turn> {
        let old = keep.and_then(|name| self.talks.get(&by)?.get(name));
        let mut all = old.cloned().unwrap_or_default();
        all.push(Turn {
            model: false,
            text: text.to_owned(),
        });
        all
    }

    fn keep(&mut self, by: Id, name: &str, turns: &[Turn], answer: &str) {
        let own = self.talks.entry(by).or_default();
        if own.len() >= MOST_TALKS && !own.contains_key(name) {
            return;
        }
        let mut all = turns.to_vec();
        all.push(Turn {
            model: true,
            text: answer.to_owned(),
        });
        // The first is always what the app has said.
        let over = all.len().saturating_sub(MOST_TURNS).next_multiple_of(2);
        all.drain(..over);
        own.insert(name.to_owned(), all);
    }

    pub fn forget(&mut self, id: Id) {
        self.talks.remove(&id);
        if let Some(old) = self.speaking.remove(&id) {
            self.sounds.remove(&old.number);
        }
    }

    pub fn awake(&self) -> bool {
        !self.speaking.is_empty() || !self.loud.is_empty()
    }
}

/// Does the voice of a person come from this node? Whose, if so.
pub(crate) fn voice_of(tree: &Tree, id: Id) -> Option<i64> {
    let has = |name| tree.get(id, name).is_some();
    let named = [
        "voice.person",
        "voice.near",
        "voice.far",
        "voice.cone",
        "voice.group",
        "voice.flat",
    ];
    if !named.into_iter().any(has) {
        return None;
    }
    match tree.get(id, "voice.person") {
        Some(Value::Int(person)) => Some(*person),
        _ => input::person(tree, id),
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

impl World {
    /// A node begins to say something.
    pub fn say(&mut self, by: Id, number: u64, text: &str, speech: Speech) {
        let steps = (speech.sound.seconds() * STEPS_A_SECOND).ceil() as u64;
        let new = Speaking {
            number,
            text: text.to_owned(),
            first: self.now,
            steps,
        };
        self.talk.sounds.insert(number, speech);
        if let Some(old) = self.talk.speaking.insert(by, new) {
            self.talk.sounds.remove(&old.number);
            let why = "it has begun to say something else";
            let with = [("text", old.text.as_str().into()), ("why", why.into())];
            self.queue.push_back(from_engine(by, "unsaid", with));
        }
    }

    /// In each step: who has said all, and how loud people are.
    pub fn talks(&mut self) {
        let now = self.now;
        let over = |s: &Speaking| now >= s.first + s.steps;
        let ended = self.talk.speaking.extract_if(.., |_, s| over(s));
        for (id, old) in ended.collect::<Vec<_>>() {
            self.talk.sounds.remove(&old.number);
            let with = [("text", old.text.as_str().into())];
            self.queue.push_back(from_engine(id, "said", with));
        }
        let loud = std::mem::take(&mut self.talk.loud);
        if loud.is_empty() {
            return;
        }
        let ids: Vec<Id> = self.tree.ids().collect();
        for id in ids {
            let own = voice_of(&self.tree, id).and_then(|p| loud.get(&p));
            if let Some(level) = own {
                let level = (*level > 0.0).then_some(Value::Float(*level));
                self.tree.set(id, "voice.loudness", level);
            }
        }
    }

    /// A language model has answered. It can send only what the script has named.
    pub fn answered(&mut self, by: Id, wish: &Wish, text: &str, tokens: u32, sends: &Sends) {
        let Wish::Ask {
            may, talk, keep, ..
        } = wish
        else {
            return;
        };
        let text = cut(text, MOST_ANSWER);
        if let Some(name) = keep {
            // A model that only sends something has nothing that could be kept as its words.
            let words = if text.is_empty() { "…" } else { &text };
            self.talk.keep(by, name, talk, words);
        }
        let with = [
            ("text", text.as_str().into()),
            ("tokens", i64::from(tokens).into()),
        ];
        self.queue.push_back(from_engine(by, "answered", with));
        for (what, name) in sends.iter().take(8) {
            if may.iter().any(|(known, _)| known == what) {
                let with = [("name", cut(name, 200).as_str().into())];
                self.queue.push_back(from_engine(by, what, with));
            }
        }
    }
}

/// Messages of a model: what, and its `name`.
pub type Sends = Vec<(String, String)>;

impl App {
    /// The voice of a person on another machine, as it comes in, or none any more.
    pub fn voice(&mut self, person: i64, sound: Option<Arc<Sound>>) {
        let voices = &mut self.world_mut().talk.voices;
        match sound {
            Some(sound) => _ = voices.insert(person, sound),
            None => _ = voices.remove(&person),
        }
    }

    /// How loud a person speaks now, 0 to 1.
    pub(crate) fn loud(&mut self, person: i64, level: f64) {
        let level = step_of(level);
        self.world_mut().talk.loud.insert(person, level);
    }

    /// What nodes have said since a number, in words, for those who don't hear it.
    pub fn speaking(&self) -> Vec<String> {
        let world = self.world();
        let all = world.talk.speaking.values();
        all.map(|s| s.text.clone()).collect()
    }
}

/// One of a few levels.
pub(crate) fn step_of(level: f64) -> f64 {
    (level.clamp(0.0, 1.0) * LEVELS).round() / LEVELS
}
