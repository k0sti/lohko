//! WebSockets between a host and its guests. A thread for each connection only carries bytes, so
//! that nobody waits for anybody else.

use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use tungstenite::{
    Connector, Error, Message, WebSocket, accept_hdr_with_config,
    client::IntoClientRequest,
    client_tls_with_config,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
    stream::MaybeTlsStream,
};

use crate::Session;

/// How long a thread listens before it looks for something to send.
const TURN: Duration = Duration::from_millis(4);
/// For what should be quick.
const PATIENCE: Duration = Duration::from_secs(5);
/// After so long without a word the other side is asked, and after three times as long given up.
const QUIET: Duration = Duration::from_secs(5);
/// Messages that wait for a slow connection. After more, it is closed.
const MOST_WAITING: usize = 2000;
/// A busy connection can keep refilling the queue while the host reads it.
/// Leave time for the step and for sending answers, even when many people join at once.
const PER_TURN: usize = 256;
const READ_TIME: Duration = Duration::from_millis(2);
/// Connections at once.
const MOST: usize = 300;
/// Where a server with rooms brings those who are not signed in.
const VISITORS: &str = "/visitor";
/// And an admin, with the word that only the server and this host know after it, and then maybe the
/// account.
const ADMINS: &str = "/admin/";
/// The same for one who may change the world itself too.
const EDITORS: &str = "/editor/";
/// Bytes in a message to a host, and to a guest.
const LARGEST: [usize; 2] = [1 << 20, 128 << 20];

/// As whom the server that brings a connection does.
#[derive(Clone, Debug, PartialEq)]
enum Who {
    Anyone,
    /// It doesn't know who that is.
    Visitor,
    /// With their account, if it tells that.
    Admin(String),
    /// An admin who may change the world itself too.
    Editor(String),
}

enum Event {
    Came(SyncSender<Arc<[u8]>>, Who, String),
    Said(Vec<u8>),
    /// It doesn't let anybody in, and won't later.
    Refused(&'static str),
    Left,
}

type Events = SyncSender<(u32, Event)>;

fn settings(largest: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(16 << 10)
        .max_message_size(Some(largest))
        .max_frame_size(Some(largest))
}

/// Carries bytes both ways until one side has enough, or `most` goes by three times without a word.
/// `stream` is what is under the socket.
fn carry(
    socket: &mut WebSocket<impl Read + Write>,
    stream: &TcpStream,
    out: &Receiver<Arc<[u8]>>,
    say: &dyn Fn(Vec<u8>) -> bool,
    most: Duration,
) -> Result<(), Error> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TURN))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let (mut heard, mut asked) = (Instant::now(), false);
    loop {
        let begun = Instant::now();
        loop {
            match out.try_recv() {
                Ok(bytes) => socket.write(Message::binary(bytes.to_vec()))?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    socket.close(None)?;
                    return socket.flush();
                }
            }
        }
        socket.flush()?;
        // Nobody was listening while something large was sent.
        heard += begun.elapsed();
        match socket.read() {
            Ok(message) => {
                (heard, asked) = (Instant::now(), false);
                if let Message::Binary(bytes) = message
                    && !say(bytes.to_vec())
                {
                    return Ok(());
                }
            }
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error),
        }
        let quiet = heard.elapsed();
        if quiet > most * 3 {
            return Ok(());
        }
        if quiet > most && !asked {
            asked = true;
            socket.write(Message::Ping(Default::default()))?;
        }
    }
}

/// Where guests come in.
pub struct Door {
    /// Port 0 if nobody can come to this machine by themselves.
    at: SocketAddr,
    events: Receiver<(u32, Event)>,
    out: BTreeMap<u32, SyncSender<Arc<[u8]>>>,
}

impl Door {
    /// Such as `0.0.0.0:7777` for all who can reach this machine.
    pub fn open(at: &str) -> io::Result<Self> {
        Self::open_for(at, None)
    }

    /// `word` is what a server says of an admin, and nobody else knows it. It has 20 letters or more.
    /// Without one, nobody who comes in is an admin.
    pub fn open_for(at: &str, word: Option<&str>) -> io::Result<Self> {
        let word: Option<Arc<str>> = word.filter(|w| w.len() >= 20).map(Into::into);
        let listener = TcpListener::bind(at)?;
        let at = listener.local_addr()?;
        let (tell, events) = sync_channel(4096);
        thread::spawn(move || {
            let there = Arc::new(AtomicUsize::new(0));
            let mut number = 0;
            loop {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if there.load(Ordering::Relaxed) >= MOST {
                    continue;
                }
                there.fetch_add(1, Ordering::Relaxed);
                number += 1;
                let (tell, there, word) = (tell.clone(), there.clone(), word.clone());
                thread::spawn(move || {
                    // Whatever goes wrong here, only this connection ends.
                    let _ = welcome(stream, number, &tell, word.as_deref());
                    there.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Self {
            at,
            events,
            out: BTreeMap::new(),
        })
    }

    /// One where nobody can come by themselves: the other half brings them.
    pub(crate) fn brought() -> (Self, Bringer) {
        let (tell, events) = sync_channel(4096);
        let door = Self {
            at: (std::net::Ipv4Addr::UNSPECIFIED, 0).into(),
            events,
            out: BTreeMap::new(),
        };
        let there = Arc::new(AtomicUsize::new(0));
        (
            door,
            Bringer {
                tell,
                last: 0,
                there,
            },
        )
    }

    pub fn at(&self) -> SocketAddr {
        self.at
    }

    /// Takes what guests have said to the host, and sends what it has for them.
    pub fn tend(&mut self, session: &mut Session) {
        let Some((host, app)) = session.as_host() else {
            return;
        };
        let began = Instant::now();
        for (link, event) in self.events.try_iter().take(PER_TURN) {
            match event {
                Event::Came(out, who, name) => {
                    if host.came_from(link, name) {
                        match who {
                            Who::Visitor => host.visits(link),
                            Who::Admin(account) => host.admits_admin(link, &account),
                            Who::Editor(account) => host.admits_editor(link, &account),
                            Who::Anyone => {}
                        }
                        self.out.insert(link, out);
                    }
                }
                Event::Said(bytes) => {
                    if self.out.contains_key(&link) && host.hear(app, link, &bytes).is_err() {
                        host.drop_link(app, link);
                    }
                }
                Event::Refused(_) => {}
                Event::Left => {
                    host.left(app, link);
                    self.out.remove(&link);
                }
            }
            if began.elapsed() >= READ_TIME {
                break;
            }
        }
        for (link, bytes) in host.take_out() {
            let sent = self.out.get(&link).map(|out| out.try_send(bytes));
            if let Some(Err(_)) = sent {
                host.drop_link(app, link);
            }
        }
        for link in host.take_dropped() {
            self.out.remove(&link);
        }
    }
}

fn welcome(stream: TcpStream, number: u32, tell: &Events, word: Option<&str>) -> Result<(), Error> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let under = stream.try_clone()?;
    let settings = settings(LARGEST[0]);
    // Whoever hides that they are signed in can only do less, so anybody may say this.
    // An admin can do more, and has to be known by the word.
    let mut who = Who::Anyone;
    let mut name = String::new();
    let look = |asked: &Request, answer: Response| {
        if let Some(link) = asked
            .headers()
            .get("lohko-link")
            .and_then(|v| v.to_str().ok())
            && link.len() <= 64
        {
            name = link.to_owned();
        }
        let path = asked.uri().path();
        if path == VISITORS {
            who = Who::Visitor;
        } else if let Some(word) = word {
            let after = |begins| account_after(path.strip_prefix(begins)?, word);
            if let Some(account) = after(ADMINS) {
                who = Who::Admin(account.to_owned());
            } else if let Some(account) = after(EDITORS) {
                who = Who::Editor(account.to_owned());
            }
        }
        Ok(answer)
    };
    let Ok(socket) = accept_hdr_with_config(stream, look, Some(settings)) else {
        return Ok(());
    };
    let_in(socket, &under, number, tell, who, name)
}

/// The account of an admin, or nothing if the server doesn't tell it. None if it is no admin.
fn account_after<'a>(rest: &'a str, word: &str) -> Option<&'a str> {
    let rest = rest.strip_prefix(word)?;
    if rest.is_empty() {
        return Some("");
    }
    let account = rest.strip_prefix('/')?;
    let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    ((1..=128).contains(&account.len()) && account.bytes().all(fits)).then_some(account)
}

/// Brings guests to a door over connections that begin here.
pub(crate) struct Bringer {
    tell: Events,
    last: u32,
    there: Arc<AtomicUsize>,
}

impl Bringer {
    /// `address` leads to one guest.
    pub fn bring(&mut self, address: String, place: String, name: String) {
        if self.there.load(Ordering::Relaxed) >= MOST {
            return;
        }
        self.there.fetch_add(1, Ordering::Relaxed);
        self.last += 1;
        let (tell, there, number) = (self.tell.clone(), self.there.clone(), self.last);
        thread::spawn(move || {
            // Whatever goes wrong here, only this connection ends.
            if let Ok((socket, under)) = connect(&address, &place, None, LARGEST[0]) {
                let _ = let_in(socket, &under, number, &tell, Who::Anyone, name);
            }
            there.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

fn let_in(
    mut socket: WebSocket<impl Read + Write>,
    under: &TcpStream,
    number: u32,
    tell: &Events,
    who: Who,
    name: String,
) -> Result<(), Error> {
    let (out, waiting) = sync_channel(MOST_WAITING);
    if tell.send((number, Event::Came(out, who, name))).is_err() {
        return Ok(());
    }
    let say = |bytes| tell.send((number, Event::Said(bytes))).is_ok();
    let done = carry(&mut socket, under, &waiting, &say, QUIET);
    let _ = tell.send((number, Event::Left));
    done
}

/// The way of a guest to its host. It is made anew whenever it breaks.
pub struct Line {
    events: Receiver<(u32, Event)>,
    out: Option<SyncSender<Arc<[u8]>>>,
    /// Is there a connection?
    pub connected: bool,
}

impl Line {
    /// To an address such as `ws://192.168.1.5:7777`, or `wss://` for one on the internet.
    pub fn to(address: &str) -> Result<Self, String> {
        Self::signed(address, None)
    }

    /// The same, for someone who has signed in at that server: `session` is what it gave them.
    pub fn signed(address: &str, session: Option<&str>) -> Result<Self, String> {
        Self::with_chat(address, session, None)
    }

    /// The room server hears the same word on the game and chat connections.
    pub fn with_chat(
        address: &str,
        session: Option<&str>,
        chat: Option<String>,
    ) -> Result<Self, String> {
        let place = place_of(address)?;
        if session.is_some() && !address.starts_with("wss://") {
            return Err("a login only goes over wss://".into());
        }
        let session = session.map(str::to_owned);
        let address = address.to_owned();
        let (tell, events) = sync_channel(4096);
        thread::spawn(move || {
            let mut before = false;
            loop {
                match call(&address, &place, session.as_deref(), chat.as_deref(), &tell) {
                    Err(Error::Http(answer)) => {
                        if let Some(why) = refusal(answer.status().as_u16(), before) {
                            let _ = tell.send((0, Event::Refused(why)));
                            return;
                        }
                    }
                    Ok(()) => before = true,
                    Err(_) => {}
                }
                // The other side of the channel is gone when the guest is.
                if tell.send((0, Event::Left)).is_err() {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        Ok(Self {
            events,
            out: None,
            connected: false,
        })
    }

    /// Takes what the host has said to the guest, and sends what that has for it. An error is why
    /// the host doesn't let it in.
    pub fn tend(&mut self, session: &mut Session) -> Result<(), String> {
        let Some(guest) = session.as_guest() else {
            return Ok(());
        };
        for (_, event) in self.events.try_iter() {
            match event {
                Event::Came(out, ..) => {
                    guest.connected();
                    (self.out, self.connected) = (Some(out), true);
                }
                Event::Said(bytes) => guest.take_in(&bytes)?,
                Event::Refused(why) => return Err(why.into()),
                Event::Left => {
                    guest.lost();
                    (self.out, self.connected) = (None, false);
                }
            }
        }
        guest.settle();
        let out = guest.take_out();
        if let Some(line) = &self.out
            && !out.into_iter().all(|bytes| line.try_send(bytes).is_ok())
        {
            guest.lost();
            (self.out, self.connected) = (None, false);
        }
        Ok(())
    }
}

/// The machine and the port of an address.
fn place_of(address: &str) -> Result<String, String> {
    let (plain, port) = match (
        address.strip_prefix("ws://"),
        address.strip_prefix("wss://"),
    ) {
        (Some(plain), _) => (plain, 80),
        (_, Some(plain)) => (plain, 443),
        _ => return Err("an address begins with ws:// or wss://".into()),
    };
    let place = plain.split('/').next().unwrap_or_default();
    Ok(if place.contains(':') {
        place.to_owned()
    } else {
        format!("{place}:{port}")
    })
}

/// The way to the chat of a world, which is beside the world: lines of JSON as web/chat.ts has them.
/// It is made anew whenever it breaks.
pub struct Talk {
    heard: Receiver<Option<String>>,
    out: SyncSender<String>,
    pub connected: bool,
}

impl Talk {
    /// `first` is what is said at the beginning of each connection.
    pub fn to(address: &str, first: String) -> Result<Self, String> {
        Self::signed(address, first, None)
    }

    /// The same, for someone who has signed in at that server.
    pub fn signed(address: &str, first: String, session: Option<&str>) -> Result<Self, String> {
        let place = place_of(address)?;
        if session.is_some() && !address.starts_with("wss://") {
            return Err("a login only goes over wss://".into());
        }
        let session = session.map(str::to_owned);
        let address = address.to_owned();
        let (tell, heard) = sync_channel(1024);
        let (out, waiting) = sync_channel::<String>(64);
        thread::spawn(move || {
            loop {
                // However it ended, it is tried again, until nobody listens here any more.
                let _ = chat(
                    &address,
                    &place,
                    &first,
                    session.as_deref(),
                    &tell,
                    &waiting,
                );
                if tell.send(None).is_err() {
                    return;
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
        Ok(Self {
            heard,
            out,
            connected: false,
        })
    }

    /// What has come since this was last asked.
    pub fn heard(&mut self) -> Vec<String> {
        let mut all = Vec::new();
        for line in self.heard.try_iter() {
            self.connected = line.is_some();
            all.extend(line);
        }
        all
    }

    /// False if there is no connection.
    pub fn say(&self, line: String) -> bool {
        self.connected && self.out.try_send(line).is_ok()
    }
}

fn chat(
    address: &str,
    place: &str,
    first: &str,
    session: Option<&str>,
    tell: &SyncSender<Option<String>>,
    out: &Receiver<String>,
) -> Result<(), Error> {
    let (mut socket, under) = connect(address, place, session, LARGEST[0])?;
    under.set_read_timeout(Some(TURN * 5))?;
    // What was meant for the connection before.
    out.try_iter().for_each(drop);
    socket.send(Message::text(first))?;
    let (mut heard, mut asked) = (Instant::now(), false);
    loop {
        loop {
            match out.try_recv() {
                Ok(line) => socket.send(Message::text(line))?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return socket.close(None),
            }
        }
        match socket.read() {
            Ok(message) => {
                (heard, asked) = (Instant::now(), false);
                if let Message::Text(line) = message
                    && tell.send(Some(line.to_string())).is_err()
                {
                    return socket.close(None);
                }
            }
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(error) => return Err(error),
        }
        let quiet = heard.elapsed();
        if quiet > QUIET * 3 {
            return Ok(());
        }
        if quiet > QUIET && !asked {
            asked = true;
            socket.send(Message::Ping(Default::default()))?;
        }
    }
}

/// What a server with rooms says no for. `before`: has it let us in already?
fn refusal(status: u16, before: bool) -> Option<&'static str> {
    match status {
        401 => Some("This room is only for those who sign in. Open its link in a browser."),
        404 => Some("This room is closed, or its link was changed."),
        // One that we have lost is still counted for a moment.
        503 if !before => Some("The room is full."),
        _ => None,
    }
}

/// As the system trusts servers.
fn trust() -> Result<Connector, Error> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let ciphers = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let settings = rustls::ClientConfig::builder_with_provider(ciphers)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(settings)))
}

/// Opens a connection, with the login of the person if there is one. The second is what is under it.
pub(crate) fn connect(
    address: &str,
    place: &str,
    session: Option<&str>,
    largest: usize,
) -> Result<(WebSocket<MaybeTlsStream<TcpStream>>, TcpStream), Error> {
    let mut last = Err(Error::ConnectionClosed);
    for at in place.to_socket_addrs()? {
        match TcpStream::connect_timeout(&at, PATIENCE) {
            Ok(stream) => {
                last = Ok(stream);
                break;
            }
            Err(error) => last = Err(error.into()),
        }
    }
    let stream = last?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let under = stream.try_clone()?;
    let trust = if address.starts_with("wss://") {
        trust()?
    } else {
        Connector::Plain
    };
    let settings = Some(settings(largest));
    let mut request = address.into_client_request()?;
    if let Some(session) = session {
        let value = format!("Bearer {session}");
        let value = value.parse().map_err(io::Error::other)?;
        request.headers_mut().insert("Authorization", value);
    }
    match client_tls_with_config(request, stream, settings, Some(trust)) {
        Ok((socket, _)) => Ok((socket, under)),
        Err(tungstenite::HandshakeError::Failure(error)) => Err(error),
        Err(tungstenite::HandshakeError::Interrupted(_)) => Err(Error::ConnectionClosed),
    }
}

fn call(
    address: &str,
    place: &str,
    session: Option<&str>,
    chat: Option<&str>,
    tell: &Events,
) -> Result<(), Error> {
    let (mut socket, under) = connect(address, place, session, LARGEST[1])?;
    if let Some(word) = chat {
        socket.send(Message::text(format!("chat {word}")))?;
    }
    let (out, waiting) = sync_channel(MOST_WAITING);
    if tell
        .send((0, Event::Came(out, Who::Anyone, String::new())))
        .is_err()
    {
        return Ok(());
    }
    let say = |bytes| tell.send((0, Event::Said(bytes))).is_ok();
    // It was let in, however that ended.
    let _ = carry(&mut socket, &under, &waiting, &say, QUIET);
    Ok(())
}

/// Letters by chance that nobody can guess.
pub fn secret() -> String {
    // Without those that look like others.
    const LETTERS: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz23456789-";
    let mut bytes = [0; 20];
    getrandom::fill(&mut bytes).expect("the system gives random numbers");
    let letter = |b: &u8| char::from(LETTERS[usize::from(b % 31)]);
    bytes.iter().map(letter).collect()
}

/// The address and the invitation of what a host gives to those who may come in,
/// `ws://ADDRESS/#INVITATION`, or a server with rooms, `https://ADDRESS/play#ROOM.INVITATION`.
pub fn read_link(link: &str) -> Result<(String, String), String> {
    let (at, code) = link.split_once('#').unwrap_or_default();
    if at.starts_with("ws://") || at.starts_with("wss://") {
        return Ok((at.to_owned(), code.to_owned()));
    }
    let server = at.strip_prefix("https://");
    let server = server.and_then(|a| a.strip_suffix("/play"));
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let parts = server.zip(code.split_once('.'));
    let parts = parts.filter(|(server, (room, code))| {
        !server.contains(['/', '@', '?'])
            && !room.is_empty()
            && !code.is_empty()
            && room.chars().chain(code.chars()).all(plain)
    });
    let (server, (room, code)) = parts.ok_or(
        "an invitation looks like ws://192.168.1.5:7777/#letters or https://…/play#letters",
    )?;
    Ok((format!("wss://{server}/rooms/{room}/socket"), code.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_backlog_leaves_room_for_the_step_and_resumes_in_order() {
        let files = crate::open_files(std::path::Path::new("tests/apps/plaza")).unwrap();
        let package = crate::Package::load(files.0.clone(), files.1.clone()).unwrap();
        let app = crate::App::start(package, 7).unwrap();
        let mut session = Session::host(app, files, "test").unwrap();
        let (mut door, sender) = Door::brought();
        let (out, waiting) = sync_channel(1);
        sender
            .tell
            .send((1, Event::Came(out, Who::Anyone, String::new())))
            .unwrap();
        for _ in 0..PER_TURN {
            sender.tell.send((2, Event::Left)).unwrap();
        }
        sender.tell.send((1, Event::Left)).unwrap();
        door.tend(&mut session);
        assert!(door.out.contains_key(&1));
        session.step();
        for _ in 0..=PER_TURN {
            if door.out.is_empty() {
                break;
            }
            door.tend(&mut session);
        }
        assert_eq!(waiting.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// Only the server that has started a host knows the word for an admin.
    #[test]
    fn an_admin_is_known_by_the_word_alone() {
        const WORD: &str = "a-word-that-only-they-know";
        let come = |word: Option<&str>, path: &str| {
            let door = Door::open_for("127.0.0.1:0", word).unwrap();
            let socket = connect(
                &format!("ws://{}{path}", door.at()),
                &door.at().to_string(),
                None,
                LARGEST[1],
            );
            assert!(socket.is_ok());
            match door.events.recv_timeout(Duration::from_secs(5)).unwrap().1 {
                Event::Came(_, who, _) => who,
                _ => panic!("nobody came"),
            }
        };
        let right = format!("/admin/{WORD}");
        assert_eq!(come(Some(WORD), &right), Who::Admin(String::new()));
        let named = format!("{right}/0123abcd");
        assert_eq!(come(Some(WORD), &named), Who::Admin("0123abcd".into()));
        let edits = named.replace("/admin/", "/editor/");
        assert_eq!(come(Some(WORD), &edits), Who::Editor("0123abcd".into()));
        assert_eq!(come(None, &edits), Who::Anyone);
        assert_eq!(come(Some(WORD), "/visitor"), Who::Visitor);
        for wrong in [
            "/",
            "/admin/",
            "/admin",
            "/admin/else",
            "/editor/else",
            &format!("{right}/"),
            &format!("{right}else"),
            &format!("{right}/0123/abcd"),
            &format!("{right}/%0A"),
        ] {
            assert_eq!(come(Some(WORD), wrong), Who::Anyone, "{wrong}");
        }
        // One that no server has started, or with a word that could be guessed.
        assert_eq!(come(None, &right), Who::Anyone);
        assert_eq!(come(None, "/admin/"), Who::Anyone);
        assert_eq!(come(Some(""), "/admin/"), Who::Anyone);
    }

    #[test]
    fn links_lead_to_a_host_or_to_a_room() {
        let read = |link| read_link(link).ok();
        let both = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(
            read("ws://10.0.0.1:7777/#abc"),
            both("ws://10.0.0.1:7777/", "abc")
        );
        assert_eq!(
            read("https://play.test:444/play#Ro_m-1.abc"),
            both("wss://play.test:444/rooms/Ro_m-1/socket", "abc")
        );
        for wrong in [
            "",
            "abc",
            "https://play.test/play",
            "https://play.test/play#room",
            "https://play.test/play#../x.abc",
            "https://play.test/play#room.",
            "https://a@play.test/play#room.abc",
            "https://play.test/more/play#room.abc",
            "http://play.test/play#room.abc",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_host_waits_for_one_that_takes_long_to_read() {
        const SIZE: usize = 64 << 20;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let far = thread::spawn(move || {
            let stream = TcpStream::connect(at).unwrap();
            let (mut socket, _) = tungstenite::client(format!("ws://{at}"), stream).unwrap();
            // Longer than the host waits for a word. More is sent than the system holds between the
            // two, so the host is still sending, and what is left then comes at once.
            thread::sleep(Duration::from_millis(1200));
            let mut part = vec![0; 1 << 20];
            let mut left = SIZE;
            while left > 0 {
                left = left.saturating_sub(socket.get_mut().read(&mut part).unwrap());
            }
            socket.send(Message::binary(vec![7])).unwrap();
            thread::sleep(Duration::from_millis(300));
        });
        let (stream, _) = listener.accept().unwrap();
        let under = stream.try_clone().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let (out, waiting) = sync_channel(1);
        out.send(vec![0; SIZE].into()).unwrap();
        let said = std::cell::RefCell::new(Vec::new());
        let say = |bytes| {
            said.borrow_mut().push(bytes);
            false
        };
        carry(
            &mut socket,
            &under,
            &waiting,
            &say,
            Duration::from_millis(300),
        )
        .unwrap();
        assert_eq!(*said.borrow(), [vec![7]]);
        far.join().unwrap();
    }
}
