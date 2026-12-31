//! A game that is open to others through a server with rooms. The server shows a page to the person
//! in their browser, where they sign in. The game stays on this machine: it brings a connection to
//! each guest, so that nobody has to reach this machine from outside. The other side is `/pair` in
//! `web/rooms.ts`.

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

use crate::{
    App, Door,
    package::Manifest,
    wire::{Bringer, connect},
};

/// As long as the server waits, and a little more.
const PATIENCE: Duration = Duration::from_secs(610);
/// So long the server keeps the room of a game that has lost its connection.
const HOLDS: Duration = Duration::from_secs(30);
/// How long a thread listens before it looks for something to send.
const TURN: Duration = Duration::from_millis(50);
/// After so long without a word the server is asked, and after three times as long given up.
const QUIET: Duration = Duration::from_secs(5);
const LARGEST: usize = 4096;

/// What comes of it, one after the other.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// The page to show to the person, and the code that it has if it is for this game.
    Open(String, String),
    /// The link for others, and for how many people it is open. It may change later.
    Invite(String, i64),
    /// It isn't open, or not any more. Nothing comes after this.
    Failed(String),
}

/// Something that the server says.
#[derive(Debug, PartialEq)]
enum Line {
    Asked(Asked),
    /// A guest waits for a connection, and this is its name.
    Guest(String),
}

/// Closes the game to others when it is dropped.
pub struct Asking {
    news: Receiver<Asked>,
    door: Option<Door>,
    people: Sender<String>,
    told: Roster,
    _here: Arc<()>,
}

impl Deref for Asking {
    type Target = Receiver<Asked>;

    fn deref(&self) -> &Self::Target {
        &self.news
    }
}

/// Both kinds of host look twice a second and only tell what has changed.
#[derive(Default)]
pub(crate) struct Roster {
    next: Option<Instant>,
    last: String,
}

impl Roster {
    pub fn changed(&mut self, app: &App, now: Instant) -> Option<String> {
        if self.next.is_some_and(|next| now < next) {
            return None;
        }
        let people = app.roster().to_string();
        // Even with long names full of escapes, stay within /pair's 62,500 bytes a second.
        let wait = Duration::from_micros((people.len() as u64 + 1) * 16);
        self.next = Some(now + wait.max(Duration::from_millis(500)));
        if people == self.last {
            return None;
        }
        self.last.clone_from(&people);
        Some(people)
    }
}

impl Asking {
    /// Where guests come in, for the first who asks. Nobody comes before there is an invitation.
    pub fn door(&mut self) -> Option<Door> {
        self.door.take()
    }

    /// Tells the server who is there, if that has changed. Its page shows it to the owner.
    pub fn tell(&mut self, app: &App) {
        if let Some(people) = self.told.changed(app, Instant::now()) {
            let _ = self.people.send(people);
        }
    }
}

/// Asks a server such as `https://play.example.org` to let others come to this app.
pub fn ask_room(server: &str, app: &Manifest) -> Result<Asking, String> {
    let place = server.strip_prefix("https://").filter(|place| {
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
        !place.is_empty() && place.chars().all(plain)
    });
    let place = place.ok_or("a server with rooms looks like https://play.example.org")?;
    if !app.shared {
        return Err("the app is not made to be shared: app.toml has no `shared = true`".into());
    }
    let [least, most] = app.people;
    let ask = format!(
        "wss://{place}/pair?own=1&game={}&name={}&least={least}&most={most}",
        escaped(&app.id),
        escaped(&app.name)
    );
    let last = place.rsplit(']').next().unwrap_or(place);
    let at = if last.contains(':') {
        place.to_owned()
    } else {
        format!("{place}:443")
    };
    let (tell, news) = channel();
    let (people, roster) = channel();
    let (door, bringer) = Door::brought();
    let here = Arc::new(());
    let relay = Relay {
        server: server.to_owned(),
        base: format!("wss://{place}/pair"),
        at,
        tell: tell.clone(),
        roster,
        here: Arc::downgrade(&here),
        bringer,
        pair: String::new(),
        open: false,
        last: None,
    };
    thread::spawn(move || {
        let _ = tell.send(Asked::Failed(relay.run(&ask).into()));
    });
    Ok(Asking {
        news,
        door: Some(door),
        people,
        told: Roster::default(),
        _here: here,
    })
}

/// As it can be in an address.
fn escaped(text: &str) -> String {
    let one = |b: u8| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => char::from(b).to_string(),
        _ => format!("%{b:02X}"),
    };
    text.bytes().map(one).collect()
}

/// What a line of the server says. Only what leads to that server is taken.
fn read(server: &str, text: &str) -> Option<Line> {
    let line: serde_json::Value = serde_json::from_str(text).ok()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.=&".contains(c);
    if let Some(guest) = line.get("guest") {
        let name = guest.as_str()?;
        let right = (16..=64).contains(&name.len()) && !name.contains(['.', '=', '&']);
        return (right && name.chars().all(plain)).then(|| Line::Guest(name.to_owned()));
    }
    // One that is older would make a room with another world.
    if line.get("own") != Some(&true.into()) {
        return None;
    }
    let own = |name: &str, begins: &str| {
        let text = line.get(name)?.as_str()?;
        let rest = text.strip_prefix(server)?.strip_prefix(begins)?;
        rest.chars().all(plain).then(|| text.to_owned())
    };
    let open = own("open", "/?").and_then(|page| {
        let (_, pair) = page.split_once("for=")?;
        let code = pair.split_once('-')?.0.to_owned();
        let right = code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit());
        right.then_some(Asked::Open(page, code))
    });
    let asked = open.or_else(|| {
        let places = line.get("places")?.as_i64()?;
        own("invite", "/play#").map(|link| Asked::Invite(link, places))
    });
    asked.map(Line::Asked)
}

/// The side of the thread that talks with the server.
struct Relay {
    server: String,
    base: String,
    at: String,
    tell: Sender<Asked>,
    roster: Receiver<String>,
    here: Weak<()>,
    bringer: Bringer,
    /// Who we are to the server.
    pair: String,
    /// Is there a link?
    open: bool,
    /// The people as the server should know them.
    last: Option<String>,
}

impl Relay {
    /// Until it is over, and why it is.
    fn run(mut self, ask: &str) -> &'static str {
        let mut lost = None;
        let mut address = ask.to_owned();
        loop {
            let known = self.open;
            let done = self.talk(&address, &mut lost);
            if self.here.strong_count() == 0 {
                return "The game was closed to others.";
            }
            match done {
                Ok(why) => return why,
                Err(Error::Http(_)) if known => return "The room is closed.",
                Err(_) if !self.open => return "The server with rooms doesn't answer.",
                Err(_) => {}
            }
            let since = *lost.get_or_insert_with(Instant::now);
            if since.elapsed() > HOLDS {
                return "The connection to the server is gone.";
            }
            address = format!("{}?again={}", self.base, self.pair);
            thread::sleep(Duration::from_secs(1));
        }
    }

    /// For as long as one connection lasts. An error is that it broke.
    fn talk(&mut self, address: &str, lost: &mut Option<Instant>) -> Result<&'static str, Error> {
        let (mut socket, under) = connect(address, &self.at, None, LARGEST)?;
        under.set_read_timeout(Some(TURN))?;
        let begun = Instant::now();
        *lost = None;
        let (mut heard, mut asked) = (Instant::now(), false);
        // The server may have missed the last one.
        let mut fresh = self.last.is_some();
        loop {
            if self.here.strong_count() == 0 {
                socket.close(None)?;
                socket.flush()?;
                return Ok("");
            }
            if !self.open && begun.elapsed() > PATIENCE {
                return Ok("Nobody opened the game in the browser.");
            }
            if let Some(people) = self.roster.try_iter().last() {
                self.last = Some(people);
                fresh = true;
            }
            if let Some(people) = self.last.as_ref().filter(|_| fresh) {
                socket.send(Message::text(people.as_str()))?;
                fresh = false;
            }
            match socket.read() {
                Ok(message) => {
                    (heard, asked) = (Instant::now(), false);
                    if let Message::Text(text) = message {
                        match read(&self.server, &text) {
                            Some(Line::Guest(name)) => {
                                let address = format!("{}/{name}", self.base);
                                self.bringer.bring(address, self.at.clone(), name);
                            }
                            Some(Line::Asked(news)) => {
                                match &news {
                                    Asked::Open(page, _) => {
                                        let pair = page.split_once("for=").unwrap_or_default().1;
                                        self.pair = pair.to_owned();
                                    }
                                    Asked::Invite(..) => self.open = true,
                                    Asked::Failed(_) => {}
                                }
                                let _ = self.tell.send(news);
                            }
                            None => return Ok("The server can't open a game of your own."),
                        }
                    }
                }
                Err(Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(Error::ConnectionClosed | Error::AlreadyClosed) => {
                    return Ok(if self.open {
                        "The room is closed."
                    } else {
                        "Nobody opened the game in the browser."
                    });
                }
                Err(error) => return Err(error),
            }
            if heard.elapsed() > QUIET * 3 {
                return Err(Error::ConnectionClosed);
            }
            if heard.elapsed() > QUIET && !asked {
                asked = true;
                socket.send(Message::Ping(Default::default()))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster_follows_a_body_in_whole_metres_and_a_seat_across_connections() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/plaza");
        let files = crate::open_files(folder.as_ref()).unwrap();
        let package = crate::Package::load(files.0.clone(), files.1.clone()).unwrap();
        let mut app = App::start(package, 1).unwrap();
        let mut host = crate::Host::new(&mut app, files, "code").unwrap();
        let mut guest = crate::Guest::new("code", "Ann", "0123456789abcdef");
        let mut enter = |host: &mut crate::Host, app: &mut App, link, name: &str| {
            assert!(host.came_from(link, name.into()));
            guest.connected();
            for bytes in guest.take_out() {
                host.hear(app, link, &bytes).unwrap();
            }
            guest.lost();
        };
        enter(&mut host, &mut app, 1, "first");
        assert!(app.roster()["players"][0].get("at").is_none());
        app.step();
        let mut roster = Roster::default();
        let now = Instant::now();
        let first = roster.changed(&app, now).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&first).unwrap(),
            serde_json::json!({
                "players": [{"id": 1, "name": "Ann", "away": false, "at": [-3, 0, 1], "link": "first"}]
            })
        );
        let root = app.tree().root().unwrap();
        let move_by = |x| {
            app.world_mut()
                .tree
                .set(root, "node.place", Some([x, 0.0, 0.0].into()))
        };
        move_by(-0.4);
        assert!(
            roster
                .changed(&app, now + Duration::from_millis(500))
                .is_none()
        );
        move_by(-0.6);
        assert!(
            roster
                .changed(&app, now + Duration::from_millis(999))
                .is_none()
        );
        assert!(roster.changed(&app, now + Duration::from_secs(1)).is_some());
        assert_eq!(
            app.roster()["players"][0]["at"],
            serde_json::json!([-4, 0, 1])
        );
        host.left(&mut app, 1);
        assert_eq!(app.roster()["players"][0]["away"], true);
        enter(&mut host, &mut app, 2, "second");
        assert_eq!(app.roster()["players"][0]["link"], "second");
    }

    #[test]
    fn a_server_only_leads_to_itself() {
        let server = "https://play.test";
        let open = "https://play.test/?game=plaza&own=1&for=0123-Ab-_9";
        assert_eq!(
            read(server, &format!("{{\"open\":\"{open}\",\"own\":true}}")),
            Some(Line::Asked(Asked::Open(open.into(), "0123".into())))
        );
        let invite = "https://play.test/play#Ro-_m.abc";
        assert_eq!(
            read(
                server,
                &format!("{{\"invite\":\"{invite}\",\"places\":4,\"own\":true}}")
            ),
            Some(Line::Asked(Asked::Invite(invite.into(), 4)))
        );
        // As from a server that doesn't know of games like this.
        assert_eq!(read(server, &format!("{{\"open\":\"{open}\"}}")), None);
        let guest = |name: &str| read(server, &format!("{{\"guest\":\"{name}\"}}"));
        let name = "Ab-_90123456789abcdefghi";
        assert_eq!(guest(name), Some(Line::Guest(name.into())));
        for wrong in [
            "",
            "short",
            "../../rooms/abcdefghijkl",
            "abcdefghijklmnop?x=1",
        ] {
            assert_eq!(guest(wrong), None, "{wrong}");
        }
        for wrong in [
            r#"{"open":"https://play.test.away.test/?game=plaza","places":4,"own":true}"#,
            r#"{"open":"https://away.test/?game=plaza","places":4,"own":true}"#,
            r#"{"open":"https://play.test/other","places":4,"own":true}"#,
            r#"{"open":"https://play.test/?a b","places":4,"own":true}"#,
            r#"{"open":"https://play.test/?game=plaza&for=Ab-_9","places":4,"own":true}"#,
            r#"{"open":"file:///etc/passwd","places":4,"own":true}"#,
            r#"{"invite":"https://away.test/play#Room.abc","places":4,"own":true}"#,
            "{}",
            "no",
        ] {
            assert_eq!(read(server, wrong), None, "{wrong}");
        }
        let app = Manifest {
            shared: true,
            ..Manifest::default()
        };
        for wrong in [
            "",
            "http://play.test",
            "https://",
            "https://play.test/x",
            "https://a@b",
        ] {
            assert!(ask_room(wrong, &app).is_err(), "{wrong}");
        }
        assert!(ask_room(server, &Manifest::default()).is_err());
        assert_eq!(escaped("Äiti & me"), "%C3%84iti%20%26%20me");
    }
}
