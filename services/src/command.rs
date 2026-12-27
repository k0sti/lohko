//! Programs on this machine, such as espeak-ng and whisper.cpp. Nothing leaves the machine.

use std::{
    path::PathBuf,
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
};

use lohko_app::Turn;
use serde::Deserialize;
use tokio::{io::AsyncWriteExt, process::Command};

/// Gets the text as its input. In `run`, `{voice}` and `{language}` are what the script wants or
/// what is set here.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    run: Vec<String>,
    #[serde(default)]
    voice: String,
    #[serde(default = "english")]
    language: String,
}

/// `{file}` in `run` is the WAV file, at 16 kHz.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hear {
    run: Vec<String>,
}

pub(crate) fn english() -> String {
    "en".into()
}

async fn run(all: Vec<String>, input: &[u8]) -> Result<Vec<u8>, String> {
    let (program, rest) = all.split_first().ok_or("`run` is empty")?;
    let named = |e: std::io::Error| format!("{program}: {e}");
    let mut child = Command::new(program)
        .args(rest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(named)?;
    let mut to = child.stdin.take().expect("it is piped");
    let write = async move {
        // One that doesn't read its input is fine.
        _ = to.write_all(input).await;
    };
    let ((), out) = tokio::join!(write, child.wait_with_output());
    let out = out.map_err(named)?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why: String = why.trim().chars().take(300).collect();
        return Err(format!("{program}: {}: {why}", out.status));
    }
    Ok(out.stdout)
}

impl Say {
    pub async fn say(
        &self,
        text: &str,
        voice: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let voice = voice.unwrap_or(&self.voice);
        let language = language.unwrap_or(&self.language);
        let fill = |t: &String| t.replace("{voice}", voice).replace("{language}", language);
        run(self.run.iter().map(fill).collect(), text.as_bytes()).await
    }
}

/// Asks a program that can write.
pub async fn ask(all: &[String], about: &str, talk: &[Turn]) -> Result<String, String> {
    let knows = all.iter().any(|t| t.contains("{about}"));
    let mut input = String::new();
    if !knows {
        input = format!("{about}\n\n");
    }
    match talk {
        [turn] => input += &turn.text,
        _ => {
            for turn in talk {
                let who = if turn.model {
                    "You answered"
                } else {
                    "The person"
                };
                input += &format!("{who}:\n{}\n\n", turn.text);
            }
        }
    }
    let all = all.iter().map(|t| t.replace("{about}", about));
    let out = run(all.collect(), input.as_bytes()).await?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// A file that is gone when it is no longer needed.
struct Short(PathBuf);

impl Drop for Short {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.0);
    }
}

impl Short {
    fn new(bytes: &[u8]) -> std::io::Result<Self> {
        use std::io::Write;
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("lohko-heard-{}-{number}.wav", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // What someone has said is for nobody else on this machine.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        let own = Self(path);
        file.write_all(bytes)?;
        Ok(own)
    }
}

impl Hear {
    pub async fn hear(&self, wav: Vec<u8>) -> Result<(String, Option<String>), String> {
        let file = Short::new(&wav).map_err(|e| e.to_string())?;
        let path = file.0.to_string_lossy();
        let all = self.run.iter().map(|t| t.replace("{file}", &path));
        let out = run(all.collect(), &[]).await?;
        Ok((String::from_utf8_lossy(&out).into_owned(), None))
    }
}
