//! Signing in with Kota at a server with rooms, for a program with a window. The person does it in
//! their browser, which then shows six digits that they write here: so nobody can be signed in by a
//! link that someone else sent them. The other side is `web/room-auth.ts`.

use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode, header::ACCEPT, redirect::Policy};
use serde_json::{Value, json};

use crate::Services;

/// For one question to the server.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long the world may take to open.
const OPENS: Duration = Duration::from_secs(60);
const TRIES: usize = 4;

/// A server with rooms, such as `https://play.example.org`.
pub struct Server<'a> {
    services: &'a Services,
    client: Client,
    at: String,
}

/// Someone who has begun to sign in.
pub struct Began {
    claim: String,
    /// The page for their browser.
    pub page: String,
}

impl Services {
    pub fn server(&self, at: &str) -> Result<Server<'_>, String> {
        let at = at.trim_end_matches('/');
        let place = at.strip_prefix("https://").unwrap_or_default();
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
        if place.is_empty() || !place.chars().all(plain) {
            return Err("a server looks like https://play.example.org".into());
        }
        let client = Client::builder().timeout(PATIENCE).redirect(Policy::none());
        Ok(Server {
            services: self,
            client: client.build().map_err(|e| e.to_string())?,
            at: at.to_owned(),
        })
    }
}

fn text(value: &Value, name: &str) -> Option<String> {
    value[name].as_str().map(str::to_owned)
}

impl Server<'_> {
    fn ask(
        &self,
        path: &str,
        body: Option<Value>,
        session: Option<&str>,
    ) -> Result<(StatusCode, Value), String> {
        let address = format!("{}{path}", self.at);
        let mut call = match &body {
            Some(body) => self.client.post(address).json(body),
            None => self.client.get(address),
        };
        if let Some(session) = session {
            call = call.bearer_auth(session);
        }
        let named = |e: reqwest::Error| format!("{}: {}", self.at, e.without_url());
        self.services.runtime.block_on(async {
            let reply = call.header(ACCEPT, "application/json").send().await;
            let reply = reply.map_err(named)?;
            let status = reply.status();
            // One that is only a refusal may have no words.
            Ok((status, reply.json().await.unwrap_or_default()))
        })
    }

    /// The invitation to the world that is always open there.
    pub fn world(&self) -> Result<String, String> {
        let begun = Instant::now();
        loop {
            let (status, world) = self.ask("/world", None, None)?;
            if status == StatusCode::NOT_FOUND {
                return Err(format!("{} has no world that is always open", self.at));
            }
            let link = text(&world, "invite");
            // It leads nowhere else.
            let own = |l: &String| {
                l.strip_prefix(&self.at)
                    .is_some_and(|l| l.starts_with("/play#"))
            };
            if let Some(link) = link.filter(own) {
                return Ok(link);
            }
            if begun.elapsed() > OPENS {
                return Err(format!("the world of {} doesn't open", self.at));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// Whose login this still is, or nobody's.
    pub fn whose(&self, session: &str) -> Result<Option<String>, String> {
        let (status, person) = self.ask("/auth/me", None, Some(session))?;
        match status {
            StatusCode::OK => Ok(text(&person, "name")),
            StatusCode::UNAUTHORIZED => Ok(None),
            _ => Err(format!("{} can't tell who is signed in: {status}", self.at)),
        }
    }

    pub fn begin(&self) -> Result<Began, String> {
        let (status, begun) = self.ask("/auth/start", Some(json!({"native": true})), None)?;
        let both = text(&begun, "claim").zip(text(&begun, "url"));
        let (claim, page) = both
            .filter(|(_, page)| status.is_success() && page.starts_with("https://"))
            .ok_or_else(|| format!("{} signs nobody in now: {status}", self.at))?;
        Ok(Began { claim, page })
    }

    /// With the digits that `digits` gets from the person. Gives the session and their name.
    pub fn finish(
        &self,
        began: &Began,
        mut digits: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<(String, String), String> {
        let mut words = "The six digits that the browser shows: ";
        for _ in 0..TRIES {
            let code = digits(words)?;
            let code: String = code.chars().filter(char::is_ascii_digit).collect();
            if code.len() != 6 {
                words = "Six digits, please: ";
                continue;
            }
            let ask = json!({"claim": began.claim, "code": code});
            let (status, done) = self.ask("/auth/finish", Some(ask), None)?;
            let named = text(&done["person"], "name");
            match (status, text(&done, "session").zip(named)) {
                (StatusCode::OK, Some(both)) => return Ok(both),
                (StatusCode::ACCEPTED, _) => words = "Sign in in the browser first. The digits: ",
                (StatusCode::FORBIDDEN, _) => words = "Those are not the digits. Again: ",
                _ => return Err(format!("{} didn't sign you in: {status}", self.at)),
            }
        }
        Err("You are not signed in: that took too many tries".into())
    }
}
