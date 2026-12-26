//! What scripts ask of the world outside: files of the person's own, speech, and answers of a
//! language model. The engine only passes that on. The program or the page around it does it, and the answer comes back as a message, so the
//! same messages always give the same world.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    App, Value,
    app::{STEPS_A_SECOND, from_engine},
    host::World,
    package::Manifest,
    talk::{MOST_ASKED as MOST_LETTERS, MOST_SAID, Sends, Speech, Turn},
    tree::Id,
};

/// The largest file that an app can read or write.
pub const MOST_TEXT: usize = 1 << 20;
/// So many answers can be waited for at once.
const MOST_ASKED: usize = 32;
const LONGEST_PATH: usize = 240;
/// Seconds until something other than a file is given up, and until someone has said all.
const PATIENCE: f64 = 30.0;
const HEARING: f64 = 60.0;

/// What a script asked for. Paths count from the folder of the person's own files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Wish {
    Read {
        path: String,
    },
    /// Only if the file still has this version. None is for one that is not there yet.
    Write {
        path: String,
        text: String,
        version: Option<String>,
    },
    List {
        folder: String,
    },
    /// Text to speech.
    Say {
        text: String,
        voice: Option<String>,
        language: Option<String>,
    },
    /// Speech to text, of one person until they stop.
    Hear {
        person: i64,
    },
    /// A language model. The last turn is what is asked now.
    Ask {
        about: String,
        /// The messages that it can send, and what they do.
        may: Vec<(String, String)>,
        talk: Vec<Turn>,
        /// The name of a talk that goes on.
        keep: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    /// The text and its version, or neither if there is no such file.
    Read {
        text: Option<String>,
        version: Option<String>,
    },
    Written {
        version: String,
    },
    /// Names of files, and of folders with a `/` at the end.
    Listed {
        names: Vec<String>,
    },
    /// A sound file with the speech.
    #[serde(skip)]
    Said(std::sync::Arc<[u8]>),
    Heard {
        text: String,
        language: Option<String>,
    },
    Answered {
        text: String,
        #[serde(default)]
        tokens: u32,
        #[serde(default)]
        sends: Sends,
    },
    /// Why it was not done.
    Refused(String),
}

/// Whom to answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Asked {
    by: Id,
    wish: Wish,
    /// The step in which it is given up.
    #[serde(default)]
    until: Option<u64>,
}

/// What an app has asked for and what it may.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Outside {
    count: u64,
    waiting: BTreeMap<u64, Asked>,
    /// Not handed over yet.
    #[serde(skip)]
    new: Vec<u64>,
    /// Who opens the app says it each time.
    #[serde(skip)]
    pub allowed: BTreeSet<String>,
    /// What there is to do it with: `say`, `hear` and `ask`.
    #[serde(skip)]
    able: BTreeSet<String>,
}

/// The version of a text: the same for the same text on every machine.
pub fn version_of(text: &str) -> String {
    // FNV-1a with 128 bits.
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in text.bytes() {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    format!("{hash:032x}")
}

/// Is it a path within a folder, without ways out of it or into what is hidden?
pub(crate) fn is_path(path: &str) -> bool {
    let odd = |c: char| c.is_control() || "\\:*?\"<>|".contains(c);
    let part = |p: &str| {
        !p.is_empty() && !p.starts_with('.') && !p.ends_with(['.', ' ']) && !p.starts_with(' ')
    };
    path.len() <= LONGEST_PATH && !path.contains(odd) && path.split('/').all(part)
}

fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The folder of app.toml that a path is in.
fn folder_of<'a>(folders: &'a [String], path: &str) -> Option<&'a String> {
    folders.iter().find(|f| within(path, f))
}

impl Wish {
    /// Of a file or a folder.
    fn path(&self) -> &str {
        match self {
            Self::Read { path } | Self::Write { path, .. } => path,
            Self::List { folder } => folder,
            _ => "",
        }
    }

    /// The part of the engine that it needs, and what must be there to do it with.
    fn module(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Say { .. } => Some(("speech", "say")),
            Self::Hear { .. } => Some(("speech", "hear")),
            Self::Ask { .. } => Some(("mind", "ask")),
            _ => None,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Read { .. } => "docs.read",
            Self::Write { .. } => "docs.write",
            Self::List { .. } => "docs.list",
            _ => "",
        }
    }

    /// What must be allowed for it: a folder, `speech` or `mind`. A fault is one of the app's.
    fn needs<'a>(&self, manifest: &'a Manifest) -> Result<&'a str, String> {
        if let Some((module, _)) = self.module() {
            return if manifest.has(module) {
                Ok(module)
            } else {
                Err(format!("app.toml has no `{module}` in `modules`"))
            };
        }
        let path = self.path();
        if !is_path(path) {
            return Err(format!("`{path}` is not a path, as `Lists/today.md`"));
        }
        let (folders, key) = match self {
            Self::Write { .. } => (&manifest.writes, "write"),
            _ => (&manifest.reads, "read"),
        };
        folder_of(folders, path).map(String::as_str).ok_or_else(|| {
            format!("app.toml doesn't ask for `{path}`: name its folder in `[asks]`, `{key}`")
        })
    }
}

impl World {
    /// A script asks for something. It is done only if the message goes through.
    pub fn ask(&mut self, wish: Wish) -> Result<(), String> {
        let package = self.package.clone().ok_or("there is no app yet")?;
        wish.needs(&package.manifest)?;
        if let Wish::Write { text, .. } = &wish
            && text.len() > MOST_TEXT
        {
            return Err(format!(
                "a file can have {MOST_TEXT} bytes, not {}",
                text.len()
            ));
        }
        let long = |text: &str, most: usize| match text.chars().count() {
            0 => Err("there is no text".into()),
            count if count > most => Err(format!("a text can have {most} letters, not {count}")),
            _ => Ok(()),
        };
        match &wish {
            Wish::Say { text, .. } => long(text, MOST_SAID)?,
            Wish::Ask { about, talk, .. } => {
                long(&talk.last().expect("something is asked").text, MOST_LETTERS)?;
                if !about.is_empty() {
                    long(about, MOST_LETTERS)?;
                }
            }
            _ => {}
        }
        let Some(doing) = &mut self.doing else {
            return Err("this can be used only while a message is handled".into());
        };
        if self.outside.waiting.len() + doing.asks.len() >= MOST_ASKED {
            return Err(format!("{MOST_ASKED} answers are waited for already"));
        }
        doing.asks.push(wish);
        Ok(())
    }

    /// The message went through, so what it asked for is asked.
    pub fn asked(&mut self, by: Id, wishes: Vec<Wish>) {
        for wish in wishes {
            let own = &mut self.outside;
            own.count += 1;
            let number = own.count;
            own.waiting.insert(
                number,
                Asked {
                    by,
                    wish: wish.clone(),
                    until: wish.module().map(|_| {
                        let hears = matches!(wish, Wish::Hear { .. });
                        let seconds = if hears { HEARING } else { PATIENCE };
                        self.now + (seconds * STEPS_A_SECOND) as u64
                    }),
                },
            );
            let package = self.package.clone();
            let name = package.as_ref().and_then(|p| wish.needs(&p.manifest).ok());
            let why = match (name, wish.module()) {
                (Some(name), _) if !self.outside.allowed.contains(name) => {
                    format!("the person has not allowed `{name}`")
                }
                (_, Some((module, how))) if !self.outside.able.contains(how) => {
                    format!("there is nothing for `{module}` here")
                }
                (_, Some((_, how))) if !self.talk.count(how, self.now) => {
                    "that was too often in a minute".into()
                }
                _ => {
                    self.outside.new.push(number);
                    continue;
                }
            };
            self.answer(number, Answer::Refused(why));
        }
    }

    /// Is something allowed, and is there anything to do it with?
    pub fn can(&self, name: &str, how: &str) -> bool {
        self.outside.allowed.contains(name) && self.outside.able.contains(how)
    }

    /// Does anyone wait for something that will be given up?
    pub fn waits(&self) -> bool {
        self.outside.waiting.values().any(|a| a.until.is_some())
    }

    /// Does anyone still wait for this answer?
    pub fn waits_for(&self, number: u64) -> bool {
        self.outside.waiting.contains_key(&number)
    }

    /// Gives up what has taken too long.
    pub fn give_up(&mut self) {
        let late = |a: &Asked| a.until.is_some_and(|step| step <= self.now);
        let all = self.outside.waiting.iter();
        let late: Vec<u64> = all.filter(|(_, a)| late(a)).map(|(n, _)| *n).collect();
        for number in late {
            self.answer(number, Answer::Refused("it has taken too long".into()));
        }
    }

    pub(crate) fn answer(&mut self, number: u64, answer: Answer) {
        let Some(Asked { by, wish, .. }) = self.outside.waiting.remove(&number) else {
            return;
        };
        if !self.tree.has(by) || !self.room() {
            return;
        }
        let path = |name: &'static str| (name, Value::from(wish.path()));
        let or_null = |text: Option<String>| text.map_or(Value::Null, |t| t.as_str().into());
        let answer = match (answer, &wish) {
            (Answer::Said(bytes), Wish::Say { text, .. }) => match Speech::read(bytes) {
                Ok(speech) => return self.say(by, number, text, speech),
                Err(why) => Answer::Refused(why),
            },
            (answer, _) => answer,
        };
        let message = match answer {
            Answer::Said(_) => return,
            Answer::Heard { text, language } => {
                let Wish::Hear { person } = wish else { return };
                let with = [
                    ("person", person.into()),
                    ("text", text.as_str().into()),
                    ("language", or_null(language)),
                ];
                from_engine(by, "heard", with)
            }
            Answer::Answered {
                text,
                tokens,
                sends,
            } => return self.answered(by, &wish, &text, tokens, &sends),
            Answer::Refused(why) if wish.module().is_some() => {
                let why = ("why", why.as_str().into());
                match wish {
                    Wish::Say { text, .. } => {
                        from_engine(by, "unsaid", [("text", text.as_str().into()), why])
                    }
                    Wish::Hear { person } => {
                        from_engine(by, "unheard", [("person", person.into()), why])
                    }
                    _ => from_engine(by, "unanswered", [why]),
                }
            }
            Answer::Read { text, version } => from_engine(
                by,
                "read",
                [
                    path("path"),
                    ("text", or_null(text)),
                    ("version", or_null(version)),
                ],
            ),
            Answer::Written { version } => {
                let version = version.as_str().into();
                from_engine(by, "written", [path("path"), ("version", version)])
            }
            Answer::Listed { names } => {
                let names = names.iter().map(|n| n.as_str().into()).collect();
                from_engine(
                    by,
                    "listed",
                    [path("folder"), ("names", Value::List(names))],
                )
            }
            Answer::Refused(why) => from_engine(
                by,
                "refused",
                [
                    path("path"),
                    ("of", wish.name().into()),
                    ("why", why.as_str().into()),
                ],
            ),
        };
        self.queue.push_back(message);
    }
}

impl App {
    /// The folders that the app asks for, and whether it wants to write there too.
    pub fn asks(&self) -> BTreeMap<String, bool> {
        let manifest = &self.package().manifest;
        let reads = manifest.reads.iter().map(|f| (f.clone(), false));
        let writes = manifest.writes.iter().map(|f| (f.clone(), true));
        reads.chain(writes).collect()
    }

    /// What else it asks for, as `voice`, and its reason.
    pub fn reasons(&self) -> &BTreeMap<String, String> {
        &self.package().manifest.reasons
    }

    pub fn allows(&self, name: &str) -> bool {
        self.world().outside.allowed.contains(name)
    }

    /// What there is to do wishes with here: `say`, `hear` and `ask`. Others are refused at once.
    pub fn able<'a>(&mut self, all: impl IntoIterator<Item = &'a str>) {
        self.world_mut().outside.able = all.into_iter().map(str::to_owned).collect();
    }

    /// The person lets the app use a folder that it asks for, or something else, or no longer.
    pub fn allow(&mut self, name: &str, yes: bool) {
        if !self.asks().contains_key(name) && !self.reasons().contains_key(name) {
            return;
        }
        let mut world = self.world_mut();
        let own = &mut world.outside.allowed;
        let changed = if yes {
            own.insert(name.to_owned())
        } else {
            own.remove(name)
        };
        if changed && let Some(root) = world.tree.root() {
            let with = [("name", name.into()), ("yes", yes.into())];
            world.queue.push_back(from_engine(root, "allowed", with));
        }
    }

    /// What scripts have asked for since the last time. Each needs an `answer`.
    pub fn take_wishes(&mut self) -> Vec<(u64, Wish)> {
        let mut world = self.world_mut();
        let new = std::mem::take(&mut world.outside.new);
        let waiting = &world.outside.waiting;
        new.into_iter()
            .filter_map(|n| Some((n, waiting.get(&n)?.wish.clone())))
            .collect()
    }

    pub fn answer(&mut self, number: u64, answer: Answer) {
        self.world_mut().answer(number, answer);
    }

    /// What a save waited for will not come any more.
    pub(crate) fn forget_wishes(&mut self) {
        let mut world = self.world_mut();
        let old: Vec<u64> = world.outside.waiting.keys().copied().collect();
        for number in old {
            world.answer(
                number,
                Answer::Refused("the app was closed meanwhile".into()),
            );
        }
    }
}

/// Files that are only in memory, for tests.
#[derive(Clone, Debug, Default)]
pub(crate) struct Paper(pub BTreeMap<String, String>);

/// What stands for speech and a language model in tests.
#[derive(Clone, Debug, Default)]
pub(crate) struct Others {
    pub docs: Paper,
    waiting: Vec<(u64, Wish)>,
    /// What people have said that nobody has listened to yet.
    pub spoken: Vec<(i64, String)>,
    /// What the model will answer.
    pub thought: Vec<(String, Sends)>,
    /// All that nodes have said.
    pub said: Vec<String>,
}

impl Others {
    pub fn tend(&mut self, app: &mut App) {
        self.waiting.extend(app.take_wishes());
        self.waiting.retain(|(number, wish)| {
            let answer = match wish {
                Wish::Say { text, .. } => {
                    self.said.push(text.clone());
                    // As long as it takes to say it.
                    let count = text.chars().count() * 1000 / 16;
                    Answer::Said(lohko_sound::mono(4000, &vec![0; count * 4]).into())
                }
                Wish::Hear { person } => {
                    let Some(at) = self.spoken.iter().position(|(p, _)| p == person) else {
                        return true;
                    };
                    let text = self.spoken.remove(at).1;
                    Answer::Heard {
                        text,
                        language: Some("en".into()),
                    }
                }
                Wish::Ask { .. } => {
                    if self.thought.is_empty() {
                        return true;
                    }
                    let (text, sends) = self.thought.remove(0);
                    Answer::Answered {
                        text,
                        tokens: 10,
                        sends,
                    }
                }
                wish => self.docs.fulfil(wish),
            };
            app.answer(*number, answer);
            false
        });
    }
}

impl Paper {
    pub fn fulfil(&mut self, wish: &Wish) -> Answer {
        match wish {
            Wish::Read { path } => {
                let text = self.0.get(path).cloned();
                let version = text.as_deref().map(version_of);
                Answer::Read { text, version }
            }
            Wish::Write {
                path,
                text,
                version,
            } => {
                if self.0.get(path).map(|t| version_of(t)) != *version {
                    return Answer::Refused(format!("`{path}` has changed meanwhile"));
                }
                self.0.insert(path.clone(), text.clone());
                Answer::Written {
                    version: version_of(text),
                }
            }
            Wish::List { folder } => {
                let below = |path: &String| {
                    let rest = path.strip_prefix(folder)?.strip_prefix('/')?;
                    Some(match rest.split_once('/') {
                        Some((folder, _)) => format!("{folder}/"),
                        None => rest.to_owned(),
                    })
                };
                let names: BTreeSet<String> = self.0.keys().filter_map(below).collect();
                Answer::Listed {
                    names: names.into_iter().collect(),
                }
            }
            _ => Answer::Refused("that is not a file".into()),
        }
    }
}
