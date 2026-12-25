//! Rooms of LiveKit, where people hear each other. A token lets one person into one room.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::json;
use sha2::Sha256;

use crate::settings::Secret;

/// Seconds in which one has to come in. Who is in stays.
const TIME: u64 = 600;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    /// As guests reach it: `wss://…`.
    pub address: String,
    key: Secret,
    secret: Secret,
}

impl Room {
    pub fn token(&self, room: &str, person: i64) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        self.token_at(now.map_or(0, |t| t.as_secs()), room, person)
    }

    fn token_at(&self, now: u64, room: &str, person: i64) -> String {
        let head = json!({ "alg": "HS256", "typ": "JWT" });
        // Only a microphone, and no data: all else goes through the host of the app.
        let body = json!({
            "iss": self.key.get(),
            "sub": person.to_string(),
            "nbf": now.saturating_sub(60),
            "exp": now + TIME,
            "video": {
                "room": room,
                "roomJoin": true,
                "canPublish": true,
                "canPublishSources": ["microphone"],
                "canPublishData": false,
                "canSubscribe": true,
            },
        });
        let part = |v: serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
        let text = format!("{}.{}", part(head), part(body));
        let key = self.secret.get().as_bytes();
        let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key will do");
        mac.update(text.as_bytes());
        let mark = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        format!("{text}.{mark}")
    }
}
