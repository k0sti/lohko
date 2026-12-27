//! A room on a server, asked for by a game that isn't in a browser. The person signs in and chooses
//! the places on a page of the server, in their browser. The game gets only the link of the room.
//! The other side is `/pair` in `web/rooms.ts`.

use std::{
    io::ErrorKind,
    ops::Deref,
    sync::{
        Arc, Weak,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use tungstenite::{Error, Message};

use crate::wire::connect;

/// As long as the server waits, and a little more.
const PATIENCE: Duration = Duration::from_secs(610);
const LARGEST: usize = 4096;

/// What comes of it, one after the other.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// The page to show to the person, and the code that it has if it is for this game.
    Open(String, String),
    /// The link of the room.
    Invite(String),
    Failed(String),
}

/// Stops waiting for a room when it is dropped.
pub struct Asking {
    news: Receiver<Asked>,
    _here: Arc<()>,
}

impl Deref for Asking {
    type Target = Receiver<Asked>;

    fn deref(&self) -> &Self::Target {
        &self.news
    }
}

/// Asks a server such as `https://play.example.org` for a room for the app with this `id`.
pub fn ask_room(server: &str, id: &str) -> Result<Asking, String> {
    let place = server.strip_prefix("https://").filter(|place| {
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
        !place.is_empty() && place.chars().all(plain)
    });
    let place = place.ok_or("a server with rooms looks like https://play.example.org")?;
    let id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let (address, server) = (format!("wss://{place}/pair?game={id}"), server.to_owned());
    let last = place.rsplit(']').next().unwrap_or(place);
    let place = if last.contains(':') {
        place.to_owned()
    } else {
        format!("{place}:443")
    };
    let (tell, news) = channel();
    let here = Arc::new(());
    let waits = Arc::downgrade(&here);
    thread::spawn(move || {
        let why = match wait(&server, &address, &place, (&tell, &waits)) {
            Ok(true) => return,
            Ok(false) => "Nobody made a room.",
            Err(_) => "The server with rooms doesn't answer.",
        };
        let _ = tell.send(Asked::Failed(why.into()));
    });
    Ok(Asking { news, _here: here })
}

/// What a line of the server says. Only what leads to that server is taken.
fn read(server: &str, text: &str) -> Option<Asked> {
    let line: serde_json::Value = serde_json::from_str(text).ok()?;
    let own = |name: &str, begins: &str| {
        let text = line.get(name)?.as_str()?;
        let rest = text.strip_prefix(server)?.strip_prefix(begins)?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.=&".contains(c);
        rest.chars().all(plain).then(|| text.to_owned())
    };
    let open = own("open", "/?").and_then(|page| {
        let (_, pair) = page.split_once("for=")?;
        let code = pair.split_once('-')?.0.to_owned();
        let right = code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit());
        right.then_some(Asked::Open(page, code))
    });
    open.or_else(|| own("invite", "/play#").map(Asked::Invite))
}

/// True if there is a room.
fn wait(
    server: &str,
    address: &str,
    place: &str,
    (tell, here): (&Sender<Asked>, &Weak<()>),
) -> Result<bool, Error> {
    let (mut socket, under) = connect(address, place, LARGEST)?;
    under.set_read_timeout(Some(Duration::from_secs(1)))?;
    let begun = Instant::now();
    while begun.elapsed() < PATIENCE && here.strong_count() > 0 {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let Some(asked) = read(server, &text) else {
                    return Ok(false);
                };
                let done = matches!(asked, Asked::Invite(_));
                if tell.send(asked).is_err() || done {
                    return Ok(true);
                }
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(Error::ConnectionClosed | Error::AlreadyClosed) => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_only_leads_to_itself() {
        let server = "https://play.test";
        let open = "https://play.test/?game=plaza&for=0123-Ab-_9";
        assert_eq!(
            read(server, &format!("{{\"open\":\"{open}\"}}")),
            Some(Asked::Open(open.into(), "0123".into()))
        );
        let invite = "https://play.test/play#Ro-_m.abc";
        assert_eq!(
            read(server, &format!("{{\"invite\":\"{invite}\"}}")),
            Some(Asked::Invite(invite.into()))
        );
        for wrong in [
            r#"{"open":"https://play.test.away.test/?game=plaza"}"#,
            r#"{"open":"https://away.test/?game=plaza"}"#,
            r#"{"open":"https://play.test/other"}"#,
            r#"{"open":"https://play.test/?a b"}"#,
            r#"{"open":"https://play.test/?game=plaza&for=Ab-_9"}"#,
            r#"{"open":"file:///etc/passwd"}"#,
            r#"{"invite":"https://away.test/play#Room.abc"}"#,
            "{}",
            "no",
        ] {
            assert_eq!(read(server, wrong), None, "{wrong}");
        }
        for wrong in [
            "",
            "http://play.test",
            "https://",
            "https://play.test/x",
            "https://a@b",
        ] {
            assert!(ask_room(wrong, "plaza").is_err(), "{wrong}");
        }
    }
}
