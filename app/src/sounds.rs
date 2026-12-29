//! What sounds in an app. Its steps know which sounds play and how far they are, so that an ended
//! sound is told on every machine in the same step. How it is heard is up to the mixer.

mod bank;
mod nature;

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use glam::{DVec3, Vec3};
use lohko_sound::{Ear, Group, Scene, Sound, Voice};
use serde::{Deserialize, Serialize};

use crate::{
    app::{App, STEPS_A_SECOND},
    blocks::Row,
    components,
    files::Fault,
    host::World,
    input, physics,
    place::Frame,
    talk::voice_of,
    tree::{Id, Tree},
    value::Value,
    weather,
};

/// Between two times that a host listens. The oldest give way.
pub(crate) const MOST_SHOTS: usize = 256;
/// Beside the numbers of nodes with a sound: what is said, and the voices of people.
const SPEECH: u64 = 1 << 63;
const VOICES: u64 = 3 << 62;
/// Rain, and thunder by the number of its lightning.
const RAIN: u64 = SPEECH | 1 << 61;
const THUNDER: u64 = RAIN | 1 << 60;
/// How loud rain is, and what of it comes under a roof that is at most so many metres up.
const RAINS: f32 = 0.5;
const INSIDE: f32 = 0.35;
const ROOF: f64 = 30.0;
/// Metres a second. What is faster was put elsewhere.
const FASTEST: f64 = 200.0;

/// The settings of a group in sounds/groups.toml, and what each can be.
const LEVELS: [(&str, f64, f64); 4] = [
    ("volume", 0.0, 10.0),
    ("lowpass", 10.0, 20_000.0),
    ("highpass", 0.0, 20_000.0),
    ("echo", 0.0, 1.0),
];

/// The sounds of an app, by their paths, and its groups.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sounds {
    pub files: BTreeMap<String, Arc<Sound>>,
    /// Each after the one that it is in.
    pub groups: Vec<(String, Group)>,
}

impl Sounds {
    fn has(&self, file: &str) -> bool {
        self.files.contains_key(file) || bank::known(file)
    }

    fn get(&self, file: &str) -> Option<Arc<Sound>> {
        self.files.get(file).cloned().or_else(|| bank::get(file))
    }

    pub fn group(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|(n, _)| n == name)
    }

    /// Why a property of a node can't have this value.
    pub fn check(&self, name: &str, value: &Value) -> Result<(), String> {
        match (name, value.text()) {
            ("sound.file" | "sound.impact", Some(file)) if !self.has(file) => {
                Err(format!("there is no sound `{file}`"))
            }
            ("sound.group" | "voice.group", Some(group)) if self.group(group).is_none() => {
                Err(format!("there is no group `{group}` in sounds/groups.toml"))
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn groups(rows: Vec<Row>, faults: &mut Vec<Fault>) -> Vec<(String, Group)> {
    let mut waiting = Vec::new();
    for row in rows {
        let (mut group, mut within) = (Group::default(), None);
        for (key, (line, value)) in &row.keys {
            let mut fault = |text: String| {
                faults.push(Fault {
                    file: row.file.clone(),
                    line: *line,
                    text,
                });
            };
            if key == "in" {
                match value.text() {
                    Some(name) => within = Some((*line, name.to_owned())),
                    None => fault("`in` is the name of another group".into()),
                }
            } else if let Some((_, least, most)) = LEVELS.iter().find(|(name, ..)| name == key) {
                match value.number().filter(|n| (*least..=*most).contains(n)) {
                    Some(n) => *level(&mut group, key) = n as f32,
                    None => fault(format!("`{key}` is a number from {least} to {most}")),
                }
            } else {
                fault(format!("there is no key `{key}`"));
            }
        }
        waiting.push((row.name, group, within, row.file));
    }
    let mut all: Vec<(String, Group)> = Vec::new();
    loop {
        let before = all.len();
        waiting.retain(|(name, group, within, _)| {
            let up = within
                .as_ref()
                .map(|(_, n)| all.iter().position(|(o, _)| o == n));
            if up == Some(None) {
                return true;
            }
            let mut group = group.clone();
            group.within = up.flatten();
            all.push((name.clone(), group));
            false
        });
        if all.len() == before {
            break;
        }
    }
    for (_, _, within, file) in waiting {
        let (line, name) = within.expect("only those wait");
        let text = format!("there is no group `{name}`, or it is inside this one");
        faults.push(Fault { file, line, text });
    }
    all
}

fn level<'a>(group: &'a mut Group, name: &str) -> &'a mut f32 {
    match name {
        "volume" => &mut group.volume,
        "lowpass" => &mut group.lowpass,
        "highpass" => &mut group.highpass,
        _ => &mut group.echo,
    }
}

/// A sound that plays on a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Track {
    file: String,
    /// The step in which it began.
    first: u64,
    /// How far it was at a step, in seconds.
    since: u64,
    at: f64,
    pitch: f64,
    repeat: bool,
}

impl Track {
    fn far(&self, now: u64) -> f64 {
        self.at + now.saturating_sub(self.since) as f64 / STEPS_A_SECOND * self.pitch
    }
}

/// A setting of a group that a script has changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Fade {
    from: f64,
    to: f64,
    since: u64,
    steps: u64,
}

impl Fade {
    fn now(&self, now: u64) -> f64 {
        let part = now.saturating_sub(self.since) as f64 / self.steps.max(1) as f64;
        self.from + (self.to - self.from) * part.min(1.0)
    }

    fn goes_on(&self, now: u64) -> bool {
        now < self.since + self.steps
    }
}

/// Something that sounds once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Shot {
    /// In which step.
    pub when: u64,
    pub file: String,
    pub at: [f64; 3],
    pub volume: f64,
    pub pitch: f64,
    pub near: f64,
    pub far: f64,
    pub flat: bool,
    pub group: Option<String>,
    /// Those that its node is for, if not for all. The node may be gone before anyone is told.
    #[serde(skip)]
    pub whose: Vec<i64>,
}

fn value(tree: &Tree, id: Id, name: &str) -> Option<Value> {
    let own = tree.get(id, name).cloned();
    own.or_else(|| components::first(name))
}

fn number(tree: &Tree, id: Id, name: &str) -> f64 {
    value(tree, id, name)
        .and_then(|v| v.number())
        .unwrap_or(0.0)
}

fn flag(tree: &Tree, id: Id, name: &str) -> bool {
    value(tree, id, name) == Some(Value::Flag(true))
}

fn text(tree: &Tree, id: Id, name: &str) -> Option<String> {
    Some(tree.get(id, name)?.text()?.to_owned())
}

impl World {
    /// Something of the sound of a node has changed.
    pub fn tune(&mut self, id: Id) {
        let repeat = flag(&self.tree, id, "sound.repeat");
        // Left out, one that repeats plays, and another waits.
        let playing = match self.tree.get(id, "sound.playing") {
            Some(value) => *value == Value::Flag(true),
            None => repeat,
        };
        let file = text(&self.tree, id, "sound.file").filter(|_| playing);
        let Some(file) = file.filter(|f| self.sounds.has(f)) else {
            self.tracks.remove(&id);
            return;
        };
        let pitch = number(&self.tree, id, "sound.pitch");
        let now = self.now;
        let new = Track {
            file,
            first: now,
            since: now,
            at: 0.0,
            pitch,
            repeat,
        };
        let track = self.tracks.entry(id).or_insert_with(|| new.clone());
        if track.file != new.file {
            *track = new;
        } else if track.pitch != pitch {
            (track.at, track.since) = (track.far(now), now);
            track.pitch = pitch;
        }
        track.repeat = repeat;
    }

    /// Takes away what has ended, and gives the nodes and files of those.
    pub fn tracks(&mut self) -> Vec<(Id, String)> {
        let now = self.now;
        // Nobody listens, or someone who was away for long.
        self.shots.retain(|s| s.when + 60 > now);
        self.levels.retain(|name, fade| {
            if !fade.goes_on(now) {
                (fade.from, fade.steps) = (fade.to, 0);
            }
            // A new version of the app may have other groups.
            let group = name.rsplit_once('.').map(|(group, _)| group);
            group.is_some_and(|g| self.sounds.group(g).is_some())
        });
        let files = &self.sounds;
        let over = |t: &Track| files.get(&t.file).is_none_or(|s| t.far(now) >= s.seconds());
        let ended = self.tracks.extract_if(.., |_, t| !t.repeat && over(t));
        let ended: Vec<(Id, String)> = ended.map(|(id, t)| (id, t.file)).collect();
        for (id, _) in &ended {
            self.tree.set(*id, "sound.playing", None);
        }
        ended
    }

    /// Will a sound end, or does a group still change?
    pub fn sounding(&self) -> bool {
        let fades = self.levels.values().any(|f| f.goes_on(self.now));
        fades || self.tracks.values().any(|t| !t.repeat)
    }

    /// `name` is as `music.volume`.
    pub fn fade(&mut self, name: &str, to: f64, seconds: f64) -> Result<(), String> {
        let (group, key) = name.rsplit_once('.').unwrap_or((name, ""));
        let Some(number) = self.sounds.group(group) else {
            return Err(format!("there is no group `{group}` in sounds/groups.toml"));
        };
        let Some((_, least, most)) = LEVELS.iter().find(|(n, ..)| *n == key) else {
            let all = LEVELS.map(|(n, ..)| format!("{group}.{n}")).join(", ");
            return Err(format!("there is no `{name}`. There are {all}."));
        };
        if !(*least..=*most).contains(&to) || !(0.0..=3600.0).contains(&seconds) {
            return Err(format!(
                "`{key}` is a number from {least} to {most}, and it can take up to 3600 seconds"
            ));
        }
        let now = self.now;
        let from = match self.levels.get(name) {
            Some(fade) => fade.now(now),
            None => f64::from(*level(&mut self.sounds.groups[number].1.clone(), key)),
        };
        let fade = Fade {
            from,
            to,
            since: now,
            steps: (seconds * STEPS_A_SECOND).round() as u64,
        };
        self.levels.insert(name.to_owned(), fade);
        Ok(())
    }

    /// Once, with the settings of a node if there is one.
    pub fn shot(&self, id: Option<Id>, file: &str, at: [f64; 3]) -> Result<Shot, String> {
        self.sounds.check("sound.file", &file.into())?;
        let number = |name: &str| match id {
            Some(id) => number(&self.tree, id, name),
            None => components::first(name)
                .and_then(|v| v.number())
                .unwrap_or(0.0),
        };
        Ok(Shot {
            when: self.now,
            file: file.to_owned(),
            at,
            volume: number("sound.volume"),
            pitch: number("sound.pitch"),
            near: number("sound.near"),
            far: number("sound.far"),
            flat: id.is_some_and(|id| flag(&self.tree, id, "sound.flat")),
            group: id.and_then(|id| text(&self.tree, id, "sound.group")),
            whose: id.map_or(Vec::new(), |id| self.whose(id)),
        })
    }

    /// The people that a node, or one above it, is only for.
    pub(crate) fn whose(&self, id: Id) -> Vec<i64> {
        let all = std::iter::successors(Some(id), |id| self.tree.up(*id));
        let own = all.filter_map(|id| match self.tree.get(id, "node.for") {
            Some(Value::Int(person)) => Some(*person),
            _ => None,
        });
        own.collect()
    }

    pub fn shoot(&mut self, shot: Shot) {
        self.fired += 1;
        self.shots.push(shot);
    }
}

/// Follows what sounds in an app, for a mixer.
#[derive(Default)]
pub struct Hearing {
    /// Where the nodes with a sound or an ear were, in which step, and how fast.
    was: HashMap<Id, (u64, DVec3, DVec3)>,
    nature: nature::Nature,
}

impl Hearing {
    /// All that is heard now. `eye` hears for an app that has no node with `ear`.
    pub fn listen(&mut self, app: &mut App, eye: Option<&Frame>) -> Scene {
        let here = app.here.clone();
        let weather = app.sound_weather();
        let world = &mut *app.world_mut();
        let shots = std::mem::take(&mut world.shots);
        let (tree, now) = (&world.tree, world.now);
        let mut were = std::mem::take(&mut self.was);
        let mut follow = |id: Id| {
            let frame = world.frame(id);
            let at = DVec3::from(frame.at);
            let speed = match were.remove(&id) {
                Some((step, _, speed)) if step == now => speed,
                Some((step, old, _)) => {
                    let speed = (at - old) * STEPS_A_SECOND / now.abs_diff(step) as f64;
                    if speed.length() < FASTEST {
                        speed
                    } else {
                        DVec3::ZERO
                    }
                }
                None => DVec3::ZERO,
            };
            self.was.insert(id, (now, at, speed));
            (frame, speed.as_vec3())
        };
        // In a shared world, others have ears too.
        let mine = |id: &Id| match (input::person(tree, *id), &here) {
            (Some(person), Some(here)) => here.contains(&person),
            _ => true,
        };
        let on = |id: &Id| tree.get(*id, "ear.on") == Some(&Value::Flag(true));
        let ears = tree.ids().filter(|id| on(id) && mine(id));
        let mut ears: Vec<(Frame, Vec3)> = ears.map(&mut follow).collect();
        if ears.is_empty() {
            ears.extend(eye.map(|eye| (*eye, Vec3::ZERO)));
        }
        // Far from the middle of a world, small numbers don't tell places apart.
        let middle = ears.first().map_or(DVec3::ZERO, |(f, _)| DVec3::from(f.at));
        let near = |at: [f64; 3]| (DVec3::from(at) - middle).as_vec3();
        let toward = |at: [f64; 3]| DVec3::from(at).as_vec3();
        let group = |name: Option<String>| name.and_then(|n| world.sounds.group(&n));
        let mut scene = Scene::default();
        for (id, track) in &world.tracks {
            let Some(sound) = world.sounds.get(&track.file) else {
                continue;
            };
            let flat = flag(tree, *id, "sound.flat");
            let far = number(tree, *id, "sound.far");
            let (frame, speed) = follow(*id);
            let at = DVec3::from(frame.at);
            let heard = |(ear, _): &(Frame, Vec3)| at.distance(ear.at.into()) < far;
            if !flat && !ears.iter().any(heard) {
                continue;
            }
            let wide = tree.get(*id, "sound.cone").and_then(Value::number);
            let voice = Voice {
                sound,
                repeat: track.repeat,
                from: track.far(now),
                volume: number(tree, *id, "sound.volume") as f32,
                pitch: track.pitch as f32,
                place: near(frame.at),
                speed,
                near: number(tree, *id, "sound.near") as f32,
                far: far as f32,
                cone: wide.map(|wide| (toward(frame.ahead()), wide as f32)),
                flat,
                group: group(text(tree, *id, "sound.group")),
            };
            // One that has begun again is another one.
            let key = u64::from(id.0) << 32 | (track.first & 0xffff_ffff);
            scene.voices.push((key, voice));
        }
        for (id, speaking) in &world.talk.speaking {
            let Some(speech) = world.talk.sounds.get(&speaking.number) else {
                continue;
            };
            let (frame, speed) = follow(*id);
            let voice = Voice {
                sound: speech.sound.clone(),
                repeat: false,
                from: now.saturating_sub(speaking.first) as f64 / STEPS_A_SECOND,
                volume: number(tree, *id, "sound.volume") as f32,
                pitch: 1.0,
                place: near(frame.at),
                speed,
                near: number(tree, *id, "sound.near") as f32,
                far: number(tree, *id, "sound.far") as f32,
                cone: None,
                flat: flag(tree, *id, "sound.flat"),
                group: group(text(tree, *id, "sound.group")),
            };
            scene.voices.push((SPEECH | speaking.number, voice));
        }
        if !world.talk.voices.is_empty() {
            for id in tree.ids() {
                let sound = voice_of(tree, id).and_then(|p| world.talk.voices.get(&p));
                let Some(sound) = sound else { continue };
                let (frame, speed) = follow(id);
                let wide = tree.get(id, "voice.cone").and_then(Value::number);
                let voice = Voice {
                    sound: sound.clone(),
                    repeat: false,
                    from: 0.0,
                    volume: 1.0,
                    pitch: 1.0,
                    place: near(frame.at),
                    speed,
                    near: number(tree, id, "voice.near") as f32,
                    far: number(tree, id, "voice.far") as f32,
                    cone: wide.map(|wide| (toward(frame.ahead()), wide as f32)),
                    flat: flag(tree, id, "voice.flat"),
                    group: group(text(tree, id, "voice.group")),
                };
                scene.voices.push((VOICES | u64::from(id.0), voice));
            }
        }
        if let (Some((weather, nature, night)), Some((ear, _))) = (weather, ears.first()) {
            let voice = |sound, repeat, from, volume: f32| Voice {
                sound,
                repeat,
                from,
                volume: volume * weather.volume as f32,
                pitch: 1.0,
                place: Vec3::ZERO,
                speed: Vec3::ZERO,
                near: 700.0,
                far: 9000.0,
                cone: None,
                flat: repeat,
                group: None,
            };
            let exposure = if weather.rain > 0.0 || nature > 0.0 {
                let up = (ear.at, [0.0, 1.0, 0.0], ROOF);
                let mut fields = world.fields.keys();
                let inside = fields.any(|id| physics::through(world, *id, up).0.is_some());
                if inside { INSIDE } else { 1.0 }
            } else {
                1.0
            };
            if nature > 0.0 && weather.volume > 0.0 {
                self.nature
                    .listen(world, middle, weather, nature * exposure, night, &mut scene);
            } else {
                self.nature = nature::Nature::default();
            }
            if weather.rain > 0.0 {
                let volume = RAINS * weather.rain as f32 * exposure;
                scene
                    .voices
                    .push((RAIN, voice(weather::rain(), true, 0.0, volume)));
            }
            for strike in weather.strikes(ear.at.into()) {
                let Some(since) = strike.heard(weather.seconds, ear.at.into()) else {
                    continue;
                };
                let sound = weather::thunder(strike.seed);
                if since < sound.seconds() {
                    let mut voice = voice(sound, false, since, 1.0);
                    voice.place = near(strike.at.to_array());
                    scene.voices.push((THUNDER | u64::from(strike.seed), voice));
                }
            }
        } else {
            self.nature = nature::Nature::default();
        }
        scene.shots = shots
            .into_iter()
            .filter_map(|shot| {
                Some(Voice {
                    sound: world.sounds.get(&shot.file)?,
                    repeat: false,
                    from: 0.0,
                    volume: shot.volume as f32,
                    pitch: shot.pitch as f32,
                    place: near(shot.at),
                    speed: Vec3::ZERO,
                    near: shot.near as f32,
                    far: shot.far as f32,
                    cone: None,
                    flat: shot.flat,
                    group: group(shot.group),
                })
            })
            .collect();
        scene.ears = ears
            .iter()
            .map(|(frame, speed)| Ear {
                place: near(frame.at),
                right: toward(frame.turn.map(|row| row[0])),
                ahead: toward(frame.ahead()),
                speed: *speed,
            })
            .collect();
        for (name, group) in &world.sounds.groups {
            let mut group = group.clone();
            for (key, ..) in LEVELS {
                if let Some(fade) = world.levels.get(&format!("{name}.{key}")) {
                    *level(&mut group, key) = fade.now(now) as f32;
                }
            }
            group.volume *= world.louder.get(name).map_or(1.0, |v| *v as f32);
            scene.groups.push(group);
        }
        let amount = tree
            .root()
            .and_then(|id| tree.get(id, "sound.occlusion"))
            .and_then(Value::number);
        if let Some(amount) = amount.filter(|v| *v > 0.0) {
            occlude(world, middle, &mut scene, amount as f32);
        }
        scene
    }
}

/// A muffled route into each original bus. Its index stays put while a shot dies away, even if
/// an intervening door opens. Only the nearest sources within 48 metres need a block ray.
fn occlude(world: &World, middle: DVec3, scene: &mut Scene, amount: f32) {
    let count = scene.groups.len();
    for index in 0..=count {
        scene.groups.push(Group {
            within: (index < count).then_some(index),
            lowpass: 20_000.0 * 0.05_f32.powf(amount),
            ..Group::default()
        });
    }
    if world.fields.is_empty() || scene.ears.is_empty() {
        return;
    }
    let voices = scene
        .voices
        .iter_mut()
        .map(|(_, v)| v)
        .chain(&mut scene.shots);
    let mut nearby = Vec::new();
    for voice in voices.filter(|v| !v.flat && v.volume > 0.0) {
        let distance = |ear: &Ear| ear.place.distance_squared(voice.place);
        let ear = scene
            .ears
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap();
        let far = distance(ear).sqrt();
        if far > 0.25 && far < voice.far.min(48.0) {
            nearby.push((far, ear.place, voice));
        }
    }
    nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (far, ear, voice) in nearby.into_iter().take(16) {
        let along = (voice.place - ear) / far;
        // A collision on the near side of a wall should be heard clearly.
        let ray = (
            (middle + ear.as_dvec3()).to_array(),
            along.as_dvec3().to_array(),
            f64::from(far) - 0.12,
        );
        if world
            .fields
            .keys()
            .any(|id| physics::through(world, *id, ray).0.is_some())
        {
            voice.volume *= 1.0 - 0.76 * amount;
            voice.group = Some(count + voice.group.unwrap_or(count));
        }
    }
}
