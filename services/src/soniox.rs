//! Soniox: speech to text and text to speech.

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

use crate::{command::english, settings::Secret};

/// Samples a second of what it says.
const RATE: u32 = 24_000;
/// More than two minutes.
const LARGEST: usize = 8 << 20;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Say {
    key: Secret,
    #[serde(default = "adrian")]
    voice: String,
    #[serde(default = "english")]
    language: String,
    #[serde(default = "say_model")]
    model: String,
    #[serde(default = "say_address")]
    address: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hear {
    key: Secret,
    /// Which ones are likely.
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default = "hear_model")]
    model: String,
    #[serde(default = "hear_address")]
    address: String,
}

fn adrian() -> String {
    "Adrian".into()
}
fn say_model() -> String {
    "tts-rt-v2".into()
}
fn say_address() -> String {
    "https://tts-rt.eu.soniox.com/tts".into()
}
fn hear_model() -> String {
    "stt-rt-v6".into()
}
fn hear_address() -> String {
    "wss://stt-rt.eu.soniox.com/transcribe-websocket".into()
}

impl Say {
    pub async fn say(
        &self,
        text: &str,
        voice: Option<&str>,
        language: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        let named = |e: reqwest::Error| format!("soniox: {}", e.without_url());
        let wish = json!({
            "model": self.model,
            "language": language.unwrap_or(&self.language),
            "voice": voice.unwrap_or(&self.voice),
            "audio_format": "pcm_s16le",
            "sample_rate": RATE,
            "text": text,
        });
        let client = reqwest::Client::new();
        let call = client.post(&self.address).bearer_auth(self.key.get());
        let mut reply = call.json(&wish).send().await.map_err(named)?;
        let status = reply.status();
        let mut bytes = Vec::new();
        while let Some(part) = reply.chunk().await.map_err(named)? {
            bytes.extend_from_slice(&part);
            if bytes.len() > LARGEST {
                return Err("soniox: the speech is too long".into());
            }
        }
        if !status.is_success() {
            let why = String::from_utf8_lossy(&bytes);
            let why: String = why.chars().take(300).collect();
            return Err(format!("soniox: {status}: {why}"));
        }
        let samples = bytes.as_chunks::<2>().0.iter();
        let samples: Vec<i16> = samples.map(|b| i16::from_le_bytes(*b)).collect();
        Ok(lohko_sound::mono(RATE, &samples))
    }
}

#[derive(Debug, Deserialize)]
struct Token {
    text: String,
    #[serde(default)]
    is_final: bool,
    #[serde(default)]
    language: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Part {
    #[serde(default)]
    tokens: Vec<Token>,
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    error_code: Option<i64>,
    #[serde(default)]
    error_message: Option<String>,
}

impl Hear {
    pub async fn hear(&self, wav: &[u8]) -> Result<(String, Option<String>), String> {
        let named = |e: tokio_tungstenite::tungstenite::Error| format!("soniox: {e}");
        // Past the head of a WAV file, as `lohko_sound::mono` writes it.
        let samples = wav.get(44..).ok_or("it is no sound")?;
        let mut call = self.address.as_str().into_client_request().map_err(named)?;
        let key = format!("Bearer {}", self.key.get());
        let key = key.parse().map_err(|_| "soniox: the key is odd")?;
        call.headers_mut().insert("Authorization", key);
        let (mut socket, _) = tokio_tungstenite::connect_async(call)
            .await
            .map_err(named)?;
        let start = json!({
            "model": self.model,
            "audio_format": "pcm_s16le",
            "sample_rate": lohko_sound::SPOKEN,
            "num_channels": 1,
            "language_hints": self.languages,
            "enable_language_identification": true,
        });
        socket
            .send(Message::text(start.to_string()))
            .await
            .map_err(named)?;
        for part in samples.chunks(32 << 10) {
            socket
                .send(Message::binary(part.to_vec()))
                .await
                .map_err(named)?;
        }
        // This says that there is no more.
        socket.send(Message::text("")).await.map_err(named)?;
        let (mut text, mut language) = (String::new(), None);
        while let Some(message) = socket.next().await {
            let Message::Text(part) = message.map_err(named)? else {
                continue;
            };
            let part: Part = serde_json::from_str(&part).map_err(|e| format!("soniox: {e}"))?;
            if let Some(code) = part.error_code {
                let why = part.error_message.unwrap_or_default();
                return Err(format!("soniox: {code}: {why}"));
            }
            // Those in brackets are marks, as <end>.
            let words = |t: &Token| t.is_final && !t.text.starts_with('<');
            for token in part.tokens.into_iter().filter(words) {
                text.push_str(&token.text);
                language = language.or(token.language);
            }
            if part.finished {
                return Ok((text, language));
            }
        }
        Err("soniox: it has ended too early".into())
    }
}
