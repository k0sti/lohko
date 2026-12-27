//! A room on a server, asked for by a game that isn't in a browser. The person signs in and chooses
//! the places on a page of the server, in their browser. The game gets only the link of the room.
//! The other side is `/pair` in `web/rooms.ts`.

use std::{
    io::ErrorKind,
    sync::mpsc::{Receiver, Sender, channel},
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
    /// The page to show to the person.
    Open(String),
    /// The link of the room.
    Invite(String),
    Failed(String),
}

/// Asks a server such as `https://play.example.org` for a room for the app with this `id`.
pub fn ask_room(server: &str, id: &str) -> Result<Receiver<Asked>, String> {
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
    let (tell, asked) = channel();
    thread::spawn(move || {
        let why = match wait(&server, &address, &place, &tell) {
            Ok(true) => return,
            Ok(false) => "Nobody made a room.",
            Err(_) => "The server with rooms doesn't answer.",
        };
        let _ = tell.send(Asked::Failed(why.into()));
    });
    Ok(asked)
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
    let open = own("open", "/?").map(Asked::Open);
    open.or_else(|| own("invite", "/play#").map(Asked::Invite))
}

/// True if there is a room.
fn wait(server: &str, address: &str, place: &str, tell: &Sender<Asked>) -> Result<bool, Error> {
    let (mut socket, under) = connect(address, place, LARGEST)?;
    under.set_read_timeout(Some(Duration::from_secs(5)))?;
    let begun = Instant::now();
    while begun.elapsed() < PATIENCE {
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
        let open = "https://play.test/?game=plaza&for=Ab-_9";
        assert_eq!(
            read(server, &format!("{{\"open\":\"{open}\"}}")),
            Some(Asked::Open(open.into()))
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
