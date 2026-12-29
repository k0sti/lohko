//! What an app can wish for and the engine can't do: speech, a language model, and rooms where
//! people hear each other. Whoever runs the app chooses in a file with what, and pays for it. The
//! keys are only there: no app and no guest ever sees them.

mod builder;
mod command;
mod crew;
mod mind;
mod room;
mod settings;
mod sign;
mod soniox;
mod voice;

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};

use lohko_app::{Answer, Wish};
use tokio::runtime::Runtime;

pub use builder::{Building, build};
pub use crew::Crew;
pub use settings::Settings;
pub use sign::{Began, Server};

/// After this the engine has given up too.
const PATIENCE: Duration = Duration::from_secs(29);
/// What is done at once. The rest waits.
const AT_ONCE: usize = 4;

/// Does wishes in the background.
pub struct Services {
    settings: Arc<Settings>,
    runtime: Runtime,
    turns: Arc<tokio::sync::Semaphore>,
    done: Receiver<(u64, Answer)>,
    tell: Sender<(u64, Answer)>,
    /// How many more there can be in this run.
    left: u32,
}

impl Services {
    pub fn new(settings: Settings) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let (tell, done) = channel();
        Ok(Self {
            left: settings.most,
            settings: Arc::new(settings),
            runtime,
            turns: Arc::new(tokio::sync::Semaphore::new(AT_ONCE)),
            done,
            tell,
        })
    }

    /// For `App::able`.
    pub fn able(&self) -> Vec<&'static str> {
        let s = &self.settings;
        let all = [
            ("say", s.say.is_some()),
            ("hear", s.hear.is_some()),
            ("ask", s.ask.is_some()),
        ];
        all.into_iter().filter(|a| a.1).map(|a| a.0).collect()
    }

    /// Says or asks something. The answer comes from `answers`.
    pub fn wish(&mut self, number: u64, wish: Wish) {
        let settings = self.settings.clone();
        self.start(number, async move {
            match &wish {
                Wish::Say {
                    text,
                    voice,
                    language,
                } => {
                    let say = settings.say.as_ref().ok_or(NOTHING)?;
                    let (voice, language) = (voice.as_deref(), language.as_deref());
                    let bytes = say.say(text, voice, language).await?;
                    Ok(Answer::Said(bytes.into()))
                }
                Wish::Ask {
                    about, may, talk, ..
                } => {
                    let ask = settings.ask.as_ref().ok_or(NOTHING)?;
                    if ask.run.is_empty() {
                        return mind::ask(ask, about, may, talk).await;
                    }
                    Ok(Answer::Answered {
                        text: command::ask(&ask.run, about, talk).await?,
                        tokens: 0,
                        sends: Vec::new(),
                    })
                }
                _ => Err(NOTHING.into()),
            }
        });
    }

    /// Writes down what is said in a WAV file.
    pub fn transcribe(&mut self, number: u64, wav: Vec<u8>) {
        let settings = self.settings.clone();
        self.start(number, async move {
            let hear = settings.hear.as_ref().ok_or(NOTHING)?;
            let (text, language) = hear.hear(wav).await?;
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err("there were no words".into());
            }
            Ok(Answer::Heard { text, language })
        });
    }

    fn start(
        &mut self,
        number: u64,
        work: impl Future<Output = Result<Answer, String>> + Send + 'static,
    ) {
        let tell = self.tell.clone();
        if self.left == 0 {
            let why = "all that whoever runs this has allowed is used".to_owned();
            _ = tell.send((number, Answer::Refused(why)));
            return;
        }
        self.left -= 1;
        let turns = self.turns.clone();
        self.runtime.spawn(async move {
            let work = async {
                let _turn = turns.acquire().await;
                work.await
            };
            let answer = match tokio::time::timeout(PATIENCE, work).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(why)) => {
                    // The whole of it is for whoever runs this. An app gets to know only that.
                    eprintln!("services: {why}");
                    Answer::Refused("it did not work".into())
                }
                Err(_) => Answer::Refused("it has taken too long".into()),
            };
            _ = tell.send((number, answer));
        });
    }

    /// What has been done since the last time.
    pub fn answers(&self) -> impl Iterator<Item = (u64, Answer)> + '_ {
        self.done.try_iter()
    }

    /// Waits for the next one.
    pub fn next(&self) -> Option<(u64, Answer)> {
        self.done.recv_timeout(PATIENCE * 2).ok()
    }

    /// Where voices are, and what lets a person in: an address and a token for a while.
    pub fn room(&self, name: &str, person: i64) -> Option<(String, String)> {
        let room = self.settings.voice.as_ref()?;
        Some((room.address.clone(), room.token(name, person)))
    }
}

const NOTHING: &str = "there is nothing to do it with";
