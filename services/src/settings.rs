//! The file of whoever runs apps.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{command, room::Room, soniox};

/// `~/.config/atom/host.toml`. What is not in it, no app can have.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// How many wishes are done in one run, so that nothing gets expensive unseen.
    #[serde(default = "most")]
    pub most: u32,
    pub say: Option<Say>,
    pub hear: Option<Hear>,
    pub ask: Option<Ask>,
    pub voice: Option<Room>,
}

fn most() -> u32 {
    300
}

/// Text to speech.
#[derive(Debug, Deserialize)]
#[serde(tag = "with", rename_all = "lowercase", deny_unknown_fields)]
pub enum Say {
    Soniox(soniox::Say),
    /// A program that gets the text, and gives a WAV file.
    Command(command::Say),
}

/// Speech to text.
#[derive(Debug, Deserialize)]
#[serde(tag = "with", rename_all = "lowercase", deny_unknown_fields)]
pub enum Hear {
    Soniox(soniox::Hear),
    /// A program that gets a WAV file, and gives the text.
    Command(command::Hear),
}

/// Claude. Without a key it is found as `ant auth login` or ANTHROPIC_API_KEY have left it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    #[serde(default = "model")]
    pub model: String,
    /// `low` answers soonest.
    #[serde(default = "effort")]
    pub effort: String,
    pub key: Option<Secret>,
    pub address: Option<String>,
}

fn model() -> String {
    "claude-opus-5-5".into()
}

fn effort() -> String {
    "low".into()
}

/// A key, or `$NAME` for one in the environment. It is never shown.
#[derive(Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct Secret(String);

impl TryFrom<String> for Secret {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let Some(name) = text.strip_prefix('$') else {
            return Ok(Self(text));
        };
        let found = std::env::var(name).ok().filter(|v| !v.is_empty());
        found.map(Self).ok_or(format!("{name} is not set"))
    }
}

impl Secret {
    pub fn get(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

impl Settings {
    pub fn read(text: &str) -> Result<Self, String> {
        let all: Self = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        if let Some(ask) = &all.ask {
            crate::mind::effort(&ask.effort)?;
        }
        Ok(all)
    }

    /// From a file, or from the usual one if there is one.
    pub fn load(file: Option<&Path>) -> Result<Self, String> {
        let usual = || -> Option<PathBuf> {
            let folder = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
            let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"));
            Some(folder.or_else(home)?.join("atom/host.toml"))
        };
        let path = match file {
            Some(file) => file.to_owned(),
            None => match usual().filter(|f| f.exists()) {
                Some(file) => file,
                None => return Ok(Self::default()),
            },
        };
        let named = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(&path).map_err(|e| named(e.to_string()))?;
        Self::read(&text).map_err(named)
    }
}

impl Say {
    pub(crate) async fn say(
        &self,
        text: &str,
        voice: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        // These come from scripts, and go into the arguments of a program.
        let plain = |t: &&str| {
            let good = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            !t.is_empty()
                && t.len() <= 40
                && t.starts_with(|c: char| c.is_ascii_alphanumeric())
                && t.chars().all(good)
        };
        if [voice, language].iter().flatten().any(|t| !plain(t)) {
            return Err("that is no voice or language".into());
        }
        match self {
            Self::Soniox(own) => own.say(text, voice, language).await,
            Self::Command(own) => own.say(text, voice, language).await,
        }
    }
}

impl Hear {
    pub(crate) async fn hear(&self, wav: Vec<u8>) -> Result<(String, Option<String>), String> {
        match self {
            Self::Soniox(own) => own.hear(&wav).await,
            Self::Command(own) => own.hear(wav).await,
        }
    }
}
