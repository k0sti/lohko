//! The file of whoever runs apps.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{command, room::Room, soniox};

/// `~/.config/lohko/host.toml`. What is not in it, no app can have.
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

/// Where the key of Soniox is, if the file doesn't say it.
const KEY: &str = "SONIOX_API_KEY";

/// Text to speech: Soniox, unless the file says something else.
#[derive(Debug, Deserialize)]
#[serde(tag = "with", rename_all = "lowercase", deny_unknown_fields)]
pub enum Say {
    Soniox(soniox::Say),
    /// A program that gets the text, and gives a WAV file.
    Command(command::Say),
}

/// Speech to text: Soniox, unless the file says something else.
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
    /// A program to ask instead. It gets the talk as its input, and writes its answer. `{about}` in
    /// it is what it has to know first, which otherwise comes before the talk.
    #[serde(default)]
    pub run: Vec<String>,
}

/// Where a program is, if it is on this machine.
pub fn path_of(program: &str) -> Option<PathBuf> {
    let all = std::env::var_os("PATH")?;
    std::env::split_paths(&all)
        .map(|p| p.join(program))
        .find(|p| p.is_file())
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
    /// With what a file says.
    pub fn read(text: &str) -> Result<Self, String> {
        Self::with(text, false)
    }

    /// `speech` is whether there is speech too if the text says nothing of it.
    fn with(text: &str, speech: bool) -> Result<Self, String> {
        let told = |e: toml::de::Error| e.message().to_owned();
        let mut all: toml::Table = toml::from_str(text).map_err(told)?;
        for name in ["say", "hear"] {
            if speech {
                all.entry(name).or_insert_with(|| toml::Table::new().into());
            }
            let Some(own) = all.get_mut(name).and_then(toml::Value::as_table_mut) else {
                continue;
            };
            let with = own.entry("with").or_insert_with(|| "soniox".into());
            if with.as_str() == Some("soniox") {
                own.entry("key").or_insert_with(|| format!("${KEY}").into());
            }
        }
        let all: Self = all.try_into().map_err(told)?;
        if let Some(ask) = &all.ask {
            crate::mind::effort(&ask.effort)?;
        }
        Ok(all)
    }

    /// From a file, or from the usual one if there is one. With a key of Soniox in the environment,
    /// there is speech without any file.
    pub fn load(file: Option<&Path>) -> Result<Self, String> {
        let usual = || -> Option<PathBuf> {
            let folder = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
            let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"));
            Some(folder.or_else(home)?.join("lohko/host.toml"))
        };
        let speech = std::env::var(KEY).is_ok_and(|key| !key.is_empty());
        let path = match file {
            Some(file) => file.to_owned(),
            None => match usual().filter(|f| f.exists()) {
                Some(file) => file,
                None => return Self::with("", speech),
            },
        };
        let named = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(&path).map_err(|e| named(e.to_string()))?;
        Self::with(&text, speech).map_err(named)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soniox_speaks_and_hears_if_nothing_else_is_said() {
        let own = "[say]\nkey = \"k\"\n[hear]\nkey = \"k\"\nlanguages = [\"fi\"]";
        let all = Settings::read(own).unwrap();
        assert!(matches!(all.say, Some(Say::Soniox(_))));
        assert!(matches!(all.hear, Some(Hear::Soniox(_))));

        // A file that says nothing of speech, with a key in the environment and without.
        assert!(Settings::read("most = 5").unwrap().say.is_none());
        match (std::env::var(KEY), Settings::with("most = 5", true)) {
            (Ok(_), all) => assert!(matches!(all.unwrap().hear, Some(Hear::Soniox(_)))),
            (Err(_), all) => assert_eq!(all.unwrap_err(), "SONIOX_API_KEY is not set"),
        }

        // Something else is left as it is.
        let other = "[say]\nwith = \"command\"\nrun = [\"cat\"]";
        let all = Settings::read(other).unwrap();
        assert!(matches!(all.say, Some(Say::Command(_))));
    }
}
